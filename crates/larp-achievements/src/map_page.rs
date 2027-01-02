//! How the map is painted: its tiles, the heat of where animals and
//! vehicles are, the districts' names, the pins and the card about the one
//! chosen; and the rows of its list.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, PoisonError};

use super::checklist::{self, Had};
use super::checklist_page::{
    HAND_CARD, HAND_ROW, ROBBED, Row as At, card, cut, had_box, pill, pill_top, tag_pills,
    tags_width, tick_box,
};
use super::gui;
use super::map::{self, CodeKind, EDGE, Row, Scene, View, cooldown};
use super::paint::{self, Canvas, Rgb, mix};
use super::{
    BoardData, Config, Device, Glyph, IconTheme, Item, Lang, PAD, accent_of, chevron, glyphs_now,
    guide, more, own, pal, photos, pressed_glyph, small_top, trip, went,
};

/// A part of the page, in units: left, top, right, bottom.
pub(crate) type Rect = (f32, f32, f32, f32);

/// What the map's corners are rounded by, in units.
pub(crate) const ROUND: f32 = 10.0;
/// The sea, where there is no tile.
const WATER: u32 = 0x002f_90b0;
const DARK: Rgb = [0x10, 0x10, 0x12];
/// The dot of a shop the player was at.
const BEEN: Rgb = [0x5f, 0xd4, 0x7a];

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
    let photos = super::pack::pack().map_or(0, |p| p.files().map(|f| word_of(f, 4)).sum());
    [word(4), photos, word(12), word(16)]
}

fn photo_file(mut i: usize) -> &'static [u8] {
    let Some(pack) = super::pack::pack() else {
        return &[];
    };
    let one = |file: &'static [u8], i: usize| {
        let (from, len) = (word_of(file, 8 + i * 8), word_of(file, 12 + i * 8));
        file.get(from..from + len).unwrap_or(&[])
    };
    if let Some((file, at)) = pack.larger(i) {
        return one(file, at);
    }
    for file in pack.files() {
        let n = word_of(file, 4);
        if i < n {
            return one(file, i);
        }
        i -= n;
    }
    &[]
}

const HEAD: usize = 20;

pub(crate) fn blob(what: Blob) -> &'static [u8] {
    if let Blob::Icon(i) = what
        && let Some(own) = map::signs::own(i)
    {
        return own;
    }
    let [tiles, _, icons, heats] = counts();
    let at = match what {
        Blob::Photo(i) => return photo_file(i),
        Blob::Icon(i) if i < icons => i,
        // (After the file's own: the signs of the animals' points.)
        Blob::Icon(i) => return map::herds::sign(i - icons),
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

/// Some of the map's tiles and its signs, as they are in the file.
#[cfg(all(test, any(not(windows), feature = "portable")))]
pub(crate) fn some_pictures() -> Vec<&'static [u8]> {
    let tiles = (0..counts()[0]).step_by(190).filter_map(|i| {
        let at = HEAD + i * 12;
        FILE.get(word(at + 4)..word(at + 4) + word(at + 8))
            .filter(|b| !b.is_empty())
    });
    let signs = (0..counts()[2]).step_by(9).map(|i| blob(Blob::Icon(i)));
    tiles.chain(signs).collect()
}

mod beside;
mod compass;
mod details;
mod gps;
mod mini;
mod night;
mod over;
mod panel;
mod rounds;
mod signs;
mod themes;
mod tour;
pub(crate) use beside::{
    filter_again, filter_key, filter_sample, filter_switch, opener, over_filter_for, seek, sought,
};
pub use beside::{
    over_filter_open, over_filter_pointer, over_filter_wheel, over_input, over_map_is_shown,
    over_map_shown, over_open,
};
pub use compass::{Compass, compass_place};
pub(crate) use compass::{compass_picture, compass_strip};
pub(crate) use details::details_open;
#[cfg(test)]
pub(crate) use details::{cards_for_tests, list_for_tests, point_for_tests};
pub use details::{over_buttons, over_key, over_place, over_shown, over_tick};
pub(crate) use gps::{Shot, shot};
pub use mini::{MiniMap, Shown, minimap_place};
pub(crate) use night::MapColors;
#[cfg(test)]
pub(crate) use over::found_for_tests;
pub use over::{Close, GameMap, OverMap};
pub(crate) use panel::panel_sample;
pub use signs::{Sign, Signs};
pub(crate) use tour::{
    extras, herds_picture, icons, icons_near, kinds_near, list_picture, news, news_newest,
    own_photo_picture, teleport_picture, tour,
};

/// The tiles and pictures looked at last, let go as the page closes.
#[derive(Default)]
struct Kept {
    tiles: HashMap<u32, (Arc<Tile>, u64)>,
    photos: Vec<(usize, Arc<paint::Icon>)>,
    /// Photos as last scaled, by which and their size.
    scaled: Vec<((usize, u32, u32), Arc<Vec<u32>>)>,
    /// The signs' pictures taken apart.
    parts: HashMap<usize, Arc<Parts>>,
    /// Their marks alone, and the signs in a theme of theirs.
    marks: HashMap<usize, Arc<themes::Marked>>,
    themed: HashMap<themes::Key, Arc<paint::Icon>>,
    /// Where each is met, as written: by the language's code, and which.
    haunts: HashMap<(&'static str, usize), String>,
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
    tour::let_go();
    gps::let_go();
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

/// The ground on all of `px`, `w` wide; by night, if `dark`.
fn ground(px: &mut [u32], w: usize, look: &Look, dark: bool) {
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
                    if dark {
                        night::tint(row);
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

// ------------------------------------------------------------ the signs

/// How a sign is drawn.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) struct Style {
    /// Nothing to be had there (a shop, a cash machine...): never done, and
    /// a little fainter on the map.
    pub(crate) service: bool,
    /// There again some time after it was had: a clock at its corner.
    pub(crate) again: bool,
}

impl Style {
    pub(crate) fn of_layer(l: &map::Layer) -> Style {
        Style {
            service: l.service(),
            again: l.again,
        }
    }

    /// A place's: one that is a step of the checklist is to be had,
    /// whatever its layer.
    pub(crate) fn of(place: usize) -> Style {
        let d = map::data();
        let p = &d.places[place];
        let l = &d.layers[p.layer];
        Style {
            service: l.service() && p.step.is_empty(),
            again: l.again,
        }
    }
}

/// A mark by itself, and what it is outlined with.
const SERVICE: Rgb = [0xc8, 0xcc, 0xd4];
const OUTLINE: Rgb = [0x22, 0x26, 0x2e];
/// The tile of a token whose mark is white (or grey).
const SLATE: Rgb = [0x4a, 0x55, 0x6e];

/// So many pins are kept, and so many signs in a theme: more than there are
/// kinds of places and of animals together.
const KEPT_LOOKS: usize = 700;

/// A sign's picture taken apart.
struct Parts {
    /// The colour of its token: that of its own tile, or of its mark.
    colour: Rgb,
    /// What is on the token: the mark alone (off its tile), dark; or all of
    /// it when it has no tile.
    mark: paint::Icon,
    /// Whether it has no tile (all of it is on the token, smaller).
    bare: bool,
    /// The mark by itself, light grey and outlined dark: the themes' source.
    service: paint::Icon,
    /// How large the two pictures are, in marks: each mark has the same room
    /// about it, however large it was in the file.
    room: f32,
}

fn parts(icon: usize) -> Option<Arc<Parts>> {
    if let Some(p) = with_kept(|k| k.parts.get(&icon).cloned()) {
        return Some(p);
    }
    let mut made = taken_apart(&paint::read_picture(blob(Blob::Icon(icon)))?);
    if let Some(own) = map::signs::colour(icon) {
        made.colour = own;
    }
    let made = Arc::new(made);
    with_kept(|k| k.parts.insert(icon, made.clone()));
    Some(made)
}

/// How far each pixel is from one not `inside` (or the picture's edge), in
/// steps across, along or aslant.
fn inwards(inside: &[bool], w: usize) -> Vec<u16> {
    let h = inside.len() / w;
    let mut far: Vec<u16> = inside
        .iter()
        .map(|&i| if i { u16::MAX } else { 0 })
        .collect();
    let at = |far: &[u16], x: isize, y: isize| {
        if x < 0 || y < 0 || x >= w as isize || y >= h as isize {
            0
        } else {
            far[y as usize * w + x as usize]
        }
    };
    let rows: Vec<usize> = (0..h).collect();
    for (rows, by) in [(rows.clone(), -1), (rows.into_iter().rev().collect(), 1)] {
        for y in rows {
            let columns: Vec<usize> = if by < 0 {
                (0..w).collect()
            } else {
                (0..w).rev().collect()
            };
            for x in columns {
                let (x, y) = (x as isize, y as isize);
                let near = [(by, 0), (by, by), (0, by), (-by, by)]
                    .map(|(dx, dy)| at(&far, x + dx, y + dy).saturating_add(1));
                let i = y as usize * w + x as usize;
                far[i] = far[i].min(near.into_iter().min().unwrap_or(0));
            }
        }
    }
    far
}

/// The colour most of `of` have (to a sixteenth), if any.
fn most(of: impl Iterator<Item = Rgb>) -> Option<(Rgb, usize)> {
    let mut bins: HashMap<u32, (usize, [u32; 3])> = HashMap::new();
    for rgb in of {
        let key = rgb.iter().fold(0, |k, &c| k << 4 | u32::from(c >> 4));
        let bin = bins.entry(key).or_default();
        bin.0 += 1;
        (0..3).for_each(|c| bin.1[c] += u32::from(rgb[c]));
    }
    let (n, sum) = bins.into_values().max_by_key(|b| b.0)?;
    Some((sum.map(|s| (s / n as u32) as u8), n))
}

/// A tile's colour, as strong as a token's: not pale (a grey stays).
fn vivid(rgb: Rgb) -> Rgb {
    let [r, g, b] = rgb.map(|c| f32::from(c) / 255.0);
    let (hi, lo) = (r.max(g).max(b), r.min(g).min(b));
    if hi - lo < 0.12 {
        return rgb;
    }
    let l = (hi + lo) / 2.0;
    let s = (hi - lo) / (1.0 - (2.0 * l - 1.0).abs());
    let hue = if hi == r {
        ((g - b) / (hi - lo)).rem_euclid(6.0)
    } else if hi == g {
        (b - r) / (hi - lo) + 2.0
    } else {
        (r - g) / (hi - lo) + 4.0
    };
    let (s, l) = (s.max(0.55), l.min(0.72));
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (hue.rem_euclid(2.0) - 1.0).abs());
    let [r, g, b] = match hue as u32 {
        0 => [c, x, 0.0],
        1 => [x, c, 0.0],
        2 => [0.0, c, x],
        3 => [0.0, x, c],
        4 => [x, 0.0, c],
        _ => [c, 0.0, x],
    };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8)
}

fn taken_apart(p: &paint::Icon) -> Parts {
    let (w, h) = (p.w as usize, p.h as usize);
    let n = w * h;
    let rgb = |i: usize| [p.bgra[i * 4 + 2], p.bgra[i * 4 + 1], p.bgra[i * 4]];
    let alpha = |i: usize| f32::from(p.bgra[i * 4 + 3]) / 255.0;
    let lum = |[r, g, b]: Rgb| 0.30 * f32::from(r) + 0.59 * f32::from(g) + 0.11 * f32::from(b);
    let solid: Vec<bool> = (0..n).map(|i| alpha(i) >= 0.5).collect();
    let dark = |i: usize| solid[i] && lum(rgb(i)) < 110.0;
    let far = inwards(&solid, w);
    // A tile: nearly all of its square, its edge a thin dark line.
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for i in (0..n).filter(|&i| solid[i]) {
        let (x, y) = (i % w, i / w);
        (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
    }
    let count = solid.iter().filter(|&&s| s).count();
    let middle = h / 2 * w;
    let line = (x0..w).take_while(|&x| dark(middle + x)).count();
    let tiled = x1.saturating_sub(x0) * 100 >= w * 85
        && y1.saturating_sub(y0) * 100 >= h * 85
        && count * 100 >= (x1 - x0) * (y1 - y0) * 76
        && (2..=10).contains(&line);
    let colour;
    let (mark, service): (Vec<u8>, Vec<u8>) = if tiled {
        // The mark: what is dark within the tile's edge.
        let within = |i: usize| usize::from(far[i]) > line + 1;
        let cover: Vec<f32> = (0..n)
            .map(|i| {
                let c = ((140.0 - lum(rgb(i))) / 90.0).clamp(0.0, 1.0);
                if within(i) { c * alpha(i) } else { 0.0 }
            })
            .collect();
        let fill = (0..n).filter(|&i| within(i) && cover[i] == 0.0).map(rgb);
        colour = most(fill).map_or(SLATE, |(c, _)| vivid(c));
        // Outlined: what is near it, 3 pixels around.
        const AROUND: isize = 3;
        let outline: Vec<f32> = (0..n)
            .map(|i| {
                let (x, y) = ((i % w) as isize, (i / w) as isize);
                let mut most = 0f32;
                for dy in -AROUND..=AROUND {
                    for dx in -AROUND..=AROUND {
                        let (nx, ny) = (x + dx, y + dy);
                        if dx * dx + dy * dy <= AROUND * AROUND + 1
                            && (0..w as isize).contains(&nx)
                            && (0..h as isize).contains(&ny)
                        {
                            most = most.max(cover[ny as usize * w + nx as usize]);
                        }
                    }
                }
                most
            })
            .collect();
        let bgra = |[r, g, b]: Rgb, a: f32| [b, g, r, (a * 255.0).round() as u8];
        (0..n)
            .map(|i| {
                let lit = mix(OUTLINE, SERVICE, cover[i]);
                (bgra(DARK, cover[i]), bgra(lit, outline[i]))
            })
            .fold((Vec::new(), Vec::new()), |(mut m, mut s), (a, b)| {
                m.extend(a);
                s.extend(b);
                (m, s)
            })
    } else {
        // Its own colour, darker under it; or slate, when it is white.
        let saturated = (0..n).filter(|&i| solid[i]).map(rgb).filter(|&c| {
            let (hi, lo) = (c.iter().max().unwrap_or(&0), c.iter().min().unwrap_or(&0));
            lum(c) >= 90.0 && f32::from(hi - lo) > f32::from(*hi) * 0.3
        });
        colour = match most(saturated) {
            Some((c, many)) if many * 12 >= count => mix(c, OUTLINE, 0.45),
            _ => SLATE,
        };
        let service = (0..n).flat_map(|i| {
            let [r, g, b] = mix(
                OUTLINE,
                SERVICE,
                ((lum(rgb(i)) - 50.0) / 150.0).clamp(0.0, 1.0),
            );
            [b, g, r, p.bgra[i * 4 + 3]]
        });
        (p.bgra.clone(), service.collect())
    };
    // What is light in the second picture is the mark: it alone, in the
    // middle of a square.
    const ROUND: usize = 5;
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0, 0);
    for (i, px) in service.chunks_exact(4).enumerate() {
        if px[3] > 127 && (!tiled || lum([px[2], px[1], px[0]]) > 110.0) {
            let (x, y) = (i % w, i / w);
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x + 1), y1.max(y + 1));
        }
    }
    if x0 >= x1 {
        (x0, y0, x1, y1) = (0, 0, w, h);
    }
    let large = (x1 - x0).max(y1 - y0);
    let side = large + ROUND * 2;
    let icon = |from: Vec<u8>| {
        let mut bgra = vec![0; side * side * 4];
        let (dx, dy) = ((side - (x1 - x0)) / 2, (side - (y1 - y0)) / 2);
        for y in 0..side {
            for x in 0..side {
                // (Of the file's picture: what is this far from the mark.)
                let (Some(fx), Some(fy)) = ((x + x0).checked_sub(dx), (y + y0).checked_sub(dy))
                else {
                    continue;
                };
                if fx < w && fy < h {
                    let (to, at) = ((y * side + x) * 4, (fy * w + fx) * 4);
                    bgra[to..to + 4].copy_from_slice(&from[at..at + 4]);
                }
            }
        }
        paint::Icon {
            w: side as u32,
            h: side as u32,
            bgra,
            kept: Default::default(),
        }
    };
    Parts {
        colour,
        mark: icon(mark),
        bare: !tiled,
        service: icon(service),
        room: side as f32 / large as f32,
    }
}

