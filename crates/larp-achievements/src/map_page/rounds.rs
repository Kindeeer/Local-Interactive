//! The search circles (`map::circles`) as they are painted: lightly filled
//! and outlined, in the colour of their kind's sign, lying on the ground of
//! a map however it is turned and tilted.

use super::*;
use crate::map::circles::Circles;

/// How much of the colour is on the ground in a circle and on its line, of
/// 256.
const FILL: f32 = 34.0;
const LINE: f32 = 205.0;

type M3 = [[f64; 3]; 3];

/// From the ground (metres east and north, 1) to a picture's pixels (each
/// to be divided by the third).
#[derive(Clone, Copy)]
pub(super) struct Ground(M3);

impl Ground {
    /// Of a map seen from right above.
    pub(super) fn flat(look: &Look) -> Ground {
        let by = 1.0 / f64::from(look.mpp);
        let (x, y) = (f64::from(look.view.x), f64::from(look.view.y));
        Ground([
            [by, 0.0, f64::from(look.w) / 2.0 - x * by],
            [0.0, -by, f64::from(look.h) / 2.0 + y * by],
            [0.0, 0.0, 1.0],
        ])
    }

    /// Of the game's map, `to` as it keeps it, the ground `z` high; then so
    /// many pixels for each of its own, from `(left, top)`.
    pub(super) fn tilted(
        to: &[f32; 16],
        z: f32,
        by: (f32, f32),
        (left, top): (f32, f32),
    ) -> Ground {
        let t = to.map(f64::from);
        let row = |i: usize| [t[i], t[4 + i], t[8 + i] * f64::from(z) + t[12 + i]];
        let w = row(3);
        let of = |i: usize, by: f32, from: f32| {
            let r = row(i);
            std::array::from_fn(|n| r[n] * f64::from(by) + w[n] * f64::from(from))
        };
        Ground([of(0, by.0, left), of(1, by.1, top), w])
    }

    /// Where `(x, y)` is in the picture; None: behind who looks.
    fn at(&self, x: f64, y: f64) -> Option<(f64, f64)> {
        let [a, b, w] = self.0.map(|r| r[0] * x + r[1] * y + r[2]);
        (w > 1e-6).then(|| (a / w, b / w))
    }

    #[cfg(test)]
    pub(super) fn place(&self, (x, y): (f32, f32)) -> Option<(f32, f32)> {
        let (x, y) = self.at(f64::from(x), f64::from(y))?;
        Some((x as f32, y as f32))
    }

    /// Back from the picture to the ground, `(x, y)` there being its zero.
    fn back(&self, (x, y): (f64, f64)) -> Option<M3> {
        let m = self.0.map(|r| [r[0], r[1], r[0] * x + r[1] * y + r[2]]);
        let minor = |r: usize, c: usize| {
            let (r1, r2, c1, c2) = ((r + 1) % 3, (r + 2) % 3, (c + 1) % 3, (c + 2) % 3);
            m[r1][c1] * m[r2][c2] - m[r1][c2] * m[r2][c1]
        };
        let det: f64 = (0..3).map(|c| m[0][c] * minor(0, c)).sum();
        (det.abs() > 1e-12 && det.is_finite())
            .then(|| std::array::from_fn(|r| std::array::from_fn(|c| minor(c, r) / det)))
    }
}

/// `rgb` on `under`, `much` of 256 of it: premultiplied, how opaque it is
/// going along.
fn on(under: u32, [r, g, b]: Rgb, much: u32) -> u32 {
    let rgb = 0xff00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    over::part(rgb, much).wrapping_add(over::part(under, 256 - much))
}

/// How a circle is painted: its line's width in pixels, its colour, and how
/// much of it all shows (0 to 1).
#[derive(Clone, Copy)]
struct Pen {
    line: f32,
    rgb: Rgb,
    much: f32,
}

