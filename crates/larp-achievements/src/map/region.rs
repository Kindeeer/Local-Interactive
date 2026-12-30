//! The larger regions of Leonida: what shows on the maps can be only what is
//! in some of them, and each tells how much of it is found.
//!
//! A region is the districts named here. A place is of the region of the
//! district it is in; about as near to one of another region it shows in
//! that one too, and is still counted in its own only, so that all of them
//! together make the whole.

use std::collections::BTreeSet;

use super::*;

/// Each by the district it is called after, and what else is of it.
const REGIONS: [(&str, &[&str]); 29] = [
    (
        "Ambrosia",
        &["Ambrosia", "Frogswater", "North Kelly County"],
    ),
    ("Balsero", &["Balsero", "VCIA"]),
    ("Belville", &["Belville", "South Leonard County"]),
    (
        "Bobcat Key",
        &["Bobcat Key", "Big Pine", "North Mariana County"],
    ),
    ("Capri", &["Capri", "Belpoint"]),
    ("Crosstown", &["Crosstown", "Bayside"]),
    ("Downtown", &["Downtown", "Vice-Dale County"]),
    (
        "Emerald Springs",
        &["Emerald Springs", "Buckskin Swamp", "West Vice-Dale County"],
    ),
    (
        "Grassrivers",
        &[
            "Grassrivers",
            "Pelican Valley",
            "Watson Bay",
            "Leonida Bay",
            "Mariana County",
        ],
    ),
    (
        "Grayson",
        &[
            "Grayson",
            "South West Lummox County",
            "Manifest Canyon",
            "Manifest Reservoir",
        ],
    ),
    ("Hamlet", &["Hamlet", "South Vice-Dale County", "Bluegrass"]),
    ("Kelly County", &["Kelly County", "Gellhorn"]),
    ("Key Lento", &["Key Lento", "Artist Village"]),
    ("La Perle", &["La Perle", "Decor District", "Stockyard"]),
    (
        "Leonard County",
        &[
            "Leonard County",
            "Lake Leonida",
            "North Leonard County",
            "Waning Sands",
            "Little Hardin Island",
        ],
    ),
    ("Little Cuba", &["Little Cuba", "Salton"]),
    (
        "Lummox County",
        &[
            "Lummox County",
            "Bonanza",
            "Featherstone Islands",
            "Saint Attaway Islands",
            "Hyde Island",
            "Frampton Islands",
        ],
    ),
    (
        "Millport",
        &["Millport", "East Lummox County", "Lake Tallaloko"],
    ),
    (
        "Mount Kalaga National Park",
        &["Mount Kalaga National Park", "Kalaga Reservoir", "Moreau"],
    ),
    (
        "Ocean Beach",
        &["Ocean Beach", "Starfish Island", "Waxman Island"],
    ),
    (
        "Port Vice City",
        &[
            "Port Vice City",
            "Gloriana Key",
            "Catalan Key",
            "Dalton Island",
        ],
    ),
    ("Rockridge", &["Rockridge"]),
    ("Rusty Town", &["Rusty Town", "South Kelly County"]),
    ("Shoeless Keys", &["Shoeless Keys"]),
    (
        "Southside",
        &["Southside", "Peacock Bay", "Peacock Estates", "Corsair Key"],
    ),
    (
        "Southwind",
        &[
            "Southwind",
            "Mile Zero Air Station",
            "Permit Keys",
            "Riquezas Keys",
            "Maroon Key",
            "Abismo Key",
        ],
    ),
    (
        "Tequesta",
        &[
            "Tequesta",
            "Tequesta Retreat",
            "Elwood Lewis Village",
            "Abajo Village",
        ],
    ),
    (
        "Vice Beach",
        &[
            "Vice Beach",
            "Rialto Islands",
            "Washington Beach",
            "Leaf Links",
        ],
    ),
    (
        "Wild Hog Point",
        &[
            "Wild Hog Point",
            "Crude Islands",
            "Sandbars",
            "Draper Island",
            "Gulf of Leonida",
            "Zephyr Islands",
        ],
    ),
];

/// Another region is as near as this many times the nearest one: a place is
/// at the border of both.
const BORDER: f32 = 1.2;

pub(crate) fn count() -> usize {
    REGIONS.len()
}

/// What it is called, in every language as on the game's map.
pub(crate) fn name(region: usize) -> &'static str {
    REGIONS[region].0
}

/// What a kept choice names it by.
pub(super) fn of_name(name: &str) -> Option<usize> {
    REGIONS.iter().position(|r| r.0 == name)
}

/// The region a point is in, and another it is at the border of.
fn at(x: f32, y: f32) -> (usize, Option<usize>) {
    static OF: OnceLock<Vec<Option<usize>>> = OnceLock::new();
    let districts = &data().districts;
    let of = OF.get_or_init(|| {
        let of = |d: &District| REGIONS.iter().position(|r| r.1.contains(&d.title));
        districts.iter().map(of).collect()
    });
    let mut far = [f32::MAX; REGIONS.len()];
    for (d, r) in districts.iter().zip(of).filter(|d| d.0.z > 0) {
        if let Some(r) = *r {
            far[r] = far[r].min(reach(d, x, y));
        }
    }
    let nearest = |not: Option<usize>| {
        let all = (0..far.len()).filter(|&r| Some(r) != not);
        all.min_by(|&a, &b| far[a].total_cmp(&far[b])).unwrap_or(0)
    };
    let own = nearest(None);
    let other = nearest(Some(own));
    (own, (far[other] <= far[own] * BORDER).then_some(other))
}

