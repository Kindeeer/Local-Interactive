//! The things right around the player, asked of the game while they are near
//! a loot box, a Scoop or a safe that is not ticked yet: where each is, what
//! it looks like, how it is turned and whether it was emptied. What that
//! means is `larp_achievements::loot_seen`'s.
//!
//! The game has functions for its scripts that tell so. As with the
//! destination (`straight`) they are of one build of the game (1.0.2.1),
//! called only where their code is, byte for byte, the one known, on the
//! game's own thread where that asks for its pad or its keys; nothing of the
//! game's is changed.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::Thing;

use crate::straight::{ask, known};

/// The functions as the game's scripts call them: who the player is, by
/// their number (the one that takes none is often another mod's to begin
/// with, and its code not the one known then); where a
/// thing is, how it is turned, what it looks like, whether it was emptied,
/// and whether it is there. And two of the game's own that those for its
/// scripts are made of: what gathers the things near a point, and what makes
/// of one what a script calls it by. (A script's list of them is the
/// script's, and none runs where this is asked: the game would stop.)
const PLAYER: usize = 0x450_13e0;
const PLACE: usize = 0x3c0_9d00;
const HEADING: usize = 0x3c0_9ed0;
const MODEL: usize = 0x3c0_a460;
const EMPTIED: usize = 0x3c0_de70;
const THERE: usize = 0x3c0_7510;
const GATHER: usize = 0xd7_8c40;
const REFER: usize = 0x2a_6520;
/// Where in the image each is, how long, and what `sum` makes of its code.
const CODE: [(usize, usize, u64); 10] = [
    (PLAYER, 0x5e, 0x6e28_424b_f2a5_31c8),
    (PLACE, 0x71, 0x0081_d687_43fb_a0e2),
    (HEADING, 0x7f, 0x5431_000a_17b4_d6aa),
    (MODEL, 0x5a, 0xf48f_e52c_14fd_f650),
    (EMPTIED, 0x5d, 0x34db_d9c2_da9a_e9b8),
    (THERE, 0x5d, 0x767f_7718_83fa_1fcf),
    (GATHER, 0x1ba, 0xdb3b_ae31_3e6c_5ec1),
    (0x286_b7a0, 0xa7, 0xaeae_e68b_84ba_cd26),
    (REFER, 0xa0, 0x3f1e_38f2_5e17_c030),
    (0x44_5690, 0x78, 0x08e2_c4ac_a777_a3ad),
];
/// What is gathered: objects (not people, not vehicles), no farther than is
/// said.
const OBJECTS: u32 = 0x802;
/// So many are looked at, at the most.
const MOST: usize = 400;
/// How often it is asked while the player is near such a place, and how
/// often it is seen whether they are.
const EVERY: Duration = Duration::from_millis(200);
const LOOKS: Duration = Duration::from_millis(600);
/// It takes no longer than this, or it is asked no more.
const SLOW: Duration = Duration::from_millis(8);
const SLOW_TIMES: u8 = 20;

/// The player is near one: it is to be asked.
static ASKED: AtomicBool = AtomicBool::new(false);
/// 0: not looked yet, 1: it can be asked, 2: not in this game.
static CAN: AtomicU8 = AtomicU8::new(0);
/// When it was asked last, in ms since `LOOKS` was first looked at.
static LAST: AtomicU64 = AtomicU64::new(0);

type Told = (Vec<Thing>, [f32; 3], Instant);
static TOLD: Mutex<Vec<Told>> = Mutex::new(Vec::new());

/// What the things near a point are gathered in.
#[repr(C, align(16))]
struct Gathered {
    things: [usize; 0x1000],
    n: u32,
    rest: [u32; 7],
}

#[repr(C, align(16))]
struct Point([f32; 4]);

type Gather = unsafe extern "win64" fn(*mut Gathered, u32, *const Point, f32);
type Refer = unsafe extern "win64" fn(usize, *mut [u64; 2], u32);

fn ms_now() -> u64 {
    static AT: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    AT.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Whether the game can be asked.
fn can() -> bool {
    match CAN.load(Ordering::Acquire) {
        0 => {
            let image = crate::here::image();
            if image == 0 {
                return false;
            }
            let can = known(image, &CODE);
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "asking the game for the things around the player");
            larp_achievements::loot_can(can);
            can
        }
        can => can == 1,
    }
}

fn give_up(why: &str) {
    tracing::warn!("the things around the player are not asked for any more: {why}");
    CAN.store(2, Ordering::Release);
    ASKED.store(false, Ordering::Release);
    larp_achievements::loot_can(false);
}

fn one(bits: u64) -> f32 {
    f32::from_bits(bits as u32)
}

