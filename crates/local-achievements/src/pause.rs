//! The game's own pause while the page shows (if the settings have it so):
//! its Menu button is pressed for it as the page opens, and again as it
//! closes. The page has a blurred picture of the game behind it meanwhile,
//! so that the game's pause menu is not seen.
//!
//! Whether the game runs is told by its clocks, which are only read: they
//! stand while it is paused, by whatever. Where they are is of one build of
//! the game (1.0.2.1); on another they do not go like clocks, and nothing is
//! pressed. A game that is paused already is left as it is, and one that did
//! not pause (it does not always) is not "unpaused". Menu is pressed once
//! as the page closes: a game that does not go on is left as it is.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Clocks of the game, in ms, set once a frame.
const CLOCKS: [usize; 3] = [0x74f_a558, 0x759_336c, 0x765_8b70];
/// The most they go on by between two frames.
const STEP: u32 = 1000;
/// Standing for so long, they stand.
const STANDS: Duration = Duration::from_millis(250);
/// How long the button is down.
const PRESS: Duration = Duration::from_millis(120);
/// How long the game may take to pause.
const WAIT: Duration = Duration::from_millis(1200);
/// How long it may take to go on (its menu fades out slowly at times).
const GO_ON: Duration = Duration::from_millis(3 * 1200);
/// The longest the picture of the game is waited for.
const PICTURE: Duration = Duration::from_millis(400);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    /// Nothing of ours: the page is closed, or the game was left as it was.
    Idle,
    Left,
    /// The page opened: its picture of the game is still to be taken.
    Opening(Instant),
    /// The button is down, or was: the game is to pause.
    Pausing(Instant),
    Paused,
    /// The same, for it to go on (pressed once only).
    Going(Instant),
}

/// What the game's clocks say.
#[derive(Debug, Clone, Copy)]
struct Clocks {
    was: [u32; CLOCKS.len()],
    moved: [Option<Instant>; CLOCKS.len()],
}

impl Clocks {
    const NEW: Clocks = Clocks {
        was: [0; CLOCKS.len()],
        moved: [None; CLOCKS.len()],
    };

    fn seen(&mut self, is: [u32; CLOCKS.len()], now: Instant) {
        for ((is, was), moved) in is.iter().zip(&mut self.was).zip(&mut self.moved) {
            let step = is.wrapping_sub(*was);
            if step != 0 {
                *moved = (step <= STEP).then_some(now);
                *was = *is;
            }
        }
    }

    /// Whether all of them moved since `at`.
    fn since(&self, at: Instant) -> bool {
        self.moved.iter().all(|m| m.is_some_and(|m| m > at))
    }

    fn run(&self, now: Instant) -> bool {
        now.checked_sub(STANDS).is_some_and(|at| self.since(at))
    }

    /// They went, and none does now.
    fn stand(&self, now: Instant) -> bool {
        let still = |m: &Option<Instant>| m.is_some_and(|m| now - m >= STANDS);
        self.moved.iter().all(still)
    }
}

struct State {
    is: Is,
    clocks: Clocks,
    /// The clocks could be read the last time.
    readable: bool,
    /// When they were last looked at.
    looked: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    is: Is::Idle,
    clocks: Clocks::NEW,
    readable: false,
    looked: None,
});
/// How long the game went on (its clocks running) since the mod started,
/// in ms; and whether its clocks were ever seen going (read, they may not
/// be clocks: of another build of the game).
static PLAYED: AtomicU64 = AtomicU64::new(0);
static EVER_READ: AtomicBool = AtomicBool::new(false);
/// The most one look adds to it (the looks are some 50 ms apart; one much
/// later is not all played).
const ONE_LOOK: Duration = Duration::from_secs(1);
/// The Menu button is down for the game.
static DOWN: AtomicBool = AtomicBool::new(false);
/// 1: the game is on its way back to the player, its menu still there.
static GOING: AtomicU8 = AtomicU8::new(0);
/// The page has its picture of the game, or goes without.
static PICTURED: AtomicBool = AtomicBool::new(false);
/// Why the game was last left as it was when the page opened (`why`), so
/// that the same is not logged again.
static LEFT_WHY: AtomicU32 = AtomicU32::new(u32::MAX);

