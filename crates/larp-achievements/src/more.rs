//! What else can be done with the place chosen on the menu's map, in a
//! little list over its card: one button opens it.

use super::*;

/// One of its rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    /// To one of the things to take from the hideout, or from it to its
    /// hideout.
    To(usize),
    /// The user's note about the place is written, or changed.
    Note,
    /// The place is put at the end of the user's own route, or taken out.
    Route,
    /// The player was at the shop, or was not.
    Visit,
    /// The player is taken there at once, or to their own destination.
    Teleport,
    ToGoal,
}

/// What can be done with `place`.
pub(crate) fn acts(place: usize) -> Vec<Act> {
    let things = map::gangs::things(place).iter().copied();
    let mut all: Vec<Act> = (things.chain(map::gangs::hideout_of(place)))
        .map(Act::To)
        .collect();
    all.extend([Act::Note, Act::Route]);
    if went::visitable(place) {
        all.push(Act::Visit);
    }
    if config().teleport && host().teleports() {
        all.push(Act::Teleport);
        // (Not the place itself.)
        let p = &map::data().places[place];
        let far = |g: &(f32, f32)| (g.0 - p.x).hypot(g.1 - p.y) > 25.0;
        if host().destination().is_some_and(|g| far(&g)) {
            all.push(Act::ToGoal);
        }
    }
    all
}

/// What a row says.
pub(crate) fn word(lang: Lang, act: Act, place: usize) -> String {
    let key = match act {
        Act::To(thing) if map::gangs::hideout_of(thing).is_some() => {
            return map::gangs::thing_name(lang, thing);
        }
        Act::To(hideout) => return map::place_name(lang, hideout),
        Act::Note if own::note(place).is_some() => "@note_change",
        Act::Note => "@note_add",
        Act::Route if own::route().iter().any(|s| s.0 == place) => "@route_drop",
        Act::Route if own::route().len() >= own::STOPS => "@route_full",
        Act::Route => "@route_add",
        Act::Visit if own::visited_at(place).is_some() => "@visit_drop",
        Act::Visit => "@visit_add",
        Act::Teleport => "@teleport_here",
        Act::ToGoal => "@teleport_goal",
    };
    checklist::word(lang, key).to_owned()
}

/// The place it would be about: chosen on the map, with no large photo over
/// it.
fn place() -> Option<usize> {
    map::scene().chosen.filter(|_| !map::large_open())
}

/// It opens, or shuts.
pub(super) fn toggle(b: &mut Board) {
    b.more = match b.more {
        None if place().is_some() => Some(0),
        _ => None,
    };
}

/// The actions held, while it is open.
pub(super) fn input(b: &mut Board, acts_held: u32, pressed: u32) {
    let (Some(at), Some(place)) = (b.more, place()) else {
        b.more = None;
        return;
    };
    let n = acts(place).len();
    if pressed & (NAV_BACK | NAV_MORE) != 0 {
        b.more = None;
    } else if pressed & NAV_CONFIRM != 0 {
        choose(b, at);
    } else if acts_held & NAV_UP != 0 {
        b.more = Some((at + n - 1) % n);
    } else if acts_held & NAV_DOWN != 0 {
        b.more = Some((at + 1) % n);
    }
}

/// Its row `at` is done.
pub(super) fn choose(b: &mut Board, at: usize) {
    b.more = None;
    let Some(place) = place() else {
        return;
    };
    match acts(place).get(at) {
        Some(&Act::To(to)) => map::show(to),
        Some(Act::Note) => entry::open(b, entry::About::Note(place)),
        Some(Act::Route) => {
            if own::route().iter().any(|s| s.0 == place) {
                own::route_drop(place);
            } else {
                own::route_add(place);
            }
            trip::replan();
            b.refresh();
        }
        Some(Act::Visit) => {
            own::visit(place, own::visited_at(place).is_none());
            b.refresh();
        }
        Some(act @ (Act::Teleport | Act::ToGoal)) => {
            let to = match act {
                Act::Teleport => Some(map::teleport_to(place)),
                _ => host().destination().map(|(x, y)| crate::Teleport {
                    x,
                    y,
                    z: None,
                    street: map::street_at(x, y),
                    close: false,
                }),
            };
            // (The game goes on for it.)
            if let Some(to) = to {
                b.close();
                host().teleport(to);
            }
        }
        None => {}
    }
}
