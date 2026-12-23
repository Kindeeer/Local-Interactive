//! Where the player is, for the mark on the map: from the camera the game
//! draws with. Only read, and only while the page shows.
//!
//! The game keeps a record of each of its viewports: the camera's matrix
//! (the rows right, up, back and where it is in the world) and its near and
//! far distance, field of view and aspect. Where the records are is of one
//! build of the game (1.0.2.1); on another what is there is no camera, and
//! there is no mark.

use std::sync::atomic::{AtomicUsize, Ordering};

use larp_achievements::Here;

use crate::input::{image_of, read_into};

const TABLE: usize = 0xa94_bbb0;
const RECORD: usize = 0x730;
/// The record in use: for the threads that draw, and for the others.
const INDEX: [usize; 2] = [0xa21_0d14, 0xa21_0d10];
const CAMERA: usize = 0xc0;
const PERSPECTIVE: usize = 0x6d0;
/// How far the camera is behind who it follows, about, in metres.
const BEHIND: f32 = 3.0;
/// How high what the camera turns around is over who it follows' feet,
/// about, in metres.
const ABOVE: f32 = 1.5;

/// The game's image; 0 until it is known.
static IMAGE: AtomicUsize = AtomicUsize::new(0);

/// The game's code is around `address` (the achievements stub).
pub fn found(address: usize) {
    let image = image_of(address).unwrap_or(0);
    IMAGE.store(image, Ordering::Relaxed);
    if image == 0 {
        tracing::info!(
            stub = format_args!("{address:#x}"),
            "the game's image was not found; no pause and no mark on the map"
        );
    } else {
        tracing::info!(
            image = format_args!("{image:#x}"),
            stub_offset = format_args!("{:#x}", address - image),
            "the game's image"
        );
    }
}

fn floats<const N: usize>(at: usize) -> Option<[f32; N]> {
    let mut bytes = vec![0u8; N * 4];
    read_into(at, &mut bytes).then(|| {
        let words = bytes.as_chunks::<4>().0;
        std::array::from_fn(|i| f32::from_le_bytes(words[i]))
    })
}

/// Where the game's image is; 0: not known.
pub fn image() -> usize {
    IMAGE.load(Ordering::Relaxed)
}

/// The game's words at these places of its image.
pub fn words<const N: usize>(places: [usize; N]) -> Option<[u32; N]> {
    let image = IMAGE.load(Ordering::Relaxed);
    let mut out = [0; N];
    for (word, at) in out.iter_mut().zip(places) {
        let mut b = [0u8; 4];
        if image == 0 || !read_into(image + at, &mut b) {
            return None;
        }
        *word = u32::from_le_bytes(b);
    }
    Some(out)
}

/// Where the player is, if the game is in play.
pub fn here() -> Option<Here> {
    let image = IMAGE.load(Ordering::Relaxed);
    if image == 0 {
        return None;
    }
    INDEX.iter().find_map(|index| {
        let mut i = [0u8; 4];
        let i = read_into(image + index, &mut i).then(|| u32::from_le_bytes(i))?;
        if i >= 16 {
            return None;
        }
        let record = image + TABLE + i as usize * RECORD;
        seen_from(&floats(record + CAMERA)?, &floats(record + PERSPECTIVE)?)
    })
}

/// What a camera looks at, if these are one's.
fn seen_from(m: &[f32; 16], &[near, far, fov, aspect]: &[f32; 4]) -> Option<Here> {
    let row = |i: usize| [m[i * 4], m[i * 4 + 1], m[i * 4 + 2]];
    let dot = |a: [f32; 3], b: [f32; 3]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
    let (right, up, back, at) = (row(0), row(1), row(2), row(3));
    let one = |v: f32| (v - 1.0).abs() < 0.02;
    let none = |v: f32| v.abs() < 0.02;
    let turned = [right, up, back].iter().all(|r| one(dot(*r, *r)))
        && none(dot(right, up))
        && none(dot(up, back))
        && none(dot(back, right));
    let looks = near > 0.0 && far > near && (2.0..=170.0).contains(&fov);
    let inside = at[0].hypot(at[1]) > 1.0 && at[0].abs() < 16_000.0 && at[1].abs() < 16_000.0;
    if !(turned && looks && inside && (0.3..=6.0).contains(&aspect)) {
        return None;
    }
    // Ahead on the ground (looking straight down, what is up ahead).
    let ahead = if back[0].hypot(back[1]) > 0.05 {
        (-back[0], -back[1])
    } else {
        (up[0], up[1])
    };
    let long = ahead.0.hypot(ahead.1).max(1e-3);
    let ahead = (ahead.0 / long, ahead.1 / long);
    let level = back[0].hypot(back[1]).min(1.0) * BEHIND;
    Some(Here {
        x: at[0] + ahead.0 * level,
        y: at[1] + ahead.1 * level,
        // (What the camera turns around, then down to the feet.)
        z: at[2] - back[2] * BEHIND - ABOVE,
        ahead,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_camera_tells_where_and_which_way() {
        // Looks north, a little down.
        let (s, c) = 0.2f32.sin_cos();
        let m = [
            1.0, 0.0, 0.0, 0.0, 0.0, s, c, 0.0, 0.0, -c, s, 0.0, 100.0, 200.0, 30.0, 1.0,
        ];
        let lens = [0.1, 5000.0, 50.0, 1.78];
        let here = seen_from(&m, &lens).unwrap();
        assert!((here.x - 100.0).abs() < 0.01 && (here.y - 202.94).abs() < 0.1);
        // 30 m up, the camera a little over who it follows.
        assert!((here.z - (30.0 - s * BEHIND - ABOVE)).abs() < 0.01);
        assert!(here.ahead.1 > 0.99);
        // Anything else is none.
        assert!(seen_from(&[0.0; 16], &lens).is_none());
        assert!(seen_from(&m, &[0.0; 4]).is_none());
        let mut off = m;
        off[1] = 0.5;
        assert!(seen_from(&off, &lens).is_none());
        let mut nan = m;
        nan[12] = f32::NAN;
        assert!(seen_from(&nan, &lens).is_none());
    }

    /// The arrow to a place has the right of "ahead" as (y, -x): the
    /// camera's own right row, whichever way it is turned.
    #[test]
    fn the_right_of_ahead_is_the_cameras() {
        let (s, c) = 0.3f32.sin_cos();
        for yaw in [0.0f32, 0.7, 2.0, -1.2, 3.0] {
            let (sy, cy) = yaw.sin_cos();
            // Turned clockwise by `yaw` from north, seen from above.
            let right = [cy, -sy, 0.0];
            let up = [sy * s, cy * s, c];
            let back = [-sy * c, -cy * c, s];
            let m = [
                right[0], right[1], right[2], 0.0, up[0], up[1], up[2], 0.0, back[0], back[1],
                back[2], 0.0, 100.0, 200.0, 30.0, 1.0,
            ];
            let here = seen_from(&m, &[0.1, 5000.0, 50.0, 1.78]).unwrap();
            let (ax, ay) = here.ahead;
            assert!((ay - right[0]).abs() < 1e-3 && (-ax - right[1]).abs() < 1e-3);
            assert!((ax - sy).abs() < 1e-3 && (ay - cy).abs() < 1e-3);
        }
    }
}
