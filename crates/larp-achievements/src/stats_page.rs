//! The statistics page: what the game itself counts of a save (time played,
//! money, fights, the police, travel...), its groups in the left column and
//! the figures of the group chosen in the right one, with Jason's and
//! Lucia's own under the whole save's.
//!
//! Which statistics are shown, and how each is read, is in
//! `checklist/stats.txt`; what they are called is in the names' files
//! (`t.<key>`). They are read with the checklist's counts: nothing more is
//! asked of the game.

use std::collections::HashMap;
use std::sync::OnceLock;

use super::checklist::{self, Single};
use super::checklist_page::{self, Row, Span, card};
use super::{BoardData, Item, Lang, Place, accent_of, folded, gui, map, paint, pal, small_top};

/// Whose the statistics of the whole save are, and of each of the two.
const THE_SAVE: u32 = 0x5b5e_effe;
const JASON: u32 = 0x2535_0e5c;
const LUCIA: u32 = 0xb363_4b85;

/// How a statistic's value is told.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// How many.
    Count,
    /// Dollars.
    Money,
    /// Metres (a float), told in kilometres, or miles in English.
    Distance,
    /// Metres (a float), told as they are.
    Metres,
    /// Milliseconds, told in hours and minutes.
    Millis,
    /// Seconds, the same.
    Seconds,
    /// A share in percent (a float).
    Percent,
    /// Pounds (a float).
    Pounds,
    /// Some other float.
    Float,
}

#[derive(Debug)]
struct Stat {
    key: &'static str,
    name: u32,
    of: u32,
    /// Whose, when it is not of the save and its two.
    whose: Option<u32>,
    kind: Kind,
}

#[derive(Debug)]
struct Group {
    key: &'static str,
    stats: Vec<Stat>,
}

fn groups() -> &'static [Group] {
    static READ: OnceLock<Vec<Group>> = OnceLock::new();
    READ.get_or_init(|| parse(include_str!("checklist/stats.txt")))
}

fn parse(text: &'static str) -> Vec<Group> {
    let mut out: Vec<Group> = Vec::new();
    for line in text.lines().map(str::trim) {
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if let Some(key) = line.strip_prefix("= ") {
            out.push(Group {
                key: key.trim(),
                stats: Vec::new(),
            });
            continue;
        }
        let f: Vec<&str> = line.split('|').collect();
        let hex = |s: &str| u32::from_str_radix(s, 16).ok();
        let kind = match f.get(3).copied() {
            Some("n") => Kind::Count,
            Some("m") => Kind::Money,
            Some("d") => Kind::Distance,
            Some("e") => Kind::Metres,
            Some("t") => Kind::Millis,
            Some("s") => Kind::Seconds,
            Some("p") => Kind::Percent,
            Some("w") => Kind::Pounds,
            Some("f") => Kind::Float,
            _ => continue,
        };
        let (Some(name), Some(of), Some(group)) = (hex(f[1]), hex(f[2]), out.last_mut()) else {
            continue;
        };
        group.stats.push(Stat {
            key: f[0],
            name,
            of,
            whose: f.get(4).and_then(|s| hex(s)),
            kind,
        });
    }
    out
}

/// The statistics' names, for the game to be asked for all of their rows.
pub(crate) fn names() -> Vec<u32> {
    let mut out: Vec<u32> = groups()
        .iter()
        .flat_map(|g| g.stats.iter().map(|s| s.name))
        .collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// What a statistic or a group is called (`t.<key>`), and the sentence about
/// it.
fn named(lang: Lang, key: &str) -> (&'static str, &'static str) {
    map::stat_named(lang, key)
}

/// A group in the left column: its key, and how many of its figures there are.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct GroupRow {
    pub(crate) key: &'static str,
    pub(crate) n: usize,
}

/// A figure in the right column: what it is, how much, and how much of it is
/// Jason's and Lucia's ("" when the game does not keep that).
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Shown {
    pub(crate) key: &'static str,
    pub(crate) label: &'static str,
    pub(crate) value: String,
    pub(crate) who: String,
    /// One of the four fitness levels of one of the two, 0 to 4.
    pub(crate) level: Option<u8>,
    /// How many of how many there are, where that is known.
    pub(crate) of: Option<(u32, u32)>,
    /// A criminal profile's score, -100 to +10.
    pub(crate) score: Option<f32>,
}

