//! The user's own route in the tab's list: its places one after another, to
//! be put elsewhere among them or taken out, and what begins it (`trip`).

use super::*;

/// What can be done with one of its places.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Do {
    /// Shown on the map.
    Show,
    /// Before the one it is after, or after the one it is before.
    Up,
    Down,
    /// Taken out.
    Drop,
}

impl Do {
    pub(crate) fn word(self, lang: Lang) -> &'static str {
        let key = match self {
            Do::Show => "@route_show",
            Do::Up => "@route_up",
            Do::Down => "@route_down",
            Do::Drop => "@route_drop",
        };
        checklist::word(lang, key)
    }
}

/// The trips' rows: those over all of the list, and the one of the user's
/// own route under its heading (none while it goes on, or is folded).
pub(crate) fn trips() -> (Vec<trip::Row>, Option<trip::Row>) {
    let open = state().open.contains(PLAN);
    let own = open && trip::kind() != Some(trip::Kind::Own);
    let own = own.then(trip::own_row).flatten();
    (trip::rows(trip::Of::Page), own)
}

/// The rows about it: the heading, and unfolded what begins it, its places
/// and what empties it.
pub(super) fn rows(begins: Option<trip::Row>) -> Vec<Item> {
    let (open, unfolded, sure) = {
        let s = state();
        (s.open.contains(PLAN), s.stop, s.sure)
    };
    let stops = own::route();
    let n = stops.len();
    let mut out = vec![Item::Map(Row::Plan {
        been: stops.iter().filter(|s| s.1).count(),
        n,
        open,
    })];
    if !open {
        return out;
    }
    if n == 0 {
        out.push(Item::Map(Row::PlanHint));
        return out;
    }
    out.extend(begins.map(Item::Trip));
    let to = guide::to().filter(|_| trip::kind() == Some(trip::Kind::Own));
    for (at, &(place, been)) in stops.iter().enumerate() {
        let open = unfolded == Some(place);
        out.push(Item::Map(Row::Stop {
            place,
            n: at + 1,
            been,
            now: to == Some(place),
            open,
        }));
        if open {
            let mut all = vec![Do::Show];
            all.extend((at > 0).then_some(Do::Up));
            all.extend((at + 1 < n).then_some(Do::Down));
            all.push(Do::Drop);
            let row = |what| Item::Map(Row::StopDo { place, what });
            out.extend(all.into_iter().map(row));
        }
    }
    out.push(Item::Map(Row::PlanClear { sure }));
    out
}

/// What choosing a row about it does.
pub(super) fn choose(row: &Row) -> Did {
    let sure = std::mem::take(&mut state().sure);
    match row {
        Row::Stop { place, open, .. } => {
            state().stop = (!open).then_some(*place);
            return Did::Folded;
        }
        Row::StopDo { place, what } => match what {
            Do::Show => return super::choose(&Row::Spot(*place)),
            Do::Up => own::route_move(*place, true),
            Do::Down => own::route_move(*place, false),
            Do::Drop => own::route_drop(*place),
        },
        Row::PlanClear { .. } if sure => own::route_clear(),
        Row::PlanClear { .. } => {
            state().sure = true;
            return Did::Changed;
        }
        _ => return Did::Nothing,
    }
    trip::replan();
    Did::Changed
}
