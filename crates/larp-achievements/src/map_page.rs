//! How the map is painted: its tiles, the heat of where animals and
//! vehicles are, the districts' names, the pins and the card about the one
//! chosen; and the rows of its list.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::checklist::{self, Had};
use super::checklist_page::{ROBBED, Row as At, card, had_box, pill, tick_box};
use super::map::{self, CodeKind, EDGE, Row, Scene, View};
use super::paint::{self, Canvas, Rgb, mix};
use super::{
    BoardData, Device, Glyph, Item, PAD, accent_of, chevron, glyphs, guide, pal, pressed_glyph,
    small_top,
};

/// A part of the page, in units: left, top, right, bottom.
pub(crate) type Rect = (f32, f32, f32, f32);

/// What the map's corners are rounded by, in units.
const ROUND: f32 = 10.0;
/// The sea, where there is no tile.
const WATER: u32 = 0x002f_90b0;
const DARK: Rgb = [0x10, 0x10, 0x12];

// ------------------------------------------------------------ the pictures

/// The map's tiles, signs and heat maps: a head, where each is, and then they
/// themselves. It stays in the program's file until it is looked at. The
/// photos are in the pack beside the program (see `pack`).
static FILE: &[u8] = include_bytes!("map/map.bin");

#[derive(Debug, Clone, Copy)]
pub(crate) enum Blob {
    Photo(usize),
    Icon(usize),
    Heat(usize),
}

fn word_of(file: &[u8], at: usize) -> usize {
    file.get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map_or(0, u32::from_le_bytes) as usize
}

fn word(at: usize) -> usize {
    word_of(FILE, at)
}

/// How many tiles, photos (none without the pack), signs and heat maps
/// there are.
fn counts() -> [usize; 4] {
    let photos = super::pack::pack().map_or(0, |p| p.photos.iter().map(|f| word_of(f, 4)).sum());
    [word(4), photos, word(12), word(16)]
}

fn photo_file(mut i: usize) -> &'static [u8] {
    let Some(pack) = super::pack::pack() else {
        return &[];
    };
    for file in pack.photos.iter().copied() {
        let n = word_of(file, 4);
        if i < n {
            let (from, len) = (word_of(file, 8 + i * 8), word_of(file, 12 + i * 8));
            return file.get(from..from + len).unwrap_or(&[]);
        }
        i -= n;
    }
    &[]
}

const HEAD: usize = 20;

pub(crate) fn blob(what: Blob) -> &'static [u8] {
    let [tiles, _, icons, heats] = counts();
    let at = match what {
        Blob::Photo(i) => return photo_file(i),
        Blob::Icon(i) if i < icons => i,
        Blob::Heat(i) if i < heats => icons + i,
        _ => return &[],
    };
    let at = HEAD + tiles * 12 + at * 8;
    let (from, len) = (word(at), word(at + 4));
    FILE.get(from..from + len).unwrap_or(&[])
}

/// A tile: 256 by 256 pixels, or all of one colour.
struct Tile {
    px: Vec<u32>,
    flat: u32,
}

const SIDE: usize = 256;
/// The nearest level of tiles.
const LEVELS: u32 = 5;

/// Metres a pixel of a tile of level `z`.
fn metres(z: u32) -> f32 {
    32.0 / (1 << z) as f32
}

/// The JPEG of tile `(x, y)` of level `z`, or its colour.
fn tile_file(z: u32, x: usize, y: usize) -> Result<&'static [u8], u32> {
    let key = (z as usize) << 16 | y << 8 | x;
    let (mut lo, mut hi) = (0, counts()[0]);
    while lo < hi {
        let mid = (lo + hi) / 2;
        let at = HEAD + mid * 12;
        match word(at).cmp(&key) {
            std::cmp::Ordering::Less => lo = mid + 1,
            std::cmp::Ordering::Greater => hi = mid,
            std::cmp::Ordering::Equal => {
                let (from, len) = (word(at + 4), word(at + 8));
                return if len == 0 {
                    Err(from as u32)
                } else {
                    FILE.get(from..from + len).ok_or(WATER)
                };
            }
        }
    }
    Err(WATER)
}

/// The tiles and pictures looked at last, let go as the page closes.
#[derive(Default)]
struct Kept {
    tiles: HashMap<u32, (Arc<Tile>, u64)>,
    photos: Vec<(usize, Arc<paint::Icon>)>,
    /// Photos as last scaled, by which and their size.
    scaled: Vec<((usize, u32, u32), Arc<Vec<u32>>)>,
    icons: HashMap<usize, Arc<paint::Icon>>,
    haunts: HashMap<usize, String>,
    pins: HashMap<PinKey, Arc<Pin>>,
    turn: u64,
}

static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
/// As many tiles as this stay (256 KB each).
const TILES: usize = 110;

fn with_kept<T>(f: impl FnOnce(&mut Kept) -> T) -> T {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    f(kept.get_or_insert_default())
}

