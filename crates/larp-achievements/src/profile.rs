//! The user's profiles: each with ticks, timers and notes of its own (a new
//! game, someone else at the same PC). How the mod looks, its buttons and
//! the map's filter are the same for all, and what the game itself reports
//! goes by the save loaded.
//!
//! What is of the profile in use lies where it always did, in the parts of
//! its own (`store`); that of the others waits, each profile's in one part.
//! The mod never changes the profile by itself.

use super::map::cooldown;
use super::{Lang, checklist, copies, own, photos, store};

/// How many there can be, and how long a name is.
pub(crate) const MOST: usize = 5;
pub(crate) const NAME: usize = 24;

/// One of them. The first has no name until the user gives it one.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Profile {
    id: u32,
    name: String,
}

/// All of them, in the order they were made, and the one in use.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Profiles {
    all: Vec<Profile>,
    now: usize,
}

impl Default for Profiles {
    fn default() -> Self {
        Profiles {
            all: vec![Profile {
                id: 1,
                name: String::new(),
            }],
            now: 0,
        }
    }
}

fn read(text: &str) -> Profiles {
    let mut out = Profiles {
        all: Vec::new(),
        now: 0,
    };
    for line in text.lines() {
        // (One without a name ends in its tab, or has lost it.)
        let mut of = line.trim_start_matches('\u{FEFF}').splitn(3, '\t');
        let mut next = || of.next().unwrap_or_default();
        let (id, now, name) = (next(), next(), next());
        let Ok(id) = id.trim().parse() else {
            continue;
        };
        if out.all.len() >= MOST || out.all.iter().any(|p| p.id == id) {
            continue;
        }
        if now.trim() == "1" {
            out.now = out.all.len();
        }
        out.all.push(Profile {
            id,
            name: own::tidy(name, NAME),
        });
    }
    if out.all.is_empty() {
        return Profiles::default();
    }
    out
}

fn text(of: &Profiles) -> String {
    let lines = of.all.iter().enumerate();
    lines
        .map(|(i, p)| format!("{}\t{}\t{}\n", p.id, u8::from(i == of.now), p.name))
        .collect()
}

static KEPT: own::Kept<Profiles> = own::Kept::new(
    "profiles.txt",
    "# Your profiles: <number>\t<in use>\t<name>\n",
    read,
    text,
);

/// Where what is of the profile `id` waits while it is not in use.
fn part(id: u32) -> String {
    format!("profile-{id}.txt")
}

/// The parts it is of, besides those of `own::of_a_profile`.
const TICKS: &str = checklist::FILE;
const TIMERS: &str = cooldown::FILE;

/// Their names, and which is in use.
pub(crate) fn names(lang: Lang) -> (Vec<String>, usize) {
    KEPT.with(|of| {
        let name = |p: &Profile| match (&p.name, p.id) {
            (name, _) if !name.is_empty() => name.clone(),
            (_, 1) => checklist::word(lang, "@own_profile_main").to_owned(),
            (_, id) => format!("{} {id}", checklist::text(lang, "@own_profile").0),
        };
        (of.all.iter().map(name).collect(), of.now)
    })
}

/// Their numbers, and which is in use.
pub(crate) fn ids() -> (Vec<u32>, usize) {
    KEPT.with(|of| (of.all.iter().map(|p| p.id).collect(), of.now))
}

/// The number of the one in use, and whether there are others.
pub(crate) fn id() -> u32 {
    KEPT.with(|of| of.all[of.now].id)
}

pub(crate) fn several() -> bool {
    KEPT.with(|of| of.all.len() > 1)
}

/// The name the user gave the one of this number.
pub(crate) fn name(id: u32) -> String {
    KEPT.with(|of| {
        let one = of.all.iter().find(|p| p.id == id);
        one.map(|p| p.name.clone()).unwrap_or_default()
    })
}

pub(crate) fn rename(id: u32, name: &str) {
    KEPT.change(|of| {
        if let Some(p) = of.all.iter_mut().find(|p| p.id == id) {
            p.name = own::tidy(name, NAME);
        }
    });
}

/// What is of the profile in use, as it waits; None: some of it could not be
/// read this run, and none is changed.
fn waiting() -> Option<String> {
    let mut out = "# What is of a profile not in use: <part>\t<its line>\n".to_owned();
    for (name, text) in [
        (TICKS, checklist::mine_text()?),
        (TIMERS, cooldown::copy_text()?),
    ] {
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            out.push_str(&format!("{name}\t{line}\n"));
        }
    }
    out.push_str(&own::of_a_profile()?);
    Some(out)
}

