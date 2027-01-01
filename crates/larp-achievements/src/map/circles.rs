//! The search circles (`search_circle`): a thing hidden about the world
//! shows not where it is but as a circle it is somewhere in, the same one
//! each time, until it is had or its exact place is asked for.

use super::*;
use crate::config;

/// How large they can be, in metres; 0: there are none.
pub(crate) const SIZES: std::ops::RangeInclusive<u8> = 25..=150;

/// The kinds that are looked for: what is hidden about the world, not what
/// one goes to (shops, missions, robberies, races, jumps).
const SOUGHT: [&str; 28] = [
    "cards",
    "flamingos",
    "waink",
    "underwater",
    "books",
    "playlists",
    "styles",
    "watches",
    "kenton",
    "relics",
    "ahol",
    "murals",
    "doubloons",
    "bottles",
    "lootboxes",
    "stashes",
    "pickups",
    "diving",
    "outfits",
    "parachutes",
    "eggs",
    "meteorites",
    "safes",
    "doors",
    "labs",
    "kirk",
    "scoops",
    "encounters",
];

/// So far from its circle's middle a thing is, of its radius: from, to. It
/// is never in the very middle, nor at the edge.
const ASIDE: (f32, f32) = (0.3, 0.75);

/// The places whose exact spot was asked for, until the game is closed.
static TOLD: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

fn told() -> std::sync::MutexGuard<'static, BTreeSet<usize>> {
    TOLD.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether a kind is one of those looked for.
pub(crate) fn sought(layer: usize) -> bool {
    static ALL: OnceLock<Vec<bool>> = OnceLock::new();
    ALL.get_or_init(|| {
        let layers = data().layers.iter();
        layers.map(|l| SOUGHT.contains(&l.key)).collect()
    })[layer]
}

/// The middle of the circle of radius `r` a place has.
pub(crate) fn middle(place: usize, r: f32) -> (f32, f32) {
    // (Of its key alone: with other places in the lists it is the same.)
    static ALL: OnceLock<Vec<(f32, f32)>> = OnceLock::new();
    let aside = ALL.get_or_init(|| {
        let of = |key: &str| {
            let mut h = 0xcbf2_9ce4_8422_2325u64;
            for b in key.bytes() {
                h = (h ^ u64::from(b)).wrapping_mul(0x0100_0000_01b3);
            }
            h = (h ^ h >> 32).wrapping_mul(0xd6e8_feb8_6659_fd93);
            h ^= h >> 32;
            let part = |by: u32| (h >> by & 0xffff) as f32 / 65536.0;
            let (sin, cos) = (part(0) * std::f32::consts::TAU).sin_cos();
            let far = ASIDE.0 + (ASIDE.1 - ASIDE.0) * part(16);
            (cos * far, sin * far)
        };
        data().places.iter().map(|p| of(p.key)).collect()
    });
    let (p, (dx, dy)) = (&data().places[place], aside[place]);
    (p.x + dx * r, p.y + dy * r)
}

/// Which places show as circles now.
pub(crate) struct Circles {
    r: f32,
    /// What is done, and what was told of (not looked at with no circles).
    had: Arc<Vec<Had>>,
    told: BTreeSet<usize>,
}

/// Those there are now. (What is done is asked of the checklist: not to be
/// called with the map's own state held.)
pub(crate) fn circles() -> Circles {
    let r = f32::from(config().search_circle);
    if r <= 0.0 {
        return Circles {
            r,
            had: Arc::default(),
            told: BTreeSet::new(),
        };
    }
    Circles {
        r,
        had: checklist::places_had(),
        told: told().clone(),
    }
}

impl Circles {
    /// The radius of a place's circle; None: it shows where it is.
    pub(crate) fn radius(&self, place: usize) -> Option<f32> {
        let shows = self.r > 0.0
            && sought(data().places[place].layer)
            && !self.had[place].done()
            && !self.told.contains(&place);
        shows.then_some(self.r)
    }

    /// Where a place shows: in the middle of its circle, or where it is.
    pub(crate) fn at(&self, place: usize) -> (f32, f32) {
        let p = &data().places[place];
        self.radius(place).map_or((p.x, p.y), |r| middle(place, r))
    }

    /// The same, and its height, where that is known and not kept back.
    pub(crate) fn spot(&self, place: usize) -> (f32, f32, Option<f32>) {
        let (x, y) = self.at(place);
        let z = data().places[place].z.map(|z| z as f32);
        (x, y, z.filter(|_| self.radius(place).is_none()))
    }

    /// The same for its sign on the game's own map, which is on the ground.
    pub(crate) fn on_the_ground(&self, place: usize) -> (f32, f32, Option<f32>) {
        let (x, y) = self.at(place);
        let vague = self.radius(place).is_some();
        (x, y, super::ground_at(place).filter(|_| !vague))
    }

    /// Whether there are any at all.
    pub(crate) fn any(&self) -> bool {
        self.r > 0.0
    }
}

/// The radius of the circle `place` shows as; None: it shows where it is.
pub(crate) fn vague(place: usize) -> Option<f32> {
    if config().search_circle == 0 || !sought(data().places[place].layer) {
        return None;
    }
    circles().radius(place)
}

/// Where `place` shows.
pub(crate) fn shown_at(place: usize) -> (f32, f32) {
    vague(place).map_or_else(
        || (data().places[place].x, data().places[place].y),
        |r| middle(place, r),
    )
}

/// Shows where `place` is; false: it was no circle.
pub(crate) fn reveal(place: usize) -> bool {
    if vague(place).is_none() {
        return false;
    }
    told().insert(place);
    changed();
    true
}

/// The circles are others (or none) from now on: what is made of where the
/// places show is made anew.
pub(crate) fn changed() {
    checklist::progress_changed();
    order_anew();
    guide::moved();
}

#[cfg(test)]
pub(crate) fn untold_for_tests() {
    told().clear();
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_sought_is_in_its_circle_and_not_in_the_middle() {
        let d = data();
        for key in SOUGHT {
            assert!(d.layers.iter().any(|l| l.key == key), "{key}");
        }
        // None of them is a step, by a name of its own in the checklist.
        for (i, p) in d.places.iter().enumerate() {
            if !sought(p.layer) {
                continue;
            }
            assert!(p.step.is_empty() && !games_own(p.layer), "{}", p.key);
            for r in [25.0, 50.0, 150.0] {
                let (x, y) = middle(i, r);
                let far = (p.x - x).hypot(p.y - y) / r;
                assert!((0.29..0.76).contains(&far), "{} {far}", p.key);
                assert_eq!((x, y), middle(i, r));
            }
        }
        // They are to all sides of it.
        let of = |i: usize| (middle(i, 100.0).0 - d.places[i].x) > 0.0;
        let all: Vec<usize> = (0..d.places.len()).collect();
        let east = all.iter().filter(|&&i| of(i)).count();
        assert!((0.45..0.55).contains(&(east as f32 / all.len() as f32)));
    }
}
