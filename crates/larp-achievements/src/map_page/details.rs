//! The place pointed at on the game's own map: its buttons there, one that
//! marks it, one that shows its details and one that lists what else can be
//! done with it (`more`), and those details, or that list, on a card in the
//! middle of the screen while the game's input is ours.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::beside::{SHOWN, Slab};
use super::*;
use crate::NAV_GUIDE;
use crate::binds::{
    GAME_DETAILS, GAME_MARK, GAME_MORE, MAP_GUIDE, OVER_DETAILS, OVER_MARK, OVER_MORE,
};
use crate::{Config, config, device_now, host, more, own};

/// The place whose card shows there now, and one more (0: none).
static POINTED: AtomicUsize = AtomicUsize::new(0);
/// What its buttons do now.
static CAN: AtomicU32 = AtomicU32::new(0);
/// The details (or the list) show: every key and button is theirs.
static OPEN: AtomicBool = AtomicBool::new(false);

struct Details {
    place: usize,
    /// Which of its photos.
    photo: usize,
    /// The list of what else can be done shows, and which row is chosen.
    list: Option<usize>,
    /// The actions held as last told: none of them is a press.
    held: u32,
}

/// The buttons of a place, in the order they are shown.
const BUTTONS: [usize; 4] = [GAME_MARK, GAME_DETAILS, GAME_MORE, MAP_GUIDE];

static DETAILS: Mutex<Details> = Mutex::new(Details {
    place: 0,
    photo: 0,
    list: None,
    held: 0,
});

/// Where its card and its arrows are on the sheet, in pixels.
static CARD: Mutex<[Option<[f32; 4]>; 3]> = Mutex::new([None; 3]);
/// And the rows of the list.
static ROWS: Mutex<Vec<[f32; 4]>> = Mutex::new(Vec::new());

fn details() -> std::sync::MutexGuard<'static, Details> {
    DETAILS.lock().unwrap_or_else(PoisonError::into_inner)
}

pub(crate) fn details_open() -> bool {
    OPEN.load(Ordering::Acquire)
}

pub(crate) fn shut_details() {
    OPEN.store(false, Ordering::Release);
}

/// What pressing on a place does, as a word of the languages' files; None:
/// nothing (the game has it, or it is a shop).
fn word_for(place: usize) -> Option<&'static str> {
    match map::timer_of(place) {
        Some(on) => Some(map::timer_word(on)),
        None if map::encounter(place) => map::press_word(place),
        None => map::can_tick_now(place).map(|on| if on { "@map_done" } else { "@map_undo" }),
    }
}

/// The card of `place` shows there, or none does.
pub(super) fn points_at(place: Option<usize>) {
    let can = place.map_or(0, |p| {
        let mark = if word_for(p).is_some() { OVER_MARK } else { 0 };
        let guide = if guide::can(p) { NAV_GUIDE } else { 0 };
        OVER_DETAILS | OVER_MORE | mark | guide
    });
    CAN.store(can, Ordering::Release);
    POINTED.store(place.map_or(0, |p| p + 1), Ordering::Release);
}

/// What can be done to the place pointed at, also beside the open filter;
/// not while its details are.
fn can() -> u32 {
    if details_open() || !SHOWN.load(Ordering::Acquire) {
        return 0;
    }
    CAN.load(Ordering::Acquire)
}

/// Our places show on the game's map now.
pub fn over_shown() -> bool {
    SHOWN.load(Ordering::Acquire)
}

/// A place of ours is pointed at on the game's map: some buttons are ours.
pub fn over_place() -> bool {
    can() != 0
}

/// The pad's buttons (`PAD_*`) that are ours there now.
pub fn over_buttons() -> u32 {
    let can = can();
    let binds = &config().binds;
    BUTTONS
        .into_iter()
        .filter(|&i| can & crate::binds::ACTS[i].nav != 0)
        .fold(0, |all, i| all | binds.pad[i])
}

/// Whether the key `vk` with `mods` held is ours there now.
pub fn over_key(vk: u8, mods: u8) -> bool {
    let can = can();
    let binds = &config().binds;
    can != 0
        && vk != 0
        && BUTTONS
            .into_iter()
            .any(|i| can & crate::binds::ACTS[i].nav != 0 && binds.key[i] == (vk, mods))
}

/// Which of the place's buttons are held, as last looked at.
static HELD: AtomicU32 = AtomicU32::new(u32::MAX);

/// One of them is held for the place pointed at: whatever else it is, it is
/// that one's now.
pub(super) fn place_held() -> bool {
    let held = HELD.load(Ordering::Relaxed);
    held != u32::MAX && held & can() != 0
}

