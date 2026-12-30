//! The play recorder: a second log, in the temporary folder, of what the
//! game changed of what the checklist reads, and whether the checklist
//! ticked something for it ("BRAK" when the game counts more and nothing
//! new was ticked). For players who test: they send this one file.
//!
//! It reads nothing of its own: only the counts the watcher already read
//! (`counts_read`), and only when they changed. No user's name, no path but
//! the game folder's own name, nothing sent anywhere. On by default in a
//! test version ("-test" in it), off otherwise; `rejestrator = on|off` in
//! the settings. Kept across sessions, the newest 2 MB at most.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::io::Write;
use std::path::Path;
use std::sync::{Mutex, OnceLock, PoisonError};

use super::{
    COMPLETED, Counts, Had, LINES, Mark, PASSED, ROBBED, Single, beside, goals, host, in_game,
    listed, map, mets_had, places_had, state, steps_of, watched,
};

/// The file, beside the one file the mod keeps (else in the temporary folder).
const FILE: &str = "local_achievements_zapis.txt";
/// How large it may get; then the older half goes.
const CAP: usize = 2 << 20;
/// So many lines of the game's own statistics for one change at most.
const MOST: usize = 60;
/// The lines whose steps' names tell of the story: only their numbers.
const VEILED: [&str; 3] = ["story", "tasks", "strangers"];

