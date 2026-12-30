//! The player taken to a place at once (the cheat `teleport`, off until it
//! is switched on): held still there while the ground loads, then put where
//! one can stand. At a thing to pick up that is right beside it; else
//! somewhere near, out in the open, on even ground, with nothing overhead
//! nor at the sides.
//!
//! As with the destination (`straight`) the game is asked by its functions
//! for scripts, which are of one build of it (1.0.2.1), called only where
//! their code is, byte for byte, the one known, on the game's own thread.
//! Should no such spot be found, the player is put back where they were.

use std::cell::Cell;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::Teleport;

use crate::straight::{ask, known};

const PLAYER: usize = 0x450_13e0;
const PLAYING: usize = 0x450_3310;
const SWITCHING: usize = 0x445_fe00;
const PLACE: usize = 0x3c0_9d00;
const PUT: usize = 0x3c1_36d0;
const TURN: usize = 0x3c1_3b80;
const HOLD: usize = 0x3c0_8a00;
const DROP_ALL: usize = 0x44b_d5c0;
const LOAD: usize = 0x446_9e80;
const LOADED: usize = 0x3c0_ce60;
const GROUND: usize = 0x3e8_5910;
const WATER: usize = 0x4a8_79a0;
const INSIDE: usize = 0x3e8_5d40;
const PROBE: usize = 0x446_2e00;
const PROBED: usize = 0x445_f390;
const SAFE: usize = 0x4bc_e580;
/// Where in the image each is, how long, and what `sum` makes of its code.
const CODE: [(usize, usize, u64); 16] = [
    (PLAYER, 0x5e, 0x6e28_424b_f2a5_31c8),
    (PLAYING, 0x52, 0x5a4a_9251_6e79_c6fb),
    (SWITCHING, 0x4d, 0x1364_6d6a_30f1_83cf),
    (PLACE, 0x71, 0x0081_d687_43fb_a0e2),
    (PUT, 0x88, 0x20e1_f963_f679_5695),
    (TURN, 0x58, 0x04c6_2df0_8cce_7999),
    (HOLD, 0x5a, 0x1a1b_a764_91b9_c7d1),
    (DROP_ALL, 0x62, 0xb667_4422_f337_5bb3),
    (LOAD, 0x53, 0xa2e8_6506_cda4_f5d3),
    (LOADED, 0x5d, 0x3bfb_3164_4bff_dbff),
    (GROUND, 0x4d, 0xf889_523a_6bd7_e874),
    (WATER, 0x61, 0x299b_bd69_cc9b_60d3),
    (INSIDE, 0x5c, 0x39b6_2fb1_0c85_5e05),
    (PROBE, 0x86, 0x032f_42a7_a5e9_d170),
    (PROBED, 0x6f, 0x8f0c_0ae6_671b_6348),
    (SAFE, 0x6c, 0xf872_df60_9455_1e65),
];

/// The ground is looked at so often, and waited for so long.
const EVERY: Duration = Duration::from_millis(60);
const LONGEST: Duration = Duration::from_secs(8);
/// How long nothing is seen under the player before they are put higher.
const HIGHER: Duration = Duration::from_millis(1_300);
/// How long the player is held where they are put, for the game to see it.
const SETTLES: Duration = Duration::from_millis(150);

type At = [f32; 3];
type Entity = [u64; 2];

struct State {
    wanted: Option<Teleport>,
    going: Option<Going>,
}

/// The player is on the way.
#[derive(Clone, Copy)]
struct Going {
    to: Teleport,
    from: At,
    /// About how high it is there, once that is known.
    z: Option<f32>,
    since: Instant,
    next: Instant,
    /// How high the ground was as last looked at, and how often it was so.
    ground: Option<f32>,
    same: u8,
    /// So many times they were put higher, where it is not known how high.
    higher: u32,
    /// They were put where they are to be: let go then.
    put: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    wanted: None,
    going: None,
});
/// Something is to be done on the game's thread (as cheap as a load).
static WAITS: AtomicBool = AtomicBool::new(false);
/// 0: not looked yet, 1: it can be asked, 2: not in this game.
static CAN: AtomicU8 = AtomicU8::new(0);
/// The player's destination on the game's map, as last seen, and when it is
/// looked at again.
static GOAL: Mutex<(Option<(f32, f32)>, Option<Instant>)> = Mutex::new((None, None));

