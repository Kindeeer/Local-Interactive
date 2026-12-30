//! How long a place that is there again (`Layer::again`) is not yet: a store
//! held up is locked down for some hours of the game and its till full
//! again days later; a gang's operation comes back after two days of the
//! game and four real hours; a cash machine is grey for a day of the game.
//!
//! A timer starts as the game counts one more robbery of the place, or by
//! hand on its card or row; pressing again takes it back. One the game's
//! count started keeps that count: where the game counts fewer later (an
//! older save loaded), that robbery never was, and the timer goes. Kept in
//! the mod's own file, as `timers.txt`; nothing leaves the PC, and nothing
//! of the game's saves is touched.
//!
//! The game's clock of the day is not read: its time is the time the game
//! went on (not paused, not closed), as the program around it tells
//! (`Host::played_ms`), at [`GAME_PER_REAL`]. Where that cannot be told the
//! real time since is taken instead, at the same rate.

use std::collections::{BTreeMap, HashSet};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Lang, data, named};
use crate::{checklist, host, store};

/// The name it is kept as.
pub(crate) const FILE: &str = "timers.txt";
/// Seconds of the game's clock in a real second while it goes on: a minute
/// of it every six seconds, a day in 144 minutes. (Measured by players on
/// footage of the game's clock, not told by Rockstar; GTA V had a minute
/// every two seconds.)
pub(crate) const GAME_PER_REAL: u64 = 10;
/// What is shown is made anew at most so often.
const REFRESH: Duration = Duration::from_secs(30);
/// The time played is written at most once in so many of its milliseconds.
const KEEP_RUN: u64 = 120_000;
const HOUR: u64 = 3600;

/// What is robbed (or held up) at a store.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Store {
    /// A shop of its own.
    Shop,
    /// One of a chain (a restaurant's, a brand of stores).
    Chain,
    /// A bank, or a payday loans store.
    Bank,
}

/// How long a place is not there again.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Rule {
    /// A store held up, as bad as 1 (minor), 2 (moderate) or 3 (extreme):
    /// locked down 4 or 12 hours of the game, its till full again later.
    Store(Store, u8),
    /// Back once both so many hours of the game and so many real hours went
    /// by.
    Wait { game: u32, real: u32 },
    /// No time is known: grey for a day of the game, told how long ago.
    Unknown,
}

impl Rule {
    /// As `places.txt` writes it (after `cd=`): `i`, `c` or `b` with 1 to 3
    /// (2 when none), `g<hours>` and/or `r<hours>`, or `u`.
    pub(crate) fn parse(code: &str) -> Option<Rule> {
        let mut chars = code.chars();
        let store = match chars.next()? {
            'i' => Some(Store::Shop),
            'c' => Some(Store::Chain),
            'b' => Some(Store::Bank),
            'u' if code.len() == 1 => return Some(Rule::Unknown),
            _ => None,
        };
        if let Some(store) = store {
            return match chars.as_str() {
                "" => Some(Rule::Store(store, 2)),
                n @ ("1" | "2" | "3") => Some(Rule::Store(store, n.parse().ok()?)),
                _ => None,
            };
        }
        let (mut game, mut real) = (None, None);
        let mut rest = code;
        while !rest.is_empty() {
            let (what, more) = rest.split_at_checked(1)?;
            let digits = more
                .find(|c: char| !c.is_ascii_digit())
                .unwrap_or(more.len());
            let n: u32 = more[..digits].parse().ok()?;
            let slot = match what {
                "g" => &mut game,
                "r" => &mut real,
                _ => return None,
            };
            if slot.replace(n).is_some() {
                return None;
            }
            rest = &more[digits..];
        }
        Some(Rule::Wait {
            game: game.unwrap_or(0),
            real: real.unwrap_or(0),
        })
    }

    /// The same as written.
    pub(crate) fn code(self) -> String {
        match self {
            Rule::Store(store, level) => {
                let kind = match store {
                    Store::Shop => 'i',
                    Store::Chain => 'c',
                    Store::Bank => 'b',
                };
                format!("{kind}{level}")
            }
            Rule::Wait { game, real } => {
                let mut out = String::new();
                if game > 0 || real == 0 {
                    out.push_str(&format!("g{game}"));
                }
                if real > 0 {
                    out.push_str(&format!("r{real}"));
                }
                out
            }
            Rule::Unknown => "u".into(),
        }
    }

    /// Until it is there again (grey meanwhile): hours of the game, and
    /// real hours.
    fn lock(self) -> (u64, u64) {
        match self {
            Rule::Store(_, 1) => (4, 0),
            Rule::Store(..) => (12, 0),
            Rule::Wait { game, real } => (u64::from(game), u64::from(real)),
            Rule::Unknown => (24, 0),
        }
    }