/// The pad's buttons and the keys held now, as often as they are looked at
/// while our places are on the game's map: those buttons, over a place and
/// in its details.
/// `opens`: those that open the page are held, which is all they do.
pub fn over_tick(pad: u32, held: &dyn Fn(u8) -> bool, mods: u8, opens: bool) {
    if !SHOWN.load(Ordering::Acquire) {
        HELD.store(u32::MAX, Ordering::Relaxed);
        return;
    }
    let binds = &config().binds;
    let now = BUTTONS.into_iter().fold(0, |all, i| {
        let (vk, with) = binds.key[i];
        let on = pad & binds.pad[i] != 0 || vk != 0 && with == mods && held(vk);
        all | if on { crate::binds::ACTS[i].nav } else { 0 }
    });
    let pressed = now & !HELD.swap(now, Ordering::Relaxed);
    if pressed == 0 || opens {
        return;
    }
    if details_open() {
        let (place, list) = {
            let d = details();
            (d.place, d.list.is_some())
        };
        // (Not while its lock is held: what it changes is painted.)
        match list {
            _ if pressed & if list { OVER_MORE } else { OVER_DETAILS } != 0 => shut_details(),
            true if pressed & OVER_DETAILS != 0 => details().list = None,
            false if pressed & OVER_MORE != 0 => details().list = Some(0),
            false if pressed & OVER_MARK != 0 => _ = map::press(place),
            _ => {}
        }
        return;
    }
    let pressed = pressed & can();
    let Some(place) = POINTED.load(Ordering::Acquire).checked_sub(1) else {
        return;
    };
    if pressed & (OVER_DETAILS | OVER_MORE) != 0 {
        let list = pressed & OVER_DETAILS == 0;
        // (Of a circle there are none: its exact place, then them.)
        if !list && map::circles::reveal(place) {
            return;
        }
        *details() = Details {
            place,
            photo: 0,
            list: list.then_some(0),
            held: u32::MAX,
        };
        OPEN.store(true, Ordering::SeqCst);
        // (The map shut just now: nobody would shut them.)
        if !SHOWN.load(Ordering::SeqCst) {
            shut_details();
        }
    } else if pressed & OVER_MARK != 0 {
        map::press(place);
    } else if pressed & NAV_GUIDE != 0 && guide::can(place) {
        guide::toggle(place);
    }
}

/// The actions held now, while the details show; true: they are shut to set
/// the destination, which is the game's button.
pub(super) fn details_input(held: u32) -> bool {
    let mut d = details();
    let pressed = held & !std::mem::replace(&mut d.held, held);
    if let Some(at) = d.list {
        let place = d.place;
        drop(d);
        list_input(place, at, pressed);
        return false;
    }
    if pressed & crate::NAV_BACK != 0 {
        shut_details();
    } else if pressed & crate::NAV_CONFIRM != 0 {
        shut_details();
        return device_now() != Device::Keys;
    } else if pressed & (crate::NAV_LEFT | crate::NAV_RIGHT) != 0 {
        turn(&mut d, pressed & crate::NAV_RIGHT != 0);
    }
    false
}

/// The same in the list of what else can be done with `place`, its row `at`
/// chosen.
fn list_input(place: usize, at: usize, pressed: u32) {
    let n = more::acts_there(place).len();
    if pressed & crate::NAV_BACK != 0 {
        shut_details();
    } else if pressed & crate::NAV_CONFIRM != 0 {
        list_choose(place, at);
    } else if pressed & crate::NAV_UP != 0 {
        details().list = Some((at.min(n) + n - 1) % n);
    } else if pressed & crate::NAV_DOWN != 0 {
        details().list = Some((at + 1) % n);
    }
}

/// Row `at` of the list is done: a note is written in the page's own window,
/// which opens for it alone; the place is on the route, and the list stays to
/// say so; the player is taken there, the map shut first.
fn list_choose(place: usize, at: usize) {
    let Some(&act) = more::acts_there(place).get(at) else {
        return;
    };
    let on_route = || own::route().iter().any(|s| s.0 == place);
    let was = on_route();
    if more::at_once(act, place) {
        // (Put on the route here, the way there shows at once: nothing here
        // tells that it is begun on the page. A trip that goes on stays.)
        if act == more::Act::Route && !was && on_route() && trip::kind().is_none() {
            trip::go(trip::Kind::Own, trip::Of::Route);
        }
        // (The mod's own map may show beside the game.)
        crate::refresh_board();
        // (With the photo its rows go.)
        if matches!(act, more::Act::SharePhoto | more::Act::DropPhoto) {
            shut_details();
        }
        return;
    }
    shut_details();
    if act == more::Act::Note {
        crate::entry::only(crate::entry::About::Note(place));
    } else if let Some(to) = more::takes_to(act, place) {
        host().teleport(to);
        host().leave_map();
    }
}

/// The mouse at `(x, y)` of the sheet: the row there is chosen.
pub(super) fn list_pointer((x, y): (f32, f32)) {
    if let Some(i) = row_at((x, y)) {
        let mut d = details();
        if d.list.is_some() {
            d.list = Some(i);
        }
    }
}

fn row_at((x, y): (f32, f32)) -> Option<usize> {
    let rows = ROWS.lock().unwrap_or_else(PoisonError::into_inner);
    (rows.iter()).position(|r| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y))
}

fn turn(d: &mut Details, on: bool) {
    let n = map::photos_of(d.place).len();
    if n > 1 {
        d.photo = map::turned(d.photo, n, on);
    }
}

/// Pressed with the mouse at `(x, y)` of the sheet: an arrow turns the
/// photo, and beside the card they are shut.
pub(super) fn details_click((x, y): (f32, f32)) {
    let on = |r: &Option<[f32; 4]>| {
        r.is_some_and(|r| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y))
    };
    let [card, back, next] = *CARD.lock().unwrap_or_else(PoisonError::into_inner);
    let (place, list) = {
        let d = details();
        (d.place, d.list.is_some())
    };
    if let Some(i) = row_at((x, y)).filter(|_| list) {
        details().list = Some(i);
        list_choose(place, i);
        return;
    }
    if on(&back) || on(&next) {
        turn(&mut details(), on(&next));
    } else if card.is_some() && !on(&card) {
        shut_details();
    }
}

