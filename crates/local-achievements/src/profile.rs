//! The criminal profiles of Jason and Lucia, for the statistics: only read,
//! from the game's own memory, never written.
//!
//! Each of the two has a record whose start is always the same few numbers
//! (as 32-bit words: 50, 100, 100, 100, 1, then two of their own, then 100,
//! 100, 100, 2, 99), with the profile's score as a float 0x40 in: whole,
//! from -100 (a psychopath) to +10 (a professional). The two of their own
//! tell whose it is: 40 and 90 Jason's, 60 and 100 Lucia's. Where the records
//! are changes with each start of the game, so they are looked for (in the
//! background, as it takes a while) and then only read again.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

use crate::stats::{copy, regions};

/// The words the record starts with, after its first one.
const HEAD: [u32; 5] = [50, 100, 100, 100, 1];
/// The words after the two of its own.
const TAIL: [u32; 5] = [100, 100, 100, 2, 99];
/// Where the score is, from the record's start.
const SCORE: usize = 0x40;
const LONG: usize = SCORE + 4;
/// The two of their own: Jason's, then Lucia's.
const WHOSE: [(u32, u32); 2] = [(40, 90), (60, 100)];
/// How long it waits before looking again while not found: twice as long
/// each time, up to 32 times that (some 48 min), as a look through all of
/// the memory costs.
const AGAIN: Duration = Duration::from_secs(90);

struct Kept {
    at: [Option<usize>; 2],
    looking: bool,
    looked: Option<Instant>,
    /// Looks in a row that did not find both.
    fails: u32,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    at: [None, None],
    looking: false,
    looked: None,
    fails: 0,
});

fn words(m: &[u8], from: usize, n: usize) -> impl Iterator<Item = u32> + '_ {
    m[from..from + 4 * n]
        .as_chunks::<4>()
        .0
        .iter()
        .map(|w| u32::from_le_bytes(*w))
}

/// Whose the record at the start of `m` is, and its score; None when it is
/// none.
fn record(m: &[u8]) -> Option<(usize, f32)> {
    if m.len() < LONG || !words(m, 4, 5).eq(HEAD) || !words(m, 32, 5).eq(TAIL) {
        return None;
    }
    let mut own = words(m, 24, 2);
    let own = (own.next()?, own.next()?);
    let who = WHOSE.iter().position(|&w| w == own)?;
    let score = f32::from_le_bytes(m[SCORE..LONG].try_into().ok()?);
    // (Copies that are not in use have anything there.)
    let fair = score.is_finite() && (-100.0..=10.0).contains(&score) && score.fract() == 0.0;
    fair.then_some((who, score))
}

/// The score of the record at `at`, if it is still one of `who`'s.
fn read(at: usize, who: usize) -> Option<f32> {
    let mut m = [0u8; LONG];
    copy(at, &mut m).then_some(())?;
    record(&m).filter(|r| r.0 == who).map(|r| r.1)
}

/// Looks through the game's heaps for the two records.
fn look() -> [Option<usize>; 2] {
    const CHUNK: usize = 8 << 20;
    let mut found = [None, None];
    let mut buf = vec![0u8; CHUNK + LONG];
    'all: for (base, size) in regions() {
        let mut at = 0;
        while at < size {
            let n = (size - at).min(CHUNK + LONG);
            if !copy(base + at, &mut buf[..n]) {
                at += CHUNK;
                continue;
            }
            let m = &buf[..n];
            // (The records start on a word, and their second word is 50.)
            let mut i = 0;
            while i + LONG <= m.len() && i < CHUNK {
                if m[i + 4] == 50
                    && m[i + 5..i + 8] == [0, 0, 0]
                    && let Some((who, _)) = record(&m[i..])
                    && found[who].is_none()
                {
                    found[who] = Some(base + at + i);
                    if found.iter().all(Option::is_some) {
                        break 'all;
                    }
                }
                i += 4;
            }
            at += CHUNK;
        }
    }
    found
}

/// The scores of Jason and Lucia as far as they are known now; where one is
/// not, it is looked for (in the background).
pub fn scores() -> [Option<f32>; 2] {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let mut out = [None, None];
    for (who, at) in kept.at.iter_mut().enumerate() {
        out[who] = at.and_then(|a| read(a, who));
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
                jason = at[0].is_some(),
                lucia = at[1].is_some(),
                took = ?took.elapsed(),
                "the criminal profiles looked for"
            );
            let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
            let mut new = false;
            for (kept, at) in kept.at.iter_mut().zip(at) {
                if at.is_some() && *kept != at {
                    *kept = at;
                    new = true;
                }
            }
            kept.fails = if kept.at.iter().all(Option::is_some) {
                0
            } else {
                kept.fails + 1
            };
            kept.looking = false;
            kept.looked = Some(Instant::now());
            drop(kept);
            // (The page, if it shows, without them yet.)
            if new {
                larp_achievements::found_later();
            }
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn made(own: (u32, u32), score: f32) -> Vec<u8> {
        let mut w = vec![7u32];
        w.extend(HEAD);
        w.extend([own.0, own.1]);
        w.extend(TAIL);
        w.extend([0, 0, 0]);
        let mut m: Vec<u8> = w.iter().flat_map(|w| w.to_le_bytes()).collect();
        m.extend(score.to_le_bytes());
        m
    }

    #[test]
    fn a_record_is_known_by_its_words_and_whose_by_its_own() {
        assert_eq!(made((40, 90), -85.0).len(), LONG);
        assert_eq!(record(&made((40, 90), -85.0)), Some((0, -85.0)));
        assert_eq!(record(&made((60, 100), -44.0)), Some((1, -44.0)));
        assert_eq!(record(&made((60, 100), 0.5)), None);
        assert_eq!(record(&made((60, 100), -101.0)), None);
        assert_eq!(record(&made((1, 2), -4.0)), None);
    }
}
