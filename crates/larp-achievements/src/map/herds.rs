//! Where animals are met, spot by spot: the points of the map's own switch,
//! beside the heat maps of the same animals. They are not things to be had:
//! nothing here is ticked, counted, or part of any percentage.

use super::{EDGE, View, data, pin_radius, region};
use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};

/// "LSPT", how many animals; for each its key (how long, and it) and how
/// many spots; then all their spots in that order: x and y in halves of a
/// metre from the map's north-western corner.
static FILE: &[u8] = include_bytes!("herds.bin");

/// The signs, one for each sort of animal.
static SIGNS: [&[u8]; 7] = [
    include_bytes!("herds/hunting.png"),
    include_bytes!("herds/mammals.png"),
    include_bytes!("herds/birds.png"),
    include_bytes!("herds/reptiles.png"),
    include_bytes!("herds/fish.png"),
    include_bytes!("herds/pets.png"),
    include_bytes!("herds/other.png"),
];

/// "LSAS", how many animals have a sign of their own; for each its key (how
/// long, and it) and its picture (how long, and it), as the other signs are.
static OWN: &[u8] = include_bytes!("herds/animals.bin");

/// The animals' own signs.
fn own() -> &'static [(&'static str, &'static [u8])] {
    static ALL: OnceLock<Vec<(&'static str, &'static [u8])>> = OnceLock::new();
    ALL.get_or_init(|| {
        let word = |at: usize| {
            let b = OWN.get(at..at + 4)?;
            Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
        };
        let mut at = 8;
        let mut next = || {
            let long = usize::from(*OWN.get(at)?);
            let key = std::str::from_utf8(OWN.get(at + 1..at + 1 + long)?).ok()?;
            let from = at + 5 + long;
            let picture = OWN.get(from..from + word(from - 4)?)?;
            at = from + picture.len();
            Some((key, picture))
        };
        (0..word(4).unwrap_or(0)).map_while(|_| next()).collect()
    })
}

/// The picture of a sign that is not in the map's own file: of a sort of
/// animal, and after those the animals' own.
pub(crate) fn sign(i: usize) -> &'static [u8] {
    if let Some(sort) = SIGNS.get(i) {
        return sort;
    }
    own().get(i - SIGNS.len()).map_or(&[], |o| o.1)
}

/// The animals with signs of their own, and which signs those are.
#[cfg(test)]
pub(crate) fn own_for_tests() -> Vec<(usize, usize)> {
    let at = |key: &str| data().species.iter().position(|s| s.key == key);
    (own().iter().enumerate())
        .map(|(i, o)| (at(o.0).unwrap(), SIGNS.len() + i))
        .collect()
}

/// How seldom an animal is met.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Seldom {
    Not,
    /// Another colour than its kind has, at a few spots.
    Rare,
    /// There is one of it: legendary, mutated or known by name.
    Unique,
}

pub(crate) fn seldom(species: usize) -> Seldom {
    let key = data().species.get(species).map_or("", |s| s.key);
    let is = |part: &str| key.contains(part);
    if is("_legendary") || is("_mutated") || is("_poi_") {
        Seldom::Unique
    } else if is("_rare_") {
        Seldom::Rare
    } else {
        Seldom::Not
    }
}

/// Which of the signs an animal has: its own, or that of its sort: by what
/// it is, and else by its kind.
fn sign_of(species: usize) -> usize {
    static OF: OnceLock<Vec<usize>> = OnceLock::new();
    let of = OF.get_or_init(|| {
        let d = data();
        let kind = |i: usize| {
            let kind = d.kinds.iter().find(|k| k.species.contains(&i));
            kind.map_or("", |k| k.key)
        };
        (0..d.species.len())
            .map(|i| {
                let key = d.species[i].key;
                let own = own().iter().position(|o| o.0 == key);
                own.map_or_else(|| sort(key, kind(i)), |at| SIGNS.len() + at)
            })
            .collect()
    });
    of.get(species).copied().unwrap_or(0)
}