/// The circle of radius `r` about `centre` on `px` (`w` by `h`); what part of
/// it was painted, if any.
fn lay(
    px: &mut [u32],
    (w, h): (i32, i32),
    ground: &Ground,
    (centre, r): ((f32, f32), f32),
    pen: Pen,
) -> Option<Box4> {
    let (cx, cy, r) = (f64::from(centre.0), f64::from(centre.1), f64::from(r));
    let (wide, high) = (f64::from(w), f64::from(h));
    // Its box, a little larger; all of the picture where some of it is
    // behind who looks.
    let (mut x0, mut y0, mut x1, mut y1) = (0.0, 0.0, wide, high);
    let corners = [(-1.0, -1.0), (1.0, -1.0), (1.0, 1.0), (-1.0, 1.0)]
        .map(|(x, y)| ground.at(cx + x * r, cy + y * r));
    if let [Some(a), Some(b), Some(c), Some(d)] = corners {
        let of = |v: [f64; 4]| {
            let least = v.into_iter().fold(f64::MAX, f64::min);
            (least - 2.0, v.into_iter().fold(f64::MIN, f64::max) + 2.0)
        };
        let (xs, ys) = (of([a.0, b.0, c.0, d.0]), of([a.1, b.1, c.1, d.1]));
        (x0, x1) = (xs.0.max(0.0), xs.1.min(wide));
        (y0, y1) = (ys.0.max(0.0), ys.1.min(high));
    }
    if x0 >= x1 || y0 >= y1 {
        return None;
    }
    let g = ground.back((cx, cy))?;
    let line = f64::from(pen.line);
    let (fill, much) = (FILL * pen.much, (LINE - FILL) * pen.much);
    let within = on(0, pen.rgb, fill as u32);
    let stays = 256 - fill as u32;
    let mut painted: Option<Box4> = None;
    for row in y0 as i32..(y1.ceil() as i32).min(h) {
        let y = f64::from(row) + 0.5;
        let from = g.map(|g| g[1] * y + g[2]);
        // How far in the picture a pixel is past the edge (below 0: in it),
        // in pixels; None: behind who looks.
        let past = |x: f64| {
            let [u, v, one] = std::array::from_fn(|i| g[i][0] * x + from[i]);
            if one <= 0.0 {
                return None;
            }
            let rw = r * r * one;
            let slope = |c: usize| 2.0 * (u * g[0][c] + v * g[1][c] - rw * g[2][c]);
            let far = u * u + v * v - rw * one;
            Some(far / slope(0).hypot(slope(1)).max(1e-30))
        };
        // Where the row is in it: between where it is cut.
        let square = |i: usize, j: usize| {
            let of = |n: usize| [g[n][0], from[n]];
            of(0)[i] * of(0)[j] + of(1)[i] * of(1)[j] - r * r * of(2)[i] * of(2)[j]
        };
        let (a, b, c) = (square(0, 0), square(0, 1), square(1, 1));
        let under = b * b - a * c;
        let mut cuts = [x0, x0, x1, x1];
        // (A row that only just misses it has some of its line: all of the row
        // is looked at.)
        let brushed = under <= 0.0 && past(-b / a).is_some_and(|d| d > 0.0 && d < 0.5);
        if under > 0.0 {
            // (Both exactly, whichever is near nothing.)
            let q = -(b + b.signum() * under.sqrt());
            let (one, two) = (q / a, c / q);
            let kept = |v: f64| if v.is_finite() { v.clamp(x0, x1) } else { x0 };
            cuts[1] = kept(one).min(kept(two));
            cuts[2] = kept(one).max(kept(two));
        }
        let middle = |i: usize| f64::midpoint(cuts[i], cuts[i + 1]);
        let part = (0..3)
            .filter(|&i| cuts[i + 1] - cuts[i] > 1e-6)
            .find(|&i| past(middle(i)).is_some_and(|d| d <= 0.0))
            .or(brushed.then_some(1));
        let Some(part) = part else {
            continue;
        };
        let first = (cuts[part].floor() as i32 - 2).max(0);
        let last = (cuts[part + 1].ceil() as i32 + 2).min(w);
        let base = (row * w) as usize;
        // From both its ends inwards, as far as its line goes.
        let mut edge = |col: i32| {
            let Some(d) = past(f64::from(col) + 0.5) else {
                return false;
            };
            if d < -line - 1.0 {
                return true;
            }
            let covers = (0.5 - d).clamp(0.0, 1.0) as f32;
            if covers > 0.0 {
                let lined = (d + line + 0.5).clamp(0.0, 1.0) as f32;
                let p = &mut px[base + col as usize];
                *p = on(*p, pen.rgb, (covers * (fill + much * lined)) as u32);
            }
            false
        };
        let left = (first..last).find(|&c| edge(c)).unwrap_or(last);
        let right = (left..last)
            .rev()
            .find(|&c| edge(c))
            .map_or(left, |c| c + 1);
        for p in &mut px[base + left as usize..base + right as usize] {
            *p = within.wrapping_add(over::part(*p, stays));
        }
        painted = both(painted, Some((first, row, last, row + 1)));
    }
    painted
}

