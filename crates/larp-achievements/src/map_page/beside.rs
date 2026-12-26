//! What stands beside the pins on the game's own map: the card about the
//! place under the pointer, and the filter of what is shown, which the
//! page's key opens there in place of the page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::details::{
    Painted, buttons, details_click, details_input, details_open, done_word, painted_of, points_at,
    shut_details,
};
use super::*;
use crate::{Config, Element, PadOpen, device_now, element_place, words};

/// A picture to lay on the sheet over the map: premultiplied, its corners
/// round.
pub(super) struct Slab {
    pub(super) w: i32,
    pub(super) h: i32,
    px: Vec<u32>,
}

impl Slab {
    /// Of what is painted, its corners `r` round, so opaque (of 255).
    pub(super) fn of(mut c: Canvas, r: f32, opaque: f32) -> Slab {
        let (w, h) = (c.w, c.h);
        let (fw, fh) = (w as f32, h as f32);
        let words = c.words().iter().enumerate();
        let px = words
            .map(|(i, &word)| {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let d =
                    paint::rounded_distance(0.0, 0.0, fw, fh, r, x as f32 + 0.5, y as f32 + 0.5);
                let a = ((0.5 - d).clamp(0.0, 1.0) * opaque).round() as u32;
                let part = |by: u32| (((word >> by & 0xff) * a + 127) / 255) << by;
                a << 24 | part(16) | part(8) | part(0)
            })
            .collect();
        let (w, h) = (w as i32, h as i32);
        Slab { w, h, px }
    }

    /// Of what is painted on `STRIP`: that lets the map through more and more
    /// to its right, with a thin edge that does not, as the game's strip.
    fn strip(mut c: Canvas, k: f32) -> Slab {
        let (w, h) = (c.w, c.h);
        let edge = k.round().max(1.0) as u32;
        let px = (c.words().iter().enumerate())
            .map(|(i, &word)| {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let inside = (edge..w - edge).contains(&x) && (edge..h - edge).contains(&y);
                let through = if inside {
                    STRIP_THROUGH * x as f32 / w as f32
                } else {
                    0.0
                };
                let part = |by: u32| (word >> by & 0xff) as f32;
                // (How far what is painted there is from the strip's own.)
                let on = [(16, STRIP[0]), (8, STRIP[1]), (0, STRIP[2])]
                    .map(|(by, own)| (part(by) - f32::from(own)).abs())
                    .into_iter()
                    .fold(0.0, f32::max);
                let gone = through * (1.0 - (on / 200.0).min(1.0));
                let of = |by: u32, own: u8| {
                    let v = part(by) - f32::from(own) * gone;
                    (v.max(0.0).round() as u32) << by
                };
                let a = ((1.0 - gone) * 255.0).round() as u32;
                a << 24 | of(16, STRIP[0]) | of(8, STRIP[1]) | of(0, STRIP[2])
            })
            .collect();
        let (w, h) = (w as i32, h as i32);
        Slab { w, h, px }
    }

    /// Lays it at `(x0, y0)` of the sheet; what it covers: left, top, right,
    /// bottom.
    pub(super) fn lay(
        &self,
        px: &mut [u32],
        (w, h): (i32, i32),
        (x0, y0): (i32, i32),
    ) -> (i32, i32, i32, i32) {
        let (from, to) = ((-x0).clamp(0, self.w), (w - x0).clamp(0, self.w));
        for row in (-y0).max(0)..self.h.min(h - y0) {
            if from >= to {
                break;
            }
            let line = &self.px[(row * self.w + from) as usize..(row * self.w + to) as usize];
            let at = ((y0 + row) * w + x0 + from) as usize;
            for (under, &over) in px[at..].iter_mut().zip(line) {
                let through = 256 - (over >> 24) - (over >> 31);
                let rb = (((*under & 0x00ff_00ff) * through) >> 8) & 0x00ff_00ff;
                let ag = ((*under >> 8 & 0x00ff_00ff) * through) & 0xff00_ff00;
                *under = over.wrapping_add(rb | ag);
            }
        }
        (x0 + from, y0, x0 + to, y0 + self.h)
    }
}

/// How opaque the two are.
const OPAQUE: f32 = 244.0;

// ------------------------------------------------------------ the card

/// How wide the card is, in units.
const WIDE: f32 = 340.0;