/// What the checklist had of the game's counts last time.
#[derive(Debug, Clone, Default, PartialEq)]
struct View {
    counts: Counts,
    /// By line: what the game counts of it, and what the checklist has
    /// without the user's own ticks.
    lines: Vec<(&'static str, Option<u32>, u32)>,
    /// What the checklist has ticked by the game, by line.
    ticked: BTreeMap<&'static str, BTreeSet<String>>,
}

struct Rec {
    last: Option<View>,
    /// This session's heading was written.
    began: bool,
    /// When and where the bottles' counter last rose.
    bottle: Option<String>,
}

static REC: Mutex<Rec> = Mutex::new(Rec {
    last: None,
    began: false,
    bottle: None,
});

/// The checklist has new counts from the game (they are in its state).
pub(super) fn counts_read() {
    let config = super::config();
    let version = version();
    if !config.recorder.unwrap_or_else(|| on_by_default(&version)) {
        return;
    }
    let Some(counts) = state().counts.clone() else {
        return;
    };
    let mut rec = REC.lock().unwrap_or_else(PoisonError::into_inner);
    if rec.last.as_ref().is_some_and(|v| v.counts == counts) {
        return;
    }
    let now = view(counts);
    let here = host().here().map(|h| (h.x, h.y));
    let mut text = report(rec.last.as_ref(), &now, names(), here);
    if text.starts_with("zmiana")
        && let Some(old) = &rec.last
    {
        let (told, rose) = bottles(&old.counts, &now.counts, rec.bottle.as_deref());
        text.push_str(&told);
        if rose {
            let at = here.map_or("?".to_owned(), |(x, y)| format!("{x:.0}, {y:.0}"));
            rec.bottle = Some(format!("{} przy {at}", local_time()));
        }
    }
    rec.last = Some(now);
    if text.is_empty() {
        return;
    }
    let mut out = String::new();
    if !std::mem::replace(&mut rec.began, true) {
        let port = host().one_file().and_then(|f| port_name(&f));
        out.push_str(&format!(
            "\r\n=== Local-Interactive {version} | port: {} | {} ===\r\n",
            port.as_deref().unwrap_or("?"),
            local_time()
        ));
    }
    out.push_str(&format!("[{}] {text}", local_time()));
    let dir = host()
        .one_file()
        .and_then(|f| f.parent().map(Path::to_path_buf));
    let path = dir.unwrap_or_else(std::env::temp_dir).join(FILE);
    if let Err(e) = append(&path, &out) {
        tracing::warn!("recorder: not written: {e}");
    }
}

/// The mod's version, as its credit has it.
fn version() -> String {
    let credit = host().credit().unwrap_or_default();
    version_in(&credit).unwrap_or("?").to_owned()
}

fn version_in(credit: &str) -> Option<&str> {
    credit
        .split_whitespace()
        .find(|w| w.starts_with(|c: char| c.is_ascii_digit()) && w.contains('.'))
}

fn on_by_default(version: &str) -> bool {
    version.contains("-test")
}

/// The game folder's name, from where the settings are (`<game>\mods\...`):
/// no more of the path.
fn port_name(file: &Path) -> Option<String> {
    let name = |p: &Path| p.file_name().map(|n| n.to_string_lossy().into_owned());
    // (Not the mod's own folder, nor the mods folder: the game's.)
    let mut dirs = file.ancestors().skip(1);
    dirs.find_map(|dir| {
        let n = name(dir)?;
        let own = n.eq_ignore_ascii_case("mods") || n.eq_ignore_ascii_case("local-interactives");
        (!own).then_some(n)
    })
}

#[cfg(windows)]
fn local_time() -> String {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::GetLocalTime;
    // SAFETY: a plain out-parameter.
    let t = unsafe {
        let mut t = std::mem::zeroed::<SYSTEMTIME>();
        GetLocalTime(&mut t);
        t
    };
    format!(
        "{}-{:02}-{:02} {:02}:{:02}:{:02}",
        t.wYear, t.wMonth, t.wDay, t.wHour, t.wMinute, t.wSecond
    )
}

#[cfg(not(windows))]
fn local_time() -> String {
    let [y, m, d, hh, mm, ss] = crate::unix::local_now().0;
    format!("{y}-{m:02}-{d:02} {hh:02}:{mm:02}:{ss:02}")
}

/// What the checklist makes of `counts` (they are its state's now).
fn view(counts: Counts) -> View {
    let (goals, had) = goals();
    let lines = goals
        .iter()
        .map(|g| (g.line.key, in_game(g.line, &counts), g.found))
        .collect();
    let mut ticked: BTreeMap<&'static str, BTreeSet<String>> = BTreeMap::new();
    let all = listed();
    for (i, step) in all.steps.iter().enumerate() {
        if had.get(i) == Some(&Had::Game) {
            ticked.entry(step.line).or_default().insert(step_name(i));
        }
    }
    let d = map::data();
    // (A place that is a step was told of as that.)
    for (p, had) in d.places.iter().zip(places_had().iter().copied()) {
        if had == Had::Game && p.steps().next().is_none() {
            let layer = &d.layers[p.layer];
            let line = if layer.line.is_empty() {
                layer.key
            } else {
                layer.line
            };
            ticked.entry(line).or_default().insert(p.key.to_owned());
        }
    }
    for (s, had) in d.species.iter().zip(mets_had()) {
        if had == Had::Game {
            ticked.entry(s.what).or_default().insert(s.key.to_owned());
        }
    }
    View {
        counts,
        lines,
        ticked,
    }
}

/// A step as the log has it: of the story only its number.
fn step_name(i: usize) -> String {
    let step = &listed().steps[i];
    if VEILED.contains(&step.line) {
        format!("{}#{}", step.line, i - steps_of(step.line).start + 1)
    } else {
        step.tick_key()
    }
}

/// What the game's statistics are known as.
#[derive(Debug, Default)]
struct Names {
    /// A thing, a place, a mission (by its number only), a challenge.
    hashes: HashMap<u32, String>,
    /// Yes or no, and counters: a statistic's name and of what.
    pairs: HashMap<(u32, u32), String>,
    /// A line by its row in the game's progress statistic.
    rows: HashMap<u32, &'static str>,
    /// A single row of the statistics.
    singles: HashMap<Single, String>,
}

fn names() -> &'static Names {
    static NAMES: OnceLock<Names> = OnceLock::new();
    NAMES.get_or_init(|| {
        let mut n = Names::default();
        for line in LINES.iter() {
            if line.row != 0 {
                n.rows.insert(line.row, line.key);
            }
            if let Some(c) = line.counter {
                n.pairs.insert(c, line.key.to_owned());
            }
        }
        let all = listed();
        for (i, step) in all.steps.iter().enumerate() {
            let name = step_name(i);
            for (row, _) in beside(step) {
                n.singles.insert(row, name.clone());
            }
            match step.mark {
                Some(Mark::Robbed(place)) => {
                    n.pairs.insert((ROBBED, place), name.clone());
                    n.hashes.insert(place, name);
                }
                Some(Mark::Set(a, b)) => {
                    n.pairs.insert((a, b), name);
                }
                Some(Mark::Mission(of) | Mark::Every(of)) => {
                    for h in of.into_iter().filter(|h| *h != 0) {
                        n.hashes.insert(h, name.clone());
                    }
                }
                Some(Mark::Met(kind)) => {
                    n.singles
                        .insert((super::KIT, kind, super::THE_SAVE), name.clone());
                    n.hashes.insert(kind, name);
                }
                Some(Mark::Challenge(c)) => {
                    n.hashes.insert(c, name);
                }
                Some(Mark::Row(row, _)) => {
                    n.singles.insert(row, name);
                }
                Some(Mark::Race { own: Some(own), .. }) => {
                    n.singles.insert((super::RACE, own, super::THE_SAVE), name);
                }
                _ => {}
            }
        }
        let d = map::data();
        for p in &d.places {
            let story = |s: &str| VEILED.iter().any(|v| s.starts_with(&format!("{v}/")));
            if VEILED.contains(&d.layers[p.layer].line) || p.steps().any(story) {
                continue;
            }
            for h in &p.game {
                n.hashes.entry(*h).or_insert_with(|| p.key.to_owned());
                n.pairs
                    .entry((COMPLETED, *h))
                    .or_insert_with(|| p.key.to_owned());
            }
        }
        for s in &d.species {
            for h in &s.game {
                n.hashes.entry(*h).or_insert_with(|| s.key.to_owned());
            }
        }
        // What it is there to learn: told apart by its kind.
        for w in watched() {
            let name = match (w.kind, w.name) {
                (kind, "") => format!("{kind}, nieznane"),
                (kind, name) => format!("{kind} {name}"),
            };
            match w.row() {
                Some(row) => _ = n.singles.entry(row).or_insert(name),
                None => _ = n.hashes.entry(w.hash).or_insert(name),
            }
        }
        n
    })
}