/// Asks where, and how, everything near the player is.
///
/// # Safety
/// The code is the one known (`can`), and this is the game's thread.
unsafe fn things() -> Option<([f32; 3], Vec<Thing>)> {
    // SAFETY: as the caller has it.
    let call = |at: usize, with: &[u64]| unsafe { ask(at, with) };
    let there = |e: [u64; 2]| e[0] != 0 && call(THERE, &e)[0] & 0xff != 0;
    let place = |e: [u64; 2]| {
        let p = call(PLACE, &[e[0], e[1], 0]);
        let at = [one(p[0]), one(p[0] >> 32), one(p[1])];
        at.iter().all(|v| v.is_finite()).then_some(at)
    };
    let me = call(PLAYER, &[0]);
    let me = [me[0], me[1]];
    if !there(me) {
        return None;
    }
    let at = place(me)?;
    static ROOM: Mutex<Gathered> = Mutex::new(Gathered {
        things: [0; 0x1000],
        n: 0,
        rest: [0; 7],
    });
    let mut room = ROOM.try_lock().ok()?;
    room.n = 0;
    let image = crate::here::image();
    let point = Point([at[0], at[1], at[2], 0.0]);
    // SAFETY: as the caller has it; there is room for all it gathers.
    let refer = unsafe {
        let gather: Gather = std::mem::transmute(image + GATHER);
        let room = &raw mut *room;
        crate::mem::game(image + GATHER, || {
            gather(room, OBJECTS, &point, larp_achievements::AROUND);
        })?;
        std::mem::transmute::<usize, Refer>(image + REFER)
    };
    let n = (room.n as usize).min(MOST);
    let all = (room.things[..n].iter())
        .filter(|&&thing| thing != 0)
        .filter_map(|&thing| {
            let mut e = [0u64; 2];
            // SAFETY: one of the game's, gathered just now on its thread.
            unsafe { crate::mem::game(image + REFER, || refer(thing, &raw mut e, 2)) }?;
            if !there(e) {
                return None;
            }
            Some(Thing {
                model: call(MODEL, &e)[0],
                at: place(e)?,
                turned: one(call(HEADING, &e)[0]),
                taken: call(EMPTIED, &e)[0] & 0xff != 0,
            })
        })
        .collect();
    Some((at, all))
}

/// On the game's thread, where it asks for its pad or its keys.
pub fn on_the_games_thread() {
    static SLOWS: AtomicU8 = AtomicU8::new(0);
    if !ASKED.load(Ordering::Acquire) || !can() {
        return;
    }
    let now = ms_now();
    if now.saturating_sub(LAST.load(Ordering::Relaxed)) < EVERY.as_millis() as u64 {
        return;
    }
    LAST.store(now, Ordering::Relaxed);
    let began = Instant::now();
    // SAFETY: known (`can`), and this is the game's thread.
    let got = unsafe { things() };
    let took = began.elapsed();
    #[cfg(feature = "pilot")]
    pilot(&got, took);
    if took > SLOW && SLOWS.fetch_add(1, Ordering::Relaxed) >= SLOW_TIMES {
        give_up("it takes too long");
    }
    // (On the game's thread nothing is waited for.)
    if let Some((me, all)) = got
        && let Ok(mut told) = TOLD.try_lock()
        && told.len() < 64
    {
        told.push((all, me, began));
    }
}

/// Each tick of the page's thread in play: whether the game is to be asked,
/// and what it told.
pub fn tick() {
    let told = std::mem::take(&mut *TOLD.lock().unwrap_or_else(PoisonError::into_inner));
    for (all, me, when) in told {
        larp_achievements::loot_seen(all, me, when);
    }
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let mut next = NEXT.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if next.is_some_and(|n| now < n) {
        return;
    }
    *next = Some(now + LOOKS);
    let near = can() && crate::here::here().is_some_and(|me| larp_achievements::loot_near(&me));
    ASKED.store(near, Ordering::Release);
}

/// For the pilot: what changed around the player, in the log.
#[cfg(feature = "pilot")]
fn pilot(got: &Option<([f32; 3], Vec<Thing>)>, took: Duration) {
    static WAS: Mutex<(Vec<Thing>, u32)> = Mutex::new((Vec::new(), 0));
    let mut was = WAS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some((me, all)) = got else {
        return;
    };
    let same = |a: &Thing, b: &Thing| {
        a.model == b.model && (0..3).all(|i| (a.at[i] - b.at[i]).abs() < 0.3)
    };
    if was.1.is_multiple_of(25) {
        tracing::info!("LOOT me {me:.1?} things {} took {took:?}", all.len());
    }
    was.1 += 1;
    let tell = |what: &str, t: &Thing| {
        tracing::info!(
            "LOOT {what} {:016x} {:.2?} turned {:.2} taken {}",
            t.model,
            t.at,
            t.turned,
            t.taken
        );
    };
    for t in all {
        match was.0.iter().find(|w| same(w, t)) {
            None => tell("new", t),
            Some(w) if w.taken != t.taken => tell("taken", t),
            Some(w) if (w.turned - t.turned).abs() > 0.2 => tell("turned", t),
            Some(_) => {}
        }
    }
    for w in &was.0 {
        if !all.iter().any(|t| same(w, t)) {
            tell("gone", w);
        }
    }
    was.0.clone_from(all);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_asked_of_another_game() {
        assert!(!known(0, &CODE));
        on_the_games_thread();
        tick();
        assert!(!ASKED.load(Ordering::Acquire));
        assert_eq!(one(u64::from(1.5f32.to_bits()) | 7 << 40), 1.5);
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn it_is_in_the_games_file() {
        crate::straight::in_the_games_file(&CODE);
    }
}