/// The card about `place`: its photo, what it is called, what and where it
/// is, and what is said about it.
pub(super) fn card_about(c: &Config, now: &Painted, place: usize, k: f32) -> Option<Slab> {
    crate::use_list_look(c);
    let (lang, accent) = (c.lang, accent_of(c));
    let had = checklist::places_had()[place];
    let m = 14.0 * k;
    let w = WIDE * k;
    let inner = w - 2.0 * m;
    let name_f = paint::font(19.0 * k, 600);
    let small_f = paint::font(14.5 * k, 400);
    let mut of = Canvas::new(1, 1)?;
    let name = wrapped(&mut of, &map::place_name(lang, place), name_f, inner, 2);
    let what = of_what(lang, place);
    let what = wrapped(&mut of, &what, small_f, inner, 2);
    let mut lines: Vec<(String, bool)> = Vec::new();
    if let Some(status) = cooldown::status(place) {
        let told = cooldown::told(lang, &status).into_iter();
        lines.extend(told.map(|t| (cut(&mut of, &t, small_f, inner), true)));
    }
    let hint = match map::place_hint(lang, place) {
        "" => what_is(lang, place, true),
        hint => hint,
    };
    for (text, most) in [(hint, 5), (map::place_near(lang, place).as_str(), 2)] {
        if !text.is_empty() {
            let of = wrapped(&mut of, text, small_f, inner, most).into_iter();
            lines.extend(of.map(|t| (t, false)));
        }
    }
    let photo = map::photos_of(place).first().copied();
    let photo_h = if photo.is_some() { w * 9.0 / 16.0 } else { 0.0 };
    let done = had.done();
    // (Its buttons, under a line.)
    let foot = 6.0 * k + buttons(c, now, place, None, inner, k);
    let (name_step, step) = (25.0 * k, 19.0 * k);
    let tall = photo_h
        + m
        + name_step * name.len() as f32
        + step * (what.len() + lines.len() + usize::from(done)) as f32
        + if lines.is_empty() { 0.0 } else { 6.0 * k }
        + m
        + foot;
    let mut cv = Canvas::new(w.round() as u32, tall.round() as u32)?;
    cv.fill(pal().page);
    if let Some(i) = photo {
        // (Without the pack of photos their room stays, as on the page.)
        let _ = put_photo(&mut cv, i, (0.0, 0.0, w, photo_h), 0.0);
    }
    let mut y = photo_h + m;
    for l in &name {
        let cy = y + name_step / 2.0;
        cv.text(m, small_top(cy, name_f), l.trim_end(), name_f, pal().white);
        y += name_step;
    }
    let line = |cv: &mut Canvas, y: &mut f32, text: &str, x: f32, rgb: Rgb| {
        let top = small_top(*y + step / 2.0, small_f);
        cv.text(x, top, text.trim_end(), small_f, rgb);
        *y += step;
    };
    for l in &what {
        line(&mut cv, &mut y, l, m, accent);
    }
    if done {
        let size = 14.0 * k;
        tick_box(&mut cv, (m, y + step / 2.0), size, k, true, accent);
        let word = checklist::word(lang, done_word(had));
        line(&mut cv, &mut y, word, m + size + 7.0 * k, pal().white);
    }
    if !lines.is_empty() {
        y += 6.0 * k;
    }
    for (l, bright) in &lines {
        let rgb = if *bright { accent } else { pal().muted };
        line(&mut cv, &mut y, l, m, rgb);
    }
    y += m * 0.7;
    cv.rect(m, y, w - m, y + k.max(1.0), pal().track);
    buttons(c, now, place, Some((&mut cv, m, y + 5.0 * k)), inner, k);
    let r = 12.0 * k;
    cv.outline(r, 1.5 * k, pal().track);
    Some(Slab::of(cv, r, OPAQUE))
}

/// Where a card `size` big goes for a pin at `(x, y)`: at its left (the
/// game's own cards are at the right), else at its right; on the screen,
/// under the game's bar and not on the filter (which ends at `from`).
pub(super) fn card_place(
    (x, y): (f32, f32),
    (iw, ih): (f32, f32),
    (w, h): (f32, f32),
    from: f32,
    k: f32,
) -> (i32, i32) {
    // (Clear of the game's cross and of how far it is, under that: they are
    // as large as the screen is wide.)
    let gap = (36.0 * k).max(42.0 * w / 1920.0);
    let left = x - gap - iw;
    let left = if left >= from + 8.0 * k {
        left
    } else {
        (x + gap).min(w - iw).max(0.0)
    };
    let low = (h - 24.0 * k - ih).max(0.0);
    let top = (y - ih / 2.0).clamp((104.0 * k).min(low), low);
    (left.round() as i32, top.round() as i32)
}

