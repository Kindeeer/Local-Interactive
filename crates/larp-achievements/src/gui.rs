//! The mod's windows in the icons' themes (`icon_theme`): their colours,
//! their ground, and over the game's map their shape and edge. The usual
//! theme leaves all as the look (`Palette`) has it.

use std::cell::Cell;

use crate::paint::{self, Canvas, Rgb, mix};
use crate::{Config, IconTheme, Palette, accent_of, pal, pattern};

thread_local! {
    /// The theme painted in from now on (on this thread).
    static WORN: Cell<IconTheme> = const { Cell::new(IconTheme::Usual) };
}

pub(crate) fn wear(theme: IconTheme) {
    WORN.set(theme);
}

pub(crate) fn theme() -> IconTheme {
    WORN.get()
}

/// Whether it is another than the usual one.
pub(crate) fn worn() -> bool {
    theme() != IconTheme::Usual
}

const fn hex(v: u32) -> Rgb {
    [(v >> 16) as u8, (v >> 8) as u8, v as u8]
}

const INK: Rgb = [0x10, 0x10, 0x12];
const PAPER: Rgb = [0xff; 3];

/// A theme's colours; None: the usual one's are the look's.
pub(crate) const fn palette(theme: IconTheme) -> Option<Palette> {
    // The page, a card on it, one that is done, a tile, a track, the words
    // (the clearest, softer, the faintest), the accent and the edge.
    let c = match theme {
        IconTheme::Usual => return None,
        IconTheme::Cyberpunk => [
            0x0a_0b16, 0x16_1830, 0x1c_2238, 0x23_2745, 0x2b_2f55, 0xe6_fbff, 0x9f_c4d6, 0x7c_97b0,
            0xfc_ee0a, 0x00_a5bb,
        ],
        IconTheme::Pixelart => [
            0x2a_2e52, 0x37_3d6c, 0x35_4a6c, 0x43_4a7e, 0x4b_5288, 0xff_f6e0, 0xc4_cbec, 0x9d_a5d2,
            0xff_d75e, 0x11_132a,
        ],
        IconTheme::Brutalism => [
            0xb9_bbbd, 0xcd_cfd1, 0xc2_c8c4, 0xa9_acae, 0x9c_9fa2, 0x0a_0a0a, 0x2c_2e30, 0x45_484b,
            0x1a_36c8, 0x08_0808,
        ],
        IconTheme::Sunset => [
            0x2a_1245, 0x47_1f5e, 0x55_2660, 0x5a_2a6c, 0x6d_3672, 0xff_f3ec, 0xe8_c6d8, 0xc9_9fc2,
            0xff_b347, 0xff_7a6a,
        ],
        IconTheme::Comic => [
            0xff_fdf5, 0xf3_eedd, 0xe6_f0da, 0xe4_dfcd, 0xd6_d1c0, 0x11_1111, 0x38_3838, 0x62_5f57,
            0xc8_1c2a, 0x10_1010,
        ],
        IconTheme::Stamp => [
            0xf0_e5cc, 0xe5_d6b6, 0xdc_d6b0, 0xda_c9a4, 0xcf_bb93, 0x35_261c, 0x57_4333, 0x75_604b,
            0x8a_2a2c, 0x8a_2a2c,
        ],
        IconTheme::Glass => [
            0x26_344e, 0x36_4766, 0x35_4f66, 0x41_5475, 0x55_6989, 0xff_ffff, 0xd3_deee, 0xa9_bad2,
            0x9f_d4ff, 0xa8_bcd8,
        ],
        IconTheme::Minimal => [
            0x17_191d, 0x20_2328, 0x22_2826, 0x2a_2d33, 0x33_373e, 0xf2_f3f5, 0xa9_aeb7, 0x7c_828d,
            0xf2_f3f5, 0x2c_3037,
        ],
    };
    Some(Palette {
        pill: hex(c[0]),
        pill_edge: hex(c[9]),
        badge: hex(c[3]),
        white: hex(c[5]),
        muted: hex(c[6]),
        subtle: hex(c[7]),
        page: hex(c[0]),
        card: hex(c[1]),
        card_done: hex(c[2]),
        tile: hex(c[3]),
        track: hex(c[4]),
        name_locked: hex(c[6]),
        accent: Some(hex(c[8])),
    })
}

