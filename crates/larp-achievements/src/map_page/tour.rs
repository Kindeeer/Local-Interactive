//! The map and the minimap of the game as the tutorial shows them, made up:
//! our ground in place of the game's, with the pins, the card and the filter
//! as they are there.

use super::beside::card_about;
use super::*;
use crate::Config;

/// The pictures the tutorial shows: the mod's own map, the game's and its
/// minimap, each `wide` by `high` pixels.
pub(crate) struct Tour {
    pub(crate) page: Vec<u32>,
    pub(crate) game: Vec<u32>,
    pub(crate) mini: Vec<u32>,
}

/// What they are painted for: the sizes of the maps and of the minimap,
/// whether that has our places, the look, the words, the buttons and what
/// the filter shows.
#[derive(PartialEq)]
struct Of {
    sizes: [(u32, u32); 2],
    on_mini: bool,
    /// Whether the game has the way to a place chosen.
    mark: bool,
    look: (crate::Palette, Rgb, Lang),
    device: Device,
    filter: (Vec<usize>, bool, u64),
}

/// Those painted last: moving on the page paints none anew.
static KEPT: Mutex<Option<(Of, Arc<Tour>)>> = Mutex::new(None);

pub(super) fn let_go() {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *NEWS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *NEWEST.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The pictures of what is new, and what they are painted for.
type News = ([(u32, u32); 2], Lang, Device, Arc<[Vec<u32>; 4]>);
static NEWS: Mutex<Option<News>> = Mutex::new(None);

/// The game's map, its minimap and the cross at a place, each as large as
/// the first of `sizes`, and the map's filter as the second.
pub(crate) fn news(c: &Config, sizes: [(u32, u32); 2]) -> Option<Arc<[Vec<u32>; 4]>> {
    let device = crate::device_now();
    let mut kept = NEWS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((s, l, d, shown)) = &*kept
        && (*s, *l, *d) == (sizes, c.lang, device)
    {
        return Some(shown.clone());
    }
    let k = sizes[0].1 as f32 / 1080.0;
    let shown = Arc::new([
        tour_map(c, sizes[0], k * 1.5, false)?.words().to_vec(),
        tour_minimap(sizes[0], sizes[0].1 as f32 / 170.0, (true, true))?
            .words()
            .to_vec(),
        cross(sizes[0], k * 3.4)?.words().to_vec(),
        filter(c, sizes[1], sizes[1].1 as f32 / 330.0)?
            .words()
            .to_vec(),
    ]);
    *kept = Some((sizes, c.lang, device, shown.clone()));
    Some(shown)
}

/// The pictures of what is newest, and what they are painted for.
type Newest = ((u32, u32), Lang, Device, Arc<[Vec<u32>; 2]>);
static NEWEST: Mutex<Option<Newest>> = Mutex::new(None);

/// A place pointed at on the game's map, with its buttons, and its details
/// there, both `size` large.
pub(crate) fn news_newest(c: &Config, size: (u32, u32)) -> Option<Arc<[Vec<u32>; 2]>> {
    let device = crate::device_now();
    let mut kept = NEWEST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((s, l, d, shown)) = &*kept
        && (*s, *l, *d) == (size, c.lang, device)
    {
        return Some(shown.clone());
    }
    let shown = Arc::new([
        over_the_map(c, size, false)?.words().to_vec(),
        over_the_map(c, size, true)?.words().to_vec(),
    ]);
    *kept = Some((size, c.lang, device, shown.clone()));
    Some(shown)
}

/// A place's card on the game's map under its sign, or its details over it.
fn over_the_map(c: &Config, (w, h): (u32, u32), details: bool) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let place = chosen()?;
    let p = &map::data().places[place];
    let of = super::details::painted_card();
    let room = (w as f32, h as f32);
    let k = room.1 / 600.0;
    let area = (w as i32, h as i32);
    let look = look_at(
        &mut cv,
        (p.x, p.y + if details { 0.0 } else { -170.0 }),
        0.75 / k,
    );
    signs_on(&mut cv, &look, 17.0 * k, 0.0);
    if details {
        super::details::darker(cv.words());
        let k = (room.0 - 24.0 * k) / 900.0;
        let (card, _) = super::details::details_card(c, &of, (place, 0), k)?;
        let at = ((area.0 - card.w) / 2, (area.1 - card.h) / 2);
        card.lay(cv.words(), area, at);
        return Some(cv);
    }
    let (x, y) = look.at(p.x, p.y);
    let around = 30.0 * k;
    cv.disc(x, y, around, DARK);
    for (t, rgb) in [(8.0, DARK), (4.0, [0xff; 3])] {
        cv.ring(x, y, around, t * k, rgb);
    }
    let layer = &map::data().layers[p.layer];
    sign(
        &mut cv,
        (x, y),
        20.0 * k,
        layer.icon,
        Style::of(place),
        false,
    );
    let card = card_about(c, &of, place, k)?;
    let at = ((area.0 - card.w) / 2, (y + around + 14.0 * k) as i32);
    card.lay(cv.words(), area, at);
    Some(cv)
}