// ------------------------------------------------------------ the filter

/// A row of the filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// What shows is locked: the others do nothing.
    Lock,
    HideDone,
    /// All of them on, or none.
    Whole,
    /// A trip through what shows there: on, or no more.
    Trip(trip::Kind),
    /// The place a trip guides to now is left out.
    Skip,
    /// A group's name, never chosen.
    Group(usize),
    Layer(usize),
}

/// The filter's rows: the kinds of places that show on the game's map.
fn lines() -> &'static [Line] {
    static ALL: std::sync::OnceLock<Vec<Line>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let mut all = vec![
            Line::Lock,
            Line::HideDone,
            Line::Whole,
            Line::Trip(trip::Kind::Route),
            Line::Trip(trip::Kind::Tour),
            Line::Skip,
        ];
        for (i, g) in map::data().groups.iter().enumerate() {
            let ours = g.layers.clone().filter(|&l| !map::games_own(l));
            let ours: Vec<Line> = ours.map(Line::Layer).collect();
            if !ours.is_empty() {
                all.push(Line::Group(i));
                all.extend(ours);
            }
        }
        all
    })
}

/// How high a row and a group's name are, in units.
fn high(line: Line) -> f32 {
    if matches!(line, Line::Group(_)) {
        28.0
    } else {
        34.0
    }
}

const FILTER_WIDE: f32 = 306.0;
/// Its heading, its rows' room and its buttons, one under the other.
const HEAD: f32 = 44.0;
const ROOM: f32 = 476.0;
const FOOT: f32 = 76.0;
/// The least height of a screen it fits on, in units.
pub(super) const FILTER_TALL: f32 = HEAD + ROOM + FOOT + 24.0;

/// The filter as it stands.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Filter {
    /// The row chosen, and how far down it is scrolled, in units.
    at: usize,
    scroll: f32,
    /// What was held at the last look, and when that is taken again.
    held: u32,
    again: Option<Instant>,
}

static FILTER: Mutex<Filter> = Mutex::new(Filter {
    at: 0,
    scroll: 0.0,
    held: u32::MAX,
    again: None,
});
/// Our places are on the game's map now; the filter is open there.
pub(super) static SHOWN: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// Where its rows are on the sheet, in pixels.
type Spots = Vec<(usize, [f32; 4])>;
static SPOTS: Mutex<Spots> = Mutex::new(Vec::new());

fn filter() -> std::sync::MutexGuard<'static, Filter> {
    FILTER.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Whether the filter over the game's map is open: the keys and the pad are
/// its.
pub fn over_filter_open() -> bool {
    OPEN.load(Ordering::Acquire)
}

/// Whether something of ours is open over the game's map: that filter, or a
/// place's details.
pub fn over_open() -> bool {
    over_filter_open() || details_open()
}

/// The host tells whether our places are on the game's map now.
pub fn over_map_shown(on: bool) {
    SHOWN.store(on, Ordering::SeqCst);
    if !on {
        OPEN.store(false, Ordering::SeqCst);
        shut_details();
        points_at(None);
    }
}

/// The page's key over the game's map: the filter opens, or shuts. False:
/// our places are not there, and the key is the page's.
pub(crate) fn filter_key() -> bool {
    if !SHOWN.load(Ordering::Acquire) {
        return false;
    }
    if details_open() {
        shut_details();
        return true;
    }
    let mut f = filter();
    f.held = u32::MAX;
    f.again = None;
    OPEN.store(!over_filter_open(), Ordering::SeqCst);
    // (The map shut just now: nobody would shut the filter.)
    if !SHOWN.load(Ordering::SeqCst) {
        OPEN.store(false, Ordering::Release);
    }
    true
}

/// The row from `at` on that can be chosen, going `down` or up; the same one
/// where there is none.
fn next(lines: &[Line], at: usize, down: bool) -> usize {
    let can = |i: &usize| !matches!(lines[*i], Line::Group(_));
    if down {
        (at + 1..lines.len()).find(can)
    } else {
        (0..at).rev().find(can)
    }
    .unwrap_or(at)
}

