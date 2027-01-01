//! What rose of the checklist as the game told it: a notice for each line
//! that went up, today's count and the best day's, and what the last
//! session did (shown at the next start, once).
//!
//! Only what the game reads counts: the user's own ticks move nothing here.
//! Kept in the mod's own file, as `tally.txt`; nothing leaves the PC.

use std::collections::BTreeMap;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Unit, goals, store, whole};

/// The name it is kept as.
const FILE: &str = "tally.txt";
/// So many days are kept (the best one always).
const DAYS: usize = 120;

/// A line that went up.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Rose {
    pub(crate) key: &'static str,
    /// How many it has now, and of how many: the game's need until it is
    /// met, then all there are.
    pub(crate) have: u32,
    pub(crate) of: u32,
    /// By how many it went up.
    pub(crate) by: u32,
    /// Its need was met, or its last one found, by this rise.
    pub(crate) whole: bool,
    /// The lines with all their things now, and how many lines there are.
    pub(crate) lines: (usize, usize),
    /// Today's count with this one, and the best day's.
    pub(crate) today: u32,
    pub(crate) best: u32,
    /// Today is the best day now, and it was not told yet today.
    pub(crate) best_now: bool,
}

/// What one session did.
#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct Session {
    /// When it began and when it was last seen (Unix seconds).
    pub(crate) start: u64,
    pub(crate) end: u64,
    /// Things done, and achievements unlocked.
    pub(crate) things: u32,
    pub(crate) unlocked: u32,
    /// The game's percent as it began and now.
    pub(crate) from: f32,
    pub(crate) to: f32,
    /// What went up the most, by line.
    pub(crate) lines: BTreeMap<String, u32>,
}

impl Session {
    /// Something was done in it.
    pub(crate) fn any(&self) -> bool {
        self.things > 0 || self.unlocked > 0
    }

    /// Its lines, most first.
    pub(crate) fn most(&self) -> Vec<(&str, u32)> {
        let mut all: Vec<(&str, u32)> = self.lines.iter().map(|(k, &n)| (k.as_str(), n)).collect();
        all.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(b.0)));
        all
    }
}

/// So long after the first look at a save that lacked something, the looks
/// after it still take their counts as there from before.
const SETTLING: Duration = Duration::from_secs(40);

#[derive(Default)]
struct Tally {
    read: bool,
    /// The file is there and could not be read: it is not written this run,
    /// so that the days in it are not lost.
    frozen: bool,
    /// Until when what the game tells is still what the save had: its
    /// first look did not find all of it (None: all was found).
    settling: Option<Instant>,
    /// Each line's count when the game last told (None: not since a save was
    /// loaded).
    seen: Option<BTreeMap<&'static str, u32>>,
    /// Things done by day ("2026-12-18").
    days: BTreeMap<String, u32>,
    /// The day the best day was last told of.
    told_best: String,
    /// This session, and the one before (until it was shown).
    now: Session,
    last: Option<Session>,
    last_shown: bool,
    /// When it was last written (Unix seconds).
    written: u64,
    /// The whole game's percent was taken since the mod started.
    pct_set: bool,
}

static TALLY: Mutex<Option<Tally>> = Mutex::new(None);

fn with<T>(f: impl FnOnce(&mut Tally) -> T) -> T {
    let mut t = TALLY.lock().unwrap_or_else(PoisonError::into_inner);
    let t = t.get_or_insert_with(Tally::default);
    if !t.read {
        t.read = true;
        let (text, frozen) = text_from(store::read(FILE));
        t.frozen = frozen;
        let (days, told_best, last) = parse(&text);
        t.days = days;
        t.told_best = told_best;
        t.last = last.filter(Session::any);
    }
    f(t)
}

/// The text in what was read, and whether the file must not be written:
/// only a missing file means there is nothing yet.
fn text_from(read: std::io::Result<Vec<u8>>) -> (String, bool) {
    match read {
        Ok(bytes) => (String::from_utf8_lossy(&bytes).into_owned(), false),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => (String::new(), false),
        Err(e) => {
            tracing::warn!("tally: not read ({e}); not written this run");
            (String::new(), true)
        }
    }
}

