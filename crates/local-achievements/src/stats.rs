//! The running game's own counts for the checklist, read after a save is
//! loaded, whenever the game saves and when asked: never written, no save
//! opened. What is read is what the game itself runs on, so it is of the save
//! that is loaded, and all of it is there at any time.
//!
//! The game keeps every statistic it knows (some 24 thousand, the same for
//! every save) in one hash table ([`Table`]): which statistic, of what and
//! whose, by their hashes, and where the statistic itself is, with its value.
//!
//! The things to find (the collectibles) are in hash tables too: a thing's
//! hash, and where its record is, with when it was found ([`found`]).
//!
//! What can be done in the world, such as a place to rob, is in one more
//! ([`Activities`]), with whether it was completed.
//!
//! The rest is read where the game puts together what it saves, always in the
//! same few heaps, as it loads a save and as it saves, about once a minute
//! while something happens. Which missions are done is a sorted list there: a
//! mission's hash and whether it is of the story or an optional one (of more
//! than one kind: some come only later in the story). It is found by the
//! mission every save starts with, and is it only when it has as many of both
//! as the statistics say. The kinds met (vehicles, weapons, animals) are
//! lists, one for each of seven kinds in a row.
//!
//! Whether something changed (another save loaded, a place robbed) is seen
//! by a glance at the two tables now and then ([`Watch`]), on any port and
//! wherever its saves are: a game does not always tell of a load.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Condvar, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

use larp_achievements::{Counts, Single, Wanted};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
};
use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

/// The statistic whose rows are the checklist's lines, each with its share
/// done in percent.
const PROGRESS: u32 = 0xd352_6971;
/// Whose the statistics of the whole save are.
const THE_SAVE: u32 = 0x5b5e_effe;
/// The statistics asked for that are yes or no: of those one byte is the
/// value, and the rest of its place has what was there before.
const YES_OR_NO: [u32; 13] = [
    0x1a10_279d,
    0x61f9_7681,
    0x6659_3d26,
    0x68ea_5b9f,
    0x6d78_e0a1,
    0x7b9f_9321,
    0x88b7_a27f,
    0x9164_bfef,
    0x9afe_26cc,
    0xa74b_ee3d,
    0xbb8d_6a51,
    0xd7a1_767d,
    0xe07d_ddc2,
];
/// And the one that is a number of two bytes.
const OF_TWO_BYTES: u32 = 0x44c9_b543;
/// Smaller memory regions are not the game's heaps, nor larger ones.
const LEAST: usize = 1 << 16;
const MOST: usize = 1 << 32;
const CHUNK: usize = 1 << 20;
/// So far to either side of what the game put together as it saved it is
/// looked again.
const NEAR: usize = 1 << 28;

/// The memory looked through.
struct Memory<'a> {
    /// Where each region starts and how long it is, in order.
    regions: Vec<(usize, usize)>,
    copy: &'a dyn Fn(usize, &mut [u8]) -> bool,
    /// The same for a piece of what is looked through from end to end: false
    /// too for one that has nothing in it ([`copy_present`]).
    sweep: &'a dyn Fn(usize, &mut [u8]) -> bool,
    /// When a look through it gives up.
    until: Option<Instant>,
}

impl Memory<'_> {
    /// It took too long: what was found is not all there is.
    fn late(&self) -> bool {
        self.until.is_some_and(|at| Instant::now() >= at)
    }

    fn bytes(&self, at: usize, len: usize) -> Option<Vec<u8>> {
        let mut to = vec![0; len];
        (self.copy)(at, &mut to).then_some(to)
    }

    fn words(&self, at: usize, n: usize) -> Option<Vec<u32>> {
        let bytes = self.bytes(at, n * 4)?;
        let words = bytes.as_chunks::<4>().0;
        Some(words.iter().map(|w| u32::from_le_bytes(*w)).collect())
    }

    /// What is around `at`, `by` to either side or to the region's ends, and
    /// where it starts.
    fn around(&self, at: usize, by: usize) -> Option<(usize, Vec<u8>)> {
        let (base, size) = self.region(at)?;
        let from = at.saturating_sub(by).max(base);
        let to = (at + by).min(base + size);
        Some((from, self.bytes(from, to - from)?))
    }

    /// The region `at` is in.
    fn region(&self, at: usize) -> Option<(usize, usize)> {
        let i = self.regions.partition_point(|r| r.0 <= at);
        let (base, size) = *self.regions.get(i.checked_sub(1)?)?;
        (at < base + size).then_some((base, size))
    }

    /// In MB, the region `at` is in; 0 when there is none.
    fn mb(&self, at: Option<usize>) -> usize {
        let of = at.and_then(|at| self.region(at));
        of.map_or(0, |r| (r.1 >> 20).max(1))
    }

    /// The whole of the regions `homes` are in, and of the others what is
    /// [`NEAR`] one of `saved`.
    fn ranges(&self, homes: &[usize], saved: &[usize]) -> Vec<(usize, usize)> {
        let mut out = Vec::new();
        for &(base, size) in &self.regions {
            let end = base + size;
            if homes.iter().any(|h| (base..end).contains(h)) {
                out.push((base, size));
                continue;
            }
            let near = |&at: &usize| {
                let from = (at.saturating_sub(NEAR) & !0xffff).max(base);
                let to = at.saturating_add(NEAR).min(end);
                (from < to).then_some((from, to))
            };
            let mut near: Vec<(usize, usize)> = saved.iter().filter_map(near).collect();
            near.sort_unstable();
            near.dedup_by(|next, last| {
                let meet = next.0 <= last.1;
                if meet {
                    last.1 = last.1.max(next.1);
                }
                meet
            });
            out.extend(near.into_iter().map(|(from, to)| (from, to - from)));
        }
        out
    }
}

fn word(m: &[u8], at: usize) -> u32 {
    m.get(at..at + 4)
        .map_or(0, |b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
}

fn long(m: &[u8], at: usize) -> usize {
    word(m, at) as usize | (word(m, at + 4) as usize) << 32
}

/// What one pass over the memory found.
#[derive(Debug, Clone, Default)]
struct Scan {
    /// Where the hashes looked for are.
    hits: Vec<usize>,
    /// Things to find, and where what is told of each may be.
    things: Vec<(u32, usize)>,
    /// Where the records of the kinds met may begin.
    kinds: Vec<usize>,
    /// Where the game's own tables of the kinds met may begin.
    live: Vec<usize>,
}

/// Looks through `ranges` of it: for `needles`, for the records of the kinds,
/// and for the `known` things with where something is behind them.
fn scan(mem: &Memory, ranges: &[(usize, usize)], needles: &[u32], known: &HashSet<u32>) -> Scan {
    const GROUP: usize = 256;
    /// So many are each looked for in a group at once; more of them by a table
    /// (500 one by one take over a minute for all of the memory).
    const FEW: usize = 24;
    let mut sorted = needles.to_vec();
    sorted.sort_unstable();
    let mut ends = vec![false; if needles.len() > FEW { 1 << 16 } else { 0 }];
    if !ends.is_empty() {
        for needle in needles {
            ends[*needle as usize & 0xffff] = true;
        }
    }
    // By the half of a hash, whether one of the known has it.
    let mut halves = vec![false; 1 << 16];
    for k in known {
        halves[*k as usize & 0xffff] = true;
    }
    let first = mem.regions.first().map_or(0, |r| r.0);
    let end = mem.regions.last().map_or(0, |r| r.0 + r.1);
    let mut out = Scan::default();
    const RECORDS: usize = KINDS * KIND;
    let mut piece = vec![0u8; CHUNK + RECORDS];
    for &(base, size) in ranges {
        for start in (0..size).step_by(CHUNK) {
            // (With the first of the next piece: what is behind a hash.)
            let n = CHUNK.min(size - start);
            let with = piece.len().min(size - start);
            let at = base + start;
            if mem.late() {
                return out;
            }
            if !(mem.sweep)(at, &mut piece[..with]) {
                continue;
            }
            for (g, group) in piece[..n].as_chunks::<GROUP>().0.iter().enumerate() {
                let here = at + g * GROUP;
                // Asked for the whole group at once; what it holds is looked
                // at only when the answer is yes.
                let words = group.as_chunks::<4>().0;
                if !ends.is_empty() {
                    for (i, w) in words.iter().enumerate() {
                        let w = u32::from_le_bytes(*w);
                        if ends[w as usize & 0xffff] && sorted.binary_search(&w).is_ok() {
                            out.hits.push(here + i * 4);
                        }
                    }
                    continue;
                }
                let any = needles.iter().fold(false, |any, needle| {
                    let needle = needle.to_le_bytes();
                    any | words.iter().fold(false, |a, w| a | (*w == needle))
                });
                if any {
                    let is = |w: &[u8; 4]| needles.contains(&u32::from_le_bytes(*w));
                    let found = words.iter().enumerate().filter(|(_, w)| is(w));
                    out.hits.extend(found.map(|(i, _)| here + i * 4));
                }
            }
            for i in (0..n).step_by(8).take_while(|i| i + RECORDS <= with) {
                let is = |k: usize| word(&piece, i + k * KIND + KIND_IS) == k as u32;
                if (0..KINDS).rev().all(is) {
                    out.kinds.push(at + i);
                }
                if Live::begin(&piece[..with], i) {
                    out.live.push(at + i);
                }
            }
            if known.is_empty() {
                continue;
            }
            let pairs = piece[..with.min(n + 8)].as_chunks::<8>().0.windows(2);
            for two in pairs {
                let to = u64::from_le_bytes(two[1]) as usize;
                if to < first || to >= end || !to.is_multiple_of(8) {
                    continue;
                }
                let thing = u64::from_le_bytes(two[0]) as u32;
                if halves[thing as usize & 0xffff] && known.contains(&thing) {
                    out.things.push((thing, to));
                }
            }
        }
    }
    out
}

/// Where in `ranges` it is pointed at one of `to`. One that is pointed at all
/// over tells nothing: it is left out (to read what is around each of a
/// million places takes minutes).
fn pointers(mem: &Memory, ranges: &[(usize, usize)], to: &[usize]) -> Vec<usize> {
    const MOST: usize = 4096;
    let mut to = to.to_vec();
    to.sort_unstable();
    to.dedup();
    let end = |to: usize| to >> 3 & 0xffff;
    let mut ends = vec![false; 1 << 16];
    for &to in &to {
        ends[end(to)] = true;
    }
    let mut hits: Vec<Vec<usize>> = vec![Vec::new(); to.len()];
    let mut piece = vec![0u8; CHUNK];
    for &(base, size) in ranges {
        for start in (0..size).step_by(CHUNK) {
            if mem.late() {
                return Vec::new();
            }
            let piece = &mut piece[..CHUNK.min(size - start)];
            if !(mem.sweep)(base + start, piece) {
                continue;
            }
            for (i, w) in piece.as_chunks::<8>().0.iter().enumerate() {
                let w = u64::from_le_bytes(*w) as usize;
                if ends[end(w)]
                    && let Ok(of) = to.binary_search(&w)
                    && hits[of].len() <= MOST
                {
                    hits[of].push(base + start + i * 8);
                }
            }
        }
    }
    hits.retain(|h| h.len() <= MOST);
    hits.concat()
}

/// What the game keeps of a content, such as a race, once it was won: its
/// number, then this.
const WON: u32 = 0x6d65_fff1;

/// The races won: those of `races` that `hits` have right behind their
/// number, and the other hits.
fn races_won(
    mem: &Memory,
    hits: Vec<usize>,
    races: &[u64],
) -> (HashSet<u64>, Option<usize>, Vec<usize>) {
    let mut won = HashSet::new();
    let mut one = None;
    let others = hits.into_iter().filter(|&at| {
        let Some(m) = mem.bytes(at - 8, 12).filter(|m| word(m, 8) == WON) else {
            return true;
        };
        let race = u64::from(word(&m, 0)) | u64::from(word(&m, 4)) << 32;
        if at % 8 == 0 && races.contains(&race) {
            won.insert(race);
            one = Some(at);
        }
        false
    });
    let others = others.collect();
    (won, one, others)
}

/// The table of the statistics: rows of 16 places, each row with a byte for
/// every place first, then the places: the statistic's three hashes, and
/// where it is. There its hashes are again, and its value, which is mixed
/// with where that is.
struct Table {
    /// Of the statistics asked for, how much each is.
    rows: HashMap<Single, u32>,
    /// How many are in it, of all.
    all: usize,
    /// It is in use: not what is left of one of a save loaded before.
    used: bool,
}

impl Table {
    const PLACES: usize = 16;
    const PLACE: usize = 24;
    const ROW: usize = Self::PLACES + Self::PLACES * Self::PLACE;
    const EMPTY: u8 = 0x80;
    /// Where the hashes and the value are in what a place tells of.
    const HASHES: usize = 8;
    const VALUE: usize = 24;
    /// The game's memory blocks have a header that begins with the low half of
    /// where it is, and the end of it tells those in use.
    const HEADER: usize = 16;
    const USED: u32 = 0x0401;
    /// More rows than it ever had (2048).
    const MOST: usize = 1 << 16;

    /// The statistic a place is for, when it is one, and where that is.
    fn place(mem: &Memory, m: &[u8]) -> Option<(Single, usize)> {
        let at = long(m, 16);
        let is = at.is_multiple_of(8) && mem.region(at).is_some();
        is.then(|| ((word(m, 0), word(m, 4), word(m, 8)), at))
    }

    /// The places of the row at `at`; none when it is no row of the table.
    fn row(mem: &Memory, at: usize) -> Option<Vec<(Single, usize)>> {
        let m = mem.bytes(at, Self::ROW)?;
        let (kinds, places) = m.split_at(Self::PLACES);
        let places = places.chunks_exact(Self::PLACE).zip(kinds);
        (places.filter(|(_, kind)| **kind != Self::EMPTY))
            .map(|(m, kind)| Self::place(mem, m).filter(|_| *kind < Self::EMPTY))
            .collect()
    }

    /// How much the statistic at `at` is, when it is `one`.
    fn value(mem: &Memory, one: Single, at: usize) -> Option<u32> {
        let m = mem.bytes(at, Self::VALUE + 4)?;
        let hash = |i: usize| word(&m, Self::HASHES + i * 4);
        let value = word(&m, Self::VALUE) ^ (at + Self::VALUE) as u32;
        let mine = match one.0 {
            name if YES_OR_NO.contains(&name) => 0xff,
            OF_TWO_BYTES => 0xffff,
            _ => !0,
        };
        (one == (hash(0), hash(1), hash(2))).then_some(value & mine)
    }

    /// The table that has a place at `at`, with those of `names`.
    fn at(mem: &Memory, at: usize, names: &HashSet<u32>) -> Option<Self> {
        let (one, to) = Self::place(mem, &mem.bytes(at, Self::PLACE)?)?;
        Self::value(mem, one, to)?;
        // Which of a row's places it is the row itself tells: each of them is
        // there, and so is a row beside it.
        let beside = |row: usize| {
            [row.checked_sub(Self::ROW), Some(row + Self::ROW)]
                .into_iter()
                .flatten()
                .any(|row| Self::row(mem, row).is_some_and(|r| !r.is_empty()))
        };
        let first = |i: usize| at.checked_sub(Self::PLACES + i * Self::PLACE);
        let mut rows = (0..Self::PLACES).filter_map(first);
        let row = rows.find(|row| {
            let all = Self::row(mem, *row).unwrap_or_default();
            !all.is_empty()
                && all
                    .iter()
                    .all(|(one, at)| Self::value(mem, *one, *at).is_some())
                && beside(*row)
        })?;
        let mut out = Self {
            rows: HashMap::new(),
            all: 0,
            used: false,
        };
        let mut add = |row: usize| {
            let all = Self::row(mem, row)?;
            out.all += all.len();
            #[cfg(feature = "pilot")]
            dump_row(mem, row, &all);
            for (one, at) in all.into_iter().filter(|(one, _)| names.contains(&one.0)) {
                out.rows.extend(Self::value(mem, one, at).map(|n| (one, n)));
            }
            Some(())
        };
        let back = (0..Self::MOST).map_while(|i| row.checked_sub(i * Self::ROW));
        let back = back.map_while(&mut add).count();
        let on = (1..Self::MOST).map(|i| row + i * Self::ROW);
        _ = on.map_while(&mut add).count();
        let first = row - (back - 1) * Self::ROW;
        let header = first
            .checked_sub(Self::HEADER)
            .and_then(|at| Some((at, mem.bytes(at, 16)?)));
        out.used = header
            .is_some_and(|(at, m)| word(&m, 0) == at as u32 && word(&m, 12) >> 16 == Self::USED);
        Some(out)
    }

    /// What it says of what is asked for.
    fn counts(&self, wanted: &Wanted) -> Counts {
        let mut got = Counts::default();
        for (&(name, of, whose), &value) in &self.rows {
            if name == PROGRESS && whose == THE_SAVE {
                let share = f32::from_bits(value);
                if (0.0..=100.5).contains(&share) {
                    got.shares.insert(of, share.min(100.0));
                }
            }
            if whose == THE_SAVE && wanted.counters.contains(&(name, of)) {
                got.counters.insert((name, of), value);
            }
            if whose == THE_SAVE && value != 0 && wanted.any.contains(&name) {
                got.any.insert((name, of));
            }
            if wanted.stats.contains(&name) {
                got.stats.insert((name, of, whose), value);
            }
            if value != 0 && wanted.marks.contains(&(name, whose)) {
                got.marks.insert((name, whose));
            }
        }
        let done = |(row, least): &&(Single, u32)| self.rows.get(row).is_some_and(|n| n >= least);
        got.rows = wanted.rows.iter().filter(done).copied().collect();
        got
    }
}

/// Every row of the tables read, with its kind and value: only in a build
/// for tests.
#[cfg(feature = "pilot")]
static DUMPED: Mutex<Vec<(Single, u8, u32)>> = Mutex::new(Vec::new());

#[cfg(feature = "pilot")]
fn dump_row(mem: &Memory, row: usize, all: &[(Single, usize)]) {
    let Some(kinds) = mem.bytes(row, Table::PLACES) else {
        return;
    };
    let kinds = kinds.iter().filter(|k| **k != Table::EMPTY);
    let mut d = DUMPED.lock().unwrap_or_else(PoisonError::into_inner);
    for (&(one, at), &kind) in all.iter().zip(kinds) {
        let raw = mem
            .bytes(at, Table::VALUE + 8)
            .map_or(0, |m| word(&m, Table::VALUE) ^ (at + Table::VALUE) as u32);
        d.push((one, kind, raw));
    }
}

/// The rows dumped, in a file beside the log, then forgotten.
#[cfg(feature = "pilot")]
fn write_dump(folder: &Path) {
    use std::fmt::Write;
    let rows = std::mem::take(&mut *DUMPED.lock().unwrap_or_else(PoisonError::into_inner));
    if rows.is_empty() {
        return;
    }
    let mut out = String::from("kind\tname\tof\twhose\tvalue\n");
    for ((a, b, c), k, v) in rows {
        let _ = writeln!(out, "{k}\t{a:08x}\t{b:08x}\t{c:08x}\t{v:08x}");
    }
    let _ = std::fs::write(folder.join("test-all-statistics.tsv"), out);
}

/// The statistics: of the tables that have a place at one of `hits` the one
/// in use with the most in it; with how many that is, and whether it is in
/// use. None when nothing is done yet: then no save is loaded, or there is
/// nothing to tell.
/// Also where its place is; else why there are none.
fn statistics(
    mem: &Memory,
    hits: &[usize],
    wanted: &Wanted,
) -> Result<(Counts, usize, bool, usize), &'static str> {
    /// So many places are tried: each line has one, in each table.
    const TRIED: usize = 256;
    let names = names(wanted);
    let is_place = |at: &&usize| {
        let m = mem.bytes(**at, Table::PLACE);
        m.is_some_and(|m| {
            word(&m, 0) == PROGRESS
                && word(&m, 8) == THE_SAVE
                && Table::place(mem, &m)
                    .is_some_and(|(one, at)| Table::value(mem, one, at).is_some())
        })
    };
    let places = hits.iter().filter(is_place).take(TRIED);
    let mut best: Option<(Table, usize)> = None;
    for at in places {
        // (Most of them are of the one that was read.)
        if let Some(table) = Table::at(mem, *at, &names)
            && best
                .as_ref()
                .is_none_or(|b| (table.used, table.all) > (b.0.used, b.0.all))
        {
            let whole = table.used && table.all > 1 << 14;
            best = Some((table, *at));
            if whole {
                break;
            }
        }
    }
    let (best, at) = best.ok_or("no table of statistics")?;
    let counts = best.counts(wanted);
    let known = wanted
        .lines
        .iter()
        .filter(|l| counts.shares.contains_key(l));
    let there = known.count() * 2 >= wanted.lines.len();
    let there = there && counts.shares.values().any(|s| *s > 0.0);
    if !there {
        return Err(NOTHING_DONE);
    }
    Ok((counts, best.all, best.used, at))
}