/// How far down it is to be scrolled for row `at` to show, with something
/// of what is before and after it.
fn scrolled(lines: &[Line], at: usize, scroll: f32) -> f32 {
    let top: f32 = lines[..at].iter().map(|&l| high(l)).sum();
    let all: f32 = lines.iter().map(|&l| high(l)).sum();
    let (least, most) = (top + 34.0 * 2.5 - ROOM, top - 34.0 * 1.5);
    let scroll = scroll.max(least).min(most.max(0.0));
    scroll.clamp(0.0, (all - ROOM).max(0.0))
}

fn chosen(line: Line) {
    match line {
        Line::Lock => map::over_lock(),
        Line::HideDone => map::over_hide(),
        Line::Whole => map::over_whole(),
        Line::Trip(kind) if trip::kind() == Some(kind) => guide::stop("the trip was ended"),
        Line::Trip(kind) => {
            trip::go(kind, trip::Of::Game);
        }
        Line::Skip => trip::skip(),
        Line::Layer(l) => map::over_layer(l),
        Line::Group(_) => {}
    }
}

/// The actions held now, while the filter is open (as `board_input`). True:
/// it shut for the page to open.
fn filter_input(held: u32, now: Instant) -> bool {
    const MOVES: u32 = crate::NAV_UP | crate::NAV_DOWN;
    let mut f = filter();
    let pressed = held & !f.held;
    let mut acts = pressed;
    if pressed & MOVES != 0 {
        f.again = Some(now + Duration::from_millis(380));
    } else if held & MOVES == 0 {
        f.again = None;
    } else if f.again.is_some_and(|at| now >= at) {
        acts |= held & MOVES;
        f.again = Some(now + Duration::from_millis(70));
    }
    f.held = held;
    let lines = lines();
    let go = |f: &mut Filter, down: bool, n: usize| {
        for _ in 0..n {
            f.at = next(lines, f.at, down);
        }
        f.scroll = scrolled(lines, f.at, f.scroll);
    };
    for (nav, down, n) in [
        (crate::NAV_UP, false, 1),
        (crate::NAV_DOWN, true, 1),
        (crate::NAV_PAGE_UP, false, 8),
        (crate::NAV_PAGE_DOWN, true, 8),
    ] {
        if acts & nav != 0 {
            go(&mut f, down, n);
        }
    }
    let line = lines[f.at];
    drop(f);
    if pressed & crate::NAV_CONFIRM != 0 {
        chosen(line);
    }
    let page = pressed & (crate::NAV_SEARCH | crate::NAV_FILTER) != 0;
    if page || pressed & crate::NAV_BACK != 0 {
        OPEN.store(false, Ordering::Release);
    }
    page
}

/// The actions held now, while the filter over the game's map is open: up
/// and down choose a row, confirm switches it, back shuts it; the search's
/// button (or Tab) opens the page in its place. And of a place's details;
/// true: they are shut for the game's own button, to be pressed for it.
pub fn over_input(held: u32) -> bool {
    if details_open() {
        return details_input(held);
    }
    if over_filter_open() && filter_input(held, Instant::now()) {
        crate::page_in_place();
    }
    false
}

/// The mouse at `(x, y)` of the sheet, in pixels: the row there is chosen,
/// and switched when `pressed`.
pub fn over_filter_pointer((x, y): (f32, f32), pressed: bool) {
    if details_open() {
        if pressed {
            details_click((x, y));
        }
        return;
    }
    if !over_filter_open() {
        return;
    }
    let at = {
        let spots = SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let on =
            |s: &&(usize, [f32; 4])| (s.1[0]..s.1[2]).contains(&x) && (s.1[1]..s.1[3]).contains(&y);
        spots.iter().find(on).map(|s| s.0)
    };
    let Some(line) = at.and_then(|i| lines().get(i).map(|l| (i, *l))) else {
        return;
    };
    if matches!(line.1, Line::Group(_)) {
        return;
    }
    filter().at = line.0;
    if pressed {
        chosen(line.1);
    }
}

