//! A trip: the guide goes from one thing not had yet to the next. The route
//! leads to the nearest of them all until none is left; the tour to the ten
//! nearest as it begins. The next one is chosen once the one guided to is
//! had, or was skipped, or was visited where the game tells nobody that it
//! was had.

use std::collections::HashSet;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Config, Here, checklist, config, guide, map};

/// So many things a tour has.
const TOUR: usize = 10;
/// Where nothing is told of a place being had: so near it, in metres, for
/// so long, the player was there...
const NEAR: f32 = 15.7573;
/// ...and so far from it since, has left.
const LEFT: f32 = 60.7868;
const STAYED: Duration = Duration::from_secs(3);
/// Further than this at once, in metres, or faster than this, in metres a
/// second, the player did not go: they were put there (a save loaded, the
/// hospital, the other of the two), as after so long unseen.
const JUMP: f32 = 40.0;
const FASTEST: f32 = 150.0;
const UNSEEN: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    /// To the nearest, over and over, while any is left.
    Route,
    /// To the nearest ten, one after another.
    Tour,
}

/// What it goes through.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Of {
    /// A line of the checklist.
    Line(&'static str),
    /// What shows on the page's map.
    Page,
    /// What shows of ours on the game's own map.
    Game,
}

struct Trip {
    kind: Kind,
    of: Of,
    /// The places it goes through, had or not: with an earlier save loaded
    /// some are to be had again.
    places: Vec<usize>,
    /// Those left out of it, or been to where nothing tells of it.
    out: HashSet<usize>,
    /// How many things there were as it began.
    all: usize,
    /// Where the player was last, and when.
    seen: Option<(f32, f32, Instant)>,
    /// Since when they are at the place guided to.
    there: Option<Instant>,
    /// They were at it, long enough.
    was_there: bool,
}

impl Trip {
    /// The places still to go to, the one guided to included.
    fn left(&self) -> Vec<usize> {
        let mut left = missing(&self.places);
        left.retain(|p| !self.out.contains(p));
        left
    }

    /// Off to another place.
    fn off(&mut self) {
        (self.there, self.was_there) = (None, false);
    }
}

static TRIP: Mutex<Option<Trip>> = Mutex::new(None);

fn trip() -> std::sync::MutexGuard<'static, Option<Trip>> {
    TRIP.lock().unwrap_or_else(PoisonError::into_inner)
}

/// What the page's rows of it are.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Row {
    /// It can begin.
    Go(Kind),
    /// It cannot now: nothing is left (or too little for a tour), or nobody
    /// knows where the player is. (Its row stays: what is under it is not to
    /// move as things are ticked.)
    Not(Kind),
    /// It goes on, to be stopped: the how many-th thing of how many (the
    /// route: how many are left).
    Stop { kind: Kind, at: usize, of: usize },
    /// The place it guides to now, to be left out, and how far that is.
    Skip { place: usize, far: Option<u32> },
}

/// What choosing one does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Act {
    Go(Kind),
    Stop,
    Skip,
}

impl Row {
    pub(crate) fn act(&self) -> Option<Act> {
        match self {
            Row::Go(kind) => Some(Act::Go(*kind)),
            Row::Not(_) => None,
            Row::Stop { .. } => Some(Act::Stop),
            Row::Skip { .. } => Some(Act::Skip),
        }
    }
}

/// How many things `places` are: one at several places is one.
fn things(places: &[usize]) -> usize {
    let d = map::data();
    let mut all: Vec<usize> = places.iter().map(|&p| d.places[p].same).collect();
    all.sort_unstable();
    all.dedup();
    all.len()
}

/// Those of `places` still to go to: not had, nor the same thing elsewhere,
/// and something would tell once they are.
fn missing(places: &[usize]) -> Vec<usize> {
    let d = map::data();
    let (had, open) = (checklist::places_had(), checklist::places_open());
    let done = places.iter().filter(|&&p| had[p].done());
    let done: HashSet<usize> = done.map(|&p| d.places[p].same).collect();
    (places.iter().copied())
        .filter(|&p| open[p] && !done.contains(&d.places[p].same))
        .collect()
}

