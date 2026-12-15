//! The checklist's page: how far it is and its parts with their lines in the
//! left column, and what is in the line chosen in the right one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::checklist::{self, Goal, Had, Reading};
use super::{
    BAR_GAP, Board, BoardData, Column, GAP, GEAR_FOCUS, Item, PAD, PLATINUM, Place, Press,
    accent_of, arc, chevron, inner_place, layout, magnifier, map, map_page, paint, pal, press,
    progress_bar, scroll_bar, small_top, words,
};

/// Where the columns' lists start on the page, under a card of each column's
/// own, at 1080 rows.
pub(crate) const TOP: f32 = 304.0;
const CARD: std::ops::Range<f32> = 196.0..294.0;
/// The boxes in a row for things without a name, and how far apart the rows
/// are.
pub(crate) const DOTS: u32 = 24;
pub(crate) const DOT: f32 = 29.0;

pub(crate) type Span = (f32, f32);

/// The columns, left to right, of a page `bw` wide.
pub(crate) fn spans(bw: f32) -> (Span, Span) {
    let room = bw - 2.0 * PAD;
    let left = (room * 0.36).clamp(200.0, 420.0);
    ((PAD, PAD + left), (PAD + left + 24.0, bw - PAD))
}

/// Where the arrows of the chosen number are, across the page.
static STEP_SPOTS: Mutex<(Span, Span)> = Mutex::new(((0.0, 0.0), (0.0, 0.0)));
/// The mouse is over the right column.
static OVER_RIGHT: AtomicBool = AtomicBool::new(false);

/// Paints both columns on the page.
pub(crate) fn paint(c: &mut paint::Canvas, d: &BoardData, size: Span, k: f32) -> Option<()> {
    let chosen = Column {
        items: d.items.clone(),
        selected: d.selected,
        scroll: d.scroll,
    };
    let (left, right) = if d.deep {
        (&d.other, &chosen)
    } else {
        (&chosen, &d.other)
    };
    let bw = c.w as f32 / k;
    let (a, b) = spans(bw);
    if let Some(goal) = &d.line {
        title(c, d, goal, b, k);
    }
    let lit = !d.on_gear && !d.on_map;
    let mapped = inner_place(d.line.as_ref().map_or("", |l| l.line.key)) == Place::Left;
    if mapped && d.deep {
        // Beside its map there is one list, not two: what is in the line
        // takes the place of the lines.
        back(c, d, a, k);
        return list(c, d, right, (Place::Left, a), size, lit, k);
    }
    summary(c, d, a, k);
    list(c, d, left, (Place::Left, a), size, lit && !d.deep, k)?;
    if mapped {
        return Some(());
    }
    list(c, d, right, (Place::Right, b), size, lit && d.deep, k)
}

/// The left column's card over what is in a line: the way back to them all.
fn back(c: &mut paint::Canvas, d: &BoardData, (x0, x1): Span, k: f32) {
    let (top, bottom) = (CARD.start * k, CARD.end * k);
    c.rounded(x0 * k, top, x1 * k, bottom, 9.0 * k, pal().card);
    let lang = d.config.lang;
    let cy = (top + bottom) / 2.0;
    let (x, r) = ((x0 + 28.0) * k, 9.0 * k);
    let t = 3.4 * k;
    c.line((x + r * 0.5, cy - r), (x - r * 0.5, cy), t, pal().white);
    c.line((x - r * 0.5, cy), (x + r * 0.5, cy + r), t, pal().white);
    let x = (x0 + 54.0) * k;
    let room = x1 * k - 14.0 * k - x;
    let (word, about) = checklist::text(lang, "@all_lines");
    let f = paint::font(19.0 * k, 600);
    let word = c.fitted(word, f, room);
    c.text(x, small_top(cy - 13.0 * k, f), &word, f, pal().white);
    let small = paint::font(14.0 * k, 400);
    let about = c.fitted(about, small, room);
    let y = small_top(cy + 14.0 * k, small);
    c.text(x, y, &about, small, pal().muted);
}