/// The mouse's wheel: so many rows up (or down, below 0).
pub fn over_filter_wheel(rows: i32) {
    let all: f32 = lines().iter().map(|&l| high(l)).sum();
    let mut f = filter();
    f.scroll = (f.scroll - rows as f32 * 34.0).clamp(0.0, (all - ROOM).max(0.0));
}

/// What the filter (or the sign of how to open it) is painted of.
#[derive(Clone, PartialEq)]
pub(super) struct FilterFor {
    open: bool,
    at: usize,
    scroll: f32,
    layers: (Vec<usize>, bool, u64),
    locked: bool,
    trip: TripFor,
    device: Device,
    k: u32,
}

/// What it says of a trip: which one goes on, the place it guides to, and
/// whether one can begin.
type TripFor = (Option<trip::Kind>, Option<usize>, bool);

fn trip_for() -> TripFor {
    let kind = trip::kind();
    let to = kind.and_then(|_| guide::to());
    (kind, to, kind.is_some() || trip::can())
}

/// What the filter shows, whatever its size: another, and it is to be
/// painted anew.
pub(crate) fn over_filter_for() -> impl PartialEq + use<> {
    (filter_for(1.0), painted_of())
}

pub(super) fn filter_for(k: f32) -> FilterFor {
    let f = *filter();
    let open = over_filter_open();
    FilterFor {
        open,
        at: if open { f.at } else { 0 },
        scroll: if open { f.scroll } else { 0.0 },
        layers: map::over_for(),
        locked: map::over_locked(),
        trip: if open {
            trip_for()
        } else {
            (None, None, false)
        },
        device: device_now(),
        k: k.to_bits(),
    }
}

/// The filter, or shut, how to open it.
pub(super) fn filter_picture(c: &Config, of: &FilterFor) -> Option<Slab> {
    let k = f32::from_bits(of.k);
    if of.open {
        let (cv, spots) = filter_canvas(c, of)?;
        *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
        Some(Slab::of(cv, FILTER_ROUND * k, OPAQUE))
    } else {
        SPOTS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let cv = shut_canvas(c, of.device, k)?;
        Some(Slab::strip(cv, k))
    }
}

/// Where it goes on a sheet `area` big; its rows are there too.
pub(super) fn filter_place(size: (i32, i32), area: (u32, u32)) -> (i32, i32) {
    let (x, y) = element_place(Element::Filter, (size.0 as u32, size.1 as u32), area);
    (x as i32, y as i32)
}

/// Its rows' places, from its own top left to the sheet's.
pub(super) fn filter_put((x, y): (i32, i32)) {
    let (x, y) = (x as f32, y as f32);
    let mut spots = SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    for (_, r) in spots.iter_mut() {
        *r = [r[0] + x, r[1] + y, r[2] + x, r[3] + y];
    }
}

const FILTER_ROUND: f32 = 12.0;

/// How the page's key looks on `device`; None: it has none there.
pub(crate) fn opener(c: &Config, device: Device) -> Vec<Glyph> {
    match (device, c.pad_open) {
        (Device::Keys, _) => (c.key.iter())
            .map(|&key| Glyph::Key(crate::key_text(key, c.key_mods)))
            .collect(),
        (_, PadOpen::Combo(bits)) => {
            let ps = device == Device::PlayStation;
            let named = crate::PAD_NAMES.iter().filter(|n| bits & n.0 != 0);
            named.map(|n| crate::pad_glyph(n.0, ps)).collect()
        }
        (_, PadOpen::Guide) => vec![Glyph::Guide(device == Device::PlayStation)],
        _ => Vec::new(),
    }
}

/// The game's own strip beside it: how dark it is, and how light what is on
/// it.
const STRIP: Rgb = [0x20, 0x20, 0x2c];
/// How much of the map shows through it at its right.
const STRIP_THROUGH: f32 = 0.2;
const ON_STRIP: Rgb = [0xf7, 0xf7, 0xf9];

