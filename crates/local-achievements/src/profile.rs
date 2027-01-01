//! The criminal profiles of Jason and Lucia, for the statistics: only read,
//! from the game's own memory, never written.
//!
//! Each of the two has a record that starts with numbers of a known shape
//! (as 32-bit words, after the first: four of 0-100, 1, five of 0-100, 2,
//! and one that grows with the story: 50 early in it, 99 late; most of them
//! are 100, but they change as the game is played), with the
//! profile's score as a float 0x40 in: from -100 (a psychopath) to +10 (a
//! professional), by halves too. Jason's record is `APART` after Lucia's, and by the
//! two of them there they are known. Where they are changes with each start
//! of the game, so they are looked for (in the background, as it may take a
//! while) and then only read again.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::stats::{copy, regions};

/// The record's words that are the same always, by their place.
const FIXED: [(usize, u32); 2] = [(5, 1), (11, 2)];
/// The word that grows with the story, and what it is in the end.
const GROWS: usize = 12;
const GROWN: u32 = 99;
/// While it has not, the first four are at least so much, and it is: tables
/// of small numbers are not taken for a record.
const LEAST: u32 = 20;
/// The words of 0 to 100: all from the second to the eleventh.
const MOST: u32 = 100;
/// How far Jason's record is after Lucia's.
const APART: usize = 0x1710;
/// Where the score is, from the record's start.
const SCORE: usize = 0x40;
const LONG: usize = SCORE + 4;
/// How long it waits before looking again while not found: twice as long
/// each time, up to 32 times that (some 48 min), as a look through all of
/// the memory costs.
const AGAIN: Duration = Duration::from_secs(90);

struct Kept {
    at: [Option<usize>; 2],
    looking: bool,
    looked: Option<Instant>,
    /// Looks in a row that did not find them.
    fails: u32,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    at: [None, None],
    looking: false,
    looked: None,
    fails: 0,
});

/// The score of the record at the start of `m`; None when it is none.
fn record(m: &[u8]) -> Option<f32> {
    let words: &[[u8; 4]] = m.get(..LONG)?.as_chunks().0;
    let word = |i: usize| u32::from_le_bytes(words[i]);
    let shaped = FIXED.iter().all(|&(i, w)| word(i) == w)
        && (1..11).all(|i| word(i) <= MOST)
        && match word(GROWS) {
            GROWN => (1..5).all(|i| word(i) != 0),
            grows => (LEAST..=MOST).contains(&grows) && (1..5).all(|i| word(i) >= LEAST),
        };
    let score = f32::from_le_bytes(words[SCORE / 4]);
    // (Copies that are not in use have anything there.)
    let fair = (-100.0..=10.0).contains(&score) && (score == 0.0 || score.abs() >= 0.01);
    (shaped && fair).then_some(score)
}

/// Whether Lucia's record is at the start of `m`, and Jason's after it.
fn both(m: &[u8]) -> bool {
    let grows = |m: &[u8]| m.get(4 * GROWS..4 * GROWS + 4).map(<[u8]>::to_vec);
    record(m).is_some()
        && m.get(APART..)
            .is_some_and(|m2| record(m2).is_some() && grows(m2) == grows(m))
}

/// The score of the record at `at`, if there is one still.
fn read(at: usize) -> Option<f32> {
    let mut m = [0u8; LONG];
    copy(at, &mut m).then_some(())?;
    record(&m)
}

/// Looks through the game's heaps for the two records: Jason's, Lucia's.
fn look() -> Option<[usize; 2]> {
    const CHUNK: usize = 8 << 20;
    const PAST: usize = APART + LONG;
    let mut buf = vec![0u8; CHUNK + PAST];
    for (base, size) in regions() {
        let mut at = 0;
        while at < size {
            let n = (size - at).min(CHUNK + PAST);
            if !copy(base + at, &mut buf[..n]) {
                at += CHUNK;
                continue;
            }
            let m = &buf[..n];
            // (The records start on a word; first by what is quick to see.)
            let mut i = 0;
            while i + PAST <= m.len() && i < CHUNK {
                if m[i + 44] == 2 && m[i + 20] == 1 && m[i + 48] >= LEAST as u8 && both(&m[i..]) {
                    let lucia = base + at + i;
                    return Some([lucia + APART, lucia]);
                }
                i += 4;
            }
            at += CHUNK;
        }
    }
    None
}

