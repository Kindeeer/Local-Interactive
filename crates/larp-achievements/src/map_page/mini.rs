//! The places on the game's minimap, while it shows: the nearest of those
//! not done yet, of the kinds chosen in the map's filter and not marked by
//! the game itself. As small as its own signs, gone at its edge, and never
//! over the player's arrow or its clock.

use super::*;
use crate::{Sizes, config};

/// The minimap on the screen, in units (1080 of them the game's height, on
/// a screen less wide than 16:9 1920 its width):
/// how far from the left and from the bottom.
const CORNER: (f32, f32) = (32.0, 28.0);
/// The clock there while it is looked at: from the frame's right how far it
/// goes, and from the frame's top.
const CLOCK: (f32, f32, f32, f32) = (88.0, 4.0, 6.0, 42.0);
/// How far the places are that show, at the most (metres).
const FAR: f32 = 400.0;
/// The minimap has the ground flatter than it is: of a place's height, this
/// much. (The player's, as read of it, is so already.)
pub(super) const FLAT: f32 = 0.25;

/// The minimap in one of the game's two sizes, in units.
struct Frame {
    wide: f32,
    high: f32,
    /// How large the picture it is drawn as shows, a pixel of it: its middle
    /// is in the frame's middle, and what is over is cut off.
    shown: f32,
    /// The pins' radius (as large as the game's own signs), and that of the
    /// player's arrow: its place stays free. At the signs' usual size.
    pin: f32,
    arrow: f32,
}

const USUAL: Frame = Frame {
    wide: 302.0,
    high: 168.0,
    shown: 0.394,
    pin: 12.0,
    arrow: 11.0,
};
const LARGE: Frame = Frame {
    wide: 418.0,
    high: 232.0,
    shown: 0.541,
    pin: 15.7,
    arrow: 14.0,
};

/// How the minimap shows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// How much of it: it comes and goes, 0 to 1.
    pub much: f32,
    /// Whether the clock is on it.
    pub clock: bool,
    /// Whether it is the large one, of the game's settings.
    pub large: bool,
}

impl Shown {
    fn frame(self) -> &'static Frame {
        if self.large { &LARGE } else { &USUAL }
    }
}

/// Where it is in a game `w` by `h`: left, top, width and height.
pub fn minimap_place((w, h): (u32, u32), shown: Shown) -> (i32, i32, u32, u32) {
    let k = crate::sizes::unit((w, h));
    let (left, under) = CORNER;
    let &Frame { wide, high, .. } = shown.frame();
    let of = |v: f32| (v * k).round();
    (
        of(left) as i32,
        (h as f32 - of(under + high)) as i32,
        of(wide) as u32,
        of(high) as u32,
    )
}

/// The places near the player, and what they were found for.
#[derive(Default)]
pub struct MiniMap {
    pins: Vec<usize>,
    /// Those with a note of the user's.
    noted: std::collections::HashSet<usize>,
    visited: std::collections::HashSet<usize>,
    of: Option<map::Over>,
    painted: Vec<(i32, i32, i32, i32)>,
}

/// How much of a pin of radius `r` at `(x, y)` shows, 0 to 1, the signs and
/// texts as large as `sizes`: it comes and goes at the frame's edge, and at
/// the clock's.
fn shows_at((x, y): (f32, f32), shown: Shown, sizes: Sizes, r: f32) -> f32 {
    let f = shown.frame();
    // (It grows by less than the other texts.)
    let grown = sizes.text.min(1.2);
    let edge = x.min(f.wide - x).min(y).min(f.high - y) - r * 0.7;
    let beside = if shown.clock {
        let (l, rt) = (f.wide - CLOCK.0 * grown, f.wide - CLOCK.1);
        let (t, b) = (CLOCK.2, CLOCK.3 * grown);
        let (dx, dy) = ((l - x).max(x - rt).max(0.0), (t - y).max(y - b).max(0.0));
        dx.hypot(dy) - r
    } else {
        f32::MAX
    };
    (edge.min(beside) / 6.0).clamp(0.0, 1.0)
}

impl MiniMap {
    fn refresh(&mut self) {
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
    }

