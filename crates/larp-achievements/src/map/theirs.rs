//! Where the game itself has a sign on its maps for a place of ours right
//! now: of the cash machines only for the nearest one or two, of shops and
//! the like for those the player knows of. Ours is not put on top of it;
//! what it tells shows with the cross on the game's.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use super::{Lists, data, over_for};

/// The game's signs, by the key of their picture, and the kinds they are of
/// (as they were in the game, by where they stood).
const SIGNS: [(u32, &[&str]); 35] = [
    (0xb3a9_1e6d, &["atms"]),
    (0x881d_1193, &["food"]),
    (0xd64e_1f39, &["food"]),
    (0xfbe4_0359, &["food"]),
    (0x849b_1d6f, &["stickups", "food"]),
    (0x48b0_1986, &["stickups"]),
    (0xd78f_60f5, &["stickups"]),
    (0x6a22_6e4e, &["fuel"]),
    (0x7602_fcd1, &["bars"]),
    (0x944e_c65d, &["bars"]),
    (0xda59_0e4c, &["bars"]),
    (0x66db_6f9d, &["guns"]),
    (0x4052_3e2e, &["spray"]),
    (0x3b82_b0c7, &["clothes"]),
    (0xb6f0_d362, &["clothes"]),
    (0x51b0_943e, &["clothes"]),
    (0x65fa_edad, &["clothes"]),
    (0xf33e_c03a, &["clothes"]),
    (0x8fa3_c7ff, &["clothes"]),
    (0x31e1_1456, &["clothes"]),
    (0x93b8_9d7c, &["hair"]),
    (0xb634_c66c, &["tattoos"]),
    (0x72d4_7255, &["smash"]),
    (0x7ae7_56e4, &["gyms"]),
    (0xc3fc_38e7, &["washes"]),
    (0x9fb3_e473, &["rentals"]),
    (0x0f77_79e7, &["mods"]),
    (0x7ac0_8618, &["mods"]),
    (0x4fdc_4a20, &["mods"]),
    (0xec0f_fcd0, &["mods"]),
    (0x38bd_ca70, &["mods"]),
    (0x1220_55a2, &["mods"]),
    (0x483b_bfab, &["mods"]),
    (0x81d6_5f88, &["mods"]),
    (0xc55b_d936, &["transit"]),
];

/// So near a sign of the game's a place of its kind is the one it is for, in
/// metres: a shop's stands at its door, and where cash machines stand side
/// by side it has one for them all.
const AT_IT: f32 = 16.0;

static NOW: Mutex<Option<Arc<HashSet<usize>>>> = Mutex::new(None);
/// The place each of these signs is for, by the game's number of the sign.
static FOR: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

/// The places the game has a sign for now.
pub(crate) fn now() -> Arc<HashSet<usize>> {
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    now.get_or_insert_default().clone()
}

/// The pictures of the signs that matter: of the kinds chosen over the game's
/// map. None of them, and nothing is to be asked for.
pub fn games_signs_wanted() -> Vec<u32> {
    let on = over_for().0;
    let layers = &data().layers;
    let is_on = |kind: &&str| on.iter().any(|&l| layers[l].key == *kind);
    (SIGNS.iter().filter(|s| s.1.iter().any(is_on)))
        .map(|s| s.0)
        .collect()
}

/// One of the game's signs: its number, its picture, and where it is.
pub type GamesSign = (u32, u32, (f32, f32));

/// The game has these signs now.
pub fn games_signs(signs: &[GamesSign]) {
    let each = |s: &GamesSign| nearest(s).map(|p| (s.0, p));
    *FOR.lock().unwrap_or_else(PoisonError::into_inner) = signs.iter().filter_map(each).collect();
    let is = of(signs);
    let mut now = NOW.lock().unwrap_or_else(PoisonError::into_inner);
    if **now.get_or_insert_default() != is {
        *now = Some(Arc::new(is));
    }
}

