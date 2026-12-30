//! "Better GPS", as far as the game does it (`larp_achievements::Gps`): how
//! near its minimap is, by which roads its way to the destination goes,
//! arrows on the road along that way, and the vehicle's turn signals.
//!
//! As with the destination (`straight`) all of it is for one build of the
//! game (1.0.2.1), and nothing is called or changed unless the code of what
//! is used is, byte for byte, the one known; on the game's own thread where
//! that asks for its pad or its keys. While all of it is switched off
//! nothing is read or asked.

#[path = "gps/arrows.rs"]
mod arrows;
#[path = "gps/route.rs"]
mod route;
#[path = "gps/way.rs"]
mod way;

use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::time::{Duration, Instant};

use larp_achievements::Gps;

use crate::input::{read_into, read_u32, read_u64};
use crate::straight::{ask, known};

/// The functions as the game's scripts call them: who the player is, by
/// their number; the vehicle someone is in, and who sits where in it; where
/// a thing is, how fast it goes; the ground under a point; a vehicle's turn
/// signals; and of one of the ways the game plans (`way`), whether it is
/// there and whether it is being looked for.
const PLAYER: usize = 0x450_13e0;
const VEHICLE: usize = 0x4bf_5050;
const SEAT: usize = 0x4a8_5110;
const PLACE: usize = 0x3c0_9d00;
const SPEED: usize = 0x3c0_a900;
const GROUND: usize = 0x3e8_5910;
const SIGNAL: usize = 0x4a9_38a0;
const HAS_WAY: usize = 0x3c0_d490;
const LOOKS_FOR_WAY: usize = 0x3c0_ee30;
/// And where in the image each is, how long, and what `sum` makes of it.
const CODE: [(usize, usize, u64); 9] = [
    (PLAYER, 0x5e, 0x6e28_424b_f2a5_31c8),
    (VEHICLE, 0x8b, 0xc6f5_2761_fb97_5c16),
    (SEAT, 0x6d, 0x2139_aa8a_7f96_6043),
    (PLACE, 0x71, 0x0081_d687_43fb_a0e2),
    (SPEED, 0x80, 0xa6ea_f890_2830_d6f0),
    (GROUND, 0x4d, 0xf889_523a_6bd7_e874),
    (SIGNAL, 0x62, 0x00d4_652c_c05d_0010),
    (HAS_WAY, 0x52, 0x8abb_d21e_082e_6218),
    (LOOKS_FOR_WAY, 0x52, 0x3719_99b0_b208_79c3),
];

/// The minimap; in it, how it is shown now: the first number of that is how
/// near it is.
const MINIMAP: usize = 0x74f_c260;
const SHOWN_AS: usize = 0x498;
/// It is one of these, or it is something else.
const NEARNESS: std::ops::Range<f32> = 0.5..100.0;

/// How often each is looked at.
const EACH: Duration = Duration::from_millis(60);
const ZOOM_EACH: Duration = Duration::from_millis(200);
const ROUTE_EACH: Duration = Duration::from_millis(250);
/// It takes no longer than this, or it is all left alone.
const SLOW: Duration = Duration::from_millis(8);
const SLOW_TIMES: u8 = 20;

/// 0: not looked yet, 1: it can be done, 2: not in this game.
static CAN: AtomicU8 = AtomicU8::new(0);
/// Something of ours is out there, to be taken back.
static OUT: AtomicBool = AtomicBool::new(false);

type At = [f32; 3];
/// What a script calls a thing by.
type Thing = [u64; 2];

struct State {
    looked: Option<Instant>,
    zoomed: Option<Instant>,
    routed: Option<Instant>,
    zoom: Zoom,
    route: route::Route,
    way: way::Way,
    arrows: arrows::Arrows,
    signal: Signal,
    slow: u8,
}

static STATE: Mutex<State> = Mutex::new(State {
    looked: None,
    zoomed: None,
    routed: None,
    zoom: Zoom { put: None },
    route: route::Route::new(),
    way: way::Way::new(),
    arrows: arrows::Arrows::new(),
    signal: Signal::new(),
    slow: 0,
});