fn label(name: Option<&String>) -> String {
    name.map_or(String::new(), |n| format!(" ({n})"))
}

/// What changed from `old` to `new`, as lines of the log ("": nothing), and
/// where the player is as that is read (up to some seconds after it was).
fn report(old: Option<&View>, new: &View, names: &Names, here: Option<(f32, f32)>) -> String {
    let Some(old) = old else {
        return format!("START: stan linii (gra/mod):{}\r\n", summary(new));
    };
    let had: HashMap<_, _> = old.lines.iter().map(|(k, g, m)| (*k, (*g, *m))).collect();
    // Fewer than before: another save, not something done.
    let fewer = new.lines.iter().any(|(k, g, m)| {
        had.get(k)
            .is_some_and(|(was, mod_was)| g < was || m < mod_was)
    });
    if fewer {
        return format!(
            "INNY ZAPIS (wczytanie): stan linii (gra/mod):{}\r\n",
            summary(new)
        );
    }
    let mut out = Vec::new();
    let mut stats = changes(&old.counts, &new.counts, names);
    if stats.len() > MOST {
        let more = stats.len() - MOST;
        stats.truncate(MOST);
        stats.push(format!("... i {more} więcej"));
    }
    out.extend(stats);
    let none = BTreeSet::new();
    for (key, game, own) in &new.lines {
        let (was, own_was) = had.get(key).copied().unwrap_or((None, 0));
        let before = old.ticked.get(key).unwrap_or(&none);
        let fresh: Vec<&String> = (new.ticked.get(key).unwrap_or(&none))
            .difference(before)
            .collect();
        if game == &was && own == &own_was && fresh.is_empty() {
            continue;
        }
        let n = |n: Option<u32>| n.map_or("-".to_owned(), |n| n.to_string());
        let ticked = if !fresh.is_empty() {
            /// So many names at most; then how many more.
            const NAMED: usize = 20;
            let all: Vec<&str> = fresh.iter().take(NAMED).map(|s| s.as_str()).collect();
            let more = fresh.len().saturating_sub(NAMED);
            let more = if more > 0 {
                format!(" i {more} więcej")
            } else {
                String::new()
            };
            format!("odhaczone: {}{more}", all.join(", "))
        } else if game > &was && own <= &own_was {
            "BRAK".to_owned()
        } else if own > &own_was {
            "odhaczone: liczba".to_owned()
        } else {
            "-".to_owned()
        };
        out.push(format!(
            "linia {key}: gra {} -> {}, mod {own_was} -> {own}, {ticked}",
            n(was),
            n(*game)
        ));
    }
    if out.is_empty() {
        return String::new();
    }
    let mut text = String::from("zmiana\r\n");
    if let Some((x, y)) = here {
        text.push_str(&format!("  pozycja gracza: {x:.0}, {y:.0}\r\n"));
    }
    for l in out {
        text.push_str(&format!("  {l}\r\n"));
    }
    text
}