/// How light a colour is to the eye, 0 to 1.
fn light(rgb: Rgb) -> f32 {
    let [r, g, b] = rgb.map(|v| (f32::from(v) / 255.0).powf(2.2));
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

/// Whether letters of this colour are thickened: dark ones on a light page
/// come out thinner than light ones on a dark one.
pub(crate) fn thickened(rgb: Rgb) -> bool {
    worn() && light(rgb) < 0.2 && light(pal().page) > 0.4
}

/// How well one is read on the other: 1 (not at all) to 21.
fn apart(a: Rgb, b: Rgb) -> f32 {
    let (a, b) = (light(a) + 0.05, light(b) + 0.05);
    a.max(b) / a.min(b)
}

/// What is read best on `back`, an accent: dark or light (in the usual theme
/// always dark).
pub(crate) fn on(back: Rgb) -> Rgb {
    if worn() && apart(PAPER, back) > apart(INK, back) {
        PAPER
    } else {
        INK
    }
}

/// The letters of a key's cap, which is as light as the words are.
pub(crate) fn ink() -> Rgb {
    if light(pal().white) > 0.13 {
        [0; 3]
    } else {
        pal().page
    }
}

/// `rgb`, as much darker or lighter as it must be to be read on `back`.
pub(crate) fn read_on(back: Rgb, rgb: Rgb) -> Rgb {
    read_on_all([back], rgb)
}

/// The same for a theme's page and the cards on it.
pub(crate) fn read_in(look: &Palette, rgb: Rgb) -> Rgb {
    read_on_all([look.page, look.card], rgb)
}

fn read_on_all<const N: usize>(backs: [Rgb; N], rgb: Rgb) -> Rgb {
    let to = if light(backs[0]) > 0.18 {
        [0; 3]
    } else {
        PAPER
    };
    (0..=10)
        .map(|i| mix(rgb, to, i as f32 / 10.0))
        .find(|&c| backs.iter().all(|&back| apart(c, back) >= 4.0))
        .unwrap_or(to)
}

/// The same for a word of a colour of its own on the page.
pub(crate) fn word(rgb: Rgb) -> Rgb {
    if worn() { read_in(&pal(), rgb) } else { rgb }
}

fn noise(x: f32, y: f32) -> f32 {
    let (x, y) = (x.max(0.0) as u32, y.max(0.0) as u32);
    let mut n = x.wrapping_mul(374_761_393) ^ y.wrapping_mul(668_265_263);
    n = (n ^ (n >> 13)).wrapping_mul(1_274_126_177);
    ((n ^ (n >> 16)) & 0xff) as f32 / 255.0
}

/// The ground at `(x, y)` of one `w` by `h`, all in units.
fn ground_at(theme: IconTheme, page: Rgb, (x, y): (f32, f32), (w, h): (f32, f32)) -> Rgb {
    let t = (y / h).clamp(0.0, 1.0);
    match theme {
        IconTheme::Cyberpunk => {
            // Lines of a screen, a grid, and a red light from above.
            let line = if y % 4.0 < 1.3 { 0.05 } else { 0.0 };
            let grid = if x % 26.0 < 1.0 || y % 26.0 < 1.0 {
                0.07
            } else {
                0.0
            };
            let c = mix(page, hex(0x00_e5ff), line + grid);
            mix(c, hex(0xff_2a6d), 0.16 * (1.0 - t).powi(3))
        }
        IconTheme::Pixelart => {
            // Darker below, by more and more squares.
            const FROM: [f32; 4] = [0.1, 0.6, 0.9, 0.35];
            let at = |v: f32| (v / 4.0) as usize % 2;
            if t > FROM[at(x) + 2 * at(y)] {
                mix(page, [0; 3], 0.14)
            } else {
                page
            }
        }
        IconTheme::Brutalism => {
            // Concrete: grains, and here and there a pore.
            let grain = noise(x * 1.3, y * 1.3) - 0.5;
            let wide = noise(x / 7.0, y / 5.0) - 0.5;
            let pore = noise(x / 2.0 + 911.0, y / 2.0) > 0.996;
            let c = mix(page, PAPER, 0.05 + 0.07 * grain + 0.04 * wide);
            if pore { mix(c, [0; 3], 0.16) } else { c }
        }
        IconTheme::Sunset => {
            let (night, dusk) = (hex(0x1f_0f3d), hex(0x54_205f));
            let c = mix(night, dusk, (t / 0.6).min(1.0));
            let c = mix(c, hex(0x8c_2a56), ((t - 0.6) / 0.4).max(0.0));
            // (The stripes the sun has as it goes down.)
            let striped = t > 0.72 && ((y - 0.72 * h) / 9.0).fract() < 0.16 + 0.5 * (t - 0.72);
            if striped { mix(c, night, 0.22) } else { c }
        }
        IconTheme::Comic => {
            // Printed dots, larger towards the corner.
            let of = |v: f32| (v / 9.0).rem_euclid(1.0) - 0.5;
            let d = of(x + y).hypot(of(x - y));
            let r = 0.42 * ((x / w + t) / 2.0 - 0.35).max(0.0);
            if d < r { hex(0xc9_e6f8) } else { page }
        }
        IconTheme::Stamp => {
            let grain = noise(x * 1.3, y * 1.3) - 0.5;
            let wide = noise(x / 5.0, y / 3.0) - 0.5;
            let much = 0.06 + 0.14 * grain + 0.05 * wide;
            mix(page, hex(0x9c_7d50), much.max(0.0))
        }
        IconTheme::Glass => {
            let c = mix(hex(0x43_577d), hex(0x1a_2438), t.sqrt());
            // (The light on it.)
            if x + y * 0.7 < w * 0.72 {
                mix(c, PAPER, 0.1 * (1.0 - t))
            } else {
                c
            }
        }
        IconTheme::Usual | IconTheme::Minimal => page,
    }
}

const fn packed([r, g, b]: Rgb) -> u32 {
    (r as u32) << 16 | (g as u32) << 8 | b as u32
}

/// The whole of a page's ground, 0x00RRGGBB each, row by row.
pub(crate) fn ground_of((w, h): (u32, u32), k: f32) -> Vec<u32> {
    let (theme, page) = (theme(), pal().page);
    let size = (w as f32 / k, h as f32 / k);
    (0..h)
        .flat_map(|y| (0..w).map(move |x| (x, y)))
        .map(|(x, y)| {
            let at = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            packed(ground_at(theme, page, at, size))
        })
        .collect()
}

/// Fills all of `c`, painted at scale `k`, with the window's ground.
pub(crate) fn ground(c: &mut Canvas, k: f32) {
    let all = (0.0, 0.0, c.w as f32, c.h as f32);
    ground_in(c, all, k);
}

/// The same of a part of it only (over what went on under that).
pub(crate) fn ground_in(c: &mut Canvas, (x0, y0, x1, y1): (f32, f32, f32, f32), k: f32) {
    let (theme, page) = (theme(), pal().page);
    if matches!(theme, IconTheme::Usual | IconTheme::Minimal) {
        c.rect(x0, y0, x1, y1, page);
        return;
    }
    let (w, h) = (c.w, c.h);
    let size = (w as f32 / k, h as f32 / k);
    let to = |v: f32, most: u32| (v.ceil().max(0.0) as u32).min(most);
    for y in y0.max(0.0) as u32..to(y1, h) {
        let row = &mut c.words()[(y * w) as usize..][..w as usize];
        for x in x0.max(0.0) as u32..to(x1, w) {
            let at = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            row[x as usize] = packed(ground_at(theme, page, at, size));
        }
    }
}

/// What the windows over the game's map are painted in: another, and they are
/// painted anew.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Dress {
    theme: IconTheme,
    pattern: pattern::Pattern,
    accent: Rgb,
}

