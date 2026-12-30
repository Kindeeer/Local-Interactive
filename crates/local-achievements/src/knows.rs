//! Two things more the game knows of a save, so that what was done with no
//! mod there to see it is known too:
//!
//! - when an encounter may come again: its table has each with the time, and
//!   one that never will has the last there is
//!   (`larp_achievements::encounters_over`);
//! - what the two of them carry, a gym's membership among it
//!   (`larp_achievements::memberships`).
//!
//! The table is only read, through the system; for the other the game is
//! asked by its functions for scripts, on its own thread. Neither where the
//! game's code is not, byte for byte, the one known (1.0.2.1).

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::Over;

use crate::stats::copy;
use crate::straight::{ask, known};

const EVERY: Duration = Duration::from_secs(3);

// ------------------------------------------------------- the encounters' table

/// Where in the image it is: how many groups of sixteen there are, how many
/// are taken, and where they are.
const TABLE: usize = 0x7bd_6130;
/// A group: a byte for each of its sixteen (the highest bit: nothing there),
/// then each: its name, and until when it does not come.
const GROUP: usize = 0x110;
const EACH: usize = 16;
/// More groups than it ever has.
const MOST: usize = 4096;
/// It does not come again.
const NEVER: u32 = u32::MAX;
/// The game's code that puts one in, and that finds its place.
const CODE: [(usize, usize, u64); 2] = [
    (0x122_4308, 0xe0, 0x4ffd_171e_6dc8_4f75),
    (0x1df_e640, 0x110, 0x7537_d049_8ddc_cd13),
];

/// All in the table whose head is at `at`, each with its time; none when it
/// is no such table.
fn table(at: usize, copy: impl Fn(usize, &mut [u8]) -> bool) -> Option<Vec<(Over, u32)>> {
    let mut head = [0u8; 16];
    copy(at, &mut head).then_some(())?;
    let word = |m: &[u8], i: usize| u32::from_le_bytes(m[i..i + 4].try_into().unwrap());
    let long = |m: &[u8], i: usize| u64::from_le_bytes(m[i..i + 8].try_into().unwrap());
    let (groups, n) = (word(&head, 0) as usize, word(&head, 4) as usize);
    if n == 0 {
        return Some(Vec::new());
    }
    if groups > MOST || !groups.is_power_of_two() || n > groups * EACH {
        return None;
    }
    let mut all = vec![0u8; groups * GROUP];
    copy(usize::try_from(long(&head, 8)).ok()?, &mut all).then_some(())?;
    let mut out = Vec::with_capacity(n);
    for group in all.chunks_exact(GROUP) {
        let (there, each) = group.split_at(EACH);
        for (one, _) in each
            .chunks_exact(EACH)
            .zip(there)
            .filter(|(_, b)| **b < 0x80)
        {
            let name = long(one, 0);
            let of = Over {
                which: (name >> 16) as u32,
                kind: (name >> 8) as u8,
                nth: name as u8 as i8,
            };
            // (Nothing else is in a name.)
            (name >> 48 == 0 && of.which != 0).then_some(())?;
            out.push((of, word(one, 8)));
        }
    }
    (out.len() == n).then_some(out)
}

// -------------------------------------------------------------- what they carry

/// How much of a thing one carries, and whether somebody's things are there.
const COUNT: usize = 0x3e8_a820;
const THERE: usize = 0x3e8_a450;
const ASKED: [(usize, usize, u64); 2] = [
    (COUNT, 0x5a, 0x10d9_ce88_89cf_1596),
    (THERE, 0x52, 0x87ed_6e8c_2792_2c06),
];
/// Hers, and his.
const WHOSE: [u32; 2] = [0xc000_0002, 0xc000_0003];

/// The game is to be asked, on its thread.
static ASK: AtomicBool = AtomicBool::new(false);
static TOLD: Mutex<Option<Vec<u32>>> = Mutex::new(None);