fn sort(key: &str, kind: &str) -> usize {
    const REPTILES: [&str; 11] = [
        "alligator",
        "caiman",
        "crocodile",
        "turtle",
        "tortoise",
        "snake",
        "iguana",
        "monitor",
        "toad",
        "frog",
        "snakes",
    ];
    const BIRDS: [&str; 6] = ["duck", "goose", "turkey", "chicken", "swan", "peafowl"];
    let what = key.trim_start_matches("a.").split('_').next().unwrap_or("");
    if REPTILES.contains(&what) {
        3
    } else if BIRDS.contains(&what) {
        2
    } else {
        match kind {
            "w.hunting" | "w.unique" => 0,
            "w.mammals" => 1,
            "w.birds" => 2,
            "w.reptiles_amphibians" => 3,
            "w.fishing" | "w.aquatic" => 4,
            "w.cats_dogs" => 5,
            _ => 6,
        }
    }
}

/// The spots of each of the map's species (none: it has no points).
fn spots() -> &'static [&'static [u8]] {
    static ALL: OnceLock<Vec<&'static [u8]>> = OnceLock::new();
    ALL.get_or_init(|| {
        let read = || -> Option<HashMap<&'static str, &'static [u8]>> {
            let word = |at: usize| {
                let b = FILE.get(at..at + 4)?;
                Some(u32::from_le_bytes(b.try_into().ok()?) as usize)
            };
            let (n, mut at) = (word(4)?, 8);
            let mut heads = Vec::with_capacity(n);
            for _ in 0..n {
                let long = usize::from(*FILE.get(at)?);
                let key = std::str::from_utf8(FILE.get(at + 1..at + 1 + long)?).ok()?;
                heads.push((key, word(at + 1 + long)?));
                at += 5 + long;
            }
            let mut of = HashMap::new();
            for (key, many) in heads {
                of.insert(key, FILE.get(at..at + many * 4)?);
                at += many * 4;
            }
            Some(of)
        };
        let of = read().unwrap_or_default();
        let species = data().species.iter();
        species
            .map(|s| of.get(s.key).copied().unwrap_or(&[]))
            .collect()
    })
}

/// How many spots the map has of a species.
pub(crate) fn many(species: usize) -> usize {
    spots().get(species).map_or(0, |s| s.len() / 4)
}

/// Where an animal of a species may be met.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Spot {
    pub(crate) species: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
}

fn of(species: usize) -> impl Iterator<Item = Spot> {
    let all = spots().get(species).copied().unwrap_or(&[]);
    all.as_chunks::<4>()
        .0
        .iter()
        .map(move |&[a, b, c, d]| Spot {
            species,
            x: f32::from(u16::from_le_bytes([a, b])) / 2.0 - EDGE,
            y: EDGE - f32::from(u16::from_le_bytes([c, d])) / 2.0,
        })
}

/// Those of `species` in the regions chosen (none: everywhere).
type Kept = Option<(Vec<usize>, BTreeSet<usize>, Arc<Vec<Spot>>)>;

/// All the spots of these species, kept until others are asked for.
pub(crate) fn shown(species: Vec<usize>, regions: &BTreeSet<usize>) -> Arc<Vec<Spot>> {
    static KEPT: Mutex<Kept> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((s, r, all)) = &*kept
        && *s == species
        && r == regions
    {
        return all.clone();
    }
    // (Asked once for each piece of ground, as the heat maps are.)
    let mut had: HashMap<(i32, i32), bool> = HashMap::new();
    let mut here = |s: &Spot| {
        let cell = ((s.x / 32.0).floor(), (s.y / 32.0).floor());
        regions.is_empty()
            || *had
                .entry((cell.0 as i32, cell.1 as i32))
                .or_insert_with(|| {
                    region::shows_at(regions, cell.0 * 32.0 + 16.0, cell.1 * 32.0 + 16.0)
                })
    };
    let all = species.iter().flat_map(|&i| of(i)).filter(|s| here(s));
    let all = Arc::new(all.collect::<Vec<_>>());
    *kept = Some((species, regions.clone(), all.clone()));
    all
}

/// Spots as they show: one, or as many as would cover one another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Herd {
    /// The one that shows: of what most of them are.
    pub(crate) spot: Spot,
    pub(crate) count: u32,
}

impl Herd {
    /// Its sign, after those of the map's own file.
    pub(crate) fn sign(&self) -> usize {
        sign_of(self.spot.species)
    }