/// The map's list, at the left of the page.
pub(crate) fn paint_layers(c: &mut paint::Canvas, d: &BoardData, size: Span, k: f32) -> Option<()> {
    let column = Column {
        items: d.items.clone(),
        selected: d.selected,
        scroll: d.scroll,
    };
    let (a, _) = spans(c.w as f32 / k);
    let lit = !d.on_gear && !d.on_map;
    list(c, d, &column, (Place::Layers, a), size, lit, k)
}

/// A column's rows and its scroll bar; with `lit` the one chosen is ringed.
fn list(
    c: &mut paint::Canvas,
    d: &BoardData,
    column: &Column,
    (place, span): (Place, Span),
    size: Span,
    lit: bool,
    k: f32,
) -> Option<()> {
    let l = layout(&column.items, size, place);
    let (w, h) = (((span.1 - span.0) * k).round(), (l.view * k).round());
    let mut list = paint::Canvas::new(w as u32, h as u32)?;
    list.fill(pal().page);
    let scroll = column.scroll.clamp(0.0, l.max_scroll());
    for (i, item) in column.items.iter().enumerate() {
        let y = (l.ys[i] - scroll) * k;
        let ch = (item.height() - GAP) * k;
        if y + ch < 0.0 || y > h {
            continue;
        }
        let at = Row {
            y,
            w,
            ch,
            k,
            x0: span.0,
            chosen: lit && i == column.selected,
            shown: matches!((item, &d.line), (Item::Goal(g), Some(l)) if g.line.key == l.line.key),
        };
        row(&mut list, item, &at, d);
    }
    let (x, top) = ((span.0 * k).round(), (l.top * k).round());
    c.paste(x, top, &mut list);
    scroll_bar(c, &l, span.1 + BAR_GAP, scroll, k);
    Some(())
}

/// The left column's card: the game's 100% as a ring, and how many single
/// things are done.
fn summary(c: &mut paint::Canvas, d: &BoardData, (x0, x1): Span, k: f32) {
    let Some(whole) = d.whole else {
        return;
    };
    let (top, bottom) = (CARD.start * k, CARD.end * k);
    c.rounded(x0 * k, top, x1 * k, bottom, 9.0 * k, pal().card);
    let (r, t) = (34.0 * k, 8.0 * k);
    let (cx, cy) = ((x0 + 52.0) * k, (top + bottom) / 2.0);
    c.ring(cx, cy, r, t, pal().track);
    let rgb = accent_of(&d.config);
    arc(c, (cx, cy), r, t, whole.percent / 100.0, rgb);
    let text = format!("{}%", whole.percent as u32);
    let f = paint::font(18.0 * k, 600);
    let tw = c.width(&text, f);
    c.text(cx - tw / 2.0, small_top(cy, f), &text, f, pal().white);
    let lang = d.config.lang;
    let x = (x0 + 106.0) * k;
    let room = x1 * k - 14.0 * k - x;
    let small = paint::font(15.0 * k, 400);
    let word = c.fitted(checklist::word(lang, "@done"), small, room);
    c.text(
        x,
        small_top(cy - 17.0 * k, small),
        &word,
        small,
        pal().muted,
    );
    let big = paint::font(23.0 * k, 600);
    let text = c.fitted(&checklist::of(lang, whole.things), big, room);
    c.text(x, small_top(cy + 10.0 * k, big), &text, big, pal().white);
}

/// What can be missed is marked in.
const RED: paint::Rgb = [0xe0, 0x3c, 0x3c];
/// The same for words, light enough to be read.
const RED_WORD: paint::Rgb = [0xff, 0x7d, 0x78];
/// A place robbed that the game does not have as completed (100%) yet.
pub(crate) const ROBBED: paint::Rgb = [0xf2, 0xc2, 0x3c];

/// A red "!" `size` across, from `x`, its middle at `cy`.
fn alarm(c: &mut paint::Canvas, (x, cy): Span, size: f32) {
    c.rounded(
        x,
        cy - size / 2.0,
        x + size,
        cy + size / 2.0,
        size / 2.0,
        RED,
    );
    // (Drawn, not written: a letter does not stand in the very middle.)
    let (mid, t, tall) = (x + size / 2.0, size * 0.14, size * 0.54);
    let (top, end) = (cy - tall / 2.0, cy + tall / 2.0);
    let r = t / 2.0;
    let stem = top + tall * 0.64;
    c.rounded(mid - r, top, mid + r, stem, r, [0xff; 3]);
    c.rounded(mid - r, end - t, mid + r, end, r, [0xff; 3]);
}