/// What comes next, with the page `open` or not, its picture taken, and the
/// game in `play` (not in its own start menu): `Is` and whether the button
/// is down.
fn next(is: Is, open: bool, pictured: bool, play: bool, clocks: &Clocks, now: Instant) -> Is {
    match is {
        Is::Idle if open => Is::Opening(now),
        Is::Left if !open => Is::Idle,
        Is::Opening(_) if !open => Is::Idle,
        Is::Opening(at) if pictured || now - at > PICTURE => {
            if play && clocks.run(now) {
                Is::Pausing(now)
            } else {
                Is::Left
            }
        }
        Is::Pausing(at) if now - at > PRESS && clocks.stand(now) => Is::Paused,
        Is::Pausing(at) if now - at > WAIT => Is::Left,
        Is::Paused if clocks.run(now) => Is::Left,
        Is::Paused if !open => Is::Going(now),
        Is::Going(at) if now - at > PRESS && (clocks.since(at) || now - at > GO_ON) => Is::Idle,
        _ => is,
    }
}

fn down(is: Is, now: Instant) -> bool {
    matches!(is, Is::Pausing(at) | Is::Going(at) if now - at <= PRESS)
}

/// What was seen as the page opened and the game was left as it was: in
/// play, its clocks going, readable, the camera found.
fn why(play: bool, running: bool, readable: bool, camera: bool) -> u32 {
    u32::from(play) | u32::from(running) << 1 | u32::from(readable) << 2 | u32::from(camera) << 3
}

/// Once every tick of the page's thread; whether what the page's window has
/// to show changed.
pub fn tick() -> bool {
    let now = Instant::now();
    let open = larp_achievements::game_held();
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let words = crate::here::words(CLOCKS);
    s.readable = words.is_some();
    if let Some(clocks) = words {
        s.clocks.seen(clocks, now);
        if s.clocks.run(now) {
            EVER_READ.store(true, Ordering::Release);
        }
    }
    if let Some(at) = s.looked.replace(now)
        && s.readable
        && s.clocks.run(now)
    {
        PLAYED.fetch_add(played(now - at), Ordering::AcqRel);
    }
    let was = s.is;
    if was == Is::Idle && !open {
        return false;
    }
    let pictured = PICTURED.load(Ordering::Acquire);
    let camera = matches!(was, Is::Opening(_)) && crate::here::here().is_some();
    let play = camera;
    s.is = next(was, open, pictured, play, &s.clocks, now);
    let is = s.is;
    let running = s.clocks.run(now);
    let readable = s.readable;
    let went_on = matches!(was, Is::Going(at) if s.clocks.since(at));
    drop(s);
    DOWN.store(down(is, now), Ordering::Release);
    // (The picture of the game hides its menu while it fades, not longer.)
    let going = matches!(is, Is::Going(at) if now - at <= WAIT);
    let changed = (GOING.swap(u8::from(going), Ordering::AcqRel) != 0) != going;
    if is == was {
        return changed;
    }
    match (was, is) {
        (Is::Pausing(_), Is::Left) => tracing::info!("the game did not pause for the page"),
        (Is::Opening(_), Is::Left) => {
            let why = why(play, running, readable, camera);
            if LEFT_WHY.swap(why, Ordering::AcqRel) != why {
                tracing::info!(
                    play,
                    clocks_running = running,
                    clocks_readable = readable,
                    camera,
                    "the page opened; the game is not paused for it"
                );
            }
        }
        (Is::Going(_), Is::Idle) if !went_on => {
            tracing::info!("the game did not go on after the page; Menu is not pressed again")
        }
        _ => tracing::debug!(?was, ?is, "the game's pause"),
    }
    if matches!(is, Is::Idle) {
        PICTURED.store(false, Ordering::Release);
    }
    changed
}

/// The page's window took its picture of the game (or could not).
pub fn pictured() {
    PICTURED.store(true, Ordering::Release);
}

/// The page is closed and the game still behind its pause menu.
pub fn going() -> bool {
    GOING.load(Ordering::Acquire) != 0
}

/// The game goes on: its clocks run (none stands, whatever paused it).
pub fn running() -> bool {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    s.readable && s.clocks.run(Instant::now())
}

