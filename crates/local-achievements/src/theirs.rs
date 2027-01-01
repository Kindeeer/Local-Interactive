//! The icons the game has on its maps right now, its own among them: only
//! read, from the one table it keeps them all in. By them the places the game
//! has a sign for itself are known, so that ours does not lie on it (of the
//! cash machines it shows only the nearest one or two, as one comes near).

use std::sync::Mutex;
use std::time::{Duration, Instant};

use crate::input::{read_into, read_u64};

/// Its table of icons (as it finds one by its number, `icons`: where that is
/// the code known, so is the table).
const TABLE: usize = 0x7bc_6828;
/// What a place is of that is only told by where it is, and one that is told
/// by a thing it goes with: both say it at the same spot.
const PLACE_OF: [usize; 2] = [0x66e_0090, 0x619_7250];
/// So much of an icon is read; and in it: its place, its picture, its number,
/// and whether it is to go.
const LONG: usize = 0x150;
const PLACE: usize = 0xb0;
const SPRITE: usize = 0x100;
const NUMBER: usize = 0x140;
const GOES: usize = 0x14a;
/// It has room for no more than so many, each no larger than that.
const MOST: usize = 0x4000;
const LARGE: usize = 0x400;
/// How often it is looked.
const EVERY: Duration = Duration::from_millis(400);

/// One of its icons.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Icon {
    pub number: u32,
    pub sprite: u32,
    pub at: [f32; 3],
}

/// Looks at them now and then, while the kinds chosen over the game's map
/// have any that the game may show too.
pub fn tick() {
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let Ok(mut next) = NEXT.try_lock() else {
        return;
    };
    let now = Instant::now();
    if next.is_some_and(|at| now < at) || !crate::icons::can() {
        return;
    }
    *next = Some(now + EVERY);
    let wanted = larp_achievements::games_signs_wanted();
    let there = if wanted.is_empty() {
        Vec::new()
    } else {
        // (Not to be read just now, those before stay.)
        let Some(there) = all(crate::here::image(), |sprite| wanted.contains(&sprite)) else {
            return;
        };
        there
    };
    let signs: Vec<larp_achievements::GamesSign> = (there.iter())
        .map(|i| (i.number, i.sprite, (i.at[0], i.at[1])))
        .collect();
    larp_achievements::games_signs(&signs);
}

fn u32_at(b: &[u8], at: usize) -> u32 {
    u32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]])
}

fn u64_at(b: &[u8], at: usize) -> u64 {
    u64::from(u32_at(b, at)) | u64::from(u32_at(b, at + 4)) << 32
}

/// Those with these pictures that are somewhere; None where the table is not
/// one.
pub fn all(image: usize, of: impl Fn(u32) -> bool) -> Option<Vec<Icon>> {
    let table = read_u64(image + TABLE).filter(|&t| t > 0x1_0000)? as usize;
    let mut head = [0u8; 0x38];
    read_into(table, &mut head).then_some(())?;
    let (first, marks) = (u64_at(&head, 0) as usize, u64_at(&head, 0x28) as usize);
    let (each, room) = (u32_at(&head, 8) as usize, u32_at(&head, 0xc) as usize);
    let used = u32_at(&head, 0x30);
    let sane = room <= MOST && (LONG..=LARGE).contains(&each);
    if first == 0 || marks == 0 || used == 0 || !sane {
        return None;
    }
    let mut mark = vec![0u8; room * 4];
    let mut icons = vec![0u8; room * each];
    (read_into(marks, &mut mark) && read_into(first, &mut icons)).then_some(())?;
    let there = (icons.chunks_exact(each).zip(mark.chunks_exact(4)))
        .filter(|(_, m)| u32_at(m, 0) & used == used)
        .filter(|(i, _)| i[GOES] == 0 && of(u32_at(i, SPRITE)));
    Some(there.filter_map(|(i, _)| one(image, i)).collect())
}

fn one(image: usize, icon: &[u8]) -> Option<Icon> {
    let place = u64_at(icon, PLACE) as usize;
    let mut told = [0u8; 0x20];
    if place < 0x1_0000 || !read_into(place, &mut told) {
        return None;
    }
    let of = (u64_at(&told, 0) as usize).wrapping_sub(image);
    let at = [0x10, 0x14, 0x18].map(|at| f32::from_bits(u32_at(&told, at)));
    let somewhere = at[0] != 0.0 && at.iter().all(|v| v.abs() < 50_000.0);
    (PLACE_OF.contains(&of) && somewhere).then(|| Icon {
        number: u32_at(icon, NUMBER),
        sprite: u32_at(icon, SPRITE),
        at,
    })
}
