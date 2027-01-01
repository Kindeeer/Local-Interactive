//! What [`super::Canvas`] draws on where there is no GDI: plain memory, its
//! text painted from the system's font files (`letters`).

use super::{Font, Rgb, letters};

/// Where a line's letters stand, from its top, in their height: as the
/// typeface the page was made with (Segoe UI) has it, whatever the font.
const STANDS: f32 = 1.079;

pub(super) struct Surface {
    px: Vec<u32>,
    w: u32,
    h: u32,
}

/// The only typeface there is by name is the first one found.
pub(super) fn installed(_name: &str) -> bool {
    false
}

impl Surface {
    pub(super) fn new(w: u32, h: u32) -> Option<Surface> {
        if !letters::any() {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("achievements: no font was found on this system"));
        }
        Some(Surface {
            px: vec![0; w as usize * h as usize],
            w,
            h,
        })
    }

    /// The pixels, BGRA.
    pub(super) fn px(&mut self) -> &mut [u8] {
        let n = self.px.len() * 4;
        // SAFETY: the same memory, four bytes for each number, ours alone
        // while it is lent.
        unsafe { std::slice::from_raw_parts_mut(self.px.as_mut_ptr().cast(), n) }
    }

    /// The pixels, 0x00RRGGBB each, row by row.
    pub(super) fn words(&mut self) -> &mut [u32] {
        &mut self.px
    }

    pub(super) fn width(&mut self, text: &str, f: Font) -> f32 {
        text.chars().map(|c| letters::far(c, f.1, f.2)).sum()
    }

    pub(super) fn text(&mut self, x: f32, top: f32, text: &str, f: Font, rgb: Rgb) {
        let mut pen = x.round();
        let stands = (top.round() + (STANDS * f.1 as f32).round()) as i32;
        for c in text.chars() {
            if pen >= self.w as f32 {
                break;
            }
            // To the nearest quarter of a pixel.
            let quarters = (pen * 4.0).round() as i32;
            let (at, part) = (quarters.div_euclid(4), quarters.rem_euclid(4) as u8);
            if let Some(p) = letters::painted(c, f.1, f.2, part) {
                for (row, cover) in p.cover.chunks_exact(p.w).enumerate() {
                    let y = stands + p.top + row as i32;
                    if y < 0 || y >= self.h as i32 {
                        continue;
                    }
                    let line = (y as u32 * self.w) as usize;
                    for (col, &a) in cover.iter().enumerate() {
                        let x = at + p.left + col as i32;
                        if a == 0 || x < 0 || x >= self.w as i32 {
                            continue;
                        }
                        let to = &mut self.px[line + x as usize];
                        let [b, g, r, _] = to.to_le_bytes();
                        let over = |under: u8, c: u8| {
                            let (under, c, a) = (u32::from(under), u32::from(c), u32::from(a));
                            ((under * (255 - a) + c * a + 127) / 255) as u8
                        };
                        *to = u32::from_le_bytes([over(b, rgb[2]), over(g, rgb[1]), over(r, rgb[0]), 0]);
                    }
                }
            }
            pen += letters::far(c, f.1, f.2);
        }
    }
}

/// (No pictures of the game are taken here: `Host::photographs`.)
#[cfg(not(windows))]
pub(crate) fn write_jpeg(_: &std::path::Path, _: (u32, u32), _: &[u8]) -> bool {
    false
}
