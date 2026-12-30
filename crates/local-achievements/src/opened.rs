//! What was opened of the things that can be, all over the map: the game
//! keeps a list of it with the save, each thing by its model and where it is.
//! So a loot box or a Scoop emptied with no mod there to see it is known too
//! (`larp_achievements::loot_opened`).
//!
//! The list is only read, through the system, and never where the game's code
//! that goes through it is not, byte for byte, the one known (1.0.2.1): that
//! has where it is and how it is laid out.

use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use crate::stats::copy;

/// Where in the image the list is: room for so many, how many there are, and
/// where they are.
const LIST: usize = 0x76d_47d8;
/// One of it: its model, where it is, and flags.
const ROW: usize = 24;
/// More than it ever has.
const MOST: usize = 1 << 16;
/// The game's code that goes through it, and that puts it together.
const CODE: [(usize, usize, u64); 2] = [
    (0x1b4_514b, 0x70, 0xe7df_48b3_6b07_34f2),
    (0x265_57a4, 0x84, 0x155c_dfd7_c0f3_f61b),
];
const EVERY: Duration = Duration::from_secs(3);

type Row = (u64, [f32; 3]);

/// The rows of the list whose head is at `at`; none when it is no such list.
fn rows(at: usize, copy: impl Fn(usize, &mut [u8]) -> bool) -> Option<Vec<Row>> {
    let mut head = [0u8; 16];
    copy(at, &mut head).then_some(())?;
    let word = |m: &[u8], i: usize| u32::from_le_bytes(m[i..i + 4].try_into().unwrap());
    let long = |m: &[u8], i: usize| u64::from_le_bytes(m[i..i + 8].try_into().unwrap());
    let (room, n, first) = (word(&head, 0), word(&head, 4), long(&head, 8));
    let (room, n) = (room as usize, n as usize);
    if n > room || room > MOST {
        return None;
    }
    if n == 0 {
        return Some(Vec::new());
    }
    let mut all = vec![0u8; n * ROW];
    copy(usize::try_from(first).ok()?, &mut all).then_some(())?;
    (all.chunks_exact(ROW))
        .map(|m| {
            let at = [8, 12, 16].map(|i| f32::from_bits(word(m, i)));
            // (Leonida is no larger.)
            let is = at.iter().all(|v| v.is_finite() && v.abs() < 50_000.0);
            is.then(|| (long(m, 0), at))
        })
        .collect()
}

/// Each tick of the page's thread in play.
pub fn tick() {
    struct State {
        can: Option<bool>,
        next: Option<Instant>,
    }
    static STATE: Mutex<State> = Mutex::new(State {
        can: None,
        next: None,
    });
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if s.can == Some(false) || s.next.is_some_and(|n| now < n) {
        return;
    }
    s.next = Some(now + EVERY);
    let image = crate::here::image();
    if image == 0 {
        return;
    }
    if s.can.is_none() {
        let can = crate::straight::known(image, &CODE);
        tracing::info!(can, "reading what was opened");
        s.can = Some(can);
        if !can {
            return;
        }
    }
    let Some(all) = rows(image + LIST, copy) else {
        return;
    };
    #[cfg(feature = "pilot")]
    pilot(&all);
    larp_achievements::loot_opened(&all);
}

/// For the pilot: the list, in a file, as it changes.
#[cfg(feature = "pilot")]
fn pilot(all: &[Row]) {
    static WAS: Mutex<Vec<Row>> = Mutex::new(Vec::new());
    let mut was = WAS.lock().unwrap_or_else(PoisonError::into_inner);
    if *was == all {
        return;
    }
    for (model, at) in all.iter().filter(|r| !was.contains(r)).take(12) {
        tracing::info!("OPENED {model:016x} {at:.2?} of {}", all.len());
    }
    let lines = (all.iter()).map(|(m, p)| format!("{m:016x}\t{}\t{}\t{}\n", p[0], p[1], p[2]));
    let _ = std::fs::write("opened.tsv", lines.collect::<String>());
    *was = all.to_vec();
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A list as the game has it, in a memory of its own from 0x1000 on.
    fn made(room: u32, n: u32, rows: &[Row]) -> impl Fn(usize, &mut [u8]) -> bool {
        let mut m = Vec::new();
        m.extend(room.to_le_bytes());
        m.extend(n.to_le_bytes());
        m.extend(0x1010u64.to_le_bytes());
        for (model, at) in rows {
            m.extend(model.to_le_bytes());
            m.extend(at.iter().flat_map(|v| v.to_le_bytes()));
            m.extend([1, 0xcd, 0xcd, 0xcd]);
        }
        move |at, to| {
            let from = at.wrapping_sub(0x1000);
            let got = from.checked_add(to.len()).and_then(|end| m.get(from..end));
            got.is_some_and(|got| {
                to.copy_from_slice(got);
                true
            })
        }
    }

    #[test]
    fn the_list_is_read_as_it_is() {
        let all = [(7, [1.0, -2.5, 3.0]), (9, [-6000.0, 4000.0, 12.0])];
        assert_eq!(rows(0x1000, made(8, 2, &all)), Some(all.to_vec()));
        assert_eq!(rows(0x1000, made(0, 0, &[])), Some(vec![]));
        // More than there is room for, more than there are, no place there is.
        assert_eq!(rows(0x1000, made(1, 2, &all)), None);
        assert_eq!(rows(0x1000, made(8, 3, &all)), None);
        assert_eq!(rows(0x9000, made(8, 2, &all)), None);
        for odd in [f32::NAN, 1e30] {
            assert_eq!(rows(0x1000, made(8, 1, &[(7, [odd, 0.0, 0.0])])), None);
        }
        // Not in this process.
        tick();
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn it_is_in_the_games_file() {
        crate::straight::in_the_games_file(&CODE);
    }
}