/// The shut filter's sign, as if of the game's strip beside it: what opens
/// it, and what it is.
pub(super) fn shut_canvas(c: &Config, device: Device, k: f32) -> Option<Canvas> {
    crate::use_list_look(c);
    let (f, middle) = paint::narrow(25.0 * k);
    let (m, high, gap) = (10.0 * k, 40.0 * k, 9.0 * k);
    let word = checklist::word(c.lang, "@el_filter").to_uppercase();
    let glyphs = opener(c, device);
    let paint = |cv: &mut Canvas| {
        let (mut x, cy) = (m, high / 2.0);
        for g in &glyphs {
            x += pressed_glyph(cv, g, x, cy, k, false) + gap;
        }
        cv.text(x, cy - middle * f.1 as f32, &word, f, ON_STRIP);
        x + cv.width(&word, f) + m + 2.0 * k
    };
    let w = paint(&mut Canvas::new(1, 1)?);
    let mut cv = Canvas::new(w.ceil() as u32, high.round() as u32)?;
    cv.fill(STRIP);
    paint(&mut cv);
    Some(cv)
}

/// The open filter, and where its rows are on it.
fn filter_canvas(c: &Config, of: &FilterFor) -> Option<(Canvas, Spots)> {
    crate::use_list_look(c);
    let k = f32::from_bits(of.k);
    let (lang, accent) = (c.lang, accent_of(c));
    let lines = lines();
    let (w, m) = (FILTER_WIDE * k, 12.0 * k);
    let mut cv = Canvas::new(w.round() as u32, ((HEAD + ROOM + FOOT) * k).round() as u32)?;
    cv.fill(pal().page);
    let had = checklist::places_had();
    let name_f = paint::font(15.5 * k, 400);
    let small_f = paint::font(13.5 * k, 400);
    let group_f = paint::font(13.0 * k, 600);
    let data = map::data();
    let ours = lines.iter().filter(|l| matches!(l, Line::Layer(_))).count();
    let all_on = of.layers.0.len() == ours;
    let mut spots = Vec::new();
    let mut y = HEAD - of.scroll;
    for (i, &line) in lines.iter().enumerate() {
        let (top, tall) = (y * k, high(line) * k);
        y += high(line);
        if y <= HEAD || top >= (HEAD + ROOM) * k {
            continue;
        }
        let cy = top + tall / 2.0;
        let (x0, x1) = (6.0 * k, w - 6.0 * k);
        let mut x = x0 + 8.0 * k;
        let mut end = x1 - 8.0 * k;
        if let Line::Group(g) = line {
            let name = checklist::word(lang, data.groups[g].key);
            let name = cut(&mut cv, name, group_f, end - x);
            let at = small_top(cy + 3.0 * k, group_f);
            cv.text(x, at, &name, group_f, pal().subtle);
            continue;
        }
        spots.push((
            i,
            [
                x0,
                top.max(HEAD * k),
                x1,
                (top + tall).min((HEAD + ROOM) * k),
            ],
        ));
        let inside = (x0, top + k, x1, top + tall - k);
        if of.at == i {
            let r = 7.0 * k;
            cv.rounded(inside.0, inside.1, inside.2, inside.3, r, accent);
            let t = 2.0 * k;
            let (a, b, c, d) = (inside.0 + t, inside.1 + t, inside.2 - t, inside.3 - t);
            cv.rounded(a, b, c, d, r - t, pal().card);
        }
        let on = match line {
            Line::Lock => of.locked,
            Line::HideDone => of.layers.1,
            Line::Whole => all_on,
            Line::Layer(l) => of.layers.0.contains(&l),
            Line::Trip(kind) => of.trip.0 == Some(kind),
            Line::Skip | Line::Group(_) => false,
        };
        // (What the lock stops is grey.)
        let stopped = match line {
            Line::Lock => false,
            Line::Trip(_) => !of.trip.2,
            Line::Skip => of.trip.1.is_none(),
            _ => of.locked,
        };
        if line == Line::Lock {
            let rgb = if on { accent } else { pal().muted };
            cv.lock(x + 8.5 * k, cy, 18.0 * k, rgb, pal().page);
        } else if line == Line::Skip {
            let rgb = if stopped { pal().subtle } else { accent };
            let t = 2.0 * k;
            for dx in [3.5, 9.0] {
                let tip = (x + (dx + 5.0) * k, cy);
                cv.line((x + dx * k, cy - 5.0 * k), tip, t, rgb);
                cv.line(tip, (x + dx * k, cy + 5.0 * k), t, rgb);
            }
        } else {
            let tick = if stopped { pal().subtle } else { accent };
            tick_box(&mut cv, (x, cy), 17.0 * k, k, on, tick);
        }
        x += 26.0 * k;
        let skipped;
        let name = match line {
            Line::Lock => checklist::word(lang, "@lock_layers"),
            Line::HideDone => checklist::word(lang, "@hide_done"),
            Line::Whole => checklist::word(lang, "@show_all"),
            Line::Trip(trip::Kind::Route) => checklist::word(lang, "@trip_route"),
            Line::Trip(trip::Kind::Tour) => checklist::word(lang, "@trip_tour"),
            Line::Skip => {
                let skip = checklist::word(lang, "@trip_skip");
                skipped = match of.trip.1 {
                    Some(p) => format!("{skip}: {}", map::place_name(lang, p)),
                    None => skip.to_owned(),
                };
                &skipped
            }
            Line::Layer(l) => {
                let layer = &data.layers[l];
                let style = Style::of_layer(layer);
                let r = 11.0 * k;
                sign(&mut cv, (x + r, cy), r, layer.icon, style, false);
                x += 30.0 * k;
                if layer.ticks {
                    let done = layer.places.clone();
                    let done = done.filter(|&p| map::is_first(p) && had[p].done()).count();
                    let text = format!("{done}/{}", map::things(l));
                    let at = small_top(cy, small_f);
                    cv.text_right(end, at, &text, small_f, pal().subtle);
                    end -= cv.width(&text, small_f) + 8.0 * k;
                }
                map::layer_name(lang, layer)
            }
            Line::Group(_) => "",
        };
        let rgb = if stopped {
            pal().subtle
        } else if on || of.at == i {
            pal().white
        } else {
            pal().muted
        };
        let name = cut(&mut cv, name, name_f, end - x);
        cv.text(x, small_top(cy, name_f), &name, name_f, rgb);
    }
    // Its heading and its buttons, over the rows that go on under them.
    let foot = (HEAD + ROOM) * k;
    cv.rect(0.0, 0.0, w, HEAD * k, pal().page);
    cv.rect(0.0, foot, w, cv.h as f32, pal().page);
    for y in [HEAD * k, foot] {
        cv.rect(0.0, y - 0.5 * k, w, y + 0.5 * k, pal().track);
    }
    let title_f = paint::font(18.0 * k, 600);
    let cy = HEAD / 2.0 * k;
    let count = format!("{}/{ours}", of.layers.0.len());
    cv.text_right(w - m, small_top(cy, small_f), &count, small_f, pal().muted);
    let room = w - 2.0 * m - cv.width(&count, small_f) - 8.0 * k;
    let title = cut(&mut cv, checklist::word(lang, "@el_filter"), title_f, room);
    cv.text(m, small_top(cy, title_f), &title, title_f, pal().white);
    // How far down it is.
    let all: f32 = lines.iter().map(|&l| high(l)).sum();
    if all > ROOM {
        let (long, at) = (ROOM * ROOM / all, ROOM * of.scroll / all);
        let (x, y) = (w - 4.0 * k, (HEAD + at) * k);
        cv.rounded(x, y, x + 2.5 * k, y + long * k, 1.2 * k, pal().subtle);
    }
    let p = crate::glyphs_own(of.device, c);
    let list = if p.search.is_empty() {
        &p.filter
    } else {
        &p.search
    };
    let words = words(lang);
    let (kp, white) = (k * 0.85, pal().muted);
    let first = foot + 21.0 * k;
    let back = p.back.first().map_or(&[][..], std::slice::from_ref);
    let confirm = p.confirm.first().map_or(&[][..], std::slice::from_ref);
    let on = checklist::word(lang, "@mf_switch");
    let x = crate::pressed_prompt(&mut cv, confirm, on, m, first, kp, white, &[]);
    crate::pressed_prompt(
        &mut cv,
        back,
        words.close,
        x + 14.0 * k,
        first,
        kp,
        white,
        &[],
    );
    let list_word = checklist::word(lang, "@mf_list");
    let second = foot + 53.0 * k;
    crate::pressed_prompt(&mut cv, list, list_word, m, second, kp, white, &[]);
    cv.outline(FILTER_ROUND * k, 1.5 * k, pal().track);
    Some((cv, spots))
}