    /// How seldom it is met.
    pub(crate) fn seldom(&self) -> Seldom {
        seldom(self.spot.species)
    }
}

/// How far apart they are at least, in pins.
const APART: f32 = 2.3;

/// The spots about the middle of `v`, `size` units wide and high. Which ones
/// are together does not depend on where the map is, and there are never more
/// of them than fit side by side, however many there are.
pub(crate) fn herds(all: &[Spot], v: View, size: (f32, f32)) -> Vec<Herd> {
    if all.is_empty() {
        return Vec::new();
    }
    let cell = pin_radius(v.m) * APART * v.m;
    let first = |mid: f32, wide: f32| ((mid - wide * v.m / 2.0) / cell).floor() - 3.0;
    let (x0, y0) = (first(v.x, size.0), first(v.y, size.1));
    let n = |wide: f32| (wide * v.m / cell).ceil() as usize + 7;
    let (nx, ny) = (n(size.0), n(size.1));
    // Of each cell: how many, where in all, the one most are of and how many
    // those are, and the same of the one counted now (all of a species are
    // one after another in `all`).
    #[derive(Clone, Copy)]
    struct Cell {
        count: u32,
        at: (f32, f32),
        most: (usize, u32),
        now: (usize, u32),
    }
    let none = Cell {
        count: 0,
        at: (0.0, 0.0),
        most: (0, 0),
        now: (0, 0),
    };
    let mut cells = vec![none; nx * ny];
    for s in all {
        let (cx, cy) = (s.x / cell - x0, s.y / cell - y0);
        if cx < 0.0 || cy < 0.0 || cx >= nx as f32 || cy >= ny as f32 {
            continue;
        }
        let c = &mut cells[cy as usize * nx + cx as usize];
        c.count += 1;
        c.at = (c.at.0 + s.x, c.at.1 + s.y);
        if c.now.0 != s.species {
            c.now = (s.species, 0);
        }
        c.now.1 += 1;
        if c.now.1 > c.most.1 {
            c.most = c.now;
        }
    }
    // Those in cells side by side may still be close: the bigger takes the
    // smaller in and stays where it was, so that none covers another.
    let middle = |c: &Cell| (c.at.0 / c.count as f32, c.at.1 / c.count as f32);
    let mut order: Vec<usize> = (0..cells.len()).filter(|&i| cells[i].count > 0).collect();
    order.sort_by_key(|&i| std::cmp::Reverse(cells[i].count));
    let mut made: Vec<Herd> = Vec::with_capacity(order.len());
    let mut kept = vec![usize::MAX; cells.len()];
    for i in order {
        let (x, y) = middle(&cells[i]);
        let (cx, cy) = (i % nx, i / nx);
        let beside = (cy.saturating_sub(1)..(cy + 2).min(ny))
            .flat_map(|y| (cx.saturating_sub(1)..(cx + 2).min(nx)).map(move |x| y * nx + x));
        let close = beside
            .filter_map(|j| made.get(kept[j]).map(|h| (kept[j], h)))
            .map(|(at, h)| (at, (h.spot.x - x).hypot(h.spot.y - y)))
            .filter(|&(_, far)| far < cell)
            .min_by(|a, b| a.1.total_cmp(&b.1));
        if let Some((at, _)) = close {
            made[at].count += cells[i].count;
            continue;
        }
        kept[i] = made.len();
        made.push(Herd {
            spot: Spot {
                species: cells[i].most.0,
                x,
                y,
            },
            count: cells[i].count,
        });
    }
    made
}