pub(crate) fn dress(c: &Config) -> Dress {
    Dress {
        theme: c.icon_theme,
        pattern: c.pattern,
        accent: accent_of(c),
    }
}

/// Fills all of `c`, a window over the game's map painted at scale `k`, as
/// the page's ground is: the pattern where one is on, else the theme's.
pub(crate) fn window(c: &mut Canvas, k: f32) {
    let all = (0.0, 0.0, c.w as f32, c.h as f32);
    window_in(c, all, k);
}

/// The same of a part of it only (over what went on under that).
pub(crate) fn window_in(c: &mut Canvas, part: (f32, f32, f32, f32), k: f32) {
    if !pattern::window(c, part, k) {
        ground_in(c, part, k);
    }
}

/// What of `px`, `size` large, is the bare page becomes what is on `on` at
/// `(x, y)`, where it is to be laid.
pub(crate) fn see_through(on: &mut Canvas, (x, y): (f32, f32), size: (u32, u32), px: &mut [u32]) {
    if !worn() {
        return;
    }
    let page = packed(pal().page);
    let (w, h) = (on.w as usize, on.h as usize);
    let (x, y) = (x.round().max(0.0) as usize, y.round().max(0.0) as usize);
    if x >= w {
        return;
    }
    let under = on.words();
    for (row, to) in px.chunks_exact_mut(size.0 as usize).enumerate() {
        if y + row >= h {
            break;
        }
        for (to, &from) in to.iter_mut().zip(&under[(y + row) * w + x..][..w - x]) {
            if *to & 0xff_ffff == page {
                *to = from;
            }
        }
    }
}

