//! The copies of the progress: a file each, in a folder of their own beside
//! the mod's file, so that what happens to that one does not happen to them.
//!
//! Each profile has copies of its own: one of each of the last days played
//! (made anew as that day goes on), those the user made, and what there was
//! before something took its place (a copy brought back, a file imported,
//! ticks fitted to a save). A copy begins with the sum of all that follows,
//! so that one that is damaged, or was written in part, is known and left
//! alone.

use super::carry::Carried;
use super::*;

const FOLDER: &str = "backups";
/// The first line's beginning; the sum follows.
const KNOWN: &str = "; Local-Interactive backup 1 ";
const ABOUT: &str = "\
; Your progress, ticks, map filter, filter sets and notes as they were then.
; To have them back, choose this copy in the mod's settings. Changed by hand it is not read.
";
/// Larger than any of ours.
const MOST: u64 = 16 * 1024 * 1024;

/// How many days have a copy, and how many of the others are kept.
const DAYS: usize = 5;
const BY_HAND: usize = 5;
const BEFORE: usize = 3;
const DAY: u64 = 86_400;
/// How long after a change the day's copy is made anew.
const AFTER: Duration = Duration::from_secs(60);

/// What a copy was made for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// The day's, by itself.
    Day,
    /// The user asked for it.
    Hand,
    /// Something was about to take the place of what there was.
    Before,
}

impl Kind {
    const ALL: [Kind; 3] = [Kind::Day, Kind::Hand, Kind::Before];

    fn name(self) -> &'static str {
        match self {
            Kind::Day => "day",
            Kind::Hand => "hand",
            Kind::Before => "before",
        }
    }

    /// The key of what it is called in the settings.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Kind::Day => "@copy_day",
            Kind::Hand => "@copy_hand",
            Kind::Before => "@copy_before",
        }
    }
}

/// One of them, by its name (`1-20261231-183000-day.txt`).
#[derive(Debug, Clone, PartialEq, Eq)]
struct Made {
    path: PathBuf,
    profile: u32,
    /// When it was made: the local time, read as UTC. No two of a profile
    /// have the same.
    at: u64,
    kind: Kind,
}

fn name_of(profile: u32, at: u64, kind: Kind) -> String {
    format!("{profile}-{}-{}.txt", stamp_at(at as i64), kind.name())
}

fn named(path: PathBuf) -> Option<Made> {
    let name = path.file_name()?.to_str()?.strip_suffix(".txt")?;
    let (profile, rest) = name.split_once('-')?;
    let (stamp, kind) = rest.rsplit_once('-')?;
    let (profile, at) = (profile.parse().ok()?, stamp_time(stamp)?);
    let kind = Kind::ALL.into_iter().find(|k| k.name() == kind)?;
    Some(Made {
        path,
        profile,
        at,
        kind,
    })
}

/// Those of `profile` in `dir`, the newest first.
fn all_in(dir: &Path, profile: u32) -> Vec<Made> {
    let mut all: Vec<Made> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| named(e.path()))
        .filter(|c| c.profile == profile)
        .collect();
    all.sort_by_key(|c| std::cmp::Reverse(c.at));
    all
}

fn folder() -> Option<PathBuf> {
    carry::folder().map(|f| f.join(FOLDER))
}

// ------------------------------------------------------------ what is in one

/// FNV-1a, 64 bits.
fn sum(bytes: &[u8]) -> u64 {
    bytes.iter().fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3)
    })
}

fn text_of(what: &Carried) -> String {
    let mut parts = Vec::new();
    let mut put = |name: &str, text: Option<String>| {
        parts.extend(text.map(|text| (name.to_owned(), text)));
    };
    put(FILE, what.progress.as_ref().map(format_file));
    put(checklist::FILE, what.ticks.clone());
    put(own::COPY, what.mine.clone());
    let body = store::whole(ABOUT, &parts);
    format!("{KNOWN}{:016x}\n{body}", sum(body.as_bytes()))
}