/// Why there are no counts when the game has its table and all of it is zero:
/// a new game, or a save it is still loading.
const NOTHING_DONE: &str = "the table says nothing is done";

/// The statistics asked for, by their names.
fn names(wanted: &Wanted) -> HashSet<u32> {
    (wanted.counters.iter().map(|c| c.0))
        .chain(wanted.marks.iter().map(|m| m.0))
        .chain(wanted.any.iter().copied())
        .chain(wanted.rows.iter().map(|r| r.0.0))
        .chain(wanted.stats.iter().copied())
        .chain([PROGRESS])
        .collect()
}

/// Where the two tables were read, to glance at them again: much less than a
/// look for anything.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Watch {
    /// A place in the statistics' table, which was in use.
    table: usize,
    used: bool,
    places: Option<Activities>,
}

/// What the tables at `watch` say now; none when they are not there any more.
fn glance(mem: &Memory, watch: &Watch, wanted: &Wanted) -> Option<Counts> {
    let table = Table::at(mem, watch.table, &names(wanted))?;
    if watch.used && !table.used {
        return None;
    }
    let mut counts = table.counts(wanted);
    if let Some(places) = &watch.places {
        let all: HashSet<u32> = wanted.places.iter().copied().collect();
        let (_, done, vaults) = places.done(mem, &all)?;
        (counts.completed, counts.vaults) = (Some(done), vaults);
    }
    Some(counts)
}

/// Of `c`, what the tables tell: what a glance is compared with.
fn of_the_tables(c: &Counts, completed: bool) -> Counts {
    Counts {
        shares: c.shares.clone(),
        counters: c.counters.clone(),
        marks: c.marks.clone(),
        any: c.any.clone(),
        rows: c.rows.clone(),
        completed: c.completed.clone().filter(|_| completed),
        vaults: (c.vaults.iter().filter(|_| completed).copied()).collect(),
        ..Counts::default()
    }
}

/// So many more things found or kinds met from one glance to the next are of
/// another save: nobody finds them in seconds.
const AT_ONCE: usize = 8;

/// So much more at once is another save too, one from later on: no mission is
/// so much of the game.
fn leap(had: &Counts, now: &Counts) -> bool {
    const LEAP: f32 = 2.0;
    let both = had.shares.get(&0).zip(now.shares.get(&0));
    both.is_some_and(|(had, now)| *now > had + LEAP)
}

/// The game tells less than it did: another save, one from before. One
/// counter a single lower and nothing else is not one: the game takes one back
/// now and then as it plays on (seen just after its own save).
fn fewer(had: &Counts, now: &Counts) -> bool {
    let shares: Vec<u32> = (had.shares.iter())
        .filter(|(of, n)| now.shares.get(of).is_some_and(|s| s + 0.01 < **n))
        .map(|(of, _)| *of)
        .collect();
    let counters: Vec<((u32, u32), u32)> = (had.counters.iter())
        .filter_map(|(of, n)| Some((*of, n - now.counters.get(of).filter(|c| *c < n)?)))
        .collect();
    let done = match (&had.completed, &now.completed) {
        (Some(had), Some(now)) => !had.is_subset(now),
        _ => false,
    };
    let one_back = shares.is_empty() && !done && matches!(counters[..], [(_, 1)]);
    if one_back || shares.is_empty() && counters.is_empty() && !done {
        if one_back {
            tracing::info!(counter = ?counters[0].0, "checklist: one counter a single lower: not another save");
        }
        return false;
    }
    tracing::info!(?shares, ?counters, done, "checklist: lower than it was");
    true
}

/// The game's table of what can be done, among it the places to rob: laid out
/// as the statistics' one, rows of 16 places with a byte for each first. A
/// place has the activity's hash, its definition, its group and its flags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Activities {
    /// Where its first row is, and how long it is.
    at: usize,
    size: usize,
}

impl Activities {
    const PLACE: usize = 0xd0;
    const ROW: usize = Table::PLACES + Table::PLACES * Self::PLACE;
    const DEFINITION: usize = 8;
    const GROUP: usize = 16;
    const FLAGS: usize = 24;
    /// Completed, all of it.
    const DONE: u32 = 0x80;
    /// A bank's vault was emptied.
    const VAULT: u32 = 0x800;
    /// More rows than it has (512).
    const MOST: usize = 1024;
    /// So many of the places asked for it is looked for by.
    const NEEDLES: usize = 2;

    /// The table in use that has a place at `at`.
    fn at(mem: &Memory, at: usize) -> Option<Self> {
        let m = mem.bytes(at, Self::FLAGS + 4)?;
        let data = |from| mem.region(long(&m, from)).is_some();
        let is = at.is_multiple_of(16) && word(&m, 4) == 0;
        if !(is && data(Self::DEFINITION) && data(Self::GROUP)) {
            return None;
        }
        // Its header is before the first row; which row and which of its
        // places this is, is not known.
        let (base, _) = mem.region(at)?;
        let from = at.saturating_sub(Self::MOST * Self::ROW).max(base);
        let m = mem.bytes(from, at - from)?;
        (0..Self::MOST).find_map(|row| {
            (0..Table::PLACES).find_map(|place| {
                let within = Table::PLACES + place * Self::PLACE;
                let first = m.len().checked_sub(within + row * Self::ROW)?;
                let header = first.checked_sub(Table::HEADER)?;
                let size = word(&m, header + 4) as usize;
                let used = word(&m, header) == (from + header) as u32
                    && word(&m, header + 12) >> 16 == Table::USED;
                let fits = size.is_multiple_of(Self::ROW)
                    && (row + 1..=Self::MOST).contains(&(size / Self::ROW));
                // (The byte of this place says that it is taken.)
                let taken = *m.get(m.len() - within + place)? < Table::EMPTY;
                (used && fits && taken).then_some(Self {
                    at: from + first,
                    size,
                })
            })
        })
    }

    /// How many of `places` are in it, which of them are completed, and of
    /// which the vault was emptied; none when it is no longer in use there.
    fn done(
        &self,
        mem: &Memory,
        places: &HashSet<u32>,
    ) -> Option<(usize, HashSet<u32>, HashSet<u32>)> {
        let header = self.at.checked_sub(Table::HEADER)?;
        let h = mem.bytes(header, Table::HEADER)?;
        let used = word(&h, 0) == header as u32
            && word(&h, 4) as usize == self.size
            && word(&h, 12) >> 16 == Table::USED;
        if !used {
            return None;
        }
        let m = mem.bytes(self.at, self.size)?;
        let (mut there, mut done, mut vaults) = (0, HashSet::new(), HashSet::new());
        #[cfg(feature = "pilot")]
        let mut all_flags = String::new();
        #[cfg(feature = "pilot")]
        let mut all_about: Vec<u8> = Vec::new();
        for row in m.chunks_exact(Self::ROW) {
            let (kinds, all) = row.split_at(Table::PLACES);
            for (place, &kind) in all.chunks_exact(Self::PLACE).zip(kinds) {
                let hash = word(place, 0);
                #[cfg(feature = "pilot")]
                if kind < Table::EMPTY {
                    let (flags, known) = (word(place, Self::FLAGS), places.contains(&hash));
                    let (of, group) = (long(place, Self::DEFINITION), long(place, Self::GROUP));
                    all_flags += &format!("{hash:08x}\t{flags:08x}\t{known}\t{of:x}\t{group:x}\n");
                    let mut about = vec![0u8; 0x40];
                    if copy(of, &mut about) {
                        all_about.extend_from_slice(&hash.to_le_bytes());
                        for list in [0x20, 0x30] {
                            let mut more = vec![0u8; 0x80];
                            copy(long(&about, list) as usize, &mut more);
                            about.extend_from_slice(&more);
                        }
                        all_about.extend_from_slice(&about);
                    }
                }
                if kind < Table::EMPTY && word(place, 4) == 0 && places.contains(&hash) {
                    there += 1;
                    let flags = word(place, Self::FLAGS);
                    if flags & Self::DONE != 0 {
                        done.insert(hash);
                    }
                    if flags & Self::VAULT != 0 {
                        vaults.insert(hash);
                    }
                }
            }
        }
        #[cfg(feature = "pilot")]
        let _ = std::fs::write("activities.tsv", all_flags);
        #[cfg(feature = "pilot")]
        let _ = std::fs::write("activities.bin", all_about);
        Some((there, done, vaults))
    }
}

/// The places completed, and the banks whose vault was emptied.
type Places = (HashSet<u32>, HashSet<u32>);

/// Which of `places` are completed, by the table that one of `hits` is in.
/// None when there is none that has most of them. Also whose vaults were
/// emptied.
fn completed(mem: &Memory, hits: &[usize], places: &[u32]) -> Option<(Places, Activities)> {
    let needles = &places[..places.len().min(Activities::NEEDLES)];
    let places: HashSet<u32> = places.iter().copied().collect();
    let mut tables: Vec<Activities> = Vec::new();
    let mut best: Option<(usize, Places, Activities)> = None;
    for &at in hits {
        let is = |m: Vec<u8>| needles.contains(&word(&m, 0));
        if tables.iter().any(|t| (t.at..t.at + t.size).contains(&at))
            || !mem.bytes(at, 4).is_some_and(is)
        {
            continue;
        }
        let Some(table) = Activities::at(mem, at) else {
            continue;
        };
        tables.push(table);
        if let Some(found) = table.done(mem, &places)
            && found.0 * 2 >= places.len()
            && best.as_ref().is_none_or(|b| found.0 > b.0)
        {
            best = Some((found.0, (found.1, found.2), table));
        }
    }
    best.map(|b| (b.1, b.2))
}

/// What is told of a thing: what it is of, which one of those, when it was
/// found and how it stands.
#[derive(Debug, Clone, Copy)]
struct Record {
    /// The kind of record.
    class: usize,
    what: usize,
    one: u32,
    found: bool,
}

impl Record {
    const LONG: usize = 48;
    const WHAT: usize = 8;
    const ONE: usize = 16;
    const WHEN: usize = 24;
    const STANDS: usize = 32;
    /// How one found stands; its time alone tells nothing (in real saves
    /// some have one, the same in each, and stand otherwise: not counted).
    const FOUND: [u32; 2] = [5, 7];
    /// As many of a class there are at least: else it is something else.
    const CLASS: usize = 8;

    fn at(mem: &Memory, at: usize) -> Option<Self> {
        let m = mem.bytes(at, Self::LONG)?;
        let (class, what) = (long(&m, 0), long(&m, Self::WHAT));
        let when = long(&m, Self::WHEN);
        // (The class is of the code, so not in here; and above 47 bits no
        // program has anything: eight such were taken for records.)
        let is = (when < 2 || (1_500_000_000..1 << 32).contains(&when))
            && (1 << 32..1 << 47).contains(&class)
            && mem.region(class).is_none()
            && what.is_multiple_of(8)
            && mem.region(what).is_some();
        is.then(|| Self {
            class,
            what,
            one: word(&m, Self::ONE),
            found: Self::FOUND.contains(&(word(&m, Self::STANDS) & 0xff)),
        })
    }

    /// Those that are there of `things`, each with its thing and where it is.
    fn all(mem: &Memory, things: &[(u32, usize)]) -> Vec<(u32, usize, Self)> {
        let of: HashSet<(u32, usize)> = things.iter().copied().collect();
        let mut all: Vec<(u32, usize, Self)> = (of.into_iter())
            .filter_map(|(thing, at)| Some((thing, at, Self::at(mem, at)?)))
            .collect();
        let mut classes: HashMap<usize, usize> = HashMap::new();
        for (.., record) in &all {
            *classes.entry(record.class).or_default() += 1;
        }
        all.retain(|(.., record)| classes[&record.class] >= Self::CLASS);
        all
    }
}

/// Some things may be at one of several places: their own record tells
/// nothing, each of the places has one. Adds those to what is told of in
/// `things`: they are right before it, from the last place to the first, or
/// where `find` finds what they are of.
fn places_of(
    mem: &Memory,
    things: &mut Vec<(u32, usize)>,
    find: impl FnOnce(&[usize]) -> Vec<usize>,
) {
    const FEW: usize = 32;
    let all = Record::all(mem, things);
    *things = all.iter().map(|r| (r.0, r.1)).collect();
    let before = |at: usize, one: &Record| {
        let at = at.checked_sub(Record::LONG)?;
        let place = Record::at(mem, at)?;
        (place.what == one.what && place.class != one.class).then_some((at, place.one))
    };
    let is = all.iter().filter(|(_, at, one)| before(*at, one).is_some());
    let classes: HashSet<usize> = is.map(|r| r.2.class).collect();
    let mut no: HashMap<usize, (u32, Record)> = HashMap::new();
    for (thing, at, one) in all.iter().filter(|r| classes.contains(&r.2.class)) {
        let mut last = (*at, u32::MAX);
        while last.1 != 0
            && let Some(place) = before(last.0, one).filter(|p| p.1 < last.1)
        {
            things.push((*thing, place.0));
            last = place;
        }
        if last.1 != 0 {
            no.insert(one.what, (*thing, *one));
        }
    }
    // Of a class with few things it may be that none has its places right
    // before it. (Seen: 11 of them, all together in about every third load.)
    let mut many: HashMap<usize, usize> = HashMap::new();
    for (.., one) in &all {
        *many.entry(one.class).or_default() += 1;
    }
    many.retain(|class, n| *n <= FEW && !classes.contains(class));
    let mut few: HashMap<usize, (u32, Record)> = HashMap::new();
    for (thing, _, one) in all.iter().filter(|r| many.contains_key(&r.2.class)) {
        few.insert(one.what, (*thing, *one));
    }
    if no.is_empty() && few.is_empty() {
        return;
    }
    let what: Vec<usize> = no.keys().chain(few.keys()).copied().collect();
    // By the class of the things and that of the places.
    let mut maybe: HashMap<(usize, usize), Vec<(u32, usize, u32)>> = HashMap::new();
    for at in find(&what)
        .into_iter()
        .filter_map(|at| at.checked_sub(Record::WHAT))
    {
        let Some(place) = Record::at(mem, at) else {
            continue;
        };
        if let Some((thing, one)) = no.get(&place.what)
            && place.class != one.class
        {
            things.push((*thing, at));
        }
        if let Some((thing, one)) = few.get(&place.what)
            && place.class != one.class
        {
            let of = maybe.entry((one.class, place.class)).or_default();
            of.push((*thing, at, place.one));
        }
    }
    // (They are places when most of the class has a first one.)
    for ((class, _), places) in maybe {
        let first = places.iter().filter(|p| p.2 == 0).map(|p| p.0);
        if first.collect::<HashSet<_>>().len() * 2 > many[&class] {
            things.extend(places.iter().map(|p| (p.0, p.1)));
        }
    }
}

/// Which things were found, by what is told of each, and of how many that is.
/// What was there `before` another save was loaded counts only when there is
/// nothing else of the same thing.
fn found(
    mem: &Memory,
    things: &[(u32, usize)],
    before: &HashSet<(u32, usize)>,
) -> (HashSet<u32>, usize) {
    let all = Record::all(mem, things);
    let old = |r: &&(u32, usize, Record)| before.contains(&(r.0, r.1));
    let new: HashSet<u32> = all.iter().filter(|r| !old(r)).map(|r| r.0).collect();
    let now = |r: &&(u32, usize, Record)| !old(r) || !new.contains(&r.0);
    let known: HashSet<u32> = all.iter().map(|r| r.0).collect();
    let found = all.iter().filter(now).filter(|r| r.2.found);
    (found.map(|r| r.0).collect(), known.len())
}

/// The list of the missions done that has a mission at `at`: each with its
/// kind, 1 for the first of the kinds asked for.
fn mission_list(mem: &Memory, at: usize) -> Option<Vec<(u32, u32)>> {
    const MOST: usize = 8 * 2048;
    /// More kinds than were ever seen (3).
    const KINDS: u32 = 8;
    let (from, m) = mem.around(at, MOST)?;
    let pair = |i: usize| {
        let (hash, kind) = (word(&m, i), word(&m, i + 4));
        (i + 8 <= m.len() && hash != 0 && (1..=KINDS).contains(&kind)).then_some((hash, kind))
    };
    let mut first = at - from;
    let mut out = vec![pair(first)?];
    // It is in order, by the hash with its sign.
    let in_order = |a: (u32, u32), b: (u32, u32)| (a.0 as i32) < (b.0 as i32);
    while let Some(i) = first.checked_sub(8)
        && let Some(p) = pair(i)
        && in_order(p, out[0])
    {
        out.insert(0, p);
        first = i;
    }
    let mut last = at - from + 8;
    while let Some(p) = pair(last)
        && in_order(out[out.len() - 1], p)
    {
        out.push(p);
        last += 8;
    }
    Some(out)
}

/// The missions done: of the lists at `places`, the one that says the same
/// as the `shares`, or of each kind has at most two more or six fewer (a share
/// counts a few missions that are not in the list: two in a save of 50%, three
/// in one of 69%). A share stops at 100%, the list goes on: there it may have
/// any number more.
fn missions(
    mem: &Memory,
    places: &[usize],
    wanted: &Wanted,
    shares: &Counts,
) -> Option<(HashSet<u32>, u32, usize)> {
    let kinds = wanted.missions.kinds;
    // Of each kind how many, and whether that is all the share can tell.
    let told: Vec<(u32, bool)> = kinds
        .iter()
        .map(|(line, of)| {
            let share = shares.shares.get(line)?;
            let n = (share * *of as f32 / 100.0).round() as u32;
            Some((n, *share >= 99.99))
        })
        .collect::<Option<_>>()?;
    places
        .iter()
        .filter_map(|&at| {
            let list = mission_list(mem, at)?;
            let far = |(i, &(n, full)): (usize, &(u32, bool))| -> Option<u32> {
                // (What is of a kind past those asked for counts as the last.)
                let of = |kind: u32| (kind as usize).min(kinds.len()) == i + 1;
                let mine = list.iter().filter(|(_, kind)| of(*kind)).count() as u32;
                if mine > n {
                    (full || mine - n <= 2).then_some(if full { 0 } else { mine - n })
                } else {
                    (n - mine <= 6).then_some(n - mine)
                }
            };
            let far: Option<Vec<u32>> = told.iter().enumerate().map(far).collect();
            Some((far?.iter().sum::<u32>(), list, at))
        })
        // (Of those equally near the longest: an older copy has fewer.)
        .min_by_key(|(far, list, _)| (*far, std::cmp::Reverse(list.len())))
        .map(|(far, list, at)| (list.into_iter().map(|(hash, _)| hash).collect(), far, at))
}

/// What was looked through and how far it came, for the log.
#[derive(Debug, Clone, Copy, Default)]
struct Seen {
    /// All of the memory, the regions things were in, or around what was saved.
    through: &'static str,
    /// Why there are no counts.
    why: &'static str,
    /// How far the list of missions is from what the shares say.
    far: u32,
    /// In MB the region each was found in, 0 for not found: statistics,
    /// missions, things, kinds met, places completed.
    in_mb: [usize; 5],
    bytes: usize,
    regions: usize,
    /// Statistics in the game's table, and lines that had a share.
    statistics: usize,
    shares: usize,
    /// Things of which it is told whether they were found, how many were, the
    /// lists of kinds met, and how many are in those.
    things: [usize; 4],
}

/// Where the game keeps the state of its challenges while it runs: each by
/// its number, behind which is whether it is done.
#[derive(Debug, Clone, Default, PartialEq)]
struct Challenges(Vec<(u32, usize)>);

impl Challenges {
    /// Before the number: how far it is and its goal, each with 1 behind it (a
    /// whole number) or 2 (parts too); behind the number whether it
    /// is done, 1, and what fills the word up.
    const BEFORE: usize = 32;
    const LONG: usize = 40;

    /// What begins the record of a challenge, and whether it is done.
    fn record(m: &[u8]) -> Option<(u64, bool)> {
        let m = m.get(..Self::LONG)?;
        let kind = u64::from(word(m, 0)) | u64::from(word(m, 4)) << 32;
        let state = word(m, Self::BEFORE + 4);
        // (The kind is in the game's code, wherever that was loaded.)
        let code = (1 << 32..1 << 47).contains(&kind) && kind % 8 == 0;
        let fits = code && matches!(word(m, 20), 1 | 2) && word(m, 28) == word(m, 20);
        (fits && state & 0x00ff_fffe == 0x0001_0000).then_some((kind, state & 1 == 1))
    }