/// What the card's buttons, and the details, are painted of.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Painted {
    device: Device,
    /// The buttons' own, as they are set.
    pads: [u32; BUTTONS.len()],
    keys: [(u8, u8); BUTTONS.len()],
    /// The player can be taken elsewhere.
    teleports: bool,
    /// The look of the icons.
    theme: gui::Dress,
    /// The details: their place and photo.
    pub(super) open: Option<(usize, usize)>,
    /// The list in their stead: its row chosen.
    pub(super) list: Option<usize>,
    /// What the list's rows change: it is on the route, the route is full,
    /// it was visited.
    kept: [bool; 3],
    /// The second, where a timer of the place is told.
    second: Option<u64>,
    /// Whether the place is only a circle.
    circle: bool,
    /// The player's own photo of it.
    photo: Option<usize>,
    guide: (bool, bool),
}

impl Painted {
    pub(super) fn on_place(mut self, place: usize) -> Self {
        self.guide = (guide::can(place), guide::to() == Some(place));
        self
    }
}

/// The same with no details open: of the card.
pub(super) fn painted_card() -> Painted {
    Painted {
        open: None,
        list: None,
        ..painted_of()
    }
}

pub(super) fn painted_of() -> Painted {
    let binds = &config().binds;
    let (open, list) = if details_open() {
        let d = details();
        (Some((d.place, d.photo)), d.list)
    } else {
        (None, None)
    };
    let place = open.map(|o| o.0);
    let place = place.or_else(|| POINTED.load(Ordering::Acquire).checked_sub(1));
    Painted {
        device: device_now(),
        pads: BUTTONS.map(|i| binds.pad[i]),
        keys: BUTTONS.map(|i| binds.key[i]),
        teleports: config().teleport && host().teleports(),
        theme: gui::dress(config()),
        open,
        list,
        kept: place.map_or([false; 3], |p| {
            let route = own::route();
            let on = route.iter().any(|s| s.0 == p);
            [on, route.len() >= own::STOPS, own::visited_at(p).is_some()]
        }),
        second: place.and_then(cooldown::status).map(|_| crate::now()),
        circle: place.and_then(map::circles::vague).is_some(),
        photo: place.and_then(photos::of),
        guide: (false, false),
    }
}

/// Buttons, and what they do.
type Does = (Vec<Glyph>, String);

/// What the buttons do to `place`; `open`: in its details.
fn does(c: &Config, device: Device, place: usize, open: bool) -> Vec<Does> {
    let ps = device == Device::PlayStation;
    let on = |i: usize| -> Vec<Glyph> {
        let button = c.binds.of(i, device != Device::Keys);
        button.glyph(ps).into_iter().collect()
    };
    let word = |key| checklist::word(c.lang, key).to_owned();
    let mut all = Vec::new();
    if let Some(key) = word_for(place) {
        all.push((on(GAME_MARK), crate::welcome::large(&word(key))));
    }
    let more = (on(GAME_MORE), more::told(c.lang).to_owned());
    if open {
        all.push(more);
        if device != Device::Keys {
            all.push((vec![crate::pad_glyph(0x1000, ps)], word("@b_route")));
        }
        let mut back = on(GAME_DETAILS);
        back.push(if device == Device::Keys {
            Glyph::Key("Esc".into())
        } else {
            crate::pad_glyph(0x2000, ps)
        });
        all.push((back, word("@b_close")));
    } else {
        let key = if map::circles::vague(place).is_some() {
            "@circle_show"
        } else {
            "@details"
        };
        all.push((on(GAME_DETAILS), word(key)));
        all.push(more);
    }
    all.retain(|d| !d.0.is_empty());
    all
}

pub(super) fn glyphs_wide(c: &mut Canvas, glyphs: &[Glyph], k: f32) -> f32 {
    let each = glyphs.iter().map(|g| {
        let g = pressed_glyph(c, g, -1000.0, -1000.0, k, false);
        g + 5.0 * k
    });
    each.sum()
}

/// The buttons of the card about `place`, one under the other, and how high
/// they are; painted at `(x, y)` where it is to be painted (`on`).
pub(super) fn buttons(
    c: &Config,
    of: &Painted,
    place: usize,
    on: Option<(&mut Canvas, f32, f32)>,
    room: f32,
    k: f32,
) -> f32 {
    let step = 30.0 * k;
    let mut all = does(c, of.device, place, false);
    if of.guide.0 {
        let pad = of.device != Device::Keys;
        let button = c.binds.of(MAP_GUIDE, pad);
        if let Some(glyph) = button.glyph(of.device == Device::PlayStation) {
            let key = if of.guide.1 { "@unguide" } else { "@b_guide" };
            all.insert(0, (vec![glyph], checklist::word(c.lang, key).to_owned()));
        }
    }
    if let Some((cv, x, mut y)) = on {
        for (glyphs, word) in &all {
            let cy = y + step / 2.0;
            let mut at = x;
            for g in glyphs {
                at += pressed_glyph(cv, g, at, cy, k * 0.85, false) + 5.0 * k;
            }
            let at = at.max(x + 30.0 * k) + 4.0 * k;
            let (word, f) = crate::gear_fit(cv, word, paint::font(15.0 * k, 600), x + room - at);
            cv.text(at, small_top(cy, f), &word, f, pal().white);
            y += step;
        }
    }
    step * all.len() as f32
}

/// How wide the details are, in units, and how high at the most.
const WIDE: f32 = 900.0;
pub(super) const TALL: f32 = 980.0;

