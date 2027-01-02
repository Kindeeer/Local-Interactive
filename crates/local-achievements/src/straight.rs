//! The destination on the game's own map, set by asking the game for it: it
//! has a function for its scripts that does so. Nothing is opened or paused
//! for that, and it is there within a frame.
//!
//! The function is of one build of the game (1.0.2.1), and called only where
//! its code is, byte for byte, the one known; elsewhere, or should it not
//! work, the destination is chosen on the game's map as a player would
//! (`mark`). It is called on the game's own thread, where that asks for its
//! pad or its keys, as other parts of the game do from theirs: it has a lock
//! of its own.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::input::read_into;

/// The function as the game's scripts call it, and the one that tells where
/// the destination is, and the one that puts it on a blip.
const SET: usize = 0x44c_3730;
const GET: usize = 0x44b_e440;
const ON_ICON: usize = 0x450_43d0;
/// Those three and the one inside that sets it: where in the image, how
/// long, and what `sum` makes of the code.
const CODE: [(usize, usize, u64); 4] = [
    (SET, 0x58, 0x9a78_db37_3435_8222),
    (0x44e_dda0, 0x108, 0x75d4_7019_fc5b_6790),
    (GET, 0x59, 0x29b9_d4fa_ee6d_b6ad),
    (ON_ICON, 0x50, 0xb225_6c78_5e1a_cec4),
];
/// It has to be there so long after it was asked for, and so near (metres).
const WITHIN: Duration = Duration::from_millis(1500);
const NEAR: f32 = 25.0;

type At = (f32, f32);

/// What a script hands to such a function: its arguments, a word each, room
/// for what it returns, and how many arguments there are.
#[repr(C)]
struct Call {
    arguments: *const u64,
    returns: *mut u64,
    count: i32,
    rest: [u32; 13],
}

struct State {
    wanted: Option<At>,
    /// The one the game was asked for, when, and whether it is there.
    asked: Option<(At, Instant, bool)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    wanted: None,
    asked: None,
});

/// The player's own destination, kept while a trip sets others
/// (`gps_keep_destination`).
struct Goal {
    /// Where it was as the trip began to set its own.
    own: Option<At>,
    /// What the trip set last.
    trips: Option<At>,
    /// The trip is over: it is to be there again.
    back: bool,
}

static GOAL: Mutex<Goal> = Mutex::new(Goal {
    own: None,
    trips: None,
    back: false,
});

/// Something is to be done on the game's thread (as cheap as a load): one
/// waits to be set, or to be seen there.
static WAITS: AtomicBool = AtomicBool::new(false);
/// 0: not looked yet, 1: it can be asked, 2: not in this game.
static CAN: AtomicU8 = AtomicU8::new(0);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

fn goal() -> std::sync::MutexGuard<'static, Goal> {
    GOAL.lock().unwrap_or_else(PoisonError::into_inner)
}

fn near(a: At, b: At) -> bool {
    (a.0 - b.0).hypot(a.1 - b.1) < NEAR
}

impl Goal {
    /// `to` is about to be set, the destination now being `now`: what is not
    /// of the trip is the player's own.
    fn before(&mut self, to: At, now: Option<At>, trip: bool) {
        if !trip {
            (self.own, self.trips) = (None, None);
            return;
        }
        if let Some(now) = now
            && self.trips.is_none_or(|t| !near(t, now))
        {
            self.own = Some(now);
        }
        self.trips = Some(to);
    }

    /// What is to be set once the trip is over, the player being at `me` and
    /// the destination `now`: their own, but not where they are, nor over
    /// another they chose since.
    fn after(&mut self, now: Option<At>, me: Option<At>) -> Option<At> {
        let (own, trips) = (self.own.take(), self.trips.take());
        self.back = false;
        let theirs = now.is_some_and(|now| trips.is_none_or(|t| !near(t, now)));
        own.filter(|&own| !theirs && me.is_none_or(|me| !near(own, me)))
    }
}

/// A number made of some bytes, another for others (FNV-1a).
pub fn sum(bytes: &[u8]) -> u64 {
    (bytes.iter()).fold(0xcbf2_9ce4_8422_2325, |h, &b| {
        (h ^ u64::from(b)).wrapping_mul(0x100_0000_01b3)
    })
}

/// Whether functions are in the game's image as they are known: where each
/// is, how long, and what `sum` makes of its code.
pub fn known(image: usize, code: &[(usize, usize, u64)]) -> bool {
    image != 0
        && code.iter().all(|&(at, long, is)| {
            let mut code = vec![0u8; long];
            read_into(image + at, &mut code) && sum(&code) == is
        })
}