/// Whether the bottles' counter rose, and what was found with it or after it
/// of the collectibles without a name: the game's lists may be read later
/// than its counters, so `last` (when and where it rose before) is told too.
fn bottles(old: &Counts, new: &Counts, last: Option<&str>) -> (String, bool) {
    let counter = LINES.iter().find(|l| l.key == "bottles");
    let of = |c: &Counts| {
        let n = counter.and_then(|l| c.counters.get(&l.counter?));
        n.copied().unwrap_or(0)
    };
    let (was, now) = (of(old), of(new));
    let fresh: Vec<String> = (watched())
        .filter(|w| w.kind == "thing" && w.name.is_empty())
        .filter(|w| new.found.contains(&w.hash) && !old.found.contains(&w.hash))
        .map(|w| format!("{:08x}", w.hash))
        .collect();
    let mut out = String::new();
    if now > was {
        let with = if fresh.is_empty() {
            "na razie żaden (patrz następne wpisy)".to_owned()
        } else {
            fresh.join(", ")
        };
        out = format!("  BUTELKA: licznik {was} -> {now}, kandydaci: {with}\r\n");
    } else if !fresh.is_empty() {
        out = format!(
            "  KANDYDAT NA BUTELKĘ: {}, licznik bez zmian ({now}), ostatnio wzrósł: {}\r\n",
            fresh.join(", "),
            last.unwrap_or("jeszcze nie")
        );
    }
    (out, now > was)
}

/// The lines that have anything: `key gra/mod`.
fn summary(v: &View) -> String {
    let mut out = String::new();
    for (key, game, own) in &v.lines {
        if game.unwrap_or(0) > 0 || *own > 0 {
            let g = game.map_or("-".to_owned(), |n| n.to_string());
            out.push_str(&format!(" {key} {g}/{own},"));
        }
    }
    if out.is_empty() {
        " (nic)".to_owned()
    } else {
        out.pop();
        out
    }
}