/// The criminal profile's levels: where each starts, its colour, and its
/// word (with an "f" after it, as it is said of Lucia).
const LEVELS_OF_PROFILE: [(f32, u32); 4] = [
    (-100.0, 0xE2626A),
    (-71.0, 0xEE9A62),
    (-41.0, 0xE6CB72),
    (-11.0, 0x6FE4CF),
];
/// Where the profile ends.
const BEST: f32 = 10.0;

/// A score as it is written: whole, or with its tenths.
fn points(lang: Lang, score: f32) -> String {
    let tenths = (score * 10.0).round() as i32;
    if tenths % 10 == 0 {
        return (tenths / 10).to_string();
    }
    let sign = if tenths < 0 { "-" } else { "" };
    format!("{sign}{}", decimal(lang, score.abs()))
}

/// Which of the levels a score is at.
fn profile_level(score: f32) -> usize {
    LEVELS_OF_PROFILE
        .iter()
        .rposition(|l| score >= l.0)
        .unwrap_or(0)
}

/// A level's word, as it is said of Jason (`0`) or Lucia.
fn profile_word(lang: Lang, level: usize, who: usize) -> &'static str {
    let own = checklist::word(
        lang,
        &format!("@p_{}{}", level + 1, if who == 1 { "f" } else { "" }),
    );
    if own.is_empty() {
        checklist::word(lang, &format!("@p_{}", level + 1))
    } else {
        own
    }
}

/// The two profiles, as rows, as far as they are known.
fn profiles(lang: Lang) -> Vec<Item> {
    let scores = crate::host::host().profile();
    (scores.into_iter().zip(["Jason", "Lucia"]).enumerate())
        .filter_map(|(who, (score, name))| {
            let score = score?;
            Some(Item::Stat(Shown {
                key: "profile",
                label: checklist::word(lang, "@profile"),
                value: profile_word(lang, profile_level(score), who).to_owned(),
                who: name.to_owned(),
                level: None,
                of: None,
                score: Some(score),
            }))
        })
        .collect()
}

/// The statistics with a known most: the line of the checklist that has
/// all of them.
const MOST: [(&str, &str); 3] = [
    ("missions", "story"),
    ("sidetasks", "tasks"),
    ("challenges", "challenges"),
];

/// How many of how many `key` is at `v`, where that is known (and not past
/// it).
fn of_most(key: &str, v: u32) -> Option<(u32, u32)> {
    let (_, line) = MOST.iter().find(|(k, _)| *k == key)?;
    let most = checklist::all_of_line(line)?;
    (v <= most).then_some((v, most))
}

/// The four fitness levels, as the game draws them: its colour and sign.
const SKILLS: [(&str, u32, Sign); 4] = [
    ("strength", 0xEDA7BF, Sign::Heart),
    ("cardio", 0x6FE4CF, Sign::Bolt),
    ("focus", 0x9F82F9, Sign::Eye),
    ("weight", 0xC8C8D0, Sign::Scale),
];

/// How many levels each has.
const LEVELS: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Heart,
    Bolt,
    Eye,
    Scale,
}

fn skill(key: &str) -> Option<(paint::Rgb, Sign)> {
    SKILLS
        .iter()
        .find(|(k, ..)| *k == key)
        .map(|&(_, rgb, sign)| (paint::rgb(rgb), sign))
}

/// Those of the statistics that are there, by their row.
type Values = HashMap<Single, u32>;

fn matches(lang: Lang, s: &Stat, search: &str) -> bool {
    search.is_empty() || folded(named(lang, s.key).0).contains(search)
}

/// The left column: the groups with anything there (all of them before
/// anything was read), under a search those with a figure it finds.
pub(crate) fn items(lang: Lang, search: &str) -> Vec<Item> {
    let values = checklist::stat_values();
    let search = folded(search.trim());
    if values.is_some() {
        // (Looked for from now on: there by the time their group is opened.)
        crate::host::host().profile();
    }
    let mut out = vec![Item::Reading(checklist::reading())];
    for g in groups() {
        let n = (g.stats.iter())
            .filter(|s| matches(lang, s, &search))
            .filter(|s| values.as_ref().is_none_or(|v| there(v, s)))
            .count();
        if n > 0 || search.is_empty() && values.is_none() {
            out.push(Item::StatGroup(GroupRow { key: g.key, n }));
        }
    }
    if out.len() == 1 && !search.is_empty() {
        out.push(Item::NoMatch);
    }
    out
}