/// Whether the game is the one known.
fn can() -> bool {
    match CAN.load(Ordering::Acquire) {
        0 => {
            let image = crate::here::image();
            if image == 0 {
                return false;
            }
            let can = known(image, &CODE);
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "changing the game's GPS");
            can
        }
        can => can == 1,
    }
}

fn give_up(why: &str) {
    tracing::warn!("the game's GPS is left alone from now on: {why}");
    CAN.store(2, Ordering::Release);
}

/// Each `every`: whether it is time again.
fn again(last: &mut Option<Instant>, now: Instant, every: Duration) -> bool {
    let time = last.is_none_or(|at| now.saturating_duration_since(at) >= every);
    if time {
        *last = Some(now);
    }
    time
}

fn one(bits: u64) -> f32 {
    f32::from_bits(bits as u32)
}

/// Whoever plays: where they are, and the vehicle they are in.
#[derive(Debug, Clone, Copy)]
struct Player {
    at: At,
    /// It, and whether they drive it.
    vehicle: Option<(Thing, bool)>,
}

impl Player {
    /// The vehicle, if they drive it.
    fn drives(&self) -> Option<Thing> {
        self.vehicle.filter(|v| v.1).map(|v| v.0)
    }
}

/// # Safety
/// As all below: the game's code is the one known (`can`), and this is its
/// thread.
unsafe fn player() -> Option<Player> {
    // SAFETY: as the caller has it.
    let call = |at: usize, with: &[u64]| unsafe { ask(at, with) };
    let me = call(PLAYER, &[0]);
    if me[0] == 0 {
        return None;
    }
    let p = call(PLACE, &[me[0], me[1], 0]);
    let at = [one(p[0]), one(p[0] >> 32), one(p[1])];
    let in_it = call(VEHICLE, &[me[0], me[1], 0]);
    let vehicle = (in_it[0] != 0).then(|| {
        let driver = call(SEAT, &[in_it[0], in_it[1], u64::from(-1i32 as u32)]);
        ([in_it[0], in_it[1]], driver[..2] == me[..2])
    });
    at.iter()
        .all(|v| v.is_finite())
        .then_some(Player { at, vehicle })
}

/// How near the minimap is, changed.
struct Zoom {
    /// Where the number is, the game's own, and what was put there.
    put: Option<(usize, f32, f32)>,
}

impl Zoom {
    /// It is to be so many percent of the game's own.
    fn set(&mut self, percent: u8) {
        let image = crate::here::image();
        let to = read_u64(image + MINIMAP)
            .filter(|&m| m > 0x1_0000)
            .and_then(|m| read_u64(m as usize + SHOWN_AS))
            .filter(|&c| c > 0x1_0000 && c.is_multiple_of(4))
            .map(|c| c as usize);
        let number = |at: usize| read_u32(at).map(f32::from_bits);
        if let Some((at, was, put)) = self.put {
            let now = number(at);
            let as_put = now == Some(put);
            if to == Some(at) && as_put && put == was * f32::from(percent) / 100.0 {
                return;
            }
            // (What is not ours any more is not touched.)
            if as_put {
                write(at, was);
            }
            self.put = None;
        }
        let Some(at) = to.filter(|_| percent != 100) else {
            return;
        };
        if let Some(was) = number(at).filter(|n| NEARNESS.contains(n)) {
            let put = was * f32::from(percent) / 100.0;
            write(at, put);
            self.put = Some((at, was, put));
            tracing::debug!(was, put, "the minimap");
        }
    }
}

/// Puts a number of the game's elsewhere. (It was just read there.)
fn write(at: usize, number: f32) {
    // SAFETY: readable a moment ago, aligned, and of what the game changes
    // itself, on its own thread.
    unsafe { crate::mem::write(at, number.to_bits()) };
}

/// The vehicle's turn signals.
struct Signal {
    /// Which one is on, on which vehicle, for which turn, and since when it
    /// was asked for last.
    on: Option<(way::Side, Thing, [f32; 2], Instant)>,
}

/// So long before a turn, and so far from it at the least and at the most
/// (metres), it goes on; and off again so far past it.
const BEFORE: f32 = 4.0;
const LEAST: f32 = 30.0;
const MOST: f32 = 150.0;
const PAST: f32 = 15.0;
/// So far from the way (metres) the player does not follow it.
const OFF_THE_WAY: f32 = 25.0;
/// It is asked for again as often: the game may have put it out.
const KEPT: Duration = Duration::from_millis(500);

