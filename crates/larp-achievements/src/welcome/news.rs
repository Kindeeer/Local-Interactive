//! What is new, shown once after the mod was updated to a version that has
//! something to tell: in place of the tutorial, which is for new players
//! only. One page with the newest version's points, each with a picture.

use super::*;
use crate::binds::{GAME_DETAILS, GAME_MARK};
use crate::{map, pressed_glyph};

mod discord;

/// The versions with something to tell, the oldest first: each is shown in
/// its turn to one who has not had it. (6.0.0 has three pages, the first two
/// under numbers that never came out; so has 7.0.0, the first one about
/// the Discord.)
const TOLD: [[u16; 3]; 11] = [
    [5, 0, 0],
    [5, 1, 0],
    [5, 1, 1],
    [5, 2, 0],
    [5, 3, 1],
    [5, 3, 2],
    [6, 0, 0],
    [6, 0, 9],
    [6, 0, 10],
    [6, 0, 11],
    [7, 0, 0],
];
/// The newest one told of.
const VERSION: [u16; 3] = TOLD[TOLD.len() - 1];

/// Which is told of now.
fn told_of(c: &Config) -> [u16; 3] {
    TOLD.into_iter()
        .find(|v| c.news_seen < *v)
        .unwrap_or(VERSION)
}

/// Whether there is another one after the one that shows.
pub(super) fn more(c: &Config) -> bool {
    told_of(c) < VERSION
}

/// The one that shows was seen, and the next one is to show; false: it was
/// the last.
pub(super) fn go_on() -> bool {
    if !more(config()) {
        return false;
    }
    let of = told_of(config());
    change_config(|c| c.news_seen = of, "news_seen", &text(of));
    true
}

/// Whether it is to be shown: to one who has had the tutorial, once.
pub(crate) fn due(c: &Config) -> bool {
    !c.tutorial && c.news_seen < VERSION
}

