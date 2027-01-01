//! The filter's sets: what shows on a map, under a name. Four are ready
//! made, the others are the user's own (`own`).

use std::collections::BTreeSet;

use super::*;
use crate::own::{self, FilterSet};

/// One of them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Which {
    /// Of [`READY`].
    Ready(usize),
    /// Of the user's, in the order they were made.
    Own(usize),
}

/// The ready ones, by their words.
pub(crate) const READY: [&str; 4] = ["@set_all", "@set_finds", "@set_heists", "@set_cars"];

/// The layers of the last three ready ones.
const FINDS: [&str; 22] = [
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
    "weapons",
    "lootboxes",
    "stashes",
    "pickups",
    "diving",
    "outfits",
    "parachutes",
    "meteorites",
];
const HEISTS: [&str; 7] = [
    "gangs", "banks", "payday", "smash", "stickups", "safes", "atms",
];
const CARS: [&str; 6] = ["standout", "wyman", "vehicles", "mods", "spray", "garages"];

/// What a set shows: layers, animals and vehicles, and whether what is done
/// is hidden.
type Shows = (BTreeSet<usize>, BTreeSet<usize>, bool);

fn shows(which: Which) -> Option<Shows> {
    let d = data();
    let layers = |on: &dyn Fn(&Layer) -> bool| -> BTreeSet<usize> {
        (0..d.layers.len()).filter(|&l| on(&d.layers[l])).collect()
    };
    let of = |keys: &'static [&str]| layers(&|l| keys.contains(&l.key));
    Some(match which {
        Which::Ready(0) => {
            let counts = layers(&|l: &Layer| l.ticks && !l.line.is_empty());
            (counts, BTreeSet::new(), true)
        }
        Which::Ready(1) => (of(&FINDS), BTreeSet::new(), true),
        Which::Ready(2) => (of(&HEISTS), BTreeSet::new(), false),
        Which::Ready(_) => (of(&CARS), BTreeSet::new(), false),
        Which::Own(i) => {
            let set = own::sets().into_iter().nth(i)?;
            let has = |keys: &[String], key: &str| keys.iter().any(|k| k == key);
            let on = layers(&|l| has(&set.layers, l.key));
            let met = (0..d.species.len() * 2).filter(|&i| has(&set.species, &super::met_key(i)));
            (on, met.collect(), set.hide_done)
        }
    })
}

pub(crate) fn all() -> Vec<Which> {
    let ready = (0..READY.len()).map(Which::Ready);
    ready
        .chain((0..own::sets().len()).map(Which::Own))
        .collect()
}

pub(crate) fn name(lang: Lang, which: Which) -> String {
    match which {
        Which::Ready(i) => checklist::word(lang, READY[i]).to_owned(),
        Which::Own(i) => own::sets().into_iter().nth(i).unwrap_or_default().name,
    }
}

/// Whether the map (the game's: `on_games`) shows just what the set has.
pub(crate) fn on(which: Which, on_games: bool) -> bool {
    let Some((layers, species, hide)) = shows(which) else {
        return false;
    };
    let mut s = state();
    if on_games {
        let ours: BTreeSet<usize> = layers.into_iter().filter(|&l| !games_own(l)).collect();
        let game = s.game();
        game.layers == ours && game.hide_done == hide
    } else {
        *s.on() == (layers, species) && s.hide_done == hide
    }
}

/// The map shows what the set has (both do with one filter); not while what
/// shows is locked.
pub(crate) fn put_on(which: Which, on_games: bool) {
    let Some((layers, species, hide)) = shows(which) else {
        return;
    };
    // (With one filter for both maps it is the tab's too, with what the game
    // marks itself.)
    let on_games = on_games && !crate::config().same_filter;
    let mut s = state();
    s.on();
    if on_games {
        let game = s.game();
        if !game.locked {
            game.layers = layers.into_iter().filter(|&l| !games_own(l)).collect();
            game.hide_done = hide;
            s.keep_games();
        }
    } else if !s.locked {
        *s.on() = (layers, species);
        s.hide_done = hide;
        s.visit = None;
        s.keep();
    }
}

/// What the tab shows now is the user's set `name` from now on; false: it
/// has no name, or there is no room for another.
pub(crate) fn keep_as(name: &str) -> bool {
    let d = data();
    let ((layers, species), hide_done) = {
        let mut s = state();
        (s.on().clone(), s.hide_done)
    };
    own::keep_set(FilterSet {
        name: own::tidy(name, own::SET_NAME),
        hide_done,
        layers: (layers.into_iter())
            .map(|l| d.layers[l].key.to_owned())
            .collect(),
        species: (species.into_iter())
            .map(super::met_key)
            .collect(),
    })
}

/// The rows of the tab's list about them: the heading, and unfolded each
/// set, what keeps another, and what removes the one that is on.
pub(super) fn rows(open: bool, lang: Lang) -> Vec<Row> {
    let all: Vec<(Which, String, bool)> = (all().into_iter())
        .map(|w| (w, name(lang, w), on(w, false)))
        .collect();
    let now = all.iter().find(|s| s.2).map(|s| s.1.clone());
    let own = (all.iter()).find(|s| s.2 && matches!(s.0, Which::Own(_)));
    let own = own.map(|s| Row::DropSet(s.1.clone()));
    let mut out = vec![Row::Sets { now, open }];
    if open {
        out.extend((all.into_iter()).map(|(which, name, on)| Row::OfSet { which, name, on }));
        out.push(Row::KeepSet);
        out.extend(own);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_ready_ones_have_what_they_say() {
        let d = data();
        for (keys, n) in [(&FINDS[..], 22), (&HEISTS[..], 7), (&CARS[..], 6)] {
            let there = keys
                .iter()
                .filter(|k| d.layers.iter().any(|l| l.key == **k));
            assert_eq!(there.count(), n);
        }
        for i in 0..READY.len() {
            let (layers, species, _) = shows(Which::Ready(i)).unwrap();
            assert!(!layers.is_empty() && species.is_empty());
            // (Each shows something on the game's map too.)
            assert!(layers.iter().any(|&l| !games_own(l)));
        }
        let (all, ..) = shows(Which::Ready(0)).unwrap();
        assert!((all.iter()).all(|&l| d.layers[l].ticks && !d.layers[l].line.is_empty()));
    }
}