/// The scores of Jason and Lucia as far as they are known now; where one is
/// not, it is looked for (in the background).
pub fn scores() -> [Option<f32>; 2] {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = [None, None];
    for (who, at) in kept.at.iter_mut().enumerate() {
        out[who] = at.and_then(read);
        if out[who].is_none() {
            *at = None;
        }
    }
    let wait = AGAIN * (1 << kept.fails.min(5));
    let due = kept.looked.is_none_or(|t| t.elapsed() >= wait);
    if out.iter().any(Option::is_none) && !kept.looking && due {
        kept.looking = true;
        std::thread::spawn(|| {
            // SAFETY: this thread's own priority.
            unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
            let took = Instant::now();
            let at = look();
            tracing::info!(
                found = at.is_some(),
                took = ?took.elapsed(),
                "the criminal profiles looked for"
            );
            let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
            let new = at.map(|at| at.map(Some)).filter(|at| *at != kept.at);
            if let Some(at) = new {
                kept.at = at;
            }
            kept.fails = if at.is_some() { 0 } else { kept.fails + 1 };
            kept.looking = false;
            kept.looked = Some(Instant::now());
            drop(kept);
            // (The page, if it shows, without them yet.)
            if new.is_some() {
                larp_achievements::found_later();
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(words: [u32; 10], score: f32) -> Vec<u8> {
        grown(words, 99, score)
    }

    fn grown(words: [u32; 10], grows: u32, score: f32) -> Vec<u8> {
        let mut w = vec![7u32];
        w.extend(words);
        w.extend([2, grows, 0, 0, 0]);
        let mut m: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
        m.extend(score.to_le_bytes());
        m
    }

    #[test]
    fn the_records_are_known_by_their_shape_and_place() {
        // (As they were in the game; the third of Lucia's last five was 100
        // before.)
        let lucia = made([50, 100, 100, 100, 1, 60, 100, 90, 100, 100], -60.0);
        let jason = made([50, 100, 100, 100, 1, 40, 90, 100, 100, 100], -65.0);
        assert_eq!((lucia.len(), jason.len()), (LONG, LONG));
        assert_eq!((record(&lucia), record(&jason)), (Some(-60.0), Some(-65.0)));
        let other = [50, 100, 100, 100, 1, 60, 100, 90, 100, 101];
        assert_eq!(record(&made(other, -60.0)), None);
        let fair = [50, 100, 100, 100, 1, 60, 100, 90, 100, 100];
        // (By halves too, as Lucia's was after a while of playing.)
        assert_eq!(record(&made(fair, -60.5)), Some(-60.5));
        assert_eq!(record(&made(fair, 0.0)), Some(0.0));
        assert_eq!(record(&made(fair, 1e-30)), None);
        assert_eq!(record(&made(fair, f32::NAN)), None);
        assert_eq!(record(&made(fair, -101.0)), None);
        // One alone is a copy.
        let mut m = lucia.clone();
        assert!(!both(&m));
        m.resize(APART, 0);
        m.extend(jason);
        assert!(both(&m) && !both(&m[4..]));
    }

    #[test]
    fn they_are_known_early_in_the_story_too() {
        // (As they were in the game in its second chapter.)
        let mut m = grown([50, 100, 100, 100, 1, 40, 65, 65, 75, 50], 50, -18.0);
        let jason = grown([50, 100, 100, 100, 1, 80, 85, 80, 75, 75], 50, -58.4);
        assert_eq!((record(&m), record(&jason)), (Some(-18.0), Some(-58.4)));
        m.resize(APART, 0);
        let late = made([50, 100, 100, 100, 1, 80, 85, 80, 75, 75], -58.4);
        assert!(!both(&[m.clone(), late].concat()));
        assert!(both(&[m, jason].concat()));
        // A table of small numbers is none.
        let small = grown([1, 2, 3, 4, 1, 2, 3, 4, 5, 6], 7, 0.0);
        assert_eq!(record(&small), None);
        assert_eq!(record(&grown([1; 10], 50, 0.0)), None);
    }
}
