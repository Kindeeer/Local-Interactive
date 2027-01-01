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
    /// Both maps have one filter: else the mod's shows other kinds.
    same: bool,
    /// Whether the game has the way to a place chosen.
    mark: bool,
    look: (crate::Palette, Rgb, Lang),
    device: Device,
    filter: map::Over,
}

/// Those painted last: moving on the page paints none anew.
static KEPT: Mutex<Option<(Of, Arc<Tour>)>> = Mutex::new(None);

pub(super) fn let_go() {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *NEWS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *NEWEST.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *ICONS.lock().unwrap_or_else(PoisonError::into_inner) = None;
    *EXTRAS.lock().unwrap_or_else(PoisonError::into_inner) = None;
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
    gui::lay(&mut cv, (16.0 * k, 66.0 * k), &mut open, r, k);
    Some(cv)
}

/// The maps `size` large and the minimap `mini` large.
pub(crate) fn tour(c: &Config, size: (u32, u32), mini: (u32, u32)) -> Option<Arc<Tour>> {
    let of = Of {
        sizes: [size, mini],
        on_mini: c.on_minimap(),
        same: c.same_filter,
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
pub(super) fn chosen() -> Option<usize> {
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
pub(super) fn signs_on(c: &mut Canvas, look: &Look, r: f32, free: f32) {
    signs_of(c, look, r, free, |_| true);
}

/// The same, of the layers that `shows` only.
fn signs_of(c: &mut Canvas, look: &Look, r: f32, free: f32, shows: impl Fn(usize) -> bool) {
    let d = map::data();
    for (i, at) in spread(look, r, free, shows) {
        let icon = d.layers[d.places[i].layer].icon;
        sign(c, at, r, icon, Style::of(i), false);
    }
}

/// Those places, and where they are.
pub(super) fn spread(
    look: &Look,
    r: f32,
    free: f32,
    shows: impl Fn(usize) -> bool,
) -> Vec<(usize, (f32, f32))> {
    let d = map::data();
    let mut found = Vec::new();
    let mut taken = vec![((look.w / 2.0, look.h / 2.0), free)];
    let kinds =
        (d.layers.iter().enumerate()).filter(|&(l, of)| of.ticks && !map::games_own(l) && shows(l));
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
        found.push((i, (x, y)));
    }
    found
}

/// How the icons look: what they are painted for, and the pictures.
struct Icons {
    of: ([(u32, u32); 2], [u8; 5], IconTheme, bool, Rgb),
    shown: Arc<[Vec<u32>; 2]>,
}
static ICONS: Mutex<Option<Icons>> = Mutex::new(None);

/// The game's map with a tour on it as the first of `size`, and its minimap
/// as `mini`: the icons as large, as opaque and as many as set.
pub(crate) fn icons(c: &Config, size: (u32, u32), mini: (u32, u32)) -> Option<Arc<[Vec<u32>; 2]>> {
    let set = [
        c.icon_size,
        c.icon_opacity,
        c.minimap_most,
        c.tour_length,
        c.search_circle,
    ];
    let of = (
        [size, mini],
        set,
        c.icon_theme,
        c.on_minimap(),
        accent_of(c),
    );
    let mut kept = ICONS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(had) = kept.as_ref().filter(|k| k.of == of) {
        return Some(had.shown.clone());
    }
    let shown = Arc::new([
        icons_map(c, size)?.words().to_vec(),
        icons_minimap(c, mini)?.words().to_vec(),
    ]);
    *kept = Some(Icons {
        of,
        shown: shown.clone(),
    });
    Some(shown)
}

/// Some icons from near, as opaque and in the theme as set, in rows on a
/// piece of the map `w` by `h`; `k` pixels a unit.
pub(crate) fn icons_near(c: &Config, (w, h): (u32, u32), k: f32) -> Option<Vec<u32>> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    look_at(&mut cv, (p.x + 60.0, p.y - 40.0), 1.1 / k);
    // One of each kind that has a tile, as they come.
    let d = map::data();
    let mut had = Vec::new();
    let kinds = d.layers.iter().filter(|l| l.ticks && !l.service());
    let kinds = kinds.filter(|l| {
        let new = !had.contains(&l.icon);
        had.push(l.icon);
        new
    });
    let (fw, fh, step) = (w as f32, h as f32, 88.0 * k);
    let across = (fw / step) as usize;
    let down = ((fh / step) as usize).max(1);
    let one = (fw / across as f32, fh / down as f32);
    for (i, l) in kinds.take(across * down).enumerate() {
        let at = (
            ((i % across) as f32 + 0.5) * one.0,
            ((i / across) as f32 + 0.5) * one.1,
        );
        let looks = Looks::Sign {
            icon: l.icon,
            style: Style::of_layer(l),
            done: false,
            robbed: false,
            cooling: false,
            chosen: true,
            marks: 0,
        };
        let as_set = (c.icon_opacity, c.icon_theme);
        if let Some(p) = pin_at(looks, 27.0 * k, k, accent_of(c), as_set) {
            put(cv.words(), (w as i32, h as i32), at, &p);
        }
    }
    Some(cv.words().to_vec())
}

/// The signs of these four kinds, large, two by two on a piece of the map.
pub(crate) fn kinds_near(
    c: &Config,
    (w, h): (u32, u32),
    k: f32,
    keys: [&str; 4],
) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    look_at(&mut cv, (p.x + 60.0, p.y - 40.0), 1.1 / k);
    for (i, key) in keys.into_iter().enumerate() {
        let l = map::data().layers.iter().find(|l| l.key == key)?;
        let looks = Looks::Sign {
            icon: l.icon,
            style: Style::of_layer(l),
            done: false,
            robbed: false,
            cooling: false,
            chosen: true,
            marks: 0,
        };
        let at = (
            ((i % 2) as f32 + 0.5) / 2.0 * w as f32,
            ((i / 2) as f32 + 0.5) / 2.0 * h as f32,
        );
        let as_set = (c.icon_opacity, c.icon_theme);
        let p = pin_at(looks, 50.0 * k, k, accent_of(c), as_set)?;
        put(cv.words(), (w as i32, h as i32), at, &p);
    }
    Some(cv)
}