/// The same of each place.
fn places() -> &'static [(usize, Option<usize>)] {
    static ALL: OnceLock<Vec<(usize, Option<usize>)>> = OnceLock::new();
    ALL.get_or_init(|| data().places.iter().map(|p| at(p.x, p.y)).collect())
}

/// The one region a place is counted in.
pub(crate) fn own(place: usize) -> usize {
    places()[place].0
}

fn has(on: &BTreeSet<usize>, (own, other): (usize, Option<usize>)) -> bool {
    on.is_empty() || on.contains(&own) || other.is_some_and(|r| on.contains(&r))
}

/// Whether a place shows with these regions chosen; none is all of them.
pub(crate) fn shows(on: &BTreeSet<usize>, place: usize) -> bool {
    on.is_empty() || has(on, places()[place])
}

/// The same of any point.
pub(super) fn shows_at(on: &BTreeSet<usize>, x: f32, y: f32) -> bool {
    on.is_empty() || has(on, at(x, y))
}

/// How many of a layer's things are had and how many there are, of those
/// counted in these regions (in all of them, where none is chosen).
pub(crate) fn of_layer(on: &BTreeSet<usize>, layer: usize) -> (usize, usize) {
    let had = checklist::places_had();
    (data().layers[layer].places.clone())
        .filter(|&p| is_first(p) && (on.is_empty() || on.contains(&own(p))))
        .fold((0, 0), |(done, n), p| {
            (done + usize::from(had[p].done()), n + 1)
        })
}

/// How many things of all that can be ticked are had in each region, and how
/// many there are.
pub(crate) fn tally() -> Vec<(usize, usize)> {
    let had = checklist::places_had();
    let mut all = vec![(0, 0); REGIONS.len()];
    let ticked = data().layers.iter().filter(|l| l.ticks);
    for p in ticked
        .flat_map(|l| l.places.clone())
        .filter(|&p| is_first(p))
    {
        let of = &mut all[own(p)];
        of.0 += usize::from(had[p].done());
        of.1 += 1;
    }
    all
}

/// So much of it is had, of a hundred: all of it only once nothing is left.
pub(crate) fn percent((done, n): (usize, usize)) -> usize {
    (done * 100).checked_div(n).unwrap_or(0)
}

/// What is chosen, in a few words.
pub(crate) fn told(on: &BTreeSet<usize>, lang: Lang) -> String {
    match on.first() {
        None => checklist::word(lang, "@whole_leonida").to_owned(),
        Some(&one) if on.len() == 1 => name(one).to_owned(),
        Some(&one) => format!("{} +{}", name(one), on.len() - 1),
    }
}

/// The map that shows all of these regions: what is in them of `layers`, or
/// of any where that is nothing.
pub(super) fn view_of(
    on: &BTreeSet<usize>,
    layers: &BTreeSet<usize>,
    size: (f32, f32),
) -> Option<View> {
    let of = |all: bool| {
        (data().places.iter().enumerate())
            .filter(move |(i, p)| on.contains(&own(*i)) && (all || layers.contains(&p.layer)))
            .map(|(_, p)| (p.x, p.y))
    };
    seen_all(of(false), size).or_else(|| seen_all(of(true), size))
}

/// The rows of the tab's list about them: the heading, and unfolded all of
/// Leonida and each region.
pub(super) fn rows(on: &BTreeSet<usize>, open: bool, lang: Lang) -> Vec<Row> {
    let now = told(on, lang);
    let mut out = vec![Row::Regions { now, open }];
    if open {
        out.push(Row::Everywhere(on.is_empty()));
        let each = tally().into_iter().enumerate();
        out.extend(each.map(|(region, found)| Row::Region {
            region,
            on: on.contains(&region),
            found,
        }));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_district_is_of_one_region() {
        for d in data().districts.iter().filter(|d| d.z > 0) {
            let of = REGIONS.iter().filter(|r| r.1.contains(&d.title));
            assert_eq!(of.count(), 1, "{}", d.title);
        }
        for (name, districts) in REGIONS {
            assert!(districts.contains(&name));
            for t in districts {
                assert!(data().districts.iter().any(|d| d.title == *t), "{t}");
            }
        }
        assert!(REGIONS.is_sorted_by_key(|r| r.0));
        assert_eq!(of_name("Rockridge"), Some(21));
    }

    /// The regions together are the whole; each has enough to be looked for,
    /// and what is at a border shows in both and is counted once.
    #[test]
    fn the_regions_make_the_whole() {
        let _page = crate::PAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let all = tally();
        let (done, n) = found();
        let sum = |of: &dyn Fn(&(usize, usize)) -> usize| all.iter().map(of).sum::<usize>();
        assert_eq!((sum(&|a| a.0), sum(&|a| a.1)), (done as usize, n as usize));
        assert!(all.iter().all(|a| a.1 > 60), "{all:?}");
        let both = places().iter().filter(|p| p.1.is_some()).count();
        let of = data().places.len();
        assert!((of / 12..of / 6).contains(&both), "{both} of {of}");
        for layer in 0..data().layers.len() {
            let each = (0..count()).map(|r| of_layer(&[r].into(), layer).1);
            assert_eq!(each.sum::<usize>(), things(layer));
        }
        let p = (places().iter()).position(|p| p.1.is_some()).unwrap();
        let (own, other) = places()[p];
        assert!(shows(&[own].into(), p) && shows(&[other.unwrap()].into(), p));
        let third = (0..count()).find(|&r| r != own && Some(r) != other);
        assert!(!shows(&[third.unwrap()].into(), p) && shows(&BTreeSet::new(), p));
    }

    #[test]
    fn all_of_it_is_only_all_of_it() {
        assert_eq!(percent((0, 0)), 0);
        assert_eq!((percent((199, 200)), percent((200, 200))), (99, 100));
    }
}
