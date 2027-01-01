//! Whether the game goes on, by its clocks.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::clocks::{CLOCKS, Clocks, STANDS};

/// The game's thread came to the mod, and when it was last seen to.
static CAME: AtomicBool = AtomicBool::new(false);
static SEEN: Mutex<Option<Instant>> = Mutex::new(None);
/// So long without it, and it does not come any more.
const GONE: Duration = Duration::from_secs(10);

/// Each frame, on the game's thread: what is to be done there can be.
pub fn came() {
    CAME.store(true, Ordering::Release);
}

/// The game's thread came not long ago.
pub fn comes() -> bool {
    let mut seen = SEEN.lock().unwrap_or_else(PoisonError::into_inner);
    if CAME.swap(false, Ordering::AcqRel) {
        *seen = Some(Instant::now());
    }
    seen.is_some_and(|at| at.elapsed() < GONE)
}

struct State {
    clocks: Clocks,
    readable: bool,
    looked: Option<Instant>,
    ever: bool,
    played: Duration,
}

static STATE: Mutex<State> = Mutex::new(State {
    clocks: Clocks::NEW,
    readable: false,
    looked: None,
    ever: false,
    played: Duration::ZERO,
});
/// One look adds no more than this to the time played.
const ONE_LOOK: Duration = Duration::from_secs(1);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Looks at the clocks, many times a second.
pub fn look() {
    let words = crate::here::words(CLOCKS);
    let now = Instant::now();
    let mut s = state();
    s.readable = words.is_some();
    let since = s.looked.replace(now).map(|at| now - at);
    let Some(words) = words else {
        return;
    };
    s.clocks.seen(words, false, now);
    if s.clocks.run(now) {
        s.ever = true;
        s.played += since.unwrap_or_default().min(ONE_LOOK);
    }
}

/// The game goes on.
pub fn running() -> bool {
    let s = state();
    s.readable && s.clocks.run(Instant::now())
}

/// The game draws its frames (its title screen's too); None where its
/// clocks cannot be told.
pub fn draws() -> Option<bool> {
    let s = state();
    s.readable
        .then(|| s.clocks.moved[0].is_some_and(|at| at.elapsed() < STANDS))
}

/// How long it went on since the mod started, in ms; None until its clocks
/// are seen going.
pub fn played_ms() -> Option<u64> {
    let s = state();
    s.ever.then(|| s.played.as_millis() as u64)
}