/// Lays a card over the game, its corners `r` round and painted at scale
/// `k`, on a page's picture of the game.
pub(crate) fn lay(on: &mut Canvas, (x, y): (f32, f32), card: &mut Canvas, r: f32, k: f32) {
    let size = (card.w, card.h);
    let Some(px) = framed(card, r, 255.0, 0.0, k) else {
        on.lay(x, y, size, card.words(), r);
        return;
    };
    let (w, h) = (on.w as usize, on.h as usize);
    let (x, y) = (x.round().max(0.0) as usize, y.round().max(0.0) as usize);
    let under = on.words();
    for (row, from) in px.chunks_exact(size.0 as usize).enumerate() {
        for (col, &from) in from.iter().enumerate() {
            if y + row < h && x + col < w {
                let to = &mut under[(y + row) * w + x + col];
                let less = 255 - (from >> 24);
                let part = |by: u32| {
                    (((*to >> by & 0xff) * less + 127) / 255 + (from >> by & 0xff)).min(255) << by
                };
                *to = part(16) | part(8) | part(0);
            }
        }
    }
}

/// How far `(x, y)` is out of a window `w` by `h` (below 0: inside), its
/// corners `r` round in the usual theme; all in units.
fn far(theme: IconTheme, (x, y): (f32, f32), (w, h): (f32, f32), r: f32) -> f32 {
    let square = (-x).max(x - w).max(-y).max(y - h);
    let round = |r: f32| paint::rounded_distance(0.0, 0.0, w, h, r, x, y);
    match theme {
        IconTheme::Cyberpunk => {
            // Two corners are cut.
            let cut = |a: f32, b: f32| (18.0 - a - b) * std::f32::consts::FRAC_1_SQRT_2;
            square.max(cut(w - x, y)).max(cut(x, h - y))
        }
        IconTheme::Pixelart => {
            let (dx, dy) = (x.min(w - x), y.min(h - y));
            let step = |a: f32, b: f32| (a - dx).min(b - dy);
            square.max(step(4.0, 8.0)).max(step(8.0, 4.0))
        }
        IconTheme::Brutalism => square,
        IconTheme::Minimal => round(5.0),
        IconTheme::Glass => round((r * 1.5).min(w.min(h) / 2.0)),
        IconTheme::Stamp => {
            // Its edge is bitten.
            let bite = |along: f32, off: f32| 2.9 - (along.rem_euclid(11.0) - 5.5).hypot(off);
            square
                .max(bite(x, y))
                .max(bite(x, h - y))
                .max(bite(y, x))
                .max(bite(y, w - x))
        }
        IconTheme::Usual | IconTheme::Sunset | IconTheme::Comic => round(r),
    }
}

/// How far from the edge its line and light go, in units.
const EDGE: f32 = 15.0;