/// The right column's card: the line chosen on the left, or what the step
/// chosen in it is about.
fn title(c: &mut paint::Canvas, d: &BoardData, goal: &Goal, (x0, x1): Span, k: f32) {
    let (top, bottom) = (CARD.start * k, CARD.end * k);
    let (x, right) = ((x0 + 18.0) * k, (x1 - 18.0) * k);
    c.rounded(x0 * k, top, x1 * k, bottom, 9.0 * k, pal().card);
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let f = paint::font(24.0 * k, 600);
    let detail = paint::font(16.0 * k, 400);
    let count = goal.count(lang);
    let rgb = if goal.all_done() {
        PLATINUM
    } else {
        pal().white
    };
    c.text_right(right, small_top(top + 24.0 * k, f), &count, f, rgb);
    let room = right - c.width(&count, f) - 24.0 * k - x;
    let (part, part_rgb) = if goal.done() {
        (goal.part(), PLATINUM)
    } else {
        (goal.need_part(), accent)
    };
    let step = match d.items.get(d.selected) {
        Some(Item::Step(s)) if d.deep && !s.veiled => Some(s),
        _ => None,
    };
    let told = step.map(|s| (s, s.step.about(lang)));
    if let Some((s, (about, until))) = told.filter(|(_, (about, _))| !about.is_empty()) {
        let mut x0 = x;
        let until = if s.had.done() { "" } else { until };
        if !until.is_empty() {
            alarm(c, (x, top + 25.5 * k), 22.0 * k);
            x0 += 32.0 * k;
        }
        let name = c.fitted(s.step.name(lang), f, room - (x0 - x));
        c.text(x0, small_top(top + 22.0 * k, f), &name, f, pal().white);
        // (When it has to be done is said first.)
        let first = if until.is_empty() {
            0.0
        } else {
            let bold = paint::font(16.0 * k, 600);
            let until = c.fitted(until, bold, right - x);
            let y = small_top(top + 47.0 * k, bold);
            c.text(x, y, &until, bold, RED_WORD);
            19.0 * k
        };
        let most = if until.is_empty() { 2 } else { 1 };
        let lines = map_page::wrapped(c, about, detail, right - x, most);
        // One line alone stands in the middle of the room for two.
        let mut cy = top + 47.0 * k + first;
        if lines.len() == 1 && until.is_empty() {
            cy += 6.0 * k;
        }
        for l in &lines {
            c.text(x, small_top(cy, detail), l.trim_end(), detail, pal().muted);
            cy += 19.0 * k;
        }
        progress_bar(c, (x, right), top + 84.0 * k, k, part, part_rgb);
        return;
    }
    let (name, about) = checklist::text(lang, goal.line.key);
    let name = c.fitted(name, f, room);
    c.text(x, small_top(top + 24.0 * k, f), &name, f, pal().white);
    // What there is in all, beside the sentence.
    let mut room = right - x;
    if let Some(t) = goal.beyond(lang) {
        c.text_right(
            right,
            small_top(top + 52.0 * k, detail),
            &t,
            detail,
            if goal.all_done() {
                PLATINUM
            } else {
                pal().muted
            },
        );
        room -= c.width(&t, detail) + 20.0 * k;
    }
    let about = c.fitted(about, detail, room);
    c.text(
        x,
        small_top(top + 52.0 * k, detail),
        &about,
        detail,
        pal().muted,
    );
    progress_bar(c, (x, right), top + 77.0 * k, k, part, part_rgb);
}

/// Where a row is painted.
pub(crate) struct Row {
    pub(crate) y: f32,
    pub(crate) w: f32,
    pub(crate) ch: f32,
    pub(crate) k: f32,
    /// The column's left edge on the page, at 1080 rows.
    x0: f32,
    pub(crate) chosen: bool,
    /// The line whose steps the right column shows.
    shown: bool,
}

