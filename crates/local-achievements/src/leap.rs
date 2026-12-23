//! The cursor of the game's own map, put on a place at once: steered there
//! by the stick it takes seconds where that is far (`mark`).
//!
//! It is written in the running game's memory alone, and only where all that
//! is known of the map is found: what it is, how large its world is, and its
//! cursor where the game says that is. On another build of the game nothing
//! is written, and the stick does it.

use crate::input::read_into;

/// Where the game's image has the way to its open map: there, on by the
/// next two, and where the cursor is in it.
const FROM: usize = 0x74d_e018;
const ON: [usize; 2] = [0x10, 0x8];
const CURSOR: usize = 0x50;
/// Before the cursor: what the map is (its functions, in the image), and the
/// least and the most x and y of its world.
const IS: usize = 0xa0;
const FUNCTIONS: usize = 0x5b8_4880;
const LEAST: usize = 0x20;
const MOST: usize = 0x10;
const WORLD: [(f32, f32); 2] = [(-12_286.0, -9_854.0), (5_118.0, 13_182.0)];

type At = (f32, f32);

fn word(at: usize) -> Option<usize> {
    let mut b = [0u8; 8];
    read_into(at, &mut b).then(|| u64::from_le_bytes(b) as usize)
}

fn pair(at: usize) -> Option<At> {
    let both = word(at)? as u64;
    let one = |bits: u64| f32::from_bits(bits as u32);
    Some((one(both), one(both >> 32)))
}

/// Where the cursor of the open map is kept, which is seen at `at`, or was
/// put on `to` before; None where anything is not as it is known.
fn kept(image: usize, at: At, to: At) -> Option<usize> {
    if image == 0 {
        return None;
    }
    let mut p = word(image + FROM)?;
    for on in ON {
        p = word(p.checked_add(on)?)?;
    }
    let cursor = p.checked_add(CURSOR)?;
    let is = word(cursor.checked_sub(IS)?)? == image + FUNCTIONS
        && [pair(cursor - LEAST)?, pair(cursor - MOST)?] == WORLD;
    let has = pair(cursor)?;
    let near = |a: At| (a.0 - has.0).hypot(a.1 - has.1) < 5.0;
    (is && cursor.is_multiple_of(8) && (near(at) || near(to))).then_some(cursor)
}

/// The game's map is open, its cursor seen at `at` (only read).
pub fn is_open(at: At) -> bool {
    kept(crate::here::image(), at, at).is_some()
}

/// Puts the cursor, seen at `at`, on `to`: the map goes there as soon as
/// the stick is moved. False where that is not known to be safe.
pub fn leap(at: At, to: At) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::WriteProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let [least, most] = WORLD;
    let inside = (least.0..most.0).contains(&to.0) && (least.1..most.1).contains(&to.1);
    let Some(cursor) = kept(crate::here::image(), at, to).filter(|_| inside) else {
        return false;
    };
    let mut b = [0u8; 8];
    b[..4].copy_from_slice(&to.0.to_le_bytes());
    b[4..].copy_from_slice(&to.1.to_le_bytes());
    let mut n = 0;
    // SAFETY: this process's own memory; one that is not there any more
    // fails the call instead of faulting.
    let ok = unsafe {
        WriteProcessMemory(
            GetCurrentProcess(),
            cursor as *const _,
            b.as_ptr().cast(),
            b.len(),
            &mut n,
        )
    };
    ok != 0 && n == b.len()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The way to a map made up here, in words of 8 bytes.
    struct Made {
        image: Vec<u64>,
        list: Vec<u64>,
        one: Vec<u64>,
        map: Vec<u64>,
    }

    fn two(a: At) -> u64 {
        u64::from(a.0.to_bits()) | u64::from(a.1.to_bits()) << 32
    }

    impl Made {
        fn new(at: At) -> Made {
            let mut m = Made {
                image: vec![0; FROM / 8 + 1],
                list: vec![0; 4],
                one: vec![0; 4],
                map: vec![0; 64],
            };
            let image = m.image.as_ptr() as usize;
            // (The cursor is the map's 40th word.)
            m.map[40] = two(at);
            m.map[40 - IS / 8] = (image + FUNCTIONS) as u64;
            m.map[40 - LEAST / 8] = two(WORLD[0]);
            m.map[40 - MOST / 8] = two(WORLD[1]);
            m.one[ON[1] / 8] = (&raw const m.map[40]) as u64 - CURSOR as u64;
            m.list[ON[0] / 8] = m.one.as_ptr() as u64;
            m.image[FROM / 8] = m.list.as_ptr() as u64;
            m
        }

        fn kept(&self, at: At, to: At) -> Option<usize> {
            kept(self.image.as_ptr() as usize, at, to)
        }
    }

    #[test]
    fn only_what_is_the_map_for_sure_is_written_to() {
        let (at, to) = ((-449.0, 110.0), (1500.0, 3000.0));
        let m = Made::new(at);
        assert_eq!(m.kept(at, to), Some((&raw const m.map[40]) as usize));
        // Put there, and not seen there yet.
        assert!(Made::new(to).kept(at, to).is_some());
        // Its cursor is elsewhere than the game says.
        assert!(m.kept((700.0, 110.0), to).is_none());
        // Something else is there, or a map of another world.
        for i in [40 - IS / 8, 40 - LEAST / 8, 40 - MOST / 8] {
            let mut m = Made::new(at);
            m.map[i] += 1;
            assert!(m.kept(at, to).is_none());
        }
        // The way ends: the map is shut, or it leads out of what is there.
        for gone in [0, 8, 0x7fff_ffff_0000, u64::MAX] {
            let mut m = Made::new(at);
            m.one[ON[1] / 8] = gone;
            assert!(m.kept(at, to).is_none());
            m.image[FROM / 8] = gone;
            assert!(m.kept(at, to).is_none());
        }
        assert!(kept(0, at, to).is_none());
        assert!(!leap(at, to));
    }
}