/// Lets go of all that was kept.
pub(crate) fn let_go() {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

fn read_tile(z: u32, x: usize, y: usize) -> Tile {
    let flat = |flat| Tile {
        px: Vec::new(),
        flat,
    };
    match tile_file(z, x, y) {
        Err(colour) => flat(colour),
        Ok(jpeg) => match paint::read_picture(jpeg) {
            Some(p) if (p.w as usize, p.h as usize) == (SIDE, SIDE) => Tile {
                px: pixels(&p.bgra),
                flat: WATER,
            },
            _ => flat(WATER),
        },
    }
}

fn pixels(bgra: &[u8]) -> Vec<u32> {
    bgra.as_chunks::<4>()
        .0
        .iter()
        .map(|p| u32::from_le_bytes(*p) & 0x00ff_ffff)
        .collect()
}

/// The tiles from `x0` on, `nx` across, and `ny` down from `y0`, row by row.
fn tiles(z: u32, (x0, y0): (i32, i32), (nx, ny): (usize, usize)) -> Vec<Option<Arc<Tile>>> {
    let across = 4i32 << z;
    let wanted: Vec<Option<(u32, usize, usize)>> = (0..ny * nx)
        .map(|i| {
            let (x, y) = (x0 + (i % nx) as i32, y0 + (i / nx) as i32);
            ((0..across).contains(&x) && (0..across).contains(&y)).then_some((
                z << 16 | (y as u32) << 8 | x as u32,
                x as usize,
                y as usize,
            ))
        })
        .collect();
    let missing: Vec<(u32, usize, usize)> = with_kept(|k| {
        k.turn += 1;
        let turn = k.turn;
        wanted
            .iter()
            .flatten()
            .filter(|w| match k.tiles.get_mut(&w.0) {
                Some(t) => {
                    t.1 = turn;
                    false
                }
                None => true,
            })
            .copied()
            .collect()
    });
    // A few at a time side by side: a new part of the map at once.
    let read: Vec<(u32, Tile)> = if missing.len() < 3 {
        missing
            .iter()
            .map(|&(key, x, y)| (key, read_tile(z, x, y)))
            .collect()
    } else {
        std::thread::scope(|s| {
            let hands: Vec<_> = missing
                .chunks(missing.len().div_ceil(4))
                .map(|part| {
                    s.spawn(move || {
                        part.iter()
                            .map(|&(key, x, y)| (key, read_tile(z, x, y)))
                            .collect::<Vec<_>>()
                    })
                })
                .collect();
            hands
                .into_iter()
                .flat_map(|h| h.join().unwrap_or_default())
                .collect()
        })
    };
    with_kept(|k| {
        let turn = k.turn;
        for (key, tile) in read {
            k.tiles.insert(key, (Arc::new(tile), turn));
        }
        if k.tiles.len() > TILES {
            let mut ages: Vec<u64> = k.tiles.values().map(|t| t.1).collect();
            ages.sort_unstable();
            let old = ages[ages.len() - TILES];
            k.tiles.retain(|_, t| t.1 >= old || t.1 == turn);
        }
        wanted
            .iter()
            .map(|w| w.and_then(|w| k.tiles.get(&w.0).map(|t| t.0.clone())))
            .collect()
    })
}

/// `a` and `b` mixed, `t` of 256 of `b`.
#[inline(always)]
fn lerp(a: u32, b: u32, t: u32) -> u32 {
    let s = 256 - t;
    let rb = ((a & 0x00ff_00ff) * s + (b & 0x00ff_00ff) * t) >> 8;
    let g = ((a & 0x0000_ff00) * s + (b & 0x0000_ff00) * t) >> 8;
    rb & 0x00ff_00ff | g & 0x0000_ff00
}

/// Where the map's pixels are in the world: its size in pixels, the view,
/// and metres a pixel.
#[derive(Clone, Copy)]
struct Look {
    w: f32,
    h: f32,
    view: View,
    mpp: f32,
}

impl Look {
    /// Where a place of the world is on the picture.
    fn at(&self, x: f32, y: f32) -> (f32, f32) {
        (
            (x - self.view.x) / self.mpp + self.w / 2.0,
            (self.view.y - y) / self.mpp + self.h / 2.0,
        )
    }
}

/// The ground on all of `px`, `w` wide.
fn ground(px: &mut [u32], w: usize, look: &Look) {
    let h = px.len() / w;
    let z = (0..=LEVELS)
        .find(|&z| metres(z) <= look.mpp * 1.42)
        .unwrap_or(LEVELS);
    let step = look.mpp / metres(z);
    // The first pixel's middle, in the level's pixels.
    let of = |middle: f32, n: f32| middle / metres(z) - n / 2.0 * step + step / 2.0 - 0.5;
    let u0 = of(look.view.x + EDGE, look.w);
    let v0 = of(EDGE - look.view.y, look.h);
    let first = |v: f32| (v.floor() as i32).div_euclid(SIDE as i32);
    let (x0, y0) = (first(u0), first(v0));
    let nx = (first(u0 + step * w as f32 + 1.0) - x0 + 1) as usize;
    let ny = (first(v0 + step * h as f32 + 1.0) - y0 + 1) as usize;
    let tiles = tiles(z, (x0, y0), (nx, ny));
    let (left, top) = (x0 * SIDE as i32, y0 * SIDE as i32);
    // A row of the level's pixels, over all the tiles across.
    let line = |v: usize, out: &mut Vec<u32>| {
        out.clear();
        let row = (v / SIDE).min(ny - 1);
        for tile in &tiles[row * nx..(row + 1) * nx] {
            match tile {
                Some(t) if !t.px.is_empty() => {
                    out.extend_from_slice(&t.px[v % SIDE * SIDE..][..SIDE]);
                }
                t => {
                    let flat = t.as_ref().map_or(WATER, |t| t.flat);
                    out.extend(std::iter::repeat_n(flat, SIDE));
                }
            }
        }
    };
    // Each of the picture's columns: which pixel, and how much of the next.
    let columns: Vec<(u32, u32)> = (0..w)
        .map(|x| {
            let u = (u0 + step * x as f32 - left as f32).max(0.0);
            (u as u32, (u.fract() * 256.0) as u32)
        })
        .collect();
    let band = h.div_ceil(4).max(1);
    std::thread::scope(|s| {
        for (n, part) in px.chunks_mut(band * w).enumerate() {
            let (line, columns) = (&line, &columns);
            s.spawn(move || {
                let (mut a, mut b, mut both) = (Vec::new(), Vec::new(), Vec::new());
                let mut have = None;
                for (i, row) in part.chunks_exact_mut(w).enumerate() {
                    let v = (v0 + step * (n * band + i) as f32 - top as f32).max(0.0);
                    let (at, t) = (v as usize, (v.fract() * 256.0) as u32);
                    if have != Some(at) {
                        if have.is_some_and(|h| h + 1 == at) {
                            std::mem::swap(&mut a, &mut b);
                        } else {
                            line(at, &mut a);
                        }
                        line(at + 1, &mut b);
                        have = Some(at);
                    }
                    both.clear();
                    both.extend(a.iter().zip(&b).map(|(&a, &b)| lerp(a, b, t)));
                    for (out, &(u, t)) in row.iter_mut().zip(columns) {
                        let u = u as usize;
                        *out = lerp(both[u], both[(u + 1).min(both.len() - 1)], t);
                    }
                }
            });
        }
    });
}

/// From the fewest to the most: blue, cyan, green, yellow, red.
fn hot(t: f32) -> Rgb {
    const RAMP: [(f32, Rgb); 5] = [
        (0.0, [0x2c, 0x3c, 0xf0]),
        (0.28, [0x10, 0xb8, 0xe8]),
        (0.5, [0x38, 0xd8, 0x48]),
        (0.72, [0xf8, 0xe0, 0x20]),
        (1.0, [0xf0, 0x28, 0x18]),
    ];
    let i = (1..RAMP.len() - 1)
        .find(|&i| t <= RAMP[i].0)
        .unwrap_or(RAMP.len() - 1);
    let (a, b) = (RAMP[i - 1], RAMP[i]);
    mix(a.1, b.1, ((t - a.0) / (b.0 - a.0)).clamp(0.0, 1.0))
}

/// The heat over the ground: soft where few are, red where most are.
fn heat(px: &mut [u32], w: usize, cells: &[(u16, u16, u8)], look: &Look, k: f32) {
    if cells.is_empty() {
        return;
    }
    let h = px.len() / w;
    // A quarter of the picture each way is fine enough for what is soft.
    const Q: usize = 4;
    let (qw, qh) = (w.div_ceil(Q) + 1, h.div_ceil(Q) + 1);
    let mut sum = vec![0f32; qw * qh];
    // A spot is at least so wide on the page, and a cell in the world.
    let r = (16.0 * k).max(46.0 / look.mpp) / Q as f32;
    let reach = r.ceil() as i32;
    for &(x, y, n) in cells {
        let (x, y) = look.at(
            (f32::from(x) + 0.5) * 32.0 - EDGE,
            EDGE - (f32::from(y) + 0.5) * 32.0,
        );
        let (cx, cy) = (x / Q as f32, y / Q as f32);
        if cx < -r || cy < -r || cx > qw as f32 + r || cy > qh as f32 + r {
            continue;
        }
        let much = f32::from(n).sqrt();
        for qy in (cy as i32 - reach).max(0)..=(cy as i32 + reach).min(qh as i32 - 1) {
            for qx in (cx as i32 - reach).max(0)..=(cx as i32 + reach).min(qw as i32 - 1) {
                let d = ((qx as f32 - cx).powi(2) + (qy as f32 - cy).powi(2)) / (r * r);
                if d < 1.0 {
                    sum[qy as usize * qw + qx as usize] += much * (1.0 - d).powi(2);
                }
            }
        }
    }
    let most = sum.iter().copied().fold(0f32, f32::max).max(1.2);
    // (The most of one spot would leave all the others blue.)
    let full = most.powf(0.8).max(1.0);
    for y in 0..h {
        let (qy, fy) = (y / Q, (y % Q) as f32 / Q as f32);
        let rows = (&sum[qy * qw..][..qw], &sum[(qy + 1) * qw..][..qw]);
        for x in 0..w {
            let (qx, fx) = (x / Q, (x % Q) as f32 / Q as f32);
            let up = rows.0[qx] + (rows.0[qx + 1] - rows.0[qx]) * fx;
            let down = rows.1[qx] + (rows.1[qx + 1] - rows.1[qx]) * fx;
            let t = ((up + (down - up) * fy) / full).min(1.0).sqrt();
            if t > 0.06 {
                let [r, g, b] = hot(t);
                let hot = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
                let a = (t * 1.5).min(0.78) * 256.0;
                let at = &mut px[y * w + x];
                *at = lerp(*at, hot, a as u32);
            }
        }
    }
}

/// A layer's sign, `r` from its middle to its edge; faint when `grey`.
pub(crate) fn sign(c: &mut Canvas, (cx, cy): (f32, f32), r: f32, icon: usize, grey: bool) {
    let known = with_kept(|k| k.icons.get(&icon).cloned());
    let Some(picture) = known.or_else(|| {
        let read = Arc::new(paint::read_picture(blob(Blob::Icon(icon)))?);
        with_kept(|k| k.icons.insert(icon, read.clone()));
        Some(read)
    }) else {
        return;
    };
    // (Its picture has some room around the sign.)
    let side = (r * 2.0 * 96.0 / 84.0).round();
    let (x, y) = ((cx - side / 2.0).round(), (cy - side / 2.0).round());
    c.icon(x, y, side, 0.0, &picture, grey);
}

// ------------------------------------------------------------ the map

/// The size of the card about the chosen place, in units.
const CARD: f32 = 132.0;

/// Where the mouse finds the card's parts, in units from the map's corner:
/// the card, its photo, its button, its photo's words, the arrow's words, its
/// code kept back.
static SPOTS: Mutex<[Option<Rect>; 6]> = Mutex::new([None; 6]);

/// The large photo's arrows, back and on, while it has them.
static ARROWS: Mutex<Option<[Rect; 2]>> = Mutex::new(None);

/// What is at `(x, y)` units from the map's corner, over the map itself.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Map,
    Card,
    Photo,
    Button,
    /// The arrow over the game to the place.
    Guide,
    /// The code kept back.
    Code,
    /// The large photo's arrows.
    Prev,
    Next,
}

pub(crate) fn spot(x: f32, y: f32) -> Spot {
    let spots = *SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let over = |(x0, y0, x1, y1): Rect| (x0..x1).contains(&x) && (y0..y1).contains(&y);
    let on = |i: usize| spots[i].is_some_and(over);
    let arrows = *ARROWS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some([prev, next]) = arrows {
        if over(prev) {
            return Spot::Prev;
        }
        if over(next) {
            return Spot::Next;
        }
    }
    if on(2) {
        Spot::Button
    } else if on(5) {
        Spot::Code
    } else if on(4) {
        Spot::Guide
    } else if on(1) || on(3) {
        Spot::Photo
    } else if on(0) {
        Spot::Card
    } else {
        Spot::Map
    }
}

