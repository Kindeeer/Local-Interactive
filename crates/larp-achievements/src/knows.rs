//! Encounters that will not come again and the gyms' memberships: the game
//! knows of both, whether the mod was there or not, and their places tick
//! themselves by it. What it does not say means nothing: no tick is taken
//! off for that.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};

use super::checklist::{self, Source};
use super::{config, map};

/// An encounter as the game's table has it: its name and, where it has more
/// than one, which of them (`kind` 1: of its scenes, 2: of its places).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Over {
    pub which: u32,
    pub kind: u8,
    pub nth: i8,
}

/// How a place is known to be done, beside its own statistics (`p.knows`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Knows {
    /// This encounter is over (`eo=<name>`, any of it, or
    /// `eo=<name>:<kind>:<nth>`).
    Over(u32, Option<(u8, i8)>),
    /// Two of its parts are over, and not only one: which of them the place
    /// is, is not known (`eo=<name>:<kind>:<nth>+<nth>`).
    Both(u32, u8, [i8; 2]),
    /// The game may call it this, by its key: it is known only once its
    /// table has it.
    Named(u32),
    /// This is carried (`mb=<name>`).
    Carried(u32),
}

impl Knows {
    pub(crate) fn parse(f: &str) -> Option<Knows> {
        let name = |s: &str| u32::from_str_radix(s, 16).ok();
        if let Some(s) = f.strip_prefix("mb=") {
            return name(s).map(Knows::Carried);
        }
        let mut s = f.strip_prefix("eo=")?.split(':');
        let which = name(s.next()?)?;
        let (kind, nth) = (s.next(), s.next());
        if let Some((a, b)) = nth.and_then(|s| s.split_once('+')) {
            let both = [a.parse().ok()?, b.parse().ok()?];
            return Some(Knows::Both(which, kind?.parse().ok()?, both));
        }
        let one = match (kind, nth) {
            (Some(kind), Some(nth)) => Some((kind.parse().ok()?, nth.parse().ok()?)),
            _ => None,
        };
        Some(Knows::Over(which, one))
    }

    /// The encounter `key` as the game may call it (`encounter_<name>`, some
    /// at more than one place: `_a`...).
    pub(crate) fn by_name(key: &str) -> Option<Knows> {
        let name = key.strip_prefix("encounter_")?.get(..8)?;
        let rest = &key["encounter_".len() + 8..];
        let hash = name.bytes().all(|b| b.is_ascii_hexdigit());
        (hash && (rest.is_empty() || rest.starts_with('_')))
            .then(|| u32::from_str_radix(name, 16).ok().map(Knows::Named))?
    }

    /// Whether it is among those that are over.
    fn among(self, all: &[Over]) -> bool {
        match self {
            Knows::Both(which, kind, both) => both
                .iter()
                .all(|&nth| all.contains(&Over { which, kind, nth })),
            _ => all.iter().any(|over| self.is(over)),
        }
    }

    fn is(self, over: &Over) -> bool {
        match self {
            Knows::Over(which, one) => {
                which == over.which && one.is_none_or(|one| one == (over.kind, over.nth))
            }
            // (Some have it the other way around.)
            Knows::Named(it) => it == over.which || it.swap_bytes() == over.which,
            Knows::Both(..) | Knows::Carried(_) => false,
        }
    }
}

/// The game can be asked for the one and for the other.
static CAN: [AtomicBool; 2] = [const { AtomicBool::new(false) }; 2];

/// Whether the game can be asked for the encounters, and for what is carried.
pub fn knows(encounters: bool, carried: bool) {
    let mut other = false;
    for (can, now) in CAN.iter().zip([encounters, carried]) {
        other |= can.swap(now, Ordering::AcqRel) != now;
    }
    if other {
        checklist::progress_changed();
    }
}

/// Whether `place` ticks itself by this.
pub(crate) fn itself(place: &map::Place) -> bool {
    let can = match place.knows {
        Some(Knows::Over(..) | Knows::Both(..)) => &CAN[0],
        Some(Knows::Carried(_)) => &CAN[1],
        Some(Knows::Named(_)) | None => return false,
    };
    can.load(Ordering::Acquire) && config().checklist != Source::Hand
}

/// The memberships there are, as the game has them.
pub fn memberships() -> &'static [u32] {
    static ALL: OnceLock<Vec<u32>> = OnceLock::new();
    ALL.get_or_init(|| {
        let of = |p: &map::Place| match p.knows {
            Some(Knows::Carried(it)) => Some(it),
            _ => None,
        };
        map::data().places.iter().filter_map(of).collect()
    })
}

/// The encounters that will not come again, all there are.
pub fn encounters_over(all: &[Over]) {
    static SEEN: Mutex<Thrice> = Mutex::new(Thrice::new());
    tick(&SEEN, |k| k.among(all));
}

/// Which of the memberships somebody has.
pub fn carried(all: &[u32]) {
    static SEEN: Mutex<Thrice> = Mutex::new(Thrice::new());
    tick(
        &SEEN,
        |k| matches!(k, Knows::Carried(it) if all.contains(&it)),
    );
}

fn tick(seen: &Mutex<Thrice>, is: impl Fn(Knows) -> bool) {
    if config().checklist == Source::Hand {
        return;
    }
    let places = map::data().places.iter().enumerate();
    // (What is at many places is ticked at its first.)
    let now = places.filter(|(i, p)| p.same == *i && p.knows.is_some_and(&is));
    let now: HashSet<usize> = now.map(|(i, _)| i).collect();
    let had = checklist::places_had();
    let new = (seen.lock().unwrap_or_else(PoisonError::into_inner)).step(now, |i| had[i].done());
    if !new.is_empty() {
        tracing::info!(places = new.len(), "the game knows of them: ticked");
        checklist::places_told(&new);
    }
}