/// The details of `place`, its `photo`th photo large.
pub(super) fn details_card(
    c: &Config,
    of: &Painted,
    (place, photo): (usize, usize),
    k: f32,
) -> Option<(Slab, [Option<[f32; 4]>; 2])> {
    crate::use_list_look(c);
    let (lang, accent) = (c.lang, accent_of(c));
    let had = checklist::places_had()[place];
    let (w, m) = (WIDE * k, 28.0 * k);
    let inner = w - 2.0 * m;
    let name_f = paint::font(28.0 * k, 600);
    let text_f = paint::font(19.0 * k, 400);
    let mut one = Canvas::new(1, 1)?;
    let name = wrapped(&mut one, &map::place_name(lang, place), name_f, inner, 2);
    let mut lines: Vec<(String, Rgb)> = Vec::new();
    let mut put = |text: &str, most: usize, rgb: Rgb| {
        if !text.is_empty() {
            let of = wrapped(&mut one, text, text_f, inner, most).into_iter();
            lines.extend(of.map(|l| (l, rgb)));
        }
    };
    put(&of_what(lang, place), 1, accent);
    if let Some(status) = cooldown::status(place) {
        for told in cooldown::told(lang, &status) {
            put(&told, 1, accent);
        }
    }
    said_of(&mut put, lang, place);
    if let Some(been) = went::been(lang, place) {
        put(&been, 1, accent);
    }
    if let Some(note) = own::note(place) {
        let word = checklist::word(lang, "@note");
        put(&format!("{word}: {note}"), 5, accent);
    }
    let photos = map::photos_of(place);
    let n = photos.len();
    let photo = photo.min(n.saturating_sub(1));
    let photo_h = if n > 0 { w * 9.0 / 16.0 } else { 0.0 };
    let (name_step, step, foot) = (36.0 * k, 25.0 * k, 58.0 * k);
    let done = had.done();
    let tall = photo_h
        + m * 0.8
        + name_step * name.len() as f32
        + step * (lines.len() + usize::from(done)) as f32
        + 16.0 * k
        + foot;
    // What there is to take from a hideout has a column beside all that.
    let take = !map::gangs::things(place).is_empty();
    let beside = if take { TAKE_WIDE * k } else { 0.0 };
    let tall = tall.max(take_column(None, lang, place, (0.0, k), accent));
    let mut cv = Canvas::new((w + beside).round() as u32, tall.round() as u32)?;
    gui::window(&mut cv, k);
    let mut arrows = [None; 2];
    if let Some(&i) = photos.get(photo) {
        let _ = put_photo(&mut cv, i, (0.0, 0.0, w, photo_h), 0.0);
        own_label(&mut cv, c, i, (6.0 * k, 6.0 * k), 1.2 * k);
        if n > 1 {
            let (r, cy) = (22.0 * k, photo_h / 2.0);
            arrows = [(16.0 * k + r, -1.0), (w - 16.0 * k - r, 1.0)].map(|(cx, way)| {
                cv.disc(cx, cy, r, DARK);
                let (tip, end) = (cx + way * 5.0 * k, cx - way * 4.0 * k);
                for dy in [-9.0 * k, 9.0 * k] {
                    cv.line((end, cy + dy), (tip, cy), 3.0 * k, [0xff; 3]);
                }
                let m = r + 8.0 * k;
                Some([cx - m, cy - m, cx + m, cy + m])
            });
            let f = paint::font(16.0 * k, 600);
            let text = format!("{} / {n}", photo + 1);
            let wide = cv.width(&text, f) + 24.0 * k;
            let (x, cy) = (w - 14.0 * k - wide, photo_h - 28.0 * k);
            cv.rounded(x, cy - 15.0 * k, x + wide, cy + 15.0 * k, 15.0 * k, DARK);
            cv.text(x + 12.0 * k, small_top(cy, f), &text, f, [0xff; 3]);
        }
    }
    let mut y = photo_h + m * 0.8;
    for l in &name {
        let top = small_top(y + name_step / 2.0, name_f);
        cv.text(m, top, l.trim_end(), name_f, pal().white);
        y += name_step;
    }
    if done {
        let cy = y + step / 2.0;
        tick_box(&mut cv, (m, cy), 18.0 * k, k, true, accent);
        let word = checklist::word(lang, done_word(had));
        cv.text(
            m + 26.0 * k,
            small_top(cy, text_f),
            word,
            text_f,
            pal().white,
        );
        y += step;
    }
    for (l, rgb) in &lines {
        let top = small_top(y + step / 2.0, text_f);
        cv.text(m, top, l.trim_end(), text_f, *rgb);
        y += step;
    }
    if take {
        cv.rect(w, 0.0, w + (1.0 * k).max(1.0), tall, pal().track);
        take_column(Some(&mut cv), lang, place, (w, k), accent);
    }
    // What its buttons do, under a line, at the foot.
    y = (y + 16.0 * k).max(tall - foot);
    cv.rect(m, y, w - m, y + (1.0 * k).max(1.0), pal().track);
    let cy = y + foot / 2.0;
    let all = does(c, of.device, place, true);
    foot_of(&mut cv, &all, (m, cy, inner), k);
    let r = 16.0 * k;
    if !gui::worn() {
        cv.outline(r, 1.5 * k, pal().track);
    }
    Some((Slab::of(cv, r, 255.0, photo_h, k), arrows))
}

/// How wide the list is, in units.
const LIST_WIDE: f32 = 560.0;