/// The map on its part of the page: its picture, to be put at `rect`.
pub(crate) fn picture(d: &BoardData, s: &Scene, rect: Rect, k: f32) -> Option<Canvas> {
    let (w, h) = (
        ((rect.2 - rect.0) * k).round(),
        ((rect.3 - rect.1) * k).round(),
    );
    let mut c = Canvas::new(w as u32, h as u32)?;
    let accent = accent_of(&d.config);
    let look = Look {
        w,
        h,
        view: s.view,
        mpp: s.view.m / k,
    };
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = [None; 6];
    *ARROWS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let lang = d.config.lang;
    let photo = s.large.and_then(|i| match (s.chosen, s.met) {
        (Some(place), _) => {
            let photos = map::photos_of(place);
            let name = map::place_name(lang, place);
            Some((name, *photos.get(i)?, i + 1, photos.len()))
        }
        (None, Some(met)) => {
            let of = &map::data().species[met];
            Some((
                map::heat_name(lang, of.key).to_owned(),
                shown(of.photo)?,
                1,
                1,
            ))
        }
        _ => None,
    });
    if let Some(weapon) = s.weapon {
        arm(&mut c, d, weapon, k);
    } else if let Some((name, photo, i, n)) = photo {
        large(&mut c, d, name, photo, (i, n), k);
    } else {
        ground(c.words(), w as usize, &look);
        heat(c.words(), w as usize, &s.lists.heat, &look, k);
        pins(&mut c, d, s, &look, k);
        if let Some(me) = &s.me {
            player(&mut c, me, &look, k);
        }
        if s.focus && d.device != super::Device::Keys && s.chosen.is_none() {
            // What the stick points at.
            let (x, y, t) = ((w / 2.0).round(), (h / 2.0).round(), 2.0 * k);
            for (t, rgb) in [(t + 2.0 * k, DARK), (t, [0xff; 3])] {
                c.line((x - 11.0 * k, y), (x - 4.0 * k, y), t, rgb);
                c.line((x + 4.0 * k, y), (x + 11.0 * k, y), t, rgb);
                c.line((x, y - 11.0 * k), (x, y - 4.0 * k), t, rgb);
                c.line((x, y + 4.0 * k), (x, y + 11.0 * k), t, rgb);
            }
        }
        if let Some(place) = s.chosen {
            about(&mut c, d, s, place, k);
        } else if let Some(Item::Map(Row::Species { species, .. })) = d.items.get(d.selected) {
            met(&mut c, d, *species, k);
        }
    }
    let line = s.focus.then_some((accent, 3.0 * k));
    c.round_off(ROUND * k, pal().page, line);
    Some(c)
}

/// Text to be read on anything: dark around.
fn outlined(c: &mut Canvas, (x, y): (f32, f32), text: &str, f: paint::Font, rgb: Rgb, k: f32) {
    let o = (1.1 * k).max(1.0);
    for (dx, dy) in [
        (-o, 0.0),
        (o, 0.0),
        (0.0, -o),
        (0.0, o),
        (-o, -o),
        (o, o),
        (-o, o),
        (o, -o),
    ] {
        c.text(x + dx, y + dy, text, f, [0x16, 0x1c, 0x22]);
    }
    c.text(x, y, text, f, rgb);
}

/// The names of the districts, the larger ones first; none over another.
fn districts(c: &mut Canvas, look: &Look, k: f32) {
    let m = look.view.m;
    let mut taken: Vec<Rect> = Vec::new();
    for d in &map::data().districts {
        let shows = match d.z {
            0 => m > 7.0,
            1 => m <= 24.0 && m > 2.5,
            2 => m <= 15.0,
            3 => m <= 10.0,
            4 => m <= 6.0,
            _ => m <= 3.5,
        };
        if !shows {
            continue;
        }
        let (size, weight) = match d.z {
            0 => (19.0, 700),
            1 => (17.0, 700),
            2 | 3 => (15.0, 600),
            _ => (14.0, 600),
        };
        let (x, y) = look.at(d.x, d.y);
        if x < -200.0 || y < -50.0 || x > look.w + 200.0 || y > look.h + 50.0 {
            continue;
        }
        let f = paint::font(size * k, weight);
        let w = c.width(d.title, f);
        let r = (x - w / 2.0, y - size * 0.8 * k, x + w / 2.0, y + size * k);
        let over = |a: &Rect| a.0 < r.2 + 6.0 * k && r.0 < a.2 + 6.0 * k && a.1 < r.3 && r.1 < a.3;
        if taken.iter().any(over) {
            continue;
        }
        taken.push(r);
        outlined(c, (r.0, r.1), d.title, f, [0xff; 3], k);
    }
}

/// A pin as it looks, kept for all of its kind: `side` across, its middle in
/// the picture's; each pixel's colour as far as it covers, and how much of
/// what is under it stays (of 256).
struct Pin {
    side: usize,
    px: Vec<(u32, u32)>,
}

/// What a pin looks like.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Looks {
    /// Its icon, and whether it is done or (not done) robbed.
    Sign(usize, bool, bool),
    /// How many a pin stands for, beside it.
    Count(u32),
}

/// What tells a pin's look from another's: also its size (to a part of a
/// pixel) and the accent.
type PinKey = (Looks, u32, Rgb);

/// A pin's count has this many at most.
const MOST: u32 = 100;

fn pin(looks: Looks, r: f32, k: f32, accent: Rgb) -> Option<Arc<Pin>> {
    let key = (looks, r.to_bits(), accent);
    if let Some(p) = with_kept(|kept| kept.pins.get(&key).cloned()) {
        return Some(p);
    }
    let q = (r * 0.5).max(3.5 * k);
    let reach = match looks {
        Looks::Sign(_, true, _) | Looks::Sign(_, _, true) => r * 0.72 + q + 3.0 * k,
        Looks::Sign(..) => r + 4.0 * k,
        Looks::Count(_) => r * 2.0,
    };
    let side = reach.ceil() as usize * 2 + 1;
    // On black and on white: what differs is what shows through.
    let on = |under: Rgb| {
        let mut c = Canvas::new(side as u32, side as u32)?;
        c.fill(under);
        let (x, y) = (side as f32 / 2.0, side as f32 / 2.0);
        let (icon, done, robbed) = match looks {
            Looks::Sign(icon, done, robbed) => (icon, done, robbed),
            Looks::Count(n) => {
                let text = if n < MOST {
                    n.to_string()
                } else {
                    "99+".into()
                };
                let f = paint::font(12.0 * k, 700);
                let wide = (c.width(&text, f) / 2.0 + 4.5 * k).max(r);
                let high = r;
                let e = 1.2 * k;
                let (l, t, r, b) = (x - wide, y - high, x + wide, y + high);
                c.rounded(l - e, t - e, r + e, b + e, high + e, DARK);
                c.rounded(l, t, r, b, high, [0xff; 3]);
                let left = x - c.width(&text, f) / 2.0;
                c.text(left, super::small_top(y, f), &text, f, DARK);
                return Some(c.words().to_vec());
            }
        };
        sign(&mut c, (x, y), r, icon, done);
        if done {
            // A tick at its corner.
            let (x, y) = (x + r * 0.72, y - r * 0.72);
            c.disc(x, y, q + 1.2 * k, DARK);
            c.disc(x, y, q, accent);
            let t = (q * 0.3).max(1.0);
            let low = (x - q * 0.1, y + q * 0.38);
            c.line((x - q * 0.45, y), low, t, DARK);
            c.line(low, (x + q * 0.48, y - q * 0.35), t, DARK);
        } else if robbed {
            // A yellow mark there: robbed, not all of it yet.
            let (x, y) = (x + r * 0.72, y - r * 0.72);
            c.disc(x, y, q + 1.2 * k, DARK);
            c.disc(x, y, q, ROBBED);
            let t = (q * 0.3).max(1.0);
            c.line((x - q * 0.45, y), (x + q * 0.45, y), t, DARK);
        }
        Some(c.words().to_vec())
    };
    let (black, white) = (on([0; 3])?, on([0xff; 3])?);
    let px = black
        .iter()
        .zip(&white)
        .map(|(&b, &w)| {
            // (The least of the three: the two never add up to over 255.)
            let of = |by: u32| (w >> by & 0xff).saturating_sub(b >> by & 0xff);
            let through = of(0).min(of(8)).min(of(16));
            (b & 0x00ff_ffff, through + (through >> 7))
        })
        .collect();
    let made = Arc::new(Pin { side, px });
    with_kept(|kept| {
        // (While it is brought nearer the size changes all the time.)
        if kept.pins.len() > 400 {
            kept.pins.clear();
        }
        kept.pins.insert(key, made.clone());
    });
    Some(made)
}

/// A kept picture put on `px` (`w` by `h`), its middle at `(x, y)`.
fn put(px: &mut [u32], (w, h): (i32, i32), (x, y): (f32, f32), pin: &Pin) {
    let side = pin.side as i32;
    let (x0, y0) = (x.floor() as i32 - side / 2, y.floor() as i32 - side / 2);
    let (from, to) = ((-x0).clamp(0, side), (w - x0).clamp(0, side));
    if from >= to {
        return;
    }
    for row in (-y0).max(0)..side.min(h - y0) {
        let line = &pin.px[(row * side + from) as usize..(row * side + to) as usize];
        let at = ((y0 + row) * w + x0 + from) as usize;
        for (under, &(over, through)) in px[at..].iter_mut().zip(line) {
            if through == 256 {
                continue;
            }
            let rb = (((*under & 0x00ff_00ff) * through) >> 8) & 0x00ff_00ff;
            let g = (((*under & 0x0000_ff00) * through) >> 8) & 0x0000_ff00;
            *under = over + (rb | g);
        }
    }
}