impl Row {
    pub(crate) fn cy(&self) -> f32 {
        self.y + self.ch / 2.0
    }
}

/// A row's card from `x`, ringed when it is the one chosen.
pub(crate) fn card(c: &mut paint::Canvas, at: &Row, x: f32, bg: paint::Rgb, accent: paint::Rgb) {
    let (y, w, ch, k) = (at.y, at.w, at.ch, at.k);
    if at.chosen {
        let t = 2.5 * k;
        c.rounded(x, y, w, y + ch, 8.0 * k, accent);
        let bg = paint::mix(bg, pal().white, 0.07);
        c.rounded(x + t, y + t, w - t, y + ch - t, 6.0 * k, bg);
    } else {
        c.rounded(x, y, w, y + ch, 8.0 * k, bg);
    }
}

/// A box to tick, `size` across, its middle at `cy`.
pub(crate) fn tick_box(
    c: &mut paint::Canvas,
    (x, cy): Span,
    size: f32,
    k: f32,
    done: bool,
    accent: paint::Rgb,
) {
    let (y, r) = (cy - size / 2.0, size * 0.24);
    if !done {
        let t = 2.0 * k;
        let line = paint::mix(pal().track, pal().white, 0.3);
        c.rounded(x, y, x + size, y + size, r, line);
        c.rounded(
            x + t,
            y + t,
            x + size - t,
            y + size - t,
            (r - t).max(1.0),
            pal().page,
        );
        return;
    }
    c.rounded(x, y, x + size, y + size, r, accent);
    let cx = x + size / 2.0;
    let (s, t) = (size * 0.18, size * 0.12);
    let rgb = [0x10, 0x10, 0x12];
    c.line((cx - 1.4 * s, cy), (cx - 0.4 * s, cy + s), t, rgb);
    c.line((cx - 0.4 * s, cy + s), (cx + 1.5 * s, cy - s), t, rgb);
}

/// The box of a step as far as it is: ticked, robbed (yellow, a dash in it:
/// not all of it yet) or empty.
pub(crate) fn had_box(
    c: &mut paint::Canvas,
    at: Span,
    size: f32,
    k: f32,
    had: Had,
    accent: paint::Rgb,
) {
    if had != Had::Tried {
        tick_box(c, at, size, k, had.done(), accent);
        return;
    }
    let (x, cy) = at;
    let (y, r) = (cy - size / 2.0, size * 0.24);
    c.rounded(x, y, x + size, y + size, r, ROBBED);
    let (s, t) = (size * 0.26, size * 0.13);
    let cx = x + size / 2.0;
    c.line((cx - s, cy), (cx + s, cy), t, [0x10, 0x10, 0x12]);
}

/// A small word in a pill, right to left from `right`; where it starts.
pub(crate) fn pill(
    c: &mut paint::Canvas,
    right: f32,
    cy: f32,
    k: f32,
    text: &str,
    (back, front): (paint::Rgb, paint::Rgb),
) -> f32 {
    let f = paint::font(13.0 * k, 600);
    let x = right - c.width(text, f) - 16.0 * k;
    c.rounded(x, cy - 11.0 * k, right, cy + 11.0 * k, 11.0 * k, back);
    c.text(x + 8.0 * k, small_top(cy, f), text, f, front);
    x
}

/// `text` with other letters, as long: what is blurred can not be read
/// however one looks at it.
fn scrambled(text: &str) -> String {
    const LETTERS: &[u8] = b"aeonrsutlcmd";
    text.chars()
        .enumerate()
        .map(|(i, c)| match c {
            ' ' => ' ',
            c => {
                let l = LETTERS[(i * 7 + c as usize * 5) % LETTERS.len()] as char;
                if c.is_uppercase() {
                    l.to_ascii_uppercase()
                } else {
                    l
                }
            }
        })
        .collect()
}