/// The pins of these places, as set.
pub(super) fn pins_as_set(cv: &mut Canvas, c: &Config, at: &[(usize, (f32, f32))], r: f32, k: f32) {
    let area = (cv.w as i32, cv.h as i32);
    for &(i, at) in at {
        let place = &map::data().places[i];
        let looks = Looks::Sign {
            icon: place.icon,
            style: Style::of(i),
            done: false,
            robbed: false,
            cooling: false,
            chosen: true,
            marks: u8::from(c.search_circle > 0 && map::circles::sought(place.layer)) * VAGUE,
        };
        if let Some(p) = pin_at(looks, r, k, accent_of(c), (c.icon_opacity, c.icon_theme)) {
            put(cv.words(), area, at, &p);
        }
    }
}

/// What is only looked for is in the middle of its circle, and that on the
/// ground, `line` pixels its line.
fn circled(cv: &mut Canvas, c: &Config, look: &Look, pins: &mut [(usize, (f32, f32))], line: f32) {
    if c.search_circle == 0 {
        return;
    }
    let r = f32::from(c.search_circle);
    let mut all = Vec::new();
    for (i, at) in pins.iter_mut() {
        let p = &map::data().places[*i];
        if map::circles::sought(p.layer) {
            let middle = map::circles::middle(*i, r);
            *at = look.at(middle.0, middle.1);
            all.push((p.icon, middle));
        }
    }
    super::rounds::made_up(cv, look, all.into_iter(), (r, line));
}