/// `text`, as `waiting` has it, is of the profile in use now.
fn put(text: &str) {
    let of = |part: &str| -> String {
        (text.lines().filter_map(own::fields::<2>))
            .filter(|[of, _]| *of == part)
            .map(|[_, line]| format!("{line}\n"))
            .collect()
    };
    cooldown::restore(&of(TIMERS));
    own::profile_restored(text);
    checklist::mine_restored(&of(TICKS));
    checklist::progress_changed();
}

/// What of `id` waits; None: it could not be read.
fn waits(id: u32) -> Option<String> {
    match store::read(&part(id)) {
        Ok(bytes) => Some(super::decode(&bytes)),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Some(String::new()),
        Err(e) => {
            tracing::warn!(id, "profiles: not read: {e}");
            None
        }
    }
}

/// The profile at `to` is used from now on; whether it is.
pub(crate) fn switch(to: usize) -> bool {
    let (now, next) = KEPT.with(|of| (of.all[of.now].id, of.all.get(to).map(|p| p.id)));
    let Some(next) = next.filter(|&next| next != now) else {
        return false;
    };
    // (The day's copy of the one left has all of its day.)
    copies::day();
    let _still = copies::still();
    // (What there is, is written down before any of it is changed.)
    let (Some(mine), Some(theirs)) = (waiting(), waits(next)) else {
        return false;
    };
    if let Err(e) = store::write(&part(now), &mine) {
        tracing::warn!("profiles: not changed: {e}");
        return false;
    }
    KEPT.change(|of| of.now = to);
    photos::others();
    put(&theirs);
    tracing::info!(from = now, to = next, "profiles: another in use");
    true
}

/// A new one with nothing ticked, in use from now on; whether there is.
pub(crate) fn add(name: &str) -> bool {
    let mut at = None;
    KEPT.change(|of| {
        if of.all.len() < MOST {
            let id = (1..).find(|id| of.all.iter().all(|p| p.id != *id));
            of.all.push(Profile {
                id: id.unwrap_or(1),
                name: own::tidy(name, NAME),
            });
            at = Some(of.all.len() - 1);
        }
    });
    let Some(at) = at else {
        return false;
    };
    let id = KEPT.with(|of| of.all[at].id);
    store::remove(&part(id));
    copies::forget(id);
    let done = switch(at);
    if !done {
        KEPT.change(|of| {
            of.all.remove(at);
        });
    }
    done
}

/// The one in use goes, with what is of it (written first to a file as an
/// export is, so that it can be had back); the first of the others is used.
/// Whether it went.
pub(crate) fn drop_now() -> bool {
    let (n, at, id) = KEPT.with(|of| (of.all.len(), of.now, of.all[of.now].id));
    if n < 2 || !super::carry::write() || !switch(usize::from(at == 0)) {
        return false;
    }
    KEPT.change(|of| {
        of.all.remove(at);
        of.now -= usize::from(of.now > at);
    });
    store::remove(&part(id));
    copies::forget(id);
    photos::profile_gone(id);
    true
}

/// The one of this number goes the same way, in use or not; the one in use
/// stays so where it is another.
pub(crate) fn drop_of(id: u32) -> bool {
    let at = |id: u32| ids().0.iter().position(|i| *i == id);
    let used = self::id();
    if id == used {
        return drop_now();
    }
    // (What is of it is written to the file by way of using it.)
    if !several() || !at(id).is_some_and(switch) {
        return false;
    }
    let done = drop_now();
    if self::id() != used && !at(used).is_some_and(switch) {
        tracing::warn!(used, "profiles: the one in use before is not again");
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_come_back_as_they_were() {
        assert_eq!(read(""), Profiles::default());
        let two = Profiles {
            all: vec![
                Profile {
                    id: 1,
                    name: String::new(),
                },
                Profile {
                    id: 4,
                    name: "Od nowa".into(),
                },
            ],
            now: 1,
        };
        assert_eq!(read(&text(&two)), two);
        assert_eq!(read(text(&two).replace("0\t\n", "0\n").as_str()), two);
        // Twice the same, no number, one too many.
        let odd = "x\t1\ta\n1\t0\ta\n1\t1\tb\n2\t0\t\n3\t0\t\n4\t0\t\n5\t1\t\n6\t1\t\n";
        let of = read(odd);
        assert_eq!((of.all.len(), of.now, &of.all[0].name[..]), (MOST, 4, "a"));
    }
}
