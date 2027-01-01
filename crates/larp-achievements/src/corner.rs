//! The small card at a side of the game: on its start screen, what the last
//! session did, or all there is so far when that did nothing new (until a
//! button is pressed, or the game is played); and while playing, the
//! nearest things not done yet ("nearby").
//!
//! It only looks: where the player is comes from the camera the arrow
//! uses too, what is done from the checklist.

use std::collections::BTreeSet;
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Config, Here, Image, Lang, checklist, checklist_page, config, guide, map, paint};
use map::cooldown;

/// What the card shows, and at which side.
#[derive(Debug, Clone, PartialEq)]
pub struct Corner {
    what: What,
    /// At the left (else at the right).
    pub left: bool,
    /// Of each place nearby whose timer runs, what it says first (to the
    /// second: the card is painted anew as that changes, and only then).
    told: Vec<Option<String>>,
}

#[derive(Debug, Clone, PartialEq)]
enum What {
    Summary,
    /// The nearest places.
    Near(Vec<Near>),
}

/// A place nearby not done yet, as shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Near {
    pub(crate) place: usize,
    /// How far, in metres (rounded as shown).
    pub(crate) far: u32,
    /// Which way, in the arrow's steps.
    pub(crate) turn: u16,
    /// How far up or down, as shown, where it is shown.
    pub(crate) rise: Option<i32>,
}

struct State {
    /// When the card was first asked for.
    first: Option<Instant>,
    /// The summary was shown and put away (or it is off).
    summary_done: bool,
    /// The places not done of the groups shown, and when they were found.
    places: Vec<usize>,
    found: Option<Instant>,
    /// The map's layers they were found for, and the checklist's changes.
    found_for: Option<(Vec<usize>, BTreeSet<usize>, u64)>,
}

static STATE: Mutex<State> = Mutex::new(State {
    first: None,
    summary_done: false,
    places: Vec::new(),
    found: None,
    found_for: None,
});

/// So many places show at most.
const MOST: usize = 3;
/// The card's arrows turn in so many steps a turn (fewer than the guide's
/// large one: they are small).
pub(crate) const STEPS: u16 = 72;
/// The card's arrows as they turn (`guide::Turning`).
static TURNING: Mutex<guide::Turning> = Mutex::new(guide::Turning::new());
/// The start's card comes so long after the game draws first: its start
/// screen is black until about then.
const COMES: Duration = Duration::from_millis(1200);
/// A button pressed sooner than this after that is not for the card.
const SETTLE: Duration = Duration::from_secs(2);
/// How often the places not done are looked for again (and at once when
/// the checklist changed: something was found or ticked).
const AGAIN: Duration = Duration::from_secs(2);

/// What the card is to show now, if anything: `here` where the player is
/// (none on the title screen), `pressed` a button or key went down, and
/// whether the page shows. Its arrows turn to where the places are rather
/// than jump there (`guide::Turning`).
pub fn corner_now(here: Option<Here>, pressed: bool, page_open: bool) -> Option<Corner> {
    let mut card = card_now(here, pressed, page_open);
    if let Some(Corner {
        what: What::Near(near),
        told,
        ..
    }) = &mut card
    {
        *told = timers_of(config().lang, near);
        // (`card_now` has them where the places are: turned as they show.)
        let rows = near.iter_mut().map(|n| (n.place, &mut n.turn));
        let mut turning = TURNING.lock().unwrap_or_else(PoisonError::into_inner);
        turning.turn(rows, STEPS, Instant::now());
    }
    card
}

/// Whether an arrow of the card is still turning to its way: the card is
/// to be looked at again sooner.
pub fn corner_turning() -> bool {
    (TURNING.lock().unwrap_or_else(PoisonError::into_inner)).moving(Instant::now())
}

/// `corner_now`, its arrows where the places are.
fn card_now(here: Option<Here>, pressed: bool, page_open: bool) -> Option<Corner> {
    let c = config();
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if !s.summary_done {
        let first = *s.first.get_or_insert(now);
        // (Off, it is not kept for later either.)
        if !c.summary || here.is_some() || (pressed && first.elapsed() >= SETTLE) {
            s.summary_done = true;
            drop(s);
            checklist::shown();
            return None;
        }
        return (!page_open && first.elapsed() >= COMES).then_some(Corner {
            what: What::Summary,
            left: true,
            told: Vec::new(),
        });
    }
    drop(s);
    if !c.nearby || page_open {
        return None;
    }
    let near = near(&here?, c, MOST);
    if near.is_empty() {
        return None;
    }
    Some(Corner {
        what: What::Near(near),
        left: false,
        told: Vec::new(),
    })
}