/// The pins: those done under the others, the chosen one over all.
fn pins(c: &mut Canvas, d: &BoardData, s: &Scene, look: &Look, k: f32) {
    let data = map::data();
    // (In quarters of a pixel, for the kept ones to serve again.)
    let size = |r: f32| (r * k * 4.0).round() / 4.0;
    let r = size(map::pin_radius(look.view.m));
    let accent = accent_of(&d.config);
    let area = (look.w as i32, look.h as i32);
    let looks = |place: usize, done: bool| {
        let p = &data.places[place];
        Looks::Sign(p.icon, done, !done && s.lists.robbed.contains(&place))
    };
    // The southern ones over the northern, as things standing on the map.
    let out = r * 2.0 + 8.0 * k;
    let mut shown: Vec<(map::Bunch, (f32, f32))> = map::bunches(&s.lists, look.view.m)
        .into_iter()
        .map(|g| {
            let p = &data.places[g.place];
            (g, look.at(p.x, p.y))
        })
        .filter(|(_, (x, y))| (-out..look.w + out).contains(x) && (-out..look.h + out).contains(y))
        .collect();
    shown.sort_by(|(a, p), (b, q)| b.done.cmp(&a.done).then(p.1.total_cmp(&q.1)));
    // (Asked for once each: there are hundreds of pins of a few looks.)
    let mut had: HashMap<Looks, Option<Arc<Pin>>> = HashMap::new();
    let px = c.words();
    for &(g, (x, y)) in &shown {
        let own = looks(g.place, g.done);
        if Some(g.place) != s.chosen
            && let Some(p) = had.entry(own).or_insert_with(|| pin(own, r, k, accent))
        {
            put(px, area, (x, y), p);
        }
        if g.count > 1 {
            let n = Looks::Count(g.count.min(MOST));
            if let Some(p) = had.entry(n).or_insert_with(|| pin(n, 8.5 * k, k, accent)) {
                put(px, area, (x + r * 0.8, y + r * 0.8), p);
            }
        }
    }
    // The names over the pins, and the chosen one over all.
    districts(c, look, k);
    if let Some(place) = s.chosen {
        let p = &data.places[place];
        let (x, y) = look.at(p.x, p.y);
        let (x, y) = (x.floor() + 0.5, y.floor() + 0.5);
        let r = size(map::pin_radius(look.view.m) + 4.0);
        c.disc(x, y, r * 1.28 + 1.8 * k, DARK);
        c.disc(x, y, r * 1.28, accent);
        if let Some(p) = pin(looks(place, s.had.done()), r, k, accent) {
            put(c.words(), area, (x, y), &p);
        }
    }
}

/// The player: an arrow the way they look; past the map's edge, at the
/// edge and pointing to them.
fn player(c: &mut Canvas, me: &super::Here, look: &Look, k: f32) {
    const BLUE: Rgb = [0x1e, 0x88, 0xff];
    let (px, py) = look.at(me.x, me.y);
    let edge = 24.0 * k;
    let x = px.clamp(edge, (look.w - edge).max(edge));
    let y = py.clamp(edge, (look.h - edge).max(edge));
    let gone = (px - x).hypot(py - y) > 1.0;
    // Right and down on the picture.
    let (dx, dy) = if gone {
        let far = (px - x).hypot(py - y);
        ((px - x) / far, (py - y) / far)
    } else {
        (me.ahead.0, -me.ahead.1)
    };
    let r = if gone { 13.0 } else { 16.0 } * k;
    c.disc(x, y, r + 4.0 * k, DARK);
    c.disc(x, y, r + 2.0 * k, [0xff; 3]);
    c.disc(x, y, r, BLUE);
    // The arrow: its tip, its two ends and the notch between them.
    let to = |along: f32, aside: f32| {
        (
            x + (dx * along - dy * aside) * r,
            y + (dy * along + dx * aside) * r,
        )
    };
    let corners = [
        to(0.68, 0.0),
        to(-0.52, 0.5),
        to(-0.22, 0.0),
        to(-0.52, -0.5),
    ];
    let side = |(ax, ay): (f32, f32), (bx, by): (f32, f32), px: f32, py: f32| {
        let (ex, ey) = (bx - ax, by - ay);
        ((px - ax) * ey - (py - ay) * ex) / ex.hypot(ey).max(1e-3)
    };
    let [tip, right, notch, left] = corners;
    c.shape((x - r, y - r, x + r, y + r), [0xff; 3], |px, py| {
        // Two triangles that meet along the middle.
        let one = side(tip, right, px, py)
            .max(side(right, notch, px, py))
            .max(side(notch, tip, px, py));
        let two = side(tip, notch, px, py)
            .max(side(notch, left, px, py))
            .max(side(left, tip, px, py));
        one.min(two)
    });
}

/// A photo of the map's, as it is.
fn photo(i: usize) -> Option<Arc<paint::Icon>> {
    if let Some(p) = with_kept(|k| {
        k.photos
            .iter()
            .find(|(at, _)| *at == i)
            .map(|p| p.1.clone())
    }) {
        return Some(p);
    }
    let read = Arc::new(paint::read_picture(blob(Blob::Photo(i)))?);
    with_kept(|k| {
        if k.photos.len() >= 4 {
            k.photos.remove(0);
        }
        k.photos.push((i, read.clone()));
    });
    Some(read)
}

/// Photo `i` on `(x0, y0, x1, y1)` of the picture, its corners rounded.
fn put_photo(c: &mut Canvas, i: usize, (x0, y0, x1, y1): Rect, r: f32) -> Option<()> {
    let (w, h) = ((x1 - x0).round() as u32, (y1 - y0).round() as u32);
    let key = (i, w, h);
    let known = with_kept(|k| {
        k.scaled
            .iter()
            .find(|(at, _)| *at == key)
            .map(|p| p.1.clone())
    });
    let scaled = match known {
        Some(p) => p,
        None => {
            let p = Arc::new(photo(i)?.resized(w, h));
            with_kept(|k| {
                if k.scaled.len() >= 4 {
                    k.scaled.remove(0);
                }
                k.scaled.push((key, p.clone()));
            });
            p
        }
    };
    c.lay(x0, y0, (w, h), &scaled, r);
    Some(())
}

/// `text` in lines no wider than `room`, at most `most` of them.
pub(crate) fn wrapped(
    c: &mut Canvas,
    text: &str,
    f: paint::Font,
    room: f32,
    most: usize,
) -> Vec<String> {
    let mut out: Vec<String> = vec![String::new()];
    // (Chinese and Japanese have no spaces: they break after any of their
    // signs. A word wider than the room breaks anywhere.)
    let mut parts: Vec<&str> = Vec::new();
    let mut from = 0;
    for (i, ch) in text.char_indices() {
        let end = i + ch.len_utf8();
        let next = text[end..].chars().next();
        let before_next = next.is_some_and(|c| breaks_after(c) && !closes(c));
        if !opens(ch) && (ch == ' ' || breaks_after(ch) || before_next) && !next.is_some_and(closes)
        {
            parts.push(&text[from..end]);
            from = end;
        }
    }
    if from < text.len() {
        parts.push(&text[from..]);
    }
    let parts: Vec<&str> = parts
        .into_iter()
        .flat_map(|word| {
            let wide = c.width(word.trim_end(), f) > room;
            let each: Vec<&str> = if wide {
                word.char_indices()
                    .map(|(i, ch)| &word[i..i + ch.len_utf8()])
                    .collect()
            } else {
                vec![word]
            };
            each
        })
        .collect();
    for part in parts {
        let last = out.last().map_or("", |l| l.as_str());
        let longer = format!("{last}{part}");
        // (A closing sign of Chinese or Japanese hangs past the line's end.)
        let body = longer.trim_end().trim_end_matches(closes);
        if last.is_empty() || c.width(body, f) <= room {
            *out.last_mut().unwrap_or(&mut String::new()) = longer;
        } else if out.len() == most {
            let more = out.pop().unwrap_or_default();
            out.push(c.fitted(&format!("{}…", more.trim_end()), f, room));
            return out;
        } else {
            out.push(part.to_owned());
        }
    }
    out
}

/// A sign of Chinese or Japanese (not Korean, which breaks at spaces): a
/// line may end after it.
fn breaks_after(ch: char) -> bool {
    matches!(ch, '\u{2e80}'..='\u{30ff}' | '\u{3400}'..='\u{4dbf}' | '\u{4e00}'..='\u{9fff}' | '\u{f900}'..='\u{faff}' | '\u{ff00}'..='\u{ffef}')
}

/// Signs no line may begin with: full stops, commas and closing brackets.
fn closes(ch: char) -> bool {
    "、。，．・：；？！）」』】〉》〕ー々ゝゞぁぃぅぇぉっゃゅょァィゥェォッャュョ".contains(ch)
}

/// Signs no line may end with: opening brackets.
fn opens(ch: char) -> bool {
    "（「『【〈《〔".contains(ch)
}

/// What a place is and where: "Flamingos · Key Lento".
fn of_what(d: &BoardData, place: usize) -> String {
    let lang = d.config.lang;
    let p = &map::data().places[place];
    let name = map::place_name(lang, place);
    let layer = map::layer_name(lang, &map::data().layers[p.layer]);
    [map::sub_name(lang, p), layer]
        .into_iter()
        .find(|n| !n.is_empty() && !name.starts_with(n))
        .into_iter()
        .chain([map::district(p.x, p.y)])
        .collect::<Vec<_>>()
        .join("  ·  ")
}

