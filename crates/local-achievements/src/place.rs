//! Where what the mod shows goes over the game, and its pixels as what
//! shows them wants them.

use larp_achievements as page;
use page::Image;

/// An image's pixel at `i` as premultiplied BGRA: where its mask has it,
/// as opaque as its alpha says (wholly, without one); clear elsewhere.
pub(crate) fn bgra(image: &Image, i: usize) -> u32 {
    if image.mask.as_ref().is_some_and(|m| !m[i]) {
        return 0;
    }
    let [r, g, b] = image.pixels[i];
    let px = 0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    match image.alpha.as_ref().map(|a| u32::from(a[i])) {
        Some(a) if a < 255 => premultiplied(px, a),
        _ => px,
    }
}

/// `px` (opaque or empty) at `alpha` of 255, premultiplied as the layered
/// window wants it.
pub(crate) fn premultiplied(px: u32, alpha: u32) -> u32 {
    let a = (px >> 24) * alpha / 255;
    let ch = |shift: u32| ((px >> shift) & 0xFF) * alpha / 255;
    a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// Where the notice's window goes in a game of `w` x `h`: its place and
/// size (as far as the game's edge it slides to, the same all along), and
/// where the notice is in it at `slide`.
pub(crate) struct Place {
    pub(crate) window: (u32, u32, u32, u32),
    pub(crate) at: (i64, i64),
}

/// At the corner or side `anchor`, or at the player's own `spot` (from
/// where it slides in from the nearer side, left or right).
pub(crate) fn toast_place(
    anchor: u8,
    spot: Option<(u16, u16)>,
    slide: u32,
    (iw, ih): (u32, u32),
    (w, h): (u32, u32),
) -> Option<Place> {
    let inset = (28 * h).div_ceil(1080);
    if iw + inset > w || ih + inset > h {
        return None;
    }
    let gone = i64::from(page::SLIDE_GONE);
    let slide = i64::from(slide).min(gone);
    // Rounded up, so that gone is gone.
    let off = |span: u32| (i64::from(span) * slide + gone - 1) / gone;
    if let Some(spot) = spot {
        let (x, y) = page::spot_place(spot, (iw, ih), (w, h));
        return Some(if x + iw / 2 >= w / 2 {
            let wide = w - x;
            Place {
                window: (x, y, wide, ih),
                at: (off(wide), 0),
            }
        } else {
            let wide = x + iw;
            Place {
                window: (0, y, wide, ih),
                at: (i64::from(x) - off(wide), 0),
            }
        });
    }
    // From the edge it is nearest to; in the middle, from the top or bottom.
    let (x, y) = page::notice_place((iw, ih), (w, h), anchor);
    let (wide, down, up) = (x + iw, y + ih, h - y);
    Some(if x == (w - iw) / 2 {
        if y < h / 2 {
            Place {
                window: (x, 0, iw, down),
                at: (0, i64::from(y) - off(down)),
            }
        } else {
            Place {
                window: (x, y, iw, up),
                at: (0, off(up)),
            }
        }
    } else if x < w / 2 {
        Place {
            window: (0, y, wide, ih),
            at: (i64::from(x) - off(wide), 0),
        }
    } else {
        Place {
            window: (x, y, w - x, ih),
            at: (off(w - x), 0),
        }
    })
}

/// Where the arrow's top goes: `top` from the top, or `gap` under a notice
/// reaching `low` down, while that leaves it on the game's upper half.
pub(crate) fn guide_top(top: u32, gap: u32, low: u32, ih: u32, h: u32) -> u32 {
    let under = low + gap;
    if low > 0 && under + ih <= h / 2 {
        under.max(top)
    } else {
        top
    }
}