/// What the timers of `near` say first, where they run (`cooldown::told`).
fn timers_of(lang: Lang, near: &[Near]) -> Vec<Option<String>> {
    (near.iter())
        .map(|n| {
            let status = cooldown::status(n.place)?;
            cooldown::told(lang, &status).into_iter().next()
        })
        .collect()
}

/// The `most` nearest places not done of the groups the settings show,
/// within their range of `me`, nearest first.
pub(crate) fn near(me: &Here, c: &Config, most: usize) -> Vec<Near> {
    let on_games = c.maps == map::MapOn::Game;
    let wanted = (
        map::layers_on(on_games),
        map::regions_on(on_games),
        checklist::changes(),
    );
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    if s.found.is_none_or(|t| t.elapsed() >= AGAIN) || s.found_for.as_ref() != Some(&wanted) {
        // (What changes it as it is looked for is looked for again.)
        s.places = not_done(&wanted.0, &wanted.1);
        s.found_for = Some(wanted);
        s.found = Some(Instant::now());
    }
    let near = nearest(me, &s.places, c.nearby_range as f32, most);
    drop(s);
    let step = std::f32::consts::TAU / f32::from(STEPS);
    near.into_iter()
        .map(|place| {
            // (Which way only of the few that show.)
            let (turn, far) = guide::bearing(me, map::circles::shown_at(place));
            Near {
                place,
                far: guide::shown_metres(far),
                turn: (turn / step).round().rem_euclid(f32::from(STEPS)) as u16,
                rise: guide::rise(me, place),
            }
        })
        .collect()
}

/// The `most` of `places` nearest to `me` within `range` metres, nearest
/// first: by how far alone (squared), over all the places not done.
fn nearest(me: &Here, places: &[usize], range: f32, most: usize) -> Vec<usize> {
    let on = map::circles::circles();
    let mut near: Vec<(usize, f32)> = places
        .iter()
        .filter_map(|&i| {
            let (x, y) = on.at(i);
            let (dx, dy) = (x - me.x, y - me.y);
            let far = dx * dx + dy * dy;
            (far <= range * range).then_some((i, far))
        })
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    near.truncate(most);
    near.into_iter().map(|(i, _)| i).collect()
}

/// The places still to go to (`checklist::places_open`) of the map's
/// layers `on` (those switched on in its tab) that are things to do: of a
/// line of the checklist, or ticked; of the regions chosen there.
fn not_done(on: &[usize], regions: &BTreeSet<usize>) -> Vec<usize> {
    let d = map::data();
    let open = checklist::places_open();
    let mut shown = vec![false; d.layers.len()];
    for &l in on {
        shown[l] = d.layers[l].to_be_had();
    }
    (d.places.iter().enumerate())
        .filter(|(i, p)| shown[p.layer] && open.get(*i).copied().unwrap_or(false))
        .map(|(i, _)| i)
        .filter(|&i| map::region::shows(regions, i))
        .collect()
}

/// The card's picture for an output `h` high.
///
/// The nearby card without its arrows is kept for what it shows (the
/// places, how far, the look, the size), and the arrows are laid on it
/// (`guide::apply_marks`): arrows that turn as the camera does paint
/// neither again.
pub fn corner_picture(corner: &Corner, h: u32) -> Option<Image> {
    let c = config();
    // (A place's name follows the checklist and the settings too: it is
    // what the card is painted of, and kept by.)
    let names = match &corner.what {
        What::Near(near) => names_of(c.lang, near),
        What::Summary => Vec::new(),
    };
    card_picture(c, corner, &names, h)
}