/// What is on a window's edge, `d` from it (below 0: inside): its colour and
/// how much of it.
fn edge(theme: IconTheme, d: f32, (x, y): (f32, f32), (w, h): (f32, f32)) -> (Rgb, f32) {
    let within = |t: f32| (d + t + 0.5).clamp(0.0, 1.0);
    // (A line that is thicker at the right and below, as a shadow.)
    let shaded = |thin: f32, thick: f32| {
        let t = if w - x < thick || h - y < thick {
            thick
        } else {
            thin
        };
        within(t)
    };
    match theme {
        IconTheme::Cyberpunk => {
            let c = mix(hex(0x00_e5ff), hex(0xff_2a6d), (x / w + y / h) / 2.0);
            let glow = 0.55 * (1.0 + d / 14.0).clamp(0.0, 1.0).powi(2);
            (c, within(2.0).max(glow))
        }
        IconTheme::Pixelart => {
            if d > -4.0 {
                (hex(0x11_132a), 1.0)
            } else if d > -8.0 {
                let lit = x + y * w / h < w && (x < 9.0 || y < 9.0);
                (hex(if lit { 0x8a_93d8 } else { 0x1c_1f40 }), 1.0)
            } else {
                ([0; 3], 0.0)
            }
        }
        IconTheme::Brutalism => ([0x08; 3], shaded(3.0, 5.5)),
        IconTheme::Sunset => (mix(hex(0xff_c04d), hex(0xff_4f8b), y / h), within(2.0)),
        IconTheme::Comic => ([0x10; 3], shaded(3.0, 5.0)),
        IconTheme::Stamp => {
            let off = x.min(w - x).min(y).min(h - y);
            let line = (3.9..5.3).contains(&off);
            let ink = if line {
                0.55 + 0.4 * noise(x * 1.5, y * 1.5)
            } else {
                0.0
            };
            (hex(0x8a_2a2c), ink)
        }
        IconTheme::Glass => {
            let ring = within(5.0) * (1.0 - within(1.3));
            (PAPER, 0.6 * within(1.3) + 0.12 * ring)
        }
        IconTheme::Usual | IconTheme::Minimal => ([0; 3], 0.0),
    }
}

/// The scale of the edge of a window `h` pixels tall painted at `k`: a low
/// one (the arrow's) has a finer edge, or it would cover what is in it.
fn fine(h: u32, k: f32) -> f32 {
    k * (h as f32 / k / 90.0).clamp(0.5, 1.0)
}

/// Lays the theme's edge on `c`, a window painted at scale `k`, its corners
/// `r` round (pixels).
fn edged(c: &mut Canvas, r: f32, k: f32) {
    let theme = theme();
    let (w, h) = (c.w, c.h);
    let k = fine(h, k);
    let size = (w as f32 / k, h as f32 / k);
    let near = (EDGE * k).ceil() as u32;
    let r = r / k;
    for (y, row) in (0..h).zip(c.words().chunks_exact_mut(w as usize)) {
        let ends = y < near || y + near >= h;
        for (x, px) in (0..w).zip(row) {
            if !ends && x >= near && x + near < w {
                continue;
            }
            let at = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            let (rgb, much) = edge(theme, far(theme, at, size, r), at, size);
            if much > 0.0 {
                *px = packed(mix(hex(*px & 0xff_ffff), rgb, much.min(1.0)));
            }
        }
    }
}

/// The theme's edge on a window that is to be laid with round corners, `r`
/// (pixels) in the usual theme; how round they are in this one.
pub(crate) fn edged_as(c: &mut Canvas, r: f32, k: f32) -> f32 {
    if !worn() {
        return r;
    }
    edged(c, r, k);
    match theme() {
        IconTheme::Usual | IconTheme::Sunset | IconTheme::Comic => r,
        IconTheme::Glass => (r * 1.5).min(c.w.min(c.h) as f32 / 2.0),
        IconTheme::Minimal => 5.0 * fine(c.h, k),
        _ => 0.0,
    }
}

/// A window over the map as it is laid there: premultiplied, in the theme's
/// shape and with its edge, so opaque (of 255), but for its topmost rows down
/// to `photo`: a photo is never seen through. None: the usual theme.
pub(crate) fn framed(c: &mut Canvas, r: f32, opaque: f32, photo: f32, k: f32) -> Option<Vec<u32>> {
    let theme = theme();
    if theme == IconTheme::Usual {
        return None;
    }
    edged(c, r, k);
    // (Glass lets more of the map through.)
    let opaque = if theme == IconTheme::Glass {
        opaque.min(222.0)
    } else {
        opaque
    };
    let (w, k) = (c.w, fine(c.h, k));
    let size = (w as f32 / k, c.h as f32 / k);
    let photo = photo.round() as u32;
    let px = (0..).zip(c.words()).map(|(i, &mut word)| {
        let at = (((i % w) as f32 + 0.5) / k, ((i / w) as f32 + 0.5) / k);
        let d = far(theme, at, size, r / k) * k;
        let opaque = if i / w < photo { 255.0 } else { opaque };
        let a = ((0.5 - d).clamp(0.0, 1.0) * opaque).round() as u32;
        let part = |by: u32| (((word >> by & 0xff) * a + 127) / 255) << by;
        a << 24 | part(16) | part(8) | part(0)
    });
    Some(px.collect())
}