/// The filter as the editor of the places shows it, and how round it is.
pub(crate) fn filter_sample(c: &Config, k: f32) -> Option<(Canvas, f32)> {
    let of = FilterFor {
        open: true,
        at: 0,
        scroll: 0.0,
        layers: map::over_for(),
        locked: map::over_locked(),
        trip: (None, None, true),
        device: device_now(),
        k: k.to_bits(),
    };
    Some((filter_canvas(c, &of)?.0, FILTER_ROUND * k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_has_what_the_game_does_not_show() {
        let lines = lines();
        for &l in lines {
            if let Line::Layer(l) = l {
                assert!(!map::games_own(l));
            }
        }
        let n = lines.iter().filter(|l| matches!(l, Line::Layer(_))).count();
        let ours = (0..map::data().layers.len()).filter(|&l| !map::games_own(l));
        assert_eq!(n, ours.count());
        // Each that can be chosen is come to, down and up again, in sight.
        let can = lines.iter().filter(|l| !matches!(l, Line::Group(_)));
        let (mut at, mut seen, mut scroll) = (0, 1, 0.0);
        while next(lines, at, true) != at {
            at = next(lines, at, true);
            seen += 1;
            scroll = scrolled(lines, at, scroll);
            let top: f32 = lines[..at].iter().map(|&l| high(l)).sum();
            assert!(top >= scroll && top + 34.0 <= scroll + ROOM + 0.1, "{at}");
        }
        assert_eq!(seen, can.count());
        for _ in 0..lines.len() {
            at = next(lines, at, false);
        }
        assert_eq!((at, scrolled(lines, at, scroll)), (0, 0.0));
    }

    #[test]
    fn a_card_keeps_off_the_pin_and_the_edges() {
        let (size, area) = ((340.0, 400.0), (1920.0, 1080.0));
        let at = |x: f32, y: f32| card_place((x, y), size, area, 416.0, 1.0);
        assert_eq!(at(960.0, 540.0), (578, 340));
        // No room at its left: at its right.
        assert_eq!(at(700.0, 540.0), (742, 340));
        assert_eq!((at(960.0, 110.0).1, at(960.0, 1070.0).1), (104, 656));
        // A wide screen's cross is larger than its height tells.
        let wide = card_place((1720.0, 720.0), size, (3440.0, 1440.0), 0.0, 4.0 / 3.0);
        assert!(wide.0 as f32 + size.0 <= 1720.0 - 59.0);
    }

    #[test]
    fn a_slab_lies_over_what_is_there() {
        let mut c = Canvas::new(20, 20).unwrap();
        c.fill([200, 100, 50]);
        let slab = Slab::of(c, 6.0, 255.0);
        let mut px = vec![0xff00_ff00u32; 40 * 40];
        assert_eq!(slab.lay(&mut px, (40, 40), (30, 30)), (30, 30, 40, 50));
        assert_eq!(px[35 * 40 + 38], 0xffc8_6432);
        // Its corner is round: what was there shows.
        assert_eq!(px[30 * 40 + 30] >> 8 & 0xff, 0xff);
    }

    #[test]
    #[ignore = "writes pictures to look at"]
    fn as_pictures() {
        let Ok(to) = std::env::var("BESIDE_PNG") else {
            return;
        };
        let c = Config {
            lang: Lang::Pl,
            ..Config::default()
        };
        let save = |name: &str, s: Slab| {
            let mut bytes = Vec::new();
            for p in &s.px {
                bytes.extend(p.to_le_bytes());
            }
            std::fs::write(format!("{to}/{name}-{}x{}.bgra", s.w, s.h), bytes).unwrap();
        };
        for (name, open, device, at) in [
            ("open", true, Device::PlayStation, 3),
            ("low", true, Device::Keys, 30),
            ("shut", false, Device::PlayStation, 0),
            ("shut-keys", false, Device::Keys, 0),
            ("shut-xbox", false, Device::Xbox, 0),
        ] {
            let at = at.min(lines().len() - 1);
            let of = FilterFor {
                open,
                at,
                scroll: scrolled(lines(), at, 0.0),
                layers: map::over_for(),
                locked: false,
                trip: (Some(trip::Kind::Tour), Some(700), true),
                device,
                k: 1f32.to_bits(),
            };
            save(name, filter_picture(&c, &of).unwrap());
        }
        for key in ["flamingos", "murals", "landmarks", "chargers"] {
            let layer = map::data().layers.iter().find(|l| l.key == key).unwrap();
            save(
                key,
                card_about(&c, &painted_of(), layer.places.start, 1.0).unwrap(),
            );
        }
    }
}