    /// All of them: by the `hits` there are already, else around where they
    /// `were`, else wherever they are. Else why not.
    fn of(
        mem: &Memory,
        numbers: &[u32],
        hits: &[usize],
        were: &[usize],
    ) -> Result<Self, &'static str> {
        let one = *numbers.first().ok_or("none are asked for")?;
        let is = |at: &usize| mem.bytes(*at, 4).is_some_and(|m| word(&m, 0) == one);
        let known: Vec<usize> = hits.iter().copied().filter(is).collect();
        if let Some(all) = Self::find(mem, &known, numbers) {
            return Ok(all);
        }
        let look = |ranges: &[(usize, usize)]| scan(mem, ranges, &[one], &HashSet::new()).hits;
        let near = look(&mem.ranges(&[], were));
        if let Some(all) = Self::find(mem, &near, numbers) {
            return Ok(all);
        }
        let first = look(&mem.regions);
        let all = Self::find(mem, &first, numbers);
        all.ok_or(if mem.late() {
            "it took too long"
        } else if first.is_empty() {
            "the first number is nowhere"
        } else {
            "not all of them in records of the known shape"
        })
    }

    /// All of them, from where the `first` of `numbers` may be: most are near
    /// it, but some can be hundreds of megabytes away.
    fn find(mem: &Memory, first: &[usize], numbers: &[u32]) -> Option<Self> {
        let all: HashSet<u32> = numbers.iter().copied().collect();
        let mut tried: HashSet<u64> = HashSet::new();
        first.iter().find_map(|&at| {
            let from = at.checked_sub(Self::BEFORE)?;
            let (kind, _) = Self::record(&mem.bytes(from, Self::LONG)?)?;
            if !tried.insert(kind) {
                return None;
            }
            let pieces = |&(base, size): &(usize, usize)| {
                let starts = (base..base + size).step_by(CHUNK);
                starts.map(move |s| (s, (CHUNK + Self::LONG).min(base + size - s)))
            };
            let mut pieces: Vec<(usize, usize)> = mem.regions.iter().flat_map(pieces).collect();
            pieces.sort_by_key(|p| p.0.abs_diff(at));
            let mut out: HashMap<u32, usize> = HashMap::new();
            let mut piece = vec![0u8; CHUNK + Self::LONG];
            for (start, long) in pieces {
                if mem.late() {
                    return None;
                }
                let m = &mut piece[..long];
                if !(mem.sweep)(start, m) {
                    continue;
                }
                for i in (0..=long.saturating_sub(Self::LONG)).step_by(8) {
                    if word(m, i) == kind as u32
                        && all.contains(&word(m, i + Self::BEFORE))
                        && Self::record(&m[i..]).is_some_and(|r| r.0 == kind)
                    {
                        out.insert(word(m, i + Self::BEFORE), start + i);
                    }
                }
                if out.len() == all.len() {
                    return Some(Self(out.into_iter().collect()));
                }
            }
            None
        })
    }

    /// Those done; none when they are not there any more.
    fn done(&self, copy: &dyn Fn(usize, &mut [u8]) -> bool) -> Option<HashSet<u32>> {
        let mut out = HashSet::new();
        for &(number, at) in &self.0 {
            let mut m = [0u8; Self::LONG];
            if !copy(at, &mut m) || word(&m, Self::BEFORE) != number {
                return None;
            }
            if Self::record(&m)?.1 {
                out.insert(number);
            }
        }
        Some(out)
    }
}

/// The kinds met: seven records of so many bytes, the kind's number so far
/// into each, then where its list is and how many are in it.
const KINDS: usize = 7;
const KIND: usize = 56;
const KIND_IS: usize = 16;
const KIND_AT: usize = 24;
const KIND_N: usize = 32;

/// The game's own tables of the kinds met, one for each of its kinds and one
/// behind the other: where the first of each place is, how many places and how
/// many kinds there are. Behind a place is one kind after another: which, a
/// yes (a bit more: it was studied too), and where the next is. They are as of
/// now, not as of the last save.
struct Live;

impl Live {
    const TABLE: usize = 24;
    const LONG: usize = KINDS * Self::TABLE;
    const ONE: usize = 16;
    const MOST: usize = 1 << 13;

    /// Whether the table at `at` of `m` has something in it, as its last byte
    /// says. (The three before that are whatever was there.)
    fn in_use(m: &[u8], at: usize) -> bool {
        word(m, at + 20) >> 24 == 1
    }

    /// Where the places of the table at `at` of `m` are, how many there are,
    /// and how many kinds; none when it is no such table.
    fn table(m: &[u8], at: usize) -> Option<(usize, usize, usize)> {
        let (places, n) = (long(m, at), word(m, at + 8) as usize);
        let kinds = word(m, at + 16) as usize;
        let fits = if n == 0 {
            places == 0 && kinds == 0
        } else {
            let aligned = places != 0 && places.is_multiple_of(8);
            aligned && n.max(kinds) <= Self::MOST && Self::in_use(m, at)
        };
        (fits && word(m, at + 12) == 0).then_some((places, n, kinds))
    }

    /// Whether the tables may begin at `at` of `m`: the first always has
    /// something, and two more do soon.
    fn begin(m: &[u8], at: usize) -> bool {
        Self::in_use(m, at) && {
            let tables = (0..KINDS).map(|k| Self::table(m, at + k * Self::TABLE));
            let tables: Option<Vec<_>> = tables.collect();
            tables.is_some_and(|t| t[0].1 > 0 && t.iter().filter(|t| t.1 > 0).count() >= 3)
        }
    }

    /// Those of `known` met, by the tables at `at`; none unless all of them
    /// are just as they say.
    fn met(mem: &Memory, at: usize, known: &HashSet<u32>) -> Option<HashSet<u32>> {
        let m = mem.bytes(at, Self::LONG).filter(|m| Self::begin(m, 0))?;
        let mut met = HashSet::new();
        for k in 0..KINDS {
            let (places, n, kinds) = Self::table(&m, k * Self::TABLE)?;
            let firsts = mem.bytes(places, n * 8).filter(|_| n > 0);
            if n > 0 && firsts.is_none() {
                return None;
            }
            let mut seen = 0;
            for place in 0..n {
                let mut next = long(firsts.as_deref()?, place * 8);
                while next != 0 {
                    let one = mem.bytes(next, Self::ONE)?;
                    let kind = word(&one, 0);
                    seen += 1;
                    if seen > kinds || kind as usize % n != place {
                        return None;
                    }
                    if word(&one, 4) & 1 != 0 && known.contains(&kind) {
                        met.insert(kind);
                    }
                    next = long(&one, 8);
                }
            }
            if seen != kinds {
                return None;
            }
        }
        (!met.is_empty()).then_some(met)
    }
}

impl Live {
    /// By those of the tables that begin at `all` that have the most.
    fn most(mem: &Memory, all: &[usize], known: &HashSet<u32>) -> Option<Met> {
        let met = all.iter().filter_map(|&at| {
            let kinds = Self::met(mem, at, known)?;
            let lists = KINDS;
            Some(Met { kinds, lists, at })
        });
        met.max_by_key(|m| m.kinds.len())
    }
}

/// The kinds met, as [`kinds_met`] has them.
struct Met {
    kinds: HashSet<u32>,
    /// How many lists there are, and where their records.
    lists: usize,
    at: usize,
}

/// The kinds met, in lists somewhere where the game puts together what it
/// saves. What is still there of a save `before` is not
/// taken for them.
fn kinds_met(
    mem: &Memory,
    records: &[usize],
    known: &HashSet<u32>,
    before: &[HashSet<u32>],
    again: Option<&HashSet<u32>>,
) -> Option<Met> {
    let mut best: Option<Met> = None;
    for &at in records {
        if let Some(m) = mem.bytes(at, KINDS * KIND) {
            let record = |k: usize| k * KIND;
            let is = |k: usize| word(&m, record(k) + KIND_IS) == k as u32;
            if !(0..KINDS).rev().all(is) {
                continue;
            }
            let list = |k: usize| {
                let n = word(&m, record(k) + KIND_N);
                let (room, n) = ((n & 0xffff) as usize, (n >> 16) as usize);
                match n {
                    0 => Some(Vec::new()),
                    _ if n > room => None,
                    _ => mem.words(long(&m, record(k) + KIND_AT), n),
                }
            };
            let Some(lists) = (0..KINDS).map(list).collect::<Option<Vec<_>>>() else {
                continue;
            };
            let met: HashSet<u32> = (lists.iter().flatten().copied())
                .filter(|h| known.contains(h))
                .collect();
            let lists = lists.iter().filter(|l| !l.is_empty()).count();
            let old = before.contains(&met) && again != Some(&met);
            // (As it makes them again, as a new one is met, the game leaves
            // the old record with no lists, or with none of the kinds asked
            // for: those read before stay.)
            if met.is_empty() {
                continue;
            }
            if !old && best.as_ref().is_none_or(|b| met.len() > b.kinds.len()) {
                best = Some(Met {
                    kinds: met,
                    lists,
                    at,
                });
            }
        }
    }
    best
}

/// What was read.
#[derive(Debug, Clone, Default)]
struct Found {
    /// (The things found are in it, not the kinds met.)
    counts: Counts,
    /// The kinds met, when they were there.
    met: Option<HashSet<u32>>,
    /// They are from the game's own tables: all of them, as of now.
    live: bool,
    /// Where the hashes, the things and the records were.
    places: Scan,
    /// Where it was found.
    at: Where,
    /// Which of the parts were there, and how far the missions' list is from
    /// the shares.
    parts: u8,
    far: u32,
    /// Far fewer of the things to find were there than the game had before:
    /// it is still putting them there.
    thin: bool,
    /// Where to glance to see whether it changed.
    watch: Option<Watch>,
}

const MISSIONS: u8 = 1;
const THINGS: u8 = 2;
const KINDS_MET: u8 = 4;
const COMPLETED: u8 = 8;
const PARTS: u8 = MISSIONS | THINGS | KINDS_MET | COMPLETED;

/// Where things were found, to look there first.
#[derive(Debug, Clone, Default)]
struct Where {
    /// One address in each region that has the tables or things to find.
    homes: Vec<usize>,
    /// Where the missions' list, the kinds' records and a race won were.
    saved: [Option<usize>; 3],
    /// The statistics' table was one in use.
    used: bool,
    /// Of so many things it was told whether they were found.
    things: usize,
    /// How far the missions' list was from the shares after a look through
    /// all of it: it may be so.
    far: u32,
}

/// What was read of the saves that were loaded before this one, which may
/// still be where it was.
#[derive(Debug, Default)]
struct Before {
    met: Vec<HashSet<u32>>,
    things: HashSet<(u32, usize)>,
    /// What the last of them said; the last of `met` is of it.
    counts: Option<Counts>,
    /// What the tables said as each was loaded, with the kinds met then: the
    /// same save loaded again has those again.
    loaded: Vec<(Counts, HashSet<u32>)>,
    /// So many were loaded before.
    saves: usize,
}

/// What part of the memory a look goes through.
#[derive(Clone, Copy)]
enum Through<'a> {
    All,
    /// The regions things were in, and around what was saved.
    Home(&'a Where),
    /// Around what was saved; the rest is where it was.
    Again(&'a Where, &'a Scan),
}

/// Looks for what is asked for. What was `before` is not what is looked for.
fn search(
    mem: &Memory,
    wanted: &Wanted,
    before: &Before,
    through: Through,
    seen: &mut Seen,
) -> Option<Found> {
    let anchors = wanted.missions.first;
    let needles: Vec<u32> = [WON, PROGRESS]
        .into_iter()
        .chain(anchors.iter().copied())
        .chain(wanted.places.iter().copied().take(Activities::NEEDLES))
        .chain(wanted.challenges.first().copied())
        .collect();
    let known: HashSet<u32> = wanted.found.iter().copied().collect();
    let saved = |at: &Where| -> Vec<usize> { at.saved.iter().flatten().copied().collect() };
    let (name, ranges, were) = match through {
        Through::All => ("all", mem.regions.clone(), None),
        Through::Home(at) => ("home", mem.ranges(&at.homes, &saved(at)), None),
        Through::Again(at, places) => ("again", mem.ranges(&[], &saved(at)), Some(places)),
    };
    seen.through = name;
    seen.bytes = ranges.iter().map(|r| r.1).sum();
    seen.regions = ranges.len();
    let places = match were {
        None => {
            let mut places = scan(mem, &ranges, &needles, &known);
            let find = |what: &[usize]| pointers(mem, &ranges, what);
            places_of(mem, &mut places.things, find);
            places
        }
        Some(were) => {
            let mut now = scan(mem, &ranges, &needles, &HashSet::new());
            let outside = |at: &&usize| !ranges.iter().any(|r| (r.0..r.0 + r.1).contains(*at));
            now.hits.extend(were.hits.iter().filter(outside));
            now.kinds.extend(were.kinds.iter().filter(outside));
            now.things.clone_from(&were.things);
            now.live.extend(were.live.iter().filter(outside));
            now
        }
    };
    if mem.late() {
        seen.why = "it took too long";
        return None;
    }
    let done = completed(mem, &places.hits, wanted.places);
    let (races, won_at, hits) = races_won(mem, places.hits.clone(), wanted.races);
    let is_anchor = |at: &usize| {
        mem.bytes(*at, 4)
            .is_some_and(|m| anchors.contains(&word(&m, 0)))
    };
    let (anchored, hits): (Vec<usize>, Vec<usize>) = hits.iter().partition(|at| is_anchor(at));
    let (mut counts, all, used, table) = match statistics(mem, &hits, wanted) {
        Ok(read) => read,
        Err(why) => {
            seen.why = why;
            return None;
        }
    };
    if let Through::Home(at) | Through::Again(at, _) = through
        && at.used
        && !used
    {
        seen.why = "the table is no longer in use";
        return None;
    }
    seen.statistics = all;
    seen.shares = counts.shares.len();
    let list = missions(mem, &anchored, wanted, &counts);
    let list_at = list.as_ref().map(|l| l.2);
    let far = list.as_ref().map_or(0, |l| l.1);
    counts.missions = list.map(|l| l.0).unwrap_or_default();
    counts.races = races;
    let places_table = done.as_ref().map(|d| d.1);
    let done_at = places_table.map(|t| t.at);
    if let Some(((done, vaults), _)) = done {
        (counts.completed, counts.vaults) = (Some(done), vaults);
    }
    let (found, things) = found(mem, &places.things, &before.things);
    seen.things[..2].copy_from_slice(&[things, found.len()]);
    counts.found = found;
    // (The same save again: as it was loaded, its kinds are those of then.)
    let tables = of_the_tables(&counts, false);
    let again = before.loaded.iter().find(|l| l.0 == tables).map(|l| &l.1);
    let live = Live::most(mem, &places.live, &known);
    let is_live = live.is_some();
    let met = live.or_else(|| kinds_met(mem, &places.kinds, &known, &before.met, again));
    if let Some(met) = &met {
        seen.things[2..].copy_from_slice(&[met.lists, met.kinds.len()]);
    }
    let met_at = met.as_ref().map(|m| m.at);
    let thing_at = places.things.first().map(|t| t.1);
    seen.far = far;
    seen.in_mb = [Some(table), list_at, thing_at, met_at, done_at].map(|at| mem.mb(at));
    let parts = [
        (list_at.is_some(), MISSIONS),
        (things > 0, THINGS),
        (met_at.is_some(), KINDS_MET),
        (done_at.is_some(), COMPLETED),
    ];
    let parts = parts.iter().filter(|p| p.0).fold(0, |all, p| all | p.1);
    let homes: BTreeMap<usize, usize> = (places.things.iter().map(|t| t.1))
        .chain([Some(table), done_at].into_iter().flatten())
        .filter_map(|at| Some((mem.region(at)?.0, at)))
        .collect();
    let at = Where {
        homes: homes.into_values().collect(),
        saved: [list_at, met_at, won_at],
        used,
        things,
        far,
    };
    let watch = Watch {
        table,
        used,
        places: places_table,
    };
    Some(Found {
        counts,
        met: met.map(|m| m.kinds),
        live: is_live,
        places,
        at,
        parts,
        far,
        thin: false,
        watch: Some(watch),
    })
}

/// Times between searches that fail: twice as long each time.
#[derive(Debug, Clone, Copy, Default)]
struct Backoff {
    fails: u32,
    next: Option<Instant>,
    /// When the last one ended, and how long it took.
    last: Option<(Instant, Duration)>,
    /// All was found since a save was loaded: what is missing then is not
    /// what the game still loads.
    whole: bool,
}

impl Backoff {
    fn due(&self, now: Instant) -> bool {
        self.next.is_none_or(|at| now >= at)
    }

    /// `first` after the first failure, at most 512 times that (some 40 min
    /// for all of the memory, 85 for the challenges): on a PC short of memory
    /// a look through all of it may hold the game up.
    fn failed(&mut self, first: Duration, now: Instant) {
        self.next = Some(now + first * (1 << self.fails.min(9)));
        self.fails += 1;
    }

    /// A save is loaded: one more try soon, unless it failed often.
    fn load(&mut self) {
        if self.fails < 4 {
            self.next = None;
            self.whole = false;
        }
    }

    /// Whether the last one has rested, `least` and [`RESTS`] times what it
    /// took. (What the game has only as it saves is missing again and again:
    /// a look through all of the memory each time takes the game's frames.)
    /// The first ones after a load, and when nothing at all is there (no
    /// `least`), rest less.
    fn rested(&self, least: Option<Duration>, now: Instant) -> bool {
        self.last.is_none_or(|(ended, took)| {
            let rest = match least {
                Some(least) if self.whole || self.fails >= 4 => least.max(took * RESTS),
                _ => took * 4,
            };
            now >= ended + rest
        })
    }

    /// One that took so long ended `now`.
    fn ended(&mut self, took: Duration, now: Instant) {
        self.last = Some((now, took));
    }

    /// Nothing is missing.
    fn found(&mut self) {
        (self.fails, self.next, self.whole) = (0, None, true);
    }
}

/// The wait after all the memory was looked through and something was
/// missing, at first; and after the challenges were not found.
const AFTER_ALL: Duration = Duration::from_secs(5);
const AFTER_NONE: Duration = Duration::from_secs(10);
/// So long at most all of the memory is looked through: when what matters was
/// found where it was, and when nothing was. (On a PC short of memory most of
/// it is on the disk; meanwhile nothing new is counted.)
const LONGEST: [Duration; 2] = [Duration::from_secs(60), Duration::from_secs(240)];
/// So many times as long as it took nothing looks through all of the memory
/// again, unless a save is loaded, nothing is where it was, or someone waits
/// for it.
const RESTS: u32 = 20;
/// And so long at least, when what matters was found; and after a look for
/// the challenges.
const RESTED: Duration = Duration::from_secs(600);
const A_MINUTE: Duration = Duration::from_secs(60);

/// Where things were found, kept from one save to the next.
#[derive(Debug, Default)]
struct Finder {
    at: Where,
    /// Between looks through all of the memory that miss something.
    all: Backoff,
    /// The game's own tables of the kinds met were there: when they are not,
    /// it is loading a save, and all of the memory has only half of it.
    had_live: bool,
    /// What the game's own table last said: the things found, where it was,
    /// and how many saves were loaded before it. By it a stale copy is told.
    home: Option<(HashSet<u32>, Where, usize)>,
}

impl Finder {
    /// All of it is there, as much as before.
    fn good(&self, found: &Found) -> bool {
        found.parts == PARTS && found.far <= self.at.far && !self.thin(found)
    }

    fn thin(&self, found: &Found) -> bool {
        found.at.things * 10 < self.at.things * 9
    }

    fn remember(&mut self, found: &Found) {
        let at = &found.at;
        self.at.homes.clone_from(&at.homes);
        for (had, is) in self.at.saved.iter_mut().zip(at.saved) {
            *had = is.or(*had);
        }
        self.at.used = at.used;
        self.at.things = self.at.things.max(at.things);
    }

    /// Looks where things were: `known`, only where the game may have put
    /// something new. When something is missing there, all of the memory, but
    /// not too often unless `forced`, and not while the save is being `loaded`:
    /// then that takes over a minute, and finds what is half there.
    ///
    /// What a look beyond the table brings that the table has not said is
    /// asked of the table again before it is kept (`confirm`).
    #[allow(clippy::too_many_arguments)]
    fn read(
        &mut self,
        mem: &Memory,
        wanted: &Wanted,
        before: &Before,
        known: Option<&Scan>,
        forced: bool,
        loaded: bool,
        now: Instant,
    ) -> (Option<Found>, Seen) {
        let (mut found, seen) = self.read_where(mem, wanted, before, known, forced, loaded, now);
        self.confirm(mem, wanted, before, seen.through, &mut found);
        (found, seen)
    }