/// The list of what else can be done with `place`, its row `at` chosen, and
/// where its rows are.
pub(super) fn list_card(
    c: &Config,
    of: &Painted,
    (place, at): (usize, usize),
    k: f32,
) -> Option<(Slab, Vec<[f32; 4]>)> {
    crate::use_list_look(c);
    let (lang, accent) = (c.lang, accent_of(c));
    let (w, m, pad) = (LIST_WIDE * k, 24.0 * k, 10.0 * k);
    let inner = w - 2.0 * m;
    let name_f = paint::font(24.0 * k, 600);
    let text_f = paint::font(17.0 * k, 400);
    let row_f = paint::font(20.0 * k, 600);
    let mut one = Canvas::new(1, 1)?;
    let name = wrapped(&mut one, &map::place_name(lang, place), name_f, inner, 2);
    let what = one.fitted(&of_what(lang, place), text_f, inner);
    // (What was written about it, and where it is on the route: what the
    // rows change.)
    let note = own::note(place).map(|note| {
        let word = checklist::word(lang, "@note");
        wrapped(&mut one, &format!("{word}: {note}"), text_f, inner, 3)
    });
    let note = note.unwrap_or_default();
    let acts = more::acts_there(place);
    let (name_step, step, row, foot) = (31.0 * k, 23.0 * k, 46.0 * k, 54.0 * k);
    let head = m * 0.8 + name_step * name.len() as f32 + step * (1 + note.len()) as f32 + 12.0 * k;
    let tall = head + row * acts.len() as f32 + 12.0 * k + foot;
    let mut cv = Canvas::new(w.round() as u32, tall.round() as u32)?;
    gui::window(&mut cv, k);
    let mut y = m * 0.8;
    for l in &name {
        let top = small_top(y + name_step / 2.0, name_f);
        cv.text(m, top, l.trim_end(), name_f, pal().white);
        y += name_step;
    }
    let lines = std::iter::once((&what, accent)).chain(note.iter().map(|l| (l, pal().muted)));
    for (l, rgb) in lines {
        let top = small_top(y + step / 2.0, text_f);
        cv.text(m, top, l.trim_end(), text_f, rgb);
        y += step;
    }
    y = head;
    let mut rows = Vec::new();
    for (i, &act) in acts.iter().enumerate() {
        let r = [m - pad, y, w - m + pad, y + row];
        let on = i == at;
        if on {
            cv.rounded(r[0], r[1], r[2], r[3], 9.0 * k, accent);
        }
        let rgb = if on { gui::on(accent) } else { pal().white };
        let word = cv.fitted(&more::word(lang, act, place), row_f, inner);
        cv.text(m, small_top(y + row / 2.0, row_f), &word, row_f, rgb);
        rows.push(r);
        y += row;
    }
    y += 12.0 * k;
    cv.rect(m, y, w - m, y + (1.0 * k).max(1.0), pal().track);
    let ps = of.device == Device::PlayStation;
    let (go, back) = match of.device {
        Device::Keys => (Glyph::Key("Enter".into()), Glyph::Key("Esc".into())),
        _ => (crate::pad_glyph(0x1000, ps), crate::pad_glyph(0x2000, ps)),
    };
    let choose = crate::welcome::large(checklist::word(lang, "@b_confirm"));
    let close = checklist::word(lang, "@b_close").to_owned();
    foot_of(
        &mut cv,
        &[(vec![go], choose), (vec![back], close)],
        (m, y + foot / 2.0, inner),
        k,
    );
    let r = 16.0 * k;
    if !gui::worn() {
        cv.outline(r, 1.5 * k, pal().track);
    }
    Some((Slab::of(cv, r, 255.0, 0.0, k), rows))
}

/// Buttons and what they do, beside each other from `x` on, in `room`.
fn foot_of(cv: &mut Canvas, all: &[Does], (x, cy, room): (f32, f32, f32), k: f32) {
    let f = paint::font(17.0 * k, 600);
    let (gk, gap) = (k * 0.95, 30.0 * k);
    let wide: f32 = (all.iter())
        .map(|(g, t)| glyphs_wide(cv, g, gk) + 4.0 * k + cv.width(t, f) + gap)
        .sum();
    let less = (room / (wide - gap).max(1.0)).min(1.0);
    let (gk, gap) = (gk * less, gap * less);
    let mut x = x;
    for (glyphs, word) in all {
        for g in glyphs {
            x += pressed_glyph(cv, g, x, cy, gk, false) + 5.0 * gk;
        }
        x += 4.0 * k * less;
        let f = paint::font(17.0 * k * less, 600);
        cv.text(x, small_top(cy, f), word, f, pal().white);
        x += cv.width(word, f) + gap;
    }
}

/// How wide the column of what there is to take is, in units.
const TAKE_WIDE: f32 = 380.0;

/// How wide the details of `place` are, in units.
pub(super) fn details_wide(place: usize) -> f32 {
    let take = !map::gangs::things(place).is_empty();
    WIDE + if take { TAKE_WIDE } else { 0.0 }
}

