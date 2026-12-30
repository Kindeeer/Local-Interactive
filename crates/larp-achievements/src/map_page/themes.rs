//! The places' icons in another look than their usual one (`icon_theme`):
//! the same marks and colours, on tiles of another make. Each is worked out
//! point by point, so that it is sharp at any size.

use super::*;
use crate::IconTheme;

/// A mark's field is so many points across, and so many of them are around
/// the mark, for what is drawn beside it.
const FIELD: usize = 112;
const AROUND: usize = 8;
const MARK: f32 = (FIELD - 2 * AROUND) as f32;
/// Pixel art is so many squares across, and its mark so many (a service's
/// has no tile, and is larger).
const SQUARES: usize = 22;
const MARK_SQUARES: usize = 14;
const SERVICE_SQUARES: usize = 18;

const WHITE: Rgb = [0xff; 3];
const BLACK: Rgb = [0; 3];

/// An icon's mark, whatever its colours: how much of each point it covers,
/// and how far each is from it (in points, `AROUND` at the most).
struct Mark {
    cover: Vec<f32>,
    far: Vec<f32>,
}

impl Mark {
    /// Of the picture a service has: light on dark. `filled`: its outline
    /// alone tells what it is, not what is light in it.
    fn of(parts: &Parts, filled: bool) -> Mark {
        let p = &parts.service;
        let (w, h) = (p.w as usize, p.h as usize);
        let mut light: Vec<f32> = (p.bgra.chunks_exact(4))
            .map(|p| {
                let [b, g, r, a] = [p[0], p[1], p[2], p[3]].map(f32::from);
                let lum = 0.30 * r + 0.59 * g + 0.11 * b;
                ((lum - 75.0) / 115.0).clamp(0.0, 1.0) * a / 255.0
            })
            .collect();
        // (Some are of a darker grey: as light as the others.)
        let mut lit: Vec<f32> = light.iter().copied().filter(|&l| l > 0.35).collect();
        lit.sort_by(f32::total_cmp);
        let most = lit.get(lit.len() * 9 / 10).copied().unwrap_or(1.0);
        light.iter_mut().for_each(|l| *l = (*l / most).min(1.0));
        if filled {
            let solid: Vec<bool> = p.bgra.chunks_exact(4).map(|p| p[3] > 127).collect();
            for (l, far) in light.iter_mut().zip(inwards(&solid, w)) {
                *l = l.max((f32::from(far) - 3.0).clamp(0.0, 1.0));
            }
        }
        let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
        for i in (0..w * h).filter(|&i| light[i] > 0.35) {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
        if x0 >= x1 {
            (x0, y0, x1, y1) = (0, 0, w, h);
        }
        // The larger of its sides fills the field.
        let each = (x1 - x0).max(y1 - y0) as f32 / MARK;
        let middle = ((x0 + x1) as f32 / 2.0, (y0 + y1) as f32 / 2.0);
        let half = FIELD as f32 / 2.0;
        let at = |x: f32, y: f32| smooth(&light, (w, h), (x, y));
        let cover: Vec<f32> = (0..FIELD * FIELD)
            .map(|i| {
                let (x, y) = ((i % FIELD) as f32 + 0.5, (i / FIELD) as f32 + 0.5);
                let (x, y) = ((x - half) * each + middle.0, (y - half) * each + middle.1);
                at(x, y)
            })
            .collect();
        let far = (0..FIELD * FIELD)
            .map(|i| {
                let (x, y) = ((i % FIELD) as isize, (i / FIELD) as isize);
                let n = AROUND as isize;
                let mut far = AROUND as f32;
                for dy in -n..=n {
                    for dx in -n..=n {
                        let (nx, ny) = (x + dx, y + dy);
                        let inside = 0..FIELD as isize;
                        if inside.contains(&nx)
                            && inside.contains(&ny)
                            && cover[ny as usize * FIELD + nx as usize] > 0.5
                        {
                            far = far.min((dx as f32).hypot(dy as f32));
                        }
                    }
                }
                far
            })
            .collect();
        Mark { cover, far }
    }

    /// How much of it is at `(u, v)` of a tile (0 to 1 each way), the mark
    /// `large` of that; and how far it is from there, in the tile's sides.
    fn at(&self, (u, v): (f32, f32), large: f32) -> (f32, f32) {
        let half = FIELD as f32 / 2.0;
        let of = |c: f32| (c - 0.5) / large * MARK + half;
        let (x, y) = (of(u), of(v));
        if !(0.0..FIELD as f32).contains(&x) || !(0.0..FIELD as f32).contains(&y) {
            return (0.0, 1.0);
        }
        let size = (FIELD, FIELD);
        let far = smooth(&self.far, size, (x, y));
        let far = if far >= AROUND as f32 - 0.5 {
            1.0
        } else {
            far / MARK * large
        };
        (smooth(&self.cover, size, (x, y)), far)
    }
}

/// What is at `(x, y)` of a field, between its points.
fn smooth(of: &[f32], (w, h): (usize, usize), (x, y): (f32, f32)) -> f32 {
    let (x, y) = (
        (x - 0.5).clamp(0.0, (w - 1) as f32),
        (y - 0.5).clamp(0.0, (h - 1) as f32),
    );
    let (ax, ay) = (x as usize, y as usize);
    let (bx, by) = ((ax + 1).min(w - 1), (ay + 1).min(h - 1));
    let (tx, ty) = (x.fract(), y.fract());
    let up = of[ay * w + ax] * (1.0 - tx) + of[ay * w + bx] * tx;
    let down = of[by * w + ax] * (1.0 - tx) + of[by * w + bx] * tx;
    up * (1.0 - ty) + down * ty
}

/// A colour being laid on another: as far as it covers.
#[derive(Clone, Copy, Default)]
struct Dab([f32; 4]);

impl Dab {
    fn lay(&mut self, rgb: Rgb, a: f32) {
        let a = a.clamp(0.0, 1.0);
        for (c, over) in self.0.iter_mut().zip(rgb) {
            *c = *c * (1.0 - a) + f32::from(over) * a;
        }
        self.0[3] = self.0[3] * (1.0 - a) + a;
    }