/// The places last told of, each with in how many tellings up to that;
/// `u8::MAX` once it was ticked: a tick taken back by hand stays so. (While a
/// save is loaded, what is told may be another's: not after the first.)
pub(crate) struct Thrice(Option<HashMap<usize, u8>>);

impl Thrice {
    pub(crate) const fn new() -> Self {
        Self(None)
    }

    /// The places to tick, with those told of `now`, of those not `done`.
    pub(crate) fn step(&mut self, now: HashSet<usize>, done: impl Fn(usize) -> bool) -> Vec<usize> {
        const TIMES: u8 = 3;
        const TICKED: u8 = u8::MAX;
        let seen = self.0.get_or_insert_default();
        seen.retain(|i, n| *n == TICKED || now.contains(i));
        let mut out = Vec::new();
        for i in now {
            let n = seen.entry(i).or_default();
            if *n == TICKED || done(i) {
                *n = TICKED;
                continue;
            }
            *n += 1;
            if *n >= TIMES {
                *n = TICKED;
                out.push(i);
            }
        }
        out.sort_unstable();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_place_says_how_it_is_known() {
        let is = |f: &str| Knows::parse(f);
        assert_eq!(is("mb=c1ac4488"), Some(Knows::Carried(0xc1ac_4488)));
        assert_eq!(is("eo=d9d7f78e"), Some(Knows::Over(0xd9d7_f78e, None)));
        let one = Knows::Over(0x8cb9_46ac, Some((2, 4)));
        assert_eq!(is("eo=8cb946ac:2:4"), Some(one));
        assert_eq!((is("cd=i2"), is("eo="), is("eo=1:2:x")), (None, None, None));
        let over = |which, kind, nth| Over { which, kind, nth };
        assert!(one.is(&over(0x8cb9_46ac, 2, 4)));
        assert!(!one.is(&over(0x8cb9_46ac, 2, 3)) && !one.is(&over(1, 2, 4)));
        assert!(Knows::Over(7, None).is(&over(7, 0, -1)));
        let both = is("eo=df844fc3:1:0+1").unwrap();
        assert_eq!(both, Knows::Both(0xdf84_4fc3, 1, [0, 1]));
        let (a, b) = (over(0xdf84_4fc3, 1, 0), over(0xdf84_4fc3, 1, 1));
        assert!(both.among(&[b, a]) && !both.among(&[a]) && !both.among(&[b]));
        assert!(!both.among(&[a, over(0xdf84_4fc3, 2, 1)]));
        assert!(!Knows::Carried(7).is(&over(7, 0, 0)));
        let named = |key: &str| Knows::by_name(key);
        let it = Some(Knows::Named(0xcaf5_431c));
        assert_eq!(
            (named("encounter_caf5431c"), named("encounter_caf5431c_b")),
            (it, it)
        );
        assert!(
            it.is_some_and(|k| k.is(&over(0xcaf5_431c, 1, 0)) && k.is(&over(0x1c43_f5ca, 2, 3)))
        );
        for key in [
            "encounter_n003",
            "encounter_xas7ay0p",
            "encounter_caf5431c1",
            "egg_caf5431c",
        ] {
            assert_eq!(named(key), None, "{key}");
        }
    }

    #[test]
    fn a_thing_at_many_places_is_known_at_each() {
        let d = map::data();
        let of = |key: &str| {
            let sub = d.places[map::place_of(key).unwrap()].sub;
            let all = d.places.iter().filter(move |p| p.sub == sub);
            all.map(|p| p.knows).collect::<Vec<_>>()
        };
        let gang = of("encounter_748303d6");
        assert_eq!(gang, vec![Some(Knows::Over(0xc9bd_000b, None)); 22]);
        // Of the game's police raids the one the group's text is of.
        let raid = of("encounter_412b12e4");
        assert_eq!(raid, vec![Some(Knows::Over(0xe412_2b41, None)); 6]);
        let car = of("encounter_33f1e1c7");
        assert_eq!(car, vec![Some(Knows::Over(0x5dd5_2079, None)); 7]);
        // The gyms one can be a member of.
        assert_eq!(memberships().len(), 8);
    }

    #[test]
    fn they_are_told_of_three_times() {
        let none = |_: usize| false;
        let of = |all: &[usize]| all.iter().copied().collect::<HashSet<_>>();
        let mut t = Thrice::new();
        assert!(t.step(of(&[4, 9]), none).is_empty());
        assert!(t.step(of(&[4, 9]), none).is_empty());
        // One telling without the second: it begins anew.
        assert_eq!(t.step(of(&[4]), none), [4]);
        assert!(t.step(of(&[4, 9]), none).is_empty());
        assert!(t.step(of(&[4, 9]), none).is_empty());
        assert_eq!(t.step(of(&[4, 9]), none), [9]);
        // Ticked once; what is ticked already is not told of, nor later.
        assert!((0..9).all(|_| t.step(of(&[4, 9]), none).is_empty()));
        let mut t = Thrice::new();
        assert!((0..9).all(|_| t.step(of(&[4]), |_| true).is_empty()));
        assert!((0..9).all(|_| t.step(of(&[4]), none).is_empty()));
    }
}