/// The card about an animal or a vehicle, over the map's bottom.
fn met(c: &mut Canvas, d: &BoardData, species: usize, k: f32) {
    let lang = d.config.lang;
    let data = map::data();
    let of = &data.species[species];
    let accent = accent_of(&d.config);
    let (w, h) = (c.w as f32, c.h as f32);
    let m = 10.0 * k;
    let tall = if shown(of.photo).is_some() {
        CARD
    } else {
        92.0
    } * k;
    let top = h - m - tall;
    card_under(c, (m, top, w - m, h - m), k);
    let mut left = m + 18.0 * k;
    if let Some(i) = shown(of.photo) {
        let (x, y) = (m + 8.0 * k, top + 8.0 * k);
        let tall = (CARD - 16.0) * k;
        let r = (x, y, x + tall * 16.0 / 9.0, y + tall);
        if put_photo(c, i, r, 6.0 * k).is_some() {
            left = r.2 + 16.0 * k;
        }
    }
    let photo = shown(of.photo).map(|_| {
        let x0 = m + 8.0 * k;
        (
            x0 / k,
            (top + 8.0 * k) / k,
            (left - 16.0 * k) / k,
            (h - m - 8.0 * k) / k,
        )
    });
    let photo = photo.filter(|_| d.filter == super::Filter::Checklist);
    let mut spots = [
        Some((m / k, top / k, (w - m) / k, (h - m) / k)),
        photo,
        None,
        None,
        None,
        None,
    ];
    let mut room = w - m - 16.0 * k - left;
    if photo.is_some() {
        // It can be looked at large.
        let right = w - m - 16.0 * k;
        let y = top + 24.0 * k;
        let word = checklist::word(lang, "@enlarge");
        let end = photo_prompt(c, d, (right, y), k, word, d.photo);
        let unit = |v: f32| v / k;
        spots[3] = Some((
            unit(end),
            unit(y - 14.0 * k),
            unit(w - m),
            unit(y + 14.0 * k),
        ));
        room = end - 14.0 * k - left;
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    let f = paint::font(19.0 * k, 600);
    let name = c.fitted(map::heat_name(lang, of.key), f, room);
    c.text(left, small_top(top + 24.0 * k, f), &name, f, pal().white);
    let f = paint::font(14.5 * k, 400);
    let kind = data.kinds.iter().find(|k| k.species.contains(&species));
    let kind = kind.map_or("", |k| map::heat_name(lang, k.key));
    let kind = c.fitted(kind, f, room);
    c.text(left, small_top(top + 47.0 * k, f), &kind, f, accent);
    let often = with_kept(|k| k.haunts.get(&species).cloned()).unwrap_or_else(|| {
        let word = checklist::word(lang, "@often");
        let often = format!("{word}: {}", map::haunts(species).join(", "));
        with_kept(|k| k.haunts.insert(species, often.clone()));
        often
    });
    let room = w - m - 16.0 * k - left;
    for (i, l) in wrapped(c, &often, f, room, 3).iter().enumerate() {
        let y = top + (70.0 + 19.0 * i as f32) * k;
        c.text(left, small_top(y, f), l.trim_end(), f, pal().muted);
    }
}

/// The picture of a weapon in the map's place, and what it is.
fn arm(c: &mut Canvas, d: &BoardData, weapon: usize, k: f32) {
    let lang = d.config.lang;
    let data = map::data();
    let of = &data.species[weapon];
    let (w, h) = (c.w as f32, c.h as f32);
    c.fill(pal().card);
    let m = 18.0 * k;
    let foot = 84.0 * k;
    if let Some(i) = shown(of.photo) {
        let wide = (w - 2.0 * m).min((h - foot - 2.0 * m) * 16.0 / 9.0);
        let tall = wide * 9.0 / 16.0;
        let x = ((w - wide) / 2.0).round();
        let y = ((h - foot - tall) / 2.0).round();
        let _ = put_photo(c, i, (x, y, x + wide, y + tall), 10.0 * k);
    }
    let f = paint::font(22.0 * k, 600);
    let name = c.fitted(map::heat_name(lang, of.key), f, w - 2.0 * m);
    c.text(m, small_top(h - foot + 14.0 * k, f), &name, f, pal().white);
    let f = paint::font(15.5 * k, 400);
    let kind = data.kinds.iter().find(|k| k.species.contains(&weapon));
    let kind = kind.map_or("", |k| map::heat_name(lang, k.key));
    let hint = map::met_hint(lang, of.key);
    let text = [kind, hint]
        .into_iter()
        .filter(|t| !t.is_empty())
        .collect::<Vec<_>>()
        .join("  ·  ");
    let text = c.fitted(&text, f, w - 2.0 * m);
    c.text(m, small_top(h - foot + 44.0 * k, f), &text, f, pal().muted);
}

/// An animal's, vehicle's or weapon's photo, if the pack is there to show it.
fn shown(photo: Option<usize>) -> Option<usize> {
    photo.filter(|_| super::pack::has_pack())
}

/// In the page's header, between `x0` and `x1`, without the map's pack:
/// where the pack goes, as the photos of places are in it.
pub(crate) fn no_pack(c: &mut Canvas, d: &BoardData, (x0, x1): (f32, f32), k: f32) {
    let (name, detail) = checklist::text(d.config.lang, "@map_pack");
    let (name_f, detail_f) = (paint::font(16.0 * k, 700), paint::font(13.0 * k, 400));
    let room = x1 - x0 - 28.0 * k;
    if room < 160.0 * k {
        return;
    }
    let name = c.fitted(name, name_f, room);
    let lines = wrapped(c, detail, detail_f, room, 3);
    // In the middle of the header, above its bar.
    let tall = 38.0 * k + lines.len() as f32 * 17.0 * k;
    let y0 = (58.0 * k - tall / 2.0).max(10.0 * k);
    let y1 = y0 + tall;
    let e = 1.5 * k;
    c.rounded(
        x0 - e,
        y0 - e,
        x1 + e,
        y1 + e,
        10.0 * k,
        super::accent_of(&d.config),
    );
    c.rounded(x0, y0, x1, y1, 9.0 * k, pal().card);
    c.text(
        x0 + 14.0 * k,
        small_top(y0 + 19.0 * k, name_f),
        &name,
        name_f,
        pal().white,
    );
    for (i, line) in lines.iter().enumerate() {
        let y = y0 + 39.0 * k + i as f32 * 17.0 * k;
        c.text(
            x0 + 14.0 * k,
            small_top(y, detail_f),
            line.trim_end(),
            detail_f,
            pal().muted,
        );
    }
}

/// A card's ground over the map.
fn card_under(c: &mut Canvas, (x0, y0, x1, y1): Rect, k: f32) {
    let e = 1.5 * k;
    c.rounded(x0 - e, y0 - e, x1 + e, y1 + e, 10.0 * k, DARK);
    c.rounded(x0, y0, x1, y1, 9.0 * k, pal().card);
}

/// What a place without a word of its own is there for: the mission that
/// starts at it, or what its layer is.
fn what_about(d: &BoardData, place: usize) -> &'static str {
    let lang = d.config.lang;
    let p = &map::data().places[place];
    if map::secret(place) {
        return "";
    }
    // (The card over the map says it of the step that is chosen.)
    let over = matches!(
        d.items.get(d.selected),
        Some(super::Item::Step(s)) if d.deep && s.step.about(lang).0 == checklist::about(lang, p.step).0
    );
    if over {
        return "";
    }
    let layer = &map::data().layers[p.layer];
    let of_layer = || checklist::about(lang, &format!("l.{}", layer.key)).0;
    // (Beside the checklist its line's own sentence is over the map.)
    let of_line = || match d.filter {
        super::Filter::Map if !layer.line.is_empty() => checklist::text(lang, layer.line).1,
        _ => "",
    };
    [checklist::about(lang, p.step).0, of_layer(), of_line()]
        .into_iter()
        .find(|t| !t.is_empty())
        .unwrap_or_default()
}

