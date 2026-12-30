//! A trip: the guide goes from one thing not had yet to the next. The route
//! leads to the nearest of them all until none is left; the tour to so many
//! nearest as it begins. The next one is chosen once the one guided to is
//! had, or was skipped, or was visited where the game tells nobody that it
//! was had.

use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Config, Here, checklist, config, guide, map, own};

/// Where nothing is told of a place being had: so near it, in metres, for
/// so long, the player was there...
const NEAR: f32 = 15.7573;
/// ...and so far from it since, has left.
const LEFT: f32 = 60.7868;
const STAYED: Duration = Duration::from_secs(3);
/// In a circle to look for it in, there is more to go through: so long.
const LOOKED: Duration = Duration::from_secs(20);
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
    /// To so many of the nearest, one after another.
    Tour,
    /// Through the places the user put one after another (`own::route`).
    Own,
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
    /// The user's own route.
    Route,
}

struct Trip {
    kind: Kind,
    of: Of,
    /// The places it goes through, had or not: with an earlier save loaded
    /// some are to be had again.
    places: Vec<usize>,
    /// They are gone through as they are there (`gps_shorter_tours`).
    in_order: bool,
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
        if self.kind == Kind::Own {
            return still();
        }
        let mut left = missing(&self.places);
        left.retain(|p| !self.out.contains(p));
        left
    }

    /// The one to go to next, for a player `me`.
    fn next(&self, me: &Here) -> Option<usize> {
        let left = self.left();
        if self.kind == Kind::Own {
            left.first().copied()
        } else {
            self.best(me, &left)
        }
    }

    /// The one of `left` that comes first: the nearest, or as they are put.
    fn best(&self, me: &Here, left: &[usize]) -> Option<usize> {
        if !self.in_order {
            return nearest(me, left);
        }
        let grey = map::cooldown::grey();
        (left.iter().find(|p| !grey.contains(p)))
            .or(left.first())
            .copied()
    }

    /// Off to another place.
    fn off(&mut self) {
        (self.there, self.was_there) = (None, false);
    }
}

/// The places of the user's own route not been to yet, in their order.
fn still() -> Vec<usize> {
    let stops = own::route().into_iter();
    stops.filter(|s| !s.1).map(|s| s.0).collect()
}

/// So many things a tour has.
fn length() -> usize {
    config().tour_length.into()
}

static TRIP: Mutex<Option<Trip>> = Mutex::new(None);
/// One goes on (for the host's threads, which are not to wait for it).
static GOES: AtomicBool = AtomicBool::new(false);

/// Whether a trip goes on that is to give the player their own destination
/// back once it is over.
pub fn keeps_goal() -> bool {
    GOES.load(Ordering::Acquire) && config().gps.keep_goal
}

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
    let (x, y) = map::circles::shown_at(place);
    (x - me.x).hypot(y - me.y)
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

/// The nearest things of `places`, `length()` at most, each at its nearest
/// place.
fn tour(me: &Here, mut places: Vec<usize>) -> Vec<usize> {
    let d = map::data();
    let mut out = Vec::new();
    while out.len() < length()
        && let Some(p) = nearest(me, &places)
    {
        out.push(p);
        places.retain(|&o| d.places[o].same != d.places[p].same);
    }
    out
}