    /// A look through all of the memory can take old copies of the game's
    /// table with it, and so find things not done. What it tells of that the
    /// table has not said is asked of the table where that was last seen, and
    /// only what it confirms stays; and of the copy nothing is kept, so that
    /// no later look or glance goes by it. Not when another save was loaded
    /// since: then the table may be elsewhere, and where it was is the old one.
    /// (A look at places known already, `again`, brings no new ones.)
    fn confirm(
        &mut self,
        mem: &Memory,
        wanted: &Wanted,
        before: &Before,
        through: &str,
        found: &mut Option<Found>,
    ) {
        let Some(f) = found.as_mut().filter(|f| f.parts & THINGS != 0) else {
            return;
        };
        if self.thin(f) {
            return;
        }
        if through == "home" {
            self.home = Some((f.counts.found.clone(), f.at.clone(), before.saves));
        }
        let Some((had, at, _)) = (self.home.as_ref())
            .filter(|h| through == "all" && h.2 == before.saves && !f.counts.found.is_subset(&h.0))
        else {
            return;
        };
        let things = at.things;
        let table = search(mem, wanted, before, Through::Home(at), &mut Seen::default());
        let Some(table) = table.filter(|t| t.parts & THINGS != 0 && t.at.things * 10 >= things * 9)
        else {
            return; // (The table is not there: what was read stays.)
        };
        // (What it says less than before is no word of it.)
        if f.counts.found.is_subset(&table.counts.found) || !had.is_subset(&table.counts.found) {
            return;
        }
        tracing::info!(
            kept = table.counts.found.len(),
            said = f.counts.found.len(),
            "checklist: things found only in old copies of the game's table were left out"
        );
        f.counts.found.clone_from(&table.counts.found);
        f.places.things = table.places.things;
        f.at.homes.clone_from(&table.at.homes);
        f.at.things = table.at.things;
        self.at.homes.clone_from(&table.at.homes);
        self.at.things = table.at.things;
        self.home = Some((table.counts.found, table.at, before.saves));
    }

    /// The look itself: where things were, and else all of the memory.
    #[allow(clippy::too_many_arguments)]
    fn read_where(
        &mut self,
        mem: &Memory,
        wanted: &Wanted,
        before: &Before,
        known: Option<&Scan>,
        forced: bool,
        loaded: bool,
        now: Instant,
    ) -> (Option<Found>, Seen) {
        let mut first = None;
        if !self.at.homes.is_empty() && !nowhere() {
            let at = &self.at;
            let through = known.map_or(Through::Home(at), |p| Through::Again(at, p));
            let mut seen = Seen::default();
            // (All of it there: some may be on the disk.)
            let whole = Memory {
                regions: mem.regions.clone(),
                copy: mem.copy,
                sweep: mem.copy,
                until: mem.until,
            };
            let found = search(&whole, wanted, before, through, &mut seen);
            if let Some(f) = found.as_ref().filter(|f| self.good(f)) {
                self.all.found();
                self.remember(f);
                return (found, seen);
            }
            let torn = self.had_live && !found.as_ref().is_some_and(|f| f.live);
            if loaded || torn {
                return (found.filter(|f| !self.thin(f)), seen);
            }
            first = Some((found, seen));
        }
        let some = first.as_ref().is_some_and(|f| f.0.is_some());
        let rested = self.all.rested(some.then_some(RESTED), now);
        if !(forced || self.all.due(now) && rested) {
            return first.unwrap_or_default();
        }
        let mut seen = Seen::default();
        let began = Instant::now();
        let all = Memory {
            regions: mem.regions.clone(),
            copy: mem.copy,
            // (Nothing at all was found: it may have been put on the disk.)
            sweep: if !some && self.all.fails % 2 == 1 {
                mem.copy
            } else {
                mem.sweep
            },
            until: Some(now + LONGEST[usize::from(!some)]),
        };
        let free = free_ram().0;
        LEFT_OUT.store(0, Ordering::Relaxed);
        let mut found = search(&all, wanted, before, Through::All, &mut seen);
        if let Some(f) = &mut found {
            f.thin = self.thin(f);
        }
        let took = began.elapsed();
        let parts = found.as_ref().map_or(0, |f| f.parts);
        told_of_all("counts", &all, took, free, parts);
        match &found {
            // (Nothing to compare the list with yet.)
            Some(f) if f.parts == PARTS => self.all.found(),
            _ => {
                if all.late() {
                    // (Not soon again: it would not be done then either.)
                    self.all.fails = self.all.fails.max(6);
                }
                self.all
                    .failed(AFTER_ALL, now + Duration::from_secs(took.as_secs()));
            }
        }
        self.all.ended(took, now + took);
        // (Nor is less of it taken, as pages on the disk were left out.)
        let things = |f: &Option<Found>| f.as_ref().map_or(0, |f| f.at.things);
        let less = first
            .as_ref()
            .is_some_and(|f| things(&f.0) > things(&found));
        if let Some(f) = found.as_ref().filter(|_| !less) {
            self.remember(f);
            self.at.far = f.far;
            return (found, seen);
        }
        first.filter(|f| f.0.is_some()).unwrap_or((None, seen))
    }
}

/// In a build for tests: as if nothing were where it was.
fn nowhere() -> bool {
    #[cfg(feature = "pilot")]
    return std::env::var_os("LOCAL_ACHIEVEMENTS_NOWHERE").is_some();
    #[cfg(not(feature = "pilot"))]
    false
}

/// The game's own heaps: private memory it reads and writes, what is next to
/// each other as one.
pub(crate) fn regions() -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut at = 0x1_0000usize;
    loop {
        // SAFETY: plain numbers, filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of this process's own address space.
        let got = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        if got == 0 || info.RegionSize == 0 {
            break;
        }
        let base = info.BaseAddress as usize;
        if info.State == MEM_COMMIT
            && info.Type == MEM_PRIVATE
            && info.Protect == PAGE_READWRITE
            && info.RegionSize <= MOST
        {
            match out.last_mut() {
                Some(last) if last.0 + last.1 == base => last.1 += info.RegionSize,
                _ => out.push((base, info.RegionSize)),
            }
        }
        let Some(next) = base.checked_add(info.RegionSize) else {
            break;
        };
        at = next;
    }
    out.retain(|r| r.1 >= LEAST);
    out
}

fn memory() -> Memory<'static> {
    // (With memory to spare nothing of the game's is on the disk: what is not
    // there then is empty.)
    let (free, all) = free_ram();
    let spare = free >= (all / 8).max(4 << 30);
    Memory {
        regions: regions(),
        copy: &copy,
        sweep: if spare { &copy_present } else { &copy },
        until: None,
    }
}

/// The PC's memory in bytes: what is free of it, and all.
fn free_ram() -> (u64, u64) {
    // SAFETY: plain numbers, filled in by the query, which is told its length.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of_val(&m) as u32;
        GlobalMemoryStatusEx(&mut m);
        (m.ullAvailPhys, m.ullTotalPhys)
    }
}

/// How much [`copy_present`] left out since the last look began.
static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// A line in the log about each look through all of the memory: these are
/// what may be felt in the game.
fn told_of_all(what: &str, mem: &Memory, took: Duration, free: u64, parts: u8) {
    let gb = |bytes: u64| (bytes as f64 / (1u64 << 30) as f64 * 10.0).round() / 10.0;
    tracing::info!(
        what,
        gb = gb(mem.regions.iter().map(|r| r.1 as u64).sum()),
        empty_gb = gb(LEFT_OUT.load(Ordering::Relaxed)),
        ms = took.as_millis() as u64,
        free_gb_before = gb(free),
        free_gb = gb(free_ram().0),
        parts,
        late = mem.late(),
        "checklist: all of the game's memory was looked through"
    );
}

/// As [`copy`], but only of the pages that are in the PC's memory; the others
/// are as zeros, and where there is none it is false. To read a page brings
/// it there: a port gives back those whose content it has on the card (some
/// gigabytes, which stay the game's), and a look would fetch them all again.
fn copy_present(base: usize, to: &mut [u8]) -> bool {
    const PAGE: usize = 1 << 12;
    const MANY: usize = 512;
    if to.is_empty() {
        return true;
    }
    let first = base & !(PAGE - 1);
    let n = (base + to.len() - first).div_ceil(PAGE);
    if n > MANY {
        return copy(base, to);
    }
    // Each page's address, and in its place the answer: bit 0 is whether it
    // is there.
    let mut pages = [[0usize; 2]; MANY];
    for (i, page) in pages[..n].iter_mut().enumerate() {
        page[0] = first + i * PAGE;
    }
    // SAFETY: this process, and `n` entries of two words as the query has
    // them.
    let ok = unsafe {
        K32QueryWorkingSetEx(
            GetCurrentProcess(),
            pages.as_mut_ptr().cast(),
            (n * size_of::<[usize; 2]>()) as u32,
        )
    };
    let there = |i: usize| ok == 0 || pages[i][1] & 1 == 1;
    let many = (0..n).filter(|&i| there(i)).count();
    LEFT_OUT.fetch_add(((n - many) * PAGE) as u64, Ordering::Relaxed);
    if many == n {
        return copy(base, to);
    }
    let end = base + to.len();
    let mut i = 0;
    while i < n {
        let is = there(i);
        let from = i;
        while i < n && there(i) == is {
            i += 1;
        }
        let part = (first + from * PAGE).max(base)..(first + i * PAGE).min(end);
        let part = &mut to[part.start - base..part.end - base];
        if !is {
            part.fill(0);
        } else if !copy((first + from * PAGE).max(base), part) {
            return false;
        }
    }
    many > 0
}

/// Copies the memory at `base` into `to`: through the system, so that a
/// region the game frees meanwhile is a failure and not a crash.
pub(crate) fn copy(base: usize, to: &mut [u8]) -> bool {
    let mut got = 0usize;
    // SAFETY: this process's memory, into a buffer of its stated length.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            base as *const _,
            to.as_mut_ptr().cast(),
            to.len(),
            &mut got,
        )
    };
    ok != 0 && got == to.len()
}

/// What is asked of the thread that reads.
struct Work {
    job: Option<(Wanted, PathBuf)>,
    /// Someone waits for an answer, be it that there is none.
    asked: bool,
    /// The title's reports of progress since the last look at this.
    reports: u32,
    /// Those of them that tell what it told already.
    again: u32,
    /// There are no counts yet: a report is of a save being loaded.
    first: bool,
    runs: bool,
}

static WORK: Mutex<Work> = Mutex::new(Work {
    job: None,
    asked: false,
    reports: 0,
    again: 0,
    first: true,
    runs: false,
});
static WOKEN: Condvar = Condvar::new();

/// How long after the title's first report it is looked, and between two
/// looks.
const APART: Duration = Duration::from_millis(2500);
/// How many looks there are for a load: what they miss the game's next save
/// has.
const LOOKS: u32 = 5;
/// So long after a load began only where things were is looked: the game may
/// still be at it.
const LOADED: Duration = Duration::from_secs(30);
/// So long after a load began all of it still zero is a new game.
const NEW_GAME: Duration = Duration::from_secs(12);
/// The first looks are not begun again within this.
const BURST: Duration = Duration::from_secs(45);
/// How often it is seen whether the game saved.
const EVERY: Duration = Duration::from_secs(1);
/// How long after that its save is read.
const SETTLED: Duration = Duration::from_millis(300);

/// Reads the counts on a thread of its own, behind the game's; the list
/// gets them through `larp_achievements::counts_read`.
pub fn ask(wanted: Wanted, folder: PathBuf) {
    wake(wanted, folder, |work| work.asked = true);
}

/// The title reported progress: a save is being loaded (surely so when it is
/// the `first` time, else when it tells `again` what it told), or something
/// was done in the game.
pub fn follow(wanted: Wanted, folder: PathBuf, first: bool, again: bool) {
    wake(wanted, folder, |work| {
        work.reports += 1;
        work.again += u32::from(again);
        work.first = first;
    });
}

fn wake(wanted: Wanted, folder: PathBuf, what: impl FnOnce(&mut Work)) {
    let mut work = WORK.lock().unwrap_or_else(PoisonError::into_inner);
    work.job = Some((wanted, folder));
    what(&mut work);
    if !work.runs {
        work.runs = true;
        std::thread::spawn(run);
    }
    drop(work);
    WOKEN.notify_all();
}

/// What was found since a load.
#[derive(Default)]
struct Got {
    counts: Option<Counts>,
    met: Option<HashSet<u32>>,
    /// The kinds met are all of them, as of the last look.
    live: bool,
    places: Scan,
    before: Before,
    /// The last look found far fewer things than there are.
    thin: bool,
    /// The last look found nothing that was not known.
    same: bool,
    /// Where the challenges' state is, and those done as of now.
    challenges: Option<Challenges>,
    achieved: HashSet<u32>,
    /// Where to glance at the game's tables, and what the last glance that
    /// was news said.
    watch: Option<Watch>,
    glanced: Option<Counts>,
    glanced_met: Option<Option<HashSet<u32>>>,
    /// What the tables said and the kinds met as it was loaded.
    loaded: Option<(Counts, HashSet<u32>)>,
    /// The game's own tables of the kinds met were there and are not now, only
    /// some of its lists: mostly it is letting them go for another save.
    torn: bool,
    /// A look found less than before: another save, which the list is to be
    /// told of before what was read of it.
    gone: bool,
    /// A glance found only the statistics that always move (time played,
    /// distances) moved: taken in, with no look for it.
    stats_moved: bool,
}

/// The same, but for the statistics, which move all the time as the game is
/// played (time, distances): what is news of a look or a glance.
fn same_but_stats(a: &Counts, b: &Counts) -> bool {
    // (Each of them named: one added later is compared or left out here.)
    let Counts {
        shares,
        counters,
        marks,
        any,
        missions,
        found,
        met,
        rows,
        challenges,
        races,
        completed,
        vaults,
        stats: _,
    } = a;
    *shares == b.shares
        && *counters == b.counters
        && *marks == b.marks
        && *any == b.any
        && *missions == b.missions
        && *found == b.found
        && *met == b.met
        && *rows == b.rows
        && *challenges == b.challenges
        && *races == b.races
        && *completed == b.completed
        && *vaults == b.vaults
}

/// Where the challenges were, and how the looks for them went; kept from one
/// save to the next.
#[derive(Default)]
struct Sought {
    were: Vec<usize>,
    wait: Backoff,
    said: &'static str,
}

impl Sought {
    fn due(&self, now: Instant) -> bool {
        self.wait.due(now) && self.wait.rested(Some(A_MINUTE), now)
    }
}

impl Got {
    /// Another save is loaded: nothing of the one before is kept, only what
    /// and where it was is known.
    fn over(&mut self) {
        /// So many saves back.
        const MOST: usize = 8;
        let mut before = std::mem::take(&mut self.before);
        before.saves += 1;
        if let (Some(counts), Some(met)) = (self.counts.take(), self.met.take()) {
            before.met.retain(|b| *b != met);
            before.met.push(met);
            let many = before.met.len().saturating_sub(MOST);
            before.met.drain(..many);
            before.things = self.places.things.drain(..).collect();
            before.counts = Some(counts);
        }
        if let Some(loaded) = self.loaded.take() {
            before.loaded.retain(|l| l.0 != loaded.0);
            before.loaded.push(loaded);
            let many = before.loaded.len().saturating_sub(MOST);
            before.loaded.drain(..many);
        }
        *self = Self {
            before,
            ..Self::default()
        };
    }

    fn lacks_challenges(&self) -> bool {
        self.challenges.is_none() && self.counts.is_some()
    }

    /// What the game has of its challenges is the state of now: where it is
    /// has to be found once.
    fn look_for_challenges(&mut self, wanted: &Wanted, sought: &mut Sought) {
        let since = Instant::now();
        let free = free_ram().0;
        LEFT_OUT.store(0, Ordering::Relaxed);
        let mem = Memory {
            until: Some(since + LONGEST[0]),
            ..memory()
        };
        let find = || Challenges::of(&mem, wanted.challenges, &self.places.hits, &sought.were);
        let found = std::panic::catch_unwind(std::panic::AssertUnwindSafe(find));
        let found = found.unwrap_or(Err("the look stopped on an error"));
        let took = since.elapsed();
        let ms = took.as_millis() as u64;
        // (One that was not done at once went through all of it.)
        if found.is_err() || took >= Duration::from_secs(2) {
            told_of_all("challenges", &mem, took, free, u8::from(found.is_ok()));
        }
        let why = match found {
            Ok(all) => {
                sought.were = all.0.iter().map(|c| c.1).collect();
                sought.wait.found();
                self.challenges = Some(all);
                "found"
            }
            Err(why) => {
                sought.wait.failed(AFTER_NONE, Instant::now());
                why
            }
        };
        sought.wait.ended(took, Instant::now());
        // (Not the same line again and again.)
        if why == "found" || sought.said != why {
            sought.said = why;
            tracing::info!(why, ms, "checklist: the game's challenges were looked for");
        }
    }

    /// Looks how the challenges stand, and whether that is news.
    fn challenged(&mut self) -> bool {
        let Some(places) = &self.challenges else {
            return false;
        };
        match places.done(&copy) {
            Some(done) => std::mem::replace(&mut self.achieved, done) != self.achieved,
            None => {
                self.challenges = None;
                false
            }
        }
    }

    /// All of it was found.
    fn whole(&self) -> bool {
        !self.thin
            && self.met.is_some()
            && self.counts.as_ref().is_some_and(|c| !c.missions.is_empty())
    }

    /// Takes what one more look found, and tells whether that is news. It is
    /// how all of it is now; only the lists the game makes as it saves are not
    /// always there: then those before stay. When the game says less of a line
    /// than it did, it is another save.
    fn add(&mut self, found: Option<Found>) -> bool {
        let Some(Found {
            mut counts,
            met,
            live,
            places,
            watch,
            thin,
            ..
        }) = found
        else {
            return false;
        };
        self.watch = watch;
        let less = |had: &Counts| {
            let mut shares = counts.shares.iter();
            shares.any(|(of, share)| had.shares.get(of).is_some_and(|n| share + 0.01 < *n))
        };
        if (self.counts.as_ref()).is_some_and(|had| less(had) || leap(had, &counts)) {
            self.over();
            self.gone = true;
        }
        (self.places, self.thin) = (places, thin);
        if let Some(had) = &self.counts {
            counts.races.extend(&had.races);
            if counts.missions.is_empty() {
                counts.missions.clone_from(&had.missions);
            }
        }
        // (The same save again: the game told its progress once more.)
        let again = (self.before.counts.as_ref()).is_some_and(|b| same_but_stats(b, &counts));
        let last = self.before.met.last().filter(|_| again);
        let met = met.or_else(|| self.met.as_ref().or(last).cloned());
        if self.loaded.is_none()
            && let Some(met) = &met
        {
            self.loaded = Some((of_the_tables(&counts, false), met.clone()));
        }
        // (The statistics that always move are taken, but are no news.)
        let news = self
            .counts
            .as_ref()
            .is_none_or(|c| !same_but_stats(c, &counts))
            || self.met != met
            || self.live != live;
        self.torn |= self.live && !live;
        self.live = live;
        (self.counts, self.met, self.same) = (Some(counts), met, !news);
        news
    }

    /// Glances at the game's tables, and at what is told of each thing to
    /// find (the game marks one found as it is picked up, not only as it
    /// saves): whether they say something else than what was read (`Some`),
    /// and whether that is less (another save). That they are not where they
    /// were is news too, once.
    fn glance(&mut self, mem: &Memory, wanted: &Wanted) -> Option<bool> {
        let had = self.counts.as_ref()?;
        let watch = self.watch?;
        let Some(mut now) = glance(mem, &watch, wanted) else {
            self.watch = None;
            return Some(false);
        };
        let mut had = of_the_tables(had, now.completed.is_some());
        if !self.places.things.is_empty() {
            now.found = found(mem, &self.places.things, &self.before.things).0;
            had.found.clone_from(&self.counts.as_ref()?.found);
        }
        // The statistics move as the game is played (time, distances): they
        // are taken in, but are no reason to read it all again.
        let stats = std::mem::take(&mut now.stats);
        if let Some(counts) = self.counts.as_mut()
            && counts.stats != stats
        {
            counts.stats = stats;
            self.stats_moved = true;
        }
        // The kinds met: by them two saves one soon after the other differ,
        // when the tables say the same.
        let met = self.met.as_ref().filter(|_| self.live).and_then(|met| {
            let known: HashSet<u32> = wanted.found.iter().copied().collect();
            let now = Live::most(mem, &self.places.live, &known).map(|m| m.kinds);
            if now.as_ref() == Some(met) || self.glanced_met.as_ref() == Some(&now) {
                return None;
            }
            let another = (now.as_ref())
                .is_some_and(|now| !met.is_subset(now) || now.len() >= met.len() + AT_ONCE);
            Some((another, now))
        });
        let met = met.map(|(another, now)| {
            self.glanced_met = Some(now);
            another
        });
        if now == had || self.glanced.as_ref() == Some(&now) {
            return met;
        }
        let another = fewer(&had, &now)
            || leap(&had, &now)
            || now.found.difference(&had.found).count() >= AT_ONCE;
        self.glanced = Some(now);
        Some(another || met == Some(true))
    }