/// The right column: the figures of the group `key`.
pub(crate) fn rows(lang: Lang, search: &str, key: &str) -> Vec<Item> {
    let Some(g) = groups().iter().find(|g| g.key == key) else {
        return Vec::new();
    };
    let search = folded(search.trim());
    // Nothing read yet: the way to read it, in place of the numbers.
    let Some(values) = checklist::stat_values() else {
        return vec![Item::Reading(checklist::reading())];
    };
    let mut out = Vec::new();
    for s in g.stats.iter().filter(|s| matches(lang, s, &search)) {
        if !there(&values, s) {
            continue;
        }
        // A level: one row each, as the game shows them.
        if skill(s.key).is_some() {
            for (whose, name) in [(JASON, "Jason"), (LUCIA, "Lucia")] {
                let Some(v) = value_of(&values, s, whose) else {
                    continue;
                };
                let v = v.min(LEVELS);
                out.push(Item::Stat(Shown {
                    key: s.key,
                    label: named(lang, s.key).0,
                    value: format!("{v}/{LEVELS}"),
                    who: name.to_owned(),
                    level: Some(v as u8),
                    of: None,
                    score: None,
                }));
            }
            continue;
        }
        // (What the game keeps only for each of the two, as their level-ups,
        // is theirs together.)
        let both = || match (value_of(&values, s, JASON), value_of(&values, s, LUCIA)) {
            (Some(j), Some(l)) if s.whose.is_none() => added(s.kind, j, l),
            _ => None,
        };
        let all = value_of(&values, s, s.whose.unwrap_or(THE_SAVE)).or_else(both);
        let who = if s.whose.is_none() {
            let j = value_of(&values, s, JASON).map(|v| told(lang, s.kind, v));
            let l = value_of(&values, s, LUCIA).map(|v| told(lang, s.kind, v));
            match (j, l) {
                (Some(j), Some(l)) => format!("Jason {j} · Lucia {l}"),
                _ => String::new(),
            }
        } else {
            String::new()
        };
        out.push(Item::Stat(Shown {
            key: s.key,
            label: named(lang, s.key).0,
            value: all.map(|v| told(lang, s.kind, v)).unwrap_or_default(),
            who,
            level: None,
            of: all
                .filter(|_| s.kind == Kind::Count)
                .and_then(|v| of_most(s.key, v)),
            score: None,
        }));
    }
    // (The profiles are not among the statistics, but are of the two.)
    if g.key == "people" && search.is_empty() {
        out.splice(0..0, profiles(lang));
    }
    if out.is_empty() {
        out.push(Item::NoMatch);
    }
    out
}

/// The game keeps it: for the whole save, or (as their fitness) for each of
/// the two.
fn there(values: &Values, s: &Stat) -> bool {
    value_of(values, s, s.whose.unwrap_or(THE_SAVE)).is_some()
        || s.whose.is_none() && value_of(values, s, JASON).is_some()
}

fn value_of(values: &Values, s: &Stat, whose: u32) -> Option<u32> {
    values.get(&(s.name, s.of, whose)).copied()
}

/// The time played, for the page's card.
fn time_played(lang: Lang) -> Option<String> {
    let values = checklist::stat_values()?;
    let s = groups()
        .iter()
        .flat_map(|g| &g.stats)
        .find(|s| s.key == "time")?;
    value_of(&values, s, THE_SAVE).map(|v| told(lang, s.kind, v))
}

/// The decimal point as `lang` writes it.
fn point(lang: Lang) -> char {
    match lang {
        Lang::En | Lang::Ja | Lang::Ko | Lang::ZhHans | Lang::ZhHant => '.',
        _ => ',',
    }
}

/// `x` with one decimal, its thousands apart.
pub(crate) fn decimal(lang: Lang, x: f32) -> String {
    let x = if x.is_finite() { x.max(0.0) } else { 0.0 };
    let tenths = (x * 10.0).round() as u64;
    let whole = u32::try_from(tenths / 10).unwrap_or(u32::MAX);
    format!(
        "{}{}{}",
        checklist::grouped(whole, lang),
        point(lang),
        tenths % 10
    )
}

/// How much `raw` is, as `kind` tells it.
/// Two of it as one, where two make one more (not a record, a share or a
/// weight).
fn added(kind: Kind, a: u32, b: u32) -> Option<u32> {
    match kind {
        Kind::Count | Kind::Money | Kind::Millis | Kind::Seconds => Some(a.saturating_add(b)),
        Kind::Distance => Some((f32::from_bits(a) + f32::from_bits(b)).to_bits()),
        _ => None,
    }
}