/// What the file says: the days, the day the best was told, the session.
fn parse(text: &str) -> (BTreeMap<String, u32>, String, Option<Session>) {
    let mut days = BTreeMap::new();
    let mut told = String::new();
    let mut session: Option<Session> = None;
    let mut shown = false;
    for line in text.lines() {
        let mut w = line.split_whitespace();
        match (w.next(), w.next(), w.next()) {
            (Some("day"), Some(day), Some(n)) => {
                if let Ok(n) = n.parse() {
                    days.insert(day.to_owned(), n);
                }
            }
            (Some("best"), Some(day), _) => day.clone_into(&mut told),
            (Some("shown"), ..) => shown = true,
            (Some("session"), Some(start), Some(end)) => {
                let n = |s: Option<&str>| s.and_then(|s| s.parse::<f32>().ok()).unwrap_or(0.0);
                let rest: Vec<&str> = w.collect();
                session = Some(Session {
                    start: start.parse().unwrap_or(0),
                    end: end.parse().unwrap_or(0),
                    things: n(rest.first().copied()) as u32,
                    unlocked: n(rest.get(1).copied()) as u32,
                    from: n(rest.get(2).copied()),
                    to: n(rest.get(3).copied()),
                    lines: BTreeMap::new(),
                });
            }
            (Some("line"), Some(key), Some(n)) => {
                if let (Some(s), Ok(n)) = (&mut session, n.parse()) {
                    s.lines.insert(key.to_owned(), n);
                }
            }
            _ => {}
        }
    }
    (days, told, session.filter(|_| !shown))
}

/// The file's text: the days, and the session that is (or the one before,
/// while this one did nothing yet), with whether it was shown.
fn text(t: &Tally) -> String {
    let mut out = String::new();
    let best = best_of(&t.days);
    let keep = t.days.len().saturating_sub(DAYS);
    for (i, (day, n)) in t.days.iter().enumerate() {
        if i >= keep || *n == best {
            out.push_str(&format!("day {day} {n}\r\n"));
        }
    }
    if !t.told_best.is_empty() {
        out.push_str(&format!("best {}\r\n", t.told_best));
    }
    let (s, shown) = if t.now.any() {
        (Some(&t.now), false)
    } else {
        (t.last.as_ref(), t.last_shown)
    };
    if let Some(s) = s {
        out.push_str(&format!(
            "session {} {} {} {} {:.2} {:.2}\r\n",
            s.start, s.end, s.things, s.unlocked, s.from, s.to
        ));
        for (key, n) in &s.lines {
            out.push_str(&format!("line {key} {n}\r\n"));
        }
        if shown {
            out.push_str("shown\r\n");
        }
    }
    out
}

fn best_of(days: &BTreeMap<String, u32>) -> u32 {
    days.values().copied().max().unwrap_or(0)
}

fn write(t: &mut Tally, now: u64) {
    t.written = now;
    if t.frozen {
        return;
    }
    if let Err(e) = store::write(FILE, &text(t)) {
        tracing::warn!("tally: not written: {e}");
    }
}

/// Today, by the PC's clock ("2026-12-18").
fn today() -> String {
    let local = super::super::now() as i64 + super::super::local_offset();
    let (y, m, d) = super::super::civil_from_days(local.div_euclid(86_400));
    format!("{y}-{m:02}-{d:02}")
}

/// The counts as they are now, by line.
fn counts() -> BTreeMap<&'static str, u32> {
    goals().0.iter().map(|g| (g.line.key, g.have)).collect()
}

/// All of the save was found: what the game tells more from now on is done
/// from now on.
pub(crate) fn settled() -> bool {
    with(|t| t.seen.is_some() && t.settling.is_none())
}

/// The game told its counts: what rose since it last told, each line with
/// what the notice shows. Nothing the first time after a save is loaded,
/// nor (for a while) until all of it was found (`whole`): what a later look
/// adds to the first was in the save, not done since.
pub(crate) fn told(all_found: bool) -> Vec<Rose> {
    told_at(all_found, Instant::now())
}

