//! The cross of the game's own map, drawn to a pin of ours it is left near:
//! as the game does with its own signs, so that a pin need not be aimed at
//! to the pixel.
//!
//! The player's stick goes first: only once it was moved and let go does the
//! cross go the last bit by itself (`leap`), in a moment; the stick moved
//! again ends that at once.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::Close;

/// So long it takes.
const TAKES: Duration = Duration::from_millis(130);
/// The map takes where the cross was put with the stick, for so long more.
const TAKEN: Duration = Duration::from_millis(50);
/// The stick is let go for so long first.
const RESTS: Duration = Duration::from_millis(50);
/// And the map stands for so long: it glides on for a moment, and between
/// two of the game's frames it seems to stand.
const STANDS: Duration = Duration::from_millis(60);
/// The stick at more than this is the player's.
const MOVED: f32 = 0.2;
/// Hardly pushed: the map looks where its cross is, and does not go on.
const TOUCH: f32 = 0.35;
/// Closer than this, in units, it is there.
const THERE: f32 = 3.0;
/// Farther than this from the pin it was drawn to last, that one was left.
const LEFT: f32 = 11.0;

type At = (f32, f32);

/// The cross on its way to a pin.
#[derive(Clone, Copy)]
struct Goes {
    from: At,
    to: At,
    /// Where it was put last.
    put: At,
    since: Instant,
}

/// What the map's cross stands on, for our pins.
pub enum On<'a> {
    /// These are near it, the nearest first.
    Pins(&'a [Close]),
    /// A sign of the game's own has it.
    TheirSign,
    /// The mouse points, or our filter is open.
    NotOurs,
}

/// How often it was let go, by what came of it (for the log).
#[derive(Debug, Default, Clone, Copy)]
struct Went {
    drawn: u32,
    there: u32,
    none_near: u32,
    just_left: u32,
    their_sign: u32,
    not_ours: u32,
    not_put: u32,
}

struct State {
    went: Option<Went>,
    /// When the player's stick was moved last, and not looked at since.
    moved: Option<Instant>,
    /// The pin it was drawn to last, where the cross is on it, and how far
    /// from there it was taken since.
    last: Option<(usize, At, f32)>,
    goes: Option<Goes>,
}

static STATE: Mutex<State> = Mutex::new(State {
    went: None,
    moved: None,
    last: None,
    goes: None,
});
/// Our pins are on the game's open map (as cheap as a load, for its pad).
static SHOWS: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Our pins show on the game's map, or not any more.
pub fn shows(on: bool) {
    if SHOWS.swap(on, Ordering::AcqRel) != on {
        let mut s = state();
        (s.moved, s.last, s.goes) = (None, None, None);
        if let Some(went) = s.went.take() {
            tracing::info!(?went, "the game's map: the cross and our pins");
        }
    }
}

/// Which of the pins near the cross it goes to: the nearest, but not the one
/// it was just taken away from (`left`).
fn chosen(close: &[Close], left: Option<usize>) -> Option<Close> {
    (close.iter())
        .find(|c| left != Some(c.place) || c.far < LEFT)
        .copied()
}

/// Whether the cross, `now` from the pin it was on and `most` at the most
/// since then, goes away from it: else it was brought back.
fn leaves(now: f32, most: f32) -> bool {
    now > most * 0.8
}

fn far(a: At, b: At) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// It is not ours to draw any more: the mouse points, or our filter is open.
pub fn let_go() {
    if SHOWS.load(Ordering::Acquire) {
        state().goes = None;
    }
}