fn told(lang: Lang, kind: Kind, raw: u32) -> String {
    let float = f32::from_bits(raw);
    match kind {
        Kind::Count => checklist::grouped(raw, lang),
        Kind::Money => format!("${}", checklist::grouped(raw, lang)),
        Kind::Distance if lang == Lang::En => format!("{} mi", decimal(lang, float / 1609.344)),
        Kind::Distance => format!("{} km", decimal(lang, float / 1000.0)),
        Kind::Metres => format!("{} m", decimal(lang, float)),
        Kind::Percent => format!("{}%", decimal(lang, float)),
        Kind::Pounds => format!("{} lb", decimal(lang, float)),
        Kind::Float => decimal(lang, float),
        Kind::Millis => hours(raw / 1000),
        Kind::Seconds => hours(raw),
    }
}

/// So many seconds in hours and minutes.
fn hours(secs: u32) -> String {
    let (h, m) = (secs / 3600, secs / 60 % 60);
    if h > 0 {
        format!("{h} h {m:02} min")
    } else {
        format!("{m} min {:02} s", secs % 60)
    }
}

/// Paints both columns, and over them the page's card and the group's.
pub(crate) fn paint(c: &mut paint::Canvas, d: &BoardData, size: Span, k: f32) -> Option<()> {
    let bw = c.w as f32 / k;
    let (a, b) = checklist_page::spans(bw);
    card_left(c, d, a, k);
    if let Some(group) = d.group {
        card_right(c, d, group, b, k);
    }
    let (left, right) = checklist_page::columns(d);
    let lit = !d.on_gear;
    checklist_page::list(c, d, &left, (Place::Left, a), size, lit && !d.deep, k)?;
    checklist_page::list(c, d, &right, (Place::Right, b), size, lit && d.deep, k)
}

fn card_box(c: &mut paint::Canvas, (x0, x1): Span, k: f32) -> f32 {
    let (top, bottom) = (checklist_page::CARD.start * k, checklist_page::CARD.end * k);
    c.rounded(x0 * k, top, x1 * k, bottom, 9.0 * k, pal().card);
    (top + bottom) / 2.0
}

/// The left card: the page's name, and the time played.
fn card_left(c: &mut paint::Canvas, d: &BoardData, span: Span, k: f32) {
    let lang = d.config.lang;
    let cy = card_box(c, span, k);
    let x = (span.0 + 24.0) * k;
    let room = span.1 * k - 14.0 * k - x;
    let small = paint::font(15.0 * k, 400);
    let (word, about) = checklist::text(lang, "@stats_tab");
    let time = time_played(lang);
    let top = c.fitted(
        if time.is_some() {
            named(lang, "time").0
        } else {
            word
        },
        small,
        room,
    );
    c.text(x, small_top(cy - 17.0 * k, small), &top, small, pal().muted);
    let big = paint::font(23.0 * k, 600);
    let text = c.fitted(time.as_deref().unwrap_or(about), big, room);
    c.text(x, small_top(cy + 10.0 * k, big), &text, big, pal().white);
}

/// The right card: the group's name and what is in it.
fn card_right(c: &mut paint::Canvas, d: &BoardData, group: &str, span: Span, k: f32) {
    let lang = d.config.lang;
    let cy = card_box(c, span, k);
    let x = (span.0 + 24.0) * k;
    let room = span.1 * k - 18.0 * k - x;
    let (name, about) = named(lang, &format!("g.{group}"));
    let f = paint::font(22.0 * k, 600);
    let name = c.fitted(name, f, room);
    c.text(x, small_top(cy - 14.0 * k, f), &name, f, pal().white);
    let f = paint::font(15.0 * k, 400);
    let about = c.fitted(about, f, room);
    c.text(x, small_top(cy + 15.0 * k, f), &about, f, pal().muted);
}