fn told_at(all_found: bool, at: Instant) -> Vec<Rose> {
    let now = super::super::now();
    with(|t| {
        // (Taken here, so a tick made meanwhile is not lost.)
        let (goals, _) = goals();
        if t.seen.is_none() {
            t.settling = (!all_found).then_some(at + SETTLING);
        }
        // (The looks after a first one that lacked something, until one
        // finds all of it or the while is over: taken as the first.)
        let settling = t.settling.is_some_and(|until| at < until);
        if all_found || !settling {
            t.settling = None;
        }
        let Some(seen) = t.seen.as_ref().filter(|_| !settling) else {
            t.seen = Some(goals.iter().map(|g| (g.line.key, g.have)).collect());
            if t.now.start == 0 {
                t.now.start = now;
            }
            // From here: what was gained before (another save) is kept.
            let p = whole().percent;
            let gained = if t.pct_set {
                (t.now.to - t.now.from).max(0.0)
            } else {
                0.0
            };
            (t.now.from, t.now.to, t.pct_set) = (p - gained, p, true);
            return Vec::new();
        };
        let lines = (goals.iter().filter(|g| g.all_done()).count(), goals.len());
        let mut rose = Vec::new();
        let mut things = 0;
        for g in &goals {
            let was = seen.get(g.line.key).copied().unwrap_or(g.have);
            if g.have <= was {
                continue;
            }
            let crossed = |at: u32| was < at && g.have >= at;
            let whole = crossed(g.line.need) || crossed(g.line.all);
            let by = match g.line.unit {
                Unit::Things => g.have - was,
                // (Money is one thing, when its need is met.)
                Unit::Dollars => u32::from(whole),
            };
            things += by;
            if by > 0 {
                *t.now.lines.entry(g.line.key.to_owned()).or_default() += by;
            }
            if g.line.unit == Unit::Things || whole {
                rose.push(Rose {
                    key: g.line.key,
                    have: g.have,
                    of: if g.done() { g.line.all } else { g.line.need },
                    by,
                    whole,
                    lines,
                    today: 0,
                    best: 0,
                    best_now: false,
                });
            }
        }
        // (The most each line was at: a count gone down for a while and back
        // is not counted again.)
        let highest = goals
            .iter()
            .map(|g| {
                (
                    g.line.key,
                    g.have.max(seen.get(g.line.key).copied().unwrap_or(0)),
                )
            })
            .collect();
        t.seen = Some(highest);
        let day = today();
        let best_before = (t.days.iter())
            .filter(|(d, _)| **d != day)
            .map(|(_, &n)| n)
            .max()
            .unwrap_or(0);
        let today = t.days.entry(day.clone()).or_default();
        *today += things;
        let today = *today;
        let best_now = things > 0 && best_before > 0 && today > best_before && t.told_best != day;
        if best_now {
            t.told_best = day;
        }
        let best = best_before.max(today);
        for (i, r) in rose.iter_mut().enumerate() {
            r.today = today;
            r.best = best;
            r.best_now = best_now && i == 0;
        }
        if things > 0 {
            t.now.things += things;
            t.now.to = whole().percent;
        }
        if t.now.start == 0 {
            t.now.start = now;
        }
        t.now.end = now;
        // Written as it changes, and else now and then (the session's end).
        if things > 0 || (t.now.any() && now >= t.written + 120) {
            write(t, now);
        }
        rose
    })
}

/// The user ticked something: it is not counted, but not told later either.
pub(crate) fn ticked() {
    with(|t| {
        if t.seen.is_some() {
            t.seen = Some(counts());
        }
    });
}

/// Another save is loaded: its counts are not this one's.
pub(crate) fn forget() {
    with(|t| (t.seen, t.settling) = (None, None));
}

/// An achievement was unlocked.
pub(crate) fn unlocked() {
    let now = super::super::now();
    with(|t| {
        t.now.unlocked += 1;
        if t.now.start == 0 {
            t.now.start = now;
        }
        t.now.end = now;
        write(t, now);
    });
}

