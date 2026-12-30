//! The place pointed at on the game's own map: its two buttons there, one
//! that marks it and one that shows its details, and those details, a large
//! card in the middle of the screen while the game's input is ours.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicUsize, Ordering};

use super::beside::{SHOWN, Slab};
use super::*;
use crate::binds::{GAME_DETAILS, GAME_MARK, OVER_DETAILS, OVER_MARK};
use crate::{Config, config, device_now, own};

/// The place whose card shows there now, and one more (0: none).
static POINTED: AtomicUsize = AtomicUsize::new(0);
/// What its buttons do now: `OVER_MARK`, `OVER_DETAILS`.
static CAN: AtomicU32 = AtomicU32::new(0);
/// The details show: every key and button is theirs.
static OPEN: AtomicBool = AtomicBool::new(false);

struct Details {
    place: usize,
    /// Which of its photos.
    photo: usize,
    /// The actions held as last told: none of them is a press.
    held: u32,
}

static DETAILS: Mutex<Details> = Mutex::new(Details {
    place: 0,
    photo: 0,
    held: 0,
});

/// Where its card and its arrows are on the sheet, in pixels.
static CARD: Mutex<[Option<[f32; 4]>; 3]> = Mutex::new([None; 3]);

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
        OVER_DETAILS | if word_for(p).is_some() { OVER_MARK } else { 0 }
    });
    CAN.store(can, Ordering::Release);
    POINTED.store(place.map_or(0, |p| p + 1), Ordering::Release);
}

/// What can be done to the place pointed at, while nothing of ours is open.
fn can() -> u32 {
    if super::beside::over_open() || !SHOWN.load(Ordering::Acquire) {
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
    [GAME_MARK, GAME_DETAILS]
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
        && [GAME_MARK, GAME_DETAILS]
            .into_iter()
            .any(|i| can & crate::binds::ACTS[i].nav != 0 && binds.key[i] == (vk, mods))
}

/// The pad's buttons and the keys held now, as often as they are looked at
/// while our places are on the game's map: the two buttons, over a place and
/// in its details.
/// `opens`: those that open the page are held, which is all they do.
pub fn over_tick(pad: u32, held: &dyn Fn(u8) -> bool, mods: u8, opens: bool) {
    static WAS: AtomicU32 = AtomicU32::new(u32::MAX);
    if !SHOWN.load(Ordering::Acquire) {
        WAS.store(u32::MAX, Ordering::Relaxed);
        return;
    }
    let binds = &config().binds;
    let now = [GAME_MARK, GAME_DETAILS].into_iter().fold(0, |all, i| {
        let (vk, with) = binds.key[i];
        let on = pad & binds.pad[i] != 0 || vk != 0 && with == mods && held(vk);
        all | if on { crate::binds::ACTS[i].nav } else { 0 }
    });
    let pressed = now & !WAS.swap(now, Ordering::Relaxed);
    if pressed == 0 || opens {
        return;
    }
    if details_open() {
        if pressed & OVER_DETAILS != 0 {
            shut_details();
        } else {
            // (Not while its lock is held: what it changes is painted.)
            let place = details().place;
            map::press(place);
        }
        return;
    }
    let pressed = pressed & can();
    let Some(place) = POINTED.load(Ordering::Acquire).checked_sub(1) else {
        return;
    };
    if pressed & OVER_DETAILS != 0 {
        // (Of a circle there are none: its exact place, then them.)
        if map::circles::reveal(place) {
            return;
        }
        *details() = Details {
            place,
            photo: 0,
            held: u32::MAX,
        };
        OPEN.store(true, Ordering::SeqCst);
        // (The map shut just now: nobody would shut them.)
        if !SHOWN.load(Ordering::SeqCst) {
            shut_details();
        }
    } else if pressed & OVER_MARK != 0 {
        map::press(place);
    }
}

/// The actions held now, while the details show; true: they are shut to set
/// the destination, which is the game's button.
pub(super) fn details_input(held: u32) -> bool {
    let mut d = details();
    let pressed = held & !std::mem::replace(&mut d.held, held);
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
    /// The two buttons' own, as they are set.
    pads: [u32; 2],
    keys: [(u8, u8); 2],
    /// The look of the icons.
    theme: IconTheme,
    /// The details: their place and photo.
    pub(super) open: Option<(usize, usize)>,
    /// The second, where a timer of the place is told.
    second: Option<u64>,
    /// Whether the place is only a circle.
    circle: bool,
}

/// The same with no details open: of the card.
pub(super) fn painted_card() -> Painted {
    Painted {
        open: None,
        ..painted_of()
    }
}

pub(super) fn painted_of() -> Painted {
    let binds = &config().binds;
    let both = [GAME_MARK, GAME_DETAILS];
    let open = details_open().then(|| {
        let d = details();
        (d.place, d.photo)
    });
    let place = open.map(|o| o.0);
    let place = place.or_else(|| POINTED.load(Ordering::Acquire).checked_sub(1));
    Painted {
        device: device_now(),
        pads: both.map(|i| binds.pad[i]),
        keys: both.map(|i| binds.key[i]),
        theme: config().icon_theme,
        open,
        second: place.and_then(cooldown::status).map(|_| crate::now()),
        circle: place.and_then(map::circles::vague).is_some(),
    }
}

/// Buttons, and what they do.
type Does = (Vec<Glyph>, String);

/// What the two buttons do to `place`; `open`: in its details.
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
    if open {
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
    }
    all.retain(|d| !d.0.is_empty());
    all
}

fn glyphs_wide(c: &mut Canvas, glyphs: &[Glyph], k: f32) -> f32 {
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
    let all = does(c, of.device, place, false);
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
    gui::ground(&mut cv, k);
    let mut arrows = [None; 2];
    if let Some(&i) = photos.get(photo) {
        let _ = put_photo(&mut cv, i, (0.0, 0.0, w, photo_h), 0.0);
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
    let f = paint::font(17.0 * k, 600);
    let (gk, gap) = (k * 0.95, 30.0 * k);
    let wide: f32 = (all.iter())
        .map(|(g, t)| glyphs_wide(&mut cv, g, gk) + 4.0 * k + cv.width(t, f) + gap)
        .sum();
    let less = (inner / (wide - gap).max(1.0)).min(1.0);
    let (gk, gap) = (gk * less, gap * less);
    let mut x = m;
    for (glyphs, word) in &all {
        for g in glyphs {
            x += pressed_glyph(&mut cv, g, x, cy, gk, false) + 5.0 * gk;
        }
        x += 4.0 * k * less;
        let f = paint::font(17.0 * k * less, 600);
        cv.text(x, small_top(cy, f), word, f, pal().white);
        x += cv.width(word, f) + gap;
    }
    let r = 16.0 * k;
    if !gui::worn() {
        cv.outline(r, 1.5 * k, pal().track);
    }
    Some((Slab::of(cv, r, 255.0, photo_h, k), arrows))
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

/// All of the sheet darker, for the details on it.
pub(super) fn darker(px: &mut [u32]) {
    for p in px {
        *p = super::over::part(*p, 140);
        let a = (*p >> 24) + 116;
        *p = *p & 0x00ff_ffff | a.min(255) << 24;
    }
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
        assert!(over_place() && over_buttons() == mark | more);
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
            let places = [told_most(lang), turned.unwrap(), hideout];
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