/// A group's or a figure's row.
pub(crate) fn row(c: &mut paint::Canvas, item: &Item, at: &Row, d: &BoardData) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let right = w - 14.0 * k;
    match item {
        Item::StatGroup(g) => {
            let x = 14.0 * k;
            let shown = d.group == Some(g.key);
            let bg = if shown {
                paint::mix(pal().card, accent, 0.22)
            } else {
                pal().page
            };
            if shown || at.chosen {
                card(c, at, x, bg, accent);
            }
            let small = paint::font(14.5 * k, 400);
            let count = if g.n > 0 {
                g.n.to_string()
            } else {
                String::new()
            };
            c.text_right(right, small_top(cy, small), &count, small, pal().muted);
            let x = x + 16.0 * k;
            let f = paint::font(16.0 * k, 600);
            let room = right - c.width(&count, small) - 12.0 * k - x;
            let name = c.fitted(named(lang, &format!("g.{}", g.key)).0, f, room);
            let rgb = if shown || at.chosen {
                pal().white
            } else {
                pal().name_locked
            };
            c.text(x, small_top(cy, f), &name, f, rgb);
        }
        Item::Stat(s) if s.level.is_some() => level_row(c, s, at, accent),
        Item::Stat(Shown {
            score: Some(score), ..
        }) => profile_row(c, item, *score, at, (lang, accent)),
        Item::Stat(s) => {
            card(c, at, 0.0, pal().card, accent);
            let x = 18.0 * k;
            let big = paint::font(17.0 * k, 600);
            let (ly, vy) = if s.who.is_empty() {
                (cy, cy)
            } else {
                (cy - 11.0 * k, cy - 11.0 * k)
            };
            let vw = match s.of {
                Some(of) => of_most_drawn(c, lang, of, (right, vy), k, accent),
                None => {
                    c.text_right(right, small_top(vy, big), &s.value, big, accent);
                    c.width(&s.value, big)
                }
            };
            let name_f = paint::font(16.0 * k, 400);
            let room = right - vw - 16.0 * k - x;
            let label = c.fitted(s.label, name_f, room);
            c.text(x, small_top(ly, name_f), &label, name_f, pal().white);
            if !s.who.is_empty() {
                let f = paint::font(13.5 * k, 400);
                let who = c.fitted(&s.who, f, right - x);
                c.text(x, small_top(cy + 13.0 * k, f), &who, f, pal().muted);
            }
        }
        _ => {}
    }
}

/// "57 / 140" with a badge of its share in percent before it, green only
/// when all are done; ending at `right`, its middle at `cy`. How wide it is.
fn of_most_drawn(
    c: &mut paint::Canvas,
    lang: Lang,
    (have, most): (u32, u32),
    (right, cy): (f32, f32),
    k: f32,
    accent: paint::Rgb,
) -> f32 {
    let big = paint::font(17.0 * k, 600);
    let small = paint::font(14.0 * k, 400);
    let share = (u64::from(have) * 100)
        .checked_div(u64::from(most))
        .unwrap_or(0);
    let all = have >= most;
    let most = format!(" / {}", checklist::grouped(most, lang));
    let have = checklist::grouped(have, lang);
    c.text_right(
        right,
        small_top(cy + 1.0 * k, small),
        &most,
        small,
        pal().muted,
    );
    let end = right - c.width(&most, small);
    c.text_right(end, small_top(cy, big), &have, big, accent);
    let end = end - c.width(&have, big) - 10.0 * k;
    // The badge.
    let f = paint::font(12.5 * k, 700);
    let text = format!("{share}%");
    let (pad, tall) = (7.0 * k, 20.0 * k);
    let x0 = end - c.width(&text, f) - 2.0 * pad;
    let (bg, rgb) = if all {
        (accent, pal().page)
    } else {
        (empty(), pal().muted)
    };
    c.rounded(x0, cy - tall / 2.0, end, cy + tall / 2.0, tall / 2.0, bg);
    c.text(x0 + pad, small_top(cy, f), &text, f, rgb);
    right - x0
}