/// Whether the player can be taken elsewhere.
pub fn can() -> bool {
    match CAN.load(Ordering::Acquire) {
        0 => {
            let image = crate::here::image();
            if image == 0 {
                return false;
            }
            let can = known(image, &CODE);
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "taking the player elsewhere");
            can
        }
        can => can == 1,
    }
}

/// The player is to be taken there, once the game goes on.
pub fn want(to: Teleport) {
    let fine = to.x.is_finite() && to.y.is_finite() && to.z.is_none_or(f32::is_finite);
    if fine && can() {
        let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
        s.wanted = Some(to);
        WAITS.store(true, Ordering::Release);
    }
}

/// Where the destination on the game's map is.
pub fn goal() -> Option<(f32, f32)> {
    GOAL.lock().unwrap_or_else(PoisonError::into_inner).0
}

/// What is asked about a spot, for the search (the tests have a world of
/// their own).
trait World {
    /// How high the ground under it is, and how much of its slope goes up.
    fn ground(&self, at: At) -> Option<(f32, f32)>;
    fn water(&self, at: At) -> Option<f32>;
    fn inside(&self, at: At) -> bool;
    /// Something is between the two.
    fn blocked(&self, a: At, b: At) -> bool;
    /// Where the game itself would put someone near.
    fn safe(&self, at: At) -> Vec<At>;
}

/// The ground at `x`, `y` where a person can stand, looked for from `up` over
/// `z`.
fn stands(w: &impl World, [x, y, z]: At, up: f32) -> Option<At> {
    let (g, even) = w.ground([x, y, z + up])?;
    if (g - z).abs() > 6.0 || even < 0.72 {
        return None;
    }
    if w.water([x, y, g + 1.0]).is_some_and(|h| h > g + 0.7) {
        return None;
    }
    // (No ledge or roof between the feet and the head.)
    let (over, _) = w.ground([x, y, g + 2.1])?;
    if (over - g).abs() > 0.25 || w.blocked([x, y, g + 0.4], [x, y, g + 2.0]) {
        return None;
    }
    let free = (0..8).all(|i| {
        let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
        [0.6, 1.5].iter().all(|up| {
            let side = [x + c * 0.5, y + s * 0.5, g + up];
            !w.blocked([x, y, g + up], side)
        })
    });
    free.then_some([x, y, g])
}

/// Nothing is built over it.
fn under_the_sky(w: &impl World, [x, y, z]: At) -> bool {
    (w.ground([x, y, z + 200.0])).is_some_and(|(g, _)| (g - z).abs() < 0.5)
}

/// How high the street is where `roof` is a building's: what its walls stand
/// on, most ways from there. As high as it is itself where it is none.
fn street(w: &impl World, roof: At) -> f32 {
    const WALL: f32 = 2.4;
    let mut feet: Vec<f32> = (0..8)
        .filter_map(|i| {
            let (s, c) = (i as f32 * std::f32::consts::FRAC_PI_4).sin_cos();
            let mut last = roof[2];
            (1..=30).find_map(|step| {
                let (x, y) = (roof[0] + c * step as f32, roof[1] + s * step as f32);
                let (g, _) = w.ground([x, y, roof[2] + 30.0])?;
                let wall = last - g > WALL && roof[2] - g > WALL;
                last = g;
                let dry = w.water([x, y, g + 1.0]).is_none_or(|h| h < g);
                (wall && dry).then_some(g)
            })
        })
        .collect();
    feet.sort_by(f32::total_cmp);
    // (The middle one: a wall's foot may be on a lower roof.)
    if feet.len() < 5 {
        roof[2]
    } else {
        feet[feet.len() / 2]
    }
}

/// The spots around `at`, `n` on each circle.
fn around(at: At, circles: &[f32], n: usize) -> impl Iterator<Item = At> {
    circles.iter().flat_map(move |&r| {
        (0..n).map(move |i| {
            let (s, c) = (i as f32 * std::f32::consts::TAU / n as f32).sin_cos();
            [at[0] + c * r, at[1] + s * r, at[2]]
        })
    })
}