/// Whether the game can be asked.
pub fn can() -> bool {
    match CAN.load(Ordering::Acquire) {
        0 => {
            let image = crate::here::image();
            if image == 0 {
                return false;
            }
            let can = known(image, &CODE);
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "asking the game for a destination");
            can
        }
        can => can == 1,
    }
}

/// Whether it can, and will: it comes to where it is asked.
pub fn will() -> bool {
    can() && crate::pause::comes()
}

/// `to` is to be the destination; None: no more (one set stays).
pub fn want(to: Option<At>) {
    let mut s = state();
    s.wanted = to;
    let mut back = false;
    if to.is_none() {
        s.asked = None;
        let mut goal = goal();
        goal.back = goal.own.is_some() && !larp_achievements::keeps_goal();
        back = goal.back && larp_achievements::gps().keep_goal;
    }
    if to.is_some() {
        crate::icons::look_soon();
    }
    WAITS.store(to.is_some() || back, Ordering::Release);
}

/// Something waits for the game's thread.
pub fn waits() -> bool {
    WAITS.load(Ordering::Acquire)
}

/// Words as the game's functions may want them: from an even place.
#[repr(C, align(32))]
struct Even<const N: usize>([u64; N]);

/// Calls the function of the game's at `at` with these arguments, as its
/// scripts do; what it returns.
///
/// # Safety
/// `at` is one of the game's functions for its scripts whose code is `known`,
/// it returns no more than four words, and the thread is one of the game's.
pub unsafe fn ask(at: usize, arguments: &[u64]) -> [u64; 4] {
    let mut returns = Even([0u64; 4]);
    let mut with = Even([0u64; 8]);
    with.0[..arguments.len()].copy_from_slice(arguments);
    let mut call = Call {
        arguments: with.0.as_ptr(),
        returns: returns.0.as_mut_ptr(),
        count: arguments.len() as i32,
        rest: [0; 13],
    };
    // SAFETY: as the caller has it.
    unsafe {
        let at = crate::here::image() + at;
        let f: unsafe extern "win64" fn(*mut Call) = std::mem::transmute(at);
        crate::mem::game(at, || f(&raw mut call));
        // (Written by the call, by an address it was told.)
        (&raw const returns.0).read_volatile()
    }
}

/// Where the destination is, if there is one. On the game's thread.
pub fn destination() -> Option<At> {
    if !can() {
        return None;
    }
    // SAFETY: known (`can`), and this is the game's thread.
    let got = unsafe { ask(GET, &[]) }[0];
    let one = |bits: u64| f32::from_bits(bits as u32);
    let at = (one(got), one(got >> 32));
    (got != 0 && at.0.is_finite() && at.1.is_finite()).then_some(at)
}

/// Sets it. On the game's thread, its code known (`can`).
fn set(to: At) {
    let z = crate::here::here().map_or(0.0, |here| here.z);
    let word = |v: f32| u64::from(v.to_bits());
    // SAFETY: as it is called.
    unsafe { ask(SET, &[word(to.0), word(to.1), word(z), 0]) };
}

/// Puts the destination on one of our icons, by its number, as the game does
/// when one of its own is chosen: the map draws its selector ring around it
/// instead of a coordinate pin. On the game's thread, its code known (`can`).
pub fn on_icon(icon: u32) -> bool {
    if !can() {
        return false;
    }
    // SAFETY: known (`can`), and this is the game's thread.
    unsafe { ask(ON_ICON, &[0, u64::from(icon)]) };
    true
}

/// On the game's thread: the destination was an icon's at `to` that is gone;
/// it is set there again if there is none now. Whether nothing is left to do
/// (one is chosen elsewhere, or this one was set).
pub fn stays(to: At) -> bool {
    if !can() {
        return true;
    }
    match destination() {
        Some(at) => (at.0 - to.0).hypot(at.1 - to.1) >= NEAR,
        None => {
            set(to);
            true
        }
    }
}

/// On the game's thread, where it asks for its pad or keys: the one that
/// waits is set, and looked for.
pub fn on_the_games_thread() {
    if !waits() || !can() {
        return;
    }
    let back = {
        let mut goal = goal();
        (goal.back).then(|| goal.after(destination(), crate::here::here().map(|h| (h.x, h.y))))
    };
    if let Some(own) = back.flatten() {
        set(own);
        tracing::info!(x = own.0, y = own.1, "the player's own destination again");
    }
    let mut s = state();
    if let Some(to) = s.wanted.take() {
        goal().before(to, destination(), larp_achievements::keeps_goal());
        s.asked = Some((to, Instant::now(), false));
        set(to);
    }
    if let Some((to, _, there)) = &mut s.asked {
        // SAFETY: as above.
        let got = unsafe { ask(GET, &[]) }[0];
        let one = |bits: u64| f32::from_bits(bits as u32);
        *there = (one(got) - to.0).hypot(one(got >> 32) - to.1) < NEAR;
        WAITS.store(!*there, Ordering::Release);
    } else {
        WAITS.store(false, Ordering::Release);
    }
}