/// A criminal profile: whose, its level and score, a bar of the four levels
/// with where it is, and how far the next one is.
fn profile_row(
    c: &mut paint::Canvas,
    item: &Item,
    score: f32,
    at: &Row,
    (lang, accent): (Lang, paint::Rgb),
) {
    let Item::Stat(s) = item else {
        return;
    };
    let (w, k, cy) = (at.w, at.k, at.cy());
    card(c, at, 0.0, pal().card, accent);
    let (x, right) = (18.0 * k, w - 14.0 * k);
    let level = profile_level(score);
    let rgb = accent_of_level(level);
    // The top: what and whose; its level and score.
    let ty = cy - 22.0 * k;
    let big = paint::font(17.0 * k, 600);
    let number = points(lang, score).replace('-', "\u{2212}");
    c.text_right(right, small_top(ty, big), &number, big, pal().white);
    let end = right - c.width(&number, big) - 12.0 * k;
    c.text_right(end, small_top(ty, big), &s.value, big, rgb);
    let name_f = paint::font(16.0 * k, 400);
    let room = end - c.width(&s.value, big) - 16.0 * k - x;
    let label = c.fitted(&format!("{} · {}", s.label, s.who), name_f, room);
    c.text(x, small_top(ty, name_f), &label, name_f, pal().white);
    // The bar.
    let (bx0, bx1) = (x, right);
    let (by, bh) = (cy + 1.0 * k, 8.0 * k);
    let span = BEST - LEVELS_OF_PROFILE[0].0;
    let at_x = |v: f32| bx0 + (bx1 - bx0) * (v - LEVELS_OF_PROFILE[0].0) / span;
    for (i, l) in LEVELS_OF_PROFILE.iter().enumerate() {
        let to = LEVELS_OF_PROFILE.get(i + 1).map_or(BEST, |n| n.0);
        let (x0, x1) = (at_x(l.0), at_x(to));
        let gap = if i + 1 < LEVELS_OF_PROFILE.len() {
            2.0 * k
        } else {
            0.0
        };
        let own = gui::word(paint::rgb(l.1));
        let fill = if i == level { own } else { unreached(own) };
        c.rounded(x0, by - bh / 2.0, x1 - gap, by + bh / 2.0, 2.0 * k, fill);
    }
    let mx = at_x(score.clamp(LEVELS_OF_PROFILE[0].0, BEST));
    c.disc(mx, by, 7.0 * k, pal().page);
    let dot = if gui::worn() { pal().white } else { [0xff; 3] };
    c.disc(mx, by, 5.0 * k, dot);
    // How far the next level is.
    if let Some(next) = LEVELS_OF_PROFILE.get(level + 1) {
        let who = usize::from(s.who == "Lucia");
        let f = paint::font(13.5 * k, 400);
        let text = format!(
            "{} ({}): {}",
            checklist::word(lang, "@p_next"),
            profile_word(lang, level + 1, who),
            points(lang, next.0 - score)
        );
        let text = c.fitted(&text, f, right - x);
        c.text(x, small_top(cy + 22.0 * k, f), &text, f, pal().muted);
    }
}

/// A level of the profile's colour.
fn accent_of_level(level: usize) -> paint::Rgb {
    gui::word(paint::rgb(LEVELS_OF_PROFILE[level.min(3)].1))
}

/// What is not reached yet of a level's colour: nearer to the empty bar's.
fn unreached(rgb: paint::Rgb) -> paint::Rgb {
    paint::mix(empty(), rgb, 0.28)
}

/// An empty bar's colour.
fn empty() -> paint::Rgb {
    if gui::worn() {
        pal().track
    } else {
        paint::rgb(0x2A2A36)
    }
}

/// A fitness level: its sign in a dark disc ringed by four quarters, its
/// name and whose, "2/4" and four flat steps in its colour, and four thin
/// ones along its foot.
fn level_row(c: &mut paint::Canvas, s: &Shown, at: &Row, accent: paint::Rgb) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let Some(((rgb, sign), level)) = skill(s.key).zip(s.level) else {
        return;
    };
    card(c, at, 0.0, pal().card, accent);
    // (The sign is on a dark disc in every theme.)
    let (on_disc, rgb) = (rgb, gui::word(rgb));
    let lit = |i: u32| {
        if i < u32::from(level) {
            rgb
        } else {
            unreached(rgb)
        }
    };
    let right = w - 14.0 * k;
    let my = cy - 3.0 * k;
    // The disc, its sign and the quarters round it.
    let (ix, r) = (34.0 * k, 13.0 * k);
    c.disc(ix, my, r, paint::rgb(0x3B3B3F));
    sign_at(c, sign, (ix, my), 0.95 * k, on_disc);
    for i in 0..LEVELS {
        quarter(c, (ix, my), 17.0 * k, 3.0 * k, i, lit(i));
    }
    // The steps, right; the count before them.
    let (seg, sh) = (26.0 * k, 8.0 * k);
    let x0 = right - 4.0 * seg;
    for i in 0..LEVELS {
        let x = x0 + i as f32 * seg;
        c.rect(x, my - sh / 2.0, x + seg, my + sh / 2.0, lit(i));
    }
    for i in 1..LEVELS {
        let x = x0 + i as f32 * seg;
        let dark = if gui::worn() {
            pal().card
        } else {
            paint::rgb(0x21212D)
        };
        c.rect(
            x - 0.75 * k,
            my - sh / 2.0,
            x + 0.75 * k,
            my + sh / 2.0,
            dark,
        );
    }
    let big = paint::font(17.0 * k, 600);
    let count_right = x0 - 12.0 * k;
    c.text_right(count_right, small_top(my, big), &s.value, big, rgb);
    // Its name and whose.
    let x = 64.0 * k;
    let room = count_right - c.width(&s.value, big) - 12.0 * k - x;
    let f = paint::font(16.0 * k, 400);
    let label = c.fitted(s.label, f, room);
    c.text(x, small_top(my - 9.0 * k, f), &label, f, pal().white);
    let small = paint::font(13.5 * k, 400);
    let who = c.fitted(&s.who, small, room);
    c.text(x, small_top(my + 11.0 * k, small), &who, small, pal().muted);
    // Along its foot.
    let (fy, gap) = (at.y + at.ch - 8.0 * k, 5.0 * k);
    let sw = (right - x - 3.0 * gap) / LEVELS as f32;
    for i in 0..LEVELS {
        let sx = x + i as f32 * (sw + gap);
        c.rect(sx, fy, sx + sw, fy + 3.0 * k, lit(i));
    }
}