/// `corner_picture` in `c`'s look, the places called `names`.
fn card_picture(c: &Config, corner: &Corner, names: &[String], h: u32) -> Option<Image> {
    super::use_card_look(c);
    let k = super::over_scale(h);
    let r = 16.0 * k;
    let finished = |mut canvas: paint::Canvas| {
        let mask = super::gui::mask(&mut canvas, r, k);
        let (w, h) = (canvas.w, canvas.h);
        Image {
            width: w,
            height: h,
            pixels: canvas.finish(),
            mask: Some(mask),
            alpha: None,
        }
    };
    let near = match &corner.what {
        What::Summary => return Some(finished(summary(c, k, false)?)),
        What::Near(near) => near,
    };
    let key: CardKey = (
        (c.lang, c.pattern),
        super::pal(),
        super::accent_of(c),
        c.nearby_range,
        k.to_bits(),
        (near.iter().zip(names))
            .enumerate()
            .map(|(i, (n, name))| {
                let layer = map::data().places[n.place].layer;
                let hand = map::by_hand(n.place);
                let told = corner.told.get(i).cloned().flatten();
                let spot = map::spot(n.place);
                (name.clone(), n.far, n.rise, spot, layer, hand, told)
            })
            .collect(),
    );
    let mut kept = CARDS.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.get(&key).is_none() {
        let (canvas, marks) = nearby(c, k, (near, &corner.told), names, false)?;
        kept.put(key.clone(), (finished(canvas), marks));
    }
    let (base, marks) = kept.get(&key)?;
    let mut image = Image {
        width: base.width,
        height: base.height,
        pixels: base.pixels.clone(),
        mask: base.mask.clone(),
        alpha: base.alpha.clone(),
    };
    let marks: Vec<guide::Mark> = (marks.iter().zip(near))
        .map(|(m, n)| guide::Mark {
            turn: guide::turn_of(n.turn, STEPS),
            ..*m
        })
        .collect();
    drop(kept);
    guide::apply_marks(&mut image.pixels, (image.width, image.height), &marks);
    Some(image)
}

/// What a nearby card without its arrows is painted of: the language and the
/// pattern, the look, the accent, the range, its scale, and each place's name,
/// how far (and up) it is, where, its layer (what its tag says, and whether
/// it comes back: its pill), whether it is ticked by hand (its pill) and
/// what its timer says.
type CardKey = (
    (Lang, super::pattern::Pattern),
    super::Palette,
    paint::Rgb,
    u32,
    u32,
    Vec<CardRow>,
);

/// A row of [`CardKey`].
type CardRow = (
    String,
    u32,
    Option<i32>,
    Option<map::Spot>,
    usize,
    bool,
    Option<String>,
);

/// The nearby cards without their arrows painted last, and their arrows.
static CARDS: Mutex<paint::Kept<CardKey, (Image, Vec<guide::Mark>)>> =
    Mutex::new(paint::Kept::new(4));

/// The nearby card of `near`, as over the game for an output `h` high.
#[cfg(test)]
pub(crate) fn nearby_for_tests(near: Vec<Near>, h: u32) -> Option<Image> {
    let told = timers_of(config().lang, &near);
    let corner = Corner {
        what: What::Near(near),
        left: false,
        told,
    };
    corner_picture(&corner, h)
}

/// The card with made-up data, for the tutorial's picture of it: the
/// summary, or the nearby mark with three places, in `c`'s look at scale
/// `k`. Its corners are rounded by `16 * k`.
pub(crate) fn sample_card(c: &Config, summary_of: bool, k: f32) -> Option<paint::Canvas> {
    super::use_card_look(c);
    if summary_of {
        return summary(c, k, true);
    }
    // The first places of three kinds of things to find, near and far (only
    // those within the range set), and which way (in degrees).
    let d = map::data();
    let kinds: [(&str, u32, u32); 3] = [
        ("flamingos", 60, 0),
        ("doubloons", 170, 30),
        ("jumps", 280, 90),
    ];
    let near: Vec<Near> = kinds
        .into_iter()
        .filter(|&(_, far, _)| far <= c.nearby_range.max(100))
        .filter_map(|(key, far, degrees)| {
            let places = &d.layers.iter().find(|l| l.key == key)?.places;
            let turn = degrees * u32::from(STEPS) / 360;
            (!places.is_empty()).then_some(Near {
                place: places.start,
                far,
                turn: u16::try_from(turn).ok()?,
                rise: None,
            })
        })
        .collect();
    nearby(c, k, (&near, &[]), &names_of(c.lang, &near), true).map(|(cv, _)| cv)
}