impl Signal {
    const fn new() -> Signal {
        Signal { on: None }
    }

    /// The turn it is for, `along` the way with these `turns`, at `speed`.
    fn turn(
        &self,
        turns: &[way::Turn],
        (at, along, off): ([f32; 2], f32, f32),
        speed: f32,
    ) -> Option<(way::Side, [f32; 2])> {
        if off > OFF_THE_WAY {
            return None;
        }
        let far = |a: [f32; 2], b: [f32; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
        let next = turns.iter().find(|t| t.along >= along);
        if let Some((side, _, of, _)) = self.on {
            let same = next.is_some_and(|t| t.side == side && far(t.at, of) < 10.0);
            if same || far(at, of) < PAST {
                return Some((side, of));
            }
        }
        next.filter(|t| t.along - along <= (speed * BEFORE).clamp(LEAST, MOST))
            .map(|t| (t.side, t.at))
    }

    /// # Safety
    /// As [`player`].
    unsafe fn set(&mut self, to: Option<(way::Side, [f32; 2])>, vehicle: Thing, now: Instant) {
        // SAFETY: as the caller has it.
        let light = |v: Thing, side: way::Side, on: bool| unsafe {
            let left = u64::from(side == way::Side::Left);
            ask(SIGNAL, &[v[0], v[1], left, u64::from(on)])
        };
        if let Some((side, v, ..)) = self.on
            && (v != vehicle || to.is_none_or(|t| t.0 != side))
        {
            light(v, side, false);
            self.on = None;
        }
        let Some((side, of)) = to else {
            return;
        };
        let asked = match self.on {
            Some((.., at)) if now.saturating_duration_since(at) < KEPT => at,
            _ => {
                light(vehicle, side, true);
                now
            }
        };
        if self.on.is_none() {
            tracing::debug!(?side, "a turn signal");
        }
        self.on = Some((side, vehicle, of, asked));
    }
}

impl State {
    /// # Safety
    /// As [`player`].
    unsafe fn look(&mut self, gps: &Gps, now: Instant) {
        // SAFETY: as the caller has it, all of it.
        unsafe {
            let player = player();
            if again(&mut self.zoomed, now, ZOOM_EACH)
                && let Some(p) = &player
            {
                self.zoom.set(if p.vehicle.is_some() {
                    gps.in_vehicle
                } else {
                    gps.on_foot
                });
            }
            let drives = player.as_ref().and_then(Player::drives);
            if again(&mut self.routed, now, ROUTE_EACH) {
                self.route.look(gps, drives.is_some(), now);
            }
            let follows = drives.filter(|_| gps.arrows || gps.signals);
            let Some((vehicle, p)) = follows.zip(player) else {
                self.arrows.take_all();
                if let Some((_, v, ..)) = self.signal.on {
                    self.signal.set(None, v, now);
                }
                return;
            };
            self.way.read(now);
            let (along, off) = self.way.nearest(p.at).unwrap_or((0.0, f32::MAX));
            if gps.arrows {
                self.arrows
                    .lay(&self.way, p.at, (along, off), gps.arrow_color, now);
            } else {
                self.arrows.take_all();
            }
            let turn = gps.signals.then(|| {
                let speed = one(ask(SPEED, &[vehicle[0], vehicle[1], 0, 0])[0]);
                let at = [p.at[0], p.at[1]];
                self.signal
                    .turn(&self.way.turns, (at, along, off), speed.max(0.0))
            });
            self.signal.set(turn.flatten(), vehicle, now);
        }
    }