/// Where the player is put for a thing at `at` (`close`), or beside a place
/// there: their feet.
fn spot(w: &impl World, at: At, close: bool) -> Option<At> {
    if close {
        let right_there = std::iter::once(at).chain(around(at, &[0.8, 1.3, 2.0, 3.0], 12));
        if let Some(s) = right_there.into_iter().find_map(|s| stands(w, s, 0.9)) {
            return Some(s);
        }
        // Under water: there itself.
        if (w.water([at[0], at[1], at[2] + 1.0])).is_some_and(|h| h > at[2] + 1.0) {
            return Some(at);
        }
    }
    let near = |s: &At| (s[0] - at[0]).hypot(s[1] - at[1]) < 45.0 && (s[2] - at[2]).abs() < 7.0;
    let circles = [2.5, 4.0, 6.0, 9.0, 13.0, 18.0, 25.0, 34.0];
    let spots = (w.safe(at).into_iter().filter(near))
        .map(|s| (s, 0.9))
        .chain(around(at, &circles, 16).map(|s| (s, 2.0)));
    // The nearest out in the open, as high as the place itself; else the
    // nearest of the next best.
    let mut best: Option<(u8, At)> = None;
    for (s, up) in spots {
        let Some(s) = stands(w, s, up) else {
            continue;
        };
        // (What counts as a building's inside reaches over its roof and
        // yard, and a race track's over all of it.)
        let within = w.inside([s[0], s[1], s[2] + 1.0]);
        let as_high = (s[2] - at[2]).abs() < 2.5;
        let worse = match (under_the_sky(w, s), within, as_high) {
            (true, false, true) => return Some(s),
            (true, true, true) => 1,
            (true, false, false) => 2,
            (true, true, false) => 3,
            (false, false, _) => 4,
            (false, true, _) => continue,
        };
        if best.is_none_or(|b| worse < b.0) {
            best = Some((worse, s));
        }
    }
    // (A house without a way in has floors too: nothing for one who came down
    // from the air.)
    let floor =
        (w.ground([at[0], at[1], at[2] + 2.0])).is_some_and(|(g, _)| (g - at[2]).abs() < 6.0);
    if let Some((_, s)) = best.filter(|b| b.0 < 4 || floor) {
        return Some(s);
    }
    // Out on the water: at its top.
    if let Some(h) = w.water([at[0], at[1], at[2] + 1.0]) {
        return Some([at[0], at[1], h - 1.0]);
    }
    // Up in the air or far within a building: the nearest out in the open,
    // however far down.
    let rings = [3.0, 6.0, 10.0, 15.0, 21.0, 28.0, 36.0, 45.0, 55.0];
    std::iter::once(at)
        .chain(around(at, &rings, 16))
        .find_map(|[x, y, z]| {
            let (g, _) = w.ground([x, y, z + 2.0])?;
            let there = [x, y, g];
            under_the_sky(w, there)
                .then(|| stands(w, there, 2.0))
                .flatten()
        })
}

/// The game itself, on its own thread.
struct Game {
    me: Entity,
    /// So many more probes, at the most.
    left: Cell<u32>,
}

fn word(v: f32) -> u64 {
    u64::from(v.to_bits())
}

/// A point as those functions take it: two words.
fn point([x, y, z]: At) -> [u64; 2] {
    [word(x) | word(y) << 32, word(z)]
}

fn one(bits: u64) -> f32 {
    f32::from_bits(bits as u32)
}

fn yes(got: [u64; 4]) -> bool {
    got[0] & 0xff != 0
}

/// Room for what a function gives back by a pointer.
#[repr(C, align(32))]
struct Room([f32; 8]);

impl Room {
    fn new() -> Room {
        Room([0.0; 8])
    }
    fn at(&mut self) -> u64 {
        self.0.as_mut_ptr() as u64
    }
    fn point(&self) -> Option<At> {
        let p = [self.0[0], self.0[1], self.0[2]];
        p.iter().all(|v| v.is_finite()).then_some(p)
    }
}

/// Calls one of `CODE`.
fn call(at: usize, with: &[u64]) -> [u64; 4] {
    // SAFETY: only used once `can` said its code is the one known, and on the
    // game's thread (`on_the_games_thread`).
    unsafe { ask(at, with) }
}