/// The shape of a window that is all or nothing (the page, the cards over
/// the game), its corners `r` round; in a theme `c` gets its edge.
pub(crate) fn mask(c: &mut Canvas, r: f32, k: f32) -> Vec<bool> {
    let theme = theme();
    let (w, h) = (c.w, c.h);
    if theme == IconTheme::Usual {
        return super::rounded_mask(w, h, r);
    }
    edged(c, r, k);
    let k = fine(h, k);
    let size = (w as f32 / k, h as f32 / k);
    let near = (EDGE * k).ceil() as u32 + (r * 1.5).ceil() as u32;
    let mut mask = vec![true; (w * h) as usize];
    for (i, inside) in (0..).zip(&mut mask) {
        let (x, y) = (i % w, i / w);
        if (x < near || x + near >= w) || (y < near || y + near >= h) {
            let at = ((x as f32 + 0.5) / k, (y as f32 + 0.5) / k);
            *inside = far(theme, at, size, r / k) <= 0.0;
        }
    }
    mask
}

/// A card over the game: the notices' plain one, or on the theme's ground
/// (its edge is `mask`'s).
pub(crate) fn card(w: f32, h: f32, r: f32, k: f32, edge: Rgb, body: Rgb) -> Option<Canvas> {
    if !worn() {
        return super::notice_card(w, h, r, k, edge, body);
    }
    let mut c = Canvas::new(w as u32, h as u32)?;
    ground(&mut c, k);
    Some(c)
}