/// The card about the chosen place, over the map's bottom.
fn about(c: &mut Canvas, d: &BoardData, s: &Scene, place: usize, k: f32) {
    let lang = d.config.lang;
    let p = &map::data().places[place];
    let accent = accent_of(&d.config);
    let name = map::place_name(lang, place);
    let hint = match map::place_hint(lang, place) {
        "" => what_about(d, place),
        hint => hint,
    };
    let near = map::place_near(lang, place);
    let (w, h) = (c.w as f32, c.h as f32);
    let m = 10.0 * k;
    let photos = map::photos_of(place);
    let has_photo = !photos.is_empty();
    let name_f = paint::font(19.0 * k, 600);
    let small_f = paint::font(14.5 * k, 400);
    let left = if has_photo {
        m + 8.0 * k + (CARD - 16.0) * 16.0 / 9.0 * k + 16.0 * k
    } else {
        m + 18.0 * k
    };
    let right = w - m - 16.0 * k;
    // What is near it gives way to what is said about it.
    let most = if has_photo { 3 } else { 4 };
    let mut lines = Vec::new();
    if !hint.is_empty() {
        lines = wrapped(c, hint, small_f, right - left, most);
    }
    if !near.is_empty() && lines.len() < most {
        let room = most - lines.len();
        lines.extend(wrapped(c, &near, small_f, right - left, room.min(2)));
    }
    // The code was asked for: where it is found, and how far it is the one.
    let code = map::code_of(place);
    let mut bright = 0;
    // Several codes, one of which it is, have no room beside the name; nor
    // has what is said where every game has its own.
    let varies = code.is_some_and(|(c, _)| c.kind == CodeKind::Varies);
    let many = varies || code.is_some_and(|(c, _)| c.code.len() > 12);
    if let Some((code, true)) = code {
        let mut at: Vec<String> = Vec::new();
        if many {
            let word = checklist::word(lang, "@code");
            at.push(if varies {
                checklist::word(lang, "@code_varies").to_owned()
            } else {
                format!("{word}: {}", code.code.replace('/', " / "))
            });
            bright = wrapped(c, &at[0], small_f, right - left, 2).len();
        }
        if code.kind == CodeKind::First {
            at.push(checklist::word(lang, "@code_first").to_owned());
        }
        if !code.found_at(lang).is_empty() {
            at.push(code.found_at(lang).to_owned());
        }
        let at: Vec<String> = (at.iter())
            .flat_map(|l| wrapped(c, l, small_f, right - left, 2))
            .collect();
        lines.splice(0..0, at);
        lines.truncate(most);
    }
    // Guided to it: where the arrow is comes first.
    let guided = guide::to() == Some(place) && guide::can(place);
    if guided {
        let word = checklist::word(lang, "@guided");
        lines.insert(0, c.fitted(word, small_f, right - left));
        lines.truncate(most);
        bright += 1;
    }
    // Without a photo it is as tall as what it says.
    let tall = if has_photo {
        CARD * k
    } else {
        (70.0 + 19.0 * lines.len() as f32 + if lines.is_empty() { 0.0 } else { 8.0 }) * k
    };
    let top = h - m - tall;
    card_under(c, (m, top, w - m, h - m), k);
    let unit = |r: Rect| Some((r.0 / k, r.1 / k, r.2 / k, r.3 / k));
    let mut spots = [unit((m, top, w - m, h - m)), None, None, None, None, None];
    if has_photo {
        let (x, y) = (m + 8.0 * k, top + 8.0 * k);
        let tall = (CARD - 16.0) * k;
        let r = (x, y, x + tall * 16.0 / 9.0, y + tall);
        if put_photo(c, photos[0], r, 6.0 * k).is_some() {
            spots[1] = unit(r);
            if photos.len() > 1 {
                let many = format!("1/{}", photos.len());
                pill(
                    c,
                    r.2 - 5.0 * k,
                    r.1 + 15.0 * k,
                    k,
                    &many,
                    (DARK, [0xff; 3]),
                );
            }
        }
    }
    // Its tick, at the right of its name.
    let cy = top + 24.0 * k;
    let mut end = right;
    let box_w = 24.0 * k;
    let done = s.had.done();
    if s.tick.is_some() || done {
        had_box(c, (right - box_w, cy), box_w, k, s.had, accent);
        end = right - box_w - 8.0 * k;
        let word = if s.had == Had::Game || s.tick.is_none() {
            checklist::word(lang, "@done")
        } else if s.had == Had::Tried {
            checklist::word(
                lang,
                checklist::tried(map::data().layers[p.layer].key, false),
            )
        } else if done {
            checklist::word(lang, "@untick")
        } else {
            checklist::word(lang, "@tick")
        };
        let tw = c.width(word, small_f);
        c.text(end - tw, small_top(cy, small_f), word, small_f, pal().muted);
        end -= tw + 8.0 * k;
        if s.focus
            && s.tick.is_some()
            && let Some(g) = glyphs(d.device, &d.config).confirm.first()
        {
            let gw = pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false);
            end -= gw;
            pressed_glyph(c, g, end, cy, k * 0.9, false);
            end -= 10.0 * k;
        }
        spots[2] = unit((end, top, w - m, cy + 12.0 * k));
    }
    let mut room = end - left;
    if let Some((code, told)) = code
        && !(told && many)
    {
        // The code to its door or safe, once it is asked for.
        let f = paint::font(15.0 * k, 600);
        let word = checklist::word(lang, "@code");
        let text = if told {
            format!("{word}: {}", code.code)
        } else {
            checklist::word(lang, "@code_show").to_owned()
        };
        let text = c.fitted(&text, f, (room * 0.62).max(80.0 * k));
        let mut x = end - c.width(&text, f) - 18.0 * k;
        let (y0, y1) = (cy - 13.0 * k, cy + 13.0 * k);
        if told {
            c.rounded(x, y0, end, y1, 13.0 * k, accent);
            c.text(x + 9.0 * k, small_top(cy, f), &text, f, DARK);
        } else {
            let back = paint::mix(pal().card, accent, 0.28);
            c.rounded(x, y0, end, y1, 13.0 * k, back);
            c.text(x + 9.0 * k, small_top(cy, f), &text, f, pal().white);
            let button = end;
            let g = code_glyph(d.device);
            x -= pressed_glyph(c, &g, -1000.0, -1000.0, k * 0.9, false) + 8.0 * k;
            pressed_glyph(c, &g, x, cy, k * 0.9, false);
            spots[5] = unit((x, y0, button, y1));
        }
        room = x - 10.0 * k - left;
    }
    let name = c.fitted(&name, name_f, room);
    c.text(left, small_top(cy, name_f), &name, name_f, pal().white);
    let what = of_what(d, place);
    let y = top + 56.0 * k;
    let mut end = right;
    if spots[1].is_some() {
        // Under the tick: the photo can be looked at large.
        let word = checklist::word(lang, "@enlarge");
        end = photo_prompt(c, d, (right, y), k, word, s.focus || d.photo);
        // (The mouse has the photo and these words to press.)
        spots[3] = unit((end, y - 14.0 * k, w - m, y + 14.0 * k));
        end -= 14.0 * k;
    }
    if guide::can(place) {
        // The arrow over the game to it, or none.
        let word = checklist::word(lang, if guided { "@unguide" } else { "@guide" });
        if let Some(start) = guide_prompt(c, d, (end, y), k, word, guided, end - left - 60.0 * k) {
            spots[4] = unit((start, y - 14.0 * k, end, y + 14.0 * k));
            end = start - 14.0 * k;
        }
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    let what = c.fitted(&what, small_f, end - left);
    c.text(left, small_top(y, small_f), &what, small_f, accent);
    for (i, l) in lines.iter().enumerate() {
        let y = top + (79.0 + 19.0 * i as f32) * k;
        c.text(
            left,
            small_top(y, small_f),
            l.trim_end(),
            small_f,
            if i < bright { accent } else { pal().muted },
        );
    }
}

/// `word` with the button that does it (in the map) or a magnifier, ending
/// at `(right, cy)`; returns where it starts.
fn photo_prompt(
    c: &mut Canvas,
    d: &BoardData,
    (right, cy): (f32, f32),
    k: f32,
    word: &str,
    button: bool,
) -> f32 {
    let f = paint::font(14.5 * k, 600);
    let x = right - c.width(word, f);
    c.text(x, small_top(cy, f), word, f, pal().white);
    if button && let Some(g) = glyphs(d.device, &d.config).search.first() {
        let pressed = d.pressed == Some(super::Press::Search);
        let gw = pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false);
        let x = x - 8.0 * k - gw;
        pressed_glyph(c, g, x, cy, k * 0.9, pressed);
        x
    } else {
        super::magnifier(c, x - 17.0 * k, cy, 14.0 * k, pal().white);
        x - 26.0 * k
    }
}

/// The button that has the arrow over the game.
pub(super) fn guide_glyph(device: Device) -> Glyph {
    match device {
        Device::Keys => Glyph::Key("G".into()),
        Device::Xbox => Glyph::Shoulder("RS"),
        Device::PlayStation => Glyph::Shoulder("R3"),
    }
}

/// The button that tells a place's code: the gear's, as long as there is one
/// to tell.
fn code_glyph(device: Device) -> Glyph {
    match device {
        Device::Keys => Glyph::Key("C".into()),
        Device::Xbox => Glyph::Face('X', [0x3c, 0x8c, 0xf0]),
        Device::PlayStation => Glyph::Square,
    }
}

/// `word` with the arrow's button and a small arrow, ending at
/// `(right, cy)`, if it fits in `room` (else without the word, if that
/// fits); returns where it starts.
fn guide_prompt(
    c: &mut Canvas,
    d: &BoardData,
    (right, cy): (f32, f32),
    k: f32,
    word: &str,
    on: bool,
    room: f32,
) -> Option<f32> {
    let f = paint::font(14.5 * k, 600);
    let g = guide_glyph(d.device);
    let gw = pressed_glyph(c, &g, -1000.0, -1000.0, k * 0.9, false);
    let r = 8.0 * k;
    let mut tw = c.width(word, f) + 6.0 * k;
    if 2.0 * r + tw + 8.0 * k + gw > room {
        tw = 0.0;
    }
    if 2.0 * r + tw + 8.0 * k + gw > room {
        return None;
    }
    let x = right - tw;
    let rgb = if on {
        accent_of(&d.config)
    } else {
        pal().white
    };
    if tw > 0.0 {
        c.text(x + 6.0 * k, small_top(cy, f), word, f, rgb);
    }
    let cx = x - r;
    guide::pointer(c, (cx, cy), r, 0.6, -0.8, rgb);
    let x = cx - r - 8.0 * k - gw;
    pressed_glyph(c, &g, x, cy, k * 0.9, false);
    Some(x)
}

