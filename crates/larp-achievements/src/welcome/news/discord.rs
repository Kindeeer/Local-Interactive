//! The news' page about the mod's Discord: what it is for, and the way there.
//! The mod opens no page and goes nowhere by itself: the way is a code for a
//! phone and an address to type in, both of an invitation that never ends.
//! The mod's page on GitHub is named too: it has the link should that one
//! ever change.

use super::*;

/// What one can do there, each with its picture.
const POINTS: [&str; 4] = ["@dc_write", "@dc_talk", "@dc_say", "@dc_photos"];
/// The photos on its banner, of those newer than the pack: the back ones
/// first.
const SHARED: [usize; 3] = [2645, 2670, 2925];
/// The invitation, and where else it is.
const INVITE: &str = "discord.gg/26dbM7gAdu";
const PAGE: &str = "github.com/Kindeeer/Local-Interactive";
/// Discord's own blue, on every theme.
const BLUE: paint::Rgb = [0x58, 0x65, 0xf2];
const LIGHT: paint::Rgb = [0xff, 0xff, 0xff];
/// How what is said of a thing is written.
const SAID: Pen = (18.0, 400);

/// "https://" and [`INVITE`] as a QR code (version 3, level M), a row a
/// number.
const CODE: [u32; 29] = [
    0x1fda377f, 0x10516141, 0x174ee35d, 0x1758105d, 0x1749825d, 0x10414641, 0x1fd5557f, 0x0018ce00,
    0x16eddb4b, 0x071232f1, 0x046165d6, 0x0e96e481, 0x1ae0190c, 0x1a908bc7, 0x1ce34f77, 0x0b8ca3d2,
    0x0f670f9a, 0x0990802e, 0x11de0534, 0x03aa3e34, 0x0fd4affc, 0x0012e51f, 0x1fde9f5a, 0x105e111b,
    0x174f69f5, 0x175c5e3a, 0x175e3425, 0x1048115a, 0x1fd0eb42,
];

/// The edge of Discord's mark in hundredths, 2400 wide.
const MARK: [(u16, u16); 102] = [
    (2032, 437),
    (1913, 387),
    (1792, 345),
    (1669, 311),
    (1543, 285),
    (1535, 289),
    (1525, 309),
    (1514, 330),
    (1503, 351),
    (1493, 373),
    (1483, 394),
    (1475, 414),
    (1382, 403),
    (1290, 396),
    (1199, 393),
    (1107, 396),
    (1016, 403),
    (926, 414),
    (917, 394),
    (907, 373),
    (897, 351),
    (886, 330),
    (875, 309),
    (864, 289),
    (856, 285),
    (730, 311),
    (607, 345),
    (486, 387),
    (368, 437),
    (227, 671),
    (125, 901),
    (55, 1129),
    (14, 1356),
    (0, 1581),
    (10, 1806),
    (13, 1811),
    (115, 1882),
    (216, 1943),
    (316, 1997),
    (416, 2042),
    (514, 2081),
    (612, 2114),
    (621, 2112),
    (643, 2080),
    (665, 2047),
    (686, 2014),
    (706, 1981),
    (725, 1947),
    (743, 1912),
    (739, 1902),
    (707, 1889),
    (675, 1875),
    (644, 1861),
    (613, 1845),
    (582, 1829),
    (552, 1812),
    (551, 1800),
    (557, 1795),
    (564, 1790),
    (570, 1785),
    (576, 1780),
    (582, 1775),
    (588, 1770),
    (596, 1769),
    (795, 1844),
    (997, 1889),
    (1201, 1904),
    (1404, 1889),
    (1605, 1844),
    (1802, 1769),
    (1810, 1770),
    (1816, 1775),
    (1822, 1780),
    (1829, 1785),
    (1835, 1790),
    (1841, 1795),
    (1847, 1800),
    (1847, 1812),
    (1801, 1838),
    (1755, 1861),
    (1708, 1882),
    (1659, 1901),
    (1655, 1912),
    (1674, 1947),
    (1693, 1981),
    (1713, 2014),
    (1734, 2047),
    (1756, 2080),
    (1778, 2111),
    (1786, 2114),
    (1885, 2081),
    (1983, 2042),
    (2083, 1997),
    (2183, 1943),
    (2284, 1882),
    (2387, 1811),
    (2390, 1806),
    (2400, 1553),
    (2380, 1310),
    (2333, 1078),
    (2258, 856),
    (2159, 643),
];
/// The middles of its eyes, and how far they reach.
const EYES: [(f32, f32); 2] = [(802.0, 1291.0), (1599.5, 1291.0)];
const EYE: (f32, f32) = (215.7, 241.9);