fn icons_map(c: &Config, (w, h): (u32, u32)) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    let k = h as f32 / 400.0;
    let look = look_at(&mut cv, (p.x + 60.0, p.y - 40.0), 1.5 / k);
    let r = 14.2 * k * c.icons();
    let mut pins = spread(&look, r, 30.0 * k, |_| true);
    circled(&mut cv, c, &look, &mut pins, 1.8 * k);
    // A tour: from the player to the nearest, and from that to the next.
    let me = (look.w / 2.0, look.h / 2.0);
    let edge = r * 1.5;
    let inside = |&(_, (x, y)): &(usize, (f32, f32))| {
        (edge..look.w - edge).contains(&x) && (edge..look.h - edge).contains(&y)
    };
    let mut left: Vec<(f32, f32)> = pins.iter().filter(|p| inside(p)).map(|p| p.1).collect();
    let mut way = vec![me];
    while way.len() <= c.tour_length.into() {
        let (x, y) = way[way.len() - 1];
        let far = |p: &(f32, f32)| (p.0 - x).hypot(p.1 - y);
        let near = (0..left.len()).min_by(|&a, &b| far(&left[a]).total_cmp(&far(&left[b])));
        let Some(near) = near else {
            break;
        };
        way.push(left.swap_remove(near));
    }
    for (t, rgb) in [(7.0, DARK), (4.0, accent_of(c))] {
        for p in way.windows(2) {
            cv.line(p[0], p[1], t * k, rgb);
        }
        for p in &way {
            cv.disc(p.0, p.1, t * k / 2.0, rgb);
        }
    }
    pins_as_set(&mut cv, c, &pins, r, k);
    let me = crate::Here {
        x: look.view.x,
        y: look.view.y,
        z: 0.0,
        ahead: (0.5, 0.86),
    };
    player(&mut cv, &me, &look, 0.8 * k);
    Some(cv)
}