/// The game's own statistics that changed: `old -> new`.
fn changes(old: &Counts, new: &Counts, names: &Names) -> Vec<String> {
    let mut out = Vec::new();
    let pair =
        |(a, b): &(u32, u32)| format!("{a:08x}/{b:08x}{}", label(names.pairs.get(&(*a, *b))));
    let hash = |h: &u32| format!("{h:08x}{}", label(names.hashes.get(h)));
    let keys: BTreeSet<_> = old.counters.keys().chain(new.counters.keys()).collect();
    for k in keys {
        let (a, b) = (old.counters.get(k), new.counters.get(k));
        if a != b {
            let (a, b) = (a.copied().unwrap_or(0), b.copied().unwrap_or(0));
            out.push(format!("licznik {}: {a} -> {b}", pair(k)));
        }
    }
    let rows: BTreeSet<_> = old.shares.keys().chain(new.shares.keys()).collect();
    for row in rows {
        let (a, b) = (old.shares.get(row), new.shares.get(row));
        if a.map(|a| a.to_bits()) != b.map(|b| b.to_bits()) {
            let line = names.rows.get(row).copied().unwrap_or("?");
            let p = |s: Option<&f32>| s.map_or("-".to_owned(), |s| format!("{s:.2}%"));
            out.push(format!("udział {line} ({row:08x}): {} -> {}", p(a), p(b)));
        }
    }
    let flags = |what: &str, a: &HashSet<(u32, u32)>, b: &HashSet<(u32, u32)>, out: &mut Vec<_>| {
        let mut all: Vec<_> = a.symmetric_difference(b).collect();
        all.sort();
        for k in all {
            let (x, y) = if b.contains(k) { (0, 1) } else { (1, 0) };
            out.push(format!("{what} {}: {x} -> {y}", pair(k)));
        }
    };
    flags("flaga", &old.marks, &new.marks, &mut out);
    flags("statystyka", &old.any, &new.any, &mut out);
    let sets = |what: &str, a: &HashSet<u32>, b: &HashSet<u32>, out: &mut Vec<_>| {
        if a.len() != b.len() || a != b {
            out.push(format!("{what}: {} -> {}", a.len(), b.len()));
        }
        let mut all: Vec<_> = a.symmetric_difference(b).collect();
        all.sort();
        for h in all {
            let sign = if b.contains(h) { '+' } else { '-' };
            out.push(format!("  {sign} {}", hash(h)));
        }
    };
    sets("misje ukończone", &old.missions, &new.missions, &mut out);
    sets("znalezione", &old.found, &new.found, &mut out);
    sets("wyzwania", &old.challenges, &new.challenges, &mut out);
    let none = HashSet::new();
    let (a, b) = (old.completed.as_ref(), new.completed.as_ref());
    sets(
        "ukończone miejsca",
        a.unwrap_or(&none),
        b.unwrap_or(&none),
        &mut out,
    );
    sets("skarbce banków", &old.vaults, &new.vaults, &mut out);
    let mut rows: Vec<_> = old.rows.symmetric_difference(&new.rows).collect();
    rows.sort();
    for ((a, b, c), n) in rows {
        let (x, y) = if new.rows.contains(&((*a, *b, *c), *n)) {
            (0, 1)
        } else {
            (1, 0)
        };
        // (Of a mission whether it was passed: by the mission's name.)
        let mission = names.hashes.get(c).filter(|_| (*a, *b) == (PASSED, 0));
        let name = label(names.singles.get(&(*a, *b, *c)).or(mission));
        out.push(format!(
            "wiersz {a:08x}/{b:08x}/{c:08x}={n}{name}: {x} -> {y}"
        ));
    }
    let mut races: Vec<_> = old.races.symmetric_difference(&new.races).collect();
    races.sort();
    for r in races {
        let (x, y) = if new.races.contains(r) {
            (0, 1)
        } else {
            (1, 0)
        };
        out.push(format!("wyścig {r:016x}: {x} -> {y}"));
    }
    out
}

/// Adds `text` at the end of the file; when it would be larger than `CAP`,
/// only the newest half of what was there is kept.
fn append(path: &Path, text: &str) -> std::io::Result<()> {
    let len = std::fs::metadata(path).map_or(0, |m| m.len() as usize);
    if len + text.len() <= CAP {
        let mut f = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)?;
        return f.write_all(text.as_bytes());
    }
    let old = std::fs::read(path).unwrap_or_default();
    let mut all = newest(&old, CAP / 2).to_vec();
    all.extend_from_slice(text.as_bytes());
    std::fs::write(path, all)
}