/// `places` in the order in which the way through them from `from`, each
/// straight to the next, is the shortest there is to be found: from each of
/// them as the first and then always to the nearest, made better by turning
/// parts of it round and by putting one elsewhere, for as long as that helps.
pub(crate) fn shortest(
    from: (f32, f32),
    places: &[usize],
    at: impl Fn(usize) -> (f32, f32),
) -> Vec<usize> {
    let at: Vec<(f32, f32)> = places.iter().map(|&p| at(p)).collect();
    let far = |a: (f32, f32), b: (f32, f32)| (a.0 - b.0).hypot(a.1 - b.1);
    let long = |way: &[usize]| {
        let mut here = from;
        let step = |&i: &usize| far(std::mem::replace(&mut here, at[i]), at[i]);
        way.iter().map(step).sum::<f32>()
    };
    // The ways like `way` with a part of it turned round, or a few of it
    // elsewhere, either way round.
    let others = |way: &[usize]| {
        let n = way.len();
        let mut all = Vec::new();
        for i in 0..n {
            for j in i + 1..n {
                let mut other = way.to_vec();
                other[i..=j].reverse();
                all.push(other);
            }
            for long in 1..=3.min(n - i) {
                let mut rest = way.to_vec();
                let mut some: Vec<usize> = rest.drain(i..i + long).collect();
                for _ in 0..2 {
                    for j in 0..=rest.len() {
                        let mut other = rest.clone();
                        other.splice(j..j, some.iter().copied());
                        all.push(other);
                    }
                    some.reverse();
                }
            }
        }
        all
    };
    let better = |way: &mut Vec<usize>| {
        let mut best = long(way);
        loop {
            let all = others(way).into_iter().map(|w| (long(&w), w));
            match all.min_by(|a, b| a.0.total_cmp(&b.0)) {
                // (By a little it could go on for ever.)
                Some((l, other)) if l < best - 0.1 => (best, *way) = (l, other),
                _ => return best,
            }
        }
    };
    let ways = (0..at.len()).map(|first| {
        let mut left: Vec<usize> = (0..at.len()).filter(|&i| i != first).collect();
        let mut way = vec![first];
        while let Some(last) = way.last().map(|&i| at[i])
            && let Some(n) = (0..left.len())
                .min_by(|&a, &b| far(last, at[left[a]]).total_cmp(&far(last, at[left[b]])))
        {
            way.push(left.remove(n));
        }
        (better(&mut way), way)
    });
    let best = ways.min_by(|a, b| a.0.total_cmp(&b.0));
    best.map_or(Vec::new(), |(_, way)| {
        way.into_iter().map(|i| places[i]).collect()
    })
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
    // (The user's own is on the map's tab.)
    let here = |t: &&Trip| t.of == of || t.of == Of::Route && of == Of::Page;
    if let Some(t) = trip().as_ref().filter(here) {
        let left = t.left();
        let stops = left.len();
        let left = things(&left);
        let (at, all) = match t.kind {
            Kind::Own => {
                let all = own::route().len();
                ((all + 1).saturating_sub(stops).min(all), all)
            }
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
    // (Of no more than a tour has both would be one.)
    ([(Kind::Route, 0), (Kind::Tour, length())].into_iter())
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

/// The row that begins the user's own route; None: there is none.
pub(crate) fn own_row() -> Option<Row> {
    let any = !own::route().is_empty();
    any.then(|| match map::me() {
        Some(_) => Row::Go(Kind::Own),
        None => Row::Not(Kind::Own),
    })
}

/// The user's own route begins, where it was left (or anew, when all of it
/// was gone through); false: it is empty, or nobody knows where the player
/// is.
fn go_own() -> bool {
    let Some(me) = map::me_now() else {
        return false;
    };
    if still().is_empty() {
        own::route_anew();
    }
    let left = still();
    let Some(&first) = left.first() else {
        return false;
    };
    GOES.store(true, Ordering::Release);
    tracing::info!(all = left.len(), "the user's own route begins");
    *trip() = Some(Trip {
        kind: Kind::Own,
        of: Of::Route,
        places: Vec::new(),
        in_order: true,
        out: HashSet::new(),
        all: left.len(),
        seen: None,
        there: None,
        was_there: false,
    });
    guide::go_to(first, Some(me));
    true
}

/// The user's own route is another one now: while it goes on, it goes to
/// what is first in it.
pub(crate) fn replan() {
    if kind() != Some(Kind::Own) {
        return;
    }
    match (still().first(), map::me()) {
        (Some(&first), _) if guide::to() == Some(first) => {}
        (Some(&first), Some(me)) => {
            if let Some(t) = trip().as_mut() {
                t.off();
            }
            guide::go_to(first, Some(me));
        }
        (Some(_), None) => {}
        (None, _) => guide::stop("the route is empty"),
    }
}

/// It begins; false: there is nothing to go to.
pub(crate) fn go(kind: Kind, of: Of) -> bool {
    if kind == Kind::Own {
        return go_own();
    }
    let Some(me) = map::me_now() else {
        return false;
    };
    let mut places = map::to_go(of);
    let mut left = missing(&places);
    if kind == Kind::Tour {
        left = tour(&me, left);
        if config().gps.short_tours {
            left = shortest((me.x, me.y), &left, map::circles::shown_at);
        }
        places.clone_from(&left);
    }
    let in_order = kind == Kind::Tour && config().gps.short_tours;
    let all = things(&left);
    let new = Trip {
        kind,
        of,
        places,
        in_order,
        out: HashSet::new(),
        all,
        seen: None,
        there: None,
        was_there: false,
    };
    let Some(first) = new.best(&me, &left) else {
        return false;
    };
    tracing::info!(?kind, ?of, all, in_order, "a trip begins");
    let mut trip = trip();
    *trip = Some(new);
    GOES.store(true, Ordering::Release);
    guide::go_to(first, Some(me));
    true
}

/// No more of it (the guide is the caller's).
pub(super) fn end() {
    *trip() = None;
    GOES.store(false, Ordering::Release);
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
        if t.kind == Kind::Own {
            own::route_been(place);
        }
        if let Some(next) = t.next(&me) {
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
    // (The user's own is gone through in its order.)
    let to = |t: &&mut Trip| guide::to() == Some(place) && t.kind != Kind::Own;
    let Some(t) = trip.as_mut().filter(to) else {
        return false;
    };
    let Some(next) = t.best(&me, &t.left()).filter(|p| !grey.contains(p)) else {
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
        let p = &map::data().places[place];
        // (Of a circle, from its edge: it may be anywhere in it.)
        let circle = map::circles::vague(place);
        let away = far(&me, place) - circle.map_or(0.0, |r| r - NEAR);
        let stayed = circle.map_or(STAYED, |_| LOOKED);
        // (Not far over it, or under it.)
        let level =
            circle.is_some() || (p.z).is_none_or(|z| p.about || (z as f32 - me.z).abs() <= NEAR);
        if away <= NEAR && level {
            let since = *t.there.get_or_insert(now);
            t.was_there |= now.saturating_duration_since(since) >= stayed;
        } else {
            t.there = None;
        }
        // On the user's own a stop is enough where there is nothing to be had
        // (a shop, what is done already); what there is, is had or left.
        let own = t.kind == Kind::Own;
        let stop = own && (map::nothing_to_have(place) || checklist::place_had(place).done());
        if !t.was_there || away < LEFT && !stop || !own && !untold(place, config()) {
            return false;
        }
    }
    next(me, place, Behind::Passed);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Against every order there is, of a few; and never longer than always
    /// to the nearest, of more.
    #[test]
    fn a_tour_in_order_is_the_shortest() {
        let long = |way: &[usize], at: &[(f32, f32)]| {
            let mut here = (0.0, 0.0);
            let mut all = 0.0f32;
            for &i in way {
                all += (at[i].0 - here.0).hypot(at[i].1 - here.1);
                here = at[i];
            }
            all
        };
        fn every(way: &mut Vec<usize>, n: usize, out: &mut dyn FnMut(&[usize])) {
            if way.len() == n {
                return out(way);
            }
            for i in 0..n {
                if !way.contains(&i) {
                    way.push(i);
                    every(way, n, out);
                    way.pop();
                }
            }
        }
        let mut seed = 7u32;
        let mut some = || {
            seed = seed.wrapping_mul(1_103_515_245).wrapping_add(12345);
            (seed >> 16) as f32 % 1000.0 - 500.0
        };
        let mut nearly = 0;
        for _ in 0..40 {
            let at: Vec<(f32, f32)> = (0..7).map(|_| (some(), some())).collect();
            let all: Vec<usize> = (0..7).collect();
            let way = shortest((0.0, 0.0), &all, |p| at[p]);
            let mut sorted = way.clone();
            sorted.sort_unstable();
            assert_eq!(sorted, all);
            let mut best = f32::MAX;
            every(&mut Vec::new(), 7, &mut |w| best = best.min(long(w, &at)));
            assert!(
                long(&way, &at) <= best * 1.05,
                "{way:?} {} {best} {at:?}",
                long(&way, &at)
            );
            nearly += usize::from(long(&way, &at) > best + 0.5);
        }
        assert!(nearly <= 2, "{nearly}");
        // As long a tour as there is.
        let at: Vec<(f32, f32)> = (0..20).map(|_| (some(), some())).collect();
        let all: Vec<usize> = (0..20).collect();
        let way = shortest((0.0, 0.0), &all, |p| at[p]);
        let mut nearest = Vec::new();
        let mut here = (0.0f32, 0.0f32);
        while nearest.len() < 20 {
            let far = |&i: &usize| (at[i].0 - here.0).hypot(at[i].1 - here.1);
            let left = all.iter().copied().filter(|i| !nearest.contains(i));
            let next = left.min_by(|a, b| far(a).total_cmp(&far(b))).unwrap();
            here = at[next];
            nearest.push(next);
        }
        assert!(long(&way, &at) <= long(&nearest, &at));
        assert!(shortest((0.0, 0.0), &[], |_| (0.0, 0.0)).is_empty());
    }
}
