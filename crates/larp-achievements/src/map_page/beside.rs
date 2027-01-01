//! What stands beside the pins on the game's own map: the card about the
//! place under the pointer, and the filter of what is shown, which the
//! page's key opens there in place of the page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use super::details::{
    Painted, buttons, details_click, details_input, details_open, done_word, glyphs_wide,
    list_pointer, over_buttons, over_key, painted_of, place_held, points_at, shut_details,
};
use super::*;
use crate::{
    Action, Config, Element, PadOpen, custom_spot, device_now, filter_spot, spot_place, words,
};

/// A picture to lay on the sheet over the map: premultiplied, its corners
/// round.
pub(super) struct Slab {
    pub(super) w: i32,
    pub(super) h: i32,
    px: Vec<u32>,
}

impl Slab {
    /// Of what is painted at scale `k`, its corners `r` round, so opaque (of
    /// 255) but for a photo in its topmost rows, down to `photo`, which is
    /// not seen through; in a theme, in its shape and with its edge.
    pub(super) fn of(mut c: Canvas, r: f32, opaque: f32, photo: f32, k: f32) -> Slab {
        let (w, h) = (c.w, c.h);
        if let Some(px) = gui::framed(&mut c, r, opaque, photo, k) {
            let (w, h) = (w as i32, h as i32);
            return Slab { w, h, px };
        }
        let (fw, fh) = (w as f32, h as f32);
        let photo = photo.round() as u32;
        let words = c.words().iter().enumerate();
        let px = words
            .map(|(i, &word)| {
                let (x, y) = (i as u32 % w, i as u32 / w);
                let d =
                    paint::rounded_distance(0.0, 0.0, fw, fh, r, x as f32 + 0.5, y as f32 + 0.5);
                let opaque = if y < photo { 255.0 } else { opaque };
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
const OPAQUE: f32 = 250.0;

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
    let near = map::place_near(lang, place);
    let inside = map::place_inside(lang, place).0;
    for (text, most) in [(hint, 5), (inside, 2), (near.as_str(), 2)] {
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
    gui::window(&mut cv, k);
    if let Some(i) = photo {
        // (Without the pack of photos their room stays, as on the page.)
        let _ = put_photo(&mut cv, i, (0.0, 0.0, w, photo_h), 0.0);
        own_label(&mut cv, c, i, (2.0 * k, 2.0 * k), k);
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
    if !gui::worn() {
        cv.outline(r, 1.5 * k, pal().track);
    }
    Some(Slab::of(cv, r, OPAQUE, photo_h, k))
}

/// How much of `a` is under `b`, in pixels of each: left, top, right, bottom.
pub(super) fn shared(a: [f32; 4], b: [f32; 4]) -> f32 {
    let wide = a[2].min(b[2]) - a[0].max(b[0]);
    let high = a[3].min(b[3]) - a[1].max(b[1]);
    wide.max(0.0) * high.max(0.0)
}

/// Where a card `size` big goes for a pin at `(x, y)`: at its left (the
/// game's own cards are at the right), else at its right, else over or under
/// it; on the screen, under the game's bar and on none of `kept` (what else
/// is there), or on as little of it as can be.
pub(super) fn card_place(
    (x, y): (f32, f32),
    (iw, ih): (f32, f32),
    (w, h): (f32, f32),
    kept: &[[f32; 4]],
    k: f32,
) -> (i32, i32) {
    // (Clear of the game's cross and of how far it is, under that: they are
    // as large as the screen is wide. The distance is wider than the cross,
    // and ends further down.)
    let wide = (w / 1920.0).max(k * 0.86);
    let (gap, beside, below) = (42.0 * wide, 84.0 * wide, 108.0 * wide);
    let low = (h - 24.0 * k - ih).max(0.0);
    let high = (112.0 * k).min(low);
    let level = (y - ih / 2.0).clamp(high, low);
    let across = (x - iw / 2.0).clamp(0.0, (w - iw).max(0.0));
    let (left, right) = (x - beside - iw, x + beside);
    let (over, under) = (y - gap - ih, y + below);
    let near = [
        (left, level),
        (right, level),
        (across, over),
        (across, under),
        (left, over),
        (left, under),
        (right, over),
        (right, under),
    ];
    let covered = |&(left, top): &(f32, f32)| {
        let edge = 8.0 * k;
        let card = [left - edge, top - edge, left + iw + edge, top + ih + edge];
        kept.iter().map(|&r| shared(card, r)).sum::<f32>()
    };
    let there = |&(left, top): &(f32, f32)| {
        (0.0..=(w - iw).max(0.0)).contains(&left) && (high..=low).contains(&top)
    };
    // (The first of those on the least; all on something, the nearest place
    // further away that is on nothing, or on the least.)
    let best =
        (near.iter().copied().filter(there)).min_by(|a, b| covered(a).total_cmp(&covered(b)));
    let best = best.filter(|at| covered(at) <= 0.0).or_else(|| {
        let far = |&(left, top): &(f32, f32)| (left - x + iw / 2.0).hypot(top - y + ih / 2.0);
        let step = 8.0 * k;
        (0..=((w - iw) / step).max(0.0) as u32)
            .flat_map(|i| (0..=((low - high) / step) as u32).map(move |j| (i, j)))
            .map(|(i, j)| (i as f32 * step, high + j as f32 * step))
            .map(|at| (covered(&at), at))
            .min_by(|a, b| a.0.total_cmp(&b.0).then(far(&a.1).total_cmp(&far(&b.1))))
            .map(|(_, at)| at)
            .or(best)
    });
    let (left, top) = best.unwrap_or((right.min(w - iw).max(0.0), level));
    (left.round() as i32, top.round() as i32)
}

// ------------------------------------------------------------ the filter

/// A row of the filter. They stand as those of the page's list do.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// Ours are on the game's map at all; the lock does not stop it.
    Icons,
    /// What is typed is looked for among the kinds.
    Seek,
    /// A trip through what shows there: on, or no more.
    Trip(trip::Kind),
    /// The place a trip guides to now is left out.
    Skip,
    /// What shows is locked: the others do nothing.
    Lock,
    /// The heading over the filter's sets, which folds them; and one of them.
    Sets,
    Set(map::sets::Which),
    /// The heading over the regions, which folds them; all of them, or one.
    Regions,
    Everywhere,
    Region(usize),
    /// All the kinds on, or none.
    Whole(bool),
    /// Only those that count for the checklist.
    Counted,
    HideDone,
    /// A group's heading, which folds its kinds; all of those on, or none;
    /// and one of them.
    Group(usize),
    WholeOf(usize),
    Layer(usize),
    /// The name of a group over those of its kinds that were found; and none
    /// was. Never chosen.
    Under(usize),
    NoMatch,
}

/// What is unfolded: one at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Fold {
    Sets,
    Regions,
    Group(usize),
}

impl Line {
    /// What it folds, as a heading.
    fn folds(self) -> Option<Fold> {
        match self {
            Line::Sets => Some(Fold::Sets),
            Line::Regions => Some(Fold::Regions),
            Line::Group(g) => Some(Fold::Group(g)),
            _ => None,
        }
    }

    /// Whether the lock stops it.
    fn locks(self) -> bool {
        !matches!(
            self,
            Line::Icons
                | Line::Seek
                | Line::Under(_)
                | Line::NoMatch
                | Line::Trip(_)
                | Line::Skip
                | Line::Lock
                | Line::Sets
                | Line::Regions
                | Line::Group(_)
        )
    }
}

/// The kinds of a group that show on the game's map.
fn ours_of(group: usize) -> impl Iterator<Item = usize> {
    let of = map::data().groups[group].layers.clone();
    of.filter(|&l| !map::games_own(l))
}

/// The filter's rows, with what is unfolded, and the kinds of places that
/// show on the game's map; `guided`: a trip goes to a place.
fn lines(open: Option<Fold>, guided: bool) -> Vec<Line> {
    let mut all = vec![
        Line::Icons,
        Line::Seek,
        Line::Trip(trip::Kind::Route),
        Line::Trip(trip::Kind::Tour),
    ];
    // (The user's own route, where there is one.)
    let own = !own::route().is_empty();
    all.extend(own.then_some(Line::Trip(trip::Kind::Own)));
    all.extend(guided.then_some(Line::Skip));
    all.extend([Line::Lock, Line::Sets]);
    if open == Some(Fold::Sets) {
        all.extend(map::sets::all().into_iter().map(Line::Set));
    }
    all.push(Line::Regions);
    if open == Some(Fold::Regions) {
        all.push(Line::Everywhere);
        all.extend((0..map::region::count()).map(Line::Region));
    }
    all.extend([
        Line::Whole(true),
        Line::Whole(false),
        Line::Counted,
        Line::HideDone,
    ]);
    for g in 0..map::data().groups.len() {
        if ours_of(g).next().is_none() {
            continue;
        }
        all.push(Line::Group(g));
        if open == Some(Fold::Group(g)) {
            all.push(Line::WholeOf(g));
            all.extend(ours_of(g).map(Line::Layer));
        }
    }
    all
}

/// The rows while `query` is looked for: only the kinds called so, by their
/// groups.
fn found(query: &str, lang: Lang) -> Vec<Line> {
    let query = crate::folded(query.trim());
    let d = map::data();
    let mut all = vec![Line::Seek];
    for g in 0..d.groups.len() {
        let is = |&l: &usize| crate::folded(map::layer_name(lang, &d.layers[l])).contains(&query);
        let kinds: Vec<Line> = ours_of(g).filter(is).map(Line::Layer).collect();
        if !kinds.is_empty() {
            all.push(Line::Under(g));
            all.extend(kinds);
        }
    }
    if all.len() == 1 {
        all.push(Line::NoMatch);
    }
    all
}

/// The rows, whatever is looked for.
fn lines_for(open: Option<Fold>, guided: bool, query: &str, lang: Lang) -> Vec<Line> {
    if query.is_empty() {
        lines(open, guided)
    } else {
        found(query, lang)
    }
}

/// The rows as they are now.
fn lines_now(f: &Filter) -> Vec<Line> {
    let lang = crate::config().lang;
    lines_for(f.open, trip_to().is_some(), &f.query, lang)
}

/// Where a trip that goes on guides to.
fn trip_to() -> Option<usize> {
    trip::kind().and_then(|_| guide::to())
}

/// Where `line` is among `lines`; no more there, the first one.
fn at_of(lines: &[Line], line: Line) -> usize {
    lines.iter().position(|&l| l == line).unwrap_or(0)
}

/// How high a row is, in units.
fn high(line: Line) -> f32 {
    match line {
        Line::Region(_) => 44.0,
        Line::Under(_) => 28.0,
        _ if line.folds().is_some() => 38.0,
        _ => 34.0,
    }
}

const FILTER_WIDE: f32 = 306.0;
/// Its heading, its rows' room and its buttons, one under the other.
const HEAD: f32 = 44.0;
const ROOM: f32 = 440.0;
const FOOT: f32 = 112.0;
/// The least height of a screen it fits on, in units.
pub(super) const FILTER_TALL: f32 = HEAD + ROOM + FOOT + 24.0;

/// The filter as it stands.
#[derive(Debug, Clone, PartialEq)]
struct Filter {
    /// The row chosen, and how far down it is scrolled, in units.
    at: Line,
    scroll: f32,
    open: Option<Fold>,
    /// What is looked for among the kinds; empty: nothing is.
    query: String,
    /// What was held at the last look, and when that is taken again.
    held: u32,
    again: Option<Instant>,
}

static FILTER: Mutex<Filter> = Mutex::new(Filter {
    at: Line::Icons,
    scroll: 0.0,
    open: None,
    query: String::new(),
    held: u32::MAX,
    again: None,
});
/// Our places are on the game's map now; the filter is open there.
pub(super) static SHOWN: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicBool = AtomicBool::new(false);
/// It is to open again once our places are there again: what is looked for
/// was typed just now, for which the map was left.
static AGAIN: Mutex<Option<Instant>> = Mutex::new(None);
/// So soon.
const AGAIN_BY: Duration = Duration::from_secs(5);
/// Where its rows are on the sheet, in pixels.
type Spots = Vec<(Line, [f32; 4])>;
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
    let was = SHOWN.swap(on, Ordering::SeqCst);
    if on {
        if !was {
            let again = AGAIN.lock().unwrap_or_else(PoisonError::into_inner).take();
            if again.is_some_and(|at| at.elapsed() < AGAIN_BY) {
                opens();
            }
        }
    } else {
        OPEN.store(false, Ordering::SeqCst);
        shut_details();
        points_at(None);
    }
}

/// The filter is there, as it was left, for what is pressed from now on.
fn opens() {
    let mut f = filter();
    f.held = u32::MAX;
    f.again = None;
    OPEN.store(true, Ordering::SeqCst);
}

/// What the filter looks for.
pub(crate) fn sought() -> String {
    filter().query.clone()
}

/// It looks for `text` among the kinds, the first of those found chosen;
/// empty: for nothing, and has all of its rows.
pub(crate) fn seek(text: &str) {
    let mut f = filter();
    text.trim().clone_into(&mut f.query);
    let lines = lines_now(&f);
    let first = lines.iter().find(|l| matches!(l, Line::Layer(_)));
    f.at = first
        .filter(|_| !f.query.is_empty())
        .map_or(Line::Seek, |l| *l);
    f.scroll = 0.0;
}

/// What it looks for was typed, or was not: it opens again, at once where
/// the game's map shows beside the page, else as soon as that does.
pub(crate) fn filter_again() {
    let again = || AGAIN.lock().unwrap_or_else(PoisonError::into_inner);
    *again() = Some(Instant::now());
    if SHOWN.load(Ordering::SeqCst) && !crate::game_stopped() && again().take().is_some() {
        opens();
    }
}

/// What is looked for is typed in the page's own window, which opens for it
/// alone: every key and button is that one's.
fn seeks() {
    OPEN.store(false, Ordering::SeqCst);
    if !crate::entry::only(crate::entry::About::Kinds) {
        opens();
    }
}

/// Whether they are.
pub fn over_map_is_shown() -> bool {
    SHOWN.load(Ordering::Acquire)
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
    let open = over_filter_open();
    // (What was looked for the last time is not any more.)
    if !open && !sought().is_empty() {
        seek("");
    }
    let mut f = filter();
    f.held = u32::MAX;
    f.again = None;
    OPEN.store(!open, Ordering::SeqCst);
    // (The map shut just now: nobody would shut the filter.)
    if !SHOWN.load(Ordering::SeqCst) {
        OPEN.store(false, Ordering::Release);
    }
    true
}

/// The row after `at`, going `down`, or before it; the same one where there
/// is none.
fn next(lines: &[Line], at: usize, down: bool) -> usize {
    let can = |i: &usize| !matches!(lines[*i], Line::Under(_) | Line::NoMatch);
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

/// The same after the heading at `at` unfolded: as much of what is under it
/// shows as there is room for.
fn unfolded(lines: &[Line], (at, under): (usize, usize), scroll: f32) -> f32 {
    let top = |i: usize| -> f32 { lines[..i].iter().map(|&l| high(l)).sum() };
    let end = top((at + under + 1).min(lines.len()));
    scrolled(lines, at, scroll.max((end - ROOM).min(top(at))))
}

/// Why a row does nothing now.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stopped {
    /// What shows is locked.
    Locked,
    /// There is nothing to go to.
    Nowhere,
}

fn stopped(line: Line, locked: bool, trip: &TripFor) -> Option<Stopped> {
    match line {
        Line::Trip(trip::Kind::Own) => None,
        Line::Trip(_) if !trip.2 => Some(Stopped::Nowhere),
        _ if locked && line.locks() => Some(Stopped::Locked),
        _ => None,
    }
}

/// The filter goes to `line`.
fn goes_to(line: Line) {
    let mut f = filter();
    let lines = lines_now(&f);
    let at = at_of(&lines, line);
    (f.at, f.scroll) = (lines[at], scrolled(&lines, at, f.scroll));
}

fn chosen(line: Line) {
    match stopped(line, map::over_locked(), &trip_for()) {
        // (To what stops it, which is on.)
        Some(Stopped::Locked) => return goes_to(Line::Lock),
        Some(Stopped::Nowhere) => return,
        None => {}
    }
    if let Some(fold) = line.folds() {
        let mut f = filter();
        // (The row chosen stays where it is, whatever folds over it.)
        let top = |f: &Filter| -> f32 {
            let lines = lines_now(f);
            let over = &lines[..at_of(&lines, line)];
            over.iter().map(|&l| high(l)).sum()
        };
        let (was, before) = (top(&f), f.open.take());
        let folded = lines_now(&f).len();
        f.open = (before != Some(fold)).then_some(fold);
        f.scroll += top(&f) - was;
        let lines = lines_now(&f);
        let at = at_of(&lines, line);
        (f.at, f.scroll) = (line, unfolded(&lines, (at, lines.len() - folded), f.scroll));
        return;
    }
    match line {
        Line::Everywhere => map::over_region(None),
        Line::Region(r) => map::over_region(Some(r)),
        Line::Set(which) => map::sets::put_on(which, true),
        Line::Icons => map::over_hidden_switch(),
        Line::Lock => map::over_lock(),
        Line::HideDone => map::over_hide(),
        Line::Whole(on) => map::over_whole(None, on),
        Line::WholeOf(g) => {
            let on = map::over_for().0;
            map::over_whole(Some(g), !ours_of(g).all(|l| on.contains(&l)));
        }
        Line::Counted => map::over_counted(),
        Line::Trip(kind) if trip::kind() == Some(kind) => guide::stop("the trip was ended"),
        Line::Trip(kind) => {
            trip::go(kind, trip::Of::Game);
        }
        Line::Skip => {
            trip::skip();
            // (That was the last one.)
            if trip_to().is_none() {
                goes_to(Line::Trip(trip::Kind::Route));
            }
        }
        Line::Layer(l) => map::over_layer(l),
        Line::Seek => seeks(),
        Line::Sets | Line::Regions | Line::Group(_) | Line::Under(_) | Line::NoMatch => {}
    }
    // (The mod's own map, beside the game on another screen, shows it too.)
    if crate::config().same_filter && (line == Line::Lock || line.locks()) {
        crate::refresh_board();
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
    // (A button of the place pointed at is not the filter's too.)
    let pressed = if place_held() {
        pressed & !(crate::NAV_SEARCH | crate::NAV_FILTER)
    } else {
        pressed
    };
    let lines = lines_now(&f);
    // (It may be there no more: a set removed on the page, a trip over.)
    let mut at = at_of(&lines, f.at);
    for (nav, down, n) in [
        (crate::NAV_UP, false, 1),
        (crate::NAV_DOWN, true, 1),
        (crate::NAV_PAGE_UP, false, 8),
        (crate::NAV_PAGE_DOWN, true, 8),
    ] {
        if acts & nav != 0 {
            at = (0..n).fold(at, |at, _| next(&lines, at, down));
            f.scroll = scrolled(&lines, at, f.scroll);
        }
    }
    let line = lines[at];
    f.at = line;
    drop(f);
    if pressed & crate::NAV_CONFIRM != 0 {
        chosen(line);
    }
    if pressed & (crate::NAV_SEARCH | crate::NAV_FIND) != 0 {
        seeks();
        return false;
    }
    let page = pressed & crate::NAV_FILTER != 0;
    if page {
        OPEN.store(false, Ordering::Release);
    } else if pressed & crate::NAV_BACK != 0 {
        // (Out of what was found first, then out of the filter.)
        if sought().is_empty() {
            OPEN.store(false, Ordering::Release);
        } else {
            seek("");
        }
    }
    page
}

/// The actions held now, while the filter over the game's map is open: up
/// and down choose a row, confirm switches it, back shuts it, the search's
/// button looks for a kind; the next tab's opens the page in its place. And
/// of a place's details; true: they are shut for the game's own button, to
/// be pressed for it.
pub fn over_input(held: u32) -> bool {
    if details_open() {
        // (What shuts them is no press for the filter beside them.)
        filter().held = held;
        let games = details_input(held);
        if games {
            // (The game gets no button while the filter is open.)
            OPEN.store(false, Ordering::Release);
        }
        return games;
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
        } else {
            list_pointer((x, y));
        }
        return;
    }
    if !over_filter_open() {
        return;
    }
    let line = {
        let spots = SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let on =
            |s: &&(Line, [f32; 4])| (s.1[0]..s.1[2]).contains(&x) && (s.1[1]..s.1[3]).contains(&y);
        spots.iter().find(on).map(|s| s.0)
    };
    let line = line.filter(|l| !matches!(l, Line::Under(_) | Line::NoMatch));
    let Some(line) = line else {
        return;
    };
    filter().at = line;
    if pressed {
        chosen(line);
    }
}

/// The mouse's wheel: so many rows up (or down, below 0).
pub fn over_filter_wheel(rows: i32) {
    if details_open() {
        return;
    }
    let mut f = filter();
    let all: f32 = lines_now(&f).iter().map(|&l| high(l)).sum();
    f.scroll = (f.scroll - rows as f32 * 34.0).clamp(0.0, (all - ROOM).max(0.0));
}

/// What the filter (or the sign of how to open it) is painted of.
#[derive(Clone, PartialEq)]
pub(super) struct FilterFor {
    pub(super) open: bool,
    at: Line,
    scroll: f32,
    layers: map::Over,
    icons: bool,
    locked: bool,
    trip: TripFor,
    /// The sets, while they are unfolded, and the one that shows now.
    sets: Option<Vec<(String, bool)>>,
    set: Option<String>,
    unfolded: Option<Fold>,
    query: String,
    /// The search's button is that of the place pointed at.
    taken: bool,
    device: Device,
    theme: gui::Dress,
    k: u32,
}

/// What it says of a trip: which one goes on, the place it guides to, and
/// whether one can begin.
type TripFor = (Option<trip::Kind>, Option<usize>, bool);

fn trip_for() -> TripFor {
    let kind = trip::kind();
    (kind, trip_to(), kind.is_some() || trip::can())
}

/// What the filter shows, whatever its size: another, and it is to be
/// painted anew.
pub(crate) fn over_filter_for() -> impl PartialEq + use<> {
    (filter_for(1.0), painted_of())
}

/// The sets as the filter shows them, and the one that shows now.
fn sets_for(open: bool) -> (Option<Vec<(String, bool)>>, Option<String>) {
    let lang = crate::config().lang;
    let all: Vec<(String, bool)> = (map::sets::all().into_iter())
        .map(|w| (map::sets::name(lang, w), map::sets::on(w, true)))
        .collect();
    let now = all.iter().find(|s| s.1).map(|s| s.0.clone());
    (open.then_some(all), now)
}

/// Whether what looks for a kind is a button of the place pointed at.
fn search_taken() -> bool {
    use crate::binds::{OWN, SEARCH};
    let (vk, mods) = OWN.key[SEARCH];
    match device_now() {
        Device::Keys => over_key(vk, mods),
        _ => over_buttons() & OWN.pad[SEARCH] != 0,
    }
}

pub(super) fn filter_for(k: f32) -> FilterFor {
    let f = filter().clone();
    let open = over_filter_open();
    let (sets, set) = if open {
        sets_for(f.open == Some(Fold::Sets))
    } else {
        (None, None)
    };
    FilterFor {
        sets,
        set,
        unfolded: f.open.filter(|_| open),
        query: if open { f.query } else { String::new() },
        taken: open && search_taken(),
        open,
        at: if open { f.at } else { Line::Icons },
        scroll: if open { f.scroll } else { 0.0 },
        layers: map::over_for(),
        icons: !map::over_hidden(),
        locked: map::over_locked(),
        trip: if open {
            trip_for()
        } else {
            (None, None, false)
        },
        device: device_now(),
        theme: gui::dress(crate::config()),
        k: k.to_bits(),
    }
}

/// The filter, or shut, how to open it.
pub(super) fn filter_picture(c: &Config, of: &FilterFor) -> Option<Slab> {
    let k = f32::from_bits(of.k);
    if of.open {
        let (cv, spots) = filter_canvas(c, of)?;
        *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
        Some(Slab::of(cv, FILTER_ROUND * k, OPAQUE, 0.0, k))
    } else {
        SPOTS.lock().unwrap_or_else(PoisonError::into_inner).clear();
        let cv = shut_canvas(c, of.device, k)?;
        Some(Slab::strip(cv, k))
    }
}

/// Where it goes on a sheet `area` big, the game's strip opened so wide.
pub(super) fn filter_place(
    size: (i32, i32),
    area: (u32, u32),
    open: bool,
    strip: Option<f32>,
) -> (i32, i32) {
    let size = (size.0 as u32, size.1 as u32);
    let (x, y) = match custom_spot(Element::Filter) {
        Some(at) => spot_place(at, size, area),
        None => filter_spot(size, area, open, strip),
    };
    (x as i32, y as i32)
}

/// Its rows' places moved by so much: from its own top left to the sheet's.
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

/// An eye `w` wide about `(cx, cy)`; not `open`, a line is across it.
fn eye(cv: &mut Canvas, (cx, cy): (f32, f32), w: f32, open: bool, rgb: Rgb) {
    let t = (w * 0.105).max(1.0);
    let (half, high) = (w / 2.0, w * 0.3);
    let lid = |up: f32| {
        (0..=12).map(move |i| {
            let x = i as f32 / 6.0 - 1.0;
            (cx + x * half, cy + up * high * (1.0 - x * x))
        })
    };
    for up in [-1.0, 1.0] {
        let points: Vec<(f32, f32)> = lid(up).collect();
        for two in points.windows(2) {
            cv.line(two[0], two[1], t, rgb);
        }
    }
    cv.disc(cx, cy, w * 0.15, rgb);
    if !open {
        let d = w * 0.36;
        cv.line((cx - d, cy + d), (cx + d, cy - d), t * 1.2, rgb);
    }
}

/// A switch, its right end at `x1`; how wide it is.
fn switch(cv: &mut Canvas, (x1, cy): (f32, f32), k: f32, on: bool, accent: Rgb) -> f32 {
    let (w, r) = (32.0 * k, 9.0 * k);
    let ground = if on {
        accent
    } else {
        paint::mix(pal().track, pal().white, 0.3)
    };
    cv.rounded(x1 - w, cy - r, x1, cy + r, r, ground);
    let at = if on { x1 - r } else { x1 - w + r };
    let knob = if on { gui::on(accent) } else { pal().page };
    cv.disc(at, cy, r - 3.0 * k, knob);
    w
}

/// What the button does to `line` now, as it is told under the rows; None:
/// nothing.
fn does(lang: Lang, line: Line, of: &FilterFor) -> Option<&'static str> {
    if stopped(line, of.locked, &of.trip).is_some() {
        return None;
    }
    let of_page = |act| crate::action_word(lang, act);
    Some(match line {
        Line::Sets | Line::Regions | Line::Group(_) if line.folds() == of.unfolded => {
            of_page(Action::Collapse)
        }
        Line::Sets | Line::Regions | Line::Group(_) => of_page(Action::Expand),
        Line::Lock => of_page(Action::Lock(!of.locked)),
        Line::Trip(kind) if of.trip.0 == Some(kind) => of_page(Action::Trip(trip::Act::Stop)),
        Line::Trip(kind) => of_page(Action::Trip(trip::Act::Go(kind))),
        Line::Skip => of_page(Action::Trip(trip::Act::Skip)),
        Line::Whole(on) => of_page(Action::Show(on)),
        Line::Counted => of_page(Action::Show(true)),
        Line::Seek => checklist::word(lang, "@b_search"),
        Line::Under(_) | Line::NoMatch => return None,
        _ => checklist::word(lang, "@mf_switch"),
    })
}

/// What `line` is for, or why it does nothing now; empty where its name says
/// it all.
fn told(lang: Lang, line: Line, of: &FilterFor) -> String {
    let key = match (stopped(line, of.locked, &of.trip), line) {
        (Some(Stopped::Locked), _) => "@f_locked",
        (Some(Stopped::Nowhere), _) => "@f_none",
        (_, Line::Trip(kind)) => {
            return crate::checklist_page::trip_words(lang, &trip::Row::Go(kind)).1;
        }
        (_, Line::Icons) => "@f_icons",
        (_, Line::Seek) => "@f_seek",
        (_, Line::Skip) => "@f_skip",
        (_, Line::Lock) => "@f_lock",
        (_, Line::Sets | Line::Set(_)) => "@f_sets",
        (_, Line::Regions | Line::Everywhere | Line::Region(_)) => "@f_area",
        _ => return String::new(),
    };
    checklist::word(lang, key).to_owned()
}

/// A word in a pill, its right end at `x1`; where it begins. `bright`: it
/// begins something.
fn pill(c: &mut Canvas, word: &str, (x1, cy): (f32, f32), k: f32, bright: Option<Rgb>) -> f32 {
    let f = paint::font(13.0 * k, 700);
    let word = cut(c, word, f, 96.0 * k);
    let x0 = x1 - c.width(&word, f) - 20.0 * k;
    let r = 11.0 * k;
    let (ground, rgb) = match bright {
        Some(accent) => (accent, gui::on(accent)),
        None => (pal().track, pal().white),
    };
    c.rounded(x0, cy - r, x1, cy + r, r, ground);
    c.text(x0 + 10.0 * k, small_top(cy, f), &word, f, rgb);
    x0
}

/// The open filter, and where its rows are on it.
fn filter_canvas(c: &Config, of: &FilterFor) -> Option<(Canvas, Spots)> {
    crate::use_list_look(c);
    let k = f32::from_bits(of.k);
    let (lang, accent) = (c.lang, accent_of(c));
    let lines = lines_for(of.unfolded, of.trip.1.is_some(), &of.query, lang);
    let found = if of.unfolded == Some(Fold::Regions) {
        map::region::tally()
    } else {
        Vec::new()
    };
    let sets = of.sets.as_deref().unwrap_or_default();
    let first_set = lines.iter().position(|l| matches!(l, Line::Set(_)));
    let (w, m) = (FILTER_WIDE * k, 12.0 * k);
    let mut cv = Canvas::new(w.round() as u32, ((HEAD + ROOM + FOOT) * k).round() as u32)?;
    gui::window(&mut cv, k);
    let head_f = paint::font(15.5 * k, 600);
    let small_head_f = paint::font(13.0 * k, 600);
    let name_f = paint::font(15.5 * k, 400);
    let small_f = paint::font(13.5 * k, 400);
    let data = map::data();
    let on_now = &of.layers.0;
    let chosen = at_of(&lines, of.at);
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
        if let Line::Under(_) | Line::NoMatch = line {
            let (word, f, cy) = match line {
                Line::Under(g) => (data.groups[g].key, small_head_f, cy + 3.0 * k),
                _ => ("", name_f, cy),
            };
            let word = match word {
                "" => format!("{} „{}”", words(lang).no_match, of.query),
                key => checklist::word(lang, key).to_owned(),
            };
            let word = cut(&mut cv, &word, f, x1 - x0 - 16.0 * k);
            cv.text(x0 + 8.0 * k, small_top(cy, f), &word, f, pal().subtle);
            continue;
        }
        let mut x = x0 + 8.0 * k;
        let mut end = x1 - 8.0 * k;
        spots.push((
            line,
            [
                x0,
                top.max(HEAD * k),
                x1,
                (top + tall).min((HEAD + ROOM) * k),
            ],
        ));
        let gap = if line.folds().is_some() { 2.0 } else { 1.0 } * k;
        let inside = (x0, top + gap, x1, top + tall - gap);
        let r = 7.0 * k;
        if chosen == i {
            cv.rounded(inside.0, inside.1, inside.2, inside.3, r, accent);
            let t = 2.0 * k;
            let (a, b, c, d) = (inside.0 + t, inside.1 + t, inside.2 - t, inside.3 - t);
            cv.rounded(a, b, c, d, r - t, pal().card);
        } else if line.folds().is_some() {
            cv.rounded(inside.0, inside.1, inside.2, inside.3, r, pal().card);
        }
        let set = first_set.and_then(|first| sets.get(i.checked_sub(first)?));
        let set = set.filter(|_| matches!(line, Line::Set(_)));
        // (What does nothing now is grey.)
        let stopped = stopped(line, of.locked, &of.trip).is_some();
        let bright = if stopped { pal().subtle } else { accent };
        let mut on = true;
        // (Its sign, as the page's list has it, about there.)
        let mid = x + 8.5 * k;
        let switched = |cv: &mut Canvas, on: bool, end: &mut f32| {
            *end -= switch(cv, (*end, cy), k, on, accent) + 8.0 * k;
        };
        let all_or_none = |cv: &mut Canvas, mid: f32, all: bool| {
            let (r, t) = (5.0 * k, 2.2 * k);
            if all {
                let low = (mid - r * 0.2, cy + r * 0.8);
                cv.line((mid - r, cy), low, t, bright);
                cv.line(low, (mid + r * 1.2, cy - r * 0.8), t, bright);
            } else {
                let rgb = if stopped { pal().subtle } else { pal().muted };
                cv.line((mid - r, cy - r), (mid + r, cy + r), t, rgb);
                cv.line((mid - r, cy + r), (mid + r, cy - r), t, rgb);
            }
        };
        let whose: String;
        let name: &str = match line {
            Line::Icons => {
                on = of.icons;
                eye(
                    &mut cv,
                    (mid, cy),
                    17.0 * k,
                    on,
                    if on { accent } else { pal().muted },
                );
                switched(&mut cv, on, &mut end);
                checklist::word(lang, "@map_icons")
            }
            Line::Seek => {
                let rgb = if of.query.is_empty() {
                    pal().muted
                } else {
                    accent
                };
                crate::magnifier(&mut cv, mid, cy, 18.0 * k, rgb);
                if of.query.is_empty() {
                    checklist::word(lang, "@b_search")
                } else {
                    &of.query
                }
            }
            Line::Trip(kind) => {
                let goes = of.trip.0 == Some(kind);
                let rgb = if goes { accent } else { pal().muted };
                let around = kind == trip::Kind::Tour;
                crate::checklist_page::way_sign(&mut cv, (mid, cy), 10.0 * k, around, rgb);
                if let Some(word) = does(lang, line, of) {
                    let begins = (!goes).then_some(accent);
                    end = pill(&mut cv, word, (end, cy), k, begins) - 8.0 * k;
                }
                checklist::word(
                    lang,
                    match kind {
                        trip::Kind::Route => "@trip_route",
                        trip::Kind::Tour => "@trip_tour",
                        trip::Kind::Own => "@trip_own",
                    },
                )
            }
            Line::Skip => {
                let word = checklist::word(lang, "@trip_skip");
                end = pill(&mut cv, word, (end, cy), k, None) - 8.0 * k;
                let Some(place) = of.trip.1 else {
                    continue;
                };
                let p = &data.places[place];
                let style = Style::of(place);
                sign(&mut cv, (mid, cy), 11.0 * k, p.icon, style, false);
                whose = map::place_name(lang, place);
                &whose
            }
            Line::Lock => {
                let rgb = if of.locked { accent } else { pal().muted };
                cv.lock(mid, cy, 18.0 * k, rgb, pal().page);
                switched(&mut cv, of.locked, &mut end);
                lock_word(lang, of.locked)
            }
            Line::Sets | Line::Regions | Line::Group(_) => {
                let open = line.folds() == of.unfolded;
                chevron(&mut cv, (mid, cy), 6.0 * k, open, pal().white);
                let (word, now, rgb) = match line {
                    Line::Sets => ("@sets", of.set.clone().unwrap_or_default(), accent),
                    Line::Group(g) => {
                        let n = ours_of(g).count();
                        let shown = ours_of(g).filter(|l| on_now.contains(l)).count();
                        let rgb = if shown > 0 { accent } else { pal().muted };
                        (data.groups[g].key, format!("{shown} / {n}"), rgb)
                    }
                    _ => ("@regions", map::region::told(&of.layers.3, lang), accent),
                };
                let word = checklist::word(lang, word);
                // (A group's name gives way to its numbers, another's says
                // more than what is set there.)
                let least = if matches!(line, Line::Group(_)) {
                    0.0
                } else {
                    cv.width(word, head_f) + 12.0 * k
                };
                let now = cut(&mut cv, &now, small_f, end - x - 26.0 * k - least);
                cv.text_right(end, small_top(cy, small_f), &now, small_f, rgb);
                end -= cv.width(&now, small_f) + 8.0 * k;
                word
            }
            Line::Set(_) | Line::Everywhere => {
                on = match line {
                    Line::Set(_) => set.is_some_and(|s| s.1),
                    _ => of.layers.3.is_empty(),
                };
                let (cx, r) = (x + 20.0 * k, 7.5 * k);
                cv.ring(cx, cy, r, 2.0 * k, if on { bright } else { pal().muted });
                if on {
                    cv.disc(cx, cy, r * 0.5, bright);
                }
                x += 12.0 * k;
                match line {
                    Line::Set(_) => set.map_or("", |s| s.0.as_str()),
                    _ => checklist::word(lang, "@whole_leonida"),
                }
            }
            Line::Region(r) => {
                on = of.layers.3.contains(&r);
                x += 8.0 * k;
                tick_box(&mut cv, (x, cy), 17.0 * k, k, on, bright);
                end = region_found(&mut cv, found[r], (end, cy), k);
                map::region::name(r)
            }
            Line::Whole(all) => {
                all_or_none(&mut cv, mid, all);
                checklist::word(lang, if all { "@show_all" } else { "@clear" })
            }
            Line::WholeOf(g) => {
                let all = !ours_of(g).all(|l| on_now.contains(&l));
                x += 8.0 * k;
                all_or_none(&mut cv, mid + 8.0 * k, all);
                checklist::word(lang, if all { "@show_all" } else { "@clear" })
            }
            Line::Counted => {
                cv.star(mid, cy, 7.5 * k, bright);
                checklist::word(lang, "@counted")
            }
            Line::HideDone => {
                tick_box(&mut cv, (x, cy), 17.0 * k, k, of.layers.1, bright);
                checklist::word(lang, "@hide_done")
            }
            Line::Layer(l) => {
                on = on_now.contains(&l);
                x += 8.0 * k;
                tick_box(&mut cv, (x, cy), 17.0 * k, k, on, bright);
                let layer = &data.layers[l];
                let r = 11.0 * k;
                let at = (x + 26.0 * k + r, cy);
                sign(&mut cv, at, r, layer.icon, Style::of_layer(layer), !on);
                x += 30.0 * k;
                if layer.ticks {
                    let (done, n) = map::region::of_layer(&of.layers.3, l);
                    let text = format!("{done}/{n}");
                    cv.text_right(end, small_top(cy, small_f), &text, small_f, pal().subtle);
                    end -= cv.width(&text, small_f) + 8.0 * k;
                }
                map::layer_name(lang, layer)
            }
            Line::Under(_) | Line::NoMatch => "",
        };
        x += 26.0 * k;
        let f = if line.folds().is_some() {
            head_f
        } else {
            name_f
        };
        let rgb = if stopped {
            pal().subtle
        } else if on || chosen == i {
            pal().white
        } else {
            pal().muted
        };
        let name = cut(&mut cv, name, f, end - x);
        cv.text(x, small_top(cy, f), &name, f, rgb);
    }
    // Its heading and its buttons, over the rows that go on under them.
    let foot = (HEAD + ROOM) * k;
    let below = cv.h as f32;
    gui::window_in(&mut cv, (0.0, 0.0, w, HEAD * k), k);
    gui::window_in(&mut cv, (0.0, foot, w, below), k);
    for y in [HEAD * k, foot] {
        cv.rect(0.0, y - 0.5 * k, w, y + 0.5 * k, pal().track);
    }
    let title_f = paint::font(18.0 * k, 600);
    let cy = HEAD / 2.0 * k;
    let ours = (0..data.layers.len()).filter(|&l| !map::games_own(l));
    let count = format!("{} / {}", on_now.len(), ours.count());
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
    // What the chosen row is for, or why it does nothing.
    let line = lines[chosen];
    let about = told(lang, line, of);
    let rgb = if stopped(line, of.locked, &of.trip).is_some() {
        accent
    } else {
        pal().muted
    };
    let about = wrapped(&mut cv, &about, small_f, w - 2.0 * m, 2);
    for (i, l) in about.iter().enumerate() {
        let cy = foot + (17.0 + 17.0 * i as f32) * k;
        cv.text(m, small_top(cy, small_f), l.trim_end(), small_f, rgb);
    }
    let p = crate::glyphs_own(of.device, c);
    let words = words(lang);
    let shuts = if of.query.is_empty() {
        words.close
    } else {
        words.clear
    };
    let (kp, white) = (k * 0.85, pal().muted);
    let first = foot + 60.0 * k;
    let back = p.back.first().map_or(&[][..], std::slice::from_ref);
    let confirm = p.confirm.first().map_or(&[][..], std::slice::from_ref);
    let mut x = m;
    if let Some(does) = does(lang, line, of) {
        x = crate::pressed_prompt(&mut cv, confirm, does, m, first, kp, white, &[]) + 14.0 * k;
    }
    crate::pressed_prompt(&mut cv, back, shuts, x, first, kp, white, &[]);
    let list_word = checklist::word(lang, "@mf_list");
    let second = foot + 91.0 * k;
    // (Of two tabs' buttons the next one's.)
    let list = p.filter.last().map_or(&[][..], std::slice::from_ref);
    let x = crate::pressed_prompt(&mut cv, list, list_word, m, second, kp, white, &[]);
    let seek = checklist::word(lang, "@b_search").to_lowercase();
    let find = if p.search.is_empty() {
        &p.find
    } else {
        &p.search
    };
    if !find.is_empty() && line != Line::Seek && !of.taken {
        let room = w - m - x - 14.0 * k;
        let wide = glyphs_wide(&mut cv, find, kp) + cv.width(&seek, paint::font(17.0 * kp, 400));
        if wide < room {
            crate::pressed_prompt(&mut cv, find, &seek, x + 14.0 * k, second, kp, white, &[]);
        }
    }
    cv.outline(FILTER_ROUND * k, 1.5 * k, pal().track);
    Some((cv, spots))
}