fn icons_minimap(c: &Config, (w, h): (u32, u32)) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let p = &map::data().places[chosen()?];
    let k = h as f32 / 168.0;
    let look = look_at(&mut cv, (p.x + 60.0, p.y - 40.0), 1.3 / k);
    if c.on_minimap() {
        let r = 12.0 * k * c.icons();
        let mut pins = spread(&look, r, 28.0 * k, |_| true);
        let far = |p: &(usize, (f32, f32))| (p.1.0 - look.w / 2.0).hypot(p.1.1 - look.h / 2.0);
        pins.retain(|&(_, (x, y))| x.min(look.w - x).min(y).min(look.h - y) > r * 0.7);
        pins.sort_by(|a, b| far(a).total_cmp(&far(b)));
        if c.minimap_most != crate::ALL_ICONS {
            pins.truncate(c.minimap_most.into());
        }
        circled(&mut cv, c, &look, &mut pins, 1.3 * k);
        pins_as_set(&mut cv, c, &pins, r, k);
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

/// What else the maps can show: what it is painted for, and the pictures.
struct Extras {
    of: ([(u32, u32); 2], [bool; 6], IconTheme, Lang, Rgb),
    shown: Arc<[Vec<u32>; 2]>,
}
static EXTRAS: Mutex<Option<Extras>> = Mutex::new(None);

/// The mod's own map as the first of `sizes` and a corner of the game's as
/// the second, with what is switched on there; `k` pixels a unit.
pub(crate) fn extras(c: &Config, sizes: [(u32, u32); 2], k: f32) -> Option<Arc<[Vec<u32>; 2]>> {
    let dark = night::night(c);
    let set = [
        dark,
        c.progress_panel,
        c.trail,
        c.shop_visits,
        c.teleport,
        c.own_photos > 0,
    ];
    let of = (sizes, set, c.icon_theme, c.lang, accent_of(c));
    let mut kept = EXTRAS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(had) = kept.as_ref().filter(|k| k.of == of) {
        return Some(had.shown.clone());
    }
    let shown = Arc::new([
        extras_page(c, sizes[0], dark, k)?.words().to_vec(),
        extras_game(c, sizes[1], k)?.words().to_vec(),
    ]);
    *kept = Some(Extras {
        of,
        shown: shown.clone(),
    });
    Some(shown)
}

/// The shops a visit is shown at.
const SHOPS: [&str; 5] = ["guns", "clothes", "food", "fuel", "bars"];

fn extras_page(c: &Config, (w, h): (u32, u32), dark: bool, k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let look = look_as(&mut cv, EXTRAS_AT, 1.9 / k, dark);
    if c.trail {
        trail(&mut cv, &[TRAIL.to_vec()], &look, accent_of(c), 1.3 * k);
    }
    let r = 13.0 * k;
    // (The player where it ends.)
    let (x, y) = TRAIL[TRAIL.len() - 1];
    let me = crate::Here {
        x,
        y,
        z: 0.0,
        ahead: (-0.95, 0.1),
    };
    let mut pins = spread(&look, r, 0.0, |_| true);
    let at = look.at(x, y);
    pins.retain(|p| (p.1.0 - at.0).hypot(p.1.1 - at.1) > 30.0 * k);
    let mut taken: Vec<(f32, f32)> = pins.iter().map(|p| p.1).collect();
    pins_as_set(&mut cv, c, &pins, r, k);
    // Some shops between them, every other one visited.
    let d = map::data();
    let mut n = 0;
    for l in d.layers.iter().filter(|l| SHOPS.contains(&l.key)) {
        for i in l.places.clone() {
            let at = look.at(d.places[i].x, d.places[i].y);
            let out = at.0 < r || at.1 < r || at.0 > look.w - r || at.1 > look.h - r;
            let near = |p: &(f32, f32)| (p.0 - at.0).hypot(p.1 - at.1) < 2.6 * r;
            if out || taken.iter().any(near) {
                continue;
            }
            taken.push(at);
            n += 1;
            let looks = Looks::Sign {
                icon: d.places[i].icon,
                style: Style::of(i),
                done: false,
                robbed: false,
                cooling: false,
                chosen: true,
                marks: marks_of(false, c.shop_visits && n % 2 == 1),
            };
            if let Some(p) = pin_at(looks, r, k, accent_of(c), (100, c.icon_theme)) {
                put(cv.words(), (w as i32, h as i32), at, &p);
            }
        }
    }
    player(&mut cv, &me, &look, 0.9 * k);
    if c.progress_panel
        && let Some((mut p, r)) = panel_sample(c, k)
    {
        gui::lay(&mut cv, (12.0 * k, 12.0 * k), &mut p, r, k);
    }
    if c.teleport {
        let corner = (look.w - 14.0 * k, look.h - 14.0 * k);
        teleport_sample(&mut cv, c, corner, k);
    }
    if c.own_photos > 0 {
        own_photo_sample(&mut cv, c, look.h - 14.0 * k, k);
    }
    Some(cv)
}

/// The photo shown so (of those newer than the pack).
const PHOTO_MINE: usize = 0;

/// The animals `herds_picture` has, and where its map is.
const HERDS_OF: [&str; 5] = [
    "a.alligator_american",
    "a.deer_whitetailed",
    "a.panther_florida",
    "a.flamingo",
    "a.dolphin_shortbeakedcommon",
];
const HERDS_AT: (f32, f32) = (-2_950.0, -5_000.0);

/// Animals as points on the map, as set.
pub(crate) fn herds_picture(c: &Config, (w, h): (f32, f32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w as u32, h as u32)?;
    let look = look_at(&mut cv, HERDS_AT, 3.0 / k);
    let all = map::data().species.iter().enumerate();
    let of = all.filter(|(_, s)| HERDS_OF.contains(&s.key));
    let spots = map::herds::shown(of.map(|(i, _)| i).collect(), &Default::default());
    let view = View {
        m: look.mpp * k,
        ..look.view
    };
    for herd in map::herds::herds(&spots, view, (w / k, h / k)) {
        let looks = Looks::Sign {
            icon: super::counts()[2] + herd.sign(),
            style: Style {
                service: false,
                again: false,
            },
            done: false,
            robbed: false,
            cooling: false,
            chosen: false,
            marks: super::marks_of_herd(&herd),
        };
        let as_set = (c.icon_opacity, c.icon_theme);
        let p = pin_at(looks, 14.0 * k, k, accent_of(c), as_set)?;
        let at = look.at(herd.spot.x, herd.spot.y);
        put(cv.words(), (w as i32, h as i32), at, &p);
    }
    Some(cv)
}

/// A photo of the player's own over all of a picture, with its label.
pub(crate) fn own_photo_picture(c: &Config, (w, h): (f32, f32), k: f32) -> Option<Canvas> {
    let (w, h) = (w as u32, h as u32);
    let mut cv = Canvas::new(w, h)?;
    let photo = super::newer_photo(PHOTO_MINE)?;
    let photo = photo.covering(w as f32 / h as f32).resized(w, h);
    cv.lay(0.0, 0.0, (w, h), &photo, 0.0);
    super::label_mine(&mut cv, c, (12.0 * k, 12.0 * k), k);
    Some(cv)
}

/// The photo of a place's card as one of the player's own, at the left, its
/// bottom at `bottom`.
fn own_photo_sample(cv: &mut Canvas, c: &Config, bottom: f32, k: f32) {
    let (w, h, m) = (224.0 * k, 126.0 * k, 8.0 * k);
    let (x, y) = (14.0 * k, bottom - h - 2.0 * m);
    super::card_under(cv, (x, y, x + w + 2.0 * m, bottom), k);
    let size = (w.round() as u32, h.round() as u32);
    if let Some(photo) = super::newer_photo(PHOTO_MINE) {
        let photo = photo.covering(w / h).resized(size.0, size.1);
        cv.lay(x + m, y + m, size, &photo, 6.0 * k);
    }
    super::label_mine(cv, c, (x + m, y + m), k);
}

/// That list on the map, `w` by `h`: for what is new.
pub(crate) fn teleport_picture(c: &Config, (w, h): (f32, f32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w as u32, h as u32)?;
    let look = look_at(&mut cv, EXTRAS_AT, 1.6 / k);
    signs_on(&mut cv, &look, 14.0 * k, 0.0);
    teleport_sample(&mut cv, c, (look.w - 14.0 * k, look.h - 14.0 * k), k);
    Some(cv)
}

/// The game's map with the list of what can be done with a place on it, for
/// the news.
pub(crate) fn list_picture(c: &Config, (w, h): (f32, f32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w as u32, h as u32)?;
    let look = look_at(&mut cv, LIST_AT, 1.6 / k);
    signs_on(&mut cv, &look, 14.0 * k, 0.0);
    // One with a photo is pointed at.
    let d = map::data();
    let layer = d.layers.iter().find(|l| l.key == "weapons")?;
    let place = layer
        .places
        .clone()
        .find(|&p| !map::photos_of(p).is_empty())?;
    let (name_f, what_f) = (paint::font(18.0 * k, 600), paint::font(13.5 * k, 400));
    let row_f = paint::font(16.0 * k, 600);
    let (row, pad, edge) = (36.0 * k, 6.0 * k, 16.0 * k);
    let words = ["@note_add", "@route_add", "@teleport_here"].map(|w| checklist::word(c.lang, w));
    let wide = (w - 28.0 * k).min(330.0 * k);
    let tall = 62.0 * k + row * words.len() as f32 + pad;
    let (x, y) = ((w - wide) / 2.0, h - tall - 14.0 * k);
    super::card_under(&mut cv, (x, y, x + wide, y + tall), k);
    let room = wide - 2.0 * edge;
    let name = cv.fitted(&map::place_name(c.lang, place), name_f, room);
    let top = super::small_top(y + 24.0 * k, name_f);
    cv.text(x + edge, top, &name, name_f, pal().white);
    let what = cv.fitted(&super::of_what(c.lang, place), what_f, room);
    let top = super::small_top(y + 45.0 * k, what_f);
    cv.text(x + edge, top, &what, what_f, accent_of(c));
    for (i, word) in words.into_iter().enumerate() {
        let top = y + 62.0 * k + row * i as f32;
        let on = i == 0;
        if on {
            let (x0, x1) = (x + pad, x + wide - pad);
            cv.rounded(x0, top, x1, top + row, 8.0 * k, accent_of(c));
        }
        let rgb = if on {
            crate::gui::on(accent_of(c))
        } else {
            pal().white
        };
        let word = cv.fitted(word, row_f, room);
        let at = super::small_top(top + row / 2.0, row_f);
        cv.text(x + edge, at, &word, row_f, rgb);
    }
    Some(cv)
}

/// The list of what can be done with a place, with its cheat chosen: its
/// bottom right corner at `(right, bottom)`.
fn teleport_sample(cv: &mut Canvas, c: &Config, (right, bottom): (f32, f32), k: f32) {
    let f = paint::font(16.0 * k, 600);
    let words = ["@note_add", "@route_add", "@teleport_here"].map(|w| checklist::word(c.lang, w));
    let wide = (words.iter())
        .map(|w| cv.width(w, f))
        .fold(180.0 * k, f32::max)
        + 32.0 * k;
    let (row, pad) = (36.0 * k, 6.0 * k);
    let (x, y) = (right - wide, bottom - row * words.len() as f32 - 2.0 * pad);
    super::card_under(cv, (x, y, right, bottom), k);
    for (i, word) in words.into_iter().enumerate() {
        let top = y + pad + row * i as f32;
        let on = i + 1 == words.len();
        if on {
            let r = 8.0 * k;
            cv.rounded(x + pad, top, right - pad, top + row, r, accent_of(c));
        }
        let rgb = if on {
            crate::gui::on(accent_of(c))
        } else {
            pal().white
        };
        let text = (x + 16.0 * k, super::small_top(top + row / 2.0, f));
        cv.text(text.0, text.1, word, f, rgb);
    }
}

fn extras_game(c: &Config, (w, h): (u32, u32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    let look = look_at(&mut cv, (EXTRAS_AT.0 - 150.0, EXTRAS_AT.1 + 900.0), 1.6 / k);
    signs_on(&mut cv, &look, 14.0 * k, 0.0);
    if c.progress_panel
        && let Some((mut p, r)) = panel_sample(c, k)
    {
        gui::lay(&mut cv, (18.0 * k, 18.0 * k), &mut p, r, k);
    }
    Some(cv)
}

/// The middle of that map, and the way gone over on it.
const EXTRAS_AT: (f32, f32) = (1_700.0, 60.0);
const LIST_AT: (f32, f32) = (1_550.0, 960.0);
const TRAIL: [(f32, f32); 11] = [
    (1_079.0, 60.0),
    (1_178.0, 91.5),
    (1_439.0, 166.2),
    (1_529.0, 175.2),
    (1_668.5, 165.3),
    (1_896.2, 151.8),
    (1_907.0, -21.0),
    (1_907.0, -133.5),
    (1_668.5, -140.7),
    (1_665.8, -21.0),
    (1_539.8, -8.4),
];

/// The view of a picture `w` by `h`, `at` in its middle, `mpp` metres a
/// pixel.
pub(super) fn look_at(c: &mut Canvas, at: (f32, f32), mpp: f32) -> Look {
    look_as(c, at, mpp, false)
}

/// The same by night, if `dark`.
fn look_as(c: &mut Canvas, (x, y): (f32, f32), mpp: f32, dark: bool) -> Look {
    let look = Look {
        w: c.w as f32,
        h: c.h as f32,
        view: View { x, y, m: mpp },
        mpp,
    };
    let w = c.w as usize;
    ground(c.words(), w, &look, dark);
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
    let top = (look.h - filter.h as f32) / 2.0;
    gui::lay(&mut cv, (48.0 * k, top), &mut filter, r, k * 1.25);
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

pub(super) const WAY_RGB: Rgb = [0xff, 0x6f, 0xa8];

/// The mod's own map on a screen `w` by `h` pixels, `k` of a screen of 1080
/// rows: the page with its rows at the left and all of Leonida beside.
fn tour_page(c: &Config, (w, h): (u32, u32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w, h)?;
    gui::ground(&mut cv, k);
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
    // (With a filter of its own only some of them are on.)
    let shows = |l: usize| c.same_filter || l.is_multiple_of(3);
    let kinds = map::data().layers.iter().enumerate();
    let kinds = kinds.filter(|(_, l)| l.ticks && !l.service());
    for (i, (l, layer)) in kinds.enumerate() {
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
        cv.rounded(
            x,
            cy - 9.0 * k,
            x + room * long,
            cy + 9.0 * k,
            9.0 * k,
            if shows(l) { lit } else { pal().tile },
        );
    }
    // Leonida.
    let (x0, y0) = (end + 32.0 * k, top);
    let (mw, mh) = ((fw - m - x0).round() as u32, (fh - m - y0).round() as u32);
    let mut map = Canvas::new(mw, mh)?;
    let all = View::ALL;
    let look = look_at(&mut map, (all.x, all.y), all.m / k * 0.82);
    signs_of(&mut map, &look, 22.0 * k, 0.0, shows);
    cv.lay(x0, y0, (mw, mh), map.words(), 14.0 * k);
    Some(cv)
}