/// Left, top, right, bottom.
type Box4 = (i32, i32, i32, i32);

/// What holds both.
fn both(a: Option<Box4>, b: Option<Box4>) -> Option<Box4> {
    match (a, b) {
        (Some(a), Some(b)) => Some((a.0.min(b.0), a.1.min(b.1), a.2.max(b.2), a.3.max(b.3))),
        (a, b) => a.or(b),
    }
}

/// The circles of those of `places` that show as one, on `px` of `area`:
/// each larger than `least` pixels (the pin in its middle), their lines
/// `line` wide, `much` of them showing (0 to 1). What was painted.
pub(super) fn rounds(
    px: &mut [u32],
    area: (i32, i32),
    ground: &Ground,
    (all, places): (&Circles, impl Iterator<Item = usize>),
    (least, line, much): (f32, f32, f32),
) -> Option<Box4> {
    let mut painted = None;
    if !all.any() || much <= 0.0 {
        return None;
    }
    for place in places {
        let Some(r) = all.radius(place) else {
            continue;
        };
        let centre = all.at(place);
        // (As large as it is across, where it is seen in front.)
        let (x, y) = (f64::from(centre.0), f64::from(centre.1));
        let to = |dx: f32| ground.at(x + f64::from(dx), y);
        if let Some((a, b)) = to(-r).zip(to(r))
            && ((b.0 - a.0).hypot(b.1 - a.1) as f32) < 2.0 * least
        {
            continue;
        }
        let rgb = colour(map::data().places[place].icon);
        let it = lay(px, area, ground, (centre, r), Pen { line, rgb, much });
        painted = both(painted, it);
    }
    painted
}

/// The same with circles of radius `r` about each of `at` (its place's icon,
/// its middle): for the tutorial's pictures.
pub(super) fn made_up(
    cv: &mut Canvas,
    look: &Look,
    at: impl Iterator<Item = (usize, (f32, f32))>,
    (r, line): (f32, f32),
) {
    let area = (cv.w as i32, cv.h as i32);
    let ground = Ground::flat(look);
    for (icon, centre) in at {
        let pen = Pen {
            line,
            rgb: colour(icon),
            much: 1.0,
        };
        let _ = lay(cv.words(), area, &ground, (centre, r), pen);
    }
}

fn colour(icon: usize) -> Rgb {
    parts(icon).map_or([0xff; 3], |p| p.colour)
}

#[cfg(test)]
mod tests {
    use super::*;

    const PEN: Pen = Pen {
        line: 2.0,
        rgb: [0xff, 0x40, 0x00],
        much: 1.0,
    };

    fn alpha(px: &[u32], w: i32, (x, y): (i32, i32)) -> u32 {
        px[(y * w + x) as usize] >> 24
    }