/// The photo of a place, an animal or a vehicle as large as the map: the
/// `i`th of `n`.
fn large(
    c: &mut Canvas,
    d: &BoardData,
    mut text: String,
    photo: usize,
    (i, n): (usize, usize),
    k: f32,
) {
    let (w, h) = (c.w as f32, c.h as f32);
    c.fill([0x08, 0x08, 0x0a]);
    let wide = w.min(h * 16.0 / 9.0);
    let tall = wide * 9.0 / 16.0;
    let (x, y) = (((w - wide) / 2.0).round(), ((h - tall) / 2.0).round());
    let _ = put_photo(c, photo, (x, y, x + wide, y + tall), 0.0);
    if n > 1 {
        let (r, cy) = (24.0 * k, y + tall / 2.0);
        let arrows = [(x + 12.0 * k + r, -1.0), (x + wide - 12.0 * k - r, 1.0)].map(|(cx, way)| {
            c.disc(cx, cy, r, DARK);
            let (tip, end) = (cx + way * 6.0 * k, cx - way * 4.0 * k);
            for dy in [-10.0 * k, 10.0 * k] {
                c.line((end, cy + dy), (tip, cy), 3.5 * k, [0xff; 3]);
            }
            // (A little more to hit than is drawn.)
            let m = r + 10.0 * k;
            ((cx - m) / k, (cy - m) / k, (cx + m) / k, (cy + m) / k)
        });
        *ARROWS.lock().unwrap_or_else(PoisonError::into_inner) = Some(arrows);
    }
    let lang = d.config.lang;
    let f = paint::font(18.0 * k, 600);
    if n > 1 {
        text = format!("{text}  ({i}/{n})");
    }
    let text = c.fitted(&text, f, w - 60.0 * k);
    let tw = c.width(&text, f);
    let cy = h - 30.0 * k;
    c.rounded(
        12.0 * k,
        cy - 18.0 * k,
        12.0 * k + tw + 28.0 * k,
        cy + 18.0 * k,
        18.0 * k,
        DARK,
    );
    c.text(26.0 * k, small_top(cy, f), &text, f, [0xff; 3]);
    let unit = (0.0, 0.0, w / k, h / k);
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) =
        [Some(unit), Some(unit), None, None, None, None];
    // What the button does next.
    let word = if i < n { "@next_photo" } else { "@shrink" };
    let word = checklist::word(lang, word);
    let pf = paint::font(14.5 * k, 600);
    let wide = c.width(word, pf) + 46.0 * k;
    let right = w - 12.0 * k;
    c.rounded(
        right - wide - 22.0 * k,
        cy - 18.0 * k,
        right,
        cy + 18.0 * k,
        18.0 * k,
        DARK,
    );
    photo_prompt(c, d, (right - 16.0 * k, cy), k, word, true);
}

// ------------------------------------------------------------ the rows

/// The map's part of a page `bw` wide, beside its list.
pub(crate) fn tab_rect(bw: f32, bh: f32) -> Rect {
    let (_, right) = super::checklist_page::spans(bw);
    (right.0, 196.0, bw - PAD, bh - 62.0)
}

/// The sign that there is a photo, up to `end`; where what is before it ends.
fn camera(c: &mut Canvas, (end, cy): (f32, f32), k: f32, bg: Rgb) -> f32 {
    let (r, g) = (7.0 * k, pal().subtle);
    let cx = end - r;
    c.rounded(cx - r, cy - r * 0.6, cx + r, cy + r * 0.8, 2.0 * k, g);
    c.rounded(cx - r * 0.45, cy - r * 0.95, cx + r * 0.45, cy, 1.0 * k, g);
    c.disc(cx, cy + r * 0.1, r * 0.38, bg);
    end - 2.0 * r - 10.0 * k
}