/// "5.0.0", or "none" (no version yet).
pub(crate) fn parse(value: &str) -> Option<[u16; 3]> {
    if value.eq_ignore_ascii_case("none") {
        return Some([0; 3]);
    }
    let mut parts = value.split('.').map(|p| p.trim().parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

fn text([a, b, c]: [u16; 3]) -> String {
    format!("{a}.{b}.{c}")
}

/// The window, on its button that closes it.
pub(crate) fn open(b: &mut Board) {
    super::open(b, false);
    if let Some(w) = &mut b.welcome {
        w.spot = Spot::News(false);
    }
}

/// It, or the tutorial, was seen: what is new is not told again.
pub(super) fn seen() {
    if config().news_seen < VERSION {
        change_config(|c| c.news_seen = VERSION, "news_seen", &text(VERSION));
    }
}

/// It was closed: only what showed was seen, the next one shows as the game
/// starts again.
pub(super) fn closed() {
    if !go_on() {
        seen();
    }
}

/// The points: each with its name and what it is. The first three stand
/// side by side, the last two under them.
const POINTS_FIRST: [&str; 5] = ["@n_map", "@n_mini", "@n_cross", "@n_filter", "@n_pattern"];
/// Those of 5.1.0, side by side.
const POINTS_SECOND: [&str; 3] = ["@n_ticks", "@n_big", "@n_binds"];
/// Those of 5.1.1, side by side.
const POINTS_THIRD: [&str; 2] = ["@n_sort", "@n_fresh"];
/// Those of 5.2.0, side by side.
const POINTS_FOURTH: [&str; 2] = ["@n_trip", "@n_skip"];
/// Those of 6.0.0, side by side, page by page.
const POINTS_FIFTH: [&str; 4] = ["@n_icons", "@n_gps", "@n_self", "@n_album"];
const POINTS_SIXTH: [&str; 4] = ["@n_same", "@n_eye", "@n_places", "@n_area"];
const POINTS_SEVENTH: [&str; 2] = ["@n_own", "@n_tele"];
/// Those of 7.0.0, the same way.
const POINTS_EIGHTH: [&str; 3] = ["@n_more", "@n_kinds", "@n_animals"];
const POINTS_NINTH: [&str; 3] = ["@n_list", "@n_days", "@n_photos"];
const POINTS: [&str; 3] = ["@n_compass", "@n_screens", "@n_tab"];
/// Some of the photos that came with 5.1.1, with 6.0.0 (for two points) and
/// with the newest one, of those newer than the pack.
const PHOTOS_FRESH: [usize; 4] = [0, 1, 2, 3];
const PHOTOS_PLACES: [usize; 4] = [12, 13, 14, 15];
const PHOTOS_ALBUM: [usize; 4] = [16, 17, 18, 19];
const PHOTOS: [usize; 4] = [2852, 2420, 2609, 2627];
/// The one shown as the game, and the one under its compass.
const PHOTO_PLAYED: usize = 2532;
const PHOTO_COMPASS: usize = 1831;
/// The kinds of places that came with the newest one.
const KINDS: [&str; 4] = ["pickups", "diving", "outfits", "parachutes"];
/// The actions shown with their own buttons.
const BUTTONS: [usize; 7] = [1, 2, 4, 10, 11, GAME_MARK, GAME_DETAILS];
/// The patterns shown.
const PATTERNS: [&str; 4] = ["pink-coast", "bay-sunset", "palm-avenue", "christmas"];

const ABOUT: Pen = (16.5, 400);

/// The icons in each of the themes, each with its name on its windows' card.
fn every_look(c: &Config, (w, h): (f32, f32), k: f32) -> Option<paint::Canvas> {
    let mut cv = paint::Canvas::new(w as u32, h as u32)?;
    cv.fill(super::pal().page);
    let themes = &crate::IconTheme::ALL[1..];
    let (rows, gap) = (themes.len().div_ceil(2), 6.0 * k);
    let wide = ((w - gap) / 2.0).floor();
    let high = ((h - gap * (rows - 1) as f32) / rows as f32).floor();
    for (i, &theme) in themes.iter().enumerate() {
        let one = Config {
            icon_theme: theme,
            ..c.clone()
        };
        // (Three in a row over the name: the picture ends above it.)
        let near = (wide as u32, (high - 30.0 * k) as u32);
        let map = map_page::icons_near(&one, near, wide / 3.0 / 90.0)?;
        let (x, y) = ((i % 2) as f32 * (wide + gap), (i / 2) as f32 * (high + gap));
        cv.lay(x, y, near, &map, 0.0);
        let Some(look) = super::gui::palette(theme) else {
            continue;
        };
        let (name, f) = (theme.label(c.lang), paint::font(14.0 * k, 600));
        let name = cv.fitted(name, f, wide - 28.0 * k);
        let top = y + high - 30.0 * k;
        cv.rounded(x, top, x + wide, y + high, 0.0, look.page);
        let left = x + (wide - cv.width(&name, f)) / 2.0;
        let at = crate::small_top(top + 15.0 * k, f);
        cv.text(left, at, &name, f, look.white);
    }
    use_list_look(c);
    Some(cv)
}

/// `t` in rows no wider than `room`.
fn rows_of(s: &mut Sheet, lang: Lang, t: &str, pen: Pen, room: f32) -> Vec<String> {
    // (Where words have no spaces between, a line ends after any letter.)
    let spaced = !matches!(lang, Lang::Ja | Lang::ZhHans | Lang::ZhHant);
    let words: Vec<&str> = if spaced {
        t.split_inclusive(' ').collect()
    } else {
        t.split_inclusive(|_: char| true).collect()
    };
    let mut all: Vec<String> = vec![String::new()];
    for word in words {
        let last = all.last().cloned().unwrap_or_default();
        let longer = format!("{last}{word}");
        // (A stop does not start a line.)
        let stop = !spaced && matches!(word, "。" | "、" | "，" | "）");
        if stop || last.is_empty() || s.wide(longer.trim_end(), pen) <= room {
            if let Some(last) = all.last_mut() {
                *last = longer;
            }
        } else {
            all.push(word.to_owned());
        }
    }
    for row in &mut all {
        row.truncate(row.trim_end().len());
    }
    all
}

/// `t` from `(x, y)` down, in lines no wider than `room`, `most` of them.
fn lines(s: &mut Sheet, lang: Lang, (x, y): (f32, f32), t: &str, (room, most): (f32, usize)) {
    let all = rows_of(s, lang, t, ABOUT, room);
    if all.len() > most {
        s.cut.push(t.to_owned());
    }
    let mut y = y;
    for line in all.iter().take(most) {
        s.text(x, y, line, ABOUT, pal().muted);
        y += 23.0;
    }
}

pub(super) fn draw(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    match TOLD.iter().position(|v| *v == told_of(&d.config)) {
        Some(0) => draw_first(s, d, at)?,
        Some(1) => draw_second(s, d, at)?,
        Some(2) => draw_few(s, d, at, &POINTS_THIRD)?,
        Some(3) => draw_few(s, d, at, &POINTS_FOURTH)?,
        Some(4) => draw_few(s, d, at, &POINTS_FIFTH)?,
        Some(5) => draw_few(s, d, at, &POINTS_SIXTH)?,
        Some(6) => draw_few(s, d, at, &POINTS_SEVENTH)?,
        Some(7) => discord::draw(s, d, at)?,
        Some(8) => draw_few(s, d, at, &POINTS_EIGHTH)?,
        Some(9) => {
            // (Nothing is said of the photos where none can be taken.)
            let n = POINTS_NINTH.len() - usize::from(!crate::photos::can());
            draw_few(s, d, at, &POINTS_NINTH[..n])?;
        }
        _ => draw_few(s, d, at, &POINTS)?,
    }
    let [_, _, x1, _] = at;
    // The buttons: to close it (or on to the next), and to the tutorial.
    let lang = d.config.lang;
    let cy = TALL - 43.0;
    let label = super::large(close_word(d));
    let close = Spot::News(false);
    let at = button(s, d, (x1, cy), &label, None, (true, spot == close))?;
    spots.push((close, at, false));
    let tour = Spot::News(true);
    let label = word(lang, "@n_tour");
    let at = button(s, d, (at[0] - 14.0, cy), label, None, (false, spot == tour))?;
    spots.push((tour, at, false));
    Some(())
}

/// What its first button does.
pub(super) fn close_word(d: &BoardData) -> &'static str {
    if more(&d.config) {
        word(d.config.lang, "@w_next")
    } else {
        words(d.config.lang).close
    }
}

/// Two to four points side by side. The newest: the places at the game's
/// compass, the menu on a second screen and "Better GPS"; before them some of
/// the photos that came and the new kinds of places. Of 6.0.0: the same places on both
/// maps, the filter over the game's map with its switch, and some of the photos that came. Of 5.2.0: a trip through a
/// line's places about to begin, and one under way. Of 5.1.1: a line's places
/// in the order of how far they are, and some of its photos.
fn draw_few(
    s: &mut Sheet,
    d: &BoardData,
    [x0, y0, x1, y1]: Area,
    points: &[&'static str],
) -> Option<()> {
    let (lang, k) = (d.config.lang, s.k);
    let gap = 16.0;
    let n = points.len() as f32;
    let wide = (x1 - x0 - (n - 1.0) * gap) / n;
    // (Narrower ones have more lines under their picture.)
    let more = [0, 1, 3][points.len().clamp(2, 4) - 2];
    let picture = (wide - 18.0, y1 - y0 - 144.0 - 24.0 * more as f32);
    let size = ((picture.0 * k).round(), (picture.1 * k).round());
    for (i, &key) in points.iter().enumerate() {
        let x = x0 + i as f32 * (wide + gap);
        s.area([x, y0, x + wide, y1], 9.0, pal().card);
        let mut shown = match key {
            "@n_same" => both_maps(&d.config, size, k)?,
            "@n_eye" => {
                let one = map_page::filter_switch(&d.config, size, k * 1.35);
                use_list_look(&d.config);
                one?
            }
            "@n_icons" => every_look(&d.config, size, k)?,
            "@n_places" => map_page::newer_photos(size, k, PHOTOS_PLACES)?,
            "@n_gps" | "@n_tab" => {
                let mut on = d.config.clone();
                (on.gps.arrows, on.gps.signals) = (true, true);
                let of = (size.0 as u32, size.1 as u32);
                let road = map_page::shot(&on, map_page::Shot::Road, of)?;
                let mut own = paint::Canvas::new(of.0, of.1)?;
                own.words().copy_from_slice(&road);
                own
            }
            "@n_self" => crate::checklist_page::sample_done(d, size, k * 1.35)?,
            "@n_album" => crate::album::half_found(map_page::newer_photos(size, k, PHOTOS_ALBUM)?),
            "@n_area" => {
                let mut own = paint::Canvas::new(size.0 as u32, size.1 as u32)?;
                let map = map_page::icons(&d.config, (own.w, own.h), (90, 50))?;
                own.words().copy_from_slice(&map[0]);
                let f = k * 0.95;
                if let Some((mut one, r)) = map_page::panel_sample(&d.config, f) {
                    let x = ((size.0 - one.w as f32) / 2.0).max(0.0);
                    super::gui::lay(&mut own, (x, 18.0 * k), &mut one, r, f);
                }
                use_list_look(&d.config);
                own
            }
            "@n_own" => crate::checklist_page::sample_own(d, size, k * 1.35)?,
            "@n_tele" => {
                let map = map_page::teleport_picture(&d.config, size, k * 1.35);
                use_list_look(&d.config);
                map?
            }
            "@n_sort" => crate::checklist_page::sample_order(d, size, k * 1.35)?,
            "@n_fresh" => map_page::newer_photos(size, k, PHOTOS_FRESH)?,
            "@n_compass" => {
                let photo = map_page::newer_photo(PHOTO_COMPASS)?;
                let one = map_page::compass_picture(&d.config, size, k * 0.8, &photo);
                use_list_look(&d.config);
                one?
            }
            "@n_kinds" => new_kinds(&d.config, size, k)?,
            "@n_screens" => two_screens(d, size, k)?,
            "@n_list" => {
                let one = map_page::list_picture(&d.config, size, k * 1.35);
                use_list_look(&d.config);
                one?
            }
            "@n_animals" => {
                let one = map_page::herds_picture(&d.config, size, k * 1.35);
                use_list_look(&d.config);
                one?
            }
            "@n_photos" => map_page::own_photo_picture(&d.config, size, k * 1.35)?,
            "@n_days" => five_days(&d.config, size, k * 1.35)?,
            "@n_more" => map_page::newer_photos(size, k, PHOTOS)?,
            _ => crate::checklist_page::sample_trip(d, size, k * 1.35, i == 1)?,
        };
        let to = ((x + 9.0) * k, (y0 + 9.0) * k);
        let px = (shown.w, shown.h);
        s.c.lay(to.0, to.1, px, shown.words(), 7.0 * k);
        let (name, about) = checklist::text(lang, key);
        let (x, y) = (x + 22.0, y0 + picture.1 + 22.0);
        let (t, pen) = s.fit(name, NAME, wide - 44.0);
        s.text(x, y, &t, pen, pal().white);
        lines(s, lang, (x, y + 33.0), about, (wide - 44.0, 3 + more));
    }
    Some(())
}

/// The new kinds, each by its sign on the map with its name under it.
fn new_kinds(c: &Config, (w, h): (f32, f32), k: f32) -> Option<paint::Canvas> {
    let mut cv = map_page::kinds_near(c, (w as u32, h as u32), k, KINDS)?;
    use_list_look(c);
    let f = paint::font(16.0 * k, 600);
    for (i, key) in KINDS.into_iter().enumerate() {
        let layer = map::data().layers.iter().find(|l| l.key == key)?;
        let (x, y) = (((i % 2) as f32 + 0.5) / 2.0, ((i / 2) as f32 + 0.5) / 2.0);
        let (x, y) = (x * w, y * h + 74.0 * k);
        let name = map::layer_name(c.lang, layer);
        let name = cv.fitted(name, f, w / 2.0 - 40.0 * k);
        let half = cv.width(&name, f) / 2.0 + 14.0 * k;
        let r = 17.0 * k;
        cv.rounded(x - half, y - r, x + half, y + r, r, pal().page);
        let top = crate::small_top(y, f);
        cv.text(x - half + 14.0 * k, top, &name, f, pal().white);
    }
    Some(cv)
}

/// The copies of five days under each other, the one chosen in the accent.
fn five_days(c: &Config, (w, h): (f32, f32), k: f32) -> Option<paint::Canvas> {
    /// 31 December 2026, 21:40, and how long before it the others are.
    const LAST: u64 = 1_798_753_200;
    const BEFORE: [u64; 5] = [0, 94_500, 169_200, 262_800, 341_100];
    let mut cv = paint::Canvas::new(w as u32, h as u32)?;
    cv.fill(pal().page);
    let accent = super::accent_of(c);
    let (edge, gap) = (18.0 * k, 9.0 * k);
    let tall = ((h - 2.0 * edge - 4.0 * gap) / 5.0).min(54.0 * k);
    let (x0, x1) = (edge, w - edge);
    let mut y = (h - 5.0 * tall - 4.0 * gap) / 2.0;
    let (day_f, kind_f) = (paint::font(16.0 * k, 600), paint::font(12.5 * k, 400));
    for (i, before) in BEFORE.into_iter().enumerate() {
        let on = i == 2;
        let r = 9.0 * k;
        cv.rounded(x0, y, x1, y + tall, r, if on { accent } else { pal().card });
        let (one, two) = if on {
            (super::gui::on(accent), super::gui::on(accent))
        } else {
            (pal().white, pal().muted)
        };
        let (cx, cy) = (x0 + 24.0 * k, y + tall / 2.0);
        cv.disc(cx, cy, 6.0 * k, if on { one } else { pal().track });
        let room = x1 - x0 - 58.0 * k;
        let day = crate::when_text(LAST - before, 0, c.lang);
        let day = cv.fitted(&day, day_f, room);
        let top = crate::small_top(cy - tall * 0.17, day_f);
        cv.text(cx + 18.0 * k, top, &day, day_f, one);
        let kind = cv.fitted(checklist::word(c.lang, "@copy_day"), kind_f, room);
        let top = crate::small_top(cy + tall * 0.22, kind_f);
        cv.text(cx + 18.0 * k, top, &kind, kind_f, two);
        y += tall + gap;
    }
    Some(cv)
}

/// Two screens: the game on one, the menu that only shows on the other, with
/// what gives it the pad.
fn two_screens(d: &BoardData, (w, h): (f32, f32), k: f32) -> Option<paint::Canvas> {
    let mut cv = paint::Canvas::new(w as u32, h as u32)?;
    cv.fill(pal().page);
    let (side, gap, edge) = (26.0 * k, 34.0 * k, 7.0 * k);
    let high = (h - side * 2.0 - gap) / 2.0 - 12.0 * k;
    let wide = (high * 16.0 / 9.0).min(w - side * 2.0);
    let accent = super::accent_of(&d.config);
    for i in 0..2 {
        let x = if i == 0 { side } else { w - side - wide };
        let y = side + i as f32 * (high + gap + 12.0 * k);
        let (x1, y1) = (x + wide, y + high);
        let cx = (x + x1) / 2.0;
        let foot = 34.0 * k;
        cv.rounded(
            cx - 9.0 * k,
            y1,
            cx + 9.0 * k,
            y1 + 9.0 * k,
            0.0,
            pal().tile,
        );
        cv.rounded(
            cx - foot,
            y1 + 7.0 * k,
            cx + foot,
            y1 + 13.0 * k,
            3.0 * k,
            pal().tile,
        );
        cv.rounded(x, y, x1, y1, 10.0 * k, pal().tile);
        let (x, y, x1, y1) = (x + edge, y + edge, x1 - edge, y1 - edge);
        let px = ((x1 - x) as u32, (y1 - y) as u32);
        if i == 0 {
            let of = map_page::newer_photo(PHOTO_PLAYED)?.covering(px.0 as f32 / px.1 as f32);
            cv.lay(x, y, px, &of.resized(px.0, px.1), 5.0 * k);
            continue;
        }
        cv.rounded(x, y, x1, y1, 5.0 * k, pal().card);
        let foot = 50.0 * k;
        let step = (y1 - y - foot - 10.0 * k) / 4.0;
        for (n, part) in [0.62, 0.48, 0.7, 0.4].into_iter().enumerate() {
            let y = y + 10.0 * k + n as f32 * step;
            let cy = y + (step - 7.0 * k) / 2.0;
            cv.rounded(
                x + 10.0 * k,
                y,
                x1 - 10.0 * k,
                y + step - 7.0 * k,
                5.0 * k,
                pal().page,
            );
            let dot = if n < 2 { accent } else { pal().tile };
            cv.disc(x + 28.0 * k, cy, 7.0 * k, dot);
            let to = x + 46.0 * k + (x1 - x - 80.0 * k) * part;
            cv.rounded(
                x + 46.0 * k,
                cy - 4.0 * k,
                to,
                cy + 4.0 * k,
                4.0 * k,
                pal().muted,
            );
        }
        crate::paint_taker(&mut cv, d, (x, x1), y1 - foot / 2.0, k);
    }
    Some(cv)
}

/// A heart about `(cx, cy)`, `r` from there to its sides.
fn heart(cv: &mut paint::Canvas, (cx, cy): (f32, f32), r: f32, rgb: paint::Rgb) {
    let points: Vec<(f32, f32)> = (0..48)
        .map(|i| {
            let t = i as f32 / 48.0 * std::f32::consts::TAU;
            let x = 16.0 * t.sin().powi(3);
            let y =
                13.0 * t.cos() - 5.0 * (2.0 * t).cos() - 2.0 * (3.0 * t).cos() - (4.0 * t).cos();
            (cx + x * r / 16.0, cy - (y + 2.5) * r / 16.0)
        })
        .collect();
    cv.polygon(&points, rgb);
}

/// The mod's map, and the game's under it, with the same places.
fn both_maps(c: &Config, (w, h): (f32, f32), k: f32) -> Option<paint::Canvas> {
    let mut own = paint::Canvas::new(w as u32, h as u32)?;
    own.fill(pal().card);
    let gap = (8.0 * k).round();
    let size = (w as u32, ((h - gap) / 2.0) as u32);
    let tour = map_page::tour(c, size, (90, 50))?;
    use_list_look(c);
    own.lay(0.0, 0.0, size, &tour.page, 7.0 * k);
    own.lay(0.0, h - size.1 as f32, size, &tour.game, 7.0 * k);
    Some(own)
}

/// The points of 5.1.0.
fn draw_second(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area) -> Option<()> {
    let c = &d.config;
    let (lang, k) = (c.lang, s.k);
    let gap = 16.0;
    let wide = (x1 - x0 - 2.0 * gap) / 3.0;
    let picture = (wide - 18.0, y1 - y0 - 168.0);
    let size = (
        (picture.0 * k).round() as u32,
        (picture.1 * k).round() as u32,
    );
    let shown = map_page::news_newest(c, size)?;
    use_list_look(c);
    let (binds, _) = checklist::text(lang, "@binds");
    for (i, key) in POINTS_SECOND.into_iter().enumerate() {
        let (name, about) = checklist::text(lang, key);
        let x = x0 + i as f32 * (wide + gap);
        s.area([x, y0, x + wide, y1], 9.0, pal().card);
        if let Some(of) = shown.get(i) {
            s.c.lay((x + 9.0) * k, (y0 + 9.0) * k, size, of, 7.0 * k);
        } else {
            let at = [x + 9.0, y0 + 9.0, x + 9.0 + picture.0, y0 + 9.0 + picture.1];
            own_buttons(s, d, at);
        }
        let (x, y) = (x + 22.0, y0 + picture.1 + 22.0);
        let (t, pen) = s.fit(name, NAME, wide - 44.0);
        s.text(x, y, &t, pen, pal().white);
        let about = about.replace("{}", binds);
        lines(s, lang, (x, y + 33.0), &about, (wide - 44.0, 4));
    }
    Some(())
}

/// Some of what can be changed, each with the button it has now.
fn own_buttons(s: &mut Sheet, d: &BoardData, [x0, y0, x1, y1]: Area) {
    let (lang, k) = (d.config.lang, s.k);
    let pad = d.device != Device::Keys;
    let ps = d.device == Device::PlayStation;
    let step = (y1 - y0) / BUTTONS.len() as f32;
    for (i, act) in BUTTONS.into_iter().enumerate() {
        let y = y0 + i as f32 * step;
        s.area([x0, y, x1, y + step - 6.0], 7.0, pal().page);
        let cy = y + (step - 6.0) / 2.0;
        let mut x = x1 - 18.0;
        let of = d.config.binds.of(act, pad).glyph(ps);
        for g in of.iter().rev() {
            let wide = pressed_glyph(&mut s.c, g, -1000.0, -1000.0, k, false);
            x -= wide / k;
            pressed_glyph(&mut s.c, g, x * k, cy * k, k, false);
            x -= 6.0;
        }
        let (name, _) = checklist::text(lang, crate::binds::ACTS[act].word);
        let (t, pen) = s.fit(name, (18.0, 600), x - x0 - 30.0);
        let room = x - x0 - 18.0;
        s.line((x0 + 18.0, cy), &t, pen, pal().white, room);
    }
}

/// The points of 5.0.0.
fn draw_first(s: &mut Sheet, d: &BoardData, at: Area) -> Option<()> {
    let c = &d.config;
    let (lang, k) = (c.lang, s.k);
    let [x0, y0, x1, y1] = at;
    let gap = 16.0;
    let wide = (x1 - x0 - 2.0 * gap) / 3.0;
    let middle = y0 + 408.0;
    let px = |w: f32, h: f32| ((w * k).round() as u32, (h * k).round() as u32);
    let (large, small) = ((wide - 18.0, 284.0), (384.0, y1 - middle - gap - 18.0));
    let sizes = [px(large.0, large.1), px(small.0, small.1)];
    let shown = map_page::news(c, sizes)?;
    use_list_look(c);
    for (i, key) in POINTS_FIRST.into_iter().enumerate() {
        let (name, about) = checklist::text(lang, key);
        // (Where the patterns are switched on, by the settings' own words.)
        let (pattern, _) = checklist::text(lang, "@pattern");
        let there = format!("{} → {pattern}", words(lang).settings);
        let about = &about.replace("{}", &there);
        if i < 3 {
            let x = x0 + i as f32 * (wide + gap);
            s.area([x, y0, x + wide, middle], 9.0, pal().card);
            let to = ((x + 9.0) * k, (y0 + 9.0) * k);
            s.c.lay(to.0, to.1, sizes[0], &shown[i], 7.0 * k);
            let (x, y) = (x + 22.0, y0 + large.1 + 20.0);
            let (t, pen) = s.fit(name, NAME, wide - 44.0);
            s.text(x, y, &t, pen, pal().white);
            lines(s, lang, (x, y + 31.0), about, (wide - 44.0, 2));
            continue;
        }
        let wide = (x1 - x0 - gap) / 2.0;
        let x = x0 + (i - 3) as f32 * (wide + gap);
        let y = middle + gap;
        s.area([x, y, x + wide, y1], 9.0, pal().card);
        let to = ((x + 9.0) * k, (y + 9.0) * k);
        if i == 3 {
            s.c.lay(to.0, to.1, sizes[1], &shown[3], 7.0 * k);
        } else {
            swatches(s, c, [x + 9.0, y + 9.0, x + 9.0 + small.0, y1 - 9.0])?;
        }
        let (x, room) = (x + small.0 + 31.0, wide - small.0 - 31.0 - 20.0);
        let (t, pen) = s.fit(name, NAME, room);
        s.text(x, y + 20.0, &t, pen, pal().white);
        lines(s, lang, (x, y + 56.0), about, (room, 8));
    }
    Some(())
}

/// The version's title, and the line under it.
pub(super) fn title(c: &Config) -> (String, &'static str) {
    let lang = c.lang;
    // (All that is newer than 5.2.0 came with 6.0.0, and what is newer than
    // that with 7.0.0.)
    let of = match told_of(c) {
        v if v > [6, 0, 0] => VERSION,
        v if v > [5, 2, 0] => [6, 0, 0],
        v => v,
    };
    let what = format!("Local-Interactive {}", text(of));
    (
        word(lang, "@n_title").replace("{}", &what),
        word(lang, "@n_about"),
    )
}

/// Some patterns, two by two, stronger than on the page: there is nothing
/// over them, and they are small.
fn swatches(s: &mut Sheet, c: &Config, [x0, y0, x1, y1]: Area) -> Option<()> {
    let k = s.k;
    let gap = 8.0;
    let (w, h) = ((x1 - x0 - gap) / 2.0, (y1 - y0 - gap) / 2.0);
    let size = ((w * k).round() as u32, (h * k).round() as u32);
    for (i, name) in PATTERNS.into_iter().enumerate() {
        pattern::use_pattern(pattern::Pattern::parse(name)?);
        let mut own = paint::Canvas::new(size.0, size.1)?;
        let whole = (size.0 as f32, size.1 as f32);
        pattern::ground(&mut own, (0.0, 0.0), whole, 0.62 * k);
        let page = pal().page;
        for p in own.words() {
            let [b, g, r, _] = p.to_le_bytes();
            let more = |v: u8, of: u8| {
                let (v, of) = (i32::from(v), i32::from(of));
                (of + (v - of) * 9 / 5).clamp(0, 255) as u8
            };
            let [r, g, b] = [more(r, page[0]), more(g, page[1]), more(b, page[2])];
            *p = u32::from_le_bytes([b, g, r, 0]);
        }
        let x = x0 + (i % 2) as f32 * (w + gap);
        let y = y0 + (i / 2) as f32 * (h + gap);
        s.c.lay(x * k, y * k, size, own.words(), 7.0 * k);
    }
    use_list_look(c);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_player_has_only_the_tutorial() {
        let new = Config::default();
        assert!(new.tutorial && !due(&new));
        // An older version's file: the tutorial seen, nothing of this.
        let old = crate::parse_config("tutorial = off\n").0;
        assert!(due(&old));
        assert!(!due(&crate::parse_config("tutorial = on\n").0));
        let text = format!("tutorial = off\nnews_seen = {}\n", text(VERSION));
        assert!(!due(&crate::parse_config(&text).0));
        assert!(!due(&crate::parse_config(
            "tutorial = off\nnews_seen = 7.0.1"
        )
        .0));
        assert!(due(&crate::parse_config(
            "tutorial = off\nnews_seen = 4.2.0"
        )
        .0));
        // Both to one who has neither, the older first; else the newest.
        let seen = |v: &str| crate::parse_config(&format!("news_seen = {v}\n")).0;
        for (v, of, next) in [
            ("4.2.0", TOLD[0], true),
            ("none", TOLD[0], true),
            ("5.0.0", TOLD[1], true),
            ("5.0.3", TOLD[1], true),
            ("5.1.0", TOLD[2], true),
            ("5.1.1", TOLD[3], true),
            ("5.2.0", TOLD[4], true),
            ("5.3.0", TOLD[4], true),
            ("5.3.1", TOLD[5], true),
            ("5.3.2", TOLD[6], true),
            ("6.0.0", TOLD[7], true),
            ("6.0.1", TOLD[7], true),
            ("6.0.9", TOLD[8], true),
            ("6.0.10", TOLD[9], true),
            ("6.0.11", TOLD[10], false),
        ] {
            assert_eq!((told_of(&seen(v)), more(&seen(v))), (of, next), "{v}");
        }
        assert!(due(&crate::parse_config(
            "tutorial = off\nnews_seen = none"
        )
        .0));
        // The pages of 6.0.0 all have its name.
        for v in ["5.2.0", "5.3.0", "5.3.2"] {
            assert!(title(&seen(v)).0.contains("6.0.0"), "{v}");
        }
        assert!(title(&seen("5.1.1")).0.contains("5.2.0"));
        for v in ["6.0.0", "6.0.1", "6.0.9", "6.0.10"] {
            assert!(title(&seen(v)).0.contains("7.0.0"), "{v}");
        }
        for bad in ["5", "5.0", "5.0.0.1", "a.b.c", ""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    /// In every language: no text is cut. Its pictures go to `NEWS_PNG`,
    /// where that is set.
    fn painted(news_seen: [u16; 3], device: Device, spot: Spot) {
        let dir = std::env::var_os("NEWS_PNG").map(std::path::PathBuf::from);
        for lang in Lang::ALL {
            let config = Config {
                lang,
                tutorial: false,
                news_seen,
                ..Config::default()
            };
            let of = text(told_of(&config));
            let d = super::super::tests::data(config, device, spot);
            let w = Welcome { spot, again: false };
            let image = super::super::paint(&d, &w, 1920, 1080).unwrap();
            if let Some(dir) = &dir {
                std::fs::create_dir_all(dir).unwrap();
                let to = dir.join(format!("news-{}-{of}-{device:?}.png", lang.code()));
                super::super::tests_png(&to, image.width, image.height, &image.pixels);
            }
        }
    }

    #[test]
    fn the_one_before_is_painted_in_every_language() {
        painted([0; 3], Device::Xbox, Spot::News(false));
    }

    #[test]
    fn the_second_is_painted_in_every_language() {
        painted(TOLD[0], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn the_second_is_painted_on_the_keys_in_every_language() {
        painted(TOLD[0], Device::Keys, Spot::News(true));
    }

    #[test]
    fn the_third_is_painted_in_every_language() {
        painted(TOLD[1], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn the_fourth_is_painted_in_every_language() {
        painted(TOLD[2], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn it_is_painted_in_every_language() {
        painted(TOLD[3], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn its_second_page_is_painted_in_every_language() {
        painted(TOLD[4], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn its_third_page_is_painted_in_every_language() {
        painted(TOLD[5], Device::Keys, Spot::News(false));
    }

    #[test]
    fn the_newest_is_painted_in_every_language() {
        painted(TOLD[7], Device::Xbox, Spot::News(false));
    }

    #[test]
    fn its_last_page_is_painted_in_every_language() {
        painted(TOLD[9], Device::PlayStation, Spot::News(false));
    }

    #[test]
    fn the_one_before_the_last_is_painted_in_every_language() {
        painted(TOLD[8], Device::Xbox, Spot::News(false));
    }

    #[test]
    fn the_discord_is_painted_in_every_language() {
        painted(TOLD[6], Device::Xbox, Spot::News(false));
    }

    /// The newest version's pages in every theme, and on other screens, to
    /// `NEWS_PNG`.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn the_newest_pages_as_pictures() {
        let dir = std::path::PathBuf::from(std::env::var_os("NEWS_PNG").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        let first = (1920, 1080);
        for icon_theme in crate::IconTheme::ALL {
            for size in [first, (1280, 720), (2560, 1440), (3840, 2160)] {
                if size != first && icon_theme != crate::IconTheme::Usual {
                    continue;
                }
                for news_seen in [TOLD[6], TOLD[7], TOLD[8]] {
                    let config = Config {
                        lang: Lang::Pl,
                        tutorial: false,
                        news_seen,
                        icon_theme,
                        ..Config::default()
                    };
                    let of = text(told_of(&config));
                    let spot = Spot::News(false);
                    let d = super::super::tests::data(config, Device::PlayStation, spot);
                    let page = Welcome { spot, again: false };
                    let image = super::super::paint(&d, &page, size.0, size.1).unwrap();
                    let to = dir.join(format!("motyw-{icon_theme:?}-{of}-{}.png", size.1));
                    super::super::tests_png(&to, image.width, image.height, &image.pixels);
                }
            }
        }
    }

    #[test]
    #[ignore = "writes pictures of the newest page in every language to NEWS_PNG"]
    fn the_newest_page_in_every_language() {
        let dir = std::path::PathBuf::from(std::env::var_os("NEWS_PNG").unwrap());
        std::fs::create_dir_all(&dir).unwrap();
        for lang in Lang::ALL {
            let config = Config {
                lang,
                tutorial: false,
                news_seen: TOLD[8],
                ..Config::default()
            };
            let spot = Spot::News(false);
            let d = super::super::tests::data(config, Device::PlayStation, spot);
            let page = Welcome { spot, again: false };
            let image = super::super::paint(&d, &page, 1920, 1080).unwrap();
            let to = dir.join(format!("{lang:?}.png"));
            super::super::tests_png(&to, image.width, image.height, &image.pixels);
        }
    }

    #[test]
    fn left_and_right_go_between_its_buttons() {
        let (close, tour) = (Spot::News(false), Spot::News(true));
        assert_eq!(moved(close, NAV_LEFT, 0, 0), tour);
        assert_eq!(moved(tour, NAV_RIGHT, 0, 0), close);
        for nav in [NAV_UP, NAV_DOWN] {
            assert_eq!(moved(close, nav, 0, 0), close);
            assert_eq!(moved(tour, nav, 0, 0), tour);
        }
    }
}