/// The same with `pattern` on it, where that is one.
pub(crate) fn patterned_card(
    (w, h): (f32, f32),
    r: f32,
    k: f32,
    pattern: pattern::Pattern,
) -> Option<Canvas> {
    let (edge, body) = (pal().pill_edge, pal().pill);
    let mut c = Canvas::new(w as u32, h as u32)?;
    if !pattern::card(&mut c, k, pattern, body) {
        return card(w, h, r, k, edge, body);
    }
    if !worn() {
        c.outline(r, 1.5 * k, edge);
    }
    Some(c)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each theme's words are read on its page and on a card, and what is on
    /// its accent on that.
    #[test]
    fn every_theme_is_read() {
        for theme in IconTheme::ALL {
            let Some(p) = palette(theme) else {
                assert_eq!(theme, IconTheme::Usual);
                continue;
            };
            wear(theme);
            let accent = p.accent.unwrap();
            for back in [p.page, p.card, p.card_done, p.tile] {
                for (rgb, least) in [(p.white, 7.0), (p.muted, 4.5), (p.subtle, 3.0)] {
                    let is = apart(rgb, back);
                    assert!(is >= least, "{theme:?} {rgb:x?} on {back:x?}: {is}");
                }
            }
            assert!(apart(p.muted, p.track) >= 4.0, "{theme:?}");
            assert!(apart(accent, p.page) >= 4.0, "{theme:?}");
            assert!(apart(on(accent), accent) >= 4.5, "{theme:?}");
        }
        wear(IconTheme::Usual);
    }

    /// An accent of the player's own is read in each of them, too.
    #[test]
    fn an_accent_is_read_on_every_page() {
        for theme in IconTheme::ALL {
            let Some(p) = palette(theme) else { continue };
            for rgb in crate::ACCENT_CHOICES {
                let read = read_in(&p, rgb);
                for back in [p.page, p.card] {
                    assert!(apart(read, back) >= 4.0, "{theme:?} {rgb:x?}");
                }
            }
        }
    }

    /// On a window over the game's map every pattern leaves the words read, in
    /// each theme and look, and a part painted again is as it was.
    #[test]
    fn a_window_with_a_pattern_is_read() {
        let (mut least, mut near) = ([f32::MAX; 3], [f32::MAX; 3]);
        for theme in IconTheme::ALL {
            for pattern in pattern::Pattern::all().skip(1) {
                let c = Config {
                    icon_theme: theme,
                    pattern,
                    ..Config::default()
                };
                crate::use_list_look(&c);
                let mut cv = Canvas::new(330, 620).unwrap();
                window(&mut cv, 1.0);
                let whole = cv.words().to_vec();
                let page = packed(pal().page);
                let on = whole.iter().filter(|&&p| p != page).count();
                assert!(on * 50 > whole.len(), "{theme:?} {}", pattern.name());
                cv.rect(20.0, 0.0, 330.0, 40.0, [1, 2, 3]);
                window_in(&mut cv, (20.0, 0.0, 330.0, 40.0), 1.0);
                assert!(cv.words() == &whole[..], "{theme:?} {}", pattern.name());
                // (Some of them, and of those much alike one.)
                let words = |whole: &[u32], [white, muted, subtle]: [Rgb; 3]| {
                    let grounds: std::collections::BTreeSet<u32> =
                        (whole.iter().step_by(13)).map(|p| p & 0xf8_f8f8).collect();
                    [white, muted, subtle].map(|rgb| {
                        (grounds.iter())
                            .map(|&back| apart(rgb, hex(back)))
                            .fold(f32::MAX, f32::min)
                    })
                };
                let p = pal();
                let is = words(&whole, [p.white, p.muted, p.subtle]);
                least = std::array::from_fn(|i| least[i].min(is[i]));
                // The card of what is nearby, in the notices' looks too.
                for look in [
                    crate::NoticeTheme::Own,
                    crate::NoticeTheme::Xbox,
                    crate::NoticeTheme::PlayStation,
                    crate::NoticeTheme::Minimal,
                    crate::NoticeTheme::Glass,
                ] {
                    let c = Config {
                        theme: look,
                        ..c.clone()
                    };
                    crate::use_card_look(&c);
                    let p = crate::corner::card_words(&c);
                    let mut cv = Canvas::new(380, 190).unwrap();
                    assert!(pattern::card(&mut cv, 1.0, pattern, p.pill));
                    let is = words(cv.words(), [p.white, p.muted, p.subtle]);
                    near = std::array::from_fn(|i| near[i].min(is[i]));
                }
            }
        }
        assert!(least[0] >= 7.0 && least[1] >= 4.5, "{least:?}");
        assert!(least[2] >= 3.0, "{least:?}");
        assert!(near[0] >= 7.0 && near[1] >= 4.5, "{near:?}");
        assert!(near[2] >= 3.0, "{near:?}");
        crate::use_list_look(&Config::default());
    }

    /// The usual theme changes nothing.
    #[test]
    fn the_usual_one_is_as_before() {
        wear(IconTheme::Usual);
        let mut c = Canvas::new(40, 30).unwrap();
        c.fill([9, 8, 7]);
        assert!(framed(&mut c, 6.0, 255.0, 0.0, 1.0).is_none());
        assert_eq!(mask(&mut c, 6.0, 1.0), crate::rounded_mask(40, 30, 6.0));
        assert!(c.words().iter().all(|&p| p & 0xff_ffff == 0x09_0807));
        assert_eq!(on([0x9b, 0x6b, 0xfe]), INK);
        assert_eq!(word([1, 2, 3]), [1, 2, 3]);
    }

    /// In each other one a window is whole within its edge and open at its
    /// corner, as what lies over the map and as what is cut out.
    #[test]
    fn every_window_has_its_shape() {
        for theme in IconTheme::ALL
            .into_iter()
            .filter(|&t| t != IconTheme::Usual)
        {
            wear(theme);
            let mut c = Canvas::new(300, 200).unwrap();
            let px = framed(&mut c, 12.0, 244.0, 60.0, 1.0).unwrap();
            let mask = mask(&mut c, 12.0, 1.0);
            let middle = 100 * 300 + 150;
            assert!(px[middle] >> 24 >= 222 && mask[middle], "{theme:?}");
            // (Its photo at the top is not seen through at all.)
            let photo = 30 * 300 + 150;
            assert_eq!((px[photo] >> 24, px[middle] >> 24 < 255), (255, true));
            for (p, &inside) in px.iter().zip(&mask) {
                assert!(inside || *p >> 24 < 200, "{theme:?}");
            }
            // (Somewhere along the top; only the concrete is a plain box.)
            let open = (0..300).any(|i| px[i] >> 24 == 0 && !mask[i]);
            assert_eq!(open, theme != IconTheme::Brutalism, "{theme:?}");
        }
        wear(IconTheme::Usual);
    }
}