/// The nearest to `(x, y)` units from the middle, no more than `reach` from
/// it.
pub(super) fn nearest(
    all: &[Spot],
    v: View,
    size: (f32, f32),
    (x, y): (f32, f32),
    reach: f32,
) -> Option<Herd> {
    let far = |h: &Herd| ((h.spot.x - v.x) / v.m - x).hypot((v.y - h.spot.y) / v.m - y);
    (herds(all, v, size).into_iter())
        .map(|h| (h, far(&h)))
        .filter(|h| h.1 <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|h| h.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_animals_spots_are_on_the_map() {
        let d = data();
        let animals = || (0..d.species.len()).filter(|&i| d.species[i].what == "animals");
        let all: usize = animals().map(many).sum();
        let kept: usize = spots().iter().map(|s| s.len() / 4).sum();
        assert_eq!(all, kept, "only animals have them");
        println!(
            "{all} spots of {} animals",
            animals().filter(|&i| many(i) > 0).count()
        );
        assert!(all > 100_000, "{all}");
        for i in animals() {
            assert!(many(i) <= d.species[i].n as usize, "{}", d.species[i].key);
            assert_eq!(many(i) > 0, d.species[i].n > 0, "{}", d.species[i].key);
            assert!(of(i).all(|s| s.x.abs() < EDGE && s.y.abs() < EDGE));
        }
        assert!(own().iter().all(|o| d.species.iter().any(|s| s.key == o.0)));
        for i in 0..SIGNS.len() + own().len() {
            let p = crate::paint::read_picture(sign(i)).unwrap();
            assert_eq!((p.w, p.h), (96, 96));
        }
    }

    #[test]
    fn the_one_most_are_of_shows() {
        let spot = |species, x| Spot { species, x, y: 0.0 };
        // Three of one, two each of others after it, and a last one alone.
        let of = [7, 7, 7, 8, 8, 9, 9, 10];
        let all: Vec<Spot> = (of.iter().enumerate())
            .map(|(i, &s)| spot(s, 5.0 + i as f32))
            .collect();
        let v = View {
            x: 0.0,
            y: 0.0,
            m: 20.0,
        };
        let got = herds(&all, v, (400.0, 400.0));
        assert_eq!(got.len(), 1);
        assert_eq!((got[0].spot.species, got[0].count), (7, 8));
    }

    #[test]
    fn seldom_ones_are_told_apart() {
        let of = |key: &str| seldom(data().species.iter().position(|s| s.key == key).unwrap());
        assert_eq!(of("a.deer_whitetailed"), Seldom::Not);
        assert_eq!(of("a.alligator_rare_albino"), Seldom::Rare);
        assert_eq!(of("a.deer_legendary"), Seldom::Unique);
        assert_eq!(of("a.crab_mutated"), Seldom::Unique);
        // Each animal with points has a sign of its own.
        let d = data();
        let with = (0..d.species.len()).filter(|&i| many(i) > 0);
        assert!(with.clone().all(|i| sign_of(i) >= SIGNS.len()));
        assert_eq!(with.count(), own().len());
    }

    #[test]
    fn close_ones_are_one_and_none_is_lost() {
        let species: Vec<usize> = (0..data().species.len()).filter(|&i| many(i) > 0).collect();
        let all = shown(species, &BTreeSet::new());
        let whole = |m: f32| {
            let v = View { m, ..View::ALL };
            herds(&all, v, (EDGE * 2.2 / m, EDGE * 2.2 / m))
        };
        for m in [28.0, 8.0] {
            let got = whole(m);
            assert_eq!(
                got.iter().map(|h| h.count as usize).sum::<usize>(),
                all.len()
            );
            // None covers another.
            let apart = pin_radius(m) * APART * m * 0.999;
            for (i, a) in got.iter().enumerate() {
                let near = |b: &Herd| (a.spot.x - b.spot.x).hypot(a.spot.y - b.spot.y) < apart;
                assert!(!got[i + 1..].iter().any(near), "{a:?}");
            }
        }
        assert!(whole(28.0).len() < whole(8.0).len());
        // However many there are, no more show than fit.
        let page = herds(&all, View::ALL, (1_400.0, 1_000.0));
        assert!(page.len() < 2_000, "{}", page.len());
        // Moved a little, the same ones are together.
        let size = (1_400.0, 1_000.0);
        let moved = View {
            x: View::ALL.x + 300.0,
            ..View::ALL
        };
        let (a, b) = (herds(&all, View::ALL, size), herds(&all, moved, size));
        let inner = |h: &&Herd| {
            (h.spot.x - moved.x).abs() < 5_000.0 && (h.spot.y - moved.y).abs() < 5_000.0
        };
        assert!(a.iter().filter(inner).all(|h| b.contains(h)));
        // In a region only its own.
        let some = shown(vec![all[0].species], &[0].into());
        assert!(some.len() < many(all[0].species));
    }
}