    fn counts(&self) -> Option<Counts> {
        let mut counts = self.counts.clone()?;
        counts.found.extend(self.met.iter().flatten());
        counts.met = self.live;
        counts.challenges.clone_from(&self.achieved);
        Some(counts)
    }
}

/// When to look next for what a load left, and how often still.
struct Looks {
    began: Instant,
    next: Instant,
    left: u32,
}

impl Looks {
    /// The title reported progress, `load` when a save is being loaded.
    /// Whether these are new looks. (What is done in the game is in its next
    /// save.)
    fn reported(looks: &mut Option<Looks>, load: bool, now: Instant) -> bool {
        if let Some(l) = looks {
            let gone = (now - l.began).as_secs() as u32 / 5;
            l.left = l.left.max(LOOKS.saturating_sub(gone));
            return false;
        }
        if load {
            *looks = Some(Looks {
                began: now,
                next: now + APART,
                left: LOOKS,
            });
        }
        load
    }
}

/// Whether the reports of what was told already, with one more `now`, are of
/// a save being loaded: all the progress is told again, each a second after
/// the other.
fn is_load(reports: &mut Vec<Instant>, now: Instant) -> bool {
    const MANY: usize = 4;
    const WITHIN: Duration = Duration::from_secs(15);
    reports.push(now);
    reports.retain(|at| now - *at < WITHIN);
    reports.len() >= MANY
}

/// The loads as the title's reports tell of them: about one a second, of
/// each achievement once, for over a minute.
#[derive(Default)]
struct Loads {
    /// Those of what was told already, and any that belong to no load's row.
    again: Vec<Instant>,
    others: Vec<Instant>,
    /// The last report of the row the last load began.
    row: Option<Instant>,
}

impl Loads {
    /// A report `now`, of what was told already or not, or the `first`:
    /// whether a save began to be loaded. What is left of a load's row is no
    /// news, however long it goes on. (A save that has little of the one
    /// before tells little again, but is a row of its own.)
    fn reported(&mut self, again: bool, first: bool, now: Instant) -> bool {
        const APART: Duration = Duration::from_secs(10);
        self.row = self.row.filter(|at| now - *at < APART).map(|_| now);
        let again = again && is_load(&mut self.again, now);
        let other = self.row.is_none() && is_load(&mut self.others, now);
        let load = first || again || other;
        if load {
            *self = Loads {
                row: Some(now),
                ..Loads::default()
            };
        }
        load
    }
}

/// When the newest of the saves was written.
fn saved(folder: &Path) -> Option<SystemTime> {
    fn of(dir: &Path, deep: u32) -> Option<SystemTime> {
        let each = std::fs::read_dir(dir).ok()?.flatten().filter_map(|e| {
            let meta = e.metadata().ok()?;
            if meta.is_dir() && deep > 0 {
                of(&e.path(), deep - 1)
            } else {
                meta.modified().ok()
            }
        });
        each.max()
    }
    // Each title's `saves`, not the rest of its data. (Not into the folder of
    // one version of a save: while that is open, no folder above it can be
    // renamed. A new version is seen in the folder it is in.)
    let titles = data_dirs(folder).iter().flat_map(|data| {
        let titles = std::fs::read_dir(data).into_iter().flatten().flatten();
        titles.filter_map(|title| of(&title.path().join("saves"), 3))
    });
    titles.max()
}

/// The folders with each title's data, found once: as the game is told by
/// VODKA, else beside the mods, else one the game was given, in its
/// environment or its command line (another port may keep them anywhere).
fn data_dirs(folder: &Path) -> &'static [PathBuf] {
    static DIRS: OnceLock<Vec<PathBuf>> = OnceLock::new();
    DIRS.get_or_init(|| {
        let given = std::env::vars_os().map(|v| v.1);
        let given = given.chain(std::env::args_os().skip(1));
        let dirs = if no_saves() {
            Vec::new()
        } else {
            let told = std::env::var_os("LARP_DATA_DIR").map(PathBuf::from);
            let told = told.or_else(|| Some(folder.parent()?.join("data")));
            data_dirs_of(told, given)
        };
        match dirs.is_empty() {
            true => tracing::info!("checklist: no saves folder; the game's counts are glanced at"),
            false => tracing::info!(?dirs, "checklist: the saves are followed"),
        }
        dirs
    })
}

/// Of `told` and of the folders `given` (a value may be `name=folder`) those
/// that have a title's `saves`: a title's folder is named by its number.
fn data_dirs_of(
    told: Option<PathBuf>,
    given: impl Iterator<Item = std::ffi::OsString>,
) -> Vec<PathBuf> {
    let is_title = |p: &Path| {
        let name = p.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        name.len() == 8 && name.bytes().all(|b| b.is_ascii_hexdigit()) && p.join("saves").is_dir()
    };
    let has_titles = |dir: &Path| {
        let titles = std::fs::read_dir(dir).into_iter().flatten().flatten();
        titles.take(1000).any(|t| is_title(&t.path()))
    };
    let mut out: Vec<PathBuf> = told.into_iter().filter(|d| d.is_dir()).collect();
    for value in given {
        let value = value.to_string_lossy().into_owned();
        let value = value.split_once('=').map_or(value.as_str(), |v| v.1);
        let value = value.trim().trim_matches('"');
        if value.is_empty() || value.contains(';') || value.len() > 400 {
            continue;
        }
        let path = Path::new(value);
        if !path.is_absolute() || !path.is_dir() {
            continue;
        }
        // The folder of the titles, of one title, or its saves.
        let dir = if has_titles(path) {
            Some(path.to_path_buf())
        } else if is_title(path) {
            path.parent().map(Path::to_path_buf)
        } else {
            let title = path
                .parent()
                .filter(|t| path.ends_with("saves") && is_title(t));
            title.and_then(Path::parent).map(Path::to_path_buf)
        };
        if let Some(dir) = dir.filter(|d| !out.contains(d)) {
            out.push(dir);
        }
    }
    out
}

/// In a build for tests: as if the saves were nowhere to be found.
fn no_saves() -> bool {
    #[cfg(feature = "pilot")]
    return std::env::var_os("LOCAL_ACHIEVEMENTS_NO_SAVES").is_some();
    #[cfg(not(feature = "pilot"))]
    false
}

/// How often the game's tables are glanced at; and, when they are not known,
/// how often all is read again.
const GLANCE: Duration = Duration::from_secs(4);
const AGAIN: Duration = Duration::from_secs(60);
/// How often the saves' folders are listed, to see whether the game saved.
const SAVES_EVERY: Duration = Duration::from_secs(2);
/// How long the heaps walked for a glance are taken to be where they were.
const REGIONS_KEPT: Duration = Duration::from_secs(30);

/// The game's heaps for a glance: walked again when what was walked is
/// older than [`REGIONS_KEPT`] (or was dropped, as a glance failed).
fn kept_regions(
    kept: &mut Option<(Instant, Vec<(usize, usize)>)>,
    now: Instant,
) -> Vec<(usize, usize)> {
    match kept {
        Some((at, regions)) if now.saturating_duration_since(*at) < REGIONS_KEPT => regions.clone(),
        _ => kept.insert((now, regions())).1.clone(),
    }
}

fn run() {
    // SAFETY: this thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let mut looks: Option<Looks> = None;
    // When the last looks began.
    let mut last: Option<Instant> = None;
    let mut loads = Loads::default();
    let mut got = Got::default();
    // The newest save seen, and one that is to be read.
    let mut newest: Option<SystemTime> = None;
    let mut fresh = false;
    let mut finder = Finder::default();
    let mut sought = Sought::default();
    // The last line about a read in the log.
    let mut said = String::new();
    // When to glance at the game's tables next, and to read all again while
    // where they are is not known.
    let (mut next_glance, mut next_again) = (Instant::now(), Instant::now());
    // When to see next whether the game saved.
    let mut next_saved = Instant::now();
    // When the last load began, as far as was seen.
    let mut began: Option<Instant> = None;
    // The load whose game has nothing done, once that was told.
    let mut emptied: Option<Instant> = None;
    // When a challenge was done that is not told of yet.
    let mut challenged: Option<Instant> = None;
    // The game's heaps as last walked for a glance, and when.
    let mut regions: Option<(Instant, Vec<(usize, usize)>)> = None;
    loop {
        let mut work = WORK.lock().unwrap_or_else(PoisonError::into_inner);
        let now = Instant::now();
        let told = std::mem::take(&mut work.reports) > 0;
        let again = std::mem::take(&mut work.again) > 0;
        let first = work.first && last.is_none_or(|at| now - at > BURST);
        let load = told && loads.reported(again, first, now);
        if told && (load || looks.is_some()) && Looks::reported(&mut looks, load, now) {
            last = Some(now);
            got.over();
            fresh = false;
            finder.all.load();
            sought.wait.load();
            // (Not while `WORK` is held: the list's page, as it opens, holds
            // its own lock and asks for the counts, which waits for `WORK`.)
            drop(work);
            larp_achievements::counts_of_before();
            work = WORK.lock().unwrap_or_else(PoisonError::into_inner);
        }
        let due = looks.as_ref().is_some_and(|l| now >= l.next);
        if !work.asked && !due && !fresh {
            let rest = looks.as_ref().map_or(EVERY, |l| (l.next - now).min(EVERY));
            let job = work.job.clone();
            let woken = WOKEN.wait_timeout(work, rest);
            drop(woken.unwrap_or_else(PoisonError::into_inner));
            // Right after a load the game may not have its challenges yet.
            let due = sought.due(Instant::now());
            if let Some((wanted, _)) = job.as_ref().filter(|_| due && got.lacks_challenges()) {
                got.look_for_challenges(wanted, &mut sought);
            }
            if got.challenged() {
                challenged = Some(Instant::now());
            }
            if let Some((_, folder)) = job.as_ref().filter(|_| Instant::now() >= next_saved) {
                next_saved = Instant::now() + SAVES_EVERY;
                let is = saved(folder);
                if is > newest {
                    // (The first is of before.)
                    fresh = newest.is_some();
                    newest = is;
                    // (The game saves right after a load too: first whether
                    // it is another one.)
                    next_glance = Instant::now();
                }
            }
            // Wherever the saves are, and whether or not the game tells of a
            // load: what its tables say now.
            let now = Instant::now();
            let glancing = |_: &_| looks.is_none() && now >= next_glance;
            if let Some((wanted, _)) = job.as_ref().filter(glancing) {
                next_glance = now + GLANCE;
                // (Only when there is something to glance at; the regions are
                // walked again now and then, and after what they had moved.)
                let glanced = if got.counts.is_some() && got.watch.is_some() {
                    let mem = Memory {
                        regions: kept_regions(&mut regions, now),
                        copy: &copy,
                        sweep: &copy,
                        until: None,
                    };
                    let glance = || got.glance(&mem, wanted);
                    let glanced = std::panic::catch_unwind(std::panic::AssertUnwindSafe(glance));
                    glanced.unwrap_or(None)
                } else {
                    None
                };
                if glanced.is_some() || got.watch.is_none() {
                    regions = None;
                }
                // Only the statistics that always move: shown when the page
                // is, as it opens it asks for all anyway.
                if std::mem::take(&mut got.stats_moved)
                    && glanced.is_none()
                    && larp_achievements::board_open_now()
                {
                    larp_achievements::counts_read_as(got.counts(), got.whole());
                }
                let ms = now.elapsed().as_millis() as u64;
                match glanced {
                    // (Seen as the game loads it: its own reports of the load,
                    // when it makes them, are looked after as ever.)
                    Some(true) => {
                        tracing::info!(
                            ms,
                            "checklist: the game tells less than it did, or far more: another save"
                        );
                        got.over();
                        larp_achievements::counts_of_before();
                        fresh = false;
                        finder.all.load();
                        sought.wait.load();
                        looks = Some(Looks {
                            began: now,
                            next: now + APART,
                            left: LOOKS * 2,
                        });
                    }
                    // (The tables are not there any more: mostly a save is
                    // being loaded, and soon they are again.)
                    Some(false) if got.watch.is_none() => {
                        tracing::info!(ms, "checklist: the game's tables are gone: a load");
                        fresh = false;
                        looks = Some(Looks {
                            began: now,
                            next: now + APART,
                            left: LOOKS,
                        });
                    }
                    Some(false) => {
                        tracing::info!(ms, "checklist: the game's counts changed");
                        fresh = true;
                        next_again = now + AGAIN;
                    }
                    // (Also while the lists the game makes as it saves were
                    // not there yet.)
                    None if got.counts.is_some()
                        && (got.watch.is_none() || !got.whole())
                        && now >= next_again =>
                    {
                        next_again = now + AGAIN;
                        fresh = true;
                    }
                    None => {}
                }
                // (Not at once: challenges done may be those of another save,
                // which the tables tell no later than a glance after.)
                if matches!(glanced, Some(true)) {
                    challenged = None;
                } else if challenged.take_if(|at| now >= *at + GLANCE).is_some() {
                    larp_achievements::counts_read_as(got.counts(), got.whole());
                }
            }
            continue;
        }
        let asked = std::mem::take(&mut work.asked);
        let Some((wanted, _folder)) = work.job.clone() else {
            continue;
        };
        drop(work);
        let left = looks.as_ref().map_or(0, |l| l.left);
        if std::mem::take(&mut fresh) {
            std::thread::sleep(SETTLED);
        }
        // (While the game is at it, its things are where they were soon. What
        // is found of them by then may be left of the save before.)
        began = looks.as_ref().map(|l| l.began).or(began);
        let loaded = began.is_some_and(|b| b.elapsed() < LOADED);
        // The last look found that nothing is done.
        let mut nothing = false;
        // (Not after a load was waited for: then they may be elsewhere.)
        finder.had_live = !due && got.live && got.counts.is_some();
        let mut look = |got: &mut Got, known: bool, forced: bool| {
            // (Whether the places' table was there too: one that was and is
            // not any more is somewhere else now.)
            let since = Instant::now();
            // What was there before the load is what is there in this save when
            // it stays so: it is the same one.
            let none = Before::default();
            let before = if left == 1 { &none } else { &got.before };
            let places = known.then_some(&got.places);
            let read = || {
                let now = Instant::now();
                let loaded = loaded || got.gone;
                finder.read(&memory(), &wanted, before, places, forced, loaded, now)
            };
            let read = std::panic::catch_unwind(std::panic::AssertUnwindSafe(read));
            let (found, seen) = read.unwrap_or_default();
            nothing = found.is_none() && seen.why == NOTHING_DONE;
            let load = due || asked;
            log(found.as_ref(), seen, since.elapsed(), load, &mut said);
            let rows = |c: &Option<Counts>| {
                let of = |c: &Counts| (c.rows.clone(), c.completed.is_some());
                c.as_ref().map(of)
            };
            let had = rows(&got.counts);
            let read = found.is_some();
            got.torn |= finder.had_live && !read;
            let more = got.add(found);
            (more, read && had == rows(&got.counts))
        };
        // As long as it is the same save it stays where it was. When one more
        // of the rows is done that may be a race: those won are anywhere.
        let known = got.counts.is_some() && !due;
        // However often it failed: for who waits for it, and a load's last.
        let forced = got.counts.is_none() && (asked || left == 1);
        let (mut more, same) = look(&mut got, known, forced);
        if known && !same {
            more |= look(&mut got, false, false).0;
        }
        if got.lacks_challenges() && (asked || sought.due(Instant::now())) {
            got.look_for_challenges(&wanted, &mut sought);
        }
        more |= got.challenged() || challenged.take().is_some();
        // A look found another save: what was read of the one before (and
        // its highs of the session) is not its.
        if std::mem::take(&mut got.gone) {
            began = Some(Instant::now());
            larp_achievements::counts_gone();
        }
        // A new game, or the title's screen: what was read before is not its.
        // (While a save is loaded it is so for a few seconds too.)
        if nothing {
            match &looks {
                _ if got.counts.is_some() => {
                    tracing::info!("checklist: the game says nothing is done now: another save");
                    got.over();
                    larp_achievements::counts_of_before();
                    finder.all.load();
                    sought.wait.load();
                    looks = Some(Looks {
                        began: Instant::now(),
                        next: Instant::now() + APART,
                        left: LOOKS * 2,
                    });
                }
                Some(l) if l.began.elapsed() >= NEW_GAME && emptied != Some(l.began) => {
                    tracing::info!("checklist: nothing is done in this game yet");
                    emptied = Some(l.began);
                    larp_achievements::counts_gone();
                }
                _ => {}
            }
        }
        // What was read may be left of a save that is gone: soon again.
        if std::mem::take(&mut got.torn) && looks.is_none() {
            tracing::info!("checklist: only some of it is there: a load");
            began = Some(Instant::now());
            looks = Some(Looks {
                began: Instant::now(),
                next: Instant::now() + APART,
                left: LOOKS,
            });
        }
        // (Until all of it is found, what is told of the session begins from
        // it anew. After a load the game goes on filling what it has of the
        // save: all of it is there once a look finds the same again.)
        let whole = got.whole();
        let settled = whole && (looks.is_none() || got.same);
        if more || asked || settled && looks.is_some() {
            larp_achievements::counts_read_as(got.counts().filter(|_| more || whole), settled);
        }
        #[cfg(feature = "pilot")]
        noted(&_folder, got.counts(), due || asked);
        #[cfg(feature = "pilot")]
        write_dump(&_folder);
        if let Some(l) = &mut looks {
            l.left = l.left.saturating_sub(u32::from(due && !loaded));
            // (Some of it is shown already: the rest is not looked for as often.)
            let some = loaded && got.counts.is_some() && !got.whole();
            l.next = Instant::now() + APART * if some { 2 } else { 1 };
            // (Right after the first reports it may not have all of it yet.)
            // (Nor without the game's own tables, as long as it loads.)
            if got.whole() && got.same && (got.live || !loaded) || l.left == 0 {
                looks = None;
                if got.counts.is_none() {
                    // (Nothing of it: the one before is not it.)
                    larp_achievements::counts_gone();
                }
            }
        }
    }
}

fn log(found: Option<&Found>, seen: Seen, took: Duration, load: bool, said: &mut String) {
    let ms = took.as_millis() as u64;
    // (The same again is not news: how long and how much does not count.)
    let told = Seen {
        bytes: 0,
        regions: 0,
        ..seen
    };
    let counts = found.map(|f| {
        let c = &f.counts;
        let lens = [c.marks.len(), c.any.len(), c.missions.len(), c.found.len()];
        let done = c.completed.as_ref().map(HashSet::len);
        let shares: BTreeMap<_, _> = c.shares.iter().map(|(a, b)| (a, b.to_bits())).collect();
        format!(
            "{lens:?}{}{}{done:?}{shares:?}",
            c.rows.len(),
            c.races.len()
        )
    });
    let now = format!("{told:?}{counts:?}");
    if seen.through.is_empty() || *said == now {
        return;
    }
    *said = now;
    let Some(Found { counts: c, .. }) = found else {
        tracing::info!(
            ms,
            load,
            ?seen,
            "checklist: the game's counts were not found"
        );
        return;
    };
    if !load {
        let (marks, single, missions) = (c.marks.len(), c.any.len(), c.missions.len());
        let (rows, races) = (c.rows.len(), c.races.len());
        tracing::info!(
            ms,
            ?seen,
            marks,
            single,
            missions,
            rows,
            races,
            completed = c.completed.as_ref().map(HashSet::len),
            "checklist: the game's save was read"
        );
        return;
    }
    let counters: BTreeMap<String, u32> = c
        .counters
        .iter()
        .filter(|(_, n)| **n > 0)
        .map(|((name, of), n)| (format!("{name:08x}/{of:08x}"), *n))
        .collect();
    let shares: BTreeMap<String, f32> = c
        .shares
        .iter()
        .map(|(of, share)| (format!("{of:08x}"), *share))
        .collect();
    tracing::info!(
        ms,
        ?seen,
        counts = c.counters.len(),
        marks = c.marks.len(),
        single = c.any.len(),
        missions = c.missions.len(),
        rows = c.rows.len(),
        races = c.races.len(),
        completed = c.completed.as_ref().map(HashSet::len),
        ?counters,
        ?shares,
        "checklist: counts read from the running game"
    );
}