/// On the game's thread, where it asks for its pad or its keys.
pub fn on_the_games_thread() {
    if !ASK.load(Ordering::Acquire) || !crate::tele::in_play() {
        return;
    }
    ASK.store(false, Ordering::Release);
    // SAFETY: known (`tick` asks for nothing else), on the game's thread.
    let call = |at: usize, with: &[u64]| unsafe { ask(at, with) }[0];
    let mut has = Vec::new();
    for whose in WHOSE.map(u64::from) {
        if call(THERE, &[whose]) & 0xff == 0 {
            continue;
        }
        for &thing in larp_achievements::memberships() {
            let n = call(COUNT, &[whose, u64::from(thing), 0]) as i32;
            #[cfg(feature = "pilot")]
            tracing::info!("CARRIES {whose:08x} {thing:08x} {n}");
            if n > 0 && !has.contains(&thing) {
                has.push(thing);
            }
        }
    }
    if let Ok(mut told) = TOLD.try_lock() {
        *told = Some(has);
    }
}

/// Each tick of the page's thread in play.
pub fn tick() {
    struct State {
        can: Option<(bool, bool)>,
        next: Option<Instant>,
    }
    static STATE: Mutex<State> = Mutex::new(State {
        can: None,
        next: None,
    });
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if s.next.is_some_and(|n| now < n) {
        return;
    }
    s.next = Some(now + EVERY);
    let image = crate::here::image();
    if image == 0 {
        return;
    }
    let (reads, asks) = *s.can.get_or_insert_with(|| {
        let can = (known(image, &CODE), known(image, &ASKED));
        tracing::info!(encounters = can.0, carried = can.1, "what the game knows");
        larp_achievements::knows(can.0, can.1);
        can
    });
    if reads && let Some(all) = table(image + TABLE, copy) {
        #[cfg(feature = "pilot")]
        pilot(&all);
        let over = all.iter().filter(|(_, until)| *until == NEVER);
        let over: Vec<Over> = over.map(|(of, _)| *of).collect();
        larp_achievements::encounters_over(&over);
    }
    if asks {
        let told = TOLD.lock().unwrap_or_else(PoisonError::into_inner).take();
        if let Some(has) = told {
            larp_achievements::carried(&has);
        }
        ASK.store(true, Ordering::Release);
    }
}

/// For the pilot: the table, in a file.
#[cfg(feature = "pilot")]
fn pilot(all: &[(Over, u32)]) {
    let lines = all
        .iter()
        .map(|(o, t)| format!("{:08x}\t{}\t{}\t{t:08x}\n", o.which, o.kind, o.nth));
    let _ = std::fs::write("encounters.tsv", lines.collect::<String>());
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A table as the game has it, in a memory of its own from 0x1000 on.
    fn made(groups: u32, n: u32, all: &[(usize, u64, u32)]) -> impl Fn(usize, &mut [u8]) -> bool {
        let mut m = vec![0u8; 0x10 + groups as usize * GROUP];
        m[..4].copy_from_slice(&groups.to_le_bytes());
        m[4..8].copy_from_slice(&n.to_le_bytes());
        m[8..16].copy_from_slice(&0x1010u64.to_le_bytes());
        for g in 0..groups as usize {
            m[0x10 + g * GROUP..][..EACH].fill(0x80);
        }
        for &(at, name, until) in all {
            let group = 0x10 + at / EACH * GROUP;
            m[group + at % EACH] = 0x33;
            let one = group + EACH + at % EACH * EACH;
            m[one..one + 8].copy_from_slice(&name.to_le_bytes());
            m[one + 8..one + 12].copy_from_slice(&until.to_le_bytes());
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
    fn the_table_is_read_as_it_is() {
        let one = |which, kind, nth| Over { which, kind, nth };
        let all = [(3, 0x8cb9_46ac_0204, NEVER), (21, 0xd9d7_f78e_00ff, 77)];
        let is = vec![
            (one(0x8cb9_46ac, 2, 4), NEVER),
            (one(0xd9d7_f78e, 0, -1), 77),
        ];
        assert_eq!(table(0x1000, made(2, 2, &all)), Some(is));
        assert_eq!(table(0x1000, made(0, 0, &[])), Some(vec![]));
        // Another number of them than it says, no such groups, no such name,
        // nowhere.
        assert_eq!(table(0x1000, made(2, 3, &all)), None);
        assert_eq!(table(0x1000, made(3, 2, &all)), None);
        assert_eq!(table(0x1000, made(2, 1, &[(0, 1 << 60, 7)])), None);
        assert_eq!(table(0x9000, made(2, 2, &all)), None);
        // Not in this process.
        tick();
        on_the_games_thread();
    }

    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn it_is_in_the_games_file() {
        crate::straight::in_the_games_file(&CODE);
        crate::straight::in_the_games_file(&ASKED);
    }
}