/// A row of the map's list.
pub(crate) fn row(c: &mut Canvas, row: &Row, at: &At, d: &BoardData) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let name_f = paint::font(16.0 * k, 600);
    let plain_f = paint::font(15.5 * k, 400);
    let small_f = paint::font(14.0 * k, 400);
    let right = w - 14.0 * k;
    let data = map::data();
    let count = |c: &mut Canvas, text: &str, rgb: Rgb| {
        c.text_right(right, small_top(cy, small_f), text, small_f, rgb);
        right - c.width(text, small_f) - 12.0 * k
    };
    match row {
        Row::HideDone(on) => {
            card(c, at, 0.0, pal().page, accent);
            tick_box(c, (12.0 * k, cy), 18.0 * k, k, *on, accent);
            let x = 42.0 * k;
            let word = c.fitted(checklist::word(lang, "@hide_done"), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, pal().white);
        }
        Row::Whole { group, on } => {
            let x0 = if group.is_some() { 10.0 * k } else { 0.0 };
            card(c, at, x0, pal().page, accent);
            // All the boxes ticked, or none.
            let (x, r) = (x0 + 21.0 * k, 5.0 * k);
            let rgb = if *on { accent } else { pal().muted };
            if *on {
                c.line((x - r, cy), (x - r * 0.2, cy + r * 0.8), 2.4 * k, rgb);
                c.line(
                    (x - r * 0.2, cy + r * 0.8),
                    (x + r * 1.2, cy - r * 0.8),
                    2.4 * k,
                    rgb,
                );
            } else {
                c.line((x - r, cy - r), (x + r, cy + r), 2.2 * k, rgb);
                c.line((x - r, cy + r), (x + r, cy - r), 2.2 * k, rgb);
            }
            let x = x0 + 42.0 * k;
            let key = if *on { "@show_all" } else { "@clear" };
            let word = c.fitted(checklist::word(lang, key), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, pal().white);
        }
        Row::Counted => {
            card(c, at, 0.0, pal().page, accent);
            c.star(21.0 * k, cy, 7.5 * k, accent);
            let x = 42.0 * k;
            let word = c.fitted(checklist::word(lang, "@counted"), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, pal().white);
        }
        Row::Place { place, done } => {
            let p = &data.places[*place];
            let bg = if *done { pal().card_done } else { pal().card };
            card(c, at, 0.0, bg, accent);
            let mut x = 12.0 * k;
            if data.layers[p.layer].ticks || !p.step.is_empty() {
                tick_box(c, (x, cy), 22.0 * k, k, *done, accent);
                x += 34.0 * k;
            }
            let mut end = right;
            if !map::photos_of(*place).is_empty() {
                end = camera(c, (end, cy), k, bg);
            }
            let name = map::place_name(lang, *place);
            let f = paint::font(16.0 * k, if *done { 400 } else { 600 });
            let rgb = if *done { pal().muted } else { pal().white };
            let name = c.fitted(&name, f, end - x);
            c.text(x, small_top(cy - 9.0 * k, f), &name, f, rgb);
            let f = paint::font(13.0 * k, 400);
            let what = c.fitted(&of_what(d, *place), f, end - x);
            c.text(x, small_top(cy + 10.0 * k, f), &what, f, pal().subtle);
        }
        Row::Under { layer, done, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let l = &data.layers[*layer];
            let end = count(c, &format!("{done} / {}", map::things(*layer)), pal().muted);
            sign(c, (54.0 * k, cy), 13.0 * k, l.icon, false);
            let x = 78.0 * k;
            let name = c.fitted(map::layer_name(lang, l), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Set {
            place,
            done,
            n,
            open,
            ..
        } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let p = &data.places[*place];
            let rgb = if done == n { accent } else { pal().muted };
            let end = count(c, &format!("{done} / {n}"), rgb);
            sign(c, (54.0 * k, cy), 13.0 * k, p.icon, false);
            let x = 78.0 * k;
            let name = c.fitted(map::sub_name(lang, p), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Group { on, open, .. } | Row::Heats { on, open, .. } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let (key, n) = match row {
                Row::Group { group, .. } => {
                    let g = &data.groups[*group];
                    (g.key, g.layers.len())
                }
                Row::Heats { animals: true, .. } => ("@heat_animals", 0),
                _ => ("@heat_vehicles", 0),
            };
            let x = 42.0 * k;
            let end = if n > 0 {
                let rgb = if *on > 0 { accent } else { pal().muted };
                count(c, &format!("{on} / {n}"), rgb)
            } else if *on > 0 {
                count(c, &on.to_string(), accent)
            } else {
                right
            };
            let name = c.fitted(checklist::word(lang, key), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Layer { layer, on, done } => {
            let l = &data.layers[*layer];
            if at.chosen {
                card(c, at, 10.0 * k, pal().page, accent);
            }
            tick_box(c, (20.0 * k, cy), 18.0 * k, k, *on, accent);
            sign(c, (62.0 * k, cy), 14.0 * k, l.icon, !*on);
            let n = map::things(*layer);
            let text = if l.ticks && *done > 0 {
                format!("{done} / {n}")
            } else {
                n.to_string()
            };
            let rgb = if *done == n {
                super::PLATINUM
            } else {
                pal().muted
            };
            let end = count(c, &text, rgb);
            let x = 86.0 * k;
            let name = c.fitted(map::layer_name(lang, l), plain_f, end - x);
            let rgb = if *on { pal().white } else { pal().name_locked };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
        }
        Row::Kind { kind, on, open } => {
            card(c, at, 0.0, pal().page, accent);
            chevron(c, (22.0 * k, cy), 6.0 * k, *open, pal().muted);
            let kind = &data.kinds[*kind];
            let n = kind.species.len();
            let end = if *on > 0 {
                count(c, &format!("{on} / {n}"), accent)
            } else if d.filter == super::Filter::Checklist {
                count(c, &format!("0 / {n}"), pal().muted)
            } else {
                count(c, &n.to_string(), pal().muted)
            };
            let x = 42.0 * k;
            let name = c.fitted(map::heat_name(lang, kind.key), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
            if !at.chosen {
                let line = at.y + at.ch - 1.0 * k;
                c.rect(x, line, right, line + 1.0 * k, pal().track);
            }
        }
        Row::Species {
            species,
            on,
            switch: true,
            ..
        } => {
            let of = &data.species[*species];
            if at.chosen {
                card(c, at, 22.0 * k, pal().page, accent);
            }
            tick_box(c, (32.0 * k, cy), 17.0 * k, k, *on, accent);
            let x = 62.0 * k;
            let end = count(c, &of.n.to_string(), pal().subtle);
            let name = c.fitted(map::heat_name(lang, of.key), plain_f, end - x);
            let rgb = if *on { pal().white } else { pal().name_locked };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
        }
        Row::Species {
            species, on, done, ..
        } => {
            let of = &data.species[*species];
            let bg = if *on {
                mix(pal().card, accent, 0.22)
            } else {
                pal().page
            };
            if at.chosen || *on {
                card(c, at, 22.0 * k, bg, accent);
            }
            tick_box(c, (32.0 * k, cy), 20.0 * k, k, *done, accent);
            let x = 64.0 * k;
            let mut end = right;
            // (A weapon's picture is shown large as it is.)
            if of.photo.is_some() && of.what != map::WEAPONS {
                end = camera(c, (end, cy), k, bg);
            }
            let name = c.fitted(map::heat_name(lang, of.key), plain_f, end - x);
            let rgb = if *done { pal().muted } else { pal().white };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
        }
        Row::Spot(place) => {
            let p = &data.places[*place];
            card(c, at, 0.0, pal().card, accent);
            sign(c, (24.0 * k, cy), 14.0 * k, p.icon, false);
            let x = 48.0 * k;
            let f = paint::font(15.0 * k, 600);
            let name = c.fitted(&map::place_name(lang, *place), f, right - x);
            c.text(x, small_top(cy - 9.0 * k, f), &name, f, pal().white);
            let f = paint::font(13.0 * k, 400);
            let what = c.fitted(&of_what(d, *place), f, right - x);
            c.text(x, small_top(cy + 10.0 * k, f), &what, f, pal().muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_pictures_are_whole() {
        let [tiles, photos, icons, heats] = counts();
        assert_eq!(&FILE[..4], b"LMAP");
        let d = map::data();
        assert!(d.layers.iter().all(|l| l.icon < icons));
        assert!(d.places.iter().all(|p| p.icon < icons));
        let used = d.places.iter().flat_map(|p| p.photos.iter().copied());
        let used = used.chain(d.species.iter().filter_map(|s| s.photo)).max();
        assert_eq!(used, Some(photos - 1));
        let with_heat = d.species.iter().filter(|s| s.what != map::WEAPONS);
        assert_eq!(heats, with_heat.count());
        for i in 0..icons {
            let p = paint::read_picture(blob(Blob::Icon(i))).unwrap();
            assert_eq!((p.w, p.h), (96, 96), "{i}");
        }
        // In order, for the search.
        let keys: Vec<usize> = (0..tiles).map(|i| word(HEAD + i * 12)).collect();
        assert!(keys.is_sorted());
        for i in (0..photos).step_by(97) {
            let p = photo(i).unwrap();
            assert!(p.w >= 270 && p.h * 16 == p.w * 9, "{i}: {} x {}", p.w, p.h);
        }
        // The last one ends where the file does.
        let at = HEAD + tiles * 12 + (icons + heats - 1) * 8;
        assert_eq!(word(at) + word(at + 4), FILE.len());
        for file in super::super::pack::pack().unwrap().photos.iter().copied() {
            let at = word_of(file, 4) * 8;
            assert_eq!(word_of(file, at) + word_of(file, at + 4), file.len());
        }
        let_go();
    }

    #[test]
    fn the_ground_meets_at_the_tiles() {
        // The middle of a district is land, the far sea is water.
        let look = |x, y, m| Look {
            w: 64.0,
            h: 64.0,
            view: View { x, y, m },
            mpp: m,
        };
        let mut px = vec![0u32; 64 * 64];
        ground(&mut px, 64, &look(-15_000.0, -15_000.0, 8.0));
        assert!(px.iter().all(|&p| p == WATER), "{:x}", px[0]);
        for m in [0.5, 1.0, 2.7, 9.0, 30.0] {
            ground(&mut px, 64, &look(-2_000.0, 3_000.0, m));
            assert!(px.iter().any(|&p| p != WATER), "{m}");
        }
        let_go();
    }

    /// Once the view's edge on a tile's edge ended the game.
    #[test]
    fn the_ground_paints_wherever_it_is() {
        let (w, h) = (96_usize, 64_usize);
        let mut px = vec![0; w * h];
        let mut paint = |x: f32, y: f32, mpp: f32| {
            let look = Look {
                w: w as f32,
                h: h as f32,
                view: View { x, y, m: mpp },
                mpp,
            };
            px.fill(0);
            ground(&mut px, w, &look);
            assert!(!px.contains(&0), "{x} {y} {mpp}");
        };
        for mpp in [0.34, 0.5, 1.0, 1.3, 2.0, 7.7, 16.0, 33.0, 60.0] {
            let z = (0..=LEVELS)
                .find(|&z| metres(z) <= mpp * 1.42)
                .unwrap_or(LEVELS);
            // The first row and column just before, on and after an edge.
            let tile = metres(z) * SIDE as f32;
            for n in [0.0, 1.0, 3.0] {
                for off in -12..=12 {
                    let off = metres(z) * (off as f32 / 8.0 + 0.5) - mpp / 2.0;
                    let x = n * tile - EDGE + mpp * w as f32 / 2.0 + off;
                    let y = EDGE - n * tile - mpp * h as f32 / 2.0 - off;
                    paint(x, y, mpp);
                }
            }
        }
        // And anywhere, beyond the world's edge too.
        let mut seed = 7_u32;
        let mut any = |most: f32| {
            seed = seed.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            (seed >> 8) as f32 / (1 << 24) as f32 * most
        };
        for _ in 0..1500 {
            let (x, y) = (any(40_000.0) - 20_000.0, any(40_000.0) - 20_000.0);
            paint(x, y, 0.3 + any(8.0).powi(2));
        }
    }

    #[test]
    fn long_hints_break_into_lines() {
        let mut c = Canvas::new(8, 8).unwrap();
        let f = paint::font(16.0, 400);
        let lines = wrapped(&mut c, "one two three four five six seven", f, 90.0, 9);
        assert!(lines.len() > 2);
        assert_eq!(lines.concat(), "one two three four five six seven");
        let cut = wrapped(&mut c, "one two three four five six seven", f, 90.0, 2);
        assert_eq!(cut.len(), 2);
        assert!(cut[1].ends_with('…'), "{cut:?}");
        let far = wrapped(
            &mut c,
            "ここは長い文章で空白がないため、どこでも改行できる必要があります",
            f,
            120.0,
            9,
        );
        assert!(far.len() > 2);
        assert!(far.iter().all(|l| c.width(l, f) <= 140.0));
        // Short runs of Japanese, Latin among them, and one long word: no
        // line is wider than the room, and nothing is lost.
        let text = "Permit Keysの小島の南端にある難破したボート。乗り込み、床板の隠し場所を開ける。 Supercalifragilistic";
        let ja = wrapped(&mut c, text, f, 100.0, 20);
        let body = |l: &String| l.trim_end().trim_end_matches(closes).to_owned();
        assert!(ja.iter().all(|l| c.width(&body(l), f) <= 100.0), "{ja:?}");
        assert!(ja.iter().all(|l| !l.starts_with(closes)), "{ja:?}");
        assert_eq!(ja.concat(), text);
        // A full stop stays with what it ends.
        let room = c.width("床板の隠し場所を開ける", f) + 1.0;
        let stop = wrapped(&mut c, "床板の隠し場所を開ける。", f, room, 9);
        assert_eq!(stop, ["床板の隠し場所を開ける。"]);
        // Korean breaks at its spaces.
        let ko = wrapped(&mut c, "작은 섬 남단의 난파선", f, 2000.0, 9);
        assert_eq!(ko, ["작은 섬 남단의 난파선"]);
        let ko = wrapped(&mut c, "작은 섬 남단의 난파선", f, 60.0, 9);
        assert!(
            ko.iter()
                .all(|l| !l.starts_with('섬') || l.starts_with("섬 ")),
            "{ko:?}"
        );
    }
}