    /// The places for the game to draw itself on its minimap, nearest first,
    /// when the player is at `at`.
    pub fn signs(&mut self, at: (f32, f32)) -> Vec<Sign> {
        self.refresh();
        let on = map::circles::circles();
        let far = FAR * config().gps.farther();
        let theirs = map::theirs::now();
        let mut near: Vec<(f32, usize)> = (self.pins.iter())
            .filter(|p| !theirs.contains(p) || self.noted.contains(p) || self.visited.contains(p))
            .map(|&p| {
                let (x, y) = on.at(p);
                ((x - at.0).hypot(y - at.1), p)
            })
            .filter(|p| p.0 < far)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        let most = match config().minimap_most {
            crate::ALL_ICONS => usize::MAX,
            n => n.into(),
        };
        let data = map::data();
        (near.into_iter().take(most))
            .map(|(_, p)| {
                let looks = Looks::Sign {
                    icon: data.places[p].icon,
                    style: Style::of(p),
                    done: false,
                    robbed: false,
                    cooling: false,
                    chosen: true,
                    marks: marks_of(self.noted.contains(&p), self.visited.contains(&p))
                        | vague(&on, p),
                };
                Sign::new(p, looks, 1)
            })
            .collect()
    }

    /// Puts the pins on `px` (`w` by `h`, as [`minimap_place`] has it), as
    /// `map` shows. How many there are.
    pub fn draw(
        &mut self,
        map: &GameMap,
        shown: Shown,
        px: &mut [u32],
        (w, h): (u32, u32),
    ) -> usize {
        for (x0, y0, x1, y1) in self.painted.drain(..) {
            for y in y0.max(0)..y1.min(h as i32) {
                let row = y as usize * w as usize;
                px[row + x0.max(0) as usize..row + x1.clamp(0, w as i32) as usize].fill(0);
            }
        }
        self.refresh();
        let data = map::data();
        let on = map::circles::circles();
        let frame = shown.frame();
        let sizes = crate::sizes::sizes();
        let large = sizes.on_the_minimap();
        let r = frame.pin * large * config().icons();
        let arrow = frame.arrow * large;
        let most = match config().minimap_most {
            crate::ALL_ICONS => usize::MAX,
            n => n.into(),
        };
        let k = h as f32 / frame.high;
        let [mx, my, mz] = map.middle();
        // Where a place is in the frame, in units.
        let at = |p: [f32; 3]| {
            let (x, y) = map.pixel(p)?;
            let size = map.size();
            Some((
                (x - size.0 / 2.0) * frame.shown + frame.wide / 2.0,
                (y - size.1 / 2.0) * frame.shown + frame.high / 2.0,
            ))
        };
        // (The minimap may show more of the world.)
        let far = FAR * config().gps.farther();
        // (Nor what the game shows there itself.)
        let theirs = map::theirs::now();
        let mut near: Vec<(f32, usize)> = (self.pins.iter())
            .filter(|p| !theirs.contains(p) || self.noted.contains(p) || self.visited.contains(p))
            .map(|&p| {
                let (x, y) = on.at(p);
                ((x - mx).hypot(y - my), p)
            })
            .filter(|p| p.0 < far)
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        // The circles first, as many of the nearest as pins (the player may be
        // in one whose middle is not on it); nothing over the clock.
        let area = (w as i32, h as i32);
        let all = shown.much.clamp(0.0, 1.0);
        let by = frame.shown * k;
        let from = |whole: f32, own: f32| whole * k / 2.0 - own * by / 2.0;
        let size = map.size();
        let from = (from(frame.wide, size.0), from(frame.high, size.1));
        let ground = map.ground(mz, (by, by), from);
        let circles = (near.iter().map(|p| p.1))
            .filter(|&p| on.radius(p).is_some())
            .take(most);
        let looks = (r * k, 1.3 * k, all);
        if let Some(it) = rounds::rounds(px, area, &ground, (&on, circles), looks) {
            gone_at_the_edge(px, area, k, |at| shows_at(at, shown, sizes, 0.0));
            self.painted.push(it);
        }
        let mut put: Vec<(usize, (f32, f32), f32)> = Vec::new();
        for (_, p) in near {
            let (x, y, z) = on.spot(p);
            let z = z.map_or(mz, |z| z * FLAT);
            let Some(at) = at([x, y, z]) else {
                continue;
            };
            let much = shows_at(at, shown, sizes, r);
            // (Of those that would cover one another, the nearest.)
            let free = |q: &(usize, (f32, f32), f32)| (q.1.0 - at.0).hypot(q.1.1 - at.1) > r * 1.5;
            if much > 0.0 && put.iter().all(free) {
                put.push((p, at, much));
                if put.len() >= most {
                    break;
                }
            }
        }
        let accent = accent_of(config());
        // (The nearest over the others.)
        for &(p, (x, y), much) in put.iter().rev() {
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
                let part = (much * all * 256.0) as u32;
                self.painted
                    .push(over::put_part(px, area, (x * k, y * k), &pin, part));
            }
        }
        if let Some((x, y)) = at([mx, my, mz]) {
            keep_free(px, area, (x * k, y * k), arrow * k);
        }
        put.len()
    }
}

