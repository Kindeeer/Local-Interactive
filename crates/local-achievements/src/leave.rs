//! The game's own map, which the player has open, left for them: a teleport
//! was chosen there (`tele`), and the game is to go on for it. By the pad the
//! game reads, as a player does it: Back, which leaves a map opened by its own
//! button; then Menu, which leaves one opened from the game's menu; and so
//! again. Nothing is pressed once the game's clocks run.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::mark::{BACK, MENU};

/// How long a button is down, and how long the game may take after it: it
/// goes on 0.6 to 0.8 s after one that was not lost.
const PRESS: Duration = Duration::from_millis(100);
const NEXT: Duration = Duration::from_millis(1_200);
const PRESSES: u32 = 4;

#[derive(Clone, Copy)]
struct Run {
    /// So many presses so far, the last one then.
    pressed: u32,
    since: Instant,
}

static RUN: Mutex<Option<Run>> = Mutex::new(None);
static RUNS: AtomicBool = AtomicBool::new(false);

/// What is to be done now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Now {
    /// These buttons are down (0: none is).
    Holds(u32),
    /// The game goes on.
    Left,
    /// It does not, whatever was pressed.
    Stays,
}

impl Run {
    fn next(&mut self, now: Instant, goes: bool) -> Now {
        if goes {
            return Now::Left;
        }
        let mut for_ = now.saturating_duration_since(self.since);
        if self.pressed == 0 || for_ > NEXT {
            if self.pressed >= PRESSES {
                return Now::Stays;
            }
            self.pressed += 1;
            (self.since, for_) = (now, Duration::ZERO);
        }
        let button = if self.pressed % 2 == 1 { BACK } else { MENU };
        Now::Holds(if for_ <= PRESS { button } else { 0 })
    }
}

/// The map is to be left, if it is open.
pub fn begin() {
    if !crate::game_map::Watch::open() || crate::pause::running() {
        return;
    }
    *RUN.lock().unwrap_or_else(PoisonError::into_inner) = Some(Run {
        pressed: 0,
        since: Instant::now(),
    });
    RUNS.store(true, Ordering::Release);
}

/// It is being left.
pub fn runs() -> bool {
    RUNS.load(Ordering::Acquire)
}

/// The buttons as the game is to have them now, if they are ours: asked as it
/// reads its pad, and now and then by the page's thread.
pub fn buttons() -> Option<u32> {
    if !runs() {
        return None;
    }
    let (goes, _) = crate::pause::goes_or_stands();
    let mut run = RUN.lock().unwrap_or_else(PoisonError::into_inner);
    let is = run.as_mut().map(|r| r.next(Instant::now(), goes));
    if let Some(Now::Holds(buttons)) = is {
        return Some(buttons);
    }
    let left = is == Some(Now::Left);
    let presses = run.take().map_or(0, |r| r.pressed);
    tracing::info!(left, presses, "the game's map is left for a teleport");
    if !left {
        // (Not some time later, as the player leaves it.)
        crate::tele::forget();
    }
    RUNS.store(false, Ordering::Release);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_pressed_until_the_game_goes_on() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let begun = Run {
            pressed: 0,
            since: t,
        };
        // Back alone, where that does it.
        let mut run = begun;
        assert_eq!(run.next(ms(0), false), Now::Holds(BACK));
        assert_eq!(run.next(ms(90), false), Now::Holds(BACK));
        assert_eq!(run.next(ms(150), false), Now::Holds(0));
        assert_eq!(run.next(ms(700), true), Now::Left);
        // From the game's menu: Menu too. In the end it is given up.
        let mut run = begun;
        let mut all = Vec::new();
        let end = (0..8_000).step_by(16).find_map(|n| {
            match run.next(ms(n), false) {
                Now::Holds(0) => {}
                Now::Holds(b) if all.last().is_some_and(|l: &(u32, u64)| l.0 == b) => {}
                Now::Holds(b) => all.push((b, n)),
                end => return Some((end, n)),
            }
            None
        });
        assert_eq!(
            all.iter().map(|a| a.0).collect::<Vec<_>>(),
            [BACK, MENU, BACK, MENU]
        );
        let (end, at) = end.unwrap();
        assert!(end == Now::Stays && (4_800..5_000).contains(&at), "{at}");
        // Nothing is, with no map open.
        begin();
        assert!(!runs() && buttons().is_none());
    }
}