/// What a copy's `text` has; None: it is none of ours, or not whole.
fn what_in(text: &str) -> Option<Carried> {
    let (first, body) = text.split_once('\n')?;
    let of = first.strip_prefix(KNOWN)?;
    (of == format!("{:016x}", sum(body.as_bytes()))).then(|| carry::in_parts(body))?
}

fn read(path: &Path) -> Option<Carried> {
    let fits = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST);
    let bytes = fits.then(|| std::fs::read(path).ok()).flatten()?;
    what_in(std::str::from_utf8(&bytes).ok()?)
}

/// What there is now; None: some of it could not be read this run, and a
/// copy would be without it.
fn now_is() -> Option<Carried> {
    let progress = {
        let mut state = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        let kept = loaded(&mut state).clone();
        (!state.frozen).then_some(kept)
    };
    // (Damaged achievements do not keep the rest from being copied, nor a
    // copy from being put in their place.)
    let progress = progress.or_else(|| read_kept(FILE).ok());
    Some(Carried {
        progress,
        ticks: Some(checklist::copy_whole()?),
        mine: Some(own::copy_whole()?),
    })
}

/// What is told of one, and by which two are known to have the same.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Info {
    /// All of it; and without the map's choices, which change often and are
    /// not progress.
    all: u64,
    progress: u64,
    unlocked: usize,
    ticks: usize,
    empty: bool,
}

fn info_of(what: &Carried) -> Info {
    let ticks = what.ticks.as_deref().map(checklist::all_in);
    let got = what.progress.as_ref().map(format_file);
    let of = |choices: bool| {
        let ticks = ticks.as_ref().map(|all| {
            all.iter()
                .filter(|(key, _)| choices || checklist::of_a_save(key))
                .collect::<Vec<_>>()
        });
        sum(format!("{got:?}\n{ticks:?}\n{:?}", what.mine).as_bytes())
    };
    let count = |is: fn(&str) -> bool| {
        let all = ticks.iter().flatten();
        all.filter(|(key, _)| is(key)).count()
    };
    let mine = what.mine.iter().flat_map(|m| m.lines());
    Info {
        all: of(true),
        progress: of(false),
        unlocked: (what.progress.iter().flatten())
            .filter(|(_, got)| got.unlocked())
            .count(),
        ticks: count(checklist::is_tick),
        empty: what.progress.as_ref().is_none_or(Progress::is_empty)
            && count(checklist::of_a_save) == 0
            && mine.filter(|l| !l.starts_with('#')).count() == 0,
    }
}

/// How long a file is and when it was written: read again once it is another.
type Version = (u64, Option<SystemTime>);

/// What the files looked through had (None: damaged).
static SEEN: Mutex<BTreeMap<PathBuf, (Version, Option<Info>)>> = Mutex::new(BTreeMap::new());

fn info(copy: &Made) -> Option<Info> {
    let meta = std::fs::metadata(&copy.path).ok()?;
    let version = (meta.len(), meta.modified().ok());
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((of, info)) = seen.get(&copy.path)
        && *of == version
    {
        return *info;
    }
    let info = read(&copy.path).map(|what| info_of(&what));
    if info.is_none() {
        tracing::warn!(copy = %copy.path.display(), "copies: damaged, left alone");
    }
    seen.retain(|path, _| path.exists());
    seen.insert(copy.path.clone(), (version, info));
    info
}

// ---------------------------------------------------------------- made, gone

/// One at a time.
static FILES: Mutex<()> = Mutex::new(());

/// Writes `what` as a copy made at `now`; when it says it was made. It is
/// there whole, or not at all, and only then do older ones go.
fn put(dir: &Path, profile: u32, kind: Kind, what: &Carried, now: u64) -> Option<u64> {
    let _one = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    let there = all_in(dir, profile);
    // (Two in one second: the later one a second on.)
    let at = (now..now + 60).find(|at| there.iter().all(|c| c.at != *at))?;
    let path = dir.join(name_of(profile, at, kind));
    if let Err(e) = write_whole(&path, &text_of(what)) {
        tracing::warn!(to = %path.display(), "copies: none made: {e}");
        return None;
    }
    if read(&path).is_none() {
        tracing::warn!(to = %path.display(), "copies: not as it was written; none made");
        let _ = std::fs::remove_file(&path);
        return None;
    }
    prune(dir, profile, at);
    tracing::info!(to = %path.display(), "copies: progress copied");
    Some(at)
}