    #[test]
    fn it_is_filled_a_little_and_outlined() {
        let look = Look {
            w: 200.0,
            h: 120.0,
            view: View {
                x: 1000.0,
                y: -500.0,
                m: 1.0,
            },
            mpp: 1.0,
        };
        let mut px = vec![0u32; 200 * 120];
        let area = (200, 120);
        let at = lay(
            &mut px,
            area,
            &Ground::flat(&look),
            ((1010.0, -480.0), 30.0),
            PEN,
        );
        // Its middle is at (110, 40) of the picture.
        let (x0, y0, x1, y1) = at.unwrap();
        assert!(x0 <= 80 && x1 >= 140 && y0 <= 10 && y1 >= 70);
        assert_eq!(alpha(&px, 200, (110, 40)), alpha(&px, 200, (100, 50)));
        assert!((30..36).contains(&alpha(&px, 200, (110, 40))));
        for edge in [(80, 40), (138, 40), (110, 11), (110, 68)] {
            assert!(alpha(&px, 200, edge) > 150, "{edge:?}");
        }
        for out in [(76, 40), (144, 40), (110, 6), (110, 74), (85, 15)] {
            assert_eq!(alpha(&px, 200, out), 0, "{out:?}");
        }
        // Each pixel by itself, as far as it is from the middle.
        for y in 0..120 {
            for x in 0..200 {
                let d = (x as f32 + 0.5 - 110.0).hypot(y as f32 + 0.5 - 40.0) - 30.0;
                let a = alpha(&px, 200, (x, y));
                assert!(d < 0.6 || a == 0, "{x} {y}");
                assert!(d > -4.0 || (30..36).contains(&a), "{x} {y} {a}");
            }
        }
        // Past the picture's edge there is only what is in it.
        for at in [(900.0, -500.0), (1000.0, -430.0), (1100.0, -565.0)] {
            lay(&mut px, area, &Ground::flat(&look), (at, 45.0), PEN);
        }
        // All of the picture may be in it.
        px.fill(0);
        lay(
            &mut px,
            area,
            &Ground::flat(&look),
            ((1000.0, -500.0), 400.0),
            PEN,
        );
        assert!(px.iter().all(|p| (30..36).contains(&(p >> 24))));
        lay(
            &mut px,
            area,
            &Ground::flat(&look),
            ((3000.0, -500.0), 400.0),
            PEN,
        );
        assert!(px.iter().all(|p| (30..36).contains(&(p >> 24))));
    }

    /// Looked at aslant, from so near that some of it is behind who looks:
    /// each pixel is as the ground there is.
    #[test]
    fn it_lies_on_the_ground() {
        // From 60 m south of the middle and 40 m up, down at 45 degrees.
        let (s, c) = std::f64::consts::FRAC_PI_4.sin_cos();
        let of = |x: f64, y: f64| {
            let (ahead, up) = (y + 60.0, -40.0);
            let (deep, high) = (ahead * c - up * s, ahead * s + up * c);
            [150.0 * deep + 160.0 * x, 100.0 * deep - 160.0 * high, deep]
        };
        let (o, e, n) = (of(0.0, 0.0), of(1.0, 0.0), of(0.0, 1.0));
        let ground = Ground(std::array::from_fn(|i| [e[i] - o[i], n[i] - o[i], o[i]]));
        for r in [20.0f32, 70.0, 150.0] {
            let mut px = vec![0u32; 300 * 200];
            lay(&mut px, (300, 200), &ground, ((5.0, 10.0), r), PEN).unwrap();
            let back = ground.back((5.0, 10.0)).unwrap();
            let mut seen = 0;
            for y in 0..200 {
                for x in 0..300 {
                    let p = [f64::from(x) + 0.5, f64::from(y) + 0.5, 1.0];
                    let [u, v, one] = back.map(|r| r[0] * p[0] + r[1] * p[1] + r[2]);
                    let front = one > 0.0;
                    let far = (u / one).hypot(v / one) as f32;
                    let a = alpha(&px, 300, (x, y));
                    let (inside, outside) = (far < r * 0.8, far > r * 1.1);
                    assert!(!(front && inside) || a > 29, "{r} {x} {y} {a}");
                    assert!(front && !outside || a == 0, "{r} {x} {y} {a}");
                    seen += usize::from(a > 0);
                }
            }
            assert!(seen > 1000, "{r}: {seen}");
        }
    }
}
