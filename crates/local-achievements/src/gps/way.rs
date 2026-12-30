//! The way the game shows to a destination, as it keeps it: its points on
//! the road, and where it turns.

use std::time::{Duration, Instant};

use super::{At, read_into, read_u32, read_u64};

/// What keeps the ways: the pointer to it, and where it is; in it, the ways
/// one after another, and how long each is.
const KEEPER: usize = 0x7bc_7e88;
const KEEPER_IS: usize = 0x745_7d40;
const WAYS: usize = 0x30;
const WAY: usize = 0x2_fb90;
/// In a way: how many points it has, those (four numbers each), how many
/// directions, where these are, and what it leads to.
const COUNT: usize = 0x10;
const POINTS: usize = 0xa0;
const DIRECTIONS: usize = 0x84;
const DIRECTIONS_AT: usize = 0x88;
pub(super) const LEADS_TO: usize = 0x2_f990;
/// No more than so many points are there, and so many directions looked at.
const POINTS_MOST: usize = 2559;
const DIRECTIONS_MOST: usize = 64;
/// That it leads along a list of points: a race.
const A_RACE: u8 = 3;
/// The way to the player's own destination, and a mission's.
pub(super) const OWN: usize = 0;
const MISSIONS: usize = 1;
/// One that is not there for a moment (the game plans it anew) is waited for.
const GONE: Duration = Duration::from_secs(2);
/// Two turns to the same side so near are one.
const SAME: f32 = 20.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Side {
    Left,
    Right,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Turn {
    pub at: [f32; 2],
    /// How far along the way, from its first point.
    pub along: f32,
    pub side: Side,
}

/// The one followed, as last read.
pub(super) struct Way {
    /// Its points, and how far along each is.
    pub points: Vec<(At, f32)>,
    pub turns: Vec<Turn>,
    /// Which of the game's it is, and when it was there last.
    of: usize,
    seen: Option<Instant>,
}

/// The way of the game's with this number.
pub(super) fn place_of(number: usize) -> Option<usize> {
    let image = crate::here::image();
    let keeper = read_u64(image + KEEPER)? as usize;
    if keeper != image + KEEPER_IS {
        return None;
    }
    let first = read_u64(keeper + WAYS).filter(|&w| w > 0x1_0000)? as usize;
    Some(first + number * WAY)
}

/// A direction as the game has it: the point it begins at, how many points
/// it is for, what it is and to which side.
type Direction = [u32; 4];

/// The turns among them, on `points`.
fn turns(points: &[(At, f32)], all: &[Direction]) -> Vec<Turn> {
    let mut out: Vec<Turn> = Vec::new();
    for &[from, _, what, side] in all {
        // (0 is straight on, 3 to keep to a side, 7 that it is there.)
        let side = match (what, side) {
            (1..=6, 1) => Side::Right,
            (1..=6, 2) => Side::Left,
            _ => continue,
        };
        let Some(&(at, along)) = points.get(from as usize) else {
            continue;
        };
        if (out.last()).is_some_and(|t| t.side == side && along - t.along < SAME) {
            continue;
        }
        let at = [at[0], at[1]];
        out.push(Turn { at, along, side });
    }
    out
}

impl Way {
    pub const fn new() -> Way {
        Way {
            points: Vec::new(),
            turns: Vec::new(),
            of: OWN,
            seen: None,
        }
    }

    /// As the game has it now: the player's own, else a mission's. (No
    /// race's: that has signs of its own.)
    pub fn read(&mut self, now: Instant) {
        if self.read_one(self.of).is_some() {
            self.seen = Some(now);
            // (Their own is before a mission's.)
            if self.of == OWN || !Self::is_there(OWN) {
                return;
            }
        } else {
            self.clear();
            let gone = |at| now.saturating_duration_since(at) >= GONE;
            if !self.seen.is_none_or(gone) {
                return;
            }
        }
        for of in [OWN, MISSIONS] {
            if self.read_one(of).is_some() {
                (self.of, self.seen) = (of, Some(now));
                return;
            }
        }
        self.clear();
    }

    fn clear(&mut self) {
        self.points.clear();
        self.turns.clear();
    }

    fn count(way: usize) -> Option<usize> {
        let n = read_u32(way + COUNT)? as usize;
        let mut to = [0u8];
        let race = !read_into(way + LEADS_TO, &mut to) || to[0] == A_RACE;
        ((2..=POINTS_MOST).contains(&n) && !race).then_some(n)
    }

    fn is_there(of: usize) -> bool {
        place_of(of).and_then(Self::count).is_some()
    }

    fn read_one(&mut self, of: usize) -> Option<()> {
        let way = place_of(of)?;
        let n = Self::count(way)?;
        let mut bytes = vec![0u8; n * 16];
        if !read_into(way + POINTS, &mut bytes) {
            return None;
        }
        self.clear();
        let mut along = 0.0;
        for p in bytes.chunks_exact(16) {
            let number = |i: usize| f32::from_le_bytes([p[i], p[i + 1], p[i + 2], p[i + 3]]);
            let at = [number(0), number(4), number(8)];
            // (Else it is being written.)
            if !at.iter().all(|v| v.abs() < 1e5) {
                self.clear();
                return None;
            }
            if let Some(&(last, _)) = self.points.last() {
                along += far(last, at);
            }
            self.points.push((at, along));
        }
        let many = read_u32(way + DIRECTIONS).unwrap_or(0) as usize;
        let list = read_u64(way + DIRECTIONS_AT).unwrap_or(0) as usize;
        if (1..=DIRECTIONS_MOST).contains(&many) && list > 0x1_0000 {
            let mut bytes = vec![0u8; many * 16];
            if read_into(list, &mut bytes) {
                let word = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                let all: Vec<Direction> = bytes
                    .chunks_exact(16)
                    .map(|d| [word(d), word(&d[4..]), word(&d[8..]), word(&d[12..])])
                    .collect();
                self.turns = turns(&self.points, &all);
            }
        }
        Some(())
    }

    /// It is not there, but was a moment ago.
    pub fn waited_for(&self, now: Instant) -> bool {
        (self.seen).is_some_and(|at| now.saturating_duration_since(at) < GONE)
    }

    pub fn long(&self) -> f32 {
        self.points.last().map_or(0.0, |p| p.1)
    }

    /// The point so far along it.
    pub fn at(&self, along: f32) -> Option<At> {
        let next = self.points.partition_point(|p| p.1 < along);
        let next = next.clamp(1, self.points.len().checked_sub(1).filter(|&n| n > 0)?);
        let ((a, from), (b, to)) = (self.points[next - 1], self.points[next]);
        let part = ((along - from) / (to - from).max(0.001)).clamp(0.0, 1.0);
        Some([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * part))
    }

    /// How far along it the point nearest to `me` is, and how far that is:
    /// on the same level, and not far from its beginning (the game lets go
    /// of what is driven past).
    pub fn nearest(&self, me: At) -> Option<(f32, f32)> {
        const LOOKED: f32 = 250.0;
        const LEVEL: f32 = 6.0;
        let parts = self.points.windows(2).take_while(|w| w[0].1 < LOOKED);
        let each = parts.filter_map(|w| {
            let ((a, from), (b, to)) = (w[0], w[1]);
            let d = [b[0] - a[0], b[1] - a[1]];
            let long = d[0] * d[0] + d[1] * d[1];
            let on = (me[0] - a[0]) * d[0] + (me[1] - a[1]) * d[1];
            let t = if long > 0.0 {
                (on / long).clamp(0.0, 1.0)
            } else {
                0.0
            };
            let at = [0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * t);
            let off = (at[0] - me[0]).hypot(at[1] - me[1]);
            ((at[2] - me[2]).abs() < LEVEL).then_some((from + (to - from) * t, off))
        });
        each.min_by(|a, b| a.1.total_cmp(&b.1))
    }
}

pub(super) fn far(a: At, b: At) -> f32 {
    ((a[0] - b[0]).powi(2) + (a[1] - b[1]).powi(2) + (a[2] - b[2]).powi(2)).sqrt()
}

impl std::fmt::Display for Way {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (n, long) = (self.points.len(), self.long());
        write!(f, "{} of {n}, {long:.0} m, turns", self.of)?;
        for t in self.turns.iter().take(3) {
            write!(f, " {:?} {:.0}", t.side, t.along)?;
        }
        Ok(())
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// A way through these points.
    pub fn way(points: &[At]) -> Way {
        let mut w = Way::new();
        let mut along = 0.0;
        for &p in points {
            if let Some(&(last, _)) = w.points.last() {
                along += far(last, p);
            }
            w.points.push((p, along));
        }
        w
    }

    #[test]
    fn it_is_followed() {
        let w = way(&[[0.0, 0.0, 5.0], [100.0, 0.0, 5.0], [100.0, 50.0, 5.0]]);
        assert_eq!(w.long(), 150.0);
        assert_eq!(w.at(40.0), Some([40.0, 0.0, 5.0]));
        assert_eq!(w.at(120.0), Some([100.0, 20.0, 5.0]));
        assert_eq!(w.at(900.0), Some([100.0, 50.0, 5.0]));
        let near = |me, along: f32, off: f32| {
            let (a, o) = w.nearest(me).unwrap();
            (a - along).abs() < 0.01 && (o - off).abs() < 0.01
        };
        assert!(near([30.0, 4.0, 6.0], 30.0, 4.0));
        assert!(near([103.0, 20.0, 4.0], 120.0, 3.0));
        // Far over it, or no way at all.
        assert_eq!(w.nearest([30.0, 4.0, 60.0]), None);
        assert!(Way::new().at(1.0).is_none() && way(&[[0.0; 3]]).at(1.0).is_none());
        assert!(Way::new().nearest([0.0; 3]).is_none());
    }

    #[test]
    fn its_turns_are_the_games_directions() {
        let points: Vec<At> = (0..20).map(|i| [i as f32 * 10.0, 0.0, 0.0]).collect();
        let w = way(&points);
        let all = [
            [0, 3, 0, 0],
            [3, 1, 2, 1],
            // Two that are one.
            [8, 1, 6, 2],
            [9, 1, 6, 2],
            [15, 1, 3, 1],
            [19, 1, 7, 0],
            [400, 1, 2, 1],
        ];
        let got = turns(&w.points, &all);
        let of: Vec<(f32, Side)> = got.iter().map(|t| (t.along, t.side)).collect();
        let want = [
            (30.0, Side::Right),
            (80.0, Side::Left),
            (150.0, Side::Right),
        ];
        assert_eq!(of, want);
    }

    /// No game: nothing is read.
    #[test]
    fn there_is_none_without_the_game() {
        let mut w = way(&[[0.0; 3], [1.0; 3]]);
        w.read(Instant::now());
        assert!(w.points.is_empty() && w.turns.is_empty());
    }
}