/// The last `most` bytes at most, from the start of a line.
fn newest(bytes: &[u8], most: usize) -> &[u8] {
    if bytes.len() <= most {
        return bytes;
    }
    let from = bytes.len() - most;
    match bytes[from..].iter().position(|b| *b == b'\n') {
        Some(i) => &bytes[from + i + 1..],
        None => &[],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lines(l: &[(&'static str, Option<u32>, u32)]) -> Vec<(&'static str, Option<u32>, u32)> {
        l.to_vec()
    }

    #[test]
    fn on_in_test_versions_only() {
        let v = version_in("Local-Interactive 3.0.0-test18 · by Kindeeer");
        assert_eq!(v, Some("3.0.0-test18"));
        assert!(on_by_default(v.unwrap()));
        assert!(!on_by_default("3.0.0"));
        assert!(!on_by_default("?"));
        let (c, bad) = crate::parse_config("rejestrator = off\n");
        assert_eq!((c.recorder, bad.len()), (Some(false), 0));
        let (c, _) = crate::parse_config("rejestrator = on\n");
        assert_eq!(c.recorder, Some(true));
        assert_eq!(crate::parse_config("").0.recorder, None);
    }

    #[test]
    fn only_the_game_folders_name() {
        let f = Path::new(r"C:\Users\Someone\Games\Vodka-noc\mods\local_achievements.txt");
        assert_eq!(port_name(f).as_deref(), Some("Vodka-noc"));
        let f = Path::new(r"C:\Games\Vodka-noc\mods\Local-interactives\local_achievements.txt");
        assert_eq!(port_name(f).as_deref(), Some("Vodka-noc"));
        let f = Path::new(r"D:\LarpCity\local_achievements.txt");
        assert_eq!(port_name(f).as_deref(), Some("LarpCity"));
    }

    #[test]
    fn keeps_the_newest_whole_lines() {
        let text = b"one\r\ntwo\r\nthree\r\n";
        assert_eq!(newest(text, 100), text);
        assert_eq!(newest(text, 9), b"three\r\n");
        assert_eq!(newest(text, 3), b"");
        let dir = std::env::temp_dir().join(format!("la-rec-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join(FILE);
        let line = "x".repeat(98) + "\r\n";
        let big = line.repeat(CAP / 100 + 1);
        append(&path, &big).unwrap();
        assert_eq!(std::fs::metadata(&path).unwrap().len() as usize, big.len());
        // One more is too many: the newest half stays, from a line's start.
        append(&path, "last\r\n").unwrap();
        let kept = std::fs::read(&path).unwrap();
        assert!(kept.len() <= CAP / 2 + 6 && kept.len() > CAP / 2 - 100);
        assert!(kept.starts_with(b"xx") && kept.ends_with(b"x\r\nlast\r\n"));
        assert_eq!((kept.len() - 6) % 100, 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn tells_what_was_ticked_and_what_was_not() {
        let mut names = Names::default();
        names
            .pairs
            .insert((ROBBED, 0x82281), "stickups/mini-mart".to_owned());
        names.hashes.insert(0xabc, "flamingo-12".to_owned());
        let old = View {
            lines: lines(&[("stickups", Some(10), 10), ("flamingos", Some(5), 5)]),
            ..View::default()
        };
        assert!(
            report(None, &old, &names, None)
                .starts_with("START: stan linii (gra/mod): stickups 10/10, flamingos 5/5")
        );
        let mut new = View {
            lines: lines(&[("stickups", Some(11), 11), ("flamingos", Some(6), 5)]),
            ..old.clone()
        };
        new.counts.counters.insert((ROBBED, 0x82281), 1);
        new.counts.found.insert(0xabc);
        new.ticked
            .entry("stickups")
            .or_default()
            .insert("stickups/mini-mart".to_owned());
        let r = report(Some(&old), &new, &names, None);
        assert!(r.starts_with("zmiana\r\n"), "{r}");
        assert!(
            r.contains("licznik 3cc7fbb1/00082281 (stickups/mini-mart): 0 -> 1"),
            "{r}"
        );
        assert!(
            r.contains("znalezione: 0 -> 1\r\n    + 00000abc (flamingo-12)"),
            "{r}"
        );
        assert!(
            r.contains("linia stickups: gra 10 -> 11, mod 10 -> 11, odhaczone: stickups/mini-mart"),
            "{r}"
        );
        assert!(
            r.contains("linia flamingos: gra 5 -> 6, mod 5 -> 5, BRAK"),
            "{r}"
        );
        // The same again is nothing; fewer is another save.
        let here = Some((1.0, 2.0));
        assert_eq!(report(Some(&new), &new, &names, here), "");
        assert!(report(Some(&new), &old, &names, here).starts_with("INNY ZAPIS"));
    }

    #[test]
    fn tells_of_a_bottle_and_what_turned_with_it() {
        let bottle = |n: u32, found: &[u32]| {
            let mut c = Counts::default();
            c.counters.insert((0x61f9_7681, 0), n);
            c.found.extend(found);
            c
        };
        let (none, id) = (bottle(0, &[]), 0x0710_74bd);
        let (told, rose) = bottles(&none, &bottle(1, &[id]), None);
        assert!(rose && told.contains("BUTELKA: licznik 0 -> 1, kandydaci: 071074bd"));
        // The list of the things found read only later.
        let (told, rose) = bottles(&none, &bottle(1, &[]), None);
        assert!(rose && told.contains("na razie żaden"));
        let (told, rose) = bottles(&bottle(1, &[]), &bottle(1, &[id]), Some("12:00 przy 1, 2"));
        assert!(!rose && told.contains("071074bd, licznik bez zmian (1), ostatnio wzrósł: 12:00"));
        // One with a name is no candidate, and nothing new is nothing.
        let named = bottle(0, &[0x62d8_e946]);
        assert_eq!(bottles(&none, &named, None), (String::new(), false));
    }

    #[test]
    fn names_pool_medals_and_lists() {
        let mut new = View::default();
        let save = 0x5b5e_effe;
        new.counts.rows.extend([
            ((0x68ea_5b9f, 0x0e97_d8b9, save), 1),
            ((0x2322_60d0, 0x0e97_d8b9, save), 1),
            ((0x88b7_a27f, 0x90bf_b16a, save), 2),
            ((0x88b7_a27f, 0, 0xf204_5e41), 1),
        ]);
        new.counts.missions.insert(0xf204_5e41);
        // (All of them are asked for.)
        let asked = super::super::wanted().rows;
        assert!(new.counts.rows.iter().all(|r| asked.contains(r)));
        let r = report(Some(&View::default()), &new, super::names(), None);
        for told in [
            "68ea5b9f/0e97d8b9/5b5eeffe=1 (pool/rusty-anchor)",
            "232260d0/0e97d8b9/5b5eeffe=1 (pool/rusty-anchor)",
            "88b7a27f/90bfb16a/5b5eeffe=2 (medals/thrillbilly-mud-club-drag-trial)",
            "88b7a27f/00000000/f2045e41=1 (decks/adrenals-and-venison)",
            "+ f2045e41 (decks/adrenals-and-venison)",
        ] {
            assert!(r.contains(told), "{told}: {r}");
        }
    }

    #[test]
    fn tells_what_is_not_known_yet_and_where() {
        let names = super::names();
        let old = View::default();
        let mut new = View::default();
        // A collectible on no map of ours, a race without a name, the vault
        // of a bank, and a standout vehicle that has no name.
        new.counts.found.insert(0x0710_74bd);
        for row in [(0x2984_a514, 0x063f_3aef), (0xbb8d_6a51, 0x08f6_7408)] {
            new.counts.rows.insert(((row.0, row.1, 0x5b5e_effe), 1));
        }
        new.counts.vaults.insert(0x6f95_5edd);
        let r = report(Some(&old), &new, names, Some((-3747.4, -5866.0)));
        for told in [
            "pozycja gracza: -3747, -5866",
            "+ 071074bd (thing, nieznane)",
            "wiersz 2984a514/063f3aef/5b5eeffe=1 (race, nieznane): 0 -> 1",
            "wiersz bb8d6a51/08f67408/5b5eeffe=1 (kit, nieznane): 0 -> 1",
            "+ 6f955edd (banks/fleeca-ocean-beach-large)",
        ] {
            assert!(r.contains(told), "{told}: {r}");
        }
    }

    #[test]
    fn no_story_names() {
        let n = names();
        assert!(!n.rows.is_empty() && !n.hashes.is_empty());
        let all = listed();
        for (i, step) in all.steps.iter().enumerate() {
            if VEILED.contains(&step.line) {
                let named = n.hashes.values().chain(n.pairs.values());
                let own = format!("/{}", step.key);
                assert!(
                    named.clone().all(|v| v != step.key && !v.ends_with(&own)),
                    "{}",
                    step.key
                );
                assert!(step_name(i).starts_with(step.line) && step_name(i).contains('#'));
            }
        }
    }
}