/// An empty one of what `from` gives (its type kept by its module).
fn blank<T: Default>(_from: fn() -> Option<T>) -> T {
    T::default()
}

/// "2 h 14 min", "45 min".
fn length(secs: u64) -> String {
    let min = secs / 60;
    if min >= 60 {
        format!("{} h {} min", min / 60, min % 60)
    } else {
        format!("{} min", min.max(1))
    }
}

/// "+1.4%" (a comma where the language has).
fn percent(lang: Lang, p: f32) -> String {
    format!("+{}", share(lang, p))
}

/// "1.4%", the same way.
pub(super) fn share(lang: Lang, p: f32) -> String {
    let t = format!("{:.1}%", p.max(0.0));
    let dot = matches!(
        lang,
        Lang::En | Lang::Ja | Lang::Ko | Lang::ZhHans | Lang::ZhHant
    );
    if dot { t } else { t.replace('.', ",") }
}

/// What the last session did: how long, three tiles (things done,
/// achievements, of the whole game), the lines that went up the most. When
/// it did nothing new (or there was none), the tiles have all there is so
/// far.
fn summary(c: &Config, k: f32, sample: bool) -> Option<paint::Canvas> {
    let s = if sample {
        // Made up: 2 h 15 min, three lines gone up.
        let mut s = blank(checklist::last_session);
        (s.start, s.end) = (0, 2 * 3600 + 15 * 60);
        (s.things, s.unlocked, s.from, s.to) = (23, 2, 41.5, 42.9);
        for (key, n) in [("animals", 9), ("doubloons", 6), ("playlists", 4)] {
            s.lines.insert(key.to_owned(), n);
        }
        Some(s)
    } else {
        checklist::last_session()
    };
    let lang = c.lang;
    let pal = super::pal();
    let accent = super::accent_of(c);
    let word = |key| checklist::word(lang, key);
    let (width, pad) = ((560.0 * k).round(), 22.0 * k);
    let most = s.as_ref().map_or_else(Vec::new, |s| s.most());
    let rows = most.len().min(3);
    let whole = checklist::whole();
    let unlocked = super::unlocked_so_far();
    // (Not even a save was loaded with the mod yet.)
    let nothing = s.is_none() && whole.things.0 == 0 && unlocked == 0;
    let under = if rows > 0 || nothing { 270.0 } else { 246.0 };
    let height = (under * k + rows as f32 * 30.0 * k).round();
    let mut cv = super::gui::card(width, height, 16.0 * k, k, pal.pill_edge, pal.pill)?;
    let title_f = paint::font(22.0 * k, 700);
    let big_f = paint::font(28.0 * k, 800);
    let small_f = paint::font(14.0 * k, 400);
    let row_f = paint::font(16.0 * k, 400);
    let row_b = paint::font(16.0 * k, 700);
    let title = match &s {
        Some(s) => word("@s_last").replacen("{}", &length(s.end.saturating_sub(s.start)), 1),
        None if nothing => word("@read_fail").to_owned(),
        None => word("@set").to_owned(),
    };
    let title = cv.fitted(&title, title_f, width - 2.0 * pad);
    cv.text(pad, pad, &title, title_f, pal.white);
    // The tiles.
    let y = pad + 44.0 * k;
    let gap = 10.0 * k;
    // (With the achievements off there is none for them.)
    let n = if c.achievements { 3 } else { 2 };
    let tw = (width - 2.0 * pad - (n - 1) as f32 * gap) / n as f32;
    let [things, achievements, of_all] = match &s {
        Some(s) => [
            format!("+{}", s.things),
            format!("+{}", s.unlocked),
            percent(lang, s.to - s.from),
        ],
        None => [
            whole.things.0.to_string(),
            match c.total {
                0 => unlocked.to_string(),
                all => format!("{unlocked}/{all}"),
            },
            percent(lang, whole.percent).replacen('+', "", 1),
        ],
    };
    let tiles = [
        (things, word("@s_things"), accent),
        (
            achievements,
            word("@s_unlocked"),
            super::gui::word([0x6f, 0xe4, 0xcf]),
        ),
        (
            of_all,
            word("@s_whole"),
            super::gui::word([0xe6, 0xcb, 0x72]),
        ),
    ];
    let shown = tiles.iter().enumerate().filter(|(i, _)| n == 3 || *i != 1);
    for (i, (_, (big, what, rgb))) in shown.enumerate() {
        let x = pad + i as f32 * (tw + gap);
        cv.rounded(x, y, x + tw, y + 84.0 * k, 10.0 * k, pal.badge);
        cv.text(x + 12.0 * k, y + 10.0 * k, big, big_f, *rgb);
        let what = cv.fitted(what, small_f, tw - 20.0 * k);
        cv.text(x + 12.0 * k, y + 52.0 * k, &what, small_f, pal.muted);
    }
    let mut y = y + 100.0 * k;
    if rows > 0 {
        cv.text(pad, y, word("@s_most"), small_f, pal.muted);
        y += 24.0 * k;
        for (key, n) in most.iter().take(rows) {
            let t = format!("+{n}");
            let tw = cv.width(&t, row_b);
            let name = cv.fitted(word(key), row_f, width - 2.0 * pad - tw - 16.0 * k);
            cv.text(pad, y, &name, row_f, pal.white);
            cv.text_right(width - pad, y, &t, row_b, accent);
            y += 30.0 * k;
        }
    }
    if nothing {
        let how = checklist::text(lang, "@read_fail").1;
        let how = cv.fitted(how, small_f, width - 2.0 * pad);
        cv.text(pad, y, &how, small_f, pal.white);
    }
    let gone = word("@s_gone");
    cv.text(pad, height - pad - 38.0 * k, gone, small_f, pal.muted);
    let off = cv.fitted(word("@off_in_set"), small_f, width - 2.0 * pad);
    cv.text(pad, height - pad - 18.0 * k, &off, small_f, pal.subtle);
    Some(cv)
}