impl Game {
    /// Who the player is, if they are there to be moved.
    fn now() -> Option<Game> {
        if !yes(call(PLAYING, &[0])) || yes(call(SWITCHING, &[])) {
            return None;
        }
        let me = call(PLAYER, &[0]);
        (me[0] != 0).then_some(Game {
            me: [me[0], me[1]],
            left: Cell::new(0),
        })
    }
    fn place(&self) -> Option<At> {
        let p = call(PLACE, &[self.me[0], self.me[1], 0]);
        let at = [one(p[0]), one(p[0] >> 32), one(p[1])];
        at.iter().all(|v| v.is_finite()).then_some(at)
    }
    fn put(&self, at: At) {
        let [a, b] = point(at);
        call(PUT, &[self.me[0], self.me[1], a, b, 0, 0, 0, word(-1.0)]);
        call(LOAD, &[a, b]);
    }
    fn hold(&self, on: bool) {
        call(HOLD, &[self.me[0], self.me[1], u64::from(on)]);
    }
    fn loaded(&self) -> bool {
        yes(call(LOADED, &self.me))
    }
}

impl World for Game {
    fn ground(&self, at: At) -> Option<(f32, f32)> {
        let ([a, b], mut z, mut way) = (point(at), Room::new(), Room::new());
        let got = yes(call(GROUND, &[a, b, z.at(), way.at()]));
        (got && z.0[0].is_finite()).then_some((z.0[0], way.0[2]))
    }
    fn water(&self, at: At) -> Option<f32> {
        let ([a, b], mut z) = (point(at), Room::new());
        (yes(call(WATER, &[a, b, z.at()])) && z.0[0].is_finite()).then_some(z.0[0])
    }
    fn inside(&self, at: At) -> bool {
        call(INSIDE, &point(at))[0] as u32 != 0
    }
    fn blocked(&self, a: At, b: At) -> bool {
        let Some(left) = self.left.get().checked_sub(1) else {
            return true;
        };
        self.left.set(left);
        let ([a0, a1], [b0, b1]) = (point(a), point(b));
        // (The ground and what is built, vehicles, things, plants.)
        let what = 1 | 2 | 16 | 256;
        let probe = call(PROBE, &[a0, a1, b0, b1, what, self.me[0], self.me[1], 7])[0];
        let (mut hit, mut end, mut way, mut of) =
            (Room::new(), Room::new(), Room::new(), Room::new());
        let with = [probe, hit.at(), end.at(), way.at(), of.at(), 0];
        call(PROBED, &with);
        hit.0[0].to_bits() != 0
    }
    fn safe(&self, at: At) -> Vec<At> {
        let [a, b] = point(at);
        ([12, 8, 0].into_iter())
            .filter_map(|flags| {
                let mut out = Room::new();
                let got = yes(call(SAFE, &[a, b, 0, out.at(), flags]));
                got.then(|| out.point()).flatten()
            })
            .collect()
    }
}

/// Whether a save is played: the world is there, and has been for a while.
pub fn in_play() -> bool {
    crate::here::here().is_some() && crate::pause::played_ms().is_some_and(|ms| ms > 3_000)
}

/// On the game's thread, where it asks for its pad or keys, the game going
/// on.
pub fn on_the_games_thread() {
    let now = Instant::now();
    {
        let mut g = GOAL.lock().unwrap_or_else(PoisonError::into_inner);
        if g.1.is_none_or(|next| now >= next) {
            let on = larp_achievements::teleports_on() && can();
            // (With no one to go there, as while a save loads, the game asked
            // for it would stop.)
            let there = on && in_play() && Game::now().is_some();
            let goal = there.then(crate::straight::destination).flatten();
            *g = (goal, Some(now + Duration::from_millis(500)));
        }
    }
    if !WAITS.load(Ordering::Acquire) || !can() || !in_play() {
        return;
    }
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if s.going.is_some_and(|g| now < g.next) {
        return;
    }
    let game = Game::now();
    match (game, s.going, s.wanted) {
        (Some(game), None, Some(to)) => {
            s.wanted = None;
            s.going = begins(&game, to, now);
        }
        (Some(game), Some(going), _) => s.going = goes_on(&game, going, now),
        // (Dead or gone on the way: not held any more, being another then.)
        (None, _, _) => (s.going, s.wanted) = (None, None),
        (Some(_), None, None) => {}
    }
    let waits = s.going.is_some() || s.wanted.is_some();
    WAITS.store(waits, Ordering::Release);
}

