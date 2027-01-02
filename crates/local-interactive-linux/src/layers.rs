//! What the mod shows, one picture over the other. Its threads paint them
//! and put them here; the host's thread that draws over the game takes what
//! changed of them and draws them, and waits for no painting.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};

use crate::abi::Overlay;

/// The pictures, the lowest first.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Layer {
    /// Our places at the game's compass.
    Compass,
    /// Our places on the game's minimap.
    Minimap,
    /// Our places on the game's pause map.
    PauseMap,
    Corner,
    Guide,
    Page,
    Notice,
}
const COUNT: usize = 7;

/// Left, top, right and bottom.
type Part = (u32, u32, u32, u32);

/// A picture as the host is to have it.
struct Shown {
    size: (u32, u32),
    /// Red, green, blue and alpha, not multiplied by it.
    rgba: Vec<u8>,
    /// What of it the host does not have yet.
    changed: Option<Part>,
    at: Option<(i32, i32)>,
    /// The game is darker behind it.
    dim: bool,
    /// The host's canvas, and its size; 0: none.
    canvas: (u32, (u32, u32)),
}

/// It as last painted, premultiplied, to tell what changed.
struct Painted {
    size: (u32, u32),
    pixels: Vec<u32>,
}

static SHOWN: [Mutex<Shown>; COUNT] = [const {
    Mutex::new(Shown {
        size: (0, 0),
        rgba: Vec::new(),
        changed: None,
        at: None,
        dim: false,
        canvas: (0, (0, 0)),
    })
}; COUNT];
static PAINTED: [Mutex<Painted>; COUNT] = [const {
    Mutex::new(Painted {
        size: (0, 0),
        pixels: Vec::new(),
    })
}; COUNT];
/// The size of the game's picture, as the host last drew over it.
static AREA: AtomicU64 = AtomicU64::new(0);

/// As dark as the game is behind the editor of the places.
const DIM: f32 = 156.0 / 255.0;

