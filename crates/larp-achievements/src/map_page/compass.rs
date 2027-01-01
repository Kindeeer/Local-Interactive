//! The places at the game's compass, while it shows: the nearest of those not
//! done yet, of the kinds chosen in the map's filter and not marked by the
//! game itself. In a row of their own over the compass's line, each over the
//! way it is, so that nothing of the game's is covered.

use super::*;
use crate::{Here, config};

/// In units (1080 of them the game's height, on a screen less wide than 16:9
/// 1920 its width): how far from the middle the compass goes to each side,
/// how high the row over its line is, and how far down the middle of it.
const REACH: f32 = 287.0;
const HIGH: f32 = 34.0;
const MIDDLE: f32 = 17.0;
/// How large the signs are in it (their radius): so there is room for them.
const PIN: f32 = 9.0;
const LARGEST: f32 = 11.5;
/// What is so far to the side (degrees) is at the compass's end; ours are
/// gone before, the last of the way ever less.
const END: f32 = 150.0;
const GOES: f32 = 135.0;
/// How far the places are that show (metres), and how many at the most.
const FAR: f32 = 400.0;
const MOST: usize = 10;
/// How often they are looked for, while where they are to the sides is of
/// every frame.
const LOOKED: std::time::Duration = std::time::Duration::from_millis(100);

/// Where the row is in a game `w` by `h`: left, top, width and height.
pub fn compass_place((w, h): (u32, u32)) -> (i32, i32, u32, u32) {
    let k = scale((w, h));
    let wide = ((REACH + LARGEST + 4.0) * 2.0 * k).round();
    let left = ((w as f32 - wide) / 2.0).round();
    (left as i32, 0, wide as u32, (HIGH * k).round() as u32)
}

/// How many pixels a unit is in a game `size` large.
fn scale(size: (u32, u32)) -> f32 {
    crate::sizes::unit(size) * crate::sizes::sizes().interface
}

/// How far from the middle what is `turned` degrees to the right is, and how
/// much of it shows, 0 to 1.
fn along(turned: f32) -> (f32, f32) {
    let far = turned.abs();
    let left = 1.0 - (far / END).min(1.0);
    let x = REACH * (1.0 - left * left);
    let shows = ((END - far) / (END - GOES)).clamp(0.0, 1.0);
    (x.copysign(turned), shows)
}

/// How far to the right of the way the game looks a place is, in degrees.
fn turned(facing: &Here, (x, y): (f32, f32)) -> f32 {
    let (dx, dy) = (x - facing.x, y - facing.y);
    let (ax, ay) = facing.ahead;
    (dx * ay - dy * ax).atan2(dx * ax + dy * ay).to_degrees()
}

/// The places near the player, and what they were found for.
#[derive(Default)]
pub struct Compass {
    pins: Vec<usize>,
    noted: std::collections::HashSet<usize>,
    visited: std::collections::HashSet<usize>,
    of: Option<map::Over>,
    /// Those not too far, the nearest first, and when they were looked for.
    near: Vec<usize>,
    looked: Option<std::time::Instant>,
    painted: Vec<(i32, i32, i32, i32)>,
}

impl Compass {
    /// Puts the signs on `px` (`w` by `h`, as [`compass_place`] has it for a
    /// game `game` large). How many there are.
    pub fn draw(
        &mut self,
        facing: &Here,
        game: (u32, u32),
        px: &mut [u32],
        (w, h): (u32, u32),
    ) -> usize {
        for (x0, y0, x1, y1) in self.painted.drain(..) {
            for y in y0.max(0)..y1.min(h as i32) {
                let row = y as usize * w as usize;
                px[row + x0.max(0) as usize..row + x1.clamp(0, w as i32) as usize].fill(0);
            }
        }
        if self.looked.is_none_or(|t| t.elapsed() >= LOOKED) {
            self.looked = Some(std::time::Instant::now());
            self.look(facing);
        }
        let on = map::circles::circles();
        let k = scale(game);
        let r = (PIN * config().icons()).min(LARGEST);
        let mut put: Vec<(usize, f32, f32)> = Vec::new();
        for &p in &self.near {
            let (x, y, _) = on.spot(p);
            let (x, much) = along(turned(facing, (x, y)));
            // (Of those that would cover one another, the nearest.)
            if much > 0.0 && put.iter().all(|q| (q.1 - x).abs() > r * 2.0) {
                put.push((p, x, much));
                if put.len() >= MOST {
                    break;
                }
            }
        }
        let (data, accent) = (map::data(), accent_of(config()));
        for &(p, x, much) in put.iter().rev() {
            let looks = Looks::Sign {
                icon: data.places[p].icon,
                style: Style::of(p),
                done: false,
                robbed: false,
                cooling: false,
                chosen: true,
                marks: marks_of(self.noted.contains(&p), self.visited.contains(&p)) | vague(&on, p),
            };
            if let Some(pin) = pin(looks, r * k, k, accent) {
                let at = (w as f32 / 2.0 + x * k, MIDDLE * k);
                let part = (much * 256.0) as u32;
                (self.painted).push(put_between(px, (w as i32, h as i32), at, &pin, part));
            }
        }
        put.len()
    }