/// The mark `wide` pixels wide with its middle at `(cx, cy)`, its eyes as
/// what is `under` it.
fn mark(
    cv: &mut paint::Canvas,
    (cx, cy): (f32, f32),
    wide: f32,
    rgb: paint::Rgb,
    under: paint::Rgb,
) {
    let one = wide / 2400.0;
    let at = |x: f32, y: f32| (cx + (x - 1200.0) * one, cy + (y - 1200.0) * one);
    let edge: Vec<(f32, f32)> = MARK
        .iter()
        .map(|&(x, y)| at(f32::from(x), f32::from(y)))
        .collect();
    cv.polygon(&edge, rgb);
    for (x, y) in EYES {
        let eye: Vec<(f32, f32)> = (0..40)
            .map(|i| {
                let t = i as f32 / 40.0 * std::f32::consts::TAU;
                at(x + EYE.0 * t.cos(), y + EYE.1 * t.sin())
            })
            .collect();
        cv.polygon(&eye, under);
    }
}

pub(super) fn draw(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area) -> Option<()> {
    let gap = 16.0;
    let (first, last) = (y0 + 272.0, y1 - 242.0);
    banner(s, d, [x0, y0, x1, first])?;
    let wide = (x1 - x0 - 3.0 * gap) / 4.0;
    for (i, key) in POINTS.into_iter().enumerate() {
        let x = x0 + i as f32 * (wide + gap);
        point(s, d, [x, first + gap, x + wide, last - gap], (i, key));
    }
    way(s, d, [x0, last, x1, y1]);
    Some(())
}

/// The mark, what it is, and some photos as they were shared.
fn banner(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area) -> Option<()> {
    let k = s.k;
    let (w, h) = (((x1 - x0) * k).round(), ((y1 - y0) * k).round());
    let mut cv = paint::Canvas::new(w as u32, h as u32)?;
    // Darker to the right, with the mark again, large and faint.
    let dark = paint::mix(BLUE, [0x1c, 0x1f, 0x5e], 0.62);
    let across = cv.w as usize;
    for (i, p) in cv.words().iter_mut().enumerate() {
        let t = (i % across) as f32 / w * 0.75 + (i / across) as f32 / h * 0.25;
        let [r, g, b] = paint::mix(BLUE, dark, t);
        *p = u32::from_le_bytes([b, g, r, 0]);
    }
    let faint = paint::mix(BLUE, dark, 0.72);
    let lighter = paint::mix(faint, LIGHT, 0.07);
    mark(&mut cv, (w * 0.81, h * 0.56), 660.0 * k, lighter, faint);
    let size = (318.0 * k, 179.0 * k);
    let edge = 5.0 * k;
    let places = [(1000.0, 18.0), (1304.0, 42.0), (1140.0, 74.0)];
    for (photo, (x, y)) in SHARED.into_iter().zip(places) {
        let (x, y) = (w - (1656.0 - x) * k, y * k);
        let (x2, y2) = (x + size.0, y + size.1);
        cv.shadow(x, y + 4.0 * k, x2, y2 + 4.0 * k, 14.0 * k, 16.0 * k, 0.45);
        cv.rounded(x, y, x2, y2, 14.0 * k, LIGHT);
        let px = ((size.0 - edge * 2.0) as u32, (size.1 - edge * 2.0) as u32);
        let of = map_page::newer_photo(photo)?.covering(px.0 as f32 / px.1 as f32);
        cv.lay(x + edge, y + edge, px, &of.resized(px.0, px.1), 10.0 * k);
    }
    // Somebody liked the one in front.
    let (x, y) = (w - (1656.0 - 1458.0) * k, 253.0 * k);
    cv.shadow(
        x - 24.0 * k,
        y - 24.0 * k,
        x + 24.0 * k,
        y + 24.0 * k,
        24.0 * k,
        10.0 * k,
        0.4,
    );
    cv.disc(x, y - 10.0 * k, 25.0 * k, LIGHT);
    heart(&mut cv, (x, y - 10.0 * k), 13.0 * k, [0xf2, 0x3f, 0x5d]);
    s.c.lay(x0 * k, y0 * k, (cv.w, cv.h), cv.words(), 14.0 * k);

    let (name, about) = checklist::text(d.config.lang, "@n_discord");
    let cy = (y0 + y1) / 2.0;
    s.area([x0 + 44.0, cy - 76.0, x0 + 196.0, cy + 76.0], 38.0, LIGHT);
    mark(
        &mut s.c,
        ((x0 + 120.0) * k, (cy + 0.5) * k),
        104.0 * k,
        BLUE,
        LIGHT,
    );
    let (x, room) = (x0 + 230.0, 736.0);
    let (t, pen) = s.fit(name, (46.0, 700), room);
    let rows = rows_of(s, d.config.lang, about, (21.0, 400), room);
    let high = 62.0 + rows.len() as f32 * 30.0;
    if rows.len() > 3 {
        s.cut.push(about.to_owned());
    }
    let mut y = cy - high / 2.0;
    s.text(x, y - 6.0, &t, pen, LIGHT);
    y += 62.0;
    for row in rows.iter().take(3) {
        s.text(x, y, row, (21.0, 400), paint::mix(BLUE, LIGHT, 0.88));
        y += 30.0;
    }
    Some(())
}