    /// Until all of it is there again (its till full), when that is later.
    fn full(self) -> Option<(u64, u64)> {
        let Rule::Store(store, level) = self else {
            return None;
        };
        let hours = match store {
            Store::Shop => [72, 96, 192],
            Store::Chain => [48, 72, 144],
            Store::Bank => [48, 96, 288],
        };
        Some((hours[usize::from(level.clamp(1, 3)) - 1], 0))
    }
}

/// When it is: real time (Unix seconds), and how long the game went on in
/// all (milliseconds), where that is known.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Now {
    pub(crate) unix: u64,
    pub(crate) run: Option<u64>,
}

/// A place's timer: when it began, and how long it lasts; and the game's
/// count of the place's robberies as it began, where the game's count
/// started it (none: by hand, or kept before that was).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Timer {
    pub(crate) unix: u64,
    pub(crate) run: Option<u64>,
    pub(crate) rule: Rule,
    pub(crate) count: Option<u32>,
}

/// What a timer has to say now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Status {
    /// The place is not there yet: its sign is grey.
    pub(crate) grey: bool,
    /// Real seconds (of play, for the game's hours) until it is there again,
    /// and until all of it is; or how long ago it was had (no time known).
    pub(crate) back: Option<u64>,
    pub(crate) full: Option<u64>,
    pub(crate) ago: Option<u64>,
    /// Its countdown waits for the game's time, which stands now (the game
    /// paused, in its menus, or behind the page that paused it): it does
    /// not go on until the game does, and says so.
    pub(crate) waits: bool,
}

impl Timer {
    pub(crate) fn new(rule: Rule, now: Now) -> Timer {
        Timer {
            unix: now.unix,
            run: now.run,
            rule,
            count: None,
        }
    }

    /// Seconds of the game's clock since it began, and real ones.
    fn gone(&self, now: Now) -> (u64, u64) {
        let real = now.unix.saturating_sub(self.unix);
        let game = match (self.run, now.run) {
            (Some(from), Some(to)) => to.saturating_sub(from) * GAME_PER_REAL / 1000,
            // (Real time, as though the game went on all of it.)
            _ => real * GAME_PER_REAL,
        };
        (game, real)
    }

    /// Real seconds until `game` hours of the game and `real` real hours
    /// went by, both.
    fn left(&self, now: Now, (game, real): (u64, u64)) -> u64 {
        let (game_gone, real_gone) = self.gone(now);
        let of_game = (game * HOUR)
            .saturating_sub(game_gone)
            .div_ceil(GAME_PER_REAL);
        of_game.max((real * HOUR).saturating_sub(real_gone))
    }

    /// None: it is over.
    pub(crate) fn status(&self, now: Now) -> Option<Status> {
        let lock = self.left(now, self.rule.lock());
        if self.rule == Rule::Unknown {
            return (lock > 0).then(|| Status {
                grey: true,
                back: None,
                full: None,
                ago: Some(now.unix.saturating_sub(self.unix)),
                waits: false,
            });
        }
        let full = (self.rule.full())
            .map(|f| self.left(now, f))
            .filter(|&f| f > lock);
        (lock > 0 || full.is_some()).then_some(Status {
            grey: lock > 0,
            back: Some(lock).filter(|&l| l > 0),
            full,
            ago: None,
            waits: false,
        })
    }

    /// Whether a countdown of it waits for the game's time now: its hours
    /// of the game are further off than its real ones.
    fn by_game(&self, now: Now) -> bool {
        let (game_gone, real_gone) = self.gone(now);
        let waits = |(game, real): (u64, u64)| {
            let of_game = (game * HOUR)
                .saturating_sub(game_gone)
                .div_ceil(GAME_PER_REAL);
            of_game > 0 && of_game >= (real * HOUR).saturating_sub(real_gone)
        };
        self.rule != Rule::Unknown
            && (waits(self.rule.lock()) || self.rule.full().is_some_and(waits))
    }
}

/// The game's time is taken to stand once it did not move for so long
/// (it is seen to move many times a second while the game goes on).
const STANDS: Duration = Duration::from_secs(2);

/// Whether the time played (`run`, as `now_of` has it) stood still for
/// [`STANDS`] up to `at`, as `seen` last saw it move (kept up to date).
/// Where it is not known, the real time goes instead: it never stands.
fn stands(seen: &mut Option<(u64, Instant)>, run: Option<u64>, at: Instant) -> bool {
    let Some(run) = run else {
        *seen = None;
        return false;
    };
    match *seen {
        Some((was, since)) if was == run => at.duration_since(since) >= STANDS,
        _ => {
            *seen = Some((run, at));
            false
        }
    }
}

/// So long ago, to the second, as "2 h 05 min 00 s" or "12 s" (whole
/// seconds gone by).
fn lasts(secs: u64) -> String {
    match (secs / HOUR, secs % HOUR / 60, secs % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02} s"),
        (h, m, s) => format!("{h} h {m:02} min {s:02} s"),
    }
}