    fn on(&mut self, rgb: Rgb, whether: bool) {
        if whether {
            self.lay(rgb, 1.0);
        }
    }
}

/// How far `(u, v)` is from a tile's edge, that far in from the tile's
/// square and its corners so round; below 0: on it.
fn square((u, v): (f32, f32), inset: f32, round: f32) -> f32 {
    let h = 0.5 - inset - round;
    let (x, y) = ((u - 0.5).abs() - h, (v - 0.5).abs() - h);
    x.max(0.0).hypot(y.max(0.0)) + x.max(y).min(0.0) - round
}

fn circle((u, v): (f32, f32), inset: f32) -> f32 {
    (u - 0.5).hypot(v - 0.5) - (0.5 - inset)
}

/// A soft edge, `wide`, from all to nothing.
fn soft(d: f32, wide: f32) -> f32 {
    (1.0 - d / wide).clamp(0.0, 1.0).powi(2)
}

/// A colour's hue kept, its strength and its light each so many times as
/// much, neither too little nor too much. What has no hue is `plain`.
fn strong(rgb: Rgb, more: f32, lighter: f32, plain: Rgb) -> Rgb {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    let l = (hi + lo) / 2.0;
    if hi - lo < 0.05 {
        return plain;
    }
    let s = (hi - lo) / (1.0 - (2.0 * l - 1.0).abs()).max(0.01);
    let hue = if hi == r {
        ((g - b) / (hi - lo)).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / (hi - lo) + 2.0
    } else {
        (r - g) / (hi - lo) + 4.0
    };
    // (Blue looks darker than the others are.)
    let l = if (3.0..4.32).contains(&hue) {
        0.6
    } else {
        (l * lighter).clamp(0.45, 0.64)
    };
    let s = (s * more).clamp(0.5, 0.86);
    let a = s * l.min(1.0 - l);
    [0.0, 8.0, 4.0].map(|n: f32| {
        let k = (n + hue * 2.0).rem_euclid(12.0);
        let c = l - a * (k - 3.0).min(9.0 - k).clamp(-1.0, 1.0);
        (c * 255.0).round().clamp(0.0, 255.0) as u8
    })
}

fn darker(rgb: Rgb, by: f32) -> Rgb {
    rgb.map(|c| (f32::from(c) * by) as u8)
}

/// As ink takes to paper: here and there less of it.
fn inked(u: f32, v: f32) -> f32 {
    const GRAIN: f32 = 69.0;
    let (x, y) = (u * GRAIN + 64.0, v * GRAIN + 64.0);
    let of = |x: f32, y: f32| {
        let mut n = (x as u32).wrapping_mul(0x9e37_79b1) ^ (y as u32).wrapping_mul(0x85eb_ca6b);
        n = (n ^ n >> 15).wrapping_mul(0x2c1b_3c6d);
        ((n ^ n >> 13) & 0xffff) as f32 / 65535.0
    };
    let (tx, ty) = (x.fract(), y.fract());
    let up = of(x, y) * (1.0 - tx) + of(x + 1.0, y) * tx;
    let down = of(x, y + 1.0) * (1.0 - tx) + of(x + 1.0, y + 1.0) * tx;
    if up * (1.0 - ty) + down * ty > 0.32 {
        1.0
    } else {
        0.47
    }
}

/// What a tile is at one of its points. (Pixel art is `squares`.)
fn tile(theme: IconTheme, mark: &Mark, own: Rgb, icon: usize, at: (f32, f32)) -> Dab {
    const PLAIN: Rgb = [0x98, 0xa0, 0xae];
    let (u, v) = at;
    let mut d = Dab::default();
    match theme {
        IconTheme::Usual | IconTheme::Pixelart => {}
        IconTheme::Cyberpunk => {
            const NIGHT: Rgb = [10, 11, 18];
            const YELLOW: Rgb = [252, 238, 10];
            let c = strong(own, 1.8, 1.4, PLAIN);
            // A square, two of its corners cut off.
            let (a, cut) = (0.11, 0.2);
            let across = (u + v - 1.0).abs() - (1.0 - 2.0 * a - cut);
            let edge = square(at, a, 0.0).max(across * std::f32::consts::FRAC_1_SQRT_2);
            d.lay(c, 0.85 * soft(edge, 0.1));
            d.on(c, edge < 0.0);
            d.on(NIGHT, edge < -0.035);
            d.on([22, 26, 40], edge < -0.06 && (v / 0.055).fract() < 0.22);
            let large = 0.56;
            d.lay([255, 0, 110], mark.at((u + 0.028, v), large).0);
            d.lay([0, 240, 255], mark.at((u - 0.028, v), large).0);
            d.lay(YELLOW, mark.at(at, large).0);
            let bar = (0.59..0.73).contains(&u) && (0.815..0.85).contains(&v);
            d.on(YELLOW, bar);
        }
        IconTheme::Brutalism => {
            // (Painted concrete: greyer than the others.)
            let c = strong(own, 1.7, 1.35, [0xf2; 3]);
            let c = paint::mix(c, [0xb9, 0xbb, 0xbd], 0.55);
            let within = |from: f32, to: f32| (from..to).contains(&u) && (from..to).contains(&v);
            d.on(BLACK, within(0.18, 0.937) || within(0.09, 0.847));
            d.on(c, within(0.165, 0.772));
            d.lay(BLACK, mark.at((u + 0.0315, v + 0.0315), 0.54).0);
        }
        IconTheme::Sunset => {
            const NIGHT: Rgb = [28, 10, 48];
            const SKY: [Rgb; 4] = [
                [255, 214, 92],
                [255, 120, 96],
                [240, 60, 150],
                [110, 40, 170],
            ];
            let edge = circle(at, 0.1);
            d.lay(BLACK, 0.45 * soft(circle((u, v - 0.03), 0.1), 0.08));
            d.on(NIGHT, edge < 0.015);
            d.on(strong(own, 1.35, 1.25, PLAIN), edge < 0.0);
            d.on(NIGHT, edge < -0.05);
            // The sun, in stripes the lower it is.
            let stripe = (0..4).any(|i| {
                let y = 0.6 + 0.08 * i as f32;
                (y..y + 0.012 + 0.006 * i as f32).contains(&v)
            });
            if edge < -0.075 && !stripe {
                let t = ((v - 0.16) / 0.68).clamp(0.0, 0.999) * 3.0;
                let i = t as usize;
                d.lay(mix(SKY[i], SKY[i + 1], t.fract()), 1.0);
            }
            let around = mark.at((u, v - 0.012), 0.5).1;
            d.on([40, 8, 60], around < 0.02);
            d.lay(WHITE, mark.at(at, 0.5).0);
        }
        IconTheme::Comic => {
            const INK: Rgb = [15, 15, 20];
            let c = strong(own, 1.6, 1.4, PLAIN);
            d.on(BLACK, square((u - 0.04, v - 0.04), 0.1, 0.12) < 0.0);
            let edge = square(at, 0.1, 0.12);
            d.on(INK, edge < 0.0);
            if edge < -0.05 {
                d.lay(c, 1.0);
                // Dots, larger towards the corner below at the right.
                let step = 0.075;
                let row = (v / (step * 0.87)).round();
                let aside = if row as i32 % 2 == 0 { 0.0 } else { 0.5 };
                let x = ((u / step - aside).round() + aside) * step;
                let y = row * step * 0.87;
                let large = step * 0.52 * (x + y - 0.75).max(0.0);
                d.on(darker(c, 0.6), (u - x).hypot(v - y) < large);
            }
            d.on(INK, mark.at((u - 0.01, v - 0.014), 0.58).1 < 0.028);
            d.lay(WHITE, mark.at(at, 0.58).0);
        }
        IconTheme::Stamp => {
            let ink = darker(strong(own, 1.3, 0.95, PLAIN), 0.62);
            // (No two kinds are put down as straight.)
            let turn = ((icon * 37 % 17) as f32 - 8.0).to_radians();
            let (x, y) = (u - 0.5, v - 0.5);
            let (sin, cos) = turn.sin_cos();
            let at = (x * cos - y * sin + 0.5, x * sin + y * cos + 0.5);
            let edge = circle(at, 0.1);
            d.lay(BLACK, 0.45 * soft(circle((u, v - 0.03), 0.1), 0.07));
            d.on([244, 232, 205], edge < 0.0);
            let ring = (-0.085..-0.05).contains(&edge) || (-0.12..-0.105).contains(&edge);
            let much = if ring { 1.0 } else { mark.at(at, 0.47).0 };
            d.lay(ink, much * inked(at.0, at.1));
        }
        IconTheme::Glass => {
            let c = darker(strong(own, 1.2, 1.2, PLAIN), 0.8);
            let edge = square(at, 0.1, 0.24);
            d.lay(BLACK, 0.45 * soft(square((u, v - 0.03), 0.1, 0.24), 0.09));
            if edge < 0.0 {
                d = Dab::default();
                d.lay(c, 0.84);
                let lit = ((u - 0.5) / 0.6).hypot((v + 0.035) / 0.515) < 1.0;
                d.lay(WHITE, if lit { 0.27 } else { 0.0 });
                d.lay(WHITE, if edge > -0.024 { 0.8 } else { 0.0 });
            }
            d.lay(BLACK, 0.5 * soft(mark.at((u, v - 0.015), 0.54).1, 0.04));
            d.lay(WHITE, mark.at(at, 0.54).0);
        }
        IconTheme::Minimal => {
            let edge = circle(at, 0.14);
            d.on(WHITE, edge < 0.03);
            d.on(darker(strong(own, 1.1, 1.0, PLAIN), 0.85), edge < 0.0);
            d.lay(WHITE, mark.at(at, 0.42).0);
        }
    }
    d
}

/// What a service's mark is at a point: no tile under it, and grey.
fn service(theme: IconTheme, mark: &Mark, at: (f32, f32)) -> Dab {
    const LARGE: f32 = 0.7;
    let (u, v) = at;
    // Its colour, what is around it, and how wide.
    let (lit, around, wide) = match theme {
        IconTheme::Cyberpunk => ([0xd4, 0xe4, 0xe8], [10, 11, 18], 0.04),
        IconTheme::Brutalism => ([0xc6, 0xc8, 0xca], BLACK, 0.05),
        IconTheme::Sunset => ([0xe2, 0xcc, 0xdc], [40, 8, 60], 0.04),
        IconTheme::Comic => ([0xe4, 0xe6, 0xea], [15, 15, 20], 0.05),
        IconTheme::Stamp => ([0x6a, 0x62, 0x5a], [244, 232, 205], 0.045),
        IconTheme::Minimal => ([0x5c, 0x64, 0x70], WHITE, 0.035),
        _ => (SERVICE, OUTLINE, 0.035),
    };
    let mut d = Dab::default();
    match theme {
        IconTheme::Glass => {
            d.lay(BLACK, 0.7 * soft(mark.at((u, v - 0.01), LARGE).1, 0.055));
            d.lay(
                around,
                if mark.at(at, LARGE).1 < 0.022 {
                    0.85
                } else {
                    0.0
                },
            );
        }
        IconTheme::Brutalism | IconTheme::Comic => {
            d.on(around, mark.at((u - 0.03, v - 0.03), LARGE).1 < wide * 0.7);
            d.on(around, mark.at(at, LARGE).1 < wide * 0.7);
        }
        _ => d.on(around, mark.at(at, LARGE).1 < wide),
    }
    if theme == IconTheme::Cyberpunk {
        d.lay([255, 0, 110], 0.8 * mark.at((u + 0.02, v), LARGE).0);
        d.lay([0, 240, 255], 0.8 * mark.at((u - 0.02, v), LARGE).0);
    }
    let much = mark.at(at, LARGE).0;
    let much = match theme {
        IconTheme::Stamp => much * inked(u, v),
        _ => much,
    };
    d.lay(lit, much);
    d
}

/// Pixel art's squares, row by row.
fn squares(mark: &Mark, own: Rgb, service: bool) -> Vec<Dab> {
    const INK: Rgb = [24, 20, 37];
    let c = strong(own, 1.2, 1.2, [0x98, 0xa0, 0xae]);
    let n = SQUARES;
    let mut px = vec![Dab::default(); n * n];
    if !service {
        for i in 0..n * n {
            let (x, y) = (i % n, i / n);
            let side = |at: usize| (at.min(n - 1 - at)).checked_sub(1);
            let (Some(x1), Some(y1)) = (side(x), side(y)) else {
                continue;
            };
            let rgb = match (x1 + y1, x1.min(y1)) {
                (0 | 1, _) => continue,
                (2, _) | (_, 0) => INK,
                _ if x == 2 || y == 2 => mix(c, WHITE, 0.45),
                _ if x == n - 3 || y >= n - 4 => darker(c, 0.62),
                _ => c,
            };
            px[i].lay(rgb, 1.0);
        }
    }
    // A square is the mark's where it covers enough of it.
    let across = if service {
        SERVICE_SQUARES
    } else {
        MARK_SQUARES
    };
    let from = (n - across) / 2;
    let covers = |x: usize, y: usize| {
        const N: usize = 4;
        let of = |at: usize, i: usize| {
            ((at as f32 + (i as f32 + 0.5) / N as f32) / across as f32).clamp(0.0, 1.0)
        };
        let sum: f32 = (0..N * N)
            .map(|i| mark.at((of(x, i % N), of(y, i / N)), 1.0).0)
            .sum();
        sum / (N * N) as f32 > 0.41
    };
    let on: Vec<(usize, usize)> = (0..across * across)
        .map(|i| (i % across, i / across))
        .filter(|&(x, y)| covers(x, y))
        .map(|(x, y)| (x + from, y + from))
        .collect();
    for &(x, y) in &on {
        if service {
            for (dx, dy) in [(1, 0), (1, 2), (0, 1), (2, 1)] {
                px[(y + dy - 1) * n + x + dx - 1].lay(INK, 1.0);
            }
        }
        // (Its shadow, on the tile's own ground.)
        let under = if service { y + 1 } else { (y + 1).min(n - 3) };
        px[under * n + x].lay(INK, 1.0);
    }
    for &(x, y) in &on {
        let rgb = if service { SERVICE } else { [255, 250, 230] };
        px[y * n + x].lay(rgb, 1.0);
    }
    px
}

/// What tells such a picture from another.
pub(super) type Key = (IconTheme, usize, bool, bool, u32);

/// The sign of `icon` in this theme, `r` from its middle to its edge, a
/// service's or not; its middle is in the picture's. As grey as the usual
/// one with `grey`.
pub(super) fn drawn(
    theme: IconTheme,
    icon: usize,
    is_service: bool,
    grey: bool,
    r: f32,
) -> Option<Arc<paint::Icon>> {
    let key = (theme, icon, is_service, grey, r.to_bits());
    if let Some(p) = with_kept(|k| k.themed.get(&key).cloned()) {
        return Some(p);
    }
    let parts = parts(icon)?;
    let mark = with_kept(|k| k.marks.get(&icon).cloned());
    let mark = mark.unwrap_or_else(|| {
        let of = map::data().layers.iter().find(|l| l.key == "flamingos");
        let filled = of.is_some_and(|l| l.icon == icon);
        let made = Arc::new(Marked(Mark::of(&parts, filled)));
        with_kept(|k| k.marks.insert(icon, made.clone()));
        made
    });
    let mark = &mark.0;
    let art = theme == IconTheme::Pixelart;
    let squares = art.then(|| squares(mark, parts.colour, is_service));
    // Its tile, so many pixels wide: about as large as the usual one.
    let wide = r * if art { 2.1 } else { 2.25 };
    let half = (wide / 2.0).ceil().max(1.0) as usize;
    let side = half * 2 + 1;
    // (So many points across a pixel.)
    let n: usize = if wide < 90.0 { 4 } else { 3 };
    let mut bgra = Vec::with_capacity(side * side * 4);
    for i in 0..side * side {
        let mut sum = [0f32; 4];
        for j in 0..n * n {
            let of = |at: usize, part: usize| {
                let at = at as f32 + (part as f32 + 0.5) / n as f32;
                (at - side as f32 / 2.0) / wide + 0.5
            };
            let at = (of(i % side, j % n), of(i / side, j / n));
            if !(0.0..1.0).contains(&at.0) || !(0.0..1.0).contains(&at.1) {
                continue;
            }
            let d = match &squares {
                Some(s) => {
                    let of = |c: f32| ((c * SQUARES as f32) as usize).min(SQUARES - 1);
                    s[of(at.1) * SQUARES + of(at.0)]
                }
                None if is_service => service(theme, mark, at),
                None => tile(theme, mark, parts.colour, icon, at),
            };
            (0..4).for_each(|c| sum[c] += d.0[c]);
        }
        let much = sum[3].max(1e-6);
        let mut rgb = [0, 1, 2].map(|c| sum[c] / much);
        if grey {
            rgb = [(0.30 * rgb[0] + 0.59 * rgb[1] + 0.11 * rgb[2]) * 0.62; 3];
        }
        let [r, g, b] = rgb.map(|c| c.round().clamp(0.0, 255.0) as u8);
        let a = (sum[3] / (n * n) as f32 * 255.0).round() as u8;
        bgra.extend([b, g, r, a]);
    }
    let made = Arc::new(paint::Icon {
        w: side as u32,
        h: side as u32,
        bgra,
        kept: Default::default(),
    });
    with_kept(|k| {
        // (While the map is brought nearer the size changes all the time.)
        if k.themed.len() > 400 {
            k.themed.clear();
        }
        k.themed.insert(key, made.clone());
    });
    Some(made)
}

/// A mark kept for its icon's next size.
pub(super) struct Marked(Mark);

#[cfg(test)]
mod tests {
    use super::*;