fn far(me: &Here, place: usize) -> f32 {
    let p = &map::data().places[place];
    (p.x - me.x).hypot(p.y - me.y)
}

/// The nearest of `places` to the player; one that is there again only
/// later (just robbed) after all the others.
fn nearest(me: &Here, places: &[usize]) -> Option<usize> {
    let grey = map::cooldown::grey();
    let by = |&p: &usize| (grey.contains(&p), far(me, p));
    (places.iter().copied()).min_by(|a, b| {
        let (a, b) = (by(a), by(b));
        a.0.cmp(&b.0).then(a.1.total_cmp(&b.1))
    })
}

/// The nearest things of `places`, `TOUR` at most, each at its nearest
/// place.
fn tour(me: &Here, mut places: Vec<usize>) -> Vec<usize> {
    let d = map::data();
    let mut out = Vec::new();
    while out.len() < TOUR
        && let Some(p) = nearest(me, &places)
    {
        out.push(p);
        places.retain(|&o| d.places[o].same != d.places[p].same);
    }
    out
}

/// Whether one goes on.
pub(crate) fn on() -> bool {
    trip().is_some()
}

/// Which one goes on, if any.
pub(crate) fn kind() -> Option<Kind> {
    trip().as_ref().map(|t| t.kind)
}

/// Whether there is something on the game's map to go to. (Asked for each
/// picture of its filter: looked for now and then.)
pub(crate) fn can() -> bool {
    static KEPT: Mutex<Option<(Instant, bool)>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, can)) = *kept
        && at.elapsed() < Duration::from_millis(500)
    {
        return can;
    }
    // (Where the player is is asked anew: over the game's map nobody else
    // does.)
    let can = map::me_now().is_some() && !missing(&map::to_go(Of::Game)).is_empty();
    *kept = Some((Instant::now(), can));
    can
}

/// The rows over the list of `of`: none where there is nothing a trip could
/// go to.
pub(crate) fn rows(of: Of) -> Vec<Row> {
    let me = map::me();
    if let Some(t) = trip().as_ref().filter(|t| t.of == of) {
        let left = things(&t.left());
        let (at, all) = match t.kind {
            Kind::Route => (left, t.all),
            Kind::Tour => ((t.all + 1).saturating_sub(left).clamp(1, t.all), t.all),
        };
        let mut out = vec![Row::Stop {
            kind: t.kind,
            at,
            of: all,
        }];
        out.extend(guide::to().map(|place| Row::Skip {
            place,
            far: me.map(|me| guide::shown_metres(far(&me, place))),
        }));
        return out;
    }
    let places = map::to_go(of);
    // (What shows on the page's map changes: there both always stand.)
    let all = if of == Of::Page {
        usize::MAX
    } else {
        things(&places)
    };
    let n = me.map_or(0, |_| things(&missing(&places)));
    // (Of no more than ten both would be one.)
    ([(Kind::Route, 0), (Kind::Tour, TOUR)].into_iter())
        .filter(|&(_, over)| all > over)
        .map(|(kind, over)| {
            if n > over {
                Row::Go(kind)
            } else {
                Row::Not(kind)
            }
        })
        .collect()
}

/// It begins; false: there is nothing to go to.
pub(crate) fn go(kind: Kind, of: Of) -> bool {
    let Some(me) = map::me_now() else {
        return false;
    };
    let mut places = map::to_go(of);
    let mut left = missing(&places);
    if kind == Kind::Tour {
        left = tour(&me, left);
        places.clone_from(&left);
    }
    let Some(first) = nearest(&me, &left) else {
        return false;
    };
    let all = things(&left);
    tracing::info!(?kind, ?of, all, "a trip begins");
    let mut trip = trip();
    *trip = Some(Trip {
        kind,
        of,
        places,
        out: HashSet::new(),
        all,
        seen: None,
        there: None,
        was_there: false,
    });
    guide::go_to(first, Some(me));
    true
}