/// Each tick of the page's thread: whether the one asked for is there. One
/// that did not come is handed back (or the one asked for since), and the
/// game is not asked again.
pub fn tick() -> Option<At> {
    let mut s = state();
    if s.wanted.is_some() && !crate::pause::comes() {
        // (It does not come for it: no fault of the function's.)
        WAITS.store(false, Ordering::Release);
        s.asked = None;
        tracing::warn!("the game does not come to be asked for a destination");
        return s.wanted.take();
    }
    let (to, at, there) = s.asked?;
    if !there && at.elapsed() < WITHIN {
        return None;
    }
    s.asked = None;
    // (Another one may wait by now.)
    let last = s.wanted.is_none();
    if there {
        drop(s);
        tracing::info!(x = to.0, y = to.1, "the game set the destination");
        if last {
            larp_achievements::on_game_map(true);
        }
        return None;
    }
    let to = s.wanted.take().unwrap_or(to);
    drop(s);
    CAN.store(2, Ordering::Release);
    WAITS.store(false, Ordering::Release);
    tracing::warn!("the game did not set the destination it was asked for");
    Some(to)
}

/// For the tests: such code is in the game's own file, where there is one
/// (`LOCAL_ACHIEVEMENTS_GAME`).
#[cfg(test)]
pub fn in_the_games_file(code: &[(usize, usize, u64)]) {
    let Some(path) = std::env::var_os("LOCAL_ACHIEVEMENTS_GAME") else {
        return;
    };
    let file = std::fs::read(path).unwrap();
    let u32_at = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
    let pe = u32_at(0x3c);
    let first = pe + 24 + (u32_at(pe + 20) & 0xffff);
    // (The code is the first section.)
    let (from, raw) = (u32_at(first + 12), u32_at(first + 20));
    for &(at, long, is) in code {
        let at = at - from + raw;
        assert_eq!(sum(&file[at..at + long]), is);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_code_known_is_called() {
        assert_eq!(sum(b""), 0xcbf2_9ce4_8422_2325);
        assert_eq!(sum(b"a"), 0xaf63_dc4c_8601_ec8c);
        assert!(!known(0, &CODE));
        // Another program's image.
        let made = [0u8; 64];
        assert!(!known(made.as_ptr() as usize, &CODE));
        assert!(!can());
        // One asked for waits, and is taken back.
        want(Some((1.0, 2.0)));
        assert!(waits());
        want(None);
        assert!(!waits() && tick().is_none());
        // One that did not come: the one asked for since is handed back.
        let long_ago = Instant::now().checked_sub(WITHIN * 2).unwrap();
        state().asked = Some(((1.0, 2.0), long_ago, false));
        assert_eq!(tick(), Some((1.0, 2.0)));
        state().asked = Some(((1.0, 2.0), long_ago, false));
        want(Some((3.0, 4.0)));
        assert_eq!(tick(), Some((3.0, 4.0)));
        assert!(!waits() && tick().is_none());
        assert_eq!(std::mem::offset_of!(Call, count), 0x10);
    }

    #[test]
    fn the_players_own_destination_comes_back() {
        let mut g = Goal {
            own: None,
            trips: None,
            back: false,
        };
        let (own, a, b) = ((900.0, 0.0), (100.0, 0.0), (200.0, 0.0));
        // A trip sets two of its own; the second goes over the first.
        g.before(a, Some(own), true);
        g.before(b, Some(a), true);
        assert_eq!(g.after(Some(b), Some((0.0, 0.0))), Some(own));
        assert_eq!(g.after(None, None), None);
        // The game took the trip's away (the player was there).
        g.before(a, Some(own), true);
        assert_eq!(g.after(None, Some(a)), Some(own));
        // The player set another meanwhile: that is their own now...
        g.before(a, Some(own), true);
        g.before(b, Some((500.0, 500.0)), true);
        assert_eq!(g.after(Some(b), None), Some((500.0, 500.0)));
        // ...and stays if it was the last.
        g.before(a, Some(own), true);
        assert_eq!(g.after(Some((500.0, 500.0)), None), None);
        // They are at it already.
        g.before(a, Some(own), true);
        assert_eq!(g.after(Some(a), Some((905.0, 5.0))), None);
        // No trip, or none that keeps it: nothing.
        g.before(a, Some(own), true);
        g.before(b, Some(a), false);
        assert_eq!(g.after(Some(b), None), None);
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn it_is_in_the_games_file() {
        in_the_games_file(&CODE);
    }
}
