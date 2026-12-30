//! What is worth taking from the gangs' hideouts: each thing is a place of
//! the map of its own, ticked there, and told of on its hideout's card.

use super::*;

/// The hideouts and their things, and the things and their hideouts.
type Both = (HashMap<usize, Vec<usize>>, HashMap<usize, usize>);

fn both() -> &'static Both {
    static READ: OnceLock<Both> = OnceLock::new();
    READ.get_or_init(|| {
        let mut all = Both::default();
        for line in include_str!("gangs.txt").lines() {
            let Some((hideout, things)) = line.split_once('|').filter(|_| !line.starts_with('#'))
            else {
                continue;
            };
            let Some(hideout) = place_of(hideout) else {
                continue;
            };
            let things: Vec<usize> = things.split(',').filter_map(place_of).collect();
            all.1.extend(things.iter().map(|&t| (t, hideout)));
            all.0.insert(hideout, things);
        }
        all
    })
}

/// What there is to take from the hideout `place`; nothing: it is none.
pub(crate) fn things(place: usize) -> &'static [usize] {
    both().0.get(&place).map_or(&[], Vec::as_slice)
}

/// The hideout the thing at `place` is in.
pub(crate) fn hideout_of(place: usize) -> Option<usize> {
    both().1.get(&place).copied()
}

/// What `thing` is called on its hideout's card: without where it is.
pub(crate) fn thing_name(lang: Lang, thing: usize) -> String {
    let layer = data().layers[data().places[thing].layer].key;
    match layer {
        "safes" => checklist::word(lang, "@one_safes").to_owned(),
        "watches" => {
            let name = place_name(lang, thing);
            match name.split_once(" - ") {
                Some((watch, _)) => watch.to_owned(),
                None => name,
            }
        }
        _ => place_name(lang, thing),
    }
}

/// How many of the hideout's things are had, of how many.
pub(crate) fn had_of(place: usize) -> (usize, usize) {
    let had = checklist::places_had();
    let all = things(place);
    (all.iter().filter(|&&t| had[t].done()).count(), all.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_hideout_has_its_things() {
        let d = data();
        let lines = include_str!("gangs.txt")
            .lines()
            .filter(|l| !l.starts_with('#'));
        let mut seen = BTreeSet::new();
        for line in lines {
            let (hideout, all) = line.split_once('|').unwrap();
            let hideout = place_of(hideout).unwrap_or_else(|| panic!("{hideout}"));
            assert_eq!(d.layers[d.places[hideout].layer].key, "gangs");
            assert_eq!(things(hideout).len(), all.split(',').count(), "{line}");
            let at = &d.places[hideout];
            for &t in things(hideout) {
                let p = &d.places[t];
                let layer = d.layers[p.layer].key;
                assert!(["safes", "weapons", "watches", "standout"].contains(&layer));
                assert!((p.x - at.x).hypot(p.y - at.y) < 120.0, "{}", p.key);
                assert!(seen.insert(t), "{} is in two hideouts", p.key);
                assert_eq!(hideout_of(t), Some(hideout));
                for lang in Lang::ALL {
                    let name = thing_name(lang, t);
                    assert!(!name.is_empty() && !name.contains(" - "), "{lang:?} {name}");
                    assert!(!place_hint(lang, t).is_empty(), "{lang:?} {}", p.key);
                }
            }
        }
        // Each of the checklist's 39 has something, and the one of an
        // edition of the game.
        let hideouts = (0..d.places.len()).filter(|&p| !things(p).is_empty());
        let (of_line, more): (Vec<_>, Vec<_>) =
            hideouts.partition(|&p| !d.places[p].step.is_empty());
        assert_eq!((of_line.len(), more.len()), (39, 1));
    }
}