/// The session before this one, if it did something and was not shown yet.
pub(crate) fn last_session() -> Option<Session> {
    with(|t| t.last.clone().filter(|_| !t.last_shown))
}

/// The session before was shown: not again.
pub(crate) fn shown() {
    let now = super::super::now();
    with(|t| {
        if t.last.is_some() && !t.last_shown {
            t.last_shown = true;
            write(t, now);
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_file_reads_back() {
        let mut t = Tally {
            read: true,
            ..Tally::default()
        };
        t.days.insert("2026-12-17".into(), 12);
        t.days.insert("2026-12-18".into(), 7);
        t.told_best = "2026-12-17".into();
        t.now = Session {
            start: 100,
            end: 8140,
            things: 23,
            unlocked: 2,
            from: 41.5,
            to: 42.9,
            lines: [("doubloons".to_owned(), 6), ("animals".to_owned(), 9)].into(),
        };
        let (days, told, session) = parse(&text(&t));
        assert_eq!(days, t.days);
        assert_eq!(told, "2026-12-17");
        let s = session.unwrap();
        assert_eq!((s.things, s.unlocked, s.start, s.end), (23, 2, 100, 8140));
        assert_eq!(s.most()[0], ("animals", 9));
        assert!((s.to - 42.9).abs() < 0.01);
    }

    #[test]
    fn a_shown_session_is_not_shown_again() {
        let mut t = Tally {
            read: true,
            ..Tally::default()
        };
        t.last = Some(Session {
            things: 3,
            ..Session::default()
        });
        t.last_shown = true;
        let (_, _, session) = parse(&text(&t));
        assert!(session.is_none());
    }

    /// Only a missing file is an empty tally: one that could not be read
    /// is not written over (its days would be lost).
    #[test]
    fn a_file_not_read_is_not_written_over() {
        use std::io::{Error, ErrorKind};
        let text = "day 2026-12-18 7\r\n";
        assert_eq!(
            text_from(Ok(text.as_bytes().to_vec())),
            (text.to_owned(), false)
        );
        let none = text_from(Err(Error::from(ErrorKind::NotFound)));
        assert_eq!(none, (String::new(), false));
        let locked = text_from(Err(Error::from(ErrorKind::PermissionDenied)));
        assert_eq!(locked, (String::new(), true));
    }

    /// What a later look at a save adds to a first one that lacked some of
    /// it was in the save: not told as done, nor counted for the day. What
    /// is done after that is.
    #[test]
    fn what_a_save_had_is_not_told_as_done_now() {
        use super::super::{Reading, set_for_tests, shares_for_tests};
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let has = |percent: f32| {
            let counts = shares_for_tests(&[("waink", percent)]);
            set_for_tests(Some(counts), &[], Reading::Done);
        };
        let start = Instant::now();
        let after = |secs: u64| start + Duration::from_secs(secs);
        let things = || with(|t| t.now.things);
        // A first look that lacked something, then all of it: none told.
        forget();
        let before = things();
        has(20.0);
        assert!(told_at(false, start).is_empty());
        has(30.0);
        assert!(told_at(false, after(3)).is_empty());
        has(40.0);
        assert!(told_at(true, after(6)).is_empty());
        assert_eq!(things(), before);
        // Done since: told, by how many.
        has(60.0);
        let rose = told_at(true, after(9));
        assert_eq!(rose.len(), 1);
        assert_eq!((rose[0].key, rose[0].by, rose[0].have), ("waink", 20, 60));
        assert_eq!(things(), before + 20);
        // A first look that found all: what rises next is told at once.
        forget();
        has(20.0);
        assert!(told_at(true, start).is_empty());
        has(25.0);
        assert_eq!(told_at(false, after(1)).len(), 1);
        // Never all of it (a new game has no missions done): after a while
        // what rises is told all the same.
        forget();
        has(20.0);
        assert!(told_at(false, start).is_empty());
        has(30.0);
        let late = start + SETTLING + Duration::from_secs(1);
        assert_eq!(told_at(false, late).len(), 1);
        forget();
        set_for_tests(None, &[], Reading::Never);
    }
}