/// The cross on its way to a place's sign: where it was, and where it is.
fn cross((w, h): (u32, u32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let place = chosen()?;
    let p = &map::data().places[place];
    let look = look_at(&mut cv, (p.x - 14.0, p.y - 8.0), 0.5 / k);
    signs_on(&mut cv, &look, 21.0 * k, 90.0 * k);
    let (x, y) = look.at(p.x, p.y);
    let from = (x - 118.0 * k, y + 52.0 * k);
    for i in 2..6u8 {
        let t = f32::from(i) / 6.0;
        let at = (
            from.0 + (x - from.0) * t * 0.84,
            from.1 + (y - from.1) * t * 0.84,
        );
        cv.disc(at.0, at.1, 5.0 * k, DARK);
        cv.disc(at.0, at.1, 3.2 * k, [0xff; 3]);
    }
    for (at, around, rgb) in [
        (from, 20.0 * k, mix(DARK, [0xff; 3], 0.6)),
        ((x, y), 36.0 * k, [0xff; 3]),
    ] {
        cv.ring(at.0, at.1, around, 7.0 * k, DARK);
        cv.ring(at.0, at.1, around, 4.0 * k, rgb);
    }
    let layer = &map::data().layers[p.layer];
    let style = Style::of(place);
    sign(&mut cv, (x, y), 24.0 * k, layer.icon, style, false);
    Some(cv)
}

/// The filter on the game's map: its sign, and it open under it.
fn filter(c: &Config, (w, h): (u32, u32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    let look = look_at(&mut cv, (p.x + 90.0, p.y), 1.0 / k);
    signs_on(&mut cv, &look, 14.0 * k, 0.0);
    let mut sign = super::beside::shut_canvas(c, crate::device_now(), k)?;
    let size = (sign.w, sign.h);
    cv.lay(16.0 * k, 16.0 * k, size, sign.words(), 0.0);
    let (mut open, r) = filter_sample(c, k)?;
    let size = (open.w, open.h);
    cv.lay(16.0 * k, 66.0 * k, size, open.words(), r);
    Some(cv)
}

/// The maps `size` large and the minimap `mini` large.
pub(crate) fn tour(c: &Config, size: (u32, u32), mini: (u32, u32)) -> Option<Arc<Tour>> {
    let of = Of {
        sizes: [size, mini],
        on_mini: c.on_minimap(),
        mark: c.mark,
        look: (pal(), accent_of(c), c.lang),
        device: crate::device_now(),
        filter: map::over_for(),
    };
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((had, tour)) = &*kept
        && *had == of
    {
        return Some(tour.clone());
    }
    let k = size.1 as f32 / 1080.0;
    let tour = Arc::new(Tour {
        page: tour_page(c, size, k)?.words().to_vec(),
        game: tour_map(c, size, k, true)?.words().to_vec(),
        mini: tour_minimap(mini, mini.1 as f32 / 150.0, (of.on_mini, of.mark))?
            .words()
            .to_vec(),
    });
    *kept = Some((of, tour.clone()));
    Some(tour)
}

/// What is looked at: a place that is to be found.
const CHOSEN: &str = "flamingos";

/// The place under the cross, the same each time.
fn chosen() -> Option<usize> {
    let d = map::data();
    let layer = d.layers.iter().find(|l| l.key == CHOSEN)?;
    // (In the city, where there is the most around it.)
    let near = |i: &usize| {
        let p = &d.places[*i];
        (p.x - 1_250.0).hypot(p.y - -300.0) as i32
    };
    layer.places.clone().min_by_key(near)
}

/// The signs of what is to be found around, none over another nor within
/// `free` of the middle; `r` large.
fn signs_on(c: &mut Canvas, look: &Look, r: f32, free: f32) {
    let d = map::data();
    let mut taken = vec![((look.w / 2.0, look.h / 2.0), free)];
    let kinds = (d.layers.iter().enumerate()).filter(|&(l, of)| of.ticks && !map::games_own(l));
    let mut all: Vec<usize> = kinds.flat_map(|(_, of)| of.places.clone()).collect();
    // (Mixed, the same each time: not all of the first kind.)
    all.sort_by_key(|&i| (i as u32).wrapping_mul(0x9e37_79b1));
    for i in all {
        let p = &d.places[i];
        let (x, y) = look.at(p.x, p.y);
        let out = x < -r || y < -r || x > look.w + r || y > look.h + r;
        let near = |&((a, b), far): &((f32, f32), f32)| (x - a).hypot(y - b) < far;
        if out || taken.iter().any(near) || map::secret(i) {
            continue;
        }
        taken.push(((x, y), 2.6 * r));
        sign(c, (x, y), r, d.layers[p.layer].icon, Style::of(i), false);
    }
}

/// The view of a picture `w` by `h`, `at` in its middle, `mpp` metres a
/// pixel.
fn look_at(c: &mut Canvas, (x, y): (f32, f32), mpp: f32) -> Look {
    let look = Look {
        w: c.w as f32,
        h: c.h as f32,
        view: View { x, y, m: mpp },
        mpp,
    };
    let w = c.w as usize;
    ground(c.words(), w, &look);
    look
}

/// The game's map on a screen `w` by `h` pixels, `k` of a screen of 1080
/// rows: with our places on it, the card about the one under the cross and
/// the filter beside it (`with` it).
fn tour_map(c: &Config, (w, h): (u32, u32), k: f32, with: bool) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let place = chosen()?;
    let p = &map::data().places[place];
    let look = look_at(&mut cv, (p.x, p.y), 0.75 / k);
    let (mx, my) = (look.w / 2.0, look.h / 2.0);
    signs_on(&mut cv, &look, 21.0 * k, 62.0 * k);
    // The cross, drawn to the place's sign.
    let around = 44.0 * k;
    for (t, rgb) in [(9.0, DARK), (5.0, [0xff; 3])] {
        cv.ring(mx, my, around, t * k, rgb);
    }
    let layer = &map::data().layers[p.layer];
    sign(
        &mut cv,
        (mx, my),
        27.0 * k,
        layer.icon,
        Style::of(place),
        false,
    );
    let card = card_about(c, &super::details::painted_of(), place, k * 1.25)?;
    let at = (
        (mx + around + 28.0 * k).round() as i32,
        (my - card.h as f32 / 2.0).round() as i32,
    );
    card.lay(cv.words(), (w as i32, h as i32), at);
    if !with {
        return Some(cv);
    }
    let (mut filter, r) = filter_sample(c, k * 1.25)?;
    let size = (filter.w, filter.h);
    let top = (look.h - size.1 as f32) / 2.0;
    cv.lay(48.0 * k, top, size, filter.words(), r);
    Some(cv)
}

/// The game's minimap, `w` by `h` pixels, `k` of its size on a screen of
/// 1080 rows; with our places on it when they are, and the game's way to
/// one when it is given there.
fn tour_minimap((w, h): (u32, u32), k: f32, (on, mark): (bool, bool)) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    let look = look_at(&mut cv, (p.x + 60.0, p.y - 40.0), 1.3 / k);
    if mark {
        way(&mut cv, &look, k);
    }
    if on {
        signs_on(&mut cv, &look, 13.0 * k, 34.0 * k);
    }
    let me = crate::Here {
        x: look.view.x,
        y: look.view.y,
        z: 0.0,
        ahead: (0.5, 0.86),
    };
    player(&mut cv, &me, &look, 0.8 * k);
    Some(cv)
}