/// The `i`th quarter (from the top, clockwise) of a ring, cut short at
/// both ends so that the four stand apart.
fn quarter(c: &mut paint::Canvas, (cx, cy): (f32, f32), r: f32, t: f32, i: u32, rgb: paint::Rgb) {
    use std::f32::consts::{FRAC_PI_2, TAU};
    let gap = 14f32.to_radians();
    let from = i as f32 * FRAC_PI_2 + gap / 2.0;
    let to = from + FRAC_PI_2 - gap;
    c.shape(
        (cx - r - t, cy - r - t, cx + r + t, cy + r + t),
        rgb,
        |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            let a = dx.atan2(-dy).rem_euclid(TAU);
            let ring = ((dx * dx + dy * dy).sqrt() - r).abs() - t / 2.0;
            // Past the ends: how far beyond them, along the ring.
            let past = (from - a).max(a - to).max(0.0) * r;
            ring.max(past)
        },
    );
}

/// A level's sign, drawn in a box 20 wide at `s` round `(cx, cy)`.
fn sign_at(c: &mut paint::Canvas, sign: Sign, (cx, cy): (f32, f32), s: f32, rgb: paint::Rgb) {
    let p = |x: f32, y: f32| (cx + x * s, cy + y * s);
    match sign {
        Sign::Heart => {
            c.disc(cx - 3.6 * s, cy - 2.6 * s, 4.4 * s, rgb);
            c.disc(cx + 3.6 * s, cy - 2.6 * s, 4.4 * s, rgb);
            c.polygon(&[p(-7.9, -1.0), p(7.9, -1.0), p(0.0, 7.5)], rgb);
        }
        Sign::Bolt => c.polygon(
            &[
                p(1.8, -8.5),
                p(-5.5, 1.2),
                p(-0.6, 1.2),
                p(-2.0, 8.5),
                p(5.5, -1.6),
                p(0.6, -1.6),
            ],
            rgb,
        ),
        Sign::Eye => {
            // An almond: where two discs meet, its rim only.
            let (r, off) = (9.4 * s, 4.7 * s);
            let t = 1.8 * s;
            c.shape(
                (cx - 9.5 * s, cy - 6.0 * s, cx + 9.5 * s, cy + 6.0 * s),
                rgb,
                |x, y| {
                    let up = ((x - cx).powi(2) + (y - cy + off).powi(2)).sqrt() - r;
                    let down = ((x - cx).powi(2) + (y - cy - off).powi(2)).sqrt() - r;
                    up.max(down).abs() - t / 2.0
                },
            );
            c.disc(cx, cy, 2.7 * s, rgb);
        }
        Sign::Scale => {
            let t = 1.6 * s;
            c.line(p(0.0, -7.5), p(0.0, 7.0), t, rgb);
            c.line(p(-4.5, 7.0), p(4.5, 7.0), t, rgb);
            c.line(p(-6.5, -5.0), p(6.5, -5.0), t, rgb);
            for side in [-1.0, 1.0] {
                c.line(p(6.5 * side, -5.0), p(9.0 * side, 1.0), t, rgb);
                c.line(p(6.5 * side, -5.0), p(4.0 * side, 1.0), t, rgb);
                c.line(p(9.0 * side, 1.0), p(4.0 * side, 1.0), t, rgb);
            }
            c.disc(cx, cy - 7.5 * s, 1.4 * s, rgb);
        }
    }
}