/// What was read, in a file beside the log: only in a build for tests.
#[cfg(feature = "pilot")]
fn noted(folder: &Path, counts: Option<Counts>, load: bool) {
    let Some(c) = counts else {
        return;
    };
    let mut all: Vec<String> = (c.marks.iter().map(|(a, b)| format!("mark {a:x} {b:x}")))
        .chain(c.any.iter().map(|(a, b)| format!("any {a:x} {b:x}")))
        .chain((c.rows.iter()).map(|((a, b, c), n)| format!("row {a:x} {b:x} {c:x} {n:x}")))
        .chain(c.missions.iter().map(|m| format!("mission {m:x}")))
        .chain(c.found.iter().map(|m| format!("found {m:x}")))
        .chain(c.challenges.iter().map(|m| format!("challenge {m:x}")))
        .chain(c.races.iter().map(|m| format!("race {m:x}")))
        .chain(c.completed.iter().flatten().map(|m| format!("done {m:x}")))
        .chain(c.vaults.iter().map(|m| format!("vault {m:x}")))
        .chain(
            c.shares
                .iter()
                .map(|(of, n)| format!("share {of:x} {:x}", n.to_bits())),
        )
        .chain((c.counters.iter()).map(|((a, b), n)| format!("counter {a:x} {b:x} {n:x}")))
        .collect();
    all.sort();
    let of = if load { "load" } else { "save" };
    let _ = std::fs::write(folder.join(format!("test-read-{of}.txt")), all.join("\n"));
}

#[cfg(test)]
mod tests {
    use larp_achievements::Missions;

    use super::*;

    const BASE: usize = 0x1_1650_0000;
    /// Where the game puts together what it saves.
    const SAVED: usize = 0x2_81e0_0000;

    const LINES: &[u32] = &[0x0a1a_8fe7, 0xe759_c3f0, 0x5768_2bab];
    const COUNTERS: &[(u32, u32)] = &[(0x44c9_b543, 0x0a1a_8fe7), (0x61f9_7681, 0)];

    #[test]
    fn one_counter_a_single_lower_is_no_other_save() {
        let had = Counts {
            counters: [((1, 2), 10), ((3, 4), 7)].into(),
            shares: [(5, 40.0)].into(),
            ..Counts::default()
        };
        let with = |counters: &[((u32, u32), u32)], share: f32| Counts {
            counters: counters.iter().copied().collect(),
            shares: [(5, share)].into(),
            ..Counts::default()
        };
        assert!(!fewer(&had, &with(&[((1, 2), 10), ((3, 4), 7)], 40.0)));
        assert!(!fewer(&had, &with(&[((1, 2), 9), ((3, 4), 7)], 40.0)));
        assert!(fewer(&had, &with(&[((1, 2), 8), ((3, 4), 7)], 40.0)));
        assert!(fewer(&had, &with(&[((1, 2), 9), ((3, 4), 6)], 40.0)));
        assert!(fewer(&had, &with(&[((1, 2), 9), ((3, 4), 7)], 30.0)));
    }

    #[test]
    fn looks_that_fail_come_ever_more_seldom() {
        let now = Instant::now();
        let mut wait = Backoff::default();
        let apart = |wait: &Backoff| wait.next.unwrap() - now;
        wait.failed(AFTER_ALL, now);
        assert_eq!(apart(&wait), AFTER_ALL);
        for _ in 0..20 {
            wait.failed(AFTER_ALL, now);
        }
        assert_eq!(apart(&wait), AFTER_ALL * 512);
        // A load after so many: no look at once.
        wait.load();
        assert!(!wait.due(now));
    }
    const MARKS: &[(u32, u32)] = &[(0x7b9f_9321, 0x00aa_0001), (0x7b9f_9321, 0x00aa_0002)];
    /// Of four and of two, 50% and 100% by the shares.
    const MISSIONS: Missions = Missions {
        first: &[0x6213_1f35],
        kinds: &[(LINES[1], 4), (LINES[2], 2)],
    };
    const ROWS: &[(Single, u32)] = &[((0xa74b_ee3d, 7, THE_SAVE), 1), ((0x348d_8fa4, 7, 0xb3), 5)];
    const WANTED: Wanted = Wanted {
        lines: LINES,
        counters: COUNTERS,
        marks: MARKS,
        any: &[COUNTERS[0].0],
        missions: MISSIONS,
        found: &FOUND,
        rows: ROWS,
        challenges: &NUMBERS,
        races: &RACES,
        places: &PLACES,
        stats: &[],
    };
    const PLACES: [u32; 4] = [0x5b94_5340, 0xde6d_4501, 0xbf67_d282, 0x1234_5603];
    const RACES: [u64; 3] = [
        566_092_368_577_751_366,
        17_840_055_136_248_928_344,
        2_039_622_518_256_011_525,
    ];
    const NUMBERS: [u32; 80] = {
        let mut all = [0; 80];
        let mut i = 0;
        while i < all.len() {
            all[i] = 0x8da6_b343u32.wrapping_mul(i as u32 + 1);
            i += 1;
        }
        all
    };
    /// Things to find, then kinds to meet.
    const FOUND: [u32; 260] = {
        let mut all = [0; 260];
        let mut i = 0;
        while i < all.len() {
            all[i] = 0x9e37_79b9u32.wrapping_mul(i as u32 + 1);
            i += 1;
        }
        all
    };
    /// So many of them are things.
    const THINGS: usize = 200;

    /// Memory from an address on.
    #[derive(Clone)]
    struct Made(usize, Vec<u8>);

    impl Made {
        fn words(&mut self, words: &[u32]) {
            self.1.extend(words.iter().flat_map(|w| w.to_le_bytes()));
        }

        fn longs(&mut self, longs: &[usize]) {
            self.1.extend(longs.iter().flat_map(|w| w.to_le_bytes()));
        }

        fn at(&self) -> usize {
            self.0 + self.1.len()
        }

        fn end(mut self) -> Self {
            self.1.resize(self.1.len().next_multiple_of(4096), 0);
            self
        }
    }

    /// How a thing stands.
    #[derive(Clone, Copy)]
    enum Is {
        Not,
        /// Found then; at no time that is told.
        At(usize),
        Found,
        /// With that time, and standing so.
        So(usize, usize),
        /// One in so many places, found at one of them when there is one; those
        /// may be somewhere else.
        In(usize, Option<usize>, bool),
    }

    /// What a game has that is being played.
    #[derive(Clone)]
    struct Game {
        statistics: Vec<(Single, u32)>,
        things: Vec<(u32, Is)>,
        met: Vec<u32>,
        /// Its table is in use.
        used: bool,
        /// The places to rob, each with its flags.
        places: Vec<(u32, u32)>,
    }

    impl Game {
        fn new() -> Self {
            let share = |of: u32, whose, n: f32| ((PROGRESS, of, whose), n.to_bits());
            let mut statistics = vec![
                share(LINES[0], THE_SAVE, 2.0),
                share(LINES[0], 0xc1, 9.0),
                share(LINES[1], THE_SAVE, 50.0),
                share(0, THE_SAVE, 56.43),
                share(LINES[2], 0xc2, 9.0),
                share(LINES[2], THE_SAVE, 100.0),
                ((COUNTERS[0].0, COUNTERS[0].1, THE_SAVE), 6),
                ((COUNTERS[0].0, COUNTERS[0].1, 0xc1), 7),
                ((COUNTERS[1].0, COUNTERS[1].1, THE_SAVE), 1),
                ((MARKS[0].0, 5, MARKS[0].1), 1),
                ((MARKS[1].0, 5, MARKS[1].1), 0),
                (ROWS[0].0, 1),
                (ROWS[1].0, 4),
            ];
            // And many more.
            statistics.extend((0..900).map(|i| ((0x1111, i, THE_SAVE), i)));
            Self {
                statistics,
                things: FOUND[..THINGS].iter().map(|t| (*t, Is::Not)).collect(),
                met: Vec::new(),
                used: true,
                // The last one is completed, and so is the second.
                places: PLACES.into_iter().zip([0x1, 0x8_0081, 0, 0x80]).collect(),
            }
        }

        /// The memory it runs on, from `base` on.
        fn runs(&self, base: usize) -> Made {
            const CLASS: usize = 0x7ff8_4f65_3760;
            let mut h = Made(base, vec![7; 4096]);
            let mut places = Vec::new();
            for &(one, value) in &self.statistics {
                let at = h.at();
                h.longs(&[CLASS]);
                h.words(&[one.0, one.1, one.2, 0x20_0020]);
                let mut value = value ^ (at + Table::VALUE) as u32;
                if YES_OR_NO.contains(&one.0) {
                    // (What was there before.)
                    value = (value & 0xff) | 0x5b5e_ef00;
                }
                h.words(&[value, 0x1234]);
                places.push((one, at));
            }
            let at = h.at() as u32;
            h.words(&[
                at,
                0xc_8000,
                0x60,
                if self.used { 0x0401_0000 } else { 0x1_3063 },
            ]);
            let rows = places.len() / 10;
            let mut table = vec![Vec::new(); rows];
            for (i, place) in places.into_iter().enumerate() {
                // Some rows are full, some have few, and one none.
                let row = (i * i) % (rows - 1);
                let to = (row..rows - 1).chain(0..row);
                let free = to.into_iter().find(|r| table[*r].len() < Table::PLACES);
                table[free.unwrap()].push(place);
            }
            for row in table {
                let there = |i: usize| {
                    if i < row.len() {
                        i as u8 * 7
                    } else {
                        Table::EMPTY
                    }
                };
                h.1.extend((0..Table::PLACES).map(there));
                for i in 0..Table::PLACES {
                    match row.get(i) {
                        Some((one, at)) => {
                            h.words(&[one.0, one.1, one.2, 0x4c4d_535f]);
                            h.longs(&[*at]);
                        }
                        None => h.1.extend([0xcc; Table::PLACE]),
                    }
                }
            }
            h.words(&[9; 200]);
            let mut nodes = Vec::new();
            let stand = |h: &mut Made, class: usize, what: usize, one, when, stands| {
                h.longs(&[CLASS + class, what, one, when, stands, 1]);
            };
            let record = |h: &mut Made, class, what, one, when: Option<usize>| {
                let stands = if when.is_some() { 5 } else { 0 };
                stand(h, class, what, one, when.unwrap_or(0), stands);
            };
            for &(thing, is) in &self.things {
                let what = h.at();
                h.longs(&[CLASS + 0x500, thing as usize, 0, 0]);
                let class = if let Is::In(places, one, apart) = is {
                    for i in 0..places {
                        let when = (one == Some(i)).then_some(1_700_000_000);
                        record(&mut h, 0x100, what, i, when);
                        if apart && i == 0 {
                            h.longs(&[0; 10]);
                        }
                    }
                    0x200
                } else {
                    0x100
                };
                nodes.push((thing, h.at()));
                let when = match is {
                    Is::At(when) => Some(when),
                    Is::Found => Some(0),
                    Is::Not | Is::In(..) | Is::So(..) => None,
                };
                match is {
                    Is::So(when, stands) => stand(&mut h, class, what, 0, when, stands),
                    _ => record(&mut h, class, what, 0, when),
                }
            }
            for (thing, at) in nodes {
                h.words(&[thing, 0x5252_425f]);
                h.longs(&[at, 0]);
            }
            // The table of the places: two rows, with some in each.
            h.1.resize(h.1.len().next_multiple_of(16), 0);
            let used = if self.used { 0x0401_0000 } else { 0x1_3063 };
            let size = 2 * Activities::ROW as u32;
            h.words(&[h.at() as u32, size, 0x60, used]);
            for row in 0..2 {
                let all = self.places.iter().skip(row).step_by(2);
                let there = |i| {
                    if i < all.clone().count() {
                        i as u8
                    } else {
                        Table::EMPTY
                    }
                };
                h.1.extend((0..Table::PLACES).map(there));
                let end = h.1.len() + Table::PLACES * Activities::PLACE;
                for &(place, flags) in all {
                    let next = h.1.len() + Activities::PLACE;
                    h.longs(&[place as usize, h.0 + 16, h.0 + 32, flags as usize]);
                    h.1.resize(next, 0);
                }
                h.1.resize(end, 0xcc);
            }
            h.end()
        }

        /// What it put together as it saved.
        fn saves(&self) -> Made {
            self.saves_at(SAVED)
        }

        fn saves_at(&self, base: usize) -> Made {
            let mut h = Made(base, vec![7; 4096]);
            h.words(&[0x6213_1f35, 1, 0, 0, 0x6213_1f35, 0]);
            h.words(&[7, 0, 0x8286_bde8, 2, 0xfe51_9aab, 2, 0x0094_c57a, 1]);
            h.words(&[0x03cd_ad54, 3, 0x6213_1f35, 1, 0, 0]);
            h.words(&[0x6000_0000, 2, 0x6213_1f35, 2]);
            // Those met are of two kinds.
            let half = self.met.len() / 2;
            let list = h.at();
            h.words(&self.met);
            h.1.resize(h.1.len().next_multiple_of(16), 0);
            for kind in 0..KINDS {
                let (at, n) = match kind {
                    3 => (list, half),
                    5 => (list + half * 4, self.met.len() - half),
                    _ => (0, 0),
                };
                h.longs(&[1, 2, kind | (4 << 32), at, (n << 16) | (n + 3), 0, 0]);
            }
            h.end()
        }

        fn look(&self) -> Option<Found> {
            look(&[self.runs(BASE), self.saves()], &Before::default())
        }
    }

    fn look(heaps: &[Made], before: &Before) -> Option<Found> {
        look_at(heaps, before, None)
    }

    fn look_at(heaps: &[Made], before: &Before, known: Option<&Found>) -> Option<Found> {
        with(heaps, |mem| {
            let through = known.map_or(Through::All, |k| Through::Again(&k.at, &k.places));
            search(mem, &WANTED, before, through, &mut Seen::default())
        })
    }

    fn with<T>(heaps: &[Made], run: impl FnOnce(&Memory) -> T) -> T {
        let copy = |at: usize, to: &mut [u8]| {
            let from = heaps.iter().find_map(|h| {
                let i = at.checked_sub(h.0)?;
                h.1.get(i..i + to.len())
            });
            from.is_some_and(|from| {
                to.copy_from_slice(from);
                true
            })
        };
        let mut regions: Vec<(usize, usize)> = heaps.iter().map(|h| (h.0, h.1.len())).collect();
        regions.sort_unstable();
        run(&Memory {
            regions,
            copy: &copy,
            sweep: &copy,
            until: None,
        })
    }