/// So long left, to the second, as "1 h 12 min 05 s", "3 min 09 s" or
/// "45 s" (a second begun counts: never "0 s").
fn left(secs: u64) -> String {
    let secs = secs.max(1);
    match (secs / HOUR, secs % HOUR / 60, secs % 60) {
        (0, 0, s) => format!("{s} s"),
        (0, m, s) => format!("{m} min {s:02} s"),
        (h, m, s) => format!("{h} h {m:02} min {s:02} s"),
    }
}

/// A countdown was told for the page: it is painted anew each second (at
/// [`tick`]) while the page shows.
static COUNTING: AtomicBool = AtomicBool::new(false);
/// The real second the page was last painted anew for its countdowns.
static COUNTED: AtomicU64 = AtomicU64::new(0);

/// What the card says of it, a line each: when it is there again, when all
/// of it is; or how long ago it was had. (Told while the page is painted:
/// a countdown has it painted anew each second.)
pub(crate) fn told(lang: Lang, status: &Status) -> Vec<String> {
    let say = |key: &str, time: String| checklist::word(lang, key).replace("{}", &time);
    let mut out = Vec::new();
    // (Waiting for the game's time, which stands: said after it, so that
    // it does not look stuck for nothing.)
    let waits = |line: String| {
        if status.waits {
            format!("{line} · {}", checklist::word(lang, "@cd_waits"))
        } else {
            line
        }
    };
    out.extend(status.back.map(|s| waits(say("@cd_back_in", left(s)))));
    out.extend(status.full.map(|s| waits(say("@cd_full_in", left(s)))));
    // Each timer goes on to the second: painted anew each second.
    if status.back.is_some() || status.full.is_some() || status.ago.is_some() {
        COUNTING.store(true, Ordering::Release);
    }
    out.extend(status.ago.map(|s| match s {
        0 => checklist::word(lang, "@cd_just").to_owned(),
        _ => say("@cd_ago", lasts(s)),
    }));
    out
}

/// The rule of `place`: its own, its layer's, or none known. A shop whose
/// English name is that of a brand at a place ("247 - Downtown") is one of
/// a chain.
pub(crate) fn rule_of(place: usize) -> Rule {
    let d = data();
    let p = &d.places[place];
    let rule = p.rule.or(d.layers[p.layer].rule).unwrap_or(Rule::Unknown);
    match rule {
        Rule::Store(Store::Shop, level) if named(Lang::En, p.key).0.contains(" - ") => {
            Rule::Store(Store::Chain, level)
        }
        _ => rule,
    }
}

/// Its places have timers.
pub(crate) fn repeats(place: usize) -> bool {
    let d = data();
    d.layers[d.places[place].layer].again
}

// ------------------------------------------------------------ kept

#[derive(Default)]
struct State {
    read: bool,
    /// The file is there and could not be read: it is not written this run.
    frozen: bool,
    timers: BTreeMap<usize, Timer>,
    /// How long the game went on before this run, in ms.
    base: u64,
    /// The time played as it was last written.
    written: Option<u64>,
    seen: Option<Seen>,
    /// The time played as last seen to move, and when (`stands`).
    moved: Option<(u64, Instant)>,
}

/// What is shown, made anew now and then: at [`REFRESH`], or sooner as a
/// place is there again (or all of it).
#[derive(Clone)]
struct Seen {
    until: Instant,
    status: Arc<BTreeMap<usize, Status>>,
    grey: Arc<HashSet<usize>>,
}

static STATE: Mutex<Option<State>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut State) -> T) -> T {
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let s = s.get_or_insert_with(State::default);
    if !s.read {
        s.read = true;
        match store::read(FILE) {
            Ok(bytes) => {
                let (base, timers) = parse(&String::from_utf8_lossy(&bytes));
                (s.base, s.timers) = (base, timers);
            }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => {
                tracing::warn!("timers: not read ({e}); not written this run");
                s.frozen = true;
            }
        }
    }
    f(s)
}

/// What the file says: the time played, and the timers by their places.
fn parse(text: &str) -> (u64, BTreeMap<usize, Timer>) {
    let mut base = 0;
    let mut timers = BTreeMap::new();
    for line in text.lines().filter(|l| !l.starts_with('#')) {
        let w: Vec<&str> = line.split_whitespace().collect();
        match w.as_slice() {
            ["run", n] => base = n.parse().unwrap_or(0),
            // (The game's count after the rule; older lines have none.)
            [key, unix, run, rule, count @ ..] if count.len() <= 1 => {
                let (Some(place), Ok(unix), Some(rule)) =
                    (super::place_of(key), unix.parse(), Rule::parse(rule))
                else {
                    continue;
                };
                let run = run.parse().ok();
                let count = count.first().and_then(|n| n.parse().ok());
                let timer = Timer {
                    unix,
                    run,
                    rule,
                    count,
                };
                timers.insert(place, timer);
            }
            _ => {}
        }
    }
    (base, timers)
}