/// Along the streets, from the middle of the minimap: metres east and north.
const WAY: [(f32, f32); 3] = [(0.0, 0.0), (1.0, -71.0), (97.0, -81.0)];

/// The way the game draws to where it is told to go, and its mark there.
fn way(cv: &mut Canvas, look: &Look, k: f32) {
    let at = |(x, y): (f32, f32)| look.at(look.view.x + x, look.view.y + y);
    let to: Vec<_> = WAY.into_iter().map(at).collect();
    for (t, rgb) in [(8.0, DARK), (5.5, WAY_RGB)] {
        for p in to.windows(2) {
            cv.line(p[0], p[1], t * k, rgb);
        }
        for p in &to {
            cv.disc(p.0, p.1, t * k / 2.0, rgb);
        }
    }
    if let Some(&(x, y)) = to.last() {
        cv.disc(x, y, 9.0 * k, DARK);
        cv.disc(x, y, 7.5 * k, [0xff; 3]);
        cv.disc(x, y, 5.0 * k, WAY_RGB);
    }
}

const WAY_RGB: Rgb = [0xff, 0x6f, 0xa8];

/// The mod's own map on a screen `w` by `h` pixels, `k` of a screen of 1080
/// rows: the page with its rows at the left and all of Leonida beside.
fn tour_page(c: &Config, (w, h): (u32, u32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    cv.fill(pal().page);
    let accent = accent_of(c);
    let (fw, fh, m) = (w as f32, h as f32, 48.0 * k);
    // Its title and its tabs.
    let lit = mix(pal().page, pal().white, 0.7);
    cv.rounded(m, 44.0 * k, m + 420.0 * k, 78.0 * k, 17.0 * k, lit);
    for i in 0..6u8 {
        let x = m + f32::from(i) * 176.0 * k;
        let rgb = if i == 5 { accent } else { pal().tile };
        cv.rounded(x, 116.0 * k, x + 156.0 * k, 164.0 * k, 24.0 * k, rgb);
    }
    // The kinds, each with its sign.
    let (top, end, high) = (200.0 * k, fw * 0.36, 78.0 * k);
    let kinds = (map::data().layers.iter()).filter(|l| l.ticks && !l.service());
    for (i, layer) in kinds.enumerate() {
        let y = top + i as f32 * (high + 12.0 * k);
        if y + high > fh - m {
            break;
        }
        let cy = y + high / 2.0;
        cv.rounded(m, y, end, y + high, 12.0 * k, pal().card);
        let r = 25.0 * k;
        sign(
            &mut cv,
            (m + 48.0 * k, cy),
            r,
            layer.icon,
            Style::of_layer(layer),
            false,
        );
        let long = [0.62, 0.45, 0.7, 0.52][i % 4];
        let (x, room) = (m + 96.0 * k, end - m - 150.0 * k);
        cv.rounded(x, cy - 9.0 * k, x + room * long, cy + 9.0 * k, 9.0 * k, lit);
    }
    // Leonida.
    let (x0, y0) = (end + 32.0 * k, top);
    let (mw, mh) = ((fw - m - x0).round() as u32, (fh - m - y0).round() as u32);
    let mut map = Canvas::new(mw, mh)?;
    let all = View::ALL;
    let look = look_at(&mut map, (all.x, all.y), all.m / k * 0.82);
    signs_on(&mut map, &look, 22.0 * k, 0.0);
    cv.lay(x0, y0, (mw, mh), map.words(), 14.0 * k);
    Some(cv)
}