/// Of what is painted as much stays as `shows` has it (0 to 1) of each spot
/// of the frame, in units, `k` pixels each.
fn gone_at_the_edge(px: &mut [u32], (w, h): (i32, i32), k: f32, shows: impl Fn((f32, f32)) -> f32) {
    for y in 0..h {
        for x in 0..w {
            let p = &mut px[(y * w + x) as usize];
            if *p != 0 {
                let much = shows(((x as f32 + 0.5) / k, (y as f32 + 0.5) / k));
                *p = over::part(*p, (much * 256.0) as u32);
            }
        }
    }
}

/// Clears the round of radius `r` at `(x, y)`: what is under it shows.
fn keep_free(px: &mut [u32], (w, h): (i32, i32), (x, y): (f32, f32), r: f32) {
    let (x0, x1) = ((x - r - 1.0) as i32, (x + r + 2.0) as i32);
    let (y0, y1) = ((y - r - 1.0) as i32, (y + r + 2.0) as i32);
    for row in y0.max(0)..y1.min(h) {
        for col in x0.max(0)..x1.min(w) {
            let far = (col as f32 + 0.5 - x).hypot(row as f32 + 0.5 - y);
            let stays = ((far - r + 0.5).clamp(0.0, 1.0) * 256.0) as u32;
            if stays < 256 {
                let p = &mut px[(row * w + col) as usize];
                *p = over::part(*p, stays);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As read of the minimap (23 December 2026), the player standing at
    /// `player`: looked at from 26 m behind and 17.7 m up.
    fn seen(player: [f32; 3]) -> GameMap {
        let one = std::array::from_fn(|i| f32::from(u8::from(i % 5 == 0)));
        let (s, c) = (0.4226, 0.9063);
        let from = [player[0], player[1] - 26.0, player[2] + 17.7];
        let look = [
            1.0,
            0.0,
            0.0,
            0.0,
            0.0,
            s,
            -c,
            0.0,
            0.0,
            c,
            s,
            0.0,
            -from[0],
            -(from[1] * s + from[2] * c),
            from[1] * c - from[2] * s,
            1.0,
        ];
        let lens = [
            1.47, 0.0, 0.0, 0.0, 0.0, 2.342, 0.0, 0.0, 0.0, 0.0, 0.0, -1.0, 0.0, 0.0, 1.0, 0.0,
        ];
        let screen = [
            497.0, 0.0, 0.0, 0.0, 0.0, -312.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 497.0, 312.0, 0.0, 1.0,
        ];
        GameMap::radar(&[one, look, lens, screen], player, (994.0, 624.0)).unwrap()
    }

    fn shown(much: f32) -> Shown {
        Shown {
            much,
            clock: false,
            large: false,
        }
    }

    #[test]
    fn it_is_at_the_games_lower_left() {
        assert_eq!(minimap_place((1920, 1080), shown(1.0)), (32, 884, 302, 168));
        assert_eq!(
            minimap_place((5160, 2160), shown(1.0)),
            (64, 1768, 604, 336)
        );
        let large = Shown {
            large: true,
            ..shown(1.0)
        };
        assert_eq!(minimap_place((1920, 1080), large), (32, 820, 418, 232));
        // As seen at 16:10 (23 December 2026).
        assert_eq!(minimap_place((1728, 1080), shown(1.0)), (29, 904, 272, 151));
    }

    #[test]
    fn pins_go_at_its_edge_and_at_the_clock() {
        let clock = Shown {
            clock: true,
            ..shown(1.0)
        };
        let large = Shown {
            large: true,
            ..clock
        };
        let of = |x: f32, y: f32, s: Shown, sizes: Sizes| {
            let r = s.frame().pin * sizes.on_the_minimap() * config().icons();
            shows_at((x, y), s, sizes, r)
        };
        let at = |x: f32, y: f32, s: Shown| of(x, y, s, Sizes::of(2, 0, 0));
        assert_eq!(at(150.0, 90.0, clock), 1.0);
        assert_eq!(at(2.0, 90.0, shown(1.0)), 0.0);
        assert_eq!(at(250.0, 25.0, clock), 0.0);
        assert_eq!(at(250.0, 25.0, shown(1.0)), 1.0);
        // (The large one has its clock farther to the right.)
        assert_eq!(at(250.0, 25.0, large), 1.0);
        assert_eq!(at(370.0, 25.0, large), 0.0);
        // Large signs go farther from the edge.
        assert_eq!(at(18.0, 90.0, shown(1.0)), 1.0);
        assert_eq!(of(14.0, 90.0, shown(1.0), Sizes::of(4, 0, 1)), 0.0);
    }

    #[test]
    fn only_near_pins_show_and_the_arrow_is_free() {
        // 20 m south of a place.
        let p = &map::data().places[0];
        let z = p.z.map_or(0.0, |z| z as f32 * FLAT);
        let map = seen([p.x, p.y - 20.0, z]);
        let (w, h) = (302u32, 168u32);
        let mut px = vec![0u32; (w * h) as usize];
        let mut mini = MiniMap {
            pins: (0..map::data().places.len()).collect(),
            of: Some(map::over_for()),
            ..MiniMap::default()
        };
        let n = mini.draw(&map, shown(1.0), &mut px, (w, h));
        assert!((1..=10).contains(&n), "{n} pins");
        assert!(px.iter().any(|p| p >> 24 == 0xff));
        let signs = mini.signs((p.x, p.y - 20.0));
        assert!((1..=10).contains(&signs.len()), "{} signs", signs.len());
        // It is straight ahead, over the player's arrow.
        let (x, y) = map.pixel([p.x, p.y, z]).unwrap();
        assert!((x - 497.0).abs() < 1.0 && y < 400.0, "{x} {y}");
        for p in &px {
            let [b, g, r, a] = p.to_le_bytes();
            assert!(a >= b.max(g).max(r).saturating_sub(1), "{p:#x}");
        }
        let (x, y) = map.pixel(map.middle()).unwrap();
        let (x, y) = (
            (x - 497.0) * USUAL.shown + 151.0,
            (y - 312.0) * USUAL.shown + 84.0,
        );
        assert!(
            (x - 151.0).abs() < 1.0 && (125.0..135.0).contains(&y),
            "{x} {y}"
        );
        assert_eq!(px[(y as u32 * w + x as u32) as usize], 0);
        // Half gone, half as opaque; quite gone, nothing.
        mini.draw(&map, shown(0.5), &mut px, (w, h));
        assert!(px.iter().all(|p| p >> 24 <= 0x81));
        mini.draw(&map, shown(0.0), &mut px, (w, h));
        assert!(px.iter().all(|&p| p == 0));
    }

    /// A circle's ground is the map's own: each spot of it is where the game
    /// has it.
    #[test]
    fn a_circle_lies_on_the_games_ground() {
        let me = [-640.0, 210.0, 6.0];
        let map = seen(me);
        let (w, h) = (302i32, 168i32);
        let (by, z) = (USUAL.shown, me[2]);
        let from = ((w as f32 - 994.0 * by) / 2.0, (h as f32 - 624.0 * by) / 2.0);
        let ground = map.ground(z, (by, by), from);
        for (dx, dy) in [(0.0, 0.0), (30.0, 20.0), (-45.0, 60.0), (10.0, -8.0)] {
            let (x, y) = map.pixel([me[0] + dx, me[1] + dy, z]).unwrap();
            let at = ground.place((me[0] + dx, me[1] + dy)).unwrap();
            let far = (x * by + from.0 - at.0).hypot(y * by + from.1 - at.1);
            assert!(far < 0.05, "{dx} {dy}: {far}");
        }
    }
}