/// One row of either column on `c`.
fn row(c: &mut paint::Canvas, item: &Item, at: &Row, d: &BoardData) {
    let (y, w, k, cy) = (at.y, at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let name_f = paint::font(17.0 * k, 600);
    let small_f = paint::font(14.5 * k, 400);
    let right = w - 14.0 * k;
    match item {
        Item::Reading(reading) => {
            card(c, at, 0.0, pal().card, accent);
            let rgb = match reading {
                Reading::Done | Reading::Kept => accent,
                _ => pal().muted,
            };
            // An arrow down into a tray: what is fetched.
            let (cx, a, t) = (26.0 * k, 9.0 * k, 3.0 * k);
            c.line((cx, cy - a * 1.2), (cx, cy + a * 0.4), t, rgb);
            c.line((cx - a * 0.7, cy - a * 0.3), (cx, cy + a * 0.4), t, rgb);
            c.line((cx + a * 0.7, cy - a * 0.3), (cx, cy + a * 0.4), t, rgb);
            c.line((cx - a, cy + a * 1.1), (cx + a, cy + a * 1.1), t, rgb);
            let (name, about) = checklist::text(
                lang,
                match reading {
                    Reading::Never => "@read",
                    Reading::Busy => "@reading",
                    Reading::Done => "@read_ok",
                    Reading::Kept => "@read_kept",
                    Reading::Failed => "@read_fail",
                },
            );
            let x = 50.0 * k;
            let f = paint::font(15.5 * k, 600);
            let name = c.fitted(name, f, right - x);
            c.text(x, small_top(cy - 11.0 * k, f), &name, f, pal().white);
            let f = paint::font(13.5 * k, 400);
            let about = c.fitted(about, f, right - x);
            c.text(x, small_top(cy + 11.0 * k, f), &about, f, pal().muted);
        }
        Item::Unfold(more) => {
            if at.chosen {
                card(c, at, 0.0, pal().page, accent);
            }
            let f = paint::font(14.0 * k, 600);
            let key = if *more {
                "@expand_all"
            } else {
                "@collapse_all"
            };
            let word = checklist::word(lang, key);
            c.text_right(right, small_top(cy, f), word, f, accent);
            let room = right - c.width(word, f) - 16.0 * k;
            let title = checklist::word(lang, "@sections").to_uppercase();
            let title = c.fitted(&title, f, room - 10.0 * k);
            c.text(10.0 * k, small_top(cy, f), &title, f, pal().muted);
        }
        Item::Part {
            part,
            done,
            n,
            far,
            open,
        } => {
            card(c, at, 0.0, pal().card, accent);
            let up = cy - 8.0 * k;
            chevron(c, (22.0 * k, up), 7.0 * k, *open, pal().white);
            let count = format!("{done} / {n}");
            c.text_right(right, small_top(up, small_f), &count, small_f, pal().muted);
            let x = 42.0 * k;
            let room = right - c.width(&count, small_f) - 14.0 * k - x;
            let name = c.fitted(part.text(lang).0, name_f, room);
            c.text(x, small_top(up, name_f), &name, name_f, pal().white);
            progress_bar(c, (x, right), cy + 14.0 * k, k, *far, accent);
        }
        Item::Goal(goal) => {
            let x = 14.0 * k;
            // The one whose steps show stays lit while they are gone into.
            let bg = if at.shown {
                paint::mix(pal().card, accent, 0.22)
            } else {
                pal().page
            };
            if at.shown || at.chosen {
                card(c, at, x, bg, accent);
            }
            tick_box(c, (x + 12.0 * k, cy), 18.0 * k, k, goal.done(), accent);
            let count = goal.count(lang);
            let rgb = if goal.all_done() {
                PLATINUM
            } else {
                pal().muted
            };
            // What has its own list says so.
            let mut end = right;
            if map::has(goal.line.key) {
                let (x, r) = (right - 3.0 * k, 4.5 * k);
                let rgb = if at.shown { accent } else { pal().subtle };
                c.line((x - r * 0.5, cy - r), (x + r * 0.5, cy), 2.0 * k, rgb);
                c.line((x + r * 0.5, cy), (x - r * 0.5, cy + r), 2.0 * k, rgb);
                end -= 16.0 * k;
            }
            c.text_right(end, small_top(cy, small_f), &count, small_f, rgb);
            let x = x + 42.0 * k;
            let f = paint::font(16.0 * k, 400);
            let room = end - c.width(&count, small_f) - 12.0 * k - x;
            let name = c.fitted(checklist::word(lang, goal.line.key), f, room);
            let rgb = if at.shown || at.chosen || goal.done() {
                pal().white
            } else {
                pal().name_locked
            };
            c.text(x, small_top(cy, f), &name, f, rgb);
        }
        Item::Count(goal) => {
            card(c, at, 0.0, pal().card, accent);
            let x = 18.0 * k;
            c.text(
                x,
                small_top(cy, name_f),
                checklist::word(lang, "@have"),
                name_f,
                pal().white,
            );
            // The number between its arrows.
            let f = paint::font(24.0 * k, 600);
            let arrow_f = paint::font(32.0 * k, 600);
            let count = goal.count(lang);
            let count_w = c.width(&count, f);
            let (arrow, gap) = (c.width("›", arrow_f), 16.0 * k);
            let lit = |what: Press| {
                if at.chosen && d.pressed == Some(what) {
                    accent
                } else {
                    pal().muted
                }
            };
            let top = small_top(cy, arrow_f) - 2.0 * k;
            let r = w - 18.0 * k;
            c.text_right(r, top, "›", arrow_f, lit(Press::Right));
            let number = r - arrow - gap;
            c.text_right(number, small_top(cy, f), &count, f, pal().white);
            let less = number - count_w - gap;
            c.text_right(less, top, "‹", arrow_f, lit(Press::Left));
            let spot = |x: f32| {
                let x = x / k + at.x0;
                (x - 14.0, x + arrow / k + 14.0)
            };
            *STEP_SPOTS.lock().unwrap_or_else(PoisonError::into_inner) =
                (spot(less - arrow), spot(r - arrow));
            if goal.by_hand() {
                let t = checklist::word(lang, "@by_you");
                let x = less - arrow - 20.0 * k;
                c.text_right(x, small_top(cy, small_f), t, small_f, accent);
            }
        }
        Item::Map(of) => map_page::row(c, of, at, d),
        Item::Dots { have, need, all } => {
            // As many as it is of, so many to a row.
            let step = w / DOTS as f32;
            let size = (20.0 * k).min(step - 4.0 * k);
            let faint = paint::mix(pal().page, pal().track, 0.7);
            for i in 0..*all {
                let x = (i % DOTS) as f32 * step + (step - size) / 2.0;
                let mid = y + ((i / DOTS) as f32 + 0.5) * DOT * k + GAP * k;
                if mid < -size || mid > c.h as f32 + size {
                    continue;
                }
                if i < *have {
                    let rgb = if i < *need { accent } else { PLATINUM };
                    tick_box(c, (x, mid), size, k, true, rgb);
                } else if i < *need {
                    tick_box(c, (x, mid), size, k, false, accent);
                } else {
                    // Past what the game asks for.
                    let (r, y) = (size * 0.24, mid - size / 2.0);
                    c.rounded(x, y, x + size, y + size, r, faint);
                }
            }
        }
        Item::Head(head) => {
            let folds = head.open.is_some();
            let bg = if folds { pal().card } else { pal().page };
            card(c, at, 0.0, bg, accent);
            let mut x = 12.0 * k;
            if let Some(open) = head.open {
                chevron(c, (22.0 * k, cy), 7.0 * k, open, pal().white);
                x = 42.0 * k;
            }
            let all = head.done == head.n();
            let count = format!("{} / {}", head.done, head.n());
            let rgb = if all { accent } else { pal().muted };
            c.text_right(right, small_top(cy, small_f), &count, small_f, rgb);
            let room = right - c.width(&count, small_f) - 14.0 * k - x;
            let title = c.fitted(&head.title, name_f, room);
            c.text(x, small_top(cy, name_f), &title, name_f, pal().white);
            if !at.chosen && !folds {
                let line = y + at.ch - 1.0 * k;
                c.rect(x, line, right, line + 1.0 * k, pal().track);
            }
        }
        Item::Every(head) => {
            card(c, at, 0.0, pal().page, accent);
            let done = head.done == head.n();
            tick_box(c, (12.0 * k, cy), 18.0 * k, k, done, accent);
            let word = checklist::word(lang, "@tick_group");
            let x = 46.0 * k;
            let word = c.fitted(word, small_f, right - x);
            c.text(x, small_top(cy, small_f), &word, small_f, pal().muted);
        }
        Item::Step(s) => {
            let done = s.had.done();
            let bg = if done { pal().card_done } else { pal().card };
            card(c, at, 0.0, bg, accent);
            had_box(c, (12.0 * k, cy), 22.0 * k, k, s.had, accent);
            let number = format!("{:02}", s.n);
            let x = 46.0 * k;
            c.text(x, small_top(cy, small_f), &number, small_f, pal().subtle);
            let mut x = x + c.width("000", small_f).max(26.0 * k) + 8.0 * k;
            let alarmed = s.step.missable && !done && !s.veiled;
            if alarmed {
                alarm(c, (x, cy + 1.5 * k), 20.0 * k);
                x += 28.0 * k;
            }
            // What else there is to say, from the right.
            let mut r = w - 12.0 * k;
            if s.next {
                let word = checklist::word(lang, "@next");
                let dark = [0x10, 0x10, 0x12];
                r = pill(c, r, cy, k, word, (accent, dark)) - 8.0 * k;
            }
            if let Some(who) = s.step.who.filter(|_| !s.veiled) {
                let tint = if who == "Lucia" {
                    [0xe8, 0x6a, 0xa8]
                } else {
                    [0x4c, 0xa8, 0xe8]
                };
                let back = paint::mix(pal().card, tint, 0.25);
                let front = paint::mix(tint, pal().white, 0.45);
                r = pill(c, r, cy, k, who, (back, front)) - 8.0 * k;
            }
            let note = if s.had == Had::Tried {
                Some(checklist::tried(s.step.line, true))
            } else if alarmed {
                Some("@missable")
            } else {
                s.step
                    .large
                    .map(|large| if large { "@large" } else { "@small" })
            };
            if let Some(note) = note.filter(|_| !s.veiled) {
                // It gives way to the name.
                let f = paint::font(14.0 * k, 400);
                let t = checklist::word(lang, note);
                let tw = c.width(t, f);
                // (The mark alone says it too, where the name is long.)
                let wide = c.width(s.step.name(lang), paint::font(17.0 * k, 600));
                let least = if alarmed || s.had == Had::Tried {
                    wide
                } else {
                    180.0 * k
                };
                if r - tw - x > least + 12.0 * k {
                    let rgb = if s.had == Had::Tried {
                        ROBBED
                    } else if alarmed {
                        RED_WORD
                    } else {
                        pal().muted
                    };
                    c.text_right(r, small_top(cy, f), t, f, rgb);
                    r -= tw + 12.0 * k;
                }
            }
            let f = paint::font(17.0 * k, if done { 400 } else { 600 });
            if s.veiled {
                let text = c.fitted(&scrambled(s.step.name(lang)), f, r - x);
                c.text(x, small_top(cy, f), &text, f, pal().muted);
                let x1 = x + c.width(&text, f) + 10.0 * k;
                let half = at.ch / 2.0 - 4.0 * k;
                c.blur((x - 10.0 * k, cy - half, x1, cy + half), 4.5 * k);
                return;
            }
            let name = c.fitted(s.step.name(lang), f, r - x);
            let rgb = if done { pal().muted } else { pal().white };
            c.text(x, small_top(cy, f), &name, f, rgb);
        }
        Item::NoMatch => {
            card(c, at, 0.0, pal().card, accent);
            magnifier(c, 30.0 * k, cy, 22.0 * k, pal().subtle);
            let words = words(lang);
            let [open, close] = words.quote;
            let text = format!("{} {open}{}{close}", words.no_match, d.search.trim());
            let x = 56.0 * k;
            let text = c.fitted(&text, small_f, right - x);
            c.text(x, small_top(cy, small_f), &text, small_f, pal().muted);
        }
        _ => {}
    }
}

/// The mouse at `(x, y)` on the page moved or clicked: in the left column a
/// click chooses; in the right one it ticks. Whether to show it again.
pub(crate) fn pointer(b: &mut Board, x: f32, y: f32, click: bool) -> bool {
    let l = b.layout();
    let (left, right) = spans(l.bw);
    if map::has(b.line) && (b.deep || x >= right.0) {
        return beside_map(b, &l, (x, y), click);
    }
    let on_right = x >= right.0;
    OVER_RIGHT.store(on_right, Ordering::Relaxed);
    let span = if on_right { right } else { left };
    let inside = (span.0..span.1).contains(&x) && y >= l.top && y < l.top + l.view;
    // Only what is gone into follows the mouse: the lines wait for a click,
    // since the right column shows what is chosen there.
    if !inside || !click && !(b.deep && on_right) {
        return false;
    }
    let crossed = b.deep != on_right;
    if crossed {
        b.cross();
    }
    let l = b.layout();
    let Some(i) = l.hit(&b.items, y - l.top + b.scroll) else {
        if crossed {
            b.cross();
        }
        return false;
    };
    let moved = GEAR_FOCUS.swap(false, Ordering::Relaxed) || crossed || b.selected != i;
    b.selected = i;
    if !click {
        return moved;
    }
    if on_right {
        let (less, more) = *STEP_SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let on = |(x0, x1): Span| matches!(b.items[i], Item::Count(_)) && (x0..x1).contains(&x);
        if on(less) || on(more) {
            let more = on(more);
            if b.count(more) {
                press(b, if more { Press::Right } else { Press::Left });
            }
            return true;
        }
        // Its number is for the arrows: only they change it.
        if matches!(b.items[i], Item::Count(_)) {
            return true;
        }
        b.choose();
        return true;
    }
    // A line is shown, and gone into only by the right column itself (or,
    // where a map is there, by another click).
    if matches!(b.items[i], Item::Goal(_)) {
        b.settle(false);
        if !moved && map::has(b.line) {
            b.go_in();
        }
    } else {
        b.choose();
    }
    true
}

/// The same over the one list beside a map: a click goes to what is there,
/// one on its box ticks it.
fn beside_map(b: &mut Board, l: &super::Layout, (x, y): Span, click: bool) -> bool {
    OVER_RIGHT.store(b.deep, Ordering::Relaxed);
    let (left, _) = spans(l.bw);
    if !click || !b.deep || !(left.0..left.1).contains(&x) {
        return false;
    }
    if CARD.contains(&y) {
        return b.surface();
    }
    if y < l.top || y >= l.top + l.view {
        return false;
    }
    let Some(i) = l.hit(&b.items, y - l.top + b.scroll) else {
        return false;
    };
    GEAR_FOCUS.store(false, Ordering::Relaxed);
    let again = b.selected == i;
    b.selected = i;
    if matches!(b.items[i], Item::Count(_)) {
        let (less, more) = *STEP_SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let more_on = (more.0..more.1).contains(&x);
        if (more_on || (less.0..less.1).contains(&x)) && b.count(more_on) {
            let what = if more_on { Press::Right } else { Press::Left };
            press(b, what);
        }
        return true;
    }
    let boxed = matches!(
        b.items[i],
        Item::Step(_) | Item::Map(map::Row::Place { .. })
    );
    if !boxed || x < left.0 + 44.0 || again {
        b.choose();
    }
    true
}

/// The wheel over either column, `by` down to up.
pub(crate) fn wheel(b: &mut Board, by: f32) {
    let crossed = b.deep != OVER_RIGHT.load(Ordering::Relaxed);
    if crossed {
        b.cross();
    }
    let l = b.layout();
    b.scroll = (b.scroll - by).clamp(0.0, l.max_scroll());
    if crossed {
        b.cross();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scrambled_name_tells_nothing() {
        for (name, _) in [("Coming Home", 0), ("Powrót do domu", 1)] {
            let s = scrambled(name);
            assert_eq!(s.chars().count(), name.chars().count());
            assert_eq!(s.find(' '), name.find(' ').map(|_| s.find(' ').unwrap()));
            let same = s
                .chars()
                .zip(name.chars())
                .filter(|(a, b)| a == b && *a != ' ');
            assert!(same.count() < 4, "{s}");
        }
    }
}