/// One thing to do there.
fn point(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area, (i, key): (usize, &'static str)) {
    let k = s.k;
    s.area([x0, y0, x1, y1], 12.0, pal().card);
    let accent = accent_of(&d.config);
    let side = 24.0;
    let (cx, cy) = (x0 + side + 29.0, y0 + 22.0 + 29.0);
    let tile = paint::mix(pal().card, accent, 0.2);
    s.area([cx - 29.0, cy - 29.0, cx + 29.0, cy + 29.0], 16.0, tile);
    sign(&mut s.c, i, (cx * k, cy * k), k, accent, tile);
    let (name, about) = checklist::text(d.config.lang, key);
    let room = x1 - x0 - side * 2.0;
    let (t, pen) = s.fit(name, (21.0, 600), room);
    s.text(x0 + side, cy + 40.0, &t, pen, pal().white);
    let rows = rows_of(s, d.config.lang, about, SAID, room);
    if rows.len() > 3 {
        s.cut.push(about.to_owned());
    }
    for (n, row) in rows.iter().take(3).enumerate() {
        let y = cy + 73.0 + n as f32 * 25.0;
        s.text(x0 + side, y, row, SAID, pal().muted);
    }
}

/// The pictures of [`POINTS`], within 40 units about `(x, y)`.
fn sign(
    cv: &mut paint::Canvas,
    i: usize,
    (x, y): (f32, f32),
    k: f32,
    rgb: paint::Rgb,
    under: paint::Rgb,
) {
    let t = 3.2 * k;
    let at = |dx: f32, dy: f32| (x + dx * k, y + dy * k);
    match i {
        // A letter.
        0 => {
            let ((x0, y0), (x1, y1)) = (at(-17.0, -12.0), at(17.0, 12.0));
            cv.rounded(x0, y0, x1, y1, 4.5 * k, rgb);
            cv.line(at(-14.0, -8.0), at(0.0, 3.0), t, under);
            cv.line(at(0.0, 3.0), at(14.0, -8.0), t, under);
        }
        // Two who talk.
        1 => {
            let bubble = |cv: &mut paint::Canvas, (l, t, r, b): (f32, f32, f32, f32), by, rgb| {
                let ((x0, y0), (x1, y1)) = (at(l - by, t - by), at(r + by, b + by));
                cv.rounded(x0, y0, x1, y1, (7.0 + by) * k, rgb);
            };
            bubble(cv, (-18.0, -15.0, 8.0, 3.0), 0.0, rgb);
            cv.polygon(&[at(-13.0, 1.0), at(-13.0, 10.0), at(-4.0, 1.0)], rgb);
            bubble(cv, (-4.0, -4.0, 18.0, 12.0), 2.5, under);
            bubble(cv, (-4.0, -4.0, 18.0, 12.0), 0.0, rgb);
            cv.polygon(&[at(13.0, 10.0), at(13.0, 18.0), at(5.0, 10.0)], rgb);
        }
        // What fits and what does not.
        2 => {
            cv.line(at(-18.0, 1.0), at(-12.0, 8.0), t * 1.25, rgb);
            cv.line(at(-12.0, 8.0), at(-1.0, -8.0), t * 1.25, rgb);
            cv.line(at(6.0, -6.0), at(18.0, 7.0), t * 1.25, rgb);
            cv.line(at(18.0, -6.0), at(6.0, 7.0), t * 1.25, rgb);
        }
        // A photo.
        _ => {
            let ((x0, y0), (x1, y1)) = (at(-18.0, -14.0), at(18.0, 14.0));
            cv.rounded(x0, y0, x1, y1, 5.0 * k, rgb);
            let (sx, sy) = at(9.0, -6.0);
            cv.disc(sx, sy, 3.6 * k, under);
            let hills = [at(-15.0, 11.0), at(-5.0, -4.0), at(5.0, 11.0)];
            cv.polygon(&hills, under);
            cv.polygon(&[at(1.0, 11.0), at(8.0, 1.0), at(15.0, 11.0)], under);
        }
    }
}

/// The way there: the code and the address, and where else the link is.
fn way(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area) {
    let (lang, k) = (d.config.lang, s.k);
    s.area([x0, y0, x1, y1], 12.0, pal().card);
    // The code: dark on white with a white edge, or phones do not read it,
    // each of its squares the same whole number of pixels.
    let side = y1 - y0 - 20.0;
    let (cx, cy) = (x0 + 10.0 + side / 2.0, (y0 + y1) / 2.0);
    let half = side / 2.0;
    s.area([cx - half, cy - half, cx + half, cy + half], 9.0, LIGHT);
    let n = CODE.len() as f32;
    let one = (side * k / (n + 8.0)).floor().max(1.0);
    let left = (cx * k - one * n / 2.0).round();
    let top = (cy * k - one * n / 2.0).round();
    for (y, row) in CODE.into_iter().enumerate() {
        for x in 0..CODE.len() {
            if row >> (CODE.len() - 1 - x) & 1 == 1 {
                let (x, y) = (left + x as f32 * one, top + y as f32 * one);
                s.c.rect(x, y, x + one, y + one, [0, 0, 0]);
            }
        }
    }
    // The two addresses, side by side.
    let x = x0 + side + 44.0;
    s.text(
        x,
        y0 + 34.0,
        word(lang, "@dc_way"),
        (24.0, 600),
        pal().white,
    );
    let half = (x1 - 30.0 - x - 40.0) / 2.0;
    let y = y0 + 92.0;
    for (i, key) in ["@dc_scan", "@dc_also"].into_iter().enumerate() {
        let (left, room) = (x + i as f32 * (half + 40.0), half);
        let rows = rows_of(s, lang, word(lang, key), SAID, room);
        if rows.len() > 2 {
            s.cut.push(word(lang, key).to_owned());
        }
        for (n, row) in rows.iter().take(2).enumerate() {
            s.text(left, y + 1.0 + n as f32 * 25.0, row, SAID, pal().white);
        }
        let y = y + 1.0 + rows.len().min(2) as f32 * 25.0 + 12.0;
        if i == 0 {
            let (t, pen) = s.fit(INVITE, (21.0, 600), room - 72.0);
            let wide = s.wide(&t, pen);
            s.area([left, y, left + wide + 72.0, y + 40.0], 9.0, BLUE);
            let eye = ((left + 29.0) * k, (y + 20.0) * k);
            mark(&mut s.c, eye, 27.0 * k, LIGHT, BLUE);
            s.line((left + 52.0, y + 20.0), &t, pen, LIGHT, wide + 2.0);
        } else {
            let (t, pen) = s.fit(PAGE, (21.0, 600), room - 32.0);
            let wide = s.wide(&t, pen);
            s.area([left, y, left + wide + 32.0, y + 40.0], 9.0, pal().tile);
            s.line((left + 16.0, y + 20.0), &t, pen, pal().white, wide + 2.0);
        }
    }
}