/// The map stands since `since`, its cross on `on`.
pub fn stands(since: Instant, on: &On) {
    if since.elapsed() < STANDS {
        return;
    }
    let mut s = state();
    if !s.moved.is_some_and(|at| at.elapsed() >= RESTS) || s.goes.is_some() {
        return;
    }
    s.moved = None;
    let at = crate::mark::cursor();
    let left = (s.last.zip(at))
        .filter(|((_, on, most), at)| leaves(far(*at, *on), *most))
        .map(|(last, _)| last.0);
    let mut went = s.went.unwrap_or_default();
    let close = match on {
        On::Pins(close) => *close,
        On::TheirSign => {
            went.their_sign += 1;
            &[]
        }
        On::NotOurs => {
            went.not_ours += 1;
            &[]
        }
    };
    let to = chosen(close, left);
    if let Some(to) = to {
        s.last = Some((to.place, to.to, 0.0));
    } else if !close.iter().any(|c| Some(c.place) == left) {
        s.last = None;
    }
    let away = to.map(|c| c.far);
    tracing::debug!(near = close.len(), ?away, "the map's cross was let go");
    match to {
        Some(to) if to.far > THERE => {
            if let Some(from) = at {
                went.drawn += 1;
                s.goes = Some(Goes {
                    from,
                    to: to.to,
                    put: from,
                    since: Instant::now(),
                });
            } else {
                went.not_put += 1;
            }
        }
        Some(_) => went.there += 1,
        None if !close.is_empty() => went.just_left += 1,
        None if matches!(on, On::Pins(_)) => went.none_near += 1,
        None => {}
    }
    s.went = Some(went);
}

/// Where it is after `t` of the way (0 to 1): fast at first, and gently
/// there.
fn on_the_way(from: At, to: At, t: f32) -> At {
    let left = (1.0 - t.clamp(0.0, 1.0)).powi(3);
    (to.0 + (from.0 - to.0) * left, to.1 + (from.1 - to.1) * left)
}

/// The left stick as the game is to have it, asked as it reads its pad;
/// None: as it is.
pub fn stick(is: At) -> Option<At> {
    if !SHOWS.load(Ordering::Acquire) {
        return None;
    }
    let mut s = state();
    if is.0.hypot(is.1) > MOVED {
        s.moved = Some(Instant::now());
        s.goes = None;
        if let Some((_, on, most)) = &mut s.last
            && let Some(at) = crate::mark::cursor()
        {
            *most = most.max(far(at, *on));
        }
        return None;
    }
    let mut goes = s.goes?;
    let took = goes.since.elapsed();
    let next = on_the_way(goes.from, goes.to, took.as_secs_f32() / TAKES.as_secs_f32());
    let put = crate::mark::cursor().is_some_and(|at| {
        // (What the game tells of it may be a frame behind.)
        crate::leap::leap(at, next) || crate::leap::leap(goes.put, next)
    });
    if !put || took > TAKES + TAKEN {
        if let Some(went) = s.went.as_mut().filter(|_| !put) {
            went.not_put += 1;
        }
        tracing::debug!(
            place = s.last.map(|l| l.0),
            there = put,
            "the cross was drawn to a pin"
        );
        s.goes = None;
        return None;
    }
    goes.put = next;
    s.goes = Some(goes);
    let (dx, dy) = (goes.to.0 - goes.from.0, goes.to.1 - goes.from.1);
    let far = dx.hypot(dy).max(0.01);
    Some((dx / far * TOUCH, dy / far * TOUCH))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_but_not_the_one_left() {
        let pin = |place, far| Close {
            place,
            far,
            to: (0.0, 0.0),
        };
        let near = [pin(7, 15.0), pin(8, 30.0)];
        assert_eq!(chosen(&near, None), Some(near[0]));
        assert_eq!(chosen(&near, Some(7)), Some(near[1]));
        assert_eq!(chosen(&near[..1], Some(7)), None);
        // (Hardly moved off it: back.)
        assert_eq!(chosen(&[pin(7, 6.0)], Some(7)), Some(pin(7, 6.0)));
        assert_eq!(chosen(&[], None), None);
    }

    #[test]
    fn brought_back_it_is_drawn_again() {
        assert!(leaves(30.0, 30.0) && leaves(90.0, 100.0));
        assert!(!leaves(30.0, 100.0));
    }

    #[test]
    fn it_goes_all_the_way() {
        let (from, to) = ((10.0, 20.0), (30.0, -20.0));
        assert_eq!(on_the_way(from, to, 0.0), from);
        assert_eq!(on_the_way(from, to, 1.0), to);
        assert_eq!(on_the_way(from, to, 7.0), to);
        let half = on_the_way(from, to, 0.5);
        assert!(half.0 > 20.0 && half.1 < 0.0);
    }

    #[test]
    fn without_the_map_the_stick_is_the_players() {
        assert_eq!(stick((1.0, 0.0)), None);
        assert_eq!(stick((0.0, 0.0)), None);
    }
}