/// How long the game went on since the mod started, in ms (not paused, not
/// in its menus, the mod's page shut or not); None until its clocks are
/// seen going, and where they cannot be (the real time is gone by then).
pub fn played_ms() -> Option<u64> {
    EVER_READ
        .load(Ordering::Acquire)
        .then(|| PLAYED.load(Ordering::Acquire))
}

/// What a look `since` the last one adds to the time played.
fn played(since: Duration) -> u64 {
    since.min(ONE_LOOK).as_millis() as u64
}

/// The game draws its frames (its title screen's too): the first of its
/// clocks goes. None where its clocks cannot be told.
pub fn draws() -> Option<bool> {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let moved = s.clocks.moved[0];
    s.readable
        .then(|| moved.is_some_and(|at| at.elapsed() < STANDS))
}

/// The Menu button is to be down, as the game reads its pad.
pub fn menu_down() -> bool {
    DOWN.load(Ordering::Acquire)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game and the page, 16 ms at a time.
    struct Play {
        now: Instant,
        is: Is,
        clocks: Clocks,
        time: u32,
        paused: bool,
        /// It pauses when asked to.
        can: bool,
        /// It goes on when asked to.
        goes_on: bool,
        was_down: bool,
        presses: u32,
    }

    impl Play {
        fn new(can: bool) -> Play {
            Play {
                now: Instant::now() + Duration::from_secs(10),
                is: Is::Idle,
                clocks: Clocks::NEW,
                time: 5000,
                paused: false,
                can,
                goes_on: true,
                was_down: false,
                presses: 0,
            }
        }

        fn go(&mut self, ms: u64, open: bool) {
            for _ in 0..ms / 16 {
                self.now += Duration::from_millis(16);
                if !self.paused {
                    self.time += 16;
                }
                self.clocks.seen([self.time; CLOCKS.len()], self.now);
                self.is = next(self.is, open, true, true, &self.clocks, self.now);
                let down = down(self.is, self.now);
                if down && !self.was_down {
                    self.presses += 1;
                    if self.can && (!self.paused || self.goes_on) {
                        self.paused = !self.paused;
                    }
                }
                self.was_down = down;
            }
        }
    }

    #[test]
    fn it_is_paused_while_the_page_shows() {
        let mut p = Play::new(true);
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.paused && p.presses == 1 && p.is == Is::Paused);
        p.go(2000, false);
        assert!(!p.paused && p.presses == 2 && p.is == Is::Idle);
        // Closed as soon as it was opened: it goes on all the same.
        p.go(100, true);
        p.go(3000, false);
        assert!(!p.paused && p.presses == 4 && p.is == Is::Idle);
    }

    #[test]
    fn a_paused_game_is_left_as_it_is() {
        let mut p = Play::new(true);
        p.go(1000, false);
        p.paused = true;
        p.go(1000, false);
        p.go(2000, true);
        p.go(2000, false);
        assert!(p.paused && p.presses == 0 && p.is == Is::Idle);
    }

    #[test]
    fn one_that_does_not_pause_is_asked_once() {
        let mut p = Play::new(false);
        p.go(1000, false);
        p.go(5000, true);
        p.go(5000, false);
        assert!(p.presses == 1 && p.is == Is::Idle);
    }

    #[test]
    fn menu_is_pressed_once_as_the_page_closes() {
        // The game pauses, but stays in its menu when asked to go on.
        let mut p = Play::new(true);
        p.goes_on = false;
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.paused && p.presses == 1 && p.is == Is::Paused);
        p.go(3000, false);
        assert!(p.presses == 2 && matches!(p.is, Is::Going(_)));
        p.go(10_000, false);
        assert!(p.paused && p.presses == 2 && p.is == Is::Idle);
        // One slow to go on is waited for, and not pressed again.
        let mut p = Play::new(true);
        p.go(1000, false);
        p.go(2000, true);
        p.goes_on = false;
        p.go(2000, false);
        p.goes_on = true;
        p.paused = false;
        p.go(2000, false);
        assert!(!p.paused && p.presses == 2 && p.is == Is::Idle);
    }

    #[test]
    fn a_late_look_adds_little_to_the_time_played() {
        assert_eq!(played(Duration::from_millis(50)), 50);
        assert_eq!(played(Duration::from_secs(30)), 1000);
    }
}