/// The places' names, as the card shows them.
fn names_of(lang: Lang, near: &[Near]) -> Vec<String> {
    near.iter()
        .map(|n| map::place_name(lang, n.place))
        .collect()
}

/// What kind of thing place `i` is, as its tag on the card: one of its
/// layer ("Knife flight"; the layer's name where there is no word for one);
/// none where its `name` already says it ("Safe · Cafe…").
pub(crate) fn kind_tag(lang: Lang, i: usize, name: &str) -> Option<&'static str> {
    let layer = &map::data().layers[map::data().places[i].layer];
    let one = checklist::word(lang, &format!("@one_{}", layer.key));
    let all = map::layer_name(lang, layer);
    let named = name.to_lowercase();
    let says = |w: &str| !w.is_empty() && named.contains(&w.to_lowercase());
    let tag = if one.is_empty() { all } else { one };
    (!tag.is_empty() && !says(one) && !says(all)).then_some(tag)
}

/// A row's second line in `room`: how far (up or down, and where: as
/// `guide::far_line`), and its kind's tag (`kind_tag`) at the right, cut
/// first (and left out where little of it would show): never how far.
fn second_line(
    cv: &mut paint::Canvas,
    lang: Lang,
    (n, name): (&Near, &str),
    (far_f, tag_f): (paint::Font, paint::Font),
    (room, k): (f32, f32),
) -> (String, Option<String>) {
    let what = (n.far, n.rise, map::spot(n.place));
    let far = guide::far_line(cv, lang, what, far_f, room);
    let tag = kind_tag(lang, n.place, name).and_then(|tag| {
        let left = room - cv.width(&far, far_f) - 12.0 * k;
        let fits = cv.width(tag, tag_f) <= left;
        (fits || left >= 48.0 * k).then(|| cv.fitted(tag, tag_f, left))
    });
    (far, tag)
}

/// The colours of the nearby card: on a pattern its faintest words are
/// clearer, as the page's are.
pub(super) fn card_words(c: &Config) -> super::Palette {
    let mut pal = super::pal();
    if c.pattern != super::pattern::Pattern::NONE && !super::gui::worn() {
        pal.subtle = paint::mix(pal.subtle, pal.white, 0.3);
    }
    pal
}