fn text(run: u64, timers: &BTreeMap<usize, Timer>) -> String {
    let mut out = String::from(
        "# Timers of places robbed, kept on this PC only: run <ms the game went on>, then\r\n\
         # <place> <when, Unix seconds> <ms the game had gone on then, or -> <rule>\r\n\
         # [<the game's count of its robberies then, where that started it>]\r\n",
    );
    out.push_str(&format!("run {run}\r\n"));
    for (&place, t) in timers {
        let run = t.run.map_or_else(|| "-".to_owned(), |r| r.to_string());
        let key = data().places[place].key;
        let count = t.count.map_or_else(String::new, |n| format!(" {n}"));
        out.push_str(&format!(
            "{key} {} {run} {}{count}\r\n",
            t.unix,
            t.rule.code()
        ));
    }
    out
}

fn now_of(s: &State) -> Now {
    Now {
        unix: crate::now(),
        run: host().played_ms().map(|ms| s.base + ms),
    }
}

fn write(s: &mut State, now: Now) {
    if s.frozen {
        return;
    }
    let run = now.run.unwrap_or(s.base);
    s.written = Some(run);
    if let Err(e) = store::write(FILE, &text(run, &s.timers)) {
        tracing::warn!("timers: not written: {e}");
    }
}

/// The timers as text; None when they could not be read.
pub(crate) fn copy_text() -> Option<String> {
    with(|s| (!s.frozen).then(|| text(s.base, &s.timers)))
}

/// The timers are those of `copy`, in place of what there is. (The time
/// played goes on as it was: it is one for all of them.)
pub(crate) fn restore(copy: &str) {
    with(|s| {
        s.timers = parse(copy).1;
        s.seen = None;
        let now = now_of(s);
        write(s, now);
    });
}

/// What shows, made anew when it is old or `fresh` is asked for.
fn seen(s: &mut State, fresh: bool) -> Seen {
    if let Some(seen) = s
        .seen
        .as_ref()
        .filter(|v| !fresh && Instant::now() < v.until)
    {
        return seen.clone();
    }
    let now = now_of(s);
    let status: BTreeMap<usize, Status> = (s.timers.iter())
        .filter_map(|(&p, t)| Some((p, t.status(now)?)))
        .collect();
    let grey = (status.iter()).filter(|(_, v)| v.grey).map(|(&p, _)| p);
    let soonest = (status.values())
        .flat_map(|v| [v.back, v.full])
        .flatten()
        .min()
        .map_or(REFRESH, Duration::from_secs);
    let seen = Seen {
        until: Instant::now() + soonest.min(REFRESH),
        grey: Arc::new(grey.collect()),
        status: Arc::new(status),
    };
    s.seen = Some(seen.clone());
    seen
}

/// The page is to be made anew at the next [`tick`].
static SHOW_AGAIN: AtomicBool = AtomicBool::new(false);

/// What is shown changed: the lists are made anew, and the page at the next
/// [`tick`] (some 50 ms on). Not at once: a timer is pressed for while the
/// page is held (for its input), and making it anew would wait on it for
/// ever.
fn changed() {
    checklist::progress_changed();
    SHOW_AGAIN.store(true, Ordering::Release);
}

/// Whether the page is to be made anew, as [`changed`] asks; asking takes
/// it.
fn show_again() -> bool {
    SHOW_AGAIN.swap(false, Ordering::AcqRel)
}

/// The places whose signs are grey now.
pub(crate) fn grey() -> Arc<HashSet<usize>> {
    with(|s| seen(s, false).grey)
}

/// What the timer of `place` says now, to the second, if it has one (as it
/// is painted: no file is read, only the clocks).
pub(crate) fn status(place: usize) -> Option<Status> {
    with(|s| {
        let now = now_of(s);
        let stands = stands(&mut s.moved, now.run, Instant::now());
        let timer = s.timers.get(&place)?;
        let status = timer.status(now)?;
        Some(Status {
            waits: stands && timer.by_game(now),
            ..status
        })
    })
}

/// Whether pressing on `place` starts its timer (true) or takes it back;
/// None: it has none.
pub(crate) fn can(place: usize) -> Option<bool> {
    repeats(place).then(|| status(place).is_none())
}

/// Starts the timer of `place` (`on`), or takes it back.
pub(crate) fn set(place: usize, on: bool) {
    if !repeats(place) {
        return;
    }
    with(|s| {
        let now = now_of(s);
        if on {
            s.timers.insert(place, Timer::new(rule_of(place), now));
        } else {
            s.timers.remove(&place);
        }
        write(s, now);
        seen(s, true);
    });
    changed();
}