    /// Whether something of ours is out there.
    fn out(&self) -> bool {
        self.zoom.put.is_some()
            || self.signal.on.is_some()
            || self.arrows.out()
            || self.route.changed()
    }
}

/// On the game's thread, where it asks for its pad or its keys.
pub fn on_the_games_thread() {
    let gps = larp_achievements::gps();
    #[cfg(feature = "pilot")]
    let gps = TRIED.try_lock().ok().and_then(|t| *t).unwrap_or(gps);
    let wanted = gps.for_the_game();
    if !wanted && !OUT.load(Ordering::Acquire) || !can() {
        return;
    }
    // (On the game's thread nothing is waited for.)
    let Ok(mut s) = STATE.try_lock() else {
        return;
    };
    let now = Instant::now();
    if !again(&mut s.looked, now, EACH) {
        return;
    }
    // SAFETY: known (`can`), and this is the game's thread.
    unsafe { s.look(&gps, now) };
    OUT.store(s.out(), Ordering::Release);
    let took = now.elapsed();
    #[cfg(feature = "pilot")]
    pilot(&s, took);
    if took > SLOW {
        s.slow += 1;
        if s.slow > SLOW_TIMES {
            // SAFETY: as above.
            unsafe { s.look(&Gps::OFF, now) };
            give_up("it takes too long");
        }
    }
}

#[cfg(feature = "pilot")]
static TRIED: Mutex<Option<Gps>> = Mutex::new(None);

/// For the pilot: as if it were set so.
#[cfg(feature = "pilot")]
pub fn try_it(gps: Gps) {
    if let Ok(mut tried) = TRIED.lock() {
        *tried = Some(gps);
    }
}

/// For the pilot: the points of the way.
#[cfg(feature = "pilot")]
pub fn way_now() -> String {
    use std::fmt::Write as _;
    let s = STATE
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    s.way.points.iter().fold(String::new(), |mut out, (at, _)| {
        let _ = writeln!(out, "{:.1} {:.1} {:.1}", at[0], at[1], at[2]);
        out
    })
}

/// For the pilot: how it stands, in the log.
#[cfg(feature = "pilot")]
fn pilot(s: &State, took: Duration) {
    static LAST: Mutex<Option<(Instant, Duration, u32)>> = Mutex::new(None);
    let mut last = LAST
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let (at, most, n) = last.get_or_insert((Instant::now(), Duration::ZERO, 0));
    (*most, *n) = ((*most).max(took), *n + 1);
    if at.elapsed() < Duration::from_secs(2) {
        return;
    }
    tracing::info!(
        "GPS zoom {:?} route {:?} way {} arrows {} signal {:?} most {most:?} of {n}",
        s.zoom.put.map(|p| (p.1, p.2)),
        s.route,
        s.way,
        s.arrows.count(),
        s.signal.on.map(|o| o.0),
    );
    *last = None;
}

#[cfg(test)]
mod tests {
    use super::*;
    use way::{Side, Turn};

    #[test]
    fn nothing_is_done_to_another_game() {
        assert!(!known(0, &CODE));
        on_the_games_thread();
        assert!(!OUT.load(Ordering::Acquire));
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn it_is_in_the_games_file() {
        crate::straight::in_the_games_file(&CODE);
        crate::straight::in_the_games_file(&route::CODE);
        crate::straight::in_the_games_file(&arrows::CODE);
    }

    #[test]
    fn a_signal_goes_on_before_a_turn_and_off_after_it() {
        let turn = |along: f32, side| Turn {
            at: [along, 0.0],
            along,
            side,
        };
        let turns = [turn(100.0, Side::Left), turn(300.0, Side::Right)];
        let mut s = Signal::new();
        let at = |x: f32| ([x, 0.0], x, 1.0);
        // At 10 m/s from 40 m on; standing, from 30 m.
        assert_eq!(s.turn(&turns, at(50.0), 10.0), None);
        let left = Some((Side::Left, [100.0, 0.0]));
        assert_eq!(s.turn(&turns, at(61.0), 10.0), left);
        assert_eq!(s.turn(&turns, at(61.0), 0.0), None);
        assert_eq!(s.turn(&turns, at(71.0), 0.0), left);
        // On, it stays: slower before it, and until past it.
        s.on = Some((Side::Left, [1, 0], [100.0, 0.0], Instant::now()));
        assert_eq!(s.turn(&turns, at(61.0), 0.0), left);
        assert_eq!(s.turn(&turns, at(110.0), 5.0), left);
        assert_eq!(s.turn(&turns, at(120.0), 5.0), None);
        // Off the way there is none.
        assert_eq!(s.turn(&turns, ([90.0, 40.0], 90.0, 40.0), 10.0), None);
    }
}