/// The nearest places not done: a heading, then each with an arrow which
/// way, its name (`names`, `names_of`), its timer where it runs (`told`,
/// `timers_of`), how far, and what kind of thing it is at the right; and
/// the arrows (drawn on it when `with_marks`).
fn nearby(
    c: &Config,
    k: f32,
    (near, told): (&[Near], &[Option<String>]),
    names: &[String],
    with_marks: bool,
) -> Option<(paint::Canvas, Vec<guide::Mark>)> {
    let lang = c.lang;
    let pal = card_words(c);
    let accent = super::accent_of(c);
    let (width, pad, row) = ((380.0 * k).round(), 14.0 * k, 46.0 * k);
    let height = (pad * 2.0 + 26.0 * k + near.len() as f32 * row + 20.0 * k).round();
    let mut cv = super::gui::patterned_card((width, height), 16.0 * k, k, c.pattern)?;
    let head_f = paint::font(14.0 * k, 700);
    let name_f = paint::font(16.0 * k, 600);
    let far_f = paint::font(13.0 * k, 400);
    let tag_f = paint::font(13.0 * k, 600);
    let head = format!(
        "{} · {} m",
        checklist::word(lang, "@near_title"),
        c.nearby_range
    );
    cv.text(pad, pad, &head, head_f, accent);
    let mut y = pad + 26.0 * k;
    let r = 16.0 * k;
    let mut marks = Vec::new();
    for (i, (n, name)) in near.iter().zip(names).enumerate() {
        let (cx, cy) = (pad + r, y + row / 2.0);
        let mark = guide::Mark {
            at: (cx, cy),
            disc: r,
            r: r - 5.0 * k,
            turn: guide::turn_of(n.turn, STEPS),
            rise: n.rise.unwrap_or(0),
            accent,
        };
        if with_marks {
            mark.draw(&mut cv);
        }
        marks.push(mark);
        let x = pad + 2.0 * r + 12.0 * k;
        // Its tags (ticked by hand, comes back) at the right of its name,
        // always, as in the page's rows (the name gives way).
        let mut room = width - x - pad;
        let size = checklist_page::HAND_ROW;
        let tags_w = checklist_page::tags_width(&mut cv, lang, n.place, k, size);
        if tags_w > 0.0 {
            let left = width - pad - (tags_w - 8.0 * k);
            checklist_page::tag_pills(&mut cv, lang, n.place, (left, cy - 10.0 * k), k, size);
            room -= tags_w;
        }
        let shown = checklist_page::cut(&mut cv, name, name_f, room);
        cv.text(x, cy - 20.0 * k, &shown, name_f, pal.white);
        // Its timer runs: when it is there again, first (cut before how
        // far it is).
        let (mut x2, mut room2) = (x, width - x - pad);
        if let Some(t) = told.get(i).and_then(Option::as_deref) {
            let far_w = cv.width(&guide::far_text(lang, n.far), far_f);
            let t = checklist_page::cut(&mut cv, &format!("{t} · "), far_f, room2 - far_w);
            cv.text(x2, cy + 1.0 * k, &t, far_f, accent);
            let w = cv.width(&t, far_f);
            (x2, room2) = (x2 + w, room2 - w);
        }
        let fonts = (far_f, tag_f);
        let (far, tag) = second_line(&mut cv, lang, (n, name), fonts, (room2, k));
        cv.text(x2, cy + 1.0 * k, &far, far_f, pal.muted);
        if let Some(tag) = tag {
            cv.text_right(width - pad, cy + 1.0 * k, &tag, tag_f, accent);
        }
        y += row;
    }
    let off = cv.fitted(
        checklist::word(lang, "@off_in_set"),
        far_f,
        width - 2.0 * pad,
    );
    cv.text(pad, y + 2.0 * k, &off, far_f, pal.subtle);
    Some((cv, marks))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// At each start there is a card, whether the last session did anything
    /// or not; it goes as the game is played, and does not come back.
    #[test]
    fn the_start_has_its_card_each_time() {
        let summary_shows = |here, page_open| {
            card_now(here, false, page_open).is_some_and(|c| c.what == What::Summary)
        };
        // (Not while the screen is still black.)
        assert!(!summary_shows(None, false));
        STATE.lock().unwrap().first = Instant::now().checked_sub(COMES);
        assert!(!summary_shows(None, true) && summary_shows(None, false));
        let c = Config::default();
        assert!(summary(&c, 1.0, false).is_some() && summary(&c, 1.0, true).is_some());
        let me = Here {
            x: 0.0,
            y: 0.0,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        assert!(!summary_shows(Some(me), false) && !summary_shows(None, false));
    }

    /// The nearest places, nearest first, none past the range: as going
    /// through all of them with their bearings gave.
    #[test]
    fn the_nearest_places_come_first() {
        let d = map::data();
        let p = &d.places[d.places.len() / 2];
        let me = Here {
            x: p.x + 3.0,
            y: p.y - 4.0,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        let all: Vec<usize> = (0..d.places.len()).collect();
        let far = |i: usize| guide::bearing(&me, (d.places[i].x, d.places[i].y)).1;
        for (range, most) in [(300.0, 3), (1000.0, 5), (4.0, 3)] {
            let near = nearest(&me, &all, range, most);
            let mut slow: Vec<usize> = (all.iter().copied()).filter(|&i| far(i) <= range).collect();
            slow.sort_by(|&a, &b| far(a).total_cmp(&far(b)));
            slow.truncate(most);
            let fars = |of: &[usize]| of.iter().map(|&i| far(i)).collect::<Vec<f32>>();
            assert_eq!(fars(&near), fars(&slow), "{range}");
        }
        assert!(nearest(&me, &all, 1000.0, 5).len() == 5);
        assert!(nearest(&me, &[], 1000.0, 5).is_empty());
    }

    /// The nearby card from what is kept, its arrows laid on it, is the
    /// card painted whole with its arrows: at every turn, up, down and
    /// level, at several sizes, the first time and again.
    #[test]
    fn the_kept_card_is_the_one_painted_whole() {
        let c = Config::default();
        // (Names of their own: a place's own follows the settings, which
        // other tests change meanwhile.)
        let names = [
            "Water tower",
            "Łowienie okazji",
            "A long name of a place, cut",
        ]
        .map(String::from)
        .to_vec();
        let near = |turn: u16| -> Vec<Near> {
            [(0, 40, None), (1, 120, Some(12)), (2, 260, Some(-30))]
                .into_iter()
                .enumerate()
                .map(|(i, (place, far, rise))| Near {
                    place,
                    far,
                    turn: (turn + 5 * i as u16) % STEPS,
                    rise,
                })
                .collect()
        };
        let patterned = Config {
            pattern: super::super::pattern::Pattern::NONE.step(true),
            ..c.clone()
        };
        for (h, c) in [(720, &c), (1080, &c), (2160, &c), (1440, &patterned)] {
            let every = if h == 1080 { 1 } else { 5 };
            for turn in (0..STEPS).step_by(every) {
                let near = near(turn);
                super::super::use_look(c);
                let k = super::super::scale(h);
                let told = [None, Some("Wraca za 1 h 12 min 00 s".to_owned()), None];
                let (cv, _) = nearby(c, k, (&near, &told), &names, true).unwrap();
                let (w, ch) = (cv.w, cv.h);
                let whole = cv.finish();
                let corner = Corner {
                    what: What::Near(near.clone()),
                    left: false,
                    told: told.to_vec(),
                };
                for _ in 0..2 {
                    let kept = card_picture(c, &corner, &names, h).unwrap();
                    assert_eq!((kept.width, kept.height), (w, ch));
                    assert!(kept.pixels == whole, "{h} {turn}");
                }
            }
        }
    }

    /// The places the card can show: of a line, or ticked.
    fn shown_places() -> Vec<usize> {
        let d = map::data();
        (0..d.places.len())
            .filter(|&i| d.layers[d.places[i].layer].to_be_had())
            .collect()
    }

    /// What cannot be ticked (bars, food, shops, ATMs: the services) is
    /// never nearby, even with all the map's layers on.
    #[test]
    fn services_are_never_nearby() {
        let d = map::data();
        let all: Vec<usize> = (0..d.layers.len()).collect();
        let services = d.groups.iter().find(|g| g.key == "@m_services").unwrap();
        assert!(services.layers.len() > 10);
        for i in not_done(&all, &BTreeSet::new())
            .into_iter()
            .chain(shown_places())
        {
            assert!(!services.layers.contains(&d.places[i].layer), "{i}");
        }
    }

    /// A place's tag is left out where its name says what it is (in any
    /// case), and said where it does not: a knife flight by its own name,
    /// in every language.
    #[test]
    fn a_tag_is_not_what_the_name_says() {
        let d = map::data();
        let first = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        let (safe, knife, card) = (first("safes"), first("knife"), first("cards"));
        for lang in Lang::ALL {
            let name = map::place_name(lang, safe);
            assert_eq!(kind_tag(lang, safe, &name), None, "{lang:?} {name}");
            assert_eq!(kind_tag(lang, safe, &name.to_uppercase()), None, "{lang:?}");
            let one = checklist::word(lang, "@one_knife");
            assert!(!one.is_empty(), "{lang:?}");
            assert_eq!(kind_tag(lang, knife, "Neo Paloma Apartments"), Some(one));
            let said = format!("{} · Neo Paloma", one.to_lowercase());
            assert_eq!(kind_tag(lang, knife, &said), None, "{lang:?}");
            // (The layer's name where there is no word for one of it.)
            let all = map::layer_name(lang, &d.layers[d.places[card].layer]);
            assert_eq!(kind_tag(lang, card, "Lexi Campbell"), Some(all));
            assert_eq!(kind_tag(lang, card, &format!("{all} #3")), None);
        }
        // Each place shown with a tag says one, of a word of its language.
        for lang in [Lang::Pl, Lang::En] {
            for i in shown_places() {
                if let Some(tag) = kind_tag(lang, i, &map::place_name(lang, i)) {
                    assert!(!tag.is_empty() && !tag.starts_with('@'), "{lang:?} {i}");
                }
            }
        }
    }

    /// On the card's second line the tag fits beside how far it is (up or
    /// down, and where), cut first: how far is never cut, nor anything of
    /// it changed by the tag, in every language and size; and a tag of a
    /// usual length shows whole where it is only how far.
    #[test]
    fn the_tag_never_cuts_how_far() {
        // (What a place is called goes by the settings.)
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let places = shown_places();
        let mut c = Config::default();
        for lang in Lang::ALL {
            c.lang = lang;
            super::super::use_look(&c);
            for h in [720, 1080, 2160] {
                let k = super::super::scale(h);
                let (width, pad, r) = ((380.0 * k).round(), 14.0 * k, 16.0 * k);
                let room = width - (pad + 2.0 * r + 12.0 * k) - pad;
                let far_f = paint::font(13.0 * k, 400);
                let tag_f = paint::font(13.0 * k, 600);
                let mut cv = paint::Canvas::new(8, 8).unwrap();
                let mut tagged = 0;
                for &place in places.iter().step_by(if h == 1080 { 1 } else { 9 }) {
                    let name = map::place_name(lang, place);
                    for (far, rise) in [(40, None), (950, Some(-30)), (1240, Some(120))] {
                        let n = Near {
                            place,
                            far,
                            turn: 0,
                            rise,
                        };
                        let fonts = (far_f, tag_f);
                        let (line, tag) = second_line(&mut cv, lang, (&n, &name), fonts, (room, k));
                        let what = (far, rise, map::spot(place));
                        let alone = guide::far_line(&mut cv, lang, what, far_f, room);
                        assert_eq!(line, alone, "{lang:?} {h} {place}");
                        assert!(!line.contains('…'), "{lang:?} {h} {place}: {line}");
                        let Some(tag) = tag else { continue };
                        let used = cv.width(&line, far_f) + 12.0 * k + cv.width(&tag, tag_f);
                        assert!(used <= room + 0.5, "{lang:?} {h} {place}: {line} | {tag}");
                        if rise.is_none() && map::spot(place).is_none() {
                            let whole = kind_tag(lang, place, &name).unwrap();
                            assert!(whole.chars().count() > 26 || tag == whole, "{lang:?} {tag}");
                        }
                        tagged += 1;
                    }
                }
                assert!(tagged > 100, "{lang:?} {h}");
            }
        }
    }
}