/// A sign, `r` from its middle to its edge: a token, coloured; with a clock at its corner when it is there again
/// once had; faint when `grey`. In the theme chosen.
pub(crate) fn sign(c: &mut Canvas, at: (f32, f32), r: f32, icon: usize, style: Style, grey: bool) {
    sign_in(super::config().icon_theme, c, at, r, icon, style, grey);
}

/// The same in this theme.
fn sign_in(
    theme: IconTheme,
    c: &mut Canvas,
    (cx, cy): (f32, f32),
    r: f32,
    icon: usize,
    style: Style,
    grey: bool,
) {
    // (The usual one's other shapes are worked out as the themes are.)
    let shaped = map::signs::Shape::of(icon) != map::signs::Shape::Own;
    if theme != IconTheme::Usual || shaped {
        if let Some(p) = themes::drawn(theme, icon, grey, r) {
            let half = (p.w / 2) as f32;
            let (x, y) = (cx.floor() - half, cy.floor() - half);
            c.icon(x, y, p.w as f32, 0.0, &p, false);
        }
        if style.again {
            clock(c, (cx + r * 0.72, cy + r * 0.72), r * 0.38);
        }
        return;
    }
    let Some(parts) = parts(icon) else {
        return;
    };
    let s = r * 0.9;
    let (x0, y0, x1, y1) = (cx - s, cy - s, cx + s, cy + s);
    let (round, line) = (s * 0.42, (r * 0.11).max(1.5));
    let low = r * 0.1;
    c.shadow(x0, y0 + low, x1, y1 + low, round, r * 0.14, 0.35);
    let (edge, colour) = if grey {
        let [r, g, b] = parts.colour.map(f32::from);
        let l = ((0.30 * r + 0.59 * g + 0.11 * b) * 0.55) as u8;
        ([0x8c, 0x8c, 0x90], [l; 3])
    } else {
        ([0xff; 3], parts.colour)
    };
    let e = (r * 0.05).max(1.0);
    c.rounded(x0 - e, y0 - e, x1 + e, y1 + e, round + e, OUTLINE);
    c.rounded(x0, y0, x1, y1, round, edge);
    let (x0, y0, x1, y1) = (x0 + line, y0 + line, x1 - line, y1 - line);
    c.rounded(x0, y0, x1, y1, round - line, colour);
    let large = if parts.bare { 1.36 } else { 1.26 };
    let side = (r * large * parts.room).round();
    let (x, y) = ((cx - side / 2.0).round(), (cy - side / 2.0).round());
    c.icon(x, y, side, 0.0, &parts.mark, grey);
    if style.again {
        clock(c, (cx + r * 0.72, cy + r * 0.72), r * 0.38);
    }
}

/// A small clock, `q` across from its middle: there again in a while.
fn clock(c: &mut Canvas, at: (f32, f32), q: f32) {
    clock_of(c, at, q, [0xff; 3]);
}

/// A note of the user's is about the place (in `Looks::Sign`'s marks).
const NOTED: u8 = 1;
/// The player was at that shop: a dot.
const VISITED: u8 = 2;
/// It is only somewhere in its circle, whose middle this sign is in.
const VAGUE: u8 = 4;
/// An animal seldom met, and one there is only one of: framed.
const RARE: u8 = 8;
const UNIQUE: u8 = 16;

/// What is told of an animal at its sign.
fn marks_of_herd(herd: &map::herds::Herd) -> u8 {
    marks_of_seldom(herd.seldom())
}

fn marks_of_seldom(seldom: map::herds::Seldom) -> u8 {
    match seldom {
        map::herds::Seldom::Not => 0,
        map::herds::Seldom::Rare => RARE,
        map::herds::Seldom::Unique => UNIQUE,
    }
}

/// A frame around what a pin shows, `side` across, close about its shape
/// whatever the theme: `wide`, dark on both its sides. `squared`: its
/// corners are as those of a square.
fn framed(px: &mut [(u32, u32)], side: usize, wide: f32, rgb: Rgb, squared: bool) {
    let line = (wide * 0.4).max(1.0);
    let reach = (line * 2.0 + wide).ceil() as isize + 1;
    let covers: Vec<f32> = px.iter().map(|p| 1.0 - p.1 as f32 / 256.0).collect();
    // (A shadow is no part of the shape.)
    let solid = |x: isize, y: isize| {
        let inside = 0..side as isize;
        let on = inside.contains(&x) && inside.contains(&y);
        let much = if on {
            covers[y as usize * side + x as usize]
        } else {
            0.0
        };
        (much > 0.6).then_some(much)
    };
    for i in 0..px.len() {
        let (x, y) = ((i % side) as isize, (i / side) as isize);
        let mut far = f32::MAX;
        for dy in -reach..=reach {
            for dx in -reach..=reach {
                if let Some(much) = solid(x + dx, y + dy) {
                    let (dx, dy) = (dx.abs() as f32, dy.abs() as f32);
                    let step = if squared { dx.max(dy) } else { dx.hypot(dy) };
                    far = far.min(step + 0.5 - much);
                }
            }
        }
        if far <= 0.0 {
            continue;
        }
        // How much of the pixel is nearer than that.
        let within = |d: f32| (d + 0.5 - far).clamp(0.0, 1.0);
        let (ring, all) = (
            within(line + wide) - within(line),
            within(line * 2.0 + wide),
        );
        if all <= 0.0 {
            continue;
        }
        // (The sign's own edge stays over the frame.)
        let under = 1.0 - covers[i];
        let c = mix(DARK, rgb, (ring / all).clamp(0.0, 1.0));
        let part = |by: u32, of: u8| {
            let sum = (px[i].0 >> by & 0xff) as f32 + f32::from(of) * all * under;
            (sum.round() as u32).min(255) << by
        };
        px[i] = (
            part(16, c[0]) | part(8, c[1]) | part(0, c[2]),
            (under * (1.0 - all) * 256.0).round() as u32,
        );
    }
}

/// What else is told of a place at its sign.
fn marks(lists: &map::Lists, on: &map::circles::Circles, place: usize) -> u8 {
    marks_of(lists.noted.contains(&place), lists.visited.contains(&place)) | vague(on, place)
}

/// [`VAGUE`], where a place is only somewhere in its circle; else 0.
pub(crate) fn vague(on: &map::circles::Circles, place: usize) -> u8 {
    u8::from(on.radius(place).is_some()) * VAGUE
}

fn marks_of(noted: bool, visited: bool) -> u8 {
    (u8::from(noted) * NOTED) | (u8::from(visited) * VISITED)
}

/// "?" over a sign `r` large, dark about it: it is not here but near.
fn asked(c: &mut Canvas, (x, y): (f32, f32), r: f32) {
    let f = paint::font(r * 1.75, 700);
    let (left, top) = (x - c.width("?", f) / 2.0, super::small_top(y, f));
    let e = (r * 0.13).max(1.0);
    for i in 0..12 {
        let (dy, dx) = (i as f32 * std::f32::consts::TAU / 12.0).sin_cos();
        c.text(left + dx * e, top + dy * e, "?", f, DARK);
    }
    c.text(left, top, "?", f, [0xff; 3]);
}

/// A small sheet with two lines, `q` across from its middle: there is a note.
fn note_mark(c: &mut Canvas, (x, y): (f32, f32), q: f32) {
    let (w, h, e) = (q * 0.82, q, (q * 0.2).max(1.0));
    let r = q * 0.25;
    c.rounded(x - w - e, y - h - e, x + w + e, y + h + e, r + e, DARK);
    c.rounded(x - w, y - h, x + w, y + h, r, [0xff; 3]);
    let t = (q * 0.24).max(1.0);
    for dy in [-0.38, 0.12] {
        c.line(
            (x - w * 0.5, y + q * dy),
            (x + w * 0.5, y + q * dy),
            t,
            DARK,
        );
    }
    c.line((x - w * 0.5, y + q * 0.6), (x, y + q * 0.6), t, DARK);
}

/// The same with its face `face`.
fn clock_of(c: &mut Canvas, (x, y): (f32, f32), q: f32, face: Rgb) {
    c.disc(x, y, q + (q * 0.25).max(1.0), DARK);
    c.disc(x, y, q, face);
    let t = (q * 0.24).max(1.0);
    c.line((x, y), (x, y - q * 0.62), t, DARK);
    c.line((x, y), (x + q * 0.5, y), t, DARK);
}

// ------------------------------------------------------------ the map

/// The size of the card about the chosen place, in units.
const CARD: f32 = 132.0;

/// Where the mouse finds the card's parts, in units from the map's corner:
/// the card, its photo, its button, its photo's words, the arrow's words, its
/// code (or its exact place) kept back, what opens the list of what else can
/// be done.
static SPOTS: Mutex<[Option<Rect>; 7]> = Mutex::new([None; 7]);

/// The rows of the list of what else can be done (`more`), while it is open.
static MORE: Mutex<Vec<Rect>> = Mutex::new(Vec::new());