/// The game counted one more robbery of each of `places` (with its count
/// now): their timers start anew, and keep that count.
pub(crate) fn robbed(places: &[(usize, u32)]) {
    let places: Vec<(usize, u32)> = places
        .iter()
        .copied()
        .filter(|&(p, _)| repeats(p))
        .collect();
    if places.is_empty() {
        return;
    }
    with(|s| {
        let now = now_of(s);
        for &(p, count) in &places {
            let timer = Timer {
                count: Some(count),
                ..Timer::new(rule_of(p), now)
            };
            s.timers.insert(p, timer);
        }
        write(s, now);
        seen(s, true);
    });
    tracing::info!(
        n = places.len(),
        "timers: started as the game counted a robbery"
    );
    changed();
}

/// The game's counts of robberies as read now, of the places it counts
/// (`(place, count)`): a timer the game's count started where that count
/// is lower now goes (the robbery it was of is not in the save played: an
/// older one was loaded). Timers by hand, or kept without a count, stay.
/// The places whose timers went.
pub(crate) fn counted(counts: &[(usize, u32)]) -> Vec<usize> {
    let gone = with(|s| {
        let gone = dropped(&mut s.timers, counts);
        if !gone.is_empty() {
            let now = now_of(s);
            write(s, now);
            seen(s, true);
        }
        gone
    });
    if !gone.is_empty() {
        tracing::info!(
            n = gone.len(),
            "timers: let go, the game counts fewer robberies (an older save)"
        );
        changed();
    }
    gone
}

/// [`counted`] on `timers`.
fn dropped(timers: &mut BTreeMap<usize, Timer>, counts: &[(usize, u32)]) -> Vec<usize> {
    let gone: Vec<usize> = (counts.iter())
        .filter(|&&(p, n)| {
            timers
                .get(&p)
                .and_then(|t| t.count)
                .is_some_and(|was| n < was)
        })
        .map(|&(p, _)| p)
        .collect();
    for p in &gone {
        timers.remove(p);
    }
    gone
}

/// Now and then, while the program runs (the page not held): what shows is
/// made anew (the page too, its times going on), timers over are let go,
/// and the time the game went on is kept. A countdown on the page shown is
/// painted anew each second (only painted: nothing is read anew).
pub(crate) fn tick() {
    if !refresh() && crate::board_open_now() && COUNTING.load(Ordering::Acquire) {
        let second = crate::now();
        if COUNTED.swap(second, Ordering::AcqRel) != second {
            // (Told again as it is painted, while it still shows.)
            COUNTING.store(false, Ordering::Release);
            crate::show_board();
        }
    }
}

/// The part of [`tick`] at [`REFRESH`] (or as a place is there again):
/// whether the page was made anew.
fn refresh() -> bool {
    let (turned, shown) = with(|s| {
        if s.seen.as_ref().is_some_and(|v| Instant::now() < v.until) {
            return (false, false);
        }
        let was = s.seen.as_ref().map(|v| v.grey.clone());
        let now = now_of(s);
        let before = s.timers.len();
        s.timers.retain(|_, t| t.status(now).is_some());
        let run_moved = match (now.run, s.written) {
            (Some(run), Some(at)) => run.saturating_sub(at) >= KEEP_RUN,
            (Some(_), None) => true,
            _ => false,
        };
        if s.timers.len() != before || (run_moved && !s.timers.is_empty()) {
            write(s, now);
        }
        let seen = seen(s, true);
        let turned = was.is_some_and(|was| was != seen.grey);
        (turned, turned || !seen.status.is_empty())
    });
    if turned {
        checklist::progress_changed();
    }
    let again = show_again() | shown;
    if again {
        crate::refresh_board();
    }
    again
}

#[cfg(test)]
pub(crate) fn forget_for_tests() {
    *STATE.lock().unwrap_or_else(PoisonError::into_inner) = Some(State {
        read: true,
        frozen: true,
        ..State::default()
    });
}