    /// Each theme has a look of its own for each icon, within its picture,
    /// and as a service's another one with no tile under it.
    #[test]
    fn each_theme_is_told_apart() {
        let icons = counts()[2];
        for icon in [0, 11, icons / 2, icons - 1] {
            let mut had: Vec<Vec<u8>> = Vec::new();
            for theme in IconTheme::ALL.into_iter().skip(1) {
                for service in [false, true] {
                    let p = drawn(theme, icon, service, false, 24.0).unwrap();
                    assert_eq!(p.bgra.len(), (p.w * p.h * 4) as usize);
                    assert!(p.w as f32 <= 24.0 * 2.8 && p.w % 2 == 1, "{theme:?}");
                    let solid = p.bgra.chunks(4).filter(|p| p[3] > 200).count();
                    assert!(solid > 150, "{theme:?} {icon} {service}: {solid}");
                    for i in 0..p.w as usize {
                        assert!(p.bgra[i * 4 + 3] < 40, "{theme:?} {icon}");
                    }
                    assert!(!had.contains(&p.bgra), "{theme:?} {icon}");
                    had.push(p.bgra.clone());
                }
                // Grey has no colour.
                let p = drawn(theme, icon, false, true, 24.0).unwrap();
                assert!(p.bgra.chunks(4).all(|p| p[0] == p[1] && p[1] == p[2]));
            }
        }
        let_go();
    }

    #[test]
    fn a_colour_keeps_its_hue() {
        let plain = [1, 2, 3];
        assert_eq!(strong([200; 3], 1.5, 1.2, plain), plain);
        for (of, most) in [([200, 60, 60], 0), ([60, 190, 80], 1), ([74, 85, 110], 2)] {
            let c = strong(of, 1.5, 1.2, plain);
            assert_eq!((0..3).max_by_key(|&i| c[i]), Some(most), "{of:?} {c:?}");
        }
    }
}