/// Made-up statistics of a save (for pictures: nobody's own).
#[cfg(test)]
pub(crate) fn sample_for_tests() -> HashMap<Single, u32> {
    const HOUR: u32 = 3_600_000;
    let km = |v: f32| (v * 1000.0).to_bits();
    // The whole save's; Jason's; Lucia's (0: only the save's).
    let told: [(&str, u32, u32, u32); 26] = [
        ("time", 62 * HOUR + 1_440_000, 0, 0),
        ("complete", 47.5f32.to_bits(), 0, 0),
        ("strength", 0, 3, 2),
        ("cardio", 0, 2, 4),
        ("focus", 0, 3, 3),
        ("weight", 0, 2, 2),
        ("levelups", 0, 6, 7),
        ("calm", 214, 0, 0),
        ("rough", 96, 0, 0),
        ("together", 9 * HOUR + 2_100_000, 0, 0),
        ("hands", 5 * HOUR / 6, 0, 0),
        ("walked", km(88.4), km(47.3), km(41.1)),
        ("ran", km(143.6), km(71.4), km(72.2)),
        ("swam", km(12.7), km(4.6), km(8.1)),
        ("dived", km(5.3), km(1.8), km(3.5)),
        ("drove", km(1286.0), km(704.5), km(581.5)),
        ("sailed", km(97.2), km(58.9), km(38.3)),
        ("flew", km(164.8), km(60.2), km(104.6)),
        ("parachuted", km(6.4), km(2.3), km(4.1)),
        ("cars", 318, 171, 147),
        ("bikes", 64, 23, 41),
        ("boats", 27, 16, 11),
        ("helis", 14, 5, 9),
        ("planes", 8, 3, 5),
        ("carjacks", 143, 82, 61),
        ("hotwired", 52, 31, 21),
    ];
    let mut out = HashMap::new();
    for s in groups().iter().flat_map(|g| &g.stats) {
        let (all, j, l) =
            (told.iter().find(|t| t.0 == s.key)).map_or((1, 0, 0), |t| (t.1, t.2, t.3));
        let mut put = |whose: u32, v: u32| {
            if v > 0 {
                out.insert((s.name, s.of, whose), v);
            }
        };
        put(s.whose.unwrap_or(THE_SAVE), all);
        if s.whose.is_none() {
            put(JASON, j);
            put(LUCIA, l);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_score_is_written_with_its_half() {
        let of = |v| points(Lang::Pl, v);
        assert_eq!([of(-65.0), of(-60.5), of(19.5)], ["-65", "-60,5", "19,5"]);
        assert_eq!([of(0.0), of(-0.5), of(10.0)], ["0", "-0,5", "10"]);
        assert_eq!(points(Lang::En, -60.5), "-60.5");
    }

    #[test]
    fn what_each_of_the_two_has_is_added() {
        assert_eq!(added(Kind::Count, 4, 2), Some(6));
        let km = added(Kind::Distance, 1500f32.to_bits(), 500f32.to_bits());
        assert_eq!(km.map(f32::from_bits), Some(2000.0));
        assert_eq!(added(Kind::Percent, 1, 2), None);
        assert_eq!(added(Kind::Metres, 1, 2), None);
    }

    #[test]
    fn every_statistic_is_read_and_named() {
        let all = groups();
        assert!(all.len() >= 6, "{} groups", all.len());
        let mut keys = std::collections::HashSet::new();
        for g in all {
            assert!(!g.stats.is_empty(), "{} is empty", g.key);
            assert!(
                !named(Lang::En, &format!("g.{}", g.key)).0.is_empty(),
                "g.{}",
                g.key
            );
            assert!(
                !named(Lang::Pl, &format!("g.{}", g.key)).0.is_empty(),
                "g.{} pl",
                g.key
            );
            for s in &g.stats {
                assert!(keys.insert(s.key), "{} twice", s.key);
                assert!(!named(Lang::En, s.key).0.is_empty(), "{}", s.key);
                assert!(!named(Lang::Pl, s.key).0.is_empty(), "{} pl", s.key);
            }
        }
        let lines: usize = include_str!("checklist/stats.txt")
            .lines()
            .filter(|l| l.contains('|') && !l.starts_with('#'))
            .count();
        assert_eq!(lines, keys.len(), "a line of stats.txt was not read");
    }

    #[test]
    fn values_are_told_as_people_write_them() {
        assert_eq!(told(Lang::En, Kind::Money, 1_234_567), "$1,234,567");
        assert_eq!(
            told(Lang::Pl, Kind::Distance, 12_345.0f32.to_bits()),
            "12,3 km"
        );
        assert_eq!(told(Lang::En, Kind::Millis, 3_723_000), "1 h 02 min");
        assert_eq!(told(Lang::De, Kind::Percent, 57.25f32.to_bits()), "57,3%");
        assert_eq!(told(Lang::En, Kind::Seconds, 75), "1 min 15 s");
    }
}
