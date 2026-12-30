//! The pad's triggers as buttons of the page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

/// A trigger's presses, as the page takes them: one press each time it
/// goes down, also when it was let go only part of the way. A change must
/// last a moment, and presses come at most so often: a trigger that shakes
/// (DualSense's adaptive triggers) does not press again and again.
pub(crate) struct Trigger {
    state: Mutex<TriggerState>,
    /// Presses not yet given to the page.
    presses: std::sync::atomic::AtomicU32,
    /// The last tick gave one (so the next gives none: the page sees each
    /// press as down, then up).
    pulsed: AtomicBool,
}

#[derive(Clone, Copy)]
struct TriggerState {
    down: bool,
    /// The lowest (while up) or highest (while down) it went.
    extreme: u8,
    /// Since when it looks to have changed (down while up, up while down).
    changing_since: Option<u64>,
    /// When it last pressed, in ms.
    pressed_at: Option<u64>,
}

/// How long a press or a let-go must last, and the least time between two
/// presses, in ms.
const TRIGGER_PRESS_MS: u64 = 16;
const TRIGGER_RELEASE_MS: u64 = 40;
const TRIGGER_EVERY_MS: u64 = 120;

impl Trigger {
    pub(crate) const fn new() -> Trigger {
        Trigger {
            state: Mutex::new(TriggerState {
                down: false,
                extreme: 0,
                changing_since: None,
                pressed_at: None,
            }),
            presses: std::sync::atomic::AtomicU32::new(0),
            pulsed: AtomicBool::new(false),
        }
    }

    /// A reading (0 up, 255 down) at `now` ms, as often as the pad is read.
    pub(crate) fn sample(&self, value: u8, now: u64) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let st = &mut *state;
        if st.down {
            st.extreme = st.extreme.max(value);
            // Up past a fifth, or back a quarter of the way from where it got.
            let up = value < 48 || value.saturating_add(64) <= st.extreme;
            match (up, st.changing_since) {
                (false, _) => st.changing_since = None,
                (true, None) => st.changing_since = Some(now),
                (true, Some(since)) if now - since >= TRIGGER_RELEASE_MS => {
                    st.down = false;
                    st.extreme = value;
                    st.changing_since = None;
                }
                (true, Some(_)) => {}
            }
        } else {
            st.extreme = st.extreme.min(value);
            // Down past a third, and a quarter of the way past where it
            // rested.
            let down = value > 84 && value >= st.extreme.saturating_add(64);
            match (down, st.changing_since) {
                (false, _) => st.changing_since = None,
                (true, None) => st.changing_since = Some(now),
                (true, Some(since)) if now - since >= TRIGGER_PRESS_MS => {
                    st.down = true;
                    st.extreme = value;
                    st.changing_since = None;
                    if st.pressed_at.is_none_or(|at| now - at >= TRIGGER_EVERY_MS) {
                        st.pressed_at = Some(now);
                        self.presses.fetch_add(1, Ordering::Relaxed);
                    }
                }
                (true, Some(_)) => {}
            }
        }
    }

    /// Whether this tick shows a press.
    pub(crate) fn pulse(&self) -> bool {
        let was = self.pulsed.load(Ordering::Relaxed);
        let now = !was
            && self
                .presses
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok();
        self.pulsed.store(now, Ordering::Relaxed);
        now
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_trigger_let_go_part_way_presses_again() {
        let t = Trigger::new();
        let mut now = 0;
        let mut feed = |values: &[u8], ms: u64| {
            for &v in values {
                t.sample(v, now);
                now += ms;
            }
        };
        // Down and held, then back to the middle only for a moment, down
        // again; then a tap.
        feed(&[0; 5], 4);
        feed(&[220; 30], 4);
        feed(&[120; 15], 4);
        feed(&[240; 30], 4);
        feed(&[0; 15], 4);
        feed(&[200; 10], 4);
        feed(&[0; 15], 4);
        assert_eq!(t.presses.load(Ordering::Relaxed), 3);
        let shown: Vec<bool> = (0..7).map(|_| t.pulse()).collect();
        assert_eq!(shown, [true, false, true, false, true, false, false]);
    }

    #[test]
    fn a_shaking_trigger_presses_once() {
        let t = Trigger::new();
        // Held down, shaking between 150 and 255 every 12 ms.
        for i in 0..200u64 {
            t.sample(if i % 3 == 0 { 150 } else { 255 }, i * 4);
        }
        assert_eq!(t.presses.load(Ordering::Relaxed), 1);
    }
}