/// Those past what is kept go: of each of the last days the newest stays.
/// Damaged ones take no other's place, and go once they are older than all
/// the days.
fn prune(dir: &Path, profile: u32, new: u64) {
    let (mut days, mut hand, mut before) = (BTreeSet::new(), 0, 0);
    let mut damaged = Vec::new();
    let go = |c: &Made| {
        if let Err(e) = std::fs::remove_file(&c.path) {
            tracing::warn!(copy = %c.path.display(), "copies: an old one stays: {e}");
        }
    };
    for c in all_in(dir, profile) {
        if info(&c).is_none() {
            damaged.push(c);
            continue;
        }
        let count = |n: &mut usize, most: usize| {
            *n += 1;
            *n <= most
        };
        let stays = match c.kind {
            Kind::Day => days.len() < DAYS && days.insert(c.at / DAY),
            Kind::Hand => count(&mut hand, BY_HAND),
            Kind::Before => count(&mut before, BEFORE),
        };
        if !stays && c.at != new {
            go(&c);
        }
    }
    let first = days.first().filter(|_| days.len() == DAYS);
    let old = |c: &&Made| first.is_some_and(|&day| c.at / DAY < day);
    damaged.iter().filter(old).for_each(go);
}

/// A copy of what there is now; when it says it was made, if it was.
pub(crate) fn keep(kind: Kind) -> Option<u64> {
    let (dir, profile) = (folder()?, profile::id());
    let Some(what) = now_is() else {
        tracing::warn!("copies: none made, as not all could be read this run");
        return None;
    };
    // What was there before is not copied twice in a row.
    if kind == Kind::Before
        && let Some(last) = (all_in(&dir, profile).iter()).find(|c| c.kind == Kind::Before)
        && info(last).is_some_and(|i| i.all == info_of(&what).all)
    {
        return Some(last.at);
    }
    put(&dir, profile, kind, &what, now_local())
}

/// The day's copy is made anew, when there is progress since the last one.
fn day_of(dir: &Path, profile: u32, what: &Carried, now: u64) -> Option<u64> {
    let new = info_of(what);
    if new.empty || what.progress.is_none() {
        return None;
    }
    let days = all_in(dir, profile).into_iter();
    let last = (days.filter(|c| c.kind == Kind::Day)).find_map(|c| info(&c).map(|i| (c, i)));
    if let Some((last, was)) = last {
        if was.progress == new.progress {
            return None;
        }
        // Most of it gone in a day is no play of the game's: what the day had
        // stays beside it.
        let (had, has) = (was.unlocked + was.ticks, new.unlocked + new.ticks);
        if last.at / DAY == now / DAY && had >= 10 && has < had / 2 {
            let aside = dir.join(name_of(profile, last.at, Kind::Before));
            if let Err(e) = std::fs::rename(&last.path, aside) {
                tracing::warn!("copies: the day's stays as it was: {e}");
                return None;
            }
        }
    }
    put(dir, profile, Kind::Day, what, now)
}

/// Something is taking the place of what there is, a part after another: the
/// day's copy waits, so as not to be of both.
static MOVING: AtomicU32 = AtomicU32::new(0);
static MOVED: AtomicU64 = AtomicU64::new(0);

pub(crate) struct Still;

pub(crate) fn still() -> Still {
    MOVED.fetch_add(1, Ordering::SeqCst);
    MOVING.fetch_add(1, Ordering::SeqCst);
    Still
}

impl Drop for Still {
    fn drop(&mut self) {
        MOVING.fetch_sub(1, Ordering::SeqCst);
    }
}