    /// A port that has it all elsewhere: what changes is seen, what moves is
    /// found again, and a look for nothing is not made again and again.
    #[test]
    fn it_is_followed_wherever_a_port_has_it() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        let mut finder = Finder::default();
        let start = Instant::now();
        let mut read = |heaps: &[Made], known: Option<&Scan>, after: u64| {
            let now = start + Duration::from_secs(after);
            with(heaps, |mem| {
                finder.read(mem, &WANTED, &Before::default(), known, false, false, now)
            })
        };
        let heaps = |game: &Game, runs, saves| [game.runs(runs), game.saves_at(saves)];
        let (first, seen) = read(&heaps(&game, 0x5_0000_0000, 0x40_0000_0000), None, 0);
        let first = first.unwrap();
        check(&first.counts);
        assert_eq!((seen.through, first.parts), ("all", PARTS));
        // A statistic goes up, and a place is completed.
        game.statistics[12].1 = 5;
        game.places[0].1 = 0x80;
        let then = heaps(&game, 0x5_0000_0000, 0x40_0000_0000);
        let (next, seen) = read(&then, Some(&first.places), 1);
        let next = next.unwrap();
        assert_eq!(seen.through, "again");
        assert_eq!(next.counts.rows.len(), 2);
        assert_eq!(next.counts.completed.map(|c| c.len()), Some(3));
        // All of it moves.
        let moved = heaps(&game, 0x9_0000_0000, 0x60_0000_0000);
        let (found, seen) = read(&moved, Some(&next.places), 2);
        assert_eq!((seen.through, found.unwrap().counts.rows.len()), ("all", 2));
        let (_, seen) = read(&moved, None, 3);
        assert_eq!(seen.through, "home");
        // Gone: all of it is looked through, then not for a while.
        let through = [4, 5, 10, 15, 20].map(|after| read(&[], None, after).1.through);
        assert_eq!(through, ["all", "home", "all", "home", "all"]);
    }

    /// What the game has only as it saves comes and goes: not each time all
    /// of the memory is looked through for it.
    #[test]
    fn what_comes_and_goes_is_not_looked_for_everywhere_each_time() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        let whole = [game.runs(0x5_0000_0000), game.saves_at(0x40_0000_0000)];
        let without = [game.runs(0x5_0000_0000)];
        let mut finder = Finder::default();
        let start = Instant::now();
        let mut all = 0;
        let mut read = |finder: &mut Finder, heaps: &[Made], after: u64| {
            let now = start + Duration::from_secs(after);
            let (found, seen) = with(heaps, |mem| {
                finder.read(mem, &WANTED, &Before::default(), None, false, false, now)
            });
            assert!(found.is_some());
            all += u32::from(seen.through == "all");
            all
        };
        assert_eq!(read(&mut finder, &whole, 0), 1);
        for minute in 1..10 {
            read(&mut finder, &without, minute * 60);
            read(&mut finder, &whole, minute * 60 + 30);
        }
        assert_eq!(read(&mut finder, &whole, 599), 1);
        assert_eq!(read(&mut finder, &without, 660), 2);
        // A load: soon again, a few times.
        assert_eq!(read(&mut finder, &without, 700), 2);
        finder.all.load();
        assert_eq!(read(&mut finder, &without, 701), 3);
        for after in 702..1260 {
            read(&mut finder, &without, after);
        }
        assert_eq!(read(&mut finder, &without, 1260), 5);
    }

    /// Pages that are not in the PC's memory are not brought there.
    #[test]
    fn what_is_not_there_is_left_out() {
        use windows_sys::Win32::System::Memory::{
            MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree,
        };
        const PAGE: usize = 1 << 12;
        let size = 64 * PAGE;
        // SAFETY: memory of our own, written within its size, freed at the
        // end.
        unsafe {
            let how = MEM_COMMIT | MEM_RESERVE;
            let at = VirtualAlloc(std::ptr::null(), size, how, PAGE_READWRITE);
            assert!(!at.is_null());
            let base = at as usize;
            let mut to = vec![7u8; size];
            // Nothing of it yet, and the look does not change that.
            assert!(!copy_present(base, &mut to) && !copy_present(base, &mut to));
            for page in [3, 4, 9] {
                at.cast::<u8>()
                    .add(page * PAGE)
                    .write_bytes(page as u8, PAGE);
            }
            to.fill(7);
            assert!(copy_present(base, &mut to));
            for (i, page) in to.chunks(PAGE).enumerate() {
                let is = if [3, 4, 9].contains(&i) { i as u8 } else { 0 };
                assert!(page.iter().all(|b| *b == is), "{i}");
            }
            // From the middle of one to the middle of another.
            let mut part = vec![7u8; 2 * PAGE];
            assert!(copy_present(base + 2 * PAGE + 8, &mut part));
            assert_eq!((part[0], part[PAGE - 8], part[2 * PAGE - 1]), (0, 3, 4));
            assert!(!copy_present(base + 20 * PAGE, &mut part));
            VirtualFree(at, 0, MEM_RELEASE);
        }
    }

    /// A stale copy of the game's table brings things not done with it; the
    /// table's own word is what stays.
    #[test]
    fn stale_copies_of_the_table_are_not_kept() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        game.things[5].1 = Is::Found;
        let mut stale = game.clone();
        // (The copy tells of one more found than the game has done.)
        stale.things[6].1 = Is::Found;
        let mut finder = Finder::default();
        let start = Instant::now();
        let heaps = [game.runs(BASE), game.saves()];
        // (The first look is of all of the memory; the second of the table's
        // own regions: its word is kept to confirm by.)
        let (first, seen) = with(&heaps, |mem| {
            finder.read(mem, &WANTED, &Before::default(), None, false, false, start)
        });
        assert_eq!(seen.through, "all");
        assert_eq!(first.unwrap().counts.found, [FOUND[5]].into());
        let (home, seen) = with(&heaps, |mem| {
            finder.read(
                mem,
                &WANTED,
                &Before::default(),
                None,
                false,
                false,
                start + Duration::from_secs(1),
            )
        });
        assert_eq!(seen.through, "home");
        assert_eq!(home.unwrap().counts.found, [FOUND[5]].into());
        // (Now a stale copy comes along with the game's things, and where the
        // table was is forgotten, so all of the memory is looked through.)
        finder.at.homes.clear();
        let moved = [stale.runs(0x9_0000_0000), game.runs(BASE), game.saves()];
        let (found, seen) = with(&moved, |mem| {
            finder.read(
                mem,
                &WANTED,
                &Before::default(),
                None,
                false,
                false,
                start + Duration::from_secs(2),
            )
        });
        assert_eq!(seen.through, "all");
        // (The table says the one thing; the copy's second was stale, and goes.)
        assert_eq!(found.unwrap().counts.found, [FOUND[5]].into());
    }

    /// Nothing is kept of such a copy: the next look and the glance go by the
    /// table alone.
    #[test]
    fn a_stale_copy_is_not_gone_by_later() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        game.things[5].1 = Is::Found;
        let mut stale = game.clone();
        stale.things[6].1 = Is::Found;
        let mut finder = Finder::default();
        let before = Before::default();
        let start = Instant::now();
        let heaps = [game.runs(BASE), game.saves()];
        let moved = [stale.runs(0x9_0000_0000), game.runs(BASE), game.saves()];
        let mut look = |heaps: &[Made], forget: bool, s: u64| {
            if forget {
                finder.at.homes.clear();
            }
            let now = start + Duration::from_secs(s);
            with(heaps, |mem| {
                finder.read(mem, &WANTED, &before, None, false, false, now)
            })
        };
        look(&heaps, false, 0);
        look(&heaps, false, 1);
        let (found, seen) = look(&moved, true, 2);
        assert_eq!(seen.through, "all");
        let found = found.unwrap();
        let in_copy = |at: usize| at >= 0x9_0000_0000;
        assert!(!found.places.things.iter().any(|t| in_copy(t.1)));
        let mut got = Got::default();
        got.add(Some(found));
        assert_eq!(with(&moved, |mem| got.glance(mem, &WANTED)), None);
        let (found, seen) = look(&moved, false, 3);
        assert_eq!(seen.through, "home");
        assert_eq!(found.unwrap().counts.found, [FOUND[5]].into());
    }

    /// Another save loaded has its table elsewhere, and the old one is still
    /// where it was: that is not asked about the new one.
    #[test]
    fn the_table_of_another_save_is_not_asked() {
        let mut old = Game::new();
        old.met = FOUND[THINGS..THINGS + 3].to_vec();
        old.things[5].1 = Is::Found;
        let mut new = old.clone();
        new.things[6].1 = Is::Found;
        let mut finder = Finder::default();
        let mut got = Got::default();
        let start = Instant::now();
        let heaps = [old.runs(BASE), old.saves()];
        for s in 0..2 {
            let now = start + Duration::from_secs(s);
            let (found, _) = with(&heaps, |mem| {
                finder.read(mem, &WANTED, &got.before, None, false, false, now)
            });
            got.add(found);
        }
        got.over();
        finder.at.homes.clear();
        let heaps = [new.runs(0x9_0000_0000), old.runs(BASE), old.saves()];
        let now = start + Duration::from_secs(2);
        let (found, seen) = with(&heaps, |mem| {
            finder.read(mem, &WANTED, &got.before, None, false, false, now)
        });
        assert_eq!(seen.through, "all");
        let all = [FOUND[5], FOUND[6]].into();
        assert_eq!(found.unwrap().counts.found, all);
    }

    /// What the game really marks found stays, though a stale copy tells of
    /// less of it.
    #[test]
    fn what_the_game_marks_is_kept_through_the_confirmation() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        game.things[5].1 = Is::Found;
        game.things[6].1 = Is::Found;
        let mut stale = Game::new();
        stale.met = FOUND[THINGS..THINGS + 3].to_vec();
        stale.things[5].1 = Is::Found;
        let mut finder = Finder::default();
        let start = Instant::now();
        let heaps = [game.runs(BASE), game.saves()];
        with(&heaps, |mem| {
            finder.read(mem, &WANTED, &Before::default(), None, false, false, start)
        });
        let (home, _) = with(&heaps, |mem| {
            finder.read(
                mem,
                &WANTED,
                &Before::default(),
                None,
                false,
                false,
                start + Duration::from_secs(1),
            )
        });
        assert_eq!(home.unwrap().counts.found, [FOUND[5], FOUND[6]].into());
        // (A stale copy tells of one less; the table's own word keeps both.)
        finder.at.homes.clear();
        let moved = [stale.runs(0x9_0000_0000), game.runs(BASE), game.saves()];
        let (found, seen) = with(&moved, |mem| {
            finder.read(
                mem,
                &WANTED,
                &Before::default(),
                None,
                false,
                false,
                start + Duration::from_secs(2),
            )
        });
        assert_eq!(seen.through, "all");
        assert_eq!(found.unwrap().counts.found, [FOUND[5], FOUND[6]].into());
    }

    /// While a save is being loaded it is looked for only where it was, and
    /// what is half there is not taken for it.
    #[test]
    fn a_save_half_loaded_is_waited_for() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        let whole = [game.runs(0x5_0000_0000), game.saves_at(0x40_0000_0000)];
        let mut finder = Finder::default();
        let start = Instant::now();
        let mut read = |heaps: &[Made], loaded: bool, after: u64| {
            let now = start + Duration::from_secs(after);
            with(heaps, |mem| {
                finder.read(mem, &WANTED, &Before::default(), None, true, loaded, now)
            })
        };
        // (Never read yet: wherever it is.)
        let (found, seen) = read(&whole, true, 0);
        assert!(seen.through == "all" && !found.unwrap().thin);
        let (found, seen) = read(&[], true, 1);
        assert!(seen.through == "home" && found.is_none());
        let (found, seen) = read(&whole, true, 3);
        assert!(seen.through == "home" && !found.unwrap().thin);
        // Most of its things are not there: not taken, then not for whole.
        finder.at.things *= 2;
        let mut read = |loaded: bool| {
            with(&whole, |mem| {
                finder.read(mem, &WANTED, &Before::default(), None, true, loaded, start)
            })
        };
        assert!(read(true).0.is_none());
        let found = read(false).0.unwrap();
        assert!(found.thin);
        let mut got = Got::default();
        assert!(got.add(Some(found.clone())) && !got.whole());
        assert!(
            !got.add(Some(Found {
                thin: false,
                ..found
            })) && got.whole()
        );
    }

    /// At 100% a share no longer says how many are in the list: there are
    /// those past it too.
    #[test]
    fn at_100_percent_the_list_may_have_more() {
        let list: [u32; 18] = std::array::from_fn(|i| match i % 2 {
            0 => 0x100 + i as u32 / 2,
            // Of the first kind four, of the second five.
            _ => 1 + u32::from(i >= 8),
        });
        let bytes: Vec<u8> = list.iter().flat_map(|w| w.to_le_bytes()).collect();
        let copy = |at: usize, to: &mut [u8]| {
            let from = at.checked_sub(BASE);
            let from = from.and_then(|i| bytes.get(i..i + to.len()));
            from.map(|from| to.copy_from_slice(from)).is_some()
        };
        let mem = Memory {
            regions: vec![(BASE, bytes.len())],
            copy: &copy,
            sweep: &copy,
            until: None,
        };
        let read = |share: f32| {
            let mut c = Counts::default();
            c.shares.extend([(LINES[1], 100.0), (LINES[2], share)]);
            missions(&mem, &[BASE], &WANTED, &c).map(|done| done.0.len())
        };
        assert_eq!(read(100.0), Some(9));
        // Below that the share says how many: two of two, not five.
        assert_eq!(read(99.0), None);
    }

    fn check(c: &Counts) {
        let shares = [
            (LINES[0], 2.0),
            (LINES[1], 50.0),
            (LINES[2], 100.0),
            (0, 56.43),
        ];
        assert_eq!(c.shares, shares.into());
        let missions = [
            0x8286_bde8,
            0xfe51_9aab,
            0x0094_c57a,
            0x03cd_ad54,
            0x6213_1f35,
        ];
        assert_eq!(c.missions, missions.into());
        assert_eq!(c.counters, [(COUNTERS[0], 6), (COUNTERS[1], 1)].into());
        assert_eq!(c.any, [COUNTERS[0]].into());
        assert_eq!(c.marks, [MARKS[0]].into());
        assert_eq!(c.rows, [ROWS[0]].into());
    }

    /// All of it, by any place of the table that is met first.
    #[test]
    fn the_statistics_are_read() {
        let mut game = Game::new();
        check(&game.look().unwrap().counts);
        let n = game.statistics.len();
        for by in [1, 7, 400, 901] {
            game.statistics.rotate_left(by % n);
            check(&game.look().unwrap().counts);
        }
        // Before a save is loaded all of it is there too, and says nothing.
        game.statistics.iter_mut().for_each(|s| s.1 = 0);
        assert!(game.look().is_none());
    }

    #[test]
    fn what_was_found_is_read() {
        let mut game = Game::new();
        assert!(game.look().unwrap().counts.found.is_empty());
        for (i, is) in [
            (1, Is::At(1_700_000_000)),
            (3, Is::At(1)),
            (THINGS - 1, Is::Found),
        ] {
            game.things[i].1 = is;
        }
        // Those that are one in many places: at none, at the first, the last.
        // Where those places are told of may be apart from it.
        let one = [None, Some(0), Some(2), None, None, None, Some(0), Some(2)];
        for (i, one) in one.into_iter().enumerate() {
            game.things[100 + i].1 = Is::In(3, one, i > 4);
        }
        game.things[120].1 = Is::In(1, Some(0), true);
        let want = [1, 3, 101, 102, 106, 107, 120, THINGS - 1].map(|i| FOUND[i]);
        assert_eq!(game.look().unwrap().counts.found, want.into());
    }

    /// The few things of a kind that is found at its places, of which none
    /// has them right before it.
    #[test]
    fn a_few_things_with_their_places_apart_are_found() {
        let mut game = Game::new();
        for i in 0..11 {
            game.things[40 + i].1 = Is::In(1, (i != 4).then_some(0), true);
        }
        let want: HashSet<u32> = (0..11).filter(|i| *i != 4).map(|i| FOUND[40 + i]).collect();
        assert_eq!(game.look().unwrap().counts.found, want);
    }

    /// What is pointed at everywhere is no thing's: it is left out, and the
    /// others are found, only as whole words of eight bytes.
    #[test]
    fn what_is_pointed_at_everywhere_is_left_out() {
        let mut h = Made(BASE, Vec::new());
        h.longs(&[BASE + 0x1000, 5, BASE + 0x2000, BASE + 0x1000]);
        h.longs(&vec![BASE + 0x3000; 5000]);
        let to = [BASE + 0x1000, BASE + 0x2000, BASE + 0x3000];
        let ranges = [(h.0, h.1.len())];
        let mut at = with(&[h], |mem| pointers(mem, &ranges, &to));
        at.sort_unstable();
        assert_eq!(at, [BASE, BASE + 16, BASE + 24]);
    }

    /// A look that takes too long is given up, and is not made again soon.
    #[test]
    fn a_look_that_takes_too_long_is_given_up() {
        let game = Game::new();
        with(&[game.runs(BASE), game.saves()], |mem| {
            let late = Memory {
                regions: mem.regions.clone(),
                copy: mem.copy,
                sweep: mem.sweep,
                until: Some(Instant::now()),
            };
            let mut seen = Seen::default();
            let none = Before::default();
            assert!(search(&late, &WANTED, &none, Through::All, &mut seen).is_none());
            assert_eq!(seen.why, "it took too long");
            assert!(search(mem, &WANTED, &none, Through::All, &mut seen).is_some());
        });
    }

    /// Many hashes are looked for by a table: the same are found as one by
    /// one.
    #[test]
    fn many_hashes_are_found_as_few_are() {
        let game = Game::new();
        let heap = [game.runs(BASE)];
        with(&heap, |mem| {
            let some = [WON, PROGRESS, 0x5252_425f, 0x4c4d_535f];
            let mut many = some.to_vec();
            many.extend((0..600).map(|i| 0xeeee_0000 + i * 97));
            let hits = |needles: &[u32]| scan(mem, &mem.regions, needles, &HashSet::new()).hits;
            assert!(hits(&some).len() > 100);
            assert_eq!(hits(&some), hits(&many));
        });
    }

    #[test]
    fn the_kinds_met_are_read() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 5].to_vec();
        let met = HashSet::from_iter(game.met.iter().copied());
        assert_eq!(game.look().unwrap().met.as_ref(), Some(&met));
        // Not those of the save before.
        let heaps = [game.runs(BASE), game.saves()];
        assert_eq!(
            look(
                &heaps,
                &Before {
                    met: vec![met],
                    ..Before::default()
                }
            )
            .unwrap()
            .met,
            None
        );
    }

    /// The game's own tables of the kinds `met`, in the first and the fourth
    /// and one in the sixth, and one there that is not met.
    fn live(met: &[u32]) -> Made {
        let mut h = Made(0x1_3200_0000, vec![7; 4096]);
        let mut tables = Vec::new();
        for k in 0..KINDS {
            let mine: Vec<(u32, u32)> = match k {
                0 => met.iter().skip(1).step_by(2).map(|m| (*m, 0x101)).collect(),
                3 => met.iter().skip(2).step_by(2).map(|m| (*m, 1)).collect(),
                5 => vec![(met[0], 1), (FOUND[THINGS + 40], 0)],
                _ => Vec::new(),
            };
            if mine.is_empty() {
                tables.push([0, 0, 0]);
                continue;
            }
            // (Fewer places than kinds: some are behind one another.)
            let mut places = [0usize; 11];
            for &(kind, is) in &mine {
                let place = &mut places[kind as usize % 11];
                let at = h.at();
                h.words(&[kind, is]);
                h.longs(&[*place]);
                *place = at;
            }
            let at = h.at();
            h.longs(&places);
            tables.push([at, 11, mine.len()]);
        }
        for [at, places, kinds] in tables {
            h.longs(&[at, places]);
            // (Its last byte, the others are left from before.)
            let in_use = if places > 0 { 0x0100_0001 } else { 1 };
            h.words(&[kinds as u32, in_use]);
        }
        h.words(&[7; 8]);
        h.end()
    }

    /// The game's own tables have the kinds met as of now, whatever the lists
    /// have that it made as it saved.
    #[test]
    fn the_kinds_met_are_read_from_the_games_own_tables() {
        let mut game = Game::new();
        let all = &FOUND[THINGS..THINGS + 31];
        game.met = all[..20].to_vec();
        let look = |tables: Made| {
            let heaps = [game.runs(BASE), game.saves(), tables];
            look(&heaps, &Before::default()).unwrap()
        };
        let met = |n: usize| Some(HashSet::from_iter(all[..n].iter().copied()));
        let found = look(live(&all[..30]));
        assert_eq!((found.met.clone(), found.live), (met(30), true));
        // One more met, without a save: around where they were is enough.
        let more = [game.runs(BASE), game.saves(), live(all)];
        let again = look_at(&more, &Before::default(), Some(&found)).unwrap();
        assert_eq!((again.met, again.live), (met(31), true));
        // Tables that are not just as they say are not read: then the lists.
        let mut broken = live(&all[..30]);
        let kind = all[4].to_le_bytes();
        let at = broken.1.windows(4).position(|w| w == kind).unwrap();
        broken.1[at] ^= 1;
        let lists = look(broken);
        assert_eq!((lists.met.clone(), lists.live), (met(20), false));
        // What was read is told, and that it is all of them.
        let mut got = Got::default();
        assert!(got.add(Some(lists)) && !got.counts().unwrap().met);
        assert!(got.add(Some(found)) && got.counts().unwrap().met);
        assert!(
            all[..30]
                .iter()
                .all(|k| got.counts().unwrap().found.contains(k))
        );
    }

    /// The game lets its own tables go as it loads another save: what is read
    /// then is only where things were, and it is read again soon.
    #[test]
    fn tables_let_go_are_a_load() {
        let game = Game::new();
        let all = &FOUND[THINGS..THINGS + 31];
        let whole = [game.runs(BASE), game.saves(), live(all)];
        let gone = [game.runs(BASE), game.saves()];
        let mut finder = Finder::default();
        let read = |finder: &mut Finder, heaps: &[Made]| {
            with(heaps, |mem| {
                let now = Instant::now();
                finder.read(mem, &WANTED, &Before::default(), None, true, false, now)
            })
        };
        let mut got = Got::default();
        got.add(read(&mut finder, &whole).0);
        assert!(got.live && !got.torn);
        finder.at.things = 1 << 20;
        let (_, seen) = read(&mut finder, &gone);
        assert_eq!(seen.through, "all");
        finder.at.things = 1 << 20;
        finder.had_live = true;
        let (found, seen) = read(&mut finder, &gone);
        assert_eq!((found.is_some(), seen.through), (false, "home"));
        // (It stays so when it is read twice.)
        for _ in 0..2 {
            got.add(look(&gone, &Before::default()));
            assert!(got.torn && !got.live);
        }
    }

    /// Two saves one soon after the other may say the same but for a kind met:
    /// the glance sees that one more was met, and that one less was.
    #[test]
    fn a_glance_sees_the_kinds_met() {
        let game = Game::new();
        let all = &FOUND[THINGS..THINGS + 31];
        // The same tables, with only the first `n` of them met.
        let tables = |n: usize| {
            let mut made = live(all);
            for kind in &all[n..] {
                let kind = kind.to_le_bytes();
                let at = made.1.windows(4).position(|w| w == kind).unwrap();
                made.1[at + 4..at + 8].fill(0);
            }
            made
        };
        let heaps = |n: usize| [game.runs(BASE), game.saves(), tables(n)];
        let mut got = Got::default();
        got.add(look(&heaps(20), &Before::default()));
        assert!(got.live);
        let glance = |got: &mut Got, n| with(&heaps(n), |mem| got.glance(mem, &WANTED));
        assert_eq!(glance(&mut got, 20), None);
        assert_eq!(glance(&mut got, 21), Some(false));
        // (Told once.)
        assert_eq!(glance(&mut got, 21), None);
        assert_eq!(glance(&mut got, 19), Some(true));
        // So many at once are another save's.
        assert_eq!(glance(&mut got, 30), Some(true));
        // Not there any more: it is looked where they are, once.
        let gone = [game.runs(BASE), game.saves()];
        assert_eq!(with(&gone, |mem| got.glance(mem, &WANTED)), Some(false));
        assert_eq!(with(&gone, |mem| got.glance(mem, &WANTED)), None);
    }

    /// A game with nothing done says so: that is not a table not found.
    #[test]
    fn a_new_game_says_that_nothing_is_done() {
        let mut game = Game::new();
        game.statistics.iter_mut().for_each(|s| s.1 = 0);
        let mut seen = Seen::default();
        let found = with(&[game.runs(BASE), game.saves()], |mem| {
            search(mem, &WANTED, &Before::default(), Through::All, &mut seen)
        });
        assert!(found.is_none());
        assert_eq!(seen.why, NOTHING_DONE);
    }

    /// As in a save of 69%: the share counts three missions of the story that
    /// the list has not. One with more than the share says is another save's.
    #[test]
    fn the_list_may_lack_a_few_missions() {
        let list: Vec<u8> = (0..20u32)
            .flat_map(|i| [0x100 + i, 1])
            .flat_map(u32::to_le_bytes)
            .collect();
        let copy = |at: usize, to: &mut [u8]| {
            let from = at.checked_sub(BASE);
            let from = from.and_then(|i| list.get(i..i + to.len()));
            from.map(|from| to.copy_from_slice(from)).is_some()
        };
        let mem = Memory {
            regions: vec![(BASE, list.len())],
            copy: &copy,
            sweep: &copy,
            until: None,
        };
        const OF_100: &[(u32, u32)] = &[(LINES[1], 100), (LINES[2], 100)];
        let wanted = Wanted {
            missions: Missions {
                first: MISSIONS.first,
                kinds: OF_100,
            },
            ..WANTED
        };
        let far = |share: f32| {
            let mut c = Counts::default();
            c.shares.extend([(LINES[1], share), (LINES[2], 0.0)]);
            missions(&mem, &[BASE], &wanted, &c).map(|done| done.1)
        };
        assert_eq!([20.0, 23.0, 26.0, 18.0].map(far), [0, 3, 6, 2].map(Some));
        assert_eq!([27.0, 17.0].map(far), [None, None]);
    }

    /// A time alone does not make a thing found: as it stands does.
    #[test]
    fn a_thing_that_stands_otherwise_is_not_found() {
        let mut game = Game::new();
        for (i, when, stands) in [
            (1, 2_826_460_550, 0x30),
            (2, 1, 0xa0),
            (3, 1_700_000_000, 7),
            (4, 0, 7),
            (5, 1, 5),
        ] {
            game.things[i].1 = Is::So(when, stands);
        }
        let want = [3, 4, 5].map(|i| FOUND[i]);
        assert_eq!(game.look().unwrap().counts.found, want.into());
    }

    /// The same save loaded again (as the game had it then): its kinds are
    /// those it had as it was loaded before, not only those after a save.
    #[test]
    fn the_same_save_again_has_its_kinds() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 5].to_vec();
        let first = game.look().unwrap();
        let met = first.met.clone().unwrap();
        let tables = of_the_tables(&first.counts, false);
        let heaps = [game.runs(BASE), game.saves()];
        let before = |loaded| Before {
            met: vec![met.clone()],
            loaded,
            ..Before::default()
        };
        assert_eq!(look(&heaps, &before(vec![])).unwrap().met, None);
        let same = before(vec![(tables.clone(), met.clone())]);
        assert_eq!(look(&heaps, &same).unwrap().met, Some(met.clone()));
        // Another save that only had the same kinds met: as before.
        let mut other = tables;
        other.shares.insert(0x1234_5678, 1.0);
        let other = before(vec![(other, met.clone())]);
        assert_eq!(look(&heaps, &other).unwrap().met, None);
    }

    /// Driven in the game: a record of the kinds the game emptied is not
    /// that none were met, nor one with none of the kinds asked for.
    #[test]
    fn empty_kinds_are_not_read() {
        let mut game = Game::new();
        game.met = Vec::new();
        assert_eq!(game.look().unwrap().met, None);
        game.met = vec![0x0bad_f00d, 0x0bad_f00e];
        assert_eq!(game.look().unwrap().met, None);
    }

    /// A race was won when what the game has behind its number says so.
    #[test]
    fn races_won_are_read() {
        let game = Game::new();
        let mut h = game.saves();
        let mut entry = |race: u64, what: u32| h.longs(&[race as usize, what as usize]);
        // Won; finished only; won; another's.
        entry(RACES[0], WON);
        entry(RACES[1], 0x5bf7_f75e);
        entry(RACES[2], 0x7437_b693);
        entry(RACES[2], WON);
        entry(99, WON);
        let got = look(&[game.runs(BASE), h.end()], &Before::default())
            .unwrap()
            .counts;
        check(&got);
        assert_eq!(got.races, HashSet::from([RACES[0], RACES[2]]));
        assert!(game.look().unwrap().counts.races.is_empty());
    }

    #[test]
    fn challenges_are_found_and_followed() {
        // Wherever the port loads the game.
        followed(0x7ff6);
        followed(1);
    }

    fn followed(high: u32) {
        const BASE: usize = 0x1165_0000;
        let mut m = vec![0u8; 1 << 20];
        let at = |i: usize| 0x4000 + i * 0x60 + (i / 10) * 0x2_0000;
        let put = |m: &mut [u8], i: usize, done: u32| {
            let words = [0x5470_ab50, high, 0x16cb_dd40, 1, done * 3, 1, 3, 1];
            let state = [NUMBERS[i], 0x5501_0000 | done];
            for (n, w) in words.into_iter().chain(state).enumerate() {
                m[at(i) + n * 4..][..4].copy_from_slice(&u32::to_le_bytes(w));
            }
        };
        for i in 0..NUMBERS.len() {
            put(&mut m, i, u32::from(i == 4));
        }
        // The number alone is no state of it.
        m[64..68].copy_from_slice(&NUMBERS[0].to_le_bytes());
        let copy_of = |m: Vec<u8>| {
            move |from: usize, to: &mut [u8]| {
                let Some(all) = m.get(from - BASE..from - BASE + to.len()) else {
                    return false;
                };
                to.copy_from_slice(all);
                true
            }
        };
        let copy = copy_of(m.clone());
        let mem = Memory {
            regions: vec![(BASE, m.len())],
            copy: &copy,
            sweep: &copy,
            until: None,
        };
        let first = [BASE + 64, BASE + at(0) + 32];
        let found = Challenges::find(&mem, &first, &NUMBERS).unwrap();
        assert_eq!(found.done(&copy), Some(HashSet::from([NUMBERS[4]])));
        put(&mut m, 70, 1);
        let later = copy_of(m.clone());
        let done = HashSet::from([NUMBERS[4], NUMBERS[70]]);
        assert_eq!(found.done(&later), Some(done));
        // Something else is there now.
        m[at(3)..at(3) + 40].fill(7);
        assert_eq!(found.done(&copy_of(m)), None);
    }

    fn of(game: &Game) -> Found {
        game.look().unwrap()
    }

    /// Each look tells how it is now; what is not always there adds up.
    #[test]
    fn looks_follow_the_game() {
        let mut got = Got::default();
        assert!(got.counts().is_none() && !got.add(None));
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        assert!(got.add(Some(of(&game))) && got.whole() && !got.same);
        assert!(!got.add(Some(of(&game))) && got.same);
        game.things[5].1 = Is::Found;
        let mut next = of(&game);
        (next.met, next.counts.missions) = (None, HashSet::new());
        assert!(got.add(Some(next)) && got.whole());
        assert!(!got.add(None));
        let all = got.counts().unwrap();
        // (Of the lists it made as it saved, not of its own tables.)
        assert!(!all.met && all.found.len() == 4 && all.missions.len() == 5);
        // What is no more so is no more told.
        game.statistics[9].1 = 0;
        assert!(got.add(Some(of(&game))) && got.counts().unwrap().marks.is_empty());
    }

    /// Where it was is enough as long as it is in use there.
    #[test]
    fn what_is_known_is_looked_at_again() {
        let mut game = Game::new();
        let known = of(&game);
        let look = |game: &Game| {
            let heaps = [game.runs(BASE), game.saves()];
            look_at(&heaps, &Before::default(), Some(&known))
        };
        game.things[5].1 = Is::Found;
        let counts = look(&game).unwrap().counts;
        check(&counts);
        assert_eq!(counts.found, [FOUND[5]].into());
        game.used = false;
        assert!(look(&game).is_none() && game.look().is_some());
    }

    #[test]
    fn places_completed_are_read() {
        let mut game = Game::new();
        let done = |game: &Game| of(game).counts.completed;
        assert_eq!(done(&game), Some([PLACES[1], PLACES[3]].into()));
        // As it is now, also where it was.
        let had = of(&game);
        game.places[0].1 = 0x80;
        let heaps = [game.runs(BASE), game.saves()];
        let known = look_at(&heaps, &Before::default(), Some(&had)).unwrap();
        let all = [PLACES[0], PLACES[1], PLACES[3]];
        assert_eq!(known.counts.completed, Some(all.into()));
        // A bank's vault alone is not all of the bank.
        assert!(known.counts.vaults.is_empty());
        game.places[2].1 = 0x8_0801;
        let now = of(&game).counts;
        assert_eq!(now.completed, Some(all.into()));
        assert_eq!(now.vaults, [PLACES[2]].into());
        // A table that has few of them is not it, nor one no longer in use.
        game.places.truncate(1);
        assert_eq!(done(&game), None);
        let mut freed = Game::new();
        freed.used = false;
        assert_eq!(done(&freed), None);
    }

    /// Nothing of one save is told of another that is loaded after it.
    #[test]
    fn another_save_begins_anew() {
        let mut full = Game::new();
        full.things.iter_mut().for_each(|t| t.1 = Is::Found);
        full.met = FOUND[THINGS..].to_vec();
        let mut early = Game::new();
        early.statistics[0].1 = 1.0f32.to_bits();
        early.statistics[9].1 = 0;
        early.things[5].1 = Is::Found;
        early.met = FOUND[THINGS..THINGS + 2].to_vec();
        let alone = {
            let mut got = Got::default();
            got.add(Some(of(&early)));
            got.counts()
        };
        assert_eq!(alone.as_ref().unwrap().found.len(), 3);
        for told in [true, false] {
            let mut got = Got::default();
            got.add(Some(of(&full)));
            assert_eq!(got.counts().unwrap().found.len(), FOUND.len());
            if told {
                got.over();
                assert!(got.counts().is_none());
            }
            // It is somewhere else, and the one before still where it was, no
            // longer in use; its kinds too as it is looked first.
            full.used = false;
            let heaps = |saves| [full.runs(BASE), early.runs(BASE + 0x100_0000), saves];
            if told {
                got.add(look(&heaps(full.saves()), &got.before));
                assert_eq!(got.counts().unwrap().found, [FOUND[5]].into());
                got.add(look(&heaps(early.saves()), &got.before));
                assert_eq!(got.counts(), alone);
            }
            // It may be where the one before was, too.
            got.add(Some(of(&early)));
            assert_eq!(got.counts(), alone);
            full.used = true;
        }
        // The same one once more, as it was: its kinds are its own.
        let mut got = Got::default();
        got.add(Some(of(&full)));
        let all = got.counts();
        got.over();
        got.add(look(&[full.runs(BASE), full.saves()], &got.before));
        assert!(got.whole() && got.counts() == all);
    }

    /// One from much later on is another save too: what is done in it was not
    /// done just now.
    #[test]
    fn a_save_from_later_on_is_seen() {
        let older = Game::new();
        let heaps = |game: &Game| [game.runs(BASE), game.saves()];
        let with_share = |share: f32| {
            let mut game = older.clone();
            game.statistics[3].1 = share.to_bits();
            game
        };
        let (mission, later) = (with_share(57.2), with_share(60.0));
        for (game, another) in [(&mission, false), (&later, true)] {
            let mut got = Got::default();
            got.add(Some(of(&older)));
            let glance = with(&heaps(game), |mem| got.glance(mem, &WANTED));
            assert_eq!(glance, Some(another));
            got.add(look(&heaps(game), &got.before));
            assert_eq!(got.gone, another);
        }
    }

    /// An older save loaded later, of which the game tells nothing: a glance
    /// at its tables sees less than before, and what was read of the newer
    /// one is told no more.
    #[test]
    fn an_older_save_loaded_later_is_seen() {
        let mut newer = Game::new();
        newer.met = FOUND[THINGS..THINGS + 3].to_vec();
        // Robbed and completed in the newer one.
        newer.places[0].1 = 0x80;
        newer.statistics[6].1 = 7;
        let mut older = newer.clone();
        older.places[0].1 = 0x1;
        older.statistics[6].1 = 6;
        older.statistics[3].1 = 56.0f32.to_bits();
        let heaps = |game: &Game| [game.runs(BASE), game.saves()];
        let mut got = Got::default();
        got.add(Some(of(&newer)));
        let done = |got: &Got| got.counts().unwrap().completed.unwrap();
        assert!(done(&got).contains(&PLACES[0]));
        // Nothing changed: no news, again and again.
        assert_eq!(with(&heaps(&newer), |mem| got.glance(mem, &WANTED)), None);
        assert_eq!(with(&heaps(&newer), |mem| got.glance(mem, &WANTED)), None);
        // The older one: less.
        assert_eq!(
            with(&heaps(&older), |mem| got.glance(mem, &WANTED)),
            Some(true)
        );
        // (Told once.)
        assert_eq!(with(&heaps(&older), |mem| got.glance(mem, &WANTED)), None);
        got.over();
        got.add(look(&heaps(&older), &got.before));
        assert!(!done(&got).contains(&PLACES[0]));
        assert_eq!(got.counts().unwrap().counters[&COUNTERS[0]], 6);
        assert_eq!(with(&heaps(&older), |mem| got.glance(mem, &WANTED)), None);
        // Robbed in it now: more, so it is read again.
        let mut robbed = older.clone();
        robbed.statistics[6].1 = 7;
        assert_eq!(
            with(&heaps(&robbed), |mem| got.glance(mem, &WANTED)),
            Some(false)
        );
        got.add(look(&heaps(&robbed), &got.before));
        assert_eq!(got.counts().unwrap().counters[&COUNTERS[0]], 7);
        // Not there any more: news once, then nothing to glance at.
        assert_eq!(with(&[], |mem| got.glance(mem, &WANTED)), Some(false));
        assert_eq!(with(&heaps(&robbed), |mem| got.glance(mem, &WANTED)), None);
        // The places' table freed and used for something else: not taken.
        got.add(look(&heaps(&robbed), &got.before));
        let mut freed = robbed.clone();
        freed.used = false;
        assert_eq!(
            with(&heaps(&freed), |mem| got.glance(mem, &WANTED)),
            Some(false)
        );
    }

    /// A thing picked up (a card): the game marks it found at once, while its
    /// tables may tell nothing of it. A glance sees it, before any save.
    #[test]
    fn a_thing_picked_up_is_seen_before_a_save() {
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        let heaps = |game: &Game| [game.runs(BASE), game.saves()];
        let mut got = Got::default();
        got.add(Some(of(&game)));
        assert_eq!(with(&heaps(&game), |mem| got.glance(mem, &WANTED)), None);
        game.things[7].1 = Is::At(1_797_205_025);
        assert_eq!(
            with(&heaps(&game), |mem| got.glance(mem, &WANTED)),
            Some(false)
        );
        // (Told once.)
        assert_eq!(with(&heaps(&game), |mem| got.glance(mem, &WANTED)), None);
        let known = of(&game);
        let again = look_at(&heaps(&game), &got.before, Some(&known));
        assert!(got.add(again));
        assert!(got.counts().unwrap().found.contains(&FOUND[7]));
        assert_eq!(with(&heaps(&game), |mem| got.glance(mem, &WANTED)), None);
    }

    /// The statistics that move all the time as the game is played (time,
    /// distances) are taken in by a glance, but are no reason to read all of
    /// it again; what the checklist counts still is.
    #[test]
    fn statistics_that_always_move_are_no_news() {
        const STATS: Wanted = Wanted {
            stats: &[0x1111],
            ..WANTED
        };
        let mut game = Game::new();
        game.met = FOUND[THINGS..THINGS + 3].to_vec();
        let heaps = |game: &Game| [game.runs(BASE), game.saves()];
        let look = |game: &Game| {
            with(&heaps(game), |mem| {
                search(
                    mem,
                    &STATS,
                    &Before::default(),
                    Through::All,
                    &mut Seen::default(),
                )
            })
        };
        let stat = |got: &Got| got.counts().unwrap().stats[&(0x1111, 5, THE_SAVE)];
        let mut got = Got::default();
        assert!(got.add(look(&game)));
        assert_eq!(stat(&got), 5);
        let glance = |got: &mut Got, game: &Game| with(&heaps(game), |mem| got.glance(mem, &STATS));
        assert_eq!(glance(&mut got, &game), None);
        assert!(!got.stats_moved);
        // Time goes by: taken in, and no news.
        let at = (game.statistics.iter()).position(|s| s.0 == (0x1111, 5, THE_SAVE));
        game.statistics[at.unwrap()].1 = 77;
        assert_eq!(glance(&mut got, &game), None);
        assert!(std::mem::take(&mut got.stats_moved));
        assert_eq!(stat(&got), 77);
        assert_eq!(glance(&mut got, &game), None);
        assert!(!got.stats_moved);
        // Nor is it news to a look.
        game.statistics[at.unwrap()].1 = 78;
        assert!(!got.add(look(&game)) && got.same);
        assert_eq!(stat(&got), 78);
        // A place robbed is.
        game.statistics[6].1 = 7;
        game.statistics[at.unwrap()].1 = 79;
        assert_eq!(glance(&mut got, &game), Some(false));
        assert!(got.add(look(&game)));
        assert_eq!(got.counts().unwrap().counters[&COUNTERS[0]], 7);
        assert_eq!(glance(&mut got, &game), None);
    }

    /// A look that finds less than before is another save: it is told so.
    #[test]
    fn a_look_that_finds_less_is_another_save() {
        let game = Game::new();
        let mut older = Game::new();
        older.statistics[3].1 = 40.0f32.to_bits();
        let mut got = Got::default();
        got.add(Some(of(&game)));
        assert!(!got.gone);
        got.add(Some(of(&older)));
        assert!(got.gone);
        assert_eq!(got.counts().unwrap().shares[&0], 40.0);
    }

    /// Without a saves folder where VODKA has it: one the game was given, in
    /// its environment or command line, is found; else there is none, and
    /// the tables are glanced at (above).
    #[test]
    fn a_saves_folder_is_found_where_the_game_was_told() {
        let root = std::env::temp_dir().join(format!("la-saves-{}", std::process::id()));
        let data = root.join("Kelvaroq-data");
        let saves = data.join("7952987A").join("saves");
        std::fs::create_dir_all(&saves).unwrap();
        std::fs::create_dir_all(root.join("other").join("notatitle").join("saves")).unwrap();
        let os = |s: &Path| s.as_os_str().to_owned();
        let of = |given: Vec<std::ffi::OsString>| data_dirs_of(None, given.into_iter());
        assert_eq!(of(vec![os(&data)]), std::slice::from_ref(&data));
        let named = format!("--data-dir={}", data.display());
        assert_eq!(of(vec![named.into()]), std::slice::from_ref(&data));
        assert_eq!(of(vec![os(&saves)]), std::slice::from_ref(&data));
        assert_eq!(
            of(vec![os(saves.parent().unwrap()), os(&data)]),
            std::slice::from_ref(&data)
        );
        let none = vec![
            os(&root),
            os(&root.join("other")),
            "C:\\Windows;C:\\".into(),
            "relative".into(),
            "".into(),
        ];
        assert!(of(none).is_empty());
        // What VODKA tells is taken as it is, when it is there.
        let told = data_dirs_of(Some(root.join("other")), std::iter::empty());
        assert_eq!(told, [root.join("other")]);
        assert!(data_dirs_of(Some(root.join("gone")), std::iter::empty()).is_empty());
        std::fs::remove_dir_all(&root).unwrap();
    }

    /// A load is told by its many reports; it is looked after for a while.
    #[test]
    fn a_load_is_looked_after() {
        let now = Instant::now();
        let after = |s| now + Duration::from_secs(s);
        let mut reports = Vec::new();
        let load: Vec<bool> = (0..5).map(|s| is_load(&mut reports, after(s))).collect();
        assert_eq!(load, [false, false, false, true, true]);
        assert!(!is_load(&mut reports, after(60)));

        // The first one's row goes on for over a minute; then one is done
        // now and then; then a save that has little of the first is loaded.
        let mut loads = Loads::default();
        let first: Vec<u64> = (0..76)
            .filter(|&s| loads.reported(false, s == 0, after(s)))
            .collect();
        assert_eq!(first, [0]);
        assert!([100, 140, 145, 200].map(|s| loads.reported(false, false, after(s))) == [false; 4]);
        let other: Vec<u64> = (300..376)
            .filter(|&s| loads.reported(s % 30 == 0, false, after(s)))
            .collect();
        assert_eq!(other, [303]);
        // The same one loaded again, at once.
        let same: Vec<u64> = (376..450)
            .filter(|&s| loads.reported(s < 380, false, after(s)))
            .collect();
        assert_eq!(same, [379]);

        let mut looks = None;
        assert!(!Looks::reported(&mut looks, false, now) && looks.is_none());
        assert!(Looks::reported(&mut looks, true, now));
        assert!(!Looks::reported(&mut looks, true, after(1)));
        assert_eq!(looks.unwrap().left, LOOKS);
    }

    #[test]
    fn other_memory_is_not_taken_for_it() {
        // The same bytes elsewhere: what they tell of is not there.
        let game = Game::new();
        let moved = Made(BASE + 0x100_0000, game.runs(BASE).1);
        assert!(look(&[moved, game.saves()], &Before::default()).is_none());
        assert!(look(&[], &Before::default()).is_none());
        // Cut anywhere: no panic.
        let whole = game.runs(BASE);
        for n in (0..whole.1.len()).step_by(1008) {
            let _ = look(&[Made(BASE, whole.1[..n].to_vec())], &Before::default());
        }
    }

    /// How long memory without it takes to look through (run with `--release
    /// --ignored --nocapture`): 2 GB, half of it addresses.
    #[test]
    #[ignore = "measures"]
    fn how_long_two_gigabytes_take() {
        let mut heaps: Vec<Vec<usize>> = (0..32usize)
            .map(|n| (0..8 << 20).map(|i: usize| i.wrapping_mul(n | 1)).collect())
            .collect();
        for heap in &mut heaps[16..] {
            let base = heap.as_ptr() as usize;
            let n = heap.len() * 8;
            heap.iter_mut().for_each(|w| *w = (base + *w % n) & !7);
        }
        let since = Instant::now();
        let (found, seen) = Finder::default().read(
            &memory(),
            &WANTED,
            &Before::default(),
            None,
            true,
            false,
            Instant::now(),
        );
        println!("{seen:?} in {:?}", since.elapsed());
        assert!(found.is_none() && heaps.len() == 32);
    }

    /// The whole way, in this process's own memory.
    #[test]
    fn it_is_found_in_the_running_process() {
        use windows_sys::Win32::System::Memory::{
            MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree,
        };
        let size = 2 << 20;
        // SAFETY: memory of our own, written within its size, freed at the
        // end.
        unsafe {
            let at = VirtualAlloc(
                std::ptr::null(),
                size,
                MEM_COMMIT | MEM_RESERVE,
                PAGE_READWRITE,
            );
            assert!(!at.is_null());
            let game = Game::new();
            let mut m = game.runs(at as usize).1;
            m.extend(game.saves().1);
            assert!(m.len() <= size);
            std::ptr::copy_nonoverlapping(m.as_ptr(), at.cast::<u8>(), m.len());
            drop(m);
            let (found, _) = Finder::default().read(
                &memory(),
                &WANTED,
                &Before::default(),
                None,
                true,
                false,
                Instant::now(),
            );
            VirtualFree(at, 0, MEM_RELEASE);
            check(&found.unwrap().counts);
        }
    }
}