/// What there is to take from the hideout `place`, from `x` on, each with
/// its box and where it lies; how high it is. Without a picture only that.
fn take_column(
    mut on: Option<&mut Canvas>,
    lang: Lang,
    place: usize,
    (x, k): (f32, f32),
    accent: Rgb,
) -> f32 {
    let Some(mut one) = Canvas::new(1, 1) else {
        return 0.0;
    };
    let (pad, boxed) = (24.0 * k, 28.0 * k);
    let (x0, x1) = (x + pad, x + TAKE_WIDE * k - pad);
    let head_f = paint::font(19.0 * k, 600);
    let at_f = paint::font(17.0 * k, 400);
    let (row, line) = (27.0 * k, 22.0 * k);
    let mut y = pad;
    if let Some(cv) = on.as_deref_mut() {
        let (n, of) = map::gangs::had_of(place);
        let (top, count) = (small_top(y + row / 2.0, head_f), format!("{n}/{of}"));
        cv.text_right(x1, top, &count, head_f, accent);
        let room = x1 - x0 - cv.width(&count, head_f) - 12.0 * k;
        let word = cv.fitted(checklist::word(lang, "@take"), head_f, room);
        cv.text(x0, top, &word, head_f, accent);
    }
    y += row + 10.0 * k;
    let had = checklist::places_had();
    for &t in map::gangs::things(place) {
        if let Some(cv) = on.as_deref_mut() {
            let cy = y + row / 2.0;
            had_box(cv, (x0, cy), 19.0 * k, k, had[t], accent);
            let name = map::gangs::thing_name(lang, t);
            let name = cv.fitted(&name, head_f, x1 - x0 - boxed);
            let top = small_top(cy, head_f);
            cv.text(x0 + boxed, top, &name, head_f, pal().white);
        }
        y += row;
        for l in wrapped(&mut one, map::place_hint(lang, t), at_f, x1 - x0 - boxed, 5) {
            if let Some(cv) = on.as_deref_mut() {
                let top = small_top(y + line / 2.0, at_f);
                cv.text(x0 + boxed, top, l.trim_end(), at_f, pal().muted);
            }
            y += line;
        }
        y += 12.0 * k;
    }
    y + pad - 12.0 * k
}

/// What is said of a place, whole, and what it is near.
fn said_of(put: &mut dyn FnMut(&str, usize, Rgb), lang: Lang, place: usize) {
    let hint = match map::place_hint(lang, place) {
        "" => what_is(lang, place, true),
        hint => hint,
    };
    put(hint, 7, pal().white);
    let (inside, card) = map::place_inside(lang, place);
    put(inside, 2, pal().muted);
    put(card, 3, pal().muted);
    put(map::place_near(lang, place).as_str(), 2, pal().muted);
}

/// How a place done is told of: by the player, or by the game.
pub(super) fn done_word(had: Had) -> &'static str {
    if had == Had::Own {
        "@by_you_tag"
    } else {
        "@done"
    }
}

/// The card `size` big is at `at` on the sheet, its arrows on it.
pub(super) fn details_put(at: (i32, i32), size: (i32, i32), arrows: [Option<[f32; 4]>; 2]) {
    let (x, y) = (at.0 as f32, at.1 as f32);
    let moved = |r: [f32; 4]| [r[0] + x, r[1] + y, r[2] + x, r[3] + y];
    let card = moved([0.0, 0.0, size.0 as f32, size.1 as f32]);
    *CARD.lock().unwrap_or_else(PoisonError::into_inner) =
        [Some(card), arrows[0].map(moved), arrows[1].map(moved)];
}

/// The same of the list, with its rows.
pub(super) fn list_put(at: (i32, i32), size: (i32, i32), rows: &[[f32; 4]]) {
    details_put(at, size, [None; 2]);
    let (x, y) = (at.0 as f32, at.1 as f32);
    *ROWS.lock().unwrap_or_else(PoisonError::into_inner) = (rows.iter())
        .map(|r| [r[0] + x, r[1] + y, r[2] + x, r[3] + y])
        .collect();
}

/// All of the sheet darker, for the details on it.
pub(super) fn darker(px: &mut [u32]) {
    for p in px {
        *p = super::over::part(*p, 140);
        let a = (*p >> 24) + 116;
        *p = *p & 0x00ff_ffff | a.min(255) << 24;
    }
}

/// `place` is the one pointed at.
#[cfg(test)]
pub(crate) fn point_for_tests(place: Option<usize>) {
    points_at(place);
}

/// The list that shows: its place and row, and its picture where asked for.
#[cfg(test)]
pub(crate) fn list_for_tests(png: Option<&std::path::Path>) -> Option<(usize, usize)> {
    let of = painted_of();
    let (place, at) = (of.open?.0, of.list?);
    if let Some(png) = png {
        let (large, _) = list_card(config(), &of, (place, at), 1.0)?;
        let card = super::beside::card_about(config(), &painted_card(), place, 1.0)?;
        for (s, png) in [
            (large, png.to_owned()),
            (card, png.with_extension("karta.png")),
        ] {
            let mut px = vec![0xff40_4046u32; (s.w * s.h) as usize];
            s.lay(&mut px, (s.w, s.h), (0, 0));
            let of = |p: &u32| [(p >> 16) as u8, (p >> 8) as u8, *p as u8];
            let rgb: Vec<[u8; 3]> = px.iter().map(of).collect();
            crate::welcome::tests_png(&png, s.w as u32, s.h as u32, &rgb);
        }
    }
    Some((place, at))
}