/// The filter as the editor of the places shows it, and how round it is.
pub(crate) fn filter_sample(c: &Config, k: f32) -> Option<(Canvas, f32)> {
    Some((filter_as(c, k, !map::over_hidden())?, FILTER_ROUND * k))
}

/// The upper part of the filter, its switch on, in the middle of `w` by `h`.
pub(crate) fn filter_switch(c: &Config, (w, h): (f32, f32), k: f32) -> Option<Canvas> {
    let mut cv = Canvas::new(w as u32, h as u32)?;
    let mut of = filter_as(c, k, true)?;
    gui::ground(&mut cv, k);
    let at = (((w - of.w as f32) / 2.0).round(), (14.0 * k).round());
    gui::lay(&mut cv, at, &mut of, FILTER_ROUND * k, k);
    Some(cv)
}

/// The filter open, its first row chosen.
fn filter_as(c: &Config, k: f32, icons: bool) -> Option<Canvas> {
    let of = FilterFor {
        open: true,
        at: Line::Icons,
        scroll: 0.0,
        sets: None,
        set: sets_for(false).1,
        unfolded: None,
        query: String::new(),
        taken: false,
        layers: map::over_for(),
        icons,
        locked: map::over_locked(),
        trip: (None, None, true),
        device: device_now(),
        theme: gui::dress(c),
        k: k.to_bits(),
    };
    Some(filter_canvas(c, &of)?.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_has_what_the_game_does_not_show() {
        let folded = lines(None, false);
        assert_eq!(lines(None, true).len(), folded.len() + 1);
        // Each fold has what is under it, and nothing else changes.
        let under = |fold: Fold| lines(Some(fold), false).len() - folded.len();
        assert_eq!(under(Fold::Sets), map::sets::all().len());
        assert_eq!(under(Fold::Regions), 1 + map::region::count());
        let groups = folded.iter().filter_map(|l| match l {
            Line::Group(g) => Some(*g),
            _ => None,
        });
        let mut kinds = Vec::new();
        for g in groups {
            let lines = lines(Some(Fold::Group(g)), false);
            kinds.extend(lines.iter().filter_map(|l| match l {
                Line::Layer(l) => Some(*l),
                _ => None,
            }));
            assert!(lines.contains(&Line::WholeOf(g)));
        }
        let mut ours: Vec<usize> = (0..map::data().layers.len())
            .filter(|&l| !map::games_own(l))
            .collect();
        kinds.sort_unstable();
        ours.sort_unstable();
        assert_eq!(kinds, ours);
        // Each is come to, down and up again, in sight.
        let lines = &lines(Some(Fold::Regions), true)[..];
        let (mut at, mut seen, mut scroll) = (0, 1, 0.0);
        while next(lines, at, true) != at {
            at = next(lines, at, true);
            seen += 1;
            scroll = scrolled(lines, at, scroll);
            let top: f32 = lines[..at].iter().map(|&l| high(l)).sum();
            assert!(
                top >= scroll && top + high(lines[at]) <= scroll + ROOM + 0.1,
                "{at}"
            );
        }
        assert_eq!(seen, lines.len());
        for _ in 0..lines.len() {
            at = next(lines, at, false);
        }
        assert_eq!((at, scrolled(lines, at, scroll)), (0, 0.0));
    }

    /// What is typed finds the kinds called so, whatever is folded, each
    /// under its group; what no kind is called, nothing.
    #[test]
    fn a_kind_is_found_by_its_name() {
        let d = map::data();
        let kinds = |lines: &[Line]| -> Vec<usize> {
            let of = |l: &Line| match l {
                Line::Layer(l) => Some(*l),
                _ => None,
            };
            lines.iter().filter_map(of).collect()
        };
        for lang in Lang::ALL {
            for l in (0..d.layers.len()).filter(|&l| !map::games_own(l)) {
                let name = map::layer_name(lang, &d.layers[l]);
                let lines = found(&format!(" {} ", name.to_uppercase()), lang);
                assert!(kinds(&lines).contains(&l), "{lang:?} {name}");
                assert_eq!((lines[0], next(&lines, 0, false)), (Line::Seek, 0));
                // (Not the name of a group.)
                assert!(matches!(lines[1], Line::Under(_)) && next(&lines, 0, true) == 2);
            }
            let none = found("qqqq", lang);
            assert_eq!(none, [Line::Seek, Line::NoMatch]);
            assert_eq!(next(&none, 0, true), 0);
        }
        assert_eq!(lines_for(None, false, "", Lang::Pl), lines(None, false));
    }

    /// The lock and a map with nothing to go to stop some rows, and say so.
    #[test]
    fn a_row_that_does_nothing_says_why() {
        let (free, none) = ((None, None, true), (None, None, false));
        let route = Line::Trip(trip::Kind::Route);
        for line in lines(Some(Fold::Group(0)), true) {
            let locked = stopped(line, true, &free);
            assert_eq!(locked.is_some(), line.locks(), "{line:?}");
            assert_eq!(stopped(line, false, &free), None);
        }
        assert_eq!(stopped(route, false, &none), Some(Stopped::Nowhere));
        assert_eq!(stopped(Line::Lock, true, &none), None);
        for lang in Lang::ALL {
            let mut of = filter_for(1.0);
            (of.locked, of.trip) = (true, none);
            for line in [Line::HideDone, route] {
                assert!(!told(lang, line, &of).is_empty() && does(lang, line, &of).is_none());
            }
            assert!(does(lang, Line::Lock, &of).is_some());
        }
    }

    #[test]
    fn a_card_keeps_off_the_pin_and_the_edges() {
        let (size, area) = ((340.0, 400.0), (1920.0, 1080.0));
        let filter = [[110.0, 400.0, 428.0, 990.0]];
        let at = |x: f32, y: f32| card_place((x, y), size, area, &filter, 1.0);
        assert_eq!(at(960.0, 540.0), (536, 340));
        // No room at its left: at its right.
        assert_eq!(at(700.0, 540.0), (784, 340));
        assert_eq!((at(960.0, 110.0).1, at(960.0, 1070.0).1), (112, 656));
        // A wide screen's cross is larger than its height tells.
        let wide = card_place((1720.0, 720.0), size, (3440.0, 1440.0), &[], 4.0 / 3.0);
        assert!(wide.0 as f32 + size.0 <= 1720.0 - 149.0);
    }

    #[test]
    fn a_slab_lies_over_what_is_there() {
        let mut c = Canvas::new(20, 20).unwrap();
        c.fill([200, 100, 50]);
        let slab = Slab::of(c, 6.0, 255.0, 0.0, 1.0);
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
        let free = (None, None, true);
        let tour = (Some(trip::Kind::Tour), Some(700), true);
        let route = Line::Trip(trip::Kind::Route);
        let kind = (map::data().layers.iter()).position(|l| l.key == "flamingos");
        let kind = Line::Layer(kind.unwrap());
        for (name, open, device, at, unfolded, locked, trip) in [
            (
                "found flam",
                true,
                Device::PlayStation,
                kind,
                None,
                false,
                free,
            ),
            (
                "found qqqq",
                true,
                Device::Keys,
                Line::Seek,
                None,
                false,
                free,
            ),
            ("open", true, Device::PlayStation, route, None, false, free),
            (
                "locked",
                true,
                Device::Keys,
                Line::HideDone,
                None,
                true,
                free,
            ),
            (
                "nowhere",
                true,
                Device::Keys,
                route,
                None,
                false,
                (None, None, false),
            ),
            (
                "sets",
                true,
                Device::PlayStation,
                Line::Skip,
                Some(Fold::Sets),
                false,
                tour,
            ),
            (
                "regions",
                true,
                Device::Keys,
                Line::Regions,
                Some(Fold::Regions),
                false,
                free,
            ),
            (
                "group",
                true,
                Device::Xbox,
                Line::Group(1),
                Some(Fold::Group(1)),
                false,
                free,
            ),
            (
                "shut",
                false,
                Device::PlayStation,
                Line::Icons,
                None,
                false,
                free,
            ),
            (
                "shut-keys",
                false,
                Device::Keys,
                Line::Icons,
                None,
                false,
                free,
            ),
            (
                "shut-xbox",
                false,
                Device::Xbox,
                Line::Icons,
                None,
                false,
                free,
            ),
        ] {
            let (sets, set) = sets_for(unfolded == Some(Fold::Sets));
            let folded = lines(None, trip.1.is_some()).len();
            let query = name.strip_prefix("found ").unwrap_or_default();
            let lines = lines_for(unfolded, trip.1.is_some(), query, c.lang);
            let folded = folded.min(lines.len());
            let row = at_of(&lines, at);
            let of = FilterFor {
                open,
                at,
                scroll: super::unfolded(&lines, (row, lines.len() - folded), 0.0),
                sets,
                set,
                unfolded,
                query: query.to_owned(),
                taken: false,
                layers: map::over_for(),
                icons: true,
                locked,
                trip,
                device,
                theme: gui::dress(&c),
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
