//! What else can be done with the place chosen on the menu's map, in a
//! little list over its card: one button opens it. The same button does so on
//! the game's own map (`map_page::details`).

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
    /// A copy of the player's own photo of it, signed, to send to somebody;
    /// and that photo goes.
    SharePhoto,
    DropPhoto,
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
    let photo = map::photos_of(place).first().copied();
    if photo.and_then(photos::place).is_some() {
        all.extend([Act::SharePhoto, Act::DropPhoto]);
    }
    all
}

/// The same on the game's own map, which is not gone over to another place.
pub(crate) fn acts_there(place: usize) -> Vec<Act> {
    let mut all = acts(place);
    all.retain(|a| !matches!(a, Act::To(_)));
    all
}

/// What the button of that list says: what is in it.
pub(crate) fn told(lang: Lang) -> &'static str {
    let key = if config().teleport && host().teleports() {
        "@more_teleport"
    } else {
        "@more_places"
    };
    checklist::word(lang, key)
}

/// `act` is done with `place`, where it is one of those done at once: false,
/// where not.
pub(crate) fn at_once(act: Act, place: usize) -> bool {
    match act {
        Act::Route => {
            if own::route().iter().any(|s| s.0 == place) {
                own::route_drop(place);
            } else {
                own::route_add(place);
            }
            trip::replan();
        }
        Act::Visit => own::visit(place, own::visited_at(place).is_none()),
        Act::SharePhoto => photos::share(place, config().lang),
        Act::DropPhoto => photos::delete(place),
        _ => return false,
    }
    true
}

/// Where `act` takes the player.
pub(crate) fn takes_to(act: Act, place: usize) -> Option<crate::Teleport> {
    match act {
        Act::Teleport => Some(map::teleport_to(place)),
        Act::ToGoal => host().destination().map(|(x, y)| crate::Teleport {
            x,
            y,
            z: None,
            street: map::street_at(x, y),
            close: false,
            under: false,
        }),
        _ => None,
    }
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
        Act::SharePhoto => "@photo_share",
        Act::DropPhoto => "@photo_drop",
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
        Some(&act) => {
            if at_once(act, place) {
                b.refresh();
            } else if let Some(to) = takes_to(act, place) {
                // (The game goes on for it.)
                if !crate::hand_back(b) {
                    b.close();
                }
                host().teleport(to);
            }
        }
        None => {}
    }
}