    /// Finds the places near the player.
    fn look(&mut self, facing: &Here) {
        let now = map::over_for();
        if self.of.as_ref() != Some(&now) {
            // (What is done, or robbed and not back yet, is not looked for.)
            let lists = map::over(&now.0, true, &now.3);
            self.pins = (lists.pins.iter())
                .filter(|(p, done)| !done && !lists.cooling.contains(p))
                .map(|p| p.0)
                .collect();
            self.noted = lists.noted;
            self.visited = lists.visited;
            self.of = Some(now);
        }
        let on = map::circles::circles();
        // (Nor what the game shows there itself.)
        let theirs = map::theirs::now();
        let mut near: Vec<(f32, usize)> = (self.pins.iter())
            .filter(|p| !theirs.contains(p) || self.noted.contains(p) || self.visited.contains(p))
            .map(|&p| {
                let (x, y) = on.at(p);
                ((x - facing.x).hypot(y - facing.y), p)
            })
            .filter(|p| p.0 < FAR)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        self.near = near.into_iter().map(|p| p.1).collect();
    }
}

/// Puts a sign, `much` of it, where it is to a part of a pixel sideways, so
/// that it moves as evenly as the game's own. What it covers.
fn put_between(
    px: &mut [u32],
    (w, h): (i32, i32),
    (x, y): (f32, f32),
    pin: &Pin,
    much: u32,
) -> (i32, i32, i32, i32) {
    let side = pin.side as i32;
    let left = x - (side / 2) as f32;
    let (x0, y0) = (left.floor() as i32, y.floor() as i32 - side / 2);
    // How much of each column is in the one after it.
    let over = ((left - left.floor()) * 256.0) as u32;
    let (from, to) = ((-x0).clamp(0, side + 1), (w - x0).clamp(0, side + 1));
    for row in (-y0).max(0)..side.min(h - y0) {
        let line = &pin.px[(row * side) as usize..((row + 1) * side) as usize];
        for col in from..to {
            let one = |col: i32, much: u32| {
                let (color, through) = (usize::try_from(col).ok())
                    .and_then(|c| line.get(c))
                    .copied()
                    .unwrap_or((0, 256));
                let hides = 256 - through;
                let color = color | hides.min(255) << 24;
                (over::part(color, much), hides * much)
            };
            let (a, b) = (one(col, 256 - over), one(col - 1, over));
            let hides = (a.1 + b.1) >> 8;
            if hides == 0 {
                continue;
            }
            let under = &mut px[((y0 + row) * w + x0 + col) as usize];
            let through = 256 - ((hides * much) >> 8);
            *under = over::part(a.0 + b.0, much).wrapping_add(over::part(*under, through));
        }
    }
    (x0 + from, y0, x0 + to, y0 + side)
}

/// The kinds shown in the picture of it, and how far from its middle each is
/// (of half its width).
const SHOWN: [(&str, f32); 4] = [
    ("outfits", -0.72),
    ("parachutes", -0.3),
    ("pickups", 0.24),
    ("diving", 0.66),
];

/// A picture of the game's compass over `photo`, larger than it is, with
/// ours over its line.
pub(crate) fn compass_picture(
    c: &crate::Config,
    (w, h): (f32, f32),
    k: f32,
    photo: &paint::Icon,
) -> Option<Canvas> {
    let mut cv = Canvas::new(w as u32, h as u32)?;
    let px = (cv.w, cv.h);
    let of = photo.covering(w / h).resized(px.0, px.1);
    cv.lay(0.0, 0.0, px, &of, 0.0);
    // (Darker towards its top, so that it is seen on a bright sky.)
    let low = h * 0.62;
    for (i, p) in cv.words().iter_mut().enumerate() {
        let down = (i as u32 / px.0) as f32 / low;
        let much = 0.36 + 0.64 * down.min(1.0);
        let [b, g, r, a] = p.to_le_bytes();
        let part = |v: u8| (f32::from(v) * much) as u8;
        *p = u32::from_le_bytes([part(b), part(g), part(r), a]);
    }
    compass_strip(&mut cv, c, (w / 2.0, h * 0.3), w * 0.43, k, true)?;
    Some(cv)
}

