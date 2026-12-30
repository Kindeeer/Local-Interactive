//! The game's clocks, which tell whether it goes on. Only read; where they
//! are is of one build of the game (1.0.2.1).

use std::time::{Duration, Instant};

/// Clocks of the game, in ms, set once a frame.
pub(crate) const CLOCKS: [usize; 3] = [0x74f_a558, 0x759_336c, 0x765_8b70];
/// The most they go on by between two frames.
pub(crate) const STEP: u32 = 1000;
/// Standing for so long, they stand.
pub(crate) const STANDS: Duration = Duration::from_millis(250);

/// What the game's clocks say.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Clocks {
    pub(crate) was: [u32; CLOCKS.len()],
    pub(crate) moved: [Option<Instant>; CLOCKS.len()],
    /// When they were anything else last, by a jump too (one of them makes
    /// up for a frame that took long): they stand since. None where one
    /// never went.
    pub(crate) changed: [Option<Instant>; CLOCKS.len()],
}

impl Clocks {
    pub(crate) const NEW: Clocks = Clocks {
        was: [0; CLOCKS.len()],
        moved: [None; CLOCKS.len()],
        changed: [None; CLOCKS.len()],
    };

    /// `jumps`: the game was held, and one of them goes on by all of that
    /// at once then; else so long a step is none.
    pub(crate) fn seen(&mut self, is: [u32; CLOCKS.len()], jumps: bool, now: Instant) {
        for (i, is) in is.into_iter().enumerate() {
            let step = is.wrapping_sub(self.was[i]);
            if step != 0 {
                self.moved[i] = (jumps || step <= STEP).then_some(now);
                self.changed[i] = self.moved[i].or(self.changed[i].and(Some(now)));
                self.was[i] = is;
            }
        }
    }

    /// Whether one of them moved since `at`.
    pub(crate) fn any(&self, at: Instant) -> bool {
        self.moved.iter().any(|m| m.is_some_and(|m| m > at))
    }

    /// Whether all of them moved since `at`.
    pub(crate) fn since(&self, at: Instant) -> bool {
        self.moved.iter().all(|m| m.is_some_and(|m| m > at))
    }

    pub(crate) fn run(&self, now: Instant) -> bool {
        now.checked_sub(STANDS).is_some_and(|at| self.since(at))
    }

    /// How long all of them stand by now (none where one never went).
    pub(crate) fn stood(&self, now: Instant) -> Duration {
        let last = self.changed.iter().copied().min().flatten();
        let last = last.and(self.changed.iter().copied().max().flatten());
        last.map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    /// How far the one that went least went on from `at`, in ms.
    pub(crate) fn gone(&self, at: [u32; CLOCKS.len()]) -> u32 {
        let steps = self.was.iter().zip(at).map(|(is, at)| is.wrapping_sub(at));
        steps.min().unwrap_or(0)
    }

    /// They went, and none does now.
    pub(crate) fn stand(&self, now: Instant) -> bool {
        let still = |m: &Option<Instant>| m.is_some_and(|m| now - m >= STANDS);
        self.changed.iter().all(still)
    }
}