fn begins(game: &Game, to: Teleport, now: Instant) -> Option<Going> {
    let from = game.place()?;
    // Out of a vehicle too.
    call(DROP_ALL, &[game.me[0], game.me[1], 0, 1]);
    game.hold(true);
    game.put([to.x, to.y, to.z.unwrap_or(60.0) + 1.5]);
    tracing::info!(?to, "the player is taken elsewhere");
    Some(Going {
        to,
        from,
        z: to.z,
        since: now,
        next: now + Duration::from_millis(400),
        ground: None,
        same: 0,
        higher: 0,
        put: None,
    })
}

fn goes_on(game: &Game, mut g: Going, now: Instant) -> Option<Going> {
    if g.put.is_some() {
        game.hold(false);
        #[cfg(feature = "pilot")]
        after(g.to);
        return None;
    }
    g.next = now + EVERY;
    let at = [g.to.x, g.to.y, g.z.unwrap_or(60.0)];
    let from = if g.z.is_some() { at[2] + 30.0 } else { 900.0 };
    let ground = game.ground([at[0], at[1], from]).map(|g| g.0);
    if g.z.is_none() && ground.is_none() && now - g.since > HIGHER * (g.higher + 1) {
        // Not under a mountain: what is there loads around the player.
        g.higher += 1;
        game.put([at[0], at[1], 60.0 + 110.0 * g.higher as f32]);
    }
    let still = |a: f32| ground.is_some_and(|b| (a - b).abs() < 0.05);
    g.same = if g.ground.is_some_and(still) {
        g.same + 1
    } else {
        0
    };
    g.ground = ground;
    let late = now - g.since > LONGEST;
    if !late && (g.same < 6 || !game.loaded()) {
        return Some(g);
    }
    if g.z.is_none() && !late {
        // Now down to the ground, for what is around there to load too.
        // (Not on the roof of a tower.)
        let ground = ground?;
        let known = g.to.street.filter(|s| ground > s + 12.0);
        g.z = Some(known.unwrap_or_else(|| street(game, [at[0], at[1], ground])));
        g.same = 0;
        game.put([at[0], at[1], g.z? + 1.5]);
        return Some(g);
    }
    game.left.set(9_000);
    let found = spot(game, at, g.to.close);
    if found.is_none() && !late {
        // (Not all of it is there yet.)
        g.next = now + Duration::from_millis(500);
        return Some(g);
    }
    #[cfg(feature = "pilot")]
    if found.is_none() {
        why(game, at);
    }
    let took = now.elapsed().as_millis() as u64;
    tracing::info!(?found, late, took, "where the player is put");
    let (x, y, feet) = match found {
        Some([x, y, z]) => (x, y, z),
        None => (g.from[0], g.from[1], g.from[2] - 1.0),
    };
    game.put([x, y, feet + 1.02]);
    if found.is_some() && (x, y) != (g.to.x, g.to.y) {
        // They look at it.
        let turn = (x - g.to.x).atan2(g.to.y - y).to_degrees();
        call(TURN, &[game.me[0], game.me[1], word(turn)]);
    }
    g.put = Some(now);
    g.next = now + SETTLES;
    Some(g)
}

/// For the pilot: what is at the spots around, where none would do.
#[cfg(feature = "pilot")]
fn why(game: &Game, at: At) {
    game.left.set(7_000);
    for s in std::iter::once(at).chain(around(at, &[4.0, 13.0, 25.0], 6)) {
        let from = |up: f32| game.ground([s[0], s[1], s[2] + up]);
        let (low, high) = (from(2.0), from(200.0));
        let g = low.map_or(0.0, |g| g.0);
        let over = game.ground([s[0], s[1], g + 2.1]).map(|g| g.0);
        let (water, inside) = (
            game.water([s[0], s[1], g + 1.0]),
            game.inside([s[0], s[1], g + 1.0]),
        );
        let column = game.blocked([s[0], s[1], g + 0.4], [s[0], s[1], g + 2.0]);
        let (x, y) = (s[0], s[1]);
        tracing::info!(x, y, ?low, ?high, ?over, ?water, inside, column, "WHY");
    }
    tracing::info!(safe = ?game.safe(at), "WHY {at:?}");
}