/// The game's compass about `(cx, y)`, `half` to each side, with ours over it
/// (`ours`).
pub(crate) fn compass_strip(
    cv: &mut Canvas,
    c: &crate::Config,
    (cx, y): (f32, f32),
    half: f32,
    k: f32,
    ours: bool,
) -> Option<()> {
    let (white, black) = ([255u8; 3], [16u8; 3]);
    let thick = (1.5 * k).max(1.0);
    cv.rounded(cx - half, y - thick, cx + half, y + thick, thick, [190; 3]);
    cv.disc(cx, y, 15.0 * k, white);
    cv.disc(cx, y, 13.0 * k, black);
    let up = |x: f32, down: f32| (cx + x * k, y + down * k);
    cv.polygon(
        &[up(0.0, -7.0), up(6.0, 6.0), up(0.0, 3.0), up(-6.0, 6.0)],
        white,
    );
    let f = paint::font(22.0 * k, 600);
    for (letter, at) in [("W", -0.5), ("N", 0.42)] {
        let left = cx + half * at - cv.width(letter, f) / 2.0;
        cv.text(left, crate::small_top(y + 34.0 * k, f), letter, f, white);
    }
    let area = (cv.w as i32, cv.h as i32);
    for (key, at) in SHOWN.into_iter().filter(|_| ours) {
        let l = map::data().layers.iter().find(|l| l.key == key)?;
        let looks = Looks::Sign {
            icon: l.icon,
            style: Style::of_layer(l),
            done: false,
            robbed: false,
            cooling: false,
            chosen: true,
            marks: 0,
        };
        let as_set = (c.icon_opacity, c.icon_theme);
        let one = pin_at(looks, 25.0 * k, k, accent_of(c), as_set)?;
        put(cv.words(), area, (cx + half * at, y - 42.0 * k), &one);
    }
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_over_the_middle_of_the_games_top() {
        let (x, y, w, h) = compass_place((1920, 1080));
        assert_eq!((y, h), (0, 34));
        assert!((x * 2 + w as i32 - 1920).abs() <= 1);
        let (x, _, w, _) = compass_place((3440, 1440));
        assert!((x * 2 + w as i32 - 3440).abs() <= 1);
    }

    /// A sign a part of a pixel further is as strong, and in between.
    #[test]
    fn a_sign_moves_by_less_than_a_pixel() {
        let pin = Pin {
            side: 2,
            px: vec![(0x00ff_ffff, 0); 4],
        };
        let at = |x: f32| {
            let mut px = vec![0u32; 6 * 2];
            put_between(&mut px, (6, 2), (x, 1.0), &pin, 256);
            [0, 1, 2, 3, 4, 5].map(|i| px[i] >> 24)
        };
        assert_eq!(at(2.0), [0, 255, 255, 0, 0, 0]);
        assert_eq!(at(3.0), [0, 0, 255, 255, 0, 0]);
        let half = at(2.5);
        assert!((126..=128).contains(&half[1]) && half[2] >= 253);
        assert!((126..=128).contains(&half[3]) && half[4] == 0);
        // (At the edges only what is on it.)
        assert_eq!(at(0.0)[..2], [255, 0]);
        assert_eq!(at(6.5)[4..], [0, at(6.5)[5]]);
    }

    /// As measured of the game's own signs on it (31 December 2026).
    #[test]
    fn a_place_is_over_the_way_it_is() {
        assert_eq!(along(0.0), (0.0, 1.0));
        let (right, shows) = along(75.0);
        assert!((right - 215.25).abs() < 0.01 && shows == 1.0);
        assert_eq!(along(-75.0).0, -right);
        assert_eq!(along(150.0), (REACH, 0.0));
        assert_eq!(along(-179.0), (-REACH, 0.0));
        let north = Here {
            x: 10.0,
            y: 20.0,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        for (to, by) in [
            ((10.0, 90.0), 0.0),
            ((50.0, 20.0), 90.0),
            ((-50.0, 20.0), -90.0),
            ((60.0, 70.0), 45.0),
        ] {
            assert!((turned(&north, to) - by).abs() < 0.01, "{to:?}");
        }
        let east = Here {
            ahead: (0.6, 0.0),
            ..north
        };
        assert!((turned(&east, (10.0, 90.0)) + 90.0).abs() < 0.01);
    }
}