/// `place`'s timer began so long ago: real seconds, and milliseconds of play.
#[cfg(test)]
pub(crate) fn began_for_tests(place: usize, real: u64, run: u64) {
    with(|s| {
        let now = now_of(s);
        let timer = Timer {
            unix: now.unix.saturating_sub(real),
            run: now.run.map(|r| r.saturating_sub(run)),
            rule: rule_of(place),
            count: None,
        };
        s.timers.insert(place, timer);
        seen(s, true);
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOUR_MS: u64 = 3_600_000;

    fn at(unix: u64, run: Option<u64>) -> Now {
        Now { unix, run }
    }

    /// A rule's timer, `real` seconds and `played` milliseconds after it began.
    fn after(rule: Rule, real: u64, played: Option<u64>) -> Option<Status> {
        let t = Timer::new(rule, at(1_000, played.map(|_| 50)));
        t.status(at(1_000 + real, played.map(|p| 50 + p)))
    }

    #[test]
    fn the_rules_read_and_write_alike() {
        for code in ["i1", "i2", "c3", "b2", "g48r4", "r8", "g24", "u"] {
            let rule = Rule::parse(code).unwrap();
            assert_eq!(rule.code(), code);
        }
        assert_eq!(Rule::parse("i"), Some(Rule::Store(Store::Shop, 2)));
        assert_eq!(Rule::parse("r8g48"), Some(Rule::Wait { game: 48, real: 8 }));
        for bad in ["", "x", "i4", "g", "g1g2", "u2", "c12"] {
            assert_eq!(Rule::parse(bad), None, "{bad}");
        }
    }

    #[test]
    fn stores_are_locked_down_then_full_again() {
        // 12 hours of the game are 72 minutes of play; 96 are 9.6 hours.
        let shop = Rule::Store(Store::Shop, 2);
        let s = after(shop, 0, Some(0)).unwrap();
        assert_eq!(
            (s.grey, s.back, s.full),
            (true, Some(72 * 60), Some(576 * 60))
        );
        let s = after(shop, 10_000, Some(72 * 60_000)).unwrap();
        assert_eq!((s.grey, s.back, s.full), (false, None, Some(504 * 60)));
        assert_eq!(after(shop, 0, Some(576 * 60_000)), None);
        // Minor: 4 hours, 24 minutes of play.
        let s = after(Rule::Store(Store::Chain, 1), 0, Some(0)).unwrap();
        assert_eq!((s.back, s.full), (Some(24 * 60), Some(288 * 60)));
        let s = after(Rule::Store(Store::Bank, 3), 0, Some(0)).unwrap();
        assert_eq!(s.full, Some(288 * 360));
        let s = after(Rule::Store(Store::Chain, 2), 0, Some(0)).unwrap();
        assert_eq!(s.full, Some(72 * 360));
    }

    #[test]
    fn both_times_must_go_by() {
        let compound = Rule::Wait { game: 48, real: 4 };
        // Two days of the game are 4.8 hours of play: those are longer.
        let s = after(compound, 0, Some(0)).unwrap();
        assert_eq!(s.back, Some(48 * 360));
        // Played all the time: the game's two days, a little later.
        let s = after(compound, 4 * HOUR, Some(4 * HOUR_MS)).unwrap();
        assert_eq!(s.back, Some(48 * 360 - 4 * HOUR));
        // Five real hours, but only one played: the game's days still.
        let s = after(compound, 5 * HOUR, Some(HOUR_MS)).unwrap();
        assert_eq!(s.back, Some(48 * 360 - HOUR));
        // The game's days played, the real hours not yet.
        let s = after(compound, HOUR, Some(5 * HOUR_MS)).unwrap();
        assert_eq!(s.back, Some(3 * HOUR));
        assert_eq!(after(compound, 5 * HOUR, Some(5 * HOUR_MS)), None);
        // A front: real hours alone.
        let front = Rule::Wait { game: 0, real: 8 };
        assert_eq!(after(front, 7 * HOUR, Some(0)).unwrap().back, Some(HOUR));
        assert_eq!(after(front, 8 * HOUR, Some(0)), None);
    }

    #[test]
    fn without_the_games_time_real_time_counts() {
        // 12 hours of the game in 72 real minutes, played or not.
        let shop = Rule::Store(Store::Shop, 2);
        let s = after(shop, 60 * 60, None).unwrap();
        assert_eq!(s.back, Some(12 * 60));
        assert!(after(shop, 72 * 60, None).is_some_and(|s| !s.grey));
        // With it, time the game did not go on does not count.
        assert_eq!(after(shop, 60 * 60, Some(0)).unwrap().back, Some(72 * 60));
        // Begun without it, ended with it: real time.
        let t = Timer::new(shop, at(1_000, None));
        assert_eq!(
            t.status(at(1_000 + 3600, Some(0))).unwrap().back,
            Some(12 * 60)
        );
    }

    #[test]
    fn what_has_no_time_tells_how_long_ago() {
        let s = after(Rule::Unknown, 2 * HOUR + 5 * 60, None).unwrap();
        assert_eq!((s.grey, s.back, s.ago), (true, None, Some(2 * HOUR + 300)));
        assert_eq!(told(Lang::Pl, &s), ["Obrabowane 2 h 05 min 00 s temu"]);
        // A day of the game: 2.4 hours of play.
        assert!(after(Rule::Unknown, 9 * HOUR, Some(2 * HOUR_MS)).is_some());
        assert_eq!(after(Rule::Unknown, 9 * HOUR, Some(144 * 60_000)), None);
    }

    #[test]
    fn what_has_no_time_is_grey_from_the_first() {
        // Pressed for just now, the game's time standing (its page open)
        // or not known.
        for run in [Some(34_752), None] {
            let t = Timer::new(Rule::Unknown, at(1_797_689_158, run));
            let s = t.status(at(1_797_689_158, run)).unwrap();
            assert_eq!((s.grey, s.back, s.ago), (true, None, Some(0)));
            assert_eq!(told(Lang::Pl, &s), ["Obrabowane przed chwilą"]);
        }
        // The game stood all the while: the real time is told.
        let t = Timer::new(Rule::Unknown, at(1_000, Some(5)));
        let s = t.status(at(1_000 + 300, Some(5))).unwrap();
        assert_eq!(told(Lang::Pl, &s), ["Obrabowane 5 min 00 s temu"]);
        assert_eq!(told(Lang::En, &s), ["Robbed 5 min 00 s ago"]);
    }

    #[test]
    fn a_line_kept_reads_as_its_place() {
        let line = "native_world_entity_064a2966102e598c 1797689158 34752 u";
        let (base, timers) = parse(&format!("run 34752\r\n{line}\r\n"));
        assert_eq!(base, 34_752);
        let atm = super::super::place_of("native_world_entity_064a2966102e598c").unwrap();
        assert!(repeats(atm));
        assert_eq!(rule_of(atm), Rule::Unknown);
        let timer = Timer {
            unix: 1_797_689_158,
            run: Some(34_752),
            rule: Rule::Unknown,
            count: None,
        };
        assert_eq!(timers, BTreeMap::from([(atm, timer)]));
        assert!(text(34_752, &timers).lines().any(|l| l == line));
        let now = at(1_797_689_158, Some(34_752));
        assert!(timer.status(now).is_some_and(|s| s.grey));
    }

    /// The game's time stands (paused, behind the page that paused it):
    /// a countdown of the game's hours says it waits; one of real hours
    /// left (further off), how long ago, and one where the game's time is
    /// not known (the real time goes) do not.
    #[test]
    fn a_countdown_says_it_waits_for_the_game() {
        let t0 = Instant::now();
        let mut seen = None;
        assert!(!stands(&mut seen, Some(5_000), t0));
        assert!(!stands(&mut seen, Some(5_000), t0 + Duration::from_secs(1)));
        assert!(stands(&mut seen, Some(5_000), t0 + STANDS));
        // It goes on again: at once not standing.
        assert!(!stands(&mut seen, Some(5_016), t0 + STANDS * 2));
        assert!(!stands(
            &mut seen,
            Some(5_016),
            t0 + STANDS * 2 + Duration::from_secs(1)
        ));
        assert!(!stands(&mut seen, None, t0 + STANDS * 9));
        assert_eq!(seen, None);
        let now = at(1_000, Some(50));
        let shop = Timer::new(Rule::Store(Store::Shop, 2), now);
        assert!(shop.by_game(now));
        let ops = Timer::new(Rule::Wait { game: 48, real: 4 }, now);
        assert!(ops.by_game(now));
        // Four real hours further off than what is left of the game's.
        let later = at(1_000 + 10, Some(50 + 47 * HOUR_MS / 10));
        assert!(!ops.by_game(later));
        let real = Timer::new(Rule::Wait { game: 0, real: 4 }, now);
        assert!(!real.by_game(now));
        assert!(!Timer::new(Rule::Unknown, now).by_game(now));
        let s = Status {
            waits: true,
            ..shop.status(now).unwrap()
        };
        let told_pl = told(Lang::Pl, &s);
        assert_eq!(told_pl[0], "Wraca za 1 h 12 min 00 s · czeka: gra stoi");
        assert!(told_pl[1].ends_with(" · czeka: gra stoi"));
        let s = shop.status(now).unwrap();
        assert_eq!(told(Lang::Pl, &s)[0], "Wraca za 1 h 12 min 00 s");
        for lang in Lang::ALL {
            let word = checklist::word(lang, "@cd_waits");
            assert!(!word.is_empty() && !word.starts_with('@'), "{lang:?}");
        }
    }

    #[test]
    fn the_card_says_when() {
        let s = after(Rule::Store(Store::Shop, 2), 0, Some(0)).unwrap();
        assert_eq!(
            told(Lang::Pl, &s),
            ["Wraca za 1 h 12 min 00 s", "Pełny łup za 9 h 36 min 00 s"]
        );
        // Seconds of play later: the countdown to the second.
        let s = after(Rule::Store(Store::Shop, 2), 0, Some(55_000)).unwrap();
        assert_eq!(
            told(Lang::Pl, &s),
            ["Wraca za 1 h 11 min 05 s", "Pełny łup za 9 h 35 min 05 s"]
        );
        assert_eq!(left(45), "45 s");
        assert_eq!(left(3 * 60 + 9), "3 min 09 s");
        assert_eq!(left(60), "1 min 00 s");
        assert_eq!(left(HOUR + 12 * 60 + 5), "1 h 12 min 05 s");
        assert_eq!(left(0), "1 s");
        // A part of a second of the game's time left still counts.
        let s = after(Rule::Store(Store::Shop, 1), 0, Some(24 * 60_000 - 1)).unwrap();
        assert_eq!(told(Lang::En, &s)[0], "Back in 1 s");
        // How long ago: to the second too.
        assert_eq!(lasts(59), "59 s");
        assert_eq!(lasts(3600), "1 h 00 min 00 s");
        assert_eq!(lasts(3661), "1 h 01 min 01 s");
        assert_eq!(lasts(20 * 60 + 7), "20 min 07 s");
        for lang in Lang::ALL {
            for key in ["@cd_back_in", "@cd_full_in", "@cd_ago"] {
                assert!(checklist::word(lang, key).contains("{}"), "{lang:?} {key}");
            }
            for key in ["@cd_mark", "@cd_clear", "@cd_just"] {
                assert!(!checklist::word(lang, key).is_empty(), "{lang:?} {key}");
            }
        }
    }

    #[test]
    fn the_file_reads_as_written() {
        let d = data();
        let of = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        let mut timers = BTreeMap::new();
        let shop = Timer {
            unix: 1_766_000_000,
            run: Some(1_234_567),
            rule: Rule::Store(Store::Chain, 2),
            count: Some(3),
        };
        let atm = Timer {
            unix: 1_766_000_100,
            run: None,
            rule: Rule::Unknown,
            count: None,
        };
        timers.insert(of("stickups"), shop);
        timers.insert(of("atms"), atm);
        let written = text(9_876_543, &timers);
        assert!(written.lines().all(|l| !l.ends_with(' ')));
        assert_eq!(parse(&written), (9_876_543, timers));
        // What is not a place, or not a rule, is passed over.
        let (_, read) = parse("run 5\r\nnowhere 1 2 i2\r\nnative_catalog_aaea8947 1 - z\r\n");
        assert!(read.is_empty());
        // A line with the game's count, and one kept before there was any.
        let key = d.places[of("stickups")].key;
        let (_, read) = parse(&format!("run 5\r\n{key} 1 2 i2 7\r\n"));
        assert_eq!(read[&of("stickups")].count, Some(7));
        let (_, read) = parse(&format!("run 5\r\n{key} 1 2 i2\r\n"));
        assert_eq!(read[&of("stickups")].count, None);
        let (_, read) = parse(&format!("run 5\r\n{key} 1 2 i2 7 8\r\n"));
        assert!(read.is_empty());
    }

    /// An older save loaded, the game counts fewer robberies of a place
    /// than as its timer began: the timer goes. As many or more, or a timer
    /// with no count (by hand, kept before), or a place not counted: it
    /// stays.
    #[test]
    fn a_timer_goes_where_the_game_counts_fewer() {
        let d = data();
        let start = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        let (a, b, c, e) = (
            start("stickups"),
            start("stickups") + 1,
            start("atms"),
            start("banks"),
        );
        let timer = |count| Timer {
            count,
            ..Timer::new(Rule::Store(Store::Bank, 2), at(1_000, Some(5)))
        };
        let mut timers = BTreeMap::from([
            (a, timer(Some(3))),
            (b, timer(Some(3))),
            (c, timer(None)),
            (e, timer(Some(1))),
        ]);
        let gone = dropped(&mut timers, &[(a, 2), (b, 3), (c, 0)]);
        assert_eq!(gone, [a]);
        assert_eq!(timers.keys().copied().collect::<Vec<_>>(), {
            let mut kept = vec![b, c, e];
            kept.sort_unstable();
            kept
        });
        // Never robbed in the save loaded: none counted, the timer goes.
        assert_eq!(dropped(&mut timers, &[(e, 0), (b, 4)]), [e]);
        assert!(dropped(&mut timers, &[]).is_empty());
        assert_eq!(timers.len(), 2);
    }

    #[test]
    fn the_layers_have_their_rules() {
        let d = data();
        let layer = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap();
        let first = |key: &str| layer(key).places.start;
        let named = |key: &str, name: &str| {
            (layer(key).places.clone())
                .find(|&p| super::super::named(Lang::En, d.places[p].key).0 == name)
                .unwrap()
        };
        assert_eq!(
            rule_of(named("stickups", "247 - Downtown")),
            Rule::Store(Store::Chain, 2)
        );
        assert_eq!(
            rule_of(named("stickups", "Quick Picks Mini Mart")),
            Rule::Store(Store::Shop, 2)
        );
        assert_eq!(rule_of(first("banks")), Rule::Store(Store::Bank, 2));
        assert_eq!(rule_of(first("payday")), Rule::Store(Store::Bank, 2));
        assert_eq!(rule_of(first("gangs")), Rule::Wait { game: 48, real: 4 });
        assert_eq!(rule_of(first("atms")), Rule::Unknown);
        for key in ["stickups", "banks", "payday", "smash", "gangs", "atms"] {
            assert!(layer(key).again, "{key}");
        }
        assert!(!repeats(first("flamingos")));
    }
}