/// The rows of what there is to take from the hideout, while they show.
static TAKE: Mutex<Vec<Rect>> = Mutex::new(Vec::new());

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
    /// The code, or the exact place, kept back.
    Code,
    /// The large photo's arrows.
    Prev,
    Next,
    /// What opens the list of what else can be done, and its rows.
    More,
    Act(usize),
    /// One of the things to take from the hideout.
    Take(usize),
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
    let more = MORE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = more.iter().position(|&r| over(r)) {
        return Spot::Act(i);
    }
    let take = TAKE.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(i) = take.iter().position(|&r| over(r)) {
        return Spot::Take(i);
    }
    if on(6) {
        Spot::More
    } else if on(2) {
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

/// Where the card's photo is, and its three dots.
#[cfg(test)]
pub(crate) fn dots_for_tests() -> (Option<Rect>, Option<Rect>) {
    let spots = *SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    (spots[1], spots[6])
}

/// Where the things to take from the hideout are told of.
#[cfg(test)]
pub(crate) fn take_for_tests() -> Vec<Rect> {
    TAKE.lock().unwrap_or_else(PoisonError::into_inner).clone()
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
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = [None; 7];
    MORE.lock().unwrap_or_else(PoisonError::into_inner).clear();
    TAKE.lock().unwrap_or_else(PoisonError::into_inner).clear();
    *ARROWS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let lang = d.config.lang;
    let photo = s.large.and_then(|i| match (s.chosen, s.met) {
        (Some(place), _) => {
            let photos = map::photos_of(place);
            let name = map::place_name(lang, place);
            Some((name, *photos.get(i)?, i + 1, photos.len(), Some(place)))
        }
        (None, Some(met)) => {
            let of = &map::data().species[met];
            Some((
                map::heat_name(lang, of.key).to_owned(),
                shown(of.photo)?,
                1,
                1,
                None,
            ))
        }
        _ => None,
    });
    if let Some((name, photo, i, n, place)) = photo {
        large(&mut c, d, name, photo, (i, n), k);
        if let Some(place) = place {
            said_over(&mut c, lang, place, k);
        }
    } else {
        let dark = night::night(&d.config);
        ground(c.words(), w as usize, &look, dark);
        heat(c.words(), w as usize, &s.lists.heat, &look, k);
        if d.config.trail {
            went::parts(|parts| trail(&mut c, parts, &look, accent, k));
        }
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
        if d.config.progress_panel && matches!(d.filter, super::Filter::Map) {
            let of = (map::layers_on(false), map::regions_on(false));
            panel::on_page(&mut c, &d.config, &of.0, &of.1, k);
        }
        // An animal, vehicle or weapon chosen in the list is told of the same
        // as beside the checklist, over the place chosen before it, until
        // the map is gone into.
        let species = match d.items.get(d.selected) {
            Some(Item::Map(Row::Species { species, .. })) => Some(*species),
            _ => None,
        };
        match (species, s.chosen) {
            (of, None) if s.herd.is_some() && (s.focus || of.is_none()) => {
                if let Some(h) = s.herd {
                    met(&mut c, d, h.species, k);
                }
            }
            (Some(species), None) => met(&mut c, d, species, k),
            (Some(species), Some(_)) if !s.focus => met(&mut c, d, species, k),
            (_, Some(place)) => about(&mut c, d, s, place, k),
            _ => {}
        }
    }
    let line = s.focus.then_some((accent, 3.0 * k));
    c.round_off(ROUND * k, pal().page, line);
    Some(c)
}

/// Where the player went, a thin line on the ground.
fn trail(c: &mut Canvas, parts: &[Vec<(f32, f32)>], look: &Look, accent: Rgb, k: f32) {
    let (w, h, m) = (look.w, look.h, 6.0 * k);
    // (What is nearer than this on the picture is one point there.)
    let near = 2.0 * k;
    let mut lines: Vec<((f32, f32), (f32, f32))> = Vec::new();
    for part in parts {
        let mut last: Option<(f32, f32)> = None;
        for (i, &(x, y)) in part.iter().enumerate() {
            let at = look.at(x, y);
            let Some(from) = last else {
                last = Some(at);
                continue;
            };
            if (at.0 - from.0).hypot(at.1 - from.1) < near && i + 1 < part.len() {
                continue;
            }
            last = Some(at);
            let out = from.0.max(at.0) < -m
                || from.1.max(at.1) < -m
                || from.0.min(at.0) > w + m
                || from.1.min(at.1) > h + m;
            if !out {
                lines.push((from, at));
            }
        }
    }
    for (t, rgb) in [(4.6 * k, DARK), (2.6 * k, accent)] {
        for &(a, b) in &lines {
            c.line(a, b, t, rgb);
            c.disc(b.0, b.1, t / 2.0, rgb);
        }
    }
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

/// The frames of the animals there is only one of, and of the rare ones.
const GOLD: Rgb = [0xff, 0xc8, 0x2e];
const ICE: Rgb = [0x5c, 0xd6, 0xff];

/// What a pin looks like.
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Looks {
    /// Its icon and how it is drawn; whether it is done or (not done)
    /// robbed, or not there again yet (its timer runs: faint and grey as
    /// one done, its clock bright); whether it is chosen (a service's not
    /// faint then).
    Sign {
        icon: usize,
        style: Style,
        done: bool,
        robbed: bool,
        cooling: bool,
        chosen: bool,
        /// What else is told of it: [`NOTED`], [`VISITED`], [`VAGUE`],
        /// [`RARE`], [`UNIQUE`].
        marks: u8,
    },
    /// How many a pin stands for, beside it.
    Count(u32),
}

/// What tells a pin's look from another's: also its size (to a part of a
/// pixel), the accent, how much of it shows and its theme.
type PinKey = (Looks, u32, Rgb, (u8, IconTheme), Option<u32>);

/// A pin's count has this many at most.
const MOST: u32 = 100;

/// How much of a service's sign shows, and of one done.
const SERVICE_SHOWS: f32 = 0.92;
const DONE_SHOWS: f32 = 0.4;
/// And of the sign of what is only somewhere in its circle.
const VAGUE_SHOWS: f32 = 0.5;

/// A pin as opaque and in the theme as the settings have them.
fn pin(looks: Looks, r: f32, k: f32, accent: Rgb) -> Option<Arc<Pin>> {
    let c = super::config();
    pin_at(looks, r, k, accent, (c.icon_opacity, c.icon_theme))
}

/// A pin in this theme, of which `much` percent shows.
fn pin_at(
    looks: Looks,
    r: f32,
    k: f32,
    accent: Rgb,
    as_set: (u8, IconTheme),
) -> Option<Arc<Pin>> {
    pin_with_badge_limit(looks, r, k, accent, as_set, None)
}

/// Limits the completion badge's reach when the pin is cropped to a sprite.
fn pin_with_badge_limit(
    looks: Looks,
    r: f32,
    k: f32,
    accent: Rgb,
    (much, theme): (u8, IconTheme),
    badge_limit: Option<f32>,
) -> Option<Arc<Pin>> {
    let much = much.min(100);
    let key = (looks, r.to_bits(), accent, (much, theme), badge_limit.map(f32::to_bits));
    if let Some(p) = with_kept(|kept| kept.pins.get(&key).cloned()) {
        return Some(p);
    }
    let q = (r * 0.5).max(3.5 * k);
    let reach = match looks {
        Looks::Sign { .. } => r * 1.4 + 3.0 * k,
        Looks::Count(_) => r * 2.0,
    };
    let side = reach.ceil() as usize * 2 + 1;
    let (x, y) = (side as f32 / 2.0, side as f32 / 2.0);
    // Each part on black and on white: what differs is what shows through.
    let apart = |draw: &dyn Fn(&mut Canvas)| -> Option<Vec<(u32, u32)>> {
        let on = |under: Rgb| {
            let mut c = Canvas::new(side as u32, side as u32)?;
            c.fill(under);
            draw(&mut c);
            Some(c.words().to_vec())
        };
        let (black, white) = (on([0; 3])?, on([0xff; 3])?);
        let px = black.iter().zip(&white).map(|(&b, &w)| {
            // (The least of the three: the two never add up to over 255.)
            let of = |by: u32| (w >> by & 0xff).saturating_sub(b >> by & 0xff);
            let through = of(0).min(of(8)).min(of(16));
            (b & 0x00ff_ffff, through + (through >> 7))
        });
        Some(px.collect())
    };
    let mut px = match looks {
        Looks::Count(n) => apart(&|c: &mut Canvas| {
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
        })?,
        Looks::Sign {
            icon,
            style,
            done,
            robbed,
            cooling,
            chosen,
            marks,
        } => {
            let mut px = apart(&|c: &mut Canvas| {
                sign_in(theme, c, (x, y), r, icon, style, false);
            })?;
            if marks & (RARE | UNIQUE) != 0 {
                let rgb = if marks & UNIQUE != 0 { GOLD } else { ICE };
                let squared = matches!(theme, IconTheme::Pixelart | IconTheme::Brutalism);
                framed(&mut px, side, (r * 0.14).max(1.5), rgb, squared);
            }
            // Keep the base grey while the completion badge retains its accent.
            let grey = done || cooling;
            if grey {
                for (over, _) in &mut px {
                    let [b, g, r, _] = over.to_le_bytes().map(f32::from);
                    let grey = (0.30 * r + 0.59 * g + 0.11 * b).round() as u32;
                    *over = grey * 0x01_01_01;
                }
            }
            let lay = |px: &mut [(u32, u32)], draw: &dyn Fn(&mut Canvas)| -> Option<()> {
                for ((over, through), (on, shown)) in px.iter_mut().zip(apart(draw)?) {
                    let rb = (((*over & 0x00ff_00ff) * shown) >> 8) & 0x00ff_00ff;
                    let g = (((*over & 0x0000_ff00) * shown) >> 8) & 0x0000_ff00;
                    *over = on + (rb | g);
                    *through = (*through * shown) >> 8;
                }
                Some(())
            };
            let badge = |c: &mut Canvas| {
                let edge = q + 1.2 * k;
                let offset = badge_limit.map_or(r * 0.72, |limit| {
                    (r * 0.72).min((limit - edge).max(0.0))
                });
                let (x, y) = (x + offset, y - offset);
                c.disc(x, y, edge, DARK);
                c.disc(x, y, q, if done { accent } else { ROBBED });
                let t = (q * 0.3).max(1.0);
                if done {
                    let low = (x - q * 0.1, y + q * 0.38);
                    c.line((x - q * 0.45, y), low, t, DARK);
                    c.line(low, (x + q * 0.48, y - q * 0.35), t, DARK);
                } else {
                    c.line((x - q * 0.45, y), (x + q * 0.45, y), t, DARK);
                }
            };
            if done {
                // Fade the badge and the base together so their overlap has
                // the same opacity as the rest of the completed icon.
                lay(&mut px, &badge)?;
            }
            let shows = if grey {
                DONE_SHOWS
            } else if marks & VAGUE != 0 {
                VAGUE_SHOWS
            } else if style.service && !chosen {
                SERVICE_SHOWS
            } else {
                1.0
            };
            if shows < 1.0 {
                let part = |c: u8| (f32::from(c) * shows).round() as u32;
                for (over, through) in &mut px {
                    let [b, g, r, _] = over.to_le_bytes().map(part);
                    *over = r << 16 | g << 8 | b;
                    *through = 256 - ((256 - *through) as f32 * shows).round() as u32;
                }
            }
            if robbed && !done || cooling || marks & (NOTED | VISITED | VAGUE) != 0 {
                lay(&mut px, &|c: &mut Canvas| {
                    if marks & VAGUE != 0 {
                        asked(c, (x, y), r);
                    }
                    if marks & NOTED != 0 {
                        note_mark(c, (x - r * 0.72, y - r * 0.72), q);
                    }
                    if marks & VISITED != 0 {
                        let (x, y, r) = (x - r * 0.74, y + r * 0.74, q * 0.86);
                        c.disc(x, y, r + (q * 0.25).max(1.0), DARK);
                        c.disc(x, y, r, BEEN);
                    }
                    if cooling {
                        clock(c, (x + r * 0.72, y + r * 0.72), r * 0.38);
                    } else if robbed && !done {
                        badge(c);
                    }
                })?;
            }
            px
        }
    };
    if much < 100 {
        let part = |v: u32| v * u32::from(much) / 100;
        for (over, through) in &mut px {
            let [b, g, r, _] = over.to_le_bytes().map(|v| part(v.into()));
            *over = r << 16 | g << 8 | b;
            *through = 256 - part(256 - *through);
        }
    }
    let made = Arc::new(Pin { side, px });
    with_kept(|kept| {
        // (While it is brought nearer the size changes all the time.)
        if kept.pins.len() > KEPT_LOOKS {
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
    let on = map::circles::circles();
    let looks = |place: usize, done: bool, chosen: bool| {
        let style = Style::of(place);
        let cooling = s.lists.cooling.contains(&place);
        let done = done && !style.service && !cooling;
        Looks::Sign {
            icon: data.places[place].icon,
            style,
            done,
            robbed: !done && !cooling && s.lists.robbed.contains(&place),
            cooling,
            chosen,
            marks: marks(&s.lists, &on, place),
        }
    };
    // The southern ones over the northern, as things standing on the map.
    let out = r * 2.0 + 8.0 * k;
    let mut shown: Vec<(map::Bunch, (f32, f32))> = map::bunches(&s.lists, look.view.m)
        .into_iter()
        .map(|g| {
            let (x, y) = on.at(g.place);
            (g, look.at(x, y))
        })
        .filter(|(_, (x, y))| (-out..look.w + out).contains(x) && (-out..look.h + out).contains(y))
        .collect();
    herds(c, s, look, k, accent);
    let under = |g: &map::Bunch| g.done || s.lists.cooling.contains(&g.place);
    shown.sort_by(|(a, p), (b, q)| under(b).cmp(&under(a)).then(p.1.total_cmp(&q.1)));
    // (Asked for once each: there are hundreds of pins of a few looks.)
    let mut had: HashMap<Looks, Option<Arc<Pin>>> = HashMap::new();
    let kn = k * d.config.icons();
    let px = c.words();
    // The circles of all that are only looked for, under every pin.
    let places = s.lists.pins.iter().map(|p| p.0);
    let ground = rounds::Ground::flat(look);
    rounds::rounds(px, area, &ground, (&on, places), (r, 1.8 * k, 1.0));
    for &(g, (x, y)) in &shown {
        let own = looks(g.place, g.done, false);
        if Some(g.place) != s.chosen
            && let Some(p) = had.entry(own).or_insert_with(|| pin(own, r, k, accent))
        {
            put(px, area, (x, y), p);
        }
        if g.count > 1 {
            let n = Looks::Count(g.count.min(MOST));
            if let Some(p) = had.entry(n).or_insert_with(|| pin(n, 8.5 * kn, kn, accent)) {
                put(px, area, (x + r * 0.8, y + r * 0.8), p);
            }
        }
    }
    // The names over the pins, and the chosen one over all.
    districts(c, look, k);
    if let Some(place) = s.chosen {
        let (x, y) = on.at(place);
        let (x, y) = look.at(x, y);
        let (x, y) = (x.floor() + 0.5, y.floor() + 0.5);
        let r = size(map::pin_radius(look.view.m) + 4.0);
        c.disc(x, y, r * 1.28 + 1.8 * k, DARK);
        c.disc(x, y, r * 1.28, accent);
        let as_set = (100, d.config.icon_theme);
        if let Some(p) = pin_at(looks(place, s.had.done(), true), r, k, accent, as_set) {
            put(c.words(), area, (x, y), &p);
        }
    }
}

/// The size of an animal's point, in units.
const HERD: f32 = 14.0;

/// The animals' points, under the places' pins: a sign, and how many it stands
/// for; the chosen one with a ring.
fn herds(c: &mut Canvas, s: &Scene, look: &Look, k: f32, accent: Rgb) {
    if s.lists.herds.is_empty() {
        return;
    }
    let first = counts()[2];
    let area = (look.w as i32, look.h as i32);
    let looks = |icon: usize, marks: u8| Looks::Sign {
        icon,
        style: Style {
            service: false,
            again: false,
        },
        done: false,
        robbed: false,
        cooling: false,
        chosen: false,
        marks,
    };
    let kn = k * super::config().icons();
    // (As large however near the map is: there are over two hundred of them,
    // and none has to be drawn again while it is brought nearer.)
    let r = (HERD * kn * 4.0).round() / 4.0;
    let size = (look.w / k, look.h / k);
    let mut had: HashMap<Looks, Option<Arc<Pin>>> = HashMap::new();
    for h in map::herds::herds(&s.lists.herds, look.view, size) {
        let (x, y) = look.at(h.spot.x, h.spot.y);
        if s.herd == Some(h.spot) {
            c.disc(x, y, r * 1.28 + 1.8 * k, DARK);
            c.disc(x, y, r * 1.28, accent);
        }
        let own = looks(first + h.sign(), marks_of_herd(&h));
        if let Some(p) = had.entry(own).or_insert_with(|| pin(own, r, k, accent)) {
            put(c.words(), area, (x, y), p);
        }
        if h.count > 1 {
            let n = Looks::Count(h.count.min(MOST));
            if let Some(p) = had.entry(n).or_insert_with(|| pin(n, 7.5 * kn, kn, accent)) {
                put(c.words(), area, (x + r * 0.8, y + r * 0.8), p);
            }
        }
    }
}

/// The ground about `(x, y)`, `m` metres a unit at `k` pixels a unit, with
/// the pins of `layers` over it (`done` and `robbed` as told, `chosen` over
/// all), and their layers' signs as the list shows them along the bottom:
/// its pixels, `w` by `h`.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
pub(crate) fn signs_for_tests(
    (x, y): (f32, f32),
    m: f32,
    (w, h): (u32, u32),
    k: f32,
    layers: &[&str],
    (done, robbed, cooling): (&[usize], &[usize], &[usize]),
    chosen: Option<usize>,
    accent: Rgb,
) -> Vec<u32> {
    let look = Look {
        w: w as f32,
        h: h as f32,
        view: View { x, y, m },
        mpp: m / k,
    };
    let mut c = Canvas::new(w, h).unwrap();
    ground(c.words(), w as usize, &look, false);
    let data = map::data();
    let size = |r: f32| (r * k * 4.0).round() / 4.0;
    let r = size(map::pin_radius(m));
    let area = (w as i32, h as i32);
    let looks = |i: usize, chosen: bool| {
        let cool = cooling.contains(&i);
        let d = done.contains(&i) && !cool;
        Looks::Sign {
            icon: data.places[i].icon,
            style: Style::of(i),
            done: d,
            robbed: !d && !cool && robbed.contains(&i),
            cooling: cool,
            chosen,
            marks: 0,
        }
    };
    let of: Vec<usize> = (data.layers.iter().enumerate())
        .filter(|(_, l)| layers.contains(&l.key))
        .map(|(i, _)| i)
        .collect();
    let out = 2.0 * r;
    let mut shown: Vec<(usize, (f32, f32))> = (of.iter())
        .flat_map(|&l| data.layers[l].places.clone())
        .map(|i| (i, look.at(data.places[i].x, data.places[i].y)))
        .filter(|&(_, (x, _))| (-out..w as f32 + out).contains(&x))
        .filter(|&(_, (_, y))| (-out..h as f32 + out).contains(&y))
        .collect();
    let is_done = |i: &usize| done.contains(i);
    shown.sort_by(|(a, p), (b, q)| is_done(b).cmp(&is_done(a)).then(p.1.total_cmp(&q.1)));
    for &(i, at) in &shown {
        if Some(i) != chosen
            && let Some(p) = pin(looks(i, false), r, k, accent)
        {
            put(c.words(), area, at, &p);
        }
    }
    if let Some(i) = chosen {
        let (x, y) = look.at(data.places[i].x, data.places[i].y);
        let (x, y) = (x.floor() + 0.5, y.floor() + 0.5);
        let r = size(map::pin_radius(m) + 4.0);
        c.disc(x, y, r * 1.28 + 1.8 * k, DARK);
        c.disc(x, y, r * 1.28, accent);
        if let Some(p) = pin(looks(i, true), r, k, accent) {
            put(c.words(), area, (x, y), &p);
        }
    }
    // The list's signs, on its card.
    let band = 44.0 * k;
    c.rect(0.0, h as f32 - band, w as f32, h as f32, pal().card);
    for (n, &l) in of.iter().enumerate() {
        let at = (30.0 * k + n as f32 * 40.0 * k, h as f32 - band / 2.0);
        let l = &data.layers[l];
        sign(&mut c, at, 14.0 * k, l.icon, Style::of_layer(l), false);
    }
    c.words().to_vec()
}

/// The animals' own signs in a theme as they are on the map, so many
/// `across`: large, and beside it as large as there. How wide, and their
/// pixels.
#[cfg(test)]
pub(crate) fn animals_signs_for_tests(theme: IconTheme, across: usize) -> (u32, Vec<u32>) {
    const LARGE: f32 = 32.0;
    const SMALL: f32 = 14.0;
    let own = map::herds::own_for_tests();
    let (cell, row) = (142.0, 96.0);
    let area = (
        (cell * across as f32) as i32,
        (row * own.len().div_ceil(across) as f32) as i32,
    );
    let mut c = Canvas::new(area.0 as u32, area.1 as u32).unwrap();
    c.fill([0x5c, 0x8f, 0x7c]);
    for (i, &(species, sign)) in own.iter().enumerate() {
        let looks = Looks::Sign {
            icon: counts()[2] + sign,
            style: Style {
                service: false,
                again: false,
            },
            done: false,
            robbed: false,
            cooling: false,
            chosen: false,
            marks: marks_of_seldom(map::herds::seldom(species)),
        };
        let x = (i % across) as f32 * cell;
        let y = ((i / across) as f32 + 0.5) * row;
        for (r, x) in [(LARGE, x + 48.0), (SMALL, x + 114.0)] {
            let p = pin_at(looks, r, r / 14.0, ROBBED, (100, theme)).unwrap();
            put(c.words(), area, (x, y), &p);
        }
    }
    (area.0 as u32, c.words().to_vec())
}

/// Every sign in a theme as it is and grey, side by side, on the map's light
/// grey and on the list's card: their pixels, and how wide.
#[cfg(test)]
pub(crate) fn every_sign_for_tests(theme: IconTheme, k: f32) -> (u32, Vec<u32>) {
    let icons = counts()[2];
    let (across, cell) = (12, 76.0 * k);
    let w = (across as f32 * cell * 2.0).ceil() as u32;
    let rows = icons.div_ceil(across);
    let mut c = Canvas::new(w, (rows as f32 * cell).ceil() as u32).unwrap();
    c.fill([0xe4, 0xe6, 0xea]);
    c.rect(
        w as f32 / 2.0,
        0.0,
        w as f32,
        rows as f32 * cell,
        pal().card,
    );
    for i in 0..icons {
        let (x, y) = ((i % across) as f32 * cell, (i / across) as f32 * cell);
        for half in [0.0, w as f32 / 2.0] {
            for (dx, grey) in [(0.28, false), (0.72, true)] {
                let style = Style {
                    service: false,
                    again: false,
                };
                let at = (half + x + cell * dx, y + cell / 2.0);
                sign_in(theme, &mut c, at, 14.0 * k, i, style, grey);
            }
        }
    }
    (w, c.words().to_vec())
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

/// The picture in a photo's own bytes.
pub(crate) fn read_photo(bytes: &[u8]) -> Option<paint::Icon> {
    if bytes.starts_with(&[0xff, 0xd8]) {
        // Out of the pack of 5.0.0: a JPEG.
        return paint::read_picture(bytes);
    }
    let (w, h, bgra) = super::av1::read(bytes)?;
    Some(paint::Icon {
        w,
        h,
        bgra,
        kept: Default::default(),
    })
}

/// Four of the photos newer than the pack, `which` of them, two by two,
/// `w` by `h`: read once, then as they were painted.
pub(crate) fn newer_photos((w, h): (f32, f32), k: f32, which: [usize; 4]) -> Option<Canvas> {
    type Kept = ((u32, u32, [usize; 4], Rgb), Vec<u32>);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    let size = (w as u32, h as u32, which, pal().page);
    let mut cv = Canvas::new(size.0, size.1)?;
    if let Some((_, px)) = kept.as_ref().filter(|(of, _)| *of == size) {
        cv.words().copy_from_slice(px);
        return Some(cv);
    }
    cv.fill(pal().page);
    let gap = 8.0 * k;
    let (wide, high) = (((w - gap) / 2.0).floor(), ((h - gap) / 2.0).floor());
    for (i, photo) in which.into_iter().enumerate() {
        let Some(of) = newer_photo(photo) else {
            continue;
        };
        let of = of.covering(wide / high);
        let (x, y) = ((i % 2) as f32, (i / 2) as f32);
        let px = (wide as u32, high as u32);
        let at = (x * (wide + gap), y * (high + gap));
        cv.lay(at.0, at.1, px, &of.resized(px.0, px.1), 0.0);
    }
    *kept = Some((size, cv.words().to_vec()));
    Some(cv)
}

/// One of the photos newer than the pack, by its number among them.
pub(crate) fn newer_photo(i: usize) -> Option<paint::Icon> {
    let file = super::pack::NEWER;
    if i >= word_of(file, 4) {
        return None;
    }
    let of = 8 + i * 8;
    let (from, len) = (word_of(file, of), word_of(file, of + 4));
    read_photo(file.get(from..from + len)?)
}

/// Photo `i` read: one of the map's, or of the player's own.
pub(crate) fn photo_anew(i: usize) -> Option<paint::Icon> {
    match photos::place(i) {
        Some(_) => photos::read(i),
        None => read_photo(blob(Blob::Photo(i))),
    }
}

/// The player's own photos are others now: what was read of them goes.
pub(crate) fn own_photos_changed() {
    with_kept(|k| {
        k.photos.retain(|(i, _)| photos::place(*i).is_none());
        k.scaled.retain(|((i, ..), _)| photos::place(*i).is_none());
    });
}

/// On photo `i`, whose top left corner is at `(x, y)`: that it is the
/// player's own, where it is.
pub(crate) fn own_label(c: &mut Canvas, of: &Config, i: usize, (x, y): (f32, f32), k: f32) {
    if photos::place(i).is_some() {
        label_mine(c, of, (x, y), k);
    }
}

/// That label, in the colour and the shape of the theme, with a camera.
fn label_mine(c: &mut Canvas, of: &Config, (x, y): (f32, f32), k: f32) {
    let f = paint::font(12.5 * k, 600);
    let text = checklist::word(of.lang, "@photo_mine");
    let (m, high, camera) = (8.0 * k, 21.0 * k, 14.0 * k);
    let left = m + camera + 5.0 * k;
    let wide = left + c.width(text, f) + m;
    let (x, y) = (x + 6.0 * k, y + 6.0 * k);
    let back = accent_of(of);
    let rgb = gui::on(back);
    let r = match of.icon_theme {
        IconTheme::Pixelart | IconTheme::Brutalism => 0.0,
        IconTheme::Cyberpunk | IconTheme::Stamp => 3.0 * k,
        _ => high / 2.0,
    };
    // (Its edge parts it from a photo of the same colour.)
    let t = 1.5 * k;
    c.rounded(x - t, y - t, x + wide + t, y + high + t, r + t.min(r), DARK);
    c.rounded(x, y, x + wide, y + high, r, back);
    camera_at(
        c,
        of.icon_theme,
        (x + m, y + high / 2.0),
        camera,
        (rgb, back),
    );
    c.text(x + left, small_top(y + high / 2.0, f), text, f, rgb);
}

/// A camera `s` wide from `x`, its middle at `cy`, of `rgb` on `back`: of
/// squares where the theme's icons are, with corners where they have them.
pub(crate) fn camera_at(
    c: &mut Canvas,
    theme: IconTheme,
    (x, cy): (f32, f32),
    s: f32,
    (rgb, back): (Rgb, Rgb),
) {
    let at = |v: f32| v * s / 14.0;
    let (top, low) = (cy - at(4.0), cy + at(5.5));
    let square = matches!(theme, IconTheme::Pixelart | IconTheme::Brutalism);
    let r = match theme {
        _ if square => 0.0,
        IconTheme::Cyberpunk => at(0.8),
        _ => at(2.2),
    };
    c.rounded(
        x + at(4.0),
        cy - at(6.0),
        x + at(10.0),
        cy,
        r.min(at(1.4)),
        rgb,
    );
    c.rounded(x, top, x + s, low, r, rgb);
    let (mx, my) = (x + s / 2.0, (top + low) / 2.0);
    if square {
        for (half, rgb) in [(3.2, back), (1.4, rgb)] {
            let half = at(half);
            c.rect(mx - half, my - half, mx + half, my + half, rgb);
        }
    } else {
        c.disc(mx, my, at(3.3), back);
        c.disc(mx, my, at(1.6), rgb);
    }
}

/// A photo, as it is.
fn photo(i: usize) -> Option<Arc<paint::Icon>> {
    if let Some(p) = with_kept(|k| {
        k.photos
            .iter()
            .find(|(at, _)| *at == i)
            .map(|p| p.1.clone())
    }) {
        return Some(p);
    }
    let read = Arc::new(photo_anew(i)?);
    with_kept(|k| {
        if k.photos.len() >= 4 {
            k.photos.remove(0);
        }
        k.photos.push((i, read.clone()));
    });
    Some(read)
}

/// Photo `i` on `(x0, y0, x1, y1)` of the picture, its corners rounded.
pub(crate) fn put_photo(c: &mut Canvas, i: usize, (x0, y0, x1, y1): Rect, r: f32) -> Option<()> {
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
pub(crate) fn of_what(lang: Lang, place: usize) -> String {
    let p = &map::data().places[place];
    let name = map::place_name(lang, place);
    let layer = map::layer_name(lang, &map::data().layers[p.layer]);
    [map::sub_name(lang, p), layer]
        .into_iter()
        .find(|n| !n.is_empty() && !name.starts_with(n))
        .into_iter()
        .chain([map::district_of_place(place)])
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
    if let Some(perf) = map::perf(of.key) {
        perf_card(c, lang, perf, (w - m, top - 8.0 * k), (k, accent));
    }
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
    let often = met_told(lang, species);
    let room = w - m - 16.0 * k - left;
    for (i, l) in wrapped(c, &often, f, room, 3).iter().enumerate() {
        let y = top + (70.0 + 19.0 * i as f32) * k;
        c.text(left, small_top(y, f), l.trim_end(), f, pal().muted);
    }
}

/// Where an animal or a vehicle is met most, or how a weapon is got.
pub(crate) fn met_told(lang: Lang, species: usize) -> String {
    let of = &map::data().species[species];
    // (A weapon is not met somewhere but got: in a shop, or as its hint says.)
    if of.what == map::WEAPONS {
        let sold = map::sold_at(of.key);
        let sold: Vec<String> = sold.iter().map(|&p| map::place_name(lang, p)).collect();
        let hint = map::met_hint(lang, of.key);
        match (sold.is_empty(), hint.is_empty()) {
            (true, _) => hint.to_owned(),
            (false, true) => format!("{}: {}", checklist::word(lang, "@sold_at"), sold.join(", ")),
            (false, false) => format!(
                "{hint}. {}: {}",
                checklist::word(lang, "@sold_at"),
                sold.join(", ")
            ),
        }
    } else {
        // (Its first word is the language's.)
        let of = (lang.code(), species);
        with_kept(|k| k.haunts.get(&of).cloned()).unwrap_or_else(|| {
            let word = checklist::word(lang, "@often");
            let at = map::haunts(species).join(", ");
            let often = if at.is_empty() {
                at
            } else {
                format!("{word}: {at}")
            };
            with_kept(|k| k.haunts.insert(of, often.clone()));
            often
        })
    }
}

/// An animal's, vehicle's or weapon's photo, if the pack is there to show it.
pub(crate) fn shown(photo: Option<usize>) -> Option<usize> {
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
    // (Beside this mod's own file, whatever that is called here.)
    #[cfg(not(windows))]
    let detail = &detail.replace("local_achievements.dll", "liblocal_interactive.so");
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

/// The words of what is rated of a vehicle or a weapon, 0 to 10 each, and of
/// what is told of it as it is.
type Rated = (Vec<(&'static str, f32)>, Vec<(&'static str, String)>);

pub(crate) fn perf_rows(lang: Lang, perf: &map::Perf) -> Rated {
    match perf {
        map::Perf::Car(v) => (
            (v.iter().enumerate())
                .filter_map(|(i, v)| {
                    Some((["@st_v1", "@st_v2", "@st_v3", "@st_v4", "@st_v5"][i], (*v)?))
                })
                .collect(),
            Vec::new(),
        ),
        map::Perf::Gun(v, mag, price) => (
            (v.iter().enumerate())
                .filter_map(|(i, v)| Some((["@st_w1", "@st_w2", "@st_w3", "@st_w4"][i], (*v)?)))
                .collect(),
            [
                ("@st_w5", mag.map(|n| n.to_string())),
                (
                    "@st_w6",
                    price.map(|n| format!("${}", checklist::grouped(n, lang))),
                ),
            ]
            .into_iter()
            .filter_map(|(w, v)| Some((w, v?)))
            .collect(),
        ),
    }
}

/// How wide the card of what a thing does is, and the one of what there is to
/// take, in units.
const PERF_WIDE: f32 = 250.0;
const TAKE_WIDE: f32 = 318.0;

/// How a vehicle or a weapon does, in a card of its own above the one of
/// what it is, its right end at `right` and its foot at `bottom`: a bar of
/// each, and the magazine and price as they are.
fn perf_card(
    c: &mut Canvas,
    lang: super::Lang,
    perf: &map::Perf,
    (right, bottom): (f32, f32),
    (k, accent): (f32, Rgb),
) {
    let (bars, more) = perf_rows(lang, perf);
    if bars.is_empty() && more.is_empty() {
        return;
    }
    let (wide, pad, pitch, plain) = (PERF_WIDE * k, 12.0 * k, 25.0 * k, 21.0 * k);
    let tall = 2.0 * pad + pitch * bars.len() as f32 + plain * more.len() as f32 - 6.0 * k;
    let (x0, y0) = (right - wide, bottom - tall);
    card_under(c, (x0, y0, right, bottom), k);
    let f = paint::font(13.0 * k, 400);
    let bold = paint::font(13.0 * k, 700);
    let (x, end) = (x0 + pad, right - pad);
    let mut y = y0 + pad;
    for (word, v) in bars {
        let cy = y + 7.0 * k;
        c.text(
            x,
            small_top(cy, f),
            checklist::word(lang, word),
            f,
            pal().muted,
        );
        let text = super::stats_page::decimal(lang, v);
        c.text_right(end, small_top(cy, bold), &text, bold, pal().white);
        let (by, t) = (y + 17.0 * k, 4.0 * k);
        c.rounded(x, by, end, by + t, t / 2.0, pal().track);
        let full = x + (end - x) * (v / 10.0).clamp(0.0, 1.0);
        if full > x + t {
            c.rounded(x, by, full, by + t, t / 2.0, accent);
        }
        y += pitch;
    }
    for (word, v) in more {
        let cy = y + 7.0 * k;
        c.text(
            x,
            small_top(cy, f),
            checklist::word(lang, word),
            f,
            pal().muted,
        );
        c.text_right(end, small_top(cy, bold), &v, bold, pal().white);
        y += plain;
    }
}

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
    // (Beside the checklist its line's own sentence is over the map.)
    let of_line = matches!(d.filter, super::Filter::Map);
    what_is(lang, place, of_line)
}

/// What is said of a place without a word of its own: of its step, its kind,
/// its layer, or (`of_line`) its line of the checklist.
pub(crate) fn what_is(lang: Lang, place: usize, of_line: bool) -> &'static str {
    if map::secret(place) {
        return "";
    }
    let p = &map::data().places[place];
    let layer = &map::data().layers[p.layer];
    let line = if of_line && !layer.line.is_empty() {
        checklist::text(lang, layer.line).1
    } else {
        ""
    };
    [
        checklist::about(lang, p.step).0,
        map::sub_hint(lang, p),
        checklist::about(lang, &format!("l.{}", layer.key)).0,
        line,
    ]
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
    let hint = hint.to_owned();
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
    let text_left = left;
    // What is near it gives way to what is said about it.
    let most = if has_photo { 3 } else { 4 };
    let mut lines = Vec::new();
    let note = own::note(place);
    if !hint.is_empty() {
        // (A note has a line of its own under it.)
        let room = most - usize::from(note.is_some());
        lines = wrapped(c, &hint, small_f, right - left, room);
    }
    // What the user wrote about it, told from the rest by its mark.
    let mut noted = 0..0;
    if let Some(note) = &note {
        let room = right - left - NOTE_IN * k;
        let from = lines.len();
        lines.extend(wrapped(c, note, small_f, room, most - from));
        noted = from..lines.len();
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
        noted = noted.start + at.len()..noted.end + at.len();
        lines.splice(0..0, at);
        lines.truncate(most);
    }
    // Its timer runs: when it is there again, before what else is said.
    if let Some(status) = &s.cooling {
        let told = cooldown::told(lang, status);
        bright += told.len();
        noted = noted.start + told.len()..noted.end + told.len();
        lines.splice(
            0..0,
            told.iter().map(|t| c.fitted(t, small_f, right - left)),
        );
        lines.truncate(most);
    }
    // The player was at that shop.
    if let Some(been) = went::been(lang, place) {
        lines.insert(0, c.fitted(&been, small_f, right - left));
        noted = noted.start + 1..noted.end + 1;
        lines.truncate(most);
        bright += 1;
    }
    // Guided to it: where the arrow is comes first.
    let guided = guide::to() == Some(place) && guide::can(place);
    if guided {
        let word = checklist::word(lang, guide::said(place));
        lines.insert(0, c.fitted(word, small_f, right - left));
        noted = noted.start + 1..noted.end + 1;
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
    if let Some(perf) = p.steps().find_map(map::perf) {
        perf_card(c, lang, perf, (w - m, top - 8.0 * k), (k, accent));
    }
    let unit = |r: Rect| Some((r.0 / k, r.1 / k, r.2 / k, r.3 / k));
    let mut spots = [None; 7];
    spots[0] = unit((m, top, w - m, h - m));
    if has_photo {
        let (x, y) = (m + 8.0 * k, top + 8.0 * k);
        let tall = (CARD - 16.0) * k;
        let r = (x, y, x + tall * 16.0 / 9.0, y + tall);
        if put_photo(c, photos[0], r, 6.0 * k).is_some() {
            own_label(c, &d.config, photos[0], (r.0, r.1), k);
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
    let pressed = s.timer.is_some() || s.tick.is_some();
    if pressed || done {
        let word = if let Some(on) = s.timer {
            // Its clock, lit while its timer runs; beside it how far it is.
            let face = if on { pal().white } else { accent };
            clock_of(c, (right - box_w / 2.0, cy), box_w * 0.42, face);
            end = right - box_w - 8.0 * k;
            if done || s.had == Had::Tried {
                had_box(c, (end - box_w, cy), box_w, k, s.had, accent);
                end -= box_w + 8.0 * k;
            }
            checklist::word(lang, map::timer_word(on))
        } else if s.had == Had::Game || s.tick.is_none() {
            checklist::word(lang, "@done")
        } else if map::encounter(place) {
            // (Which of the three it is; its button's words are below.)
            checklist::word(
                lang,
                match s.had {
                    Had::No => "@tick",
                    Had::Tried => "@enc_begun",
                    _ => "@enc_done",
                },
            )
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
        if s.timer.is_none() {
            had_box(c, (right - box_w, cy), box_w, k, s.had, accent);
            end = right - box_w - 8.0 * k;
        }
        let tw = c.width(word, small_f);
        c.text(end - tw, small_top(cy, small_f), word, small_f, pal().muted);
        end -= tw + 8.0 * k;
        if s.focus
            && pressed
            && let Some(g) = glyphs_now(d).confirm.first()
        {
            let gw = pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false);
            end -= gw;
            pressed_glyph(c, g, end, cy, k * 0.9, false);
            end -= 10.0 * k;
        }
        spots[2] = unit((end, top, w - m, cy + 12.0 * k));
    }
    let mut room = end - left;
    if map::circles::vague(place).is_some() {
        // Its exact place, once it is asked for.
        let f = paint::font(15.0 * k, 600);
        let word = checklist::word(lang, "@circle_show");
        let word = c.fitted(word, f, (room * 0.62).max(80.0 * k));
        let mut x = end - c.width(&word, f) - 18.0 * k;
        let (button, y0, y1) = (end, cy - 13.0 * k, cy + 13.0 * k);
        c.rounded(x, y0, end, y1, 13.0 * k, mix(pal().card, accent, 0.28));
        c.text(x + 9.0 * k, pill_top(cy, f), &word, f, pal().white);
        // (Its button does so only in the map: elsewhere it is another
        // thing's.)
        if s.focus
            && let Some(g) = glyphs_now(d).code.first()
        {
            x -= pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false) + 8.0 * k;
            pressed_glyph(c, g, x, cy, k * 0.9, false);
        }
        spots[5] = unit((x, y0, button, y1));
        room = x - 10.0 * k - left;
    } else if let Some((code, told)) = code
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
            c.text(x + 9.0 * k, pill_top(cy, f), &text, f, gui::on(accent));
        } else {
            let back = paint::mix(pal().card, accent, 0.28);
            c.rounded(x, y0, end, y1, 13.0 * k, back);
            c.text(x + 9.0 * k, pill_top(cy, f), &text, f, pal().white);
            let button = end;
            if let Some(g) = glyphs_now(d).code.first() {
                x -= pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false) + 8.0 * k;
                pressed_glyph(c, g, x, cy, k * 0.9, false);
            }
            spots[5] = unit((x, y0, button, y1));
        }
        room = x - 10.0 * k - left;
    }
    let name = c.fitted(&name, name_f, room);
    c.text(left, small_top(cy, name_f), &name, name_f, pal().white);
    let what = of_what(lang, place);
    let y = top + 56.0 * k;
    let mut end = right;
    // The place's tags have room here: the words beside the buttons go first.
    let tags = tags_width(c, lang, place, k, HAND_CARD).max(60.0 * k);
    let keep = tags + 14.0 * k;
    if spots[1].is_some() {
        // Under the tick: the photo can be looked at large.
        let word = checklist::word(lang, "@enlarge");
        let wide = c.width(word, paint::font(14.5 * k, 600)) + 14.0 * k;
        let least = if guide::can(place) { 70.0 * k } else { 0.0 };
        let fits = right - left - wide - 30.0 * k - keep >= least;
        let word = if fits { word } else { "" };
        end = photo_prompt(c, d, (right, y), k, word, s.focus || d.photo);
        // (The mouse has the photo and these words to press.)
        spots[3] = unit((end, y - 14.0 * k, w - m, y + 14.0 * k));
        end -= 14.0 * k;
    }
    if guide::can(place) {
        // The arrow over the game to it, or none.
        let word = checklist::word(lang, if guided { "@unguide" } else { "@guide" });
        if let Some(start) = guide_prompt(c, d, (end, y), k, word, guided, end - left - keep) {
            spots[4] = unit((start, y - 14.0 * k, end, y + 14.0 * k));
            end = start - 14.0 * k;
        }
    }
    if d.more.is_none() {
        // What else can be done with it, over the card.
        // (Clear of the card at the right.)
        let beside = if !map::gangs::things(place).is_empty() {
            TAKE_WIDE + 8.0
        } else if p.steps().any(|s| map::perf(s).is_some()) {
            PERF_WIDE + 8.0
        } else {
            0.0
        };
        let most = w - 2.0 * m - beside * k;
        spots[6] = unit(more_prompt(c, d, (m, top - 8.0 * k), most, k));
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    // What the game does not report is ticked by hand: said in a yellow
    // pill before what it is, not among what is said about it.
    let left = hand_first(c, lang, place, (left, y), (k, HAND_CARD));
    // Where it is, as its words say, after what it is (alone where both do
    // not fit; cut to what the pill leaves, even to nothing).
    // (Of a circle the words under it say so.)
    let spot = map::spot(place).filter(|&s| s != map::Spot::Circle);
    let what = match spot.map(|s| s.word(lang)) {
        // (Hardly a letter of it would be left.)
        _ if end - left < 34.0 * k => String::new(),
        Some(at) if what.is_empty() => cut(c, at, small_f, end - left),
        Some(at) => {
            let room = end - left - c.width(&format!(" · {at}"), small_f);
            if room < 80.0 * k {
                cut(c, at, small_f, end - left)
            } else {
                format!("{} · {at}", c.fitted(&what, small_f, room))
            }
        }
        None => cut(c, &what, small_f, end - left),
    };
    c.text(left, small_top(y, small_f), &what, small_f, accent);
    let left = text_left;
    for (i, l) in lines.iter().enumerate() {
        let y = top + (79.0 + 19.0 * i as f32) * k;
        let mine = noted.contains(&i);
        if mine && i == noted.start {
            note_mark(c, (left + 6.0 * k, y), 6.5 * k);
        }
        c.text(
            left + if mine { NOTE_IN * k } else { 0.0 },
            small_top(y, small_f),
            l.trim_end(),
            small_f,
            if i < bright {
                accent
            } else if mine {
                pal().white
            } else {
                pal().muted
            },
        );
    }
    if let Some(at) = d.more {
        more_list(c, d, place, at, (m, top - 8.0 * k), k);
    } else {
        take_card(c, lang, place, (w - m, top - 8.0 * k), (k, accent));
    }
}

/// How far in the user's note is on the card, for its mark before it.
const NOTE_IN: f32 = 20.0;

/// The list of what else can be done with `place`, its row `at` chosen: over
/// the card, its bottom left corner at `(x, bottom)`.
fn more_list(
    c: &mut Canvas,
    d: &BoardData,
    place: usize,
    at: usize,
    (x, bottom): (f32, f32),
    k: f32,
) {
    let (lang, accent) = (d.config.lang, accent_of(&d.config));
    let f = paint::font(16.0 * k, 600);
    let acts = more::acts(place);
    let words: Vec<String> = (acts.iter())
        .map(|&act| more::word(lang, act, place))
        .collect();
    let had = checklist::places_had();
    // (A thing to take has its box before its name.)
    let boxed = |i: usize| match acts[i] {
        more::Act::To(t) if map::gangs::hideout_of(t).is_some() => Some(had[t]),
        _ => None,
    };
    let inset = |i: usize| if boxed(i).is_some() { 26.0 * k } else { 0.0 };
    let wide = (words.iter().enumerate())
        .map(|(i, w)| c.width(w, f) + inset(i))
        .fold(0.0, f32::max)
        + 36.0 * k;
    let wide = wide.max(220.0 * k).min(c.w as f32 - 2.0 * x);
    let (row, pad) = (38.0 * k, 6.0 * k);
    let tall = row * words.len() as f32 + 2.0 * pad;
    let (right, y) = (x + wide, bottom - tall);
    card_under(c, (x, y, right, bottom), k);
    let mut spots = Vec::new();
    for (i, word) in words.iter().enumerate() {
        let top = y + pad + row * i as f32;
        let r = (x + pad, top, right - pad, top + row);
        if i == at {
            c.rounded(r.0, r.1, r.2, r.3, 8.0 * k, accent);
        }
        let word = c.fitted(word, f, wide - 2.0 * pad - 20.0 * k - inset(i));
        let rgb = if i == at {
            gui::on(accent)
        } else {
            pal().white
        };
        if let Some(had) = boxed(i) {
            let ink = if i == at { gui::on(accent) } else { accent };
            let at = (r.0 + 10.0 * k, top + row / 2.0);
            had_box(c, at, 18.0 * k, k, had, ink);
        }
        let x = r.0 + 10.0 * k + inset(i);
        c.text(x, small_top(top + row / 2.0, f), &word, f, rgb);
        spots.push((r.0 / k, r.1 / k, r.2 / k, r.3 / k));
    }
    *MORE.lock().unwrap_or_else(PoisonError::into_inner) = spots;
}

/// The button of the three dots, if one is shown.
// (It does so only in the map.)
fn more_button(d: &BoardData) -> Option<Glyph> {
    d.on_map
        .then(|| glyphs_now(d).more.into_iter().next())
        .flatten()
}

/// What there is to take from the hideout `place`, in a card of its own above
/// the one of what it is, its right end at `right` and its foot at `bottom`:
/// each with its box and where it lies.
fn take_card(
    c: &mut Canvas,
    lang: Lang,
    place: usize,
    (right, bottom): (f32, f32),
    (k, accent): (f32, Rgb),
) {
    let things = map::gangs::things(place);
    if things.is_empty() {
        return;
    }
    let had = checklist::places_had();
    let (pad, edge) = (12.0 * k, 10.0 * k);
    let wide = (TAKE_WIDE * k).min(right - edge); // (The chosen icon, in the middle, stays free.)
    let (head_f, name_f, at_f) = (
        paint::font(13.0 * k, 600),
        paint::font(15.0 * k, 600),
        paint::font(13.0 * k, 400),
    );
    let (head, row, line, gap) = (24.0 * k, 22.0 * k, 16.5 * k, 7.0 * k);
    let box_w = 17.0 * k;
    let (x0, x1) = (right - wide + pad, right - pad);
    let inner = x0 + box_w + 9.0 * k;
    // (Where each lies in as many lines as there is room for, and then none.)
    let mut said: Vec<Vec<String>> = Vec::new();
    let mut tall = 0.0;
    for most in [3, 2, 1, 0] {
        said = (things.iter())
            .map(|&t| match most {
                0 => Vec::new(),
                _ => wrapped(c, map::place_hint(lang, t), at_f, x1 - inner, most),
            })
            .collect();
        let lines: usize = said.iter().map(Vec::len).sum();
        let n = things.len() as f32;
        tall = 2.0 * pad + head + n * row + lines as f32 * line + (n - 1.0) * gap;
        if tall <= bottom - edge {
            break;
        }
    }
    let y0 = bottom - tall;
    card_under(c, (right - wide, y0, right, bottom), k);
    let cy = y0 + pad + 7.0 * k;
    let (n, of) = map::gangs::had_of(place);
    let count = format!("{n}/{of}");
    c.text_right(x1, small_top(cy, head_f), &count, head_f, accent);
    let room = x1 - x0 - c.width(&count, head_f) - 10.0 * k;
    let word = c.fitted(checklist::word(lang, "@take"), head_f, room);
    c.text(x0, small_top(cy, head_f), &word, head_f, pal().muted);
    let mut y = y0 + pad + head;
    let mut spots = Vec::new();
    for (&t, lines) in things.iter().zip(&said) {
        let top = y;
        let cy = y + row / 2.0;
        had_box(c, (x0, cy), box_w, k, had[t], accent);
        let name = c.fitted(&map::gangs::thing_name(lang, t), name_f, x1 - inner);
        c.text(inner, small_top(cy, name_f), &name, name_f, pal().white);
        y += row;
        for l in lines {
            let top = small_top(y + line / 2.0, at_f);
            c.text(inner, top, l.trim_end(), at_f, pal().muted);
            y += line;
        }
        spots.push((
            (right - wide) / k,
            (top - gap / 2.0) / k,
            right / k,
            (y + gap / 2.0) / k,
        ));
        y += gap;
    }
    *TAKE.lock().unwrap_or_else(PoisonError::into_inner) = spots;
}

/// What opens the list of what else can be done, and what is in it: its
/// button (in the map), three dots and the words, its bottom left corner at
/// `(x, bottom)`, no wider than `most`; returns where it is.
fn more_prompt(c: &mut Canvas, d: &BoardData, (x, bottom): (f32, f32), most: f32, k: f32) -> Rect {
    let (tall, pad, dots) = (36.0 * k, 12.0 * k, 30.0 * k);
    let g = more_button(d);
    let gw = (g.as_ref()).map_or(0.0, |g| {
        pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false) + 9.0 * k
    });
    let word = more::told(d.config.lang);
    // (In little room it is smaller before it is cut.)
    let room = most - gw - dots - 2.0 * pad;
    let long = c.width(word, paint::font(15.0 * k, 600));
    let f = paint::font(15.0 * k * (room / long).clamp(0.8, 1.0), 600);
    let word = c.fitted(word, f, room);
    let wide = gw + dots + c.width(&word, f) + 2.0 * pad;
    let r = (x, bottom - tall, x + wide, bottom);
    card_under(c, r, k);
    let (mut x, cy) = (x + pad, bottom - tall / 2.0);
    if let Some(g) = &g {
        pressed_glyph(c, g, x, cy, k * 0.9, false);
        x += gw;
    }
    for i in 0..3 {
        let at = x + (3.0 + 8.0 * i as f32) * k;
        c.disc(at, cy, 2.4 * k, accent_of(&d.config));
    }
    c.text(x + dots, small_top(cy, f), &word, f, pal().white);
    r
}

/// A place's tags (`tag_pills`: ticked by hand, comes back) at the start
/// of the line about what it is, from `left` at `cy`, always: the rest of
/// the line is cut to what they leave. Where that line goes on.
fn hand_first(
    c: &mut Canvas,
    lang: super::Lang,
    place: usize,
    (left, cy): (f32, f32),
    (k, size): (f32, f32),
) -> f32 {
    tag_pills(c, lang, place, (left, cy), k, size)
}

/// `word` with the button that does it (in the map) or a magnifier (without
/// a word both), ending at `(right, cy)`; returns where it starts.
fn photo_prompt(
    c: &mut Canvas,
    d: &BoardData,
    (right, cy): (f32, f32),
    k: f32,
    word: &str,
    button: bool,
) -> f32 {
    let f = paint::font(14.5 * k, 600);
    let mut x = right - c.width(word, f);
    c.text(x, small_top(cy, f), word, f, pal().white);
    if button && let Some(g) = glyphs_now(d).search.first() {
        if word.is_empty() {
            x -= 14.0 * k;
            super::magnifier(c, x, cy, 14.0 * k, pal().white);
        }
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
    let g = glyphs_now(d).guide.into_iter().next();
    let gw = (g.as_ref()).map_or(0.0, |g| {
        pressed_glyph(c, g, -1000.0, -1000.0, k * 0.9, false)
    });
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
    if let Some(g) = &g {
        pressed_glyph(c, g, x, cy, k * 0.9, false);
    }
    Some(x)
}

/// All that is said of `place`, over its large photo's name.
fn said_over(c: &mut Canvas, lang: Lang, place: usize, k: f32) {
    let hint = match map::place_hint(lang, place) {
        "" => what_is(lang, place, true),
        hint => hint,
    };
    let near = map::place_near(lang, place);
    let (f, step, m) = (paint::font(16.0 * k, 400), 21.0 * k, 14.0 * k);
    let (w, h) = (c.w as f32, c.h as f32);
    let room = (w - 24.0 * k).min(820.0 * k) - 2.0 * m;
    let mut lines = Vec::new();
    for (text, rgb) in [(hint, [0xff; 3]), (near.as_str(), [0xb8, 0xb8, 0xc0])] {
        if !text.is_empty() {
            let of = wrapped(c, text, f, room, 8).into_iter();
            lines.extend(of.map(|l| (l, rgb)));
        }
    }
    let wide = lines.iter().map(|l| c.width(l.0.trim_end(), f));
    let wide = wide.fold(0.0, f32::max) + 2.0 * m;
    let tall = step * lines.len() as f32 + 16.0 * k;
    // (Over the name; none where the map is hardly larger than it.)
    let y = h - 56.0 * k - tall;
    if lines.is_empty() || tall > h * 0.55 {
        return;
    }
    let x = 12.0 * k;
    c.rounded(x, y, x + wide, y + tall, 14.0 * k, DARK);
    for (i, (l, rgb)) in lines.iter().enumerate() {
        let cy = y + 8.0 * k + step * (i as f32 + 0.5);
        c.text(x + m, small_top(cy, f), l.trim_end(), f, *rgb);
    }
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
    own_label(c, &d.config, photo, (x + 6.0 * k, y + 6.0 * k), 1.3 * k);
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
        [Some(unit), Some(unit), None, None, None, None, None];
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
pub(crate) fn camera(c: &mut Canvas, (end, cy): (f32, f32), k: f32, bg: Rgb) -> f32 {
    let (r, g) = (7.0 * k, pal().subtle);
    let cx = end - r;
    c.rounded(cx - r, cy - r * 0.6, cx + r, cy + r * 0.8, 2.0 * k, g);
    c.rounded(cx - r * 0.45, cy - r * 0.95, cx + r * 0.45, cy, 1.0 * k, g);
    c.disc(cx, cy + r * 0.1, r * 0.38, bg);
    end - 2.0 * r - 10.0 * k
}

/// How much of a region is found, up to `right`: of a hundred, and under it
/// how many of how many. Where that begins.
fn region_found(c: &mut Canvas, found: (usize, usize), (right, cy): (f32, f32), k: f32) -> f32 {
    let (of_f, n_f) = (paint::font(15.0 * k, 600), paint::font(12.5 * k, 400));
    let part = format!("{}%", map::region::percent(found));
    let n = format!("{} / {}", found.0, found.1);
    let all = found.0 >= found.1;
    let rgb = if all {
        gui::word(super::PLATINUM)
    } else {
        pal().white
    };
    c.text_right(right, small_top(cy - 8.0 * k, of_f), &part, of_f, rgb);
    c.text_right(right, small_top(cy + 9.0 * k, n_f), &n, n_f, pal().muted);
    right - c.width(&part, of_f).max(c.width(&n, n_f)) - 12.0 * k
}

/// What the row of the lock says: also that it is on, which is why others
/// are grey.
fn lock_word(lang: Lang, on: bool) -> &'static str {
    checklist::word(lang, if on { "@locked_layers" } else { "@lock_layers" })
}

/// A row of the map's list.
pub(crate) fn row(c: &mut Canvas, row: &Row, at: &At, d: &BoardData) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let lang = d.config.lang;
    // (What the lock stops is grey.)
    let locked = row.locked();
    let (accent, white) = if locked {
        (pal().muted, pal().subtle)
    } else {
        (accent_of(&d.config), pal().white)
    };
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
        Row::Lock(on) => {
            card(c, at, 0.0, pal().page, accent);
            let rgb = if *on { accent } else { pal().muted };
            c.lock(21.0 * k, cy, 20.0 * k, rgb, pal().page);
            // Its switch: a knob in a track, at the end of the row.
            let (wide, r) = (34.0 * k, 9.0 * k);
            let track = if *on { accent } else { pal().track };
            c.rounded(right - wide, cy - r, right, cy + r, r, track);
            let knob = if *on { right - r } else { right - wide + r };
            c.disc(knob, cy, r - 2.5 * k, pal().white);
            let x = 42.0 * k;
            let room = right - wide - 12.0 * k - x;
            let word = c.fitted(lock_word(lang, *on), plain_f, room);
            c.text(x, small_top(cy, plain_f), &word, plain_f, pal().white);
        }
        Row::HideDone(on) => {
            card(c, at, 0.0, pal().page, accent);
            tick_box(c, (12.0 * k, cy), 18.0 * k, k, *on, accent);
            let x = 42.0 * k;
            let word = c.fitted(checklist::word(lang, "@hide_done"), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, white);
        }
        Row::Whole { on, .. } | Row::WholeKind { on, .. } => {
            let x0 = match row {
                Row::Whole { group: None, .. } => 0.0,
                Row::WholeKind { kind: Some(_), .. } => 22.0 * k,
                _ => 10.0 * k,
            };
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
            c.text(x, small_top(cy, plain_f), &word, plain_f, white);
        }
        Row::Sets { now, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let x = 42.0 * k;
            let word = checklist::word(lang, "@sets");
            let mut end = right;
            if let Some(now) = now {
                // (The one that shows now, in what the heading leaves.)
                let room = right - x - c.width(word, name_f) - 16.0 * k;
                let now = cut(c, now, small_f, room);
                end = count(c, &now, accent);
            }
            let name = c.fitted(word, name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::OfSet { name, on, .. } => {
            card(c, at, 10.0 * k, pal().page, accent);
            // As a choice of one: a ring, filled where it is what shows.
            let (x, r) = (30.0 * k, 8.0 * k);
            c.ring(x, cy, r, 2.0 * k, if *on { accent } else { pal().muted });
            if *on {
                c.disc(x, cy, r * 0.5, accent);
            }
            let x = 50.0 * k;
            let name = c.fitted(name, plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &name, plain_f, white);
        }
        Row::Plan { been, n, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let end = match n {
                0 => right,
                _ if *been > 0 => count(c, &format!("{been} / {n}"), accent),
                _ => count(c, &n.to_string(), accent),
            };
            let x = 42.0 * k;
            let name = c.fitted(checklist::word(lang, "@trip_own"), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::PlanHint => {
            let x = 24.0 * k;
            let lines = wrapped(
                c,
                checklist::word(lang, "@route_hint"),
                small_f,
                right - x,
                2,
            );
            for (i, line) in lines.iter().enumerate() {
                let y = cy + (i as f32 - (lines.len() - 1) as f32 / 2.0) * 18.0 * k;
                c.text(
                    x,
                    small_top(y, small_f),
                    line.trim_end(),
                    small_f,
                    pal().muted,
                );
            }
        }
        Row::Stop {
            place,
            n,
            been,
            now,
            open,
        } => {
            card(c, at, 10.0 * k, pal().page, accent);
            let number = n.to_string();
            let rgb = if *now { accent } else { pal().muted };
            c.text_right(42.0 * k, small_top(cy, small_f), &number, small_f, rgb);
            let p = &map::data().places[*place];
            let r = 13.0 * k;
            sign(c, (62.0 * k, cy), r, p.icon, Style::of(*place), *been);
            let x = 84.0 * k;
            let mut end = right;
            if *been {
                tick_box(c, (end - 17.0 * k, cy), 17.0 * k, k, true, accent);
                end -= 27.0 * k;
            }
            let name = map::place_name(lang, *place);
            let name = c.fitted(&name, plain_f, end - x);
            let rgb = match (*now, *been) {
                (true, _) => accent,
                (_, true) => pal().muted,
                _ => pal().white,
            };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
            // (It unfolds to what can be done with it.)
            if *open {
                c.rounded(12.0 * k, cy - r, 15.0 * k, cy + r, 1.5 * k, accent);
            }
        }
        Row::StopDo { .. } | Row::PlanClear { .. } => {
            let deep = matches!(row, Row::StopDo { .. });
            card(
                c,
                at,
                if deep { 74.0 } else { 10.0 } * k,
                pal().page,
                accent,
            );
            let word = match row {
                Row::StopDo { what, .. } => what.word(lang),
                Row::PlanClear { sure: true } => checklist::word(lang, "@b_sure"),
                _ => checklist::word(lang, "@route_clear"),
            };
            let x = if deep { 84.0 } else { 24.0 } * k;
            let word = c.fitted(word, plain_f, right - x);
            let sure = matches!(row, Row::PlanClear { sure: true });
            let rgb = if sure { accent } else { pal().white };
            c.text(x, small_top(cy, plain_f), &word, plain_f, rgb);
        }
        Row::Regions { now, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let x = 42.0 * k;
            let word = checklist::word(lang, "@regions");
            let room = right - x - c.width(word, name_f) - 16.0 * k;
            let now = cut(c, now, small_f, room);
            let end = count(c, &now, accent);
            let name = c.fitted(word, name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Everywhere(on) => {
            card(c, at, 10.0 * k, pal().page, accent);
            let (x, r) = (30.0 * k, 8.0 * k);
            c.ring(x, cy, r, 2.0 * k, if *on { accent } else { pal().muted });
            if *on {
                c.disc(x, cy, r * 0.5, accent);
            }
            let x = 50.0 * k;
            let word = c.fitted(checklist::word(lang, "@whole_leonida"), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, white);
        }
        Row::Region { region, on, found } => {
            card(c, at, 10.0 * k, pal().page, accent);
            tick_box(c, (20.0 * k, cy), 18.0 * k, k, *on, accent);
            let end = region_found(c, *found, (right, cy), k);
            let x = 50.0 * k;
            let name = c.fitted(map::region::name(*region), plain_f, end - x);
            c.text(x, small_top(cy, plain_f), &name, plain_f, white);
        }
        Row::KeepSet | Row::DropSet(_) => {
            card(c, at, 10.0 * k, pal().page, accent);
            let (x, r) = (30.0 * k, 6.0 * k);
            c.line((x - r, cy), (x + r, cy), 2.2 * k, pal().muted);
            let word = checklist::word(lang, "@set_keep").to_owned();
            let word = match row {
                Row::DropSet(name) => format!("{}: {name}", checklist::word(lang, "@set_drop")),
                _ => {
                    c.line((x, cy - r), (x, cy + r), 2.2 * k, pal().muted);
                    word
                }
            };
            let x = 50.0 * k;
            let word = c.fitted(&word, plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, pal().white);
        }
        Row::Counted => {
            card(c, at, 0.0, pal().page, accent);
            c.star(21.0 * k, cy, 7.5 * k, accent);
            let x = 42.0 * k;
            let word = c.fitted(checklist::word(lang, "@counted"), plain_f, right - x);
            c.text(x, small_top(cy, plain_f), &word, plain_f, white);
        }
        Row::Place { place, done, far } => {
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
            x = hand_first(c, lang, *place, (x, cy + 10.0 * k), (k, HAND_ROW));
            // Its timer runs: when it is there again, before what it is.
            let timer = cooldown::status(*place).map(|st| cooldown::told(lang, &st));
            if let Some(told) = timer.as_ref().and_then(|t| t.first()) {
                let told = cut(c, &format!("{told} · "), f, end - x);
                c.text(x, small_top(cy + 10.0 * k, f), &told, f, accent);
                x += c.width(&told, f);
            }
            if let Some(far) = far {
                let told = cut(
                    c,
                    &format!("{} · ", guide::far_text(lang, *far)),
                    f,
                    end - x,
                );
                c.text(x, small_top(cy + 10.0 * k, f), &told, f, pal().white);
                x += c.width(&told, f);
            }
            let what = cut(c, &of_what(lang, *place), f, end - x);
            c.text(x, small_top(cy + 10.0 * k, f), &what, f, pal().subtle);
        }
        Row::Under { layer, done, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let l = &data.layers[*layer];
            let end = count(c, &format!("{done} / {}", map::things(*layer)), pal().muted);
            sign(
                c,
                (54.0 * k, cy),
                13.0 * k,
                l.icon,
                Style::of_layer(l),
                false,
            );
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
            sign(
                c,
                (54.0 * k, cy),
                13.0 * k,
                p.icon,
                Style::of(*place),
                false,
            );
            let x = 78.0 * k;
            let name = c.fitted(map::sub_name(lang, p), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Heats { animals, on, open } => {
            // (Under the heading of all the heat maps.)
            card(c, at, 8.0 * k, pal().card, accent);
            chevron(c, (30.0 * k, cy), 6.5 * k, *open, pal().white);
            let key = if *animals {
                "@heat_animals"
            } else {
                "@heat_vehicles"
            };
            let x = 50.0 * k;
            let end = if *on > 0 {
                count(c, &on.to_string(), accent)
            } else {
                right
            };
            let name = c.fitted(checklist::word(lang, key), name_f, end - x);
            c.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        }
        Row::Group { on, open, .. } | Row::Heatmaps { on, open } | Row::Herds { on, open } => {
            card(c, at, 0.0, pal().card, accent);
            chevron(c, (22.0 * k, cy), 7.0 * k, *open, pal().white);
            let (key, n) = match row {
                Row::Group { group, .. } => {
                    let g = &data.groups[*group];
                    (g.key, g.layers.len())
                }
                Row::Herds { .. } => ("@animal_points", 0),
                _ => ("@heatmaps", 0),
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
        Row::Layer { layer, on, done, n } => {
            let l = &data.layers[*layer];
            if at.chosen {
                card(c, at, 10.0 * k, pal().page, accent);
            }
            tick_box(c, (20.0 * k, cy), 18.0 * k, k, *on, accent);
            sign(
                c,
                (62.0 * k, cy),
                14.0 * k,
                l.icon,
                Style::of_layer(l),
                !*on || locked,
            );
            let text = if l.ticks && *done > 0 {
                format!("{done} / {n}")
            } else {
                n.to_string()
            };
            let rgb = if done == n {
                gui::word(super::PLATINUM)
            } else {
                pal().muted
            };
            let end = count(c, &text, rgb);
            let x = 86.0 * k;
            let name = c.fitted(map::layer_name(lang, l), plain_f, end - x);
            let rgb = if *on || locked {
                white
            } else {
                pal().name_locked
            };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
        }
        Row::Kind {
            kind,
            points,
            on,
            open,
        } => {
            card(c, at, 0.0, pal().page, accent);
            chevron(c, (22.0 * k, cy), 6.0 * k, *open, pal().muted);
            let kind = &data.kinds[*kind];
            // Those with no spots have no row among the points.
            let has = |i: &usize| !*points || map::herds::many(*i) > 0;
            let n = kind.species.clone().filter(has).count();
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
            points,
            on,
            switch: true,
            ..
        } => {
            let of = &data.species[*species];
            let many = if *points {
                map::herds::many(*species)
            } else {
                of.n as usize
            };
            if at.chosen {
                card(c, at, 22.0 * k, pal().page, accent);
            }
            tick_box(c, (32.0 * k, cy), 17.0 * k, k, *on, accent);
            let x = 62.0 * k;
            let end = count(c, &many.to_string(), pal().subtle);
            let name = c.fitted(map::heat_name(lang, of.key), plain_f, end - x);
            let rgb = if *on || locked {
                white
            } else {
                pal().name_locked
            };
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
            if of.photo.is_some() {
                end = camera(c, (end, cy), k, bg);
            }
            let name = c.fitted(map::heat_name(lang, of.key), plain_f, end - x);
            let rgb = if *done { pal().muted } else { pal().white };
            c.text(x, small_top(cy, plain_f), &name, plain_f, rgb);
        }
        Row::Spot(place) => {
            let p = &data.places[*place];
            card(c, at, 0.0, pal().card, accent);
            sign(
                c,
                (24.0 * k, cy),
                14.0 * k,
                p.icon,
                Style::of(*place),
                false,
            );
            let x = 48.0 * k;
            let f = paint::font(15.0 * k, 600);
            let name = c.fitted(&map::place_name(lang, *place), f, right - x);
            c.text(x, small_top(cy - 9.0 * k, f), &name, f, pal().white);
            let f = paint::font(13.0 * k, 400);
            // As in the list: ticked by hand, its timer, what it is.
            let mut x = hand_first(c, lang, *place, (x, cy + 10.0 * k), (k, HAND_ROW));
            let timer = cooldown::status(*place).map(|st| cooldown::told(lang, &st));
            if let Some(told) = timer.as_ref().and_then(|t| t.first()) {
                let told = cut(c, &format!("{told} · "), f, right - x);
                c.text(x, small_top(cy + 10.0 * k, f), &told, f, accent);
                x += c.width(&told, f);
            }
            let what = cut(c, &of_what(lang, *place), f, right - x);
            c.text(x, small_top(cy + 10.0 * k, f), &what, f, pal().muted);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Of a pin none of which shows there is nothing, in every theme; the
    /// more shows, the less is seen through it.
    #[test]
    fn a_pin_shows_as_much_as_set() {
        let style = Style::of(0);
        let sign = Looks::Sign {
            icon: map::data().places[0].icon,
            style,
            done: true,
            robbed: false,
            cooling: false,
            chosen: false,
            marks: NOTED,
        };
        for theme in IconTheme::ALL {
            for looks in [sign, Looks::Count(5)] {
                let through = |much| {
                    let p = pin_at(looks, 14.0, 1.0, [0x9b, 0x6d, 0xff], (much, theme)).unwrap();
                    if much == 0 {
                        assert!(p.px.iter().all(|&px| px == (0, 256)), "{theme:?}");
                    }
                    p.px.iter().map(|px| px.1).sum::<u32>()
                };
                assert!(through(0) > through(50) && through(50) > through(100));
            }
        }
    }

    /// In a tag there is as much of it above its capitals as below them, on
    /// every screen.
    #[test]
    fn a_tag_has_its_word_in_the_middle() {
        for rows in [720, 900, 1080, 1200, 1440, 1600, 1800, 2160] {
            for size in [HAND_ROW, HAND_CARD] {
                let k = rows as f32 / 1080.0;
                let (w, h) = (300, 80);
                let mut c = paint::Canvas::new(w, h).unwrap();
                let back = [0xff; 3];
                c.fill([0x80, 0, 0]);
                let f = paint::font(size * k, 600);
                let (cy, r) = (40.0, (11.0 * k * size / HAND_CARD).round());
                c.rect(0.0, cy - r, w as f32, cy + r, back);
                c.text(20.0, pill_top(cy, f), "HZ", f, [0; 3]);
                let px = c.finish();
                let dark = |y: &u32| {
                    let row = &px[(y * w) as usize..((y + 1) * w) as usize];
                    row.iter().any(|p| p[1] < 0x60 && p[0] < 0x60)
                };
                let inked: Vec<u32> = (0..h).filter(dark).collect();
                let above = inked[0] as f32 - (cy - r);
                let below = cy + r - (inked[inked.len() - 1] + 1) as f32;
                assert!(
                    (above - below).abs() <= 1.0,
                    "{rows} {size}: {above} {below}"
                );
            }
        }
    }

    #[test]
    fn ticking_by_hand_reads_as_a_tag() {
        use super::super::checklist_page::hand_tag;
        assert_eq!(hand_tag("(zaznacz samemu)"), "Zaznacz samemu");
        assert_eq!(hand_tag("(mark it yourself)"), "Mark it yourself");
        assert_eq!(hand_tag("\u{ff08}自分でチェック\u{ff09}"), "自分でチェック");
        assert_eq!(hand_tag(""), "");
        for lang in super::super::Lang::ALL {
            let tag = hand_tag(checklist::word(lang, "@by_hand"));
            assert!(!tag.is_empty() && !tag.contains(['(', ')']), "{lang:?}");
        }
    }

    /// A place ticked by hand has its pill before what it is, in the rows as
    /// on the card, always (the rest cut to what it leaves); one that comes
    /// back once had its own after it; another none. Nothing said of a
    /// place says it in words.
    #[test]
    fn ticking_by_hand_is_a_pill_in_every_view() {
        use super::super::checklist_page::{AGAIN, hand_width, tags_of};
        let d = map::data();
        let only = |hand: bool, again: bool| {
            (0..d.places.len())
                .find(|&i| map::by_hand(i) == hand && cooldown::repeats(i) == again)
                .unwrap()
        };
        let (hand, game, again) = (only(true, false), only(false, false), only(false, true));
        let mut c = Canvas::new(8, 8).unwrap();
        for lang in super::super::Lang::ALL {
            let tags = tags_of(lang, again);
            assert_eq!(tags.len(), 1, "{lang:?}");
            assert_eq!(
                tags[0],
                (checklist::word(lang, "@again_tag").to_owned(), AGAIN)
            );
            assert_eq!(tags_of(lang, hand)[0].1, ROBBED);
            for (k, size) in [(1.0, HAND_CARD), (1.0, HAND_ROW), (2.0, HAND_ROW)] {
                let at = (10.0 * k, 30.0 * k);
                assert_eq!(hand_first(&mut c, lang, game, at, (k, size)), at.0);
                let x = hand_first(&mut c, lang, hand, at, (k, size));
                let w = hand_width(&mut c, lang, k, size);
                assert_eq!(x, at.0 + w + 8.0 * k, "{lang:?}");
                assert_eq!(tags_width(&mut c, lang, hand, k, size), w + 8.0 * k);
                let x = hand_first(&mut c, lang, again, at, (k, size));
                assert_eq!(x, at.0 + tags_width(&mut c, lang, again, k, size));
                assert!(x > at.0 + 8.0 * k, "{lang:?}");
                // What follows it is cut to what is left, even to nothing.
                let f = paint::font(13.0 * k, 400);
                assert_eq!(cut(&mut c, "Kontenery Scoop", f, 0.0), "");
                assert_eq!(cut(&mut c, "Scoop", f, 400.0 * k), "Scoop");
                assert!(cut(&mut c, "Kontenery Scoop", f, 40.0 * k).ends_with('…'));
            }
            let word = checklist::word(lang, "@by_hand");
            for i in 0..d.places.len() {
                assert!(!map::place_hint(lang, i).contains(word), "{lang:?} {i}");
            }
        }
    }

    /// Every language has the words of the tag of what comes back once
    /// had, short enough for a pill.
    #[test]
    fn every_language_says_what_comes_back() {
        for lang in super::super::Lang::ALL {
            let word = checklist::word(lang, "@again_tag");
            assert!(!word.is_empty() && !word.starts_with('@'), "{lang:?}");
            assert!(word.chars().count() <= 20, "{lang:?} {word}");
            assert_ne!(word, checklist::word(lang, "@by_hand"), "{lang:?}");
        }
    }

    #[test]
    fn the_pictures_are_whole() {
        let [tiles, photos, icons, heats] = counts();
        assert_eq!(&FILE[..4], b"LMAP");
        let d = map::data();
        let had = |icon: usize| icon < icons || map::signs::own(icon).is_some();
        assert!(d.layers.iter().all(|l| had(l.icon)));
        assert!(d.places.iter().all(|p| had(p.icon)));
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
        // Those in the program itself, each one.
        let newer = word_of(super::super::pack::NEWER, 4);
        for i in photos - newer..photos {
            let p = photo(i).unwrap();
            assert!(p.w >= 270 && p.h * 16 == p.w * 9, "{i}: {} x {}", p.w, p.h);
        }
        // The last one ends where the file does.
        let at = HEAD + tiles * 12 + (icons + heats - 1) * 8;
        assert_eq!(word(at) + word(at + 4), FILE.len());
        for file in super::super::pack::pack().unwrap().files() {
            let at = word_of(file, 4) * 8;
            if at == 0 {
                assert_eq!(file.len(), 8);
                continue;
            }
            assert_eq!(word_of(file, at) + word_of(file, at + 4), file.len());
        }
        let_go();
    }

    #[test]
    fn services_are_told_apart_from_what_is_had() {
        let d = map::data();
        let style = |key: &str| Style::of_layer(d.layers.iter().find(|l| l.key == key).unwrap());
        let (atms, stickups) = (style("atms"), style("stickups"));
        assert!(atms.service && atms.again && !stickups.service && stickups.again);
        for key in ["scoops", "lootboxes", "safes"] {
            assert_eq!(
                style(key),
                Style {
                    service: false,
                    again: false
                },
                "{key}"
            );
        }
        assert!(style("bars").service && style("food").service && !style("story").service);
        // The mark by itself has no tile: the fuel's corners are clear.
        let fuel = d.layers.iter().find(|l| l.key == "fuel").unwrap().icon;
        let parts = parts(fuel).unwrap();
        assert!(!parts.bare);
        let side = parts.service.w as usize;
        let a = |x: usize, y: usize| parts.service.bgra[(y * side + x) * 4 + 3];
        let last = side - 1;
        let corners = [(0, 0), (last, 0), (0, last), (last, last)];
        assert!(corners.iter().all(|&(x, y)| a(x, y) == 0));
        assert!(parts.service.bgra.chunks(4).filter(|p| p[3] > 200).count() > 400);
        // Its tile's colour is its token's.
        let [r, g, b] = parts.colour;
        assert!(b > r && b > g, "{:?}", parts.colour);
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
        ground(&mut px, 64, &look(-15_000.0, -15_000.0, 8.0), false);
        assert!(px.iter().all(|&p| p == WATER), "{:x}", px[0]);
        for m in [0.5, 1.0, 2.7, 9.0, 30.0] {
            ground(&mut px, 64, &look(-2_000.0, 3_000.0, m), false);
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
            ground(&mut px, w, &look, false);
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