fn of<T>(all: &'static [Mutex<T>; COUNT], layer: Layer) -> MutexGuard<'static, T> {
    all[layer as usize]
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
}

/// How large the game's picture is.
pub fn area() -> Option<(u32, u32)> {
    match AREA.load(Ordering::Acquire) {
        0 => crate::game::output_size(),
        n => Some(((n >> 32) as u32, n as u32)),
    }
}

/// A premultiplied pixel (alpha, red, green, blue from the highest byte) as
/// red, green, blue and alpha by themselves.
fn straight(px: u32) -> [u8; 4] {
    let a = px >> 24;
    let ch = |shift: u32| {
        let c = (px >> shift) & 0xFF;
        match a {
            0 => 0,
            255 => c as u8,
            a => ((c * 255 + a / 2) / a).min(255) as u8,
        }
    };
    [ch(16), ch(8), ch(0), a as u8]
}

/// What of `new` is not as in `old` (both `w` wide).
fn differs(old: &[u32], new: &[u32], w: u32) -> Option<Part> {
    let w = w as usize;
    let mut part: Option<Part> = None;
    for (y, (a, b)) in old.chunks_exact(w).zip(new.chunks_exact(w)).enumerate() {
        if a == b {
            continue;
        }
        let x0 = a.iter().zip(b).position(|(a, b)| a != b).unwrap_or(0) as u32;
        let last = a.iter().zip(b).rposition(|(a, b)| a != b).unwrap_or(0) as u32;
        let (y, x1) = (y as u32, last + 1);
        let p = part.get_or_insert((x0, y, x1, y + 1));
        *p = (p.0.min(x0), p.1, p.2.max(x1), y + 1);
    }
    part
}

/// Shows `pixels` (`size` large, premultiplied) at `at` in the game.
pub fn put(layer: Layer, at: (i32, i32), size: (u32, u32), pixels: &[u32], dim: bool) {
    let (w, h) = size;
    if w == 0 || h == 0 || pixels.len() != w as usize * h as usize {
        return hide(layer);
    }
    let mut painted = of(&PAINTED, layer);
    let part = if painted.size == size {
        differs(&painted.pixels, pixels, w)
    } else {
        Some((0, 0, w, h))
    };
    let mut rows = Vec::new();
    if let Some((x0, y0, x1, y1)) = part {
        rows.reserve_exact((x1 - x0) as usize * (y1 - y0) as usize * 4);
        for y in y0..y1 {
            let row = (y * w) as usize;
            for &px in &pixels[row + x0 as usize..row + x1 as usize] {
                rows.extend_from_slice(&straight(px));
            }
        }
        painted.size = size;
        painted.pixels.clear();
        painted.pixels.extend_from_slice(pixels);
    }
    let mut s = of(&SHOWN, layer);
    if s.size != size {
        s.size = size;
        s.rgba = vec![0; pixels.len() * 4];
        s.changed = None;
    }
    if let Some((x0, y0, x1, y1)) = part {
        let wide = (x1 - x0) as usize * 4;
        for (from, y) in rows.chunks_exact(wide).zip(y0..y1) {
            let to = (y as usize * w as usize + x0 as usize) * 4;
            s.rgba[to..to + wide].copy_from_slice(from);
        }
        let was = s.changed.unwrap_or((x0, y0, x1, y1));
        s.changed = Some((
            was.0.min(x0),
            was.1.min(y0),
            was.2.max(x1),
            was.3.max(y1),
        ));
    }
    s.at = Some(at);
    s.dim = dim;
}

/// Takes it away, and what it was painted of.
pub fn hide(layer: Layer) {
    let mut painted = of(&PAINTED, layer);
    let mut s = of(&SHOWN, layer);
    if s.at.take().is_some() {
        (painted.size, painted.pixels) = ((0, 0), Vec::new());
        (s.size, s.rgba, s.changed) = ((0, 0), Vec::new(), None);
    }
}

/// Whether it shows.
pub fn shows(layer: Layer) -> bool {
    of(&SHOWN, layer).at.is_some()
}

/// The host draws over the game now.
///
/// # Safety
/// `o` is what the host calls the mod with, during that call.
pub unsafe fn draw(o: &Overlay) {
    let (w, h) = (o.width, o.height);
    if !(w >= 1.0 && h >= 1.0 && w <= 32768.0 && h <= 32768.0) {
        return;
    }
    AREA.store(u64::from(w as u32) << 32 | u64::from(h as u32), Ordering::Release);
    if (o.size as usize) < size_of::<Overlay>() {
        return failed("the host draws in another way");
    }
    let (Some(create), Some(update), Some(draw), Some(destroy)) = (
        o.canvas_create,
        o.canvas_update_rect,
        o.canvas_draw,
        o.canvas_destroy,
    ) else {
        return failed("the host has no canvases");
    };
    let pause_map_open = crate::show::paint_pause_map((w as u32, h as u32));
    for (index, one) in SHOWN.iter().enumerate() {
        if index == Layer::Minimap as usize && pause_map_open {
            continue;
        }
        let mut s = one.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((x, y)) = s.at else {
            continue;
        };
        let size = s.size;
        // SAFETY (all of these): the host's own functions, on its thread
        // that draws and during its call; the bytes are within `rgba`.
        if s.canvas.0 == 0 || s.canvas.1 != size {
            if s.canvas.0 != 0 {
                unsafe { destroy(o.ctx, s.canvas.0) };
            }
            s.canvas = (unsafe { create(o.ctx, size.0, size.1) }, size);
            if s.canvas.0 == 0 {
                failed("the host gave no canvas");
                continue;
            }
            s.changed = Some((0, 0, size.0, size.1));
        }
        if let Some((x0, y0, x1, y1)) = s.changed {
            let stride = size.0 as usize * 4;
            let from = y0 as usize * stride + x0 as usize * 4;
            let to = (y1 as usize - 1) * stride + x1 as usize * 4;
            let part = &s.rgba[from..to];
            let ok = unsafe {
                update(
                    o.ctx,
                    s.canvas.0,
                    x0,
                    y0,
                    x1 - x0,
                    y1 - y0,
                    part.as_ptr(),
                    part.len(),
                    stride as u32,
                )
            };
            if ok == 0 {
                failed("the host did not take a picture");
                continue;
            }
            s.changed = None;
        }
        if let Some(rect) = o.rect.filter(|_| s.dim) {
            unsafe { rect(o.ctx, 0.0, 0.0, w, h, 0.0, 0.0, 0.0, DIM, 0.0) };
        }
        let (x, y, w, h) = (x as f32, y as f32, size.0 as f32, size.1 as f32);
        if unsafe { draw(o.ctx, s.canvas.0, x, y, w, h, 1.0, 1.0, 1.0, 1.0) } == 0 {
            failed("the host did not draw a picture");
        }
    }
}

/// Says so, once.
fn failed(what: &str) {
    static SAID: AtomicBool = AtomicBool::new(false);
    if !SAID.swap(true, Ordering::Relaxed) {
        tracing::warn!("{what}; the mod's pictures may not show");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_are_as_they_were_before_the_alpha() {
        assert_eq!(straight(0), [0; 4]);
        assert_eq!(straight(0xFF11_2233), [0x11, 0x22, 0x33, 0xFF]);
        // Half of white, and of a colour.
        assert_eq!(straight(0x8080_8080), [255, 255, 255, 0x80]);
        let [r, g, b, a] = straight(0x8040_2010);
        assert_eq!((r, g, b, a), (128, 64, 32, 0x80));
        // One brighter than its alpha allows.
        assert_eq!(straight(0x10FF_0000), [255, 0, 0, 0x10]);
    }

    #[test]
    fn only_what_changed_is_found() {
        let old = vec![0u32; 50];
        assert_eq!(differs(&old, &old, 10), None);
        let mut new = old.clone();
        new[12] = 1;
        new[37] = 1;
        assert_eq!(differs(&old, &new, 10), Some((2, 1, 8, 4)));
        new[0] = 1;
        assert_eq!(differs(&old, &new, 10), Some((0, 0, 8, 4)));
    }
}
