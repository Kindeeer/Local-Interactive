//! How far the achievements are, read from the game's own list of them,
//! which it fills as a save is loaded and as it is played. Only read; where
//! it is, is of one build of the game (1.0.2.1), and elsewhere there is no
//! such list.

use std::collections::BTreeMap;
use std::time::Duration;

use crate::input::read_into;

/// The game's list: the one for all of them, then each by its number.
const LIST: usize = 0x713_4028;
const ROWS: usize = 55;
const ROW: usize = 0x28;
/// The number of the one for all.
const WHOLE: u32 = 1000;

/// The rows' numbers and percents, or None where that is no such list.
fn rows(bytes: &[u8]) -> Option<BTreeMap<u32, u8>> {
    let word = |row: usize, at: usize| {
        let at = row * ROW + at;
        let four = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    let mut all = BTreeMap::new();
    for row in 0..ROWS {
        let (index, number, percent) = (word(row, 0xc)?, word(row, 0x10)?, word(row, 0x14)?);
        let its = if row == 0 { WHOLE } else { row as u32 };
        if index != row as u32 || number != its || percent > 100 {
            return None;
        }
        all.insert(number, percent as u8);
    }
    Some(all)
}

/// Those that went up since `was`, which has them from then on. (Another
/// save's lower ones are not told; they are when they go up again.)
fn went_up(was: &mut BTreeMap<u32, u8>, now: &BTreeMap<u32, u8>) -> BTreeMap<u32, u8> {
    let up = now.iter().map(|(&n, &p)| (n, p));
    let up = up
        .filter(|(n, p)| *p > was.get(n).copied().unwrap_or(0))
        .collect();
    was.clone_from(now);
    up
}

/// Whether the game has filled it (it is empty in its file).
#[allow(dead_code)]
pub(crate) fn filled(image: usize) -> bool {
    let mut bytes = [0u8; ROWS * ROW];
    read_into(image + LIST, &mut bytes) && rows(&bytes).is_some()
}

/// Looks at the list once a second for as long as the game runs.
pub fn follow(image: usize) {
    let (mut was, mut seen) = (BTreeMap::new(), false);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut bytes = [0u8; ROWS * ROW];
        if !read_into(image + LIST, &mut bytes) {
            continue;
        }
        let Some(now) = rows(&bytes) else {
            continue;
        };
        if !seen {
            seen = true;
            tracing::info!("the game's own list of achievements is read");
        }
        let up = went_up(&mut was, &now);
        if !up.is_empty() && !crate::built_in() {
            larp_achievements::noted(up);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(percent: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut bytes = vec![0u8; ROWS * ROW];
        for row in 0..ROWS {
            let number = if row == 0 { WHOLE } else { row as u32 };
            for (at, v) in [(0xc, row as u32), (0x10, number), (0x14, percent(row))] {
                bytes[row * ROW + at..row * ROW + at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn the_games_list_is_read() {
        let all = rows(&list(|row| row as u32)).unwrap();
        assert_eq!(all.len(), ROWS);
        assert_eq!((all[&WHOLE], all[&1], all[&54]), (0, 1, 54));
        // Not filled yet, another build's, or more than a percent.
        assert_eq!(rows(&vec![0; ROWS * ROW]), None);
        assert_eq!(rows(&list(|_| 101)), None);
        assert_eq!(rows(&[0; 8]), None);
    }

    #[test]
    fn only_what_went_up_is_told() {
        let of = |all: &[(u32, u8)]| all.iter().copied().collect::<BTreeMap<_, _>>();
        let mut was = BTreeMap::new();
        assert!(went_up(&mut was, &of(&[(1, 0), (2, 0)])).is_empty());
        assert_eq!(went_up(&mut was, &of(&[(1, 40), (2, 0)])), of(&[(1, 40)]));
        assert!(went_up(&mut was, &of(&[(1, 40), (2, 0)])).is_empty());
        // Another save, then further on in it.
        assert!(went_up(&mut was, &of(&[(1, 10), (2, 0)])).is_empty());
        let up = went_up(&mut was, &of(&[(1, 20), (2, 100)]));
        assert_eq!(up, of(&[(1, 20), (2, 100)]));
    }
}