/// The place the game's sign of this number is for, of those last told.
pub fn place_of_games_sign(number: u32) -> Option<usize> {
    let all = FOR.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().find(|f| f.0 == number).map(|f| f.1)
}

fn far(place: usize, (x, y): (f32, f32)) -> f32 {
    let p = &data().places[place];
    (x - p.x).hypot(y - p.y)
}

/// The place of its kinds a sign is nearest to.
fn nearest(&(_, picture, at): &GamesSign) -> Option<usize> {
    let kinds = SIGNS.iter().find(|s| s.0 == picture)?.1;
    (data().layers.iter().filter(|l| kinds.contains(&l.key)))
        .flat_map(|l| l.places.clone())
        .map(|p| (p, far(p, at)))
        .filter(|p| p.1 < AT_IT)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|p| p.0)
}

fn of(signs: &[GamesSign]) -> HashSet<usize> {
    let d = data();
    let mut kinds: HashMap<&str, Vec<(f32, f32)>> = HashMap::new();
    for &(_, picture, at) in signs {
        for kind in (SIGNS.iter().filter(|s| s.0 == picture)).flat_map(|s| s.1) {
            kinds.entry(kind).or_default().push(at);
        }
    }
    let there = |l: &'static super::Layer| kinds.get(l.key).map(|at| (l, at));
    (d.layers.iter().filter_map(there))
        .flat_map(|(l, at)| l.places.clone().map(move |p| (p, at)))
        .filter(|(p, at)| at.iter().any(|&at| far(*p, at) < AT_IT))
        .map(|p| p.0)
        .collect()
}

/// Whether ours gives way to the game's sign: not one that tells more than
/// that (done, robbed, not there again yet, with a note, visited).
pub(crate) fn gives_way(
    theirs: &HashSet<usize>,
    lists: &Lists,
    &(place, done): &(usize, bool),
) -> bool {
    let more = [&lists.robbed, &lists.cooling, &lists.noted, &lists.visited];
    theirs.contains(&place) && !done && !more.iter().any(|l| l.contains(&place))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_sign_is_of_kinds_there_are() {
        let layers = &data().layers;
        for (i, (picture, kinds)) in SIGNS.iter().enumerate() {
            assert!(SIGNS[..i].iter().all(|s| s.0 != *picture));
            assert!(kinds.iter().all(|k| layers.iter().any(|l| l.key == *k)));
        }
    }

    /// As it was in the game (31 December 2026): one of two cash machines
    /// side by side in a street has the game's sign, the other has not.
    #[test]
    fn only_the_one_with_the_games_sign_gives_way() {
        let place = |k: &str| super::super::place_of(k).unwrap();
        let (with, without) = (
            place("native_catalog_690740d4"),
            place("native_catalog_612847d2"),
        );
        let is = of(&[
            (7, 0xb3a9_1e6d, (-6325.2, 3279.3)),
            (8, 0x6a22_6e4e, (-6327.0, 3307.0)),
        ]);
        assert_eq!(nearest(&(7, 0xb3a9_1e6d, (-6325.2, 3279.3))), Some(with));
        assert_eq!(nearest(&(7, 0xb3a9_1e6d, (0.0, 9000.0))), None);
        assert!(is.contains(&with) && !is.contains(&without));
        // Nothing of another kind, however near.
        let atms = data().layers.iter().find(|l| l.key == "atms").unwrap();
        assert!(is.iter().all(|p| atms.places.contains(p)));
        assert!(of(&[]).is_empty() && of(&[(7, 1, (-6325.2, 3279.3))]).is_empty());
        let mut lists = Lists::default();
        assert!(gives_way(&is, &lists, &(with, false)));
        assert!(!gives_way(&is, &lists, &(with, true)));
        assert!(!gives_way(&is, &lists, &(without, false)));
        lists.noted.insert(with);
        assert!(!gives_way(&is, &lists, &(with, false)));
    }
}