pub(crate) fn day() {
    let Some(dir) = folder() else {
        return;
    };
    for _ in 0..40 {
        let moved = MOVED.load(Ordering::SeqCst);
        if MOVING.load(Ordering::SeqCst) == 0 {
            let (profile, what) = (profile::id(), now_is());
            let whole = MOVING.load(Ordering::SeqCst) == 0 && MOVED.load(Ordering::SeqCst) == moved;
            if whole {
                if let Some(what) = what {
                    day_of(&dir, profile, &what, now_local());
                }
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// Something of what is copied was written: the day's copy is made anew in a
/// while.
pub(crate) fn soon() {
    static WAITS: AtomicBool = AtomicBool::new(false);
    if cfg!(test) || WAITS.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(|| {
        std::thread::sleep(AFTER);
        WAITS.store(false, Ordering::Release);
        day();
    });
}

/// As the game starts.
#[cfg_attr(test, allow(dead_code))]
pub(crate) fn begin() {
    let Some(dir) = folder() else {
        return;
    };
    sweep(&dir);
    bring_over(&dir);
    day();
}

/// What a copy cut short left behind goes.
fn sweep(dir: &Path) {
    let _one = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        if e.path().extension().is_some_and(|x| x == "new") {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

/// The profile `id` is no more, or is a new one: none of its copies stay.
pub(crate) fn forget(id: u32) {
    let _one = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    for c in folder().map(|dir| all_in(&dir, id)).unwrap_or_default() {
        let _ = std::fs::remove_file(c.path);
    }
}

// ---------------------------------------------------------------- had back

/// One the user can have back.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Offer {
    pub(crate) at: u64,
    pub(crate) kind: Kind,
    pub(crate) unlocked: usize,
    pub(crate) ticks: usize,
    /// The progress in it is the one there is now.
    pub(crate) same: bool,
}

/// Those that are not what there is now.
#[cfg(test)]
pub(crate) fn offered() -> Vec<Offer> {
    let mut all = listed();
    all.retain(|o| !o.same);
    all
}

/// Those of the profile in use, the newest first: the whole ones.
pub(crate) fn listed() -> Vec<Offer> {
    let Some(dir) = folder() else {
        return Vec::new();
    };
    let profile = profile::id();
    let copies = all_in(&dir, profile);
    if copies.is_empty() {
        return Vec::new();
    }
    let now = info_now(profile);
    (copies.iter())
        .filter_map(|c| Some((c, info(c)?)))
        .map(|(c, i)| Offer {
            at: c.at,
            kind: c.kind,
            unlocked: i.unlocked,
            ticks: i.ticks,
            same: now.is_some_and(|now| match c.kind {
                Kind::Day => i.progress == now.progress,
                _ => i.all == now.all,
            }),
        })
        .collect()
}

/// What there is now is asked for with each picture of the settings: kept
/// until something changes, and not for long.
fn info_now(profile: u32) -> Option<Info> {
    type Kept = (std::time::Instant, (u64, u32), Option<Info>);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let of = (checklist::changes(), profile);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, what_for, info)) = &*kept
        && *what_for == of
        && at.elapsed() < Duration::from_secs(2)
    {
        return *info;
    }
    let info = now_is().map(|what| info_of(&what));
    *kept = Some((std::time::Instant::now(), of, info));
    info
}

/// When the newest one was made that is not of before a change.
pub(crate) fn newest() -> Option<u64> {
    let all = all_in(&folder()?, profile::id());
    let mut of = all.iter().filter(|c| c.kind != Kind::Before);
    of.find(|c| info(c).is_some()).map(|c| c.at)
}

/// How many achievements and ticks there are, and would be with a copy back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Then {
    pub(crate) unlocked: (usize, usize),
    pub(crate) ticks: (usize, usize),
}

/// What having the copy made at `at` back does; None: it is not whole, or
/// what there is now could not be read.
pub(crate) fn then(at: u64) -> Option<Then> {
    let copies = all_in(&folder()?, profile::id());
    let mut what = read(&copies.iter().find(|c| c.at == at)?.path)?;
    with_the_others(&mut what);
    let (now, then) = (info_of(&now_is()?), info_of(&what));
    Some(Then {
        unlocked: (now.unlocked, then.unlocked),
        ticks: (now.ticks, then.ticks),
    })
}

/// The achievements are the same for all the profiles: what another of them
/// has got since is not taken away by a copy.
fn with_the_others(what: &mut Carried) {
    if !profile::several() {
        return;
    }
    let Some(back) = &mut what.progress else {
        return;
    };
    for (id, got) in progress() {
        let at = back.entry(id).or_default();
        if got.percent > at.percent {
            *at = got;
        }
    }
}

/// The copy made at `at` in place of what there is, which is copied first;
/// whether it is.
pub(crate) fn restore(at: u64) -> bool {
    let copies = folder().map(|dir| all_in(&dir, profile::id()));
    let Some(copy) = copies.into_iter().flatten().find(|c| c.at == at) else {
        return false;
    };
    let Some(mut what) = read(&copy.path) else {
        tracing::warn!(from = %copy.path.display(), "copies: damaged, not restored");
        return false;
    };
    let same = now_is().is_some_and(|now| info_of(&now).all == info_of(&what).all);
    if !same && keep(Kind::Before).is_none() {
        return false;
    }
    with_the_others(&mut what);
    let done = put_back(what);
    if done {
        tracing::info!(from = %copy.path.display(), "copies: progress restored");
    }
    done
}

// ------------------------------------------------- those of earlier versions

/// Up to 6.0 they were parts beside the progress itself, under names with
/// one date: the achievements, the ticks with the map's choices, and what the
/// user made themself.
const EARLIER: &str = "achievements.backup-";
const EARLIER_TICKS: &str = "checklist.backup-";
const EARLIER_OWN: &str = "mine.backup-";

/// Each of those becomes a file, and only then goes from where it was.
fn bring_over(dir: &Path) {
    let time = |name: &str| stamp_time(name.strip_prefix(EARLIER)?.strip_suffix(".txt")?);
    let earlier = store::names(EARLIER).into_iter();
    let mut earlier: Vec<(u64, String)> = (earlier)
        .filter_map(|name| Some((time(&name)?, name)))
        .collect();
    if earlier.is_empty() {
        return;
    }
    earlier.sort_by(|a, b| b.cmp(a));
    let (mut days, mut over) = (BTreeSet::new(), Vec::new());
    for (i, (at, name)) in earlier.into_iter().enumerate() {
        // They do not say whose they are. The newest is of the profile in
        // use (each change of it made one); the others only while there is
        // one alone. (Those of no one are kept, and not offered.)
        let whose = match i == 0 || !profile::several() {
            true => profile::id(),
            false => 0,
        };
        let names = [
            name.replacen(EARLIER, EARLIER_TICKS, 1),
            name.replacen(EARLIER, EARLIER_OWN, 1),
        ];
        let part = |name: &String| store::read(name).ok().map(|b| decode(&b));
        let Ok(progress) = read_kept(&name) else {
            continue;
        };
        let what = Carried {
            progress: Some(progress),
            ticks: part(&names[0]),
            mine: part(&names[1]),
        };
        let kind = match days.insert(at / DAY) {
            true => Kind::Day,
            false => Kind::Before,
        };
        let path = dir.join(name_of(whose, at, kind));
        let there = read(&path).is_some()
            || write_whole(&path, &text_of(&what)).is_ok() && read(&path).is_some();
        if there {
            over.push(name);
            over.extend(names);
        }
    }
    tracing::info!(
        parts = over.len(),
        "copies: brought into files of their own"
    );
    store::remove_all(&over);
    let _one = FILES.lock().unwrap_or_else(PoisonError::into_inner);
    prune(dir, profile::id(), 0);
}

/// The first of those offered is had back.
#[cfg(test)]
pub(crate) fn restore_first() -> bool {
    offered().first().is_some_and(|o| restore(o.at))
}

/// How many whole ones the profile `id` has.
pub(crate) fn count(id: u32) -> usize {
    let all = folder().map(|dir| all_in(&dir, id)).unwrap_or_default();
    all.iter().filter(|c| info(c).is_some()).count()
}

#[cfg(test)]
#[path = "tests/copies.rs"]
mod tests;