/// The card, the details and the list of `place`, the filter and the bars,
/// each as wide as high and in red, green and blue, as they are over the
/// game's map.
#[cfg(test)]
pub(crate) fn cards_for_tests(c: &Config, place: usize) -> Vec<(&'static str, u32, u32, Vec<Rgb>)> {
    let mut of = painted_of();
    (of.device, of.open, of.theme) = (Device::Xbox, Some((place, 0)), gui::dress(c));
    let row = more::acts_there(place).len().saturating_sub(2);
    let all = [
        ("karta", beside::card_about(c, &of, place, 1.0)),
        (
            "szczegoly",
            details_card(c, &of, (place, 0), 1.0).map(|s| s.0),
        ),
        ("lista", list_card(c, &of, (place, row), 1.0).map(|s| s.0)),
        (
            "filtr",
            beside::filter_sample(c, 1.0).map(|(cv, r)| Slab::of(cv, r, 250.0, 0.0, 1.0)),
        ),
        (
            "paski",
            super::panel_sample(c, 1.0).map(|(cv, r)| Slab::of(cv, r, 250.0, 0.0, 1.0)),
        ),
    ];
    (all.into_iter())
        .map(|(name, slab)| {
            let s = slab.unwrap();
            let mut px = vec![0xff40_4046u32; (s.w * s.h) as usize];
            s.lay(&mut px, (s.w, s.h), (0, 0));
            let rgb = px
                .iter()
                .map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8]);
            (name, s.w as u32, s.h as u32, rgb.collect())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn painted(device: Device, open: Option<(usize, usize)>) -> Painted {
        Painted {
            device,
            open,
            ..painted_of()
        }
    }

    /// The place, of those with a photo, with the longest text.
    fn told_most(lang: Lang) -> usize {
        let of = |&p: &usize| map::place_hint(lang, p).len() + map::place_near(lang, p).len();
        let places = 0..map::data().places.len();
        places
            .filter(|&p| !map::photos_of(p).is_empty())
            .max_by_key(of)
            .unwrap()
    }

    /// The same with the filter open beside it: its buttons are its still,
    /// also the one that looks for a kind elsewhere, and the filter is there
    /// once its details are shut.
    #[test]
    fn the_buttons_of_a_place_beside_the_open_filter() {
        use crate::map_page::beside::{filter_key, over_filter_open};
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let binds = config().binds;
        let place = (0..map::data().places.len())
            .find(|&p| map::timer_of(p).is_none() && map::can_tick_now(p) == Some(true))
            .unwrap();
        crate::over_map_shown(true);
        points_at(Some(place));
        assert!(filter_key() && over_filter_open());
        // A key or a button, with what it is to the filter, as the host
        // tells of both.
        let press = |pad: u32, vk: u8| {
            for (pad, vk) in [(0, 0), (pad, vk), (0, 0)] {
                let held = |k: u8| vk != 0 && k == vk;
                over_tick(pad, &held, 0, false);
                crate::over_input(crate::actions_held(pad, &held, 0));
            }
        };
        for keys in [true, false] {
            let press = |i: usize| match keys {
                true => press(0, binds.key[i].0),
                false => press(binds.pad[i], 0),
            };
            assert!(over_place() && over_key(binds.key[GAME_MARK].0, 0));
            press(GAME_MARK);
            assert_eq!(map::can_tick_now(place), Some(false));
            press(GAME_MARK);
            assert_eq!(map::can_tick_now(place), Some(true));
            for i in [GAME_DETAILS, GAME_MORE] {
                press(i);
                assert!(details_open() && !over_place());
                assert_eq!(details().list.is_some(), i == GAME_MORE);
                // Its own button shuts it, and so does back: only it.
                press(i);
                assert!(!details_open() && over_filter_open());
                press(i);
                crate::over_input(crate::NAV_BACK);
                assert!(!details_open());
                crate::over_input(crate::NAV_BACK);
                crate::over_input(0);
                assert!(over_filter_open() && over_place());
            }
        }
        // With no place there the same button looks for a kind.
        assert!(!crate::board_open_now());
        assert_eq!(
            binds.pad[GAME_DETAILS],
            crate::binds::OWN.pad[crate::binds::SEARCH]
        );
        points_at(None);
        press(binds.pad[GAME_DETAILS], 0);
        assert!(!over_filter_open() && crate::board_open_now());
        crate::entry::leave(&mut crate::board());
        // So does the search's own key.
        assert!(over_filter_open() && !crate::board_open_now());
        for held in [0, crate::NAV_FIND] {
            crate::over_input(held);
        }
        assert!(!over_filter_open() && crate::board_open_now());
        crate::entry::leave(&mut crate::board());
        crate::over_map_shown(false);
    }

    #[test]
    fn guides_to_the_place_pointed_at_on_the_games_map() {
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let place = 0;
        let p = &map::data().places[place];
        map::me_for_tests(Some(crate::Here {
            x: p.x + 500.0,
            y: p.y,
            z: 0.0,
            ahead: (0.0, 1.0),
        }));
        let (key, mods) = config().binds.key[MAP_GUIDE];
        let pressed = |vk| vk == key;
        crate::over_map_shown(true);
        points_at(None);
        over_tick(0, &|_| false, 0, false);
        assert!(!over_key(key, mods));
        points_at(Some(place));
        assert!(over_key(key, mods));
        over_tick(0, &pressed, mods, false);
        assert_eq!(guide::to(), Some(place));
        over_tick(0, &pressed, mods, false);
        assert_eq!(guide::to(), Some(place));
        over_tick(0, &|_| false, 0, false);
        over_tick(0, &pressed, mods, false);
        assert_eq!(guide::to(), None);
        crate::over_map_shown(false);
        map::me_for_tests(None);
    }

    /// The buttons of a place pointed at: pressed they mark it and show its
    /// details, what was held before does nothing, and the map shut shuts
    /// all.
    #[test]
    fn the_two_buttons_over_a_place() {
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let binds = config().binds;
        let (mark, more) = (binds.pad[GAME_MARK], binds.pad[GAME_DETAILS]);
        let no_key = |_: u8| false;
        let place = (0..map::data().places.len())
            .find(|&p| map::timer_of(p).is_none() && map::can_tick_now(p) == Some(true))
            .unwrap();
        assert!(!over_place() && over_buttons() == 0);
        crate::over_map_shown(true);
        // Held as the map is moved over it: no press.
        over_tick(0, &no_key, 0, false);
        over_tick(mark, &no_key, 0, false);
        points_at(Some(place));
        over_tick(mark, &no_key, 0, false);
        assert_eq!(map::can_tick_now(place), Some(true));
        let list = binds.pad[GAME_MORE];
        assert!(over_place() && over_buttons() == mark | more | list);
        let key = binds.key[GAME_MARK];
        assert!(over_key(key.0, key.1) && !over_key(key.0, key.1 | 1) && !over_key(0, 0));
        over_tick(0, &no_key, 0, false);
        over_tick(mark, &no_key, 0, false);
        assert_eq!(map::can_tick_now(place), Some(false));
        // Its details, with the keys: marked there too, then shut.
        over_tick(0, &no_key, 0, false);
        over_tick(0, &|vk| vk == binds.key[GAME_DETAILS].0, 0, false);
        assert!(details_open() && crate::over_open() && !over_place());
        over_tick(0, &no_key, 0, false);
        over_tick(mark, &no_key, 0, false);
        assert_eq!(map::can_tick_now(place), Some(true));
        assert!(!crate::over_input(crate::NAV_BACK) && details_open());
        assert!(!crate::over_input(0));
        assert!(!crate::over_input(crate::NAV_BACK) && !details_open());
        // By its own button; and by the map that is shut.
        for by_the_map in [false, true] {
            over_tick(0, &no_key, 0, false);
            over_tick(more, &no_key, 0, false);
            assert!(details_open());
            over_tick(0, &no_key, 0, false);
            if by_the_map {
                crate::over_map_shown(false);
            } else {
                over_tick(more, &no_key, 0, false);
            }
            assert!(!details_open());
        }
        assert!(!over_place());
        // The page's own buttons, one of them in it: nothing but them.
        crate::over_map_shown(true);
        points_at(Some(place));
        over_tick(0, &no_key, 0, false);
        over_tick(more, &no_key, 0, true);
        over_tick(more, &no_key, 0, false);
        assert!(!details_open());
        crate::over_map_shown(false);
    }

    #[test]
    fn it_is_painted_in_every_language() {
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for lang in Lang::ALL {
            let c = Config {
                lang,
                ..Config::default()
            };
            let place = told_most(lang);
            for device in [Device::Keys, Device::PlayStation] {
                let of = painted(device, Some((place, 0)));
                let (s, _) = details_card(&c, &of, (place, 0), 1.0).unwrap();
                assert!((s.h as f32) < TALL, "{lang:?} {}", s.h);
                let (s, rows) = list_card(&c, &of, (place, 0), 1.0).unwrap();
                assert!((s.h as f32) < TALL && rows.len() >= 2, "{lang:?} {}", s.h);
                crate::map_page::beside::card_about(&c, &of, place, 1.0).unwrap();
            }
            // And of every hideout with what there is to take from it.
            let hideouts = 0..map::data().places.len();
            for place in hideouts.filter(|&p| !map::gangs::things(p).is_empty()) {
                let of = painted(Device::Keys, Some((place, 0)));
                let (s, _) = details_card(&c, &of, (place, 0), 1.0).unwrap();
                assert!((s.h as f32) < TALL, "{lang:?} {place} {}", s.h);
                assert_eq!(s.w as f32, details_wide(place));
            }
        }
    }

    /// The card and the details over the map, as `karta-*.png` and
    /// `szczegoly-*.png` in `DETAILS_PNG`, with the pack `PACK`.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn the_details_as_pictures() {
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let dir = std::path::PathBuf::from(std::env::var_os("DETAILS_PNG").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        if let Some(pack) = std::env::var_os("PACK") {
            assert!(crate::open_pack(&[std::path::PathBuf::from(pack)]).is_ok());
        }
        for lang in [Lang::Pl, Lang::En] {
            let c = Config {
                lang,
                ..Config::default()
            };
            let turned = (0..map::data().places.len()).find(|&p| map::photos_of(p).len() > 1);
            let hideout = map::place_of("native_operation_region_f8768000_3655776105").unwrap();
            let loot = map::place_of("loot_gellhorn_8").unwrap();
            let places = [told_most(lang), turned.unwrap(), hideout, loot];
            for (i, place) in places.into_iter().enumerate() {
                for device in [Device::Keys, Device::PlayStation] {
                    let of = painted(device, Some((place, 0)));
                    let large = details_card(&c, &of, (place, 0), 1.0).unwrap().0;
                    let card = crate::map_page::beside::card_about(&c, &of, place, 1.0).unwrap();
                    for (what, s) in [("szczegoly", large), ("karta", card)] {
                        let mut px = vec![0xff40_4046u32; (s.w * s.h) as usize];
                        s.lay(&mut px, (s.w, s.h), (0, 0));
                        let of = |p: &u32| [(p >> 16) as u8, (p >> 8) as u8, *p as u8];
                        let rgb: Vec<[u8; 3]> = px.iter().map(of).collect();
                        let name = format!("{what}-{}-{i}-{device:?}.png", c.lang.code());
                        let (w, h) = (s.w as u32, s.h as u32);
                        crate::welcome::tests_png(&dir.join(name), w, h, &rgb);
                    }
                }
            }
        }
    }
}