/// For the pilot: where they are two seconds later.
#[cfg(feature = "pilot")]
fn after(to: Teleport) {
    std::thread::spawn(move || {
        let begun = crate::here::here();
        std::thread::sleep(Duration::from_millis(2_200));
        if let Some((a, b)) = begun.zip(crate::here::here()) {
            let far = (b.x - to.x).hypot(b.y - to.y);
            let moved = (b.x - a.x).hypot(b.y - a.y);
            let (fell, off) = (a.z - b.z, to.z.map(|z| b.z - z));
            tracing::info!(far, moved, fell, ?off, "TPEND {to:?}");
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Even ground at 10, water at 9.5 west of 0, a house from 20 to 40
    /// (its floor at 10, its
    /// roof at 14), and a wall along y = 0.4 from 100 on.
    struct Made;
    impl World for Made {
        fn ground(&self, [x, _, z]: At) -> Option<(f32, f32)> {
            let roof = (20.0..40.0).contains(&x) && z > 14.0;
            let g = match x {
                ..0.0 => 2.0,
                _ if roof => 14.0,
                _ => 10.0,
            };
            (z > g).then_some((g, 1.0))
        }
        fn water(&self, at: At) -> Option<f32> {
            (at[0] < 0.0).then_some(9.5)
        }
        fn inside(&self, at: At) -> bool {
            (20.0..40.0).contains(&at[0])
        }
        fn blocked(&self, a: At, b: At) -> bool {
            a[0] > 100.0 && (a[1] < 0.4) != (b[1] < 0.4)
        }
        fn safe(&self, _: At) -> Vec<At> {
            Vec::new()
        }
    }

    #[test]
    fn a_thing_is_right_there_and_a_place_beside() {
        let far = |a: At, b: At| (a[0] - b[0]).hypot(a[1] - b[1]);
        let thing = [10.0, 5.0, 10.3];
        assert_eq!(spot(&Made, thing, true), Some([10.0, 5.0, 10.0]));
        let beside = spot(&Made, thing, false).unwrap();
        assert!((far(beside, thing) - 2.5).abs() < 0.01);
        // In a house: the thing there, the place out in front of it.
        let within = [30.0, 5.0, 10.0];
        assert_eq!(spot(&Made, within, true), Some(within));
        let out = spot(&Made, within, false).unwrap();
        assert!(!Made.inside(out) && far(out, within) < 14.0);
        // By a wall: not in it.
        let wall = [120.0, 0.3, 10.0];
        let s = spot(&Made, wall, true).unwrap();
        assert!((s[1] - 0.4).abs() >= 0.5 && far(s, wall) < 1.4, "{s:?}");
        // Under water, and out on it.
        let deep = [-80.0, 0.0, 2.0];
        assert_eq!(spot(&Made, deep, true), Some(deep));
        assert_eq!(spot(&Made, deep, false), Some([-80.0, 0.0, 8.5]));
        // The roof's street, and the even ground's.
        let house = |z| street(&Made, [30.0, 5.0, z]);
        assert_eq!((house(14.0), street(&Made, thing)), (10.0, 10.3));
        // Up in the air: down on the ground.
        let down = spot(&Made, [10.0, 5.0, 80.0], false).unwrap();
        assert!(down[2] == 10.0 && far(down, [10.0, 5.0, 80.0]) < 0.01);
        // Under it all: nowhere to stand.
        assert_eq!(spot(&Made, [10.0, 5.0, -80.0], false), None);
    }

    #[test]
    fn nothing_is_asked_of_another_game() {
        want(Teleport {
            x: 1.0,
            y: 2.0,
            z: None,
            street: None,
            close: false,
        });
        on_the_games_thread();
        assert!(!can() && goal().is_none());
        assert_eq!(point([1.0, 2.0, 3.0])[1], word(3.0));
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn they_are_in_the_games_file() {
        crate::straight::in_the_games_file(&CODE);
    }
}