/// No more of it (the guide is the caller's).
pub(super) fn end() {
    *trip() = None;
}

/// Why the place guided to is behind.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Behind {
    Had,
    /// This place is left out, though not the thing elsewhere.
    Skipped,
    /// The player was there, and nothing would tell of it being had.
    Passed,
}

/// `place`, guided to, is behind: on to the next one, or it all ends. (It
/// stays locked meanwhile: whoever stops it or guides elsewhere does so
/// after, and has the last word.)
fn next(me: Here, place: usize, why: Behind) {
    {
        let mut trip = trip();
        let Some(t) = trip.as_mut().filter(|_| guide::to() == Some(place)) else {
            return;
        };
        let d = map::data();
        let same = |&o: &usize| {
            o == place || why == Behind::Passed && d.places[o].same == d.places[place].same
        };
        if why != Behind::Had {
            t.out.extend(t.places.iter().copied().filter(same));
        }
        t.off();
        if let Some(next) = nearest(&me, &t.left()) {
            guide::go_to(next, Some(me));
            return;
        }
    }
    guide::stop("the trip is over");
}

/// The one guided to is left out for this trip.
pub(crate) fn skip() {
    if let (true, Some(me), Some(place)) = (on(), map::me_now(), guide::to()) {
        next(me, place, Behind::Skipped);
    }
}

/// `place`, guided to, was had: on to the next one. False: there is no trip
/// (or nobody knows where the player is, and it waits).
pub(super) fn had(me: Option<Here>, place: usize) -> bool {
    if !on() {
        return false;
    }
    if let Some(me) = me {
        next(me, place, Behind::Had);
    }
    true
}

/// `place`, guided to, is there again only later (it was robbed, and does
/// not count yet): another one first, as long as there is one. Whether it
/// went on to that.
pub(super) fn later(me: Here, place: usize) -> bool {
    let grey = map::cooldown::grey();
    if !grey.contains(&place) {
        return false;
    }
    let mut trip = trip();
    let Some(t) = trip.as_mut().filter(|_| guide::to() == Some(place)) else {
        return false;
    };
    let Some(next) = nearest(&me, &t.left()).filter(|p| !grey.contains(p)) else {
        return false;
    };
    t.off();
    guide::go_to(next, Some(me));
    true
}

/// Whether nothing but the user tells that `place` was had.
fn untold(place: usize, config: &Config) -> bool {
    map::by_hand(place) || config.checklist != checklist::Source::Auto || !checklist::known()
}

/// The player is at `me`, on the way to `place`: once they were there and
/// left, and nothing would tell that it was had, on to the next one. Whether
/// it did.
pub(super) fn passed(me: Here, place: usize, now: Instant) -> bool {
    {
        let mut trip = trip();
        let Some(t) = trip.as_mut() else {
            return false;
        };
        let put = t.seen.is_some_and(|(x, y, at)| {
            let since = now.saturating_duration_since(at);
            let went = (me.x - x).hypot(me.y - y);
            since > UNSEEN || went > JUMP.max(FASTEST * since.as_secs_f32())
        });
        t.seen = Some((me.x, me.y, now));
        if put {
            t.off();
        }
        let away = far(&me, place);
        let p = &map::data().places[place];
        // (Not far over it, or under it.)
        let level = (p.z).is_none_or(|z| p.about || (z as f32 - me.z).abs() <= NEAR);
        if away <= NEAR && level {
            let since = *t.there.get_or_insert(now);
            t.was_there |= now.saturating_duration_since(since) >= STAYED;
        } else {
            t.there = None;
        }
        if !t.was_there || away < LEFT || !untold(place, config()) {
            return false;
        }
    }
    next(me, place, Behind::Passed);
    true
}
