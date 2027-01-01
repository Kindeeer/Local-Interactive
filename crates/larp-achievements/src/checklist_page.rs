//! The checklist's page: how far it is and its parts with their lines in the
//! left column, and what is in the line chosen in the right one.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::checklist::{self, Goal, Had, Reading};
use super::{
    BAR_GAP, Board, BoardData, Column, Filter, GAP, GEAR_FOCUS, Item, PAD, PLATINUM, Place, Press,
    accent_of, album, arc, chevron, gui, inner_place, layout, magnifier, map, map_page, paint, pal,
    press, progress_bar, scroll_bar, small_top, trip, words,
};

/// Where the columns' lists start on the page, under a card of each column's
/// own, at 1080 rows.
pub(crate) const TOP: f32 = 304.0;
pub(crate) const CARD: std::ops::Range<f32> = 196.0..294.0;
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

/// The left column and the right one, whichever of them is gone into.
pub(crate) fn columns(d: &BoardData) -> (Column, Column) {
    let chosen = Column {
        items: d.items.clone(),
        selected: d.selected,
        scroll: d.scroll,
    };
    if d.deep {
        (d.other.clone(), chosen)
    } else {
        (chosen, d.other.clone())
    }
}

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
pub(crate) fn list(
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
    let at = ((span.0 * k).round(), (l.top * k).round());
    super::pattern::ground(&mut list, at, (c.w as f32, c.h as f32), k);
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
    // (The ring is the game's 100%; the number is all there is to do.)
    let text = c.fitted(&checklist::of(lang, whole.every), big, room);
    c.text(x, small_top(cy + 10.0 * k, big), &text, big, pal().white);
}

/// What can be missed is marked in.
const RED: paint::Rgb = [0xe0, 0x3c, 0x3c];
/// The same for words, light enough to be read.
const RED_WORD: paint::Rgb = [0xff, 0x7d, 0x78];
/// A place robbed that the game does not have as completed (100%) yet.
pub(crate) const ROBBED: paint::Rgb = [0xf2, 0xc2, 0x3c];
/// The tag of a place that comes back once had (`again_pill`): a calm
/// blue, neither the yellow of ticking by hand nor the accent.
pub(crate) const AGAIN: paint::Rgb = [0x8f, 0xc3, 0xe0];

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
        gui::word(PLATINUM)
    } else {
        pal().white
    };
    c.text_right(right, small_top(top + 24.0 * k, f), &count, f, rgb);
    let room = right - c.width(&count, f) - 24.0 * k - x;
    let (part, part_rgb) = if goal.done() {
        (goal.part(), gui::word(PLATINUM))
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
            c.text(x, y, &until, bold, gui::word(RED_WORD));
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
    c.text(x, small_top(top + 22.0 * k, f), &name, f, pal().white);
    // What there is in all, beside the sentence.
    let mut room = right - x;
    if let Some(t) = goal.beyond(lang) {
        c.text_right(
            right,
            small_top(top + 48.0 * k, detail),
            &t,
            detail,
            if goal.all_done() {
                gui::word(PLATINUM)
            } else {
                pal().muted
            },
        );
        room -= c.width(&t, detail) + 20.0 * k;
    }
    let about = c.fitted(about, detail, room);
    c.text(
        x,
        small_top(top + 48.0 * k, detail),
        &about,
        detail,
        pal().muted,
    );
    progress_bar(c, (x, right), top + 71.0 * k, k, part, part_rgb);
    // The milestones on the bar, and how far the next one is.
    let of = if goal.done() {
        goal.line_all()
    } else {
        goal.line_need()
    };
    // (None of a line of money: $10 and $25 on the way to $100,000 are no
    // steps of it.)
    if !goal.counts_things() {
        return;
    }
    milestone_ticks(c, (x, right), top + 71.0 * k, 5.0 * k, k, (goal.have, of));
    if let Some(m) = milestones(of).find(|&m| m > goal.have) {
        let f = paint::font(12.5 * k, 600);
        let t = checklist::word(lang, "@milestone")
            .replacen("{}", &(m - goal.have).to_string(), 1)
            .replacen("{}", &m.to_string(), 1);
        c.text_right(right, small_top(top + 88.0 * k, f), &t, f, gui::word(GOLD));
    }
}

/// The milestones' colour.
const GOLD: paint::Rgb = [0xe6, 0xcb, 0x72];
/// Milestones of a line of so many and more.
const MILESTONES_FROM: u32 = 20;

/// The milestones on the way to `of`: 10, 25, 50, 100, 250 and so on, below
/// it (none for a short line).
pub(crate) fn milestones(of: u32) -> impl Iterator<Item = u32> {
    const ALL: [u32; 10] = [10, 25, 50, 100, 250, 500, 1000, 2500, 5000, 10000];
    ALL.into_iter()
        .filter(move |&m| of >= MILESTONES_FROM && m < of)
}

/// Marks on a bar `t` thick at `y`, from `x0` to `x1`, for the milestones
/// of `of`: golden those passed.
fn milestone_ticks(
    c: &mut paint::Canvas,
    (x0, x1): Span,
    y: f32,
    t: f32,
    k: f32,
    (have, of): (u32, u32),
) {
    for m in milestones(of) {
        let x = x0 + (x1 - x0) * m as f32 / of as f32;
        let rgb = if have >= m {
            gui::word(GOLD)
        } else {
            pal().subtle
        };
        let r = 1.5 * k;
        c.rounded(x - r, y - 3.0 * k, x + r, y + t + 3.0 * k, r, rgb);
    }
}

/// A ring of how far, `r` round at `(cx, cy)`, with `text` in it.
fn ring(
    c: &mut paint::Canvas,
    (cx, cy): Span,
    r: f32,
    k: f32,
    part: f32,
    text: &str,
    d: &BoardData,
) {
    let t = (r * 0.22).max(3.0 * k);
    c.ring(cx, cy, r, t, pal().track);
    arc(c, (cx, cy), r, t, part, accent_of(&d.config));
    if !text.is_empty() {
        let f = paint::font((r * 0.42).max(11.0 * k), 700);
        let tw = c.width(text, f);
        c.text(cx - tw / 2.0, small_top(cy, f), text, f, pal().white);
    }
}

/// A line near its end: a ring of how far, its name, how many it still
/// needs and how far its nearest place is; for the first (and the one
/// chosen) the button that guides there.
fn aim_row(c: &mut paint::Canvas, aim: &checklist::Aim, at: &Row, d: &BoardData) {
    let (y, w, k) = (at.y, at.w, at.k);
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    card(c, at, 0.0, pal().card, accent);
    let right = w - 14.0 * k;
    let g = &aim.goal;
    let of = if g.done() {
        g.line_all()
    } else {
        g.line_need()
    };
    let part = g.have as f32 / of.max(1) as f32;
    let left = checklist::word(lang, "@aim_left").replacen("{}", &aim.left.to_string(), 1);
    let sub = match aim.far {
        Some(m) => format!("{left} · {}", super::guide::far_text(lang, m)),
        None => left,
    };
    // Where its place is, as its words say.
    let sub = match map::spot(aim.place) {
        Some(s) => format!("{sub} · {}", s.word(lang)),
        None => sub,
    };
    let guiding = super::guide::to() == Some(aim.place);
    let key = if guiding {
        "@aim_stop"
    } else if aim.far.is_none() {
        "@aim_none"
    } else {
        "@aim_go"
    };
    let f = paint::font(14.0 * k, 700);
    let word = checklist::word(lang, key);
    // Chosen, the button that presses it shows beside it (where it does
    // something: not while where the player is is unknown).
    let glyph_w = if at.chosen && (guiding || aim.far.is_some()) {
        confirm_width(c, d.device, &d.config, k) + 8.0 * k
    } else {
        0.0
    };
    // (A small one's button: its words, up to a half of the row.)
    let small_bw = (c.width(word, f) + 24.0 * k).min(w * 0.55);
    if aim.first {
        let r = 26.0 * k;
        let (cx, cy) = (14.0 * k + r, y + 40.0 * k);
        ring(c, (cx, cy), r, k, part, &format!("{}/{}", g.have, of), d);
        let x = cx + r + 14.0 * k;
        let name_f = paint::font(19.0 * k, 700);
        let name = c.fitted(checklist::word(lang, g.line.key), name_f, right - x);
        c.text(
            x,
            small_top(cy - 11.0 * k, name_f),
            &name,
            name_f,
            pal().white,
        );
        let sub_f = paint::font(14.0 * k, 600);
        let sub = c.fitted(&sub, sub_f, right - x);
        c.text(x, small_top(cy + 12.0 * k, sub_f), &sub, sub_f, accent);
    } else {
        let r = 15.0 * k;
        let (cx, cy) = (14.0 * k + r, at.cy());
        ring(c, (cx, cy), r, k, part, "", d);
        let x = cx + r + 12.0 * k;
        let room = if at.chosen || guiding {
            right - x - small_bw - 10.0 * k - glyph_w
        } else {
            right - x
        };
        let name_f = paint::font(15.5 * k, 600);
        let name = c.fitted(checklist::word(lang, g.line.key), name_f, room);
        c.text(
            x,
            small_top(cy - 9.0 * k, name_f),
            &name,
            name_f,
            pal().white,
        );
        let sub_f = paint::font(13.0 * k, 400);
        let sub = c.fitted(&sub, sub_f, room);
        c.text(x, small_top(cy + 10.0 * k, sub_f), &sub, sub_f, pal().muted);
    }
    // The button: always on the first, on another while it is chosen.
    if aim.first || at.chosen || guiding {
        let (bg, fg) = if guiding || aim.far.is_none() {
            (pal().track, pal().white)
        } else {
            (accent, gui::on(accent))
        };
        let bw = if aim.first {
            (c.width(word, f) + 24.0 * k).min(right - 14.0 * k - glyph_w)
        } else {
            small_bw
        };
        let (bx, by, bh) = if aim.first {
            (14.0 * k, y + 74.0 * k, 28.0 * k)
        } else {
            (right - bw, at.cy() - 13.0 * k, 26.0 * k)
        };
        let text = c.fitted(word, f, bw - 23.0 * k);
        c.rounded(bx, by, bx + bw, by + bh, bh / 2.0, bg);
        c.text(bx + 12.0 * k, small_top(by + bh / 2.0, f), &text, f, fg);
        if glyph_w > 0.0 {
            // After the first's button, before a small one's.
            let end = if aim.first {
                bx + bw + glyph_w
            } else {
                bx - 8.0 * k
            };
            confirm_glyph(c, d, end, by + bh / 2.0, k);
        }
    }
}

/// A place nearby not done yet: its sign as on the map, its name, how far
/// (and how far up or down) and what it is; chosen, the button that guides
/// to it.
fn near_row(c: &mut paint::Canvas, near: &super::corner::Near, at: &Row, d: &BoardData) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let data = map::data();
    let p = &data.places[near.place];
    card(c, at, 0.0, pal().card, accent);
    let right = w - 14.0 * k;
    let style = map_page::Style::of(near.place);
    let timer = map::cooldown::status(near.place);
    let grey = timer.is_some_and(|t| t.grey);
    map_page::sign(c, (14.0 * k + 15.0 * k, cy), 15.0 * k, p.icon, style, grey);
    // (Above or under: a thin arrow up or down at its mark's right.)
    if let Some(rise) = near.rise {
        let at = (14.0 * k + 30.0 * k + 5.0 * k, cy);
        super::guide::up_or_down(c, at, 18.0 * k, rise > 0, accent);
    }
    let x = 14.0 * k + 30.0 * k + 12.0 * k;
    let guiding = super::guide::to() == Some(near.place);
    let mut end = right;
    if at.chosen || guiding {
        let key = match (guiding, at.chosen) {
            (true, true) => "@near_stop",
            (true, false) => "@near_on",
            _ => "@near_go",
        };
        let word = checklist::word(lang, key);
        let f = paint::font(14.0 * k, 700);
        let glyph_w = if at.chosen {
            confirm_width(c, d.device, &d.config, k) + 8.0 * k
        } else {
            0.0
        };
        let bw = (c.width(word, f) + 24.0 * k).min(w * 0.5);
        let (bx, by, bh) = (right - bw, cy - 13.0 * k, 26.0 * k);
        let (bg, fg) = if guiding {
            (pal().track, pal().white)
        } else {
            (accent, gui::on(accent))
        };
        let text = c.fitted(word, f, bw - 23.0 * k);
        c.rounded(bx, by, bx + bw, by + bh, bh / 2.0, bg);
        c.text(bx + 12.0 * k, small_top(cy, f), &text, f, fg);
        if glyph_w > 0.0 {
            confirm_glyph(c, d, bx - 8.0 * k, cy, k);
        }
        end = bx - glyph_w - 10.0 * k;
    } else if !map::photos_of(near.place).is_empty() {
        end = map_page::camera(c, (end, cy), k, pal().card);
    }
    let name_f = paint::font(15.5 * k, 600);
    let name = c.fitted(&map::place_name(lang, near.place), name_f, end - x);
    c.text(
        x,
        small_top(cy - 9.0 * k, name_f),
        &name,
        name_f,
        pal().white,
    );
    // How far (up or down, and where it is, in the accent), then what it
    // is; where it is before how far up, where both do not fit.
    let sub_f = paint::font(13.0 * k, 400);
    let far = super::guide::far_text(lang, near.far);
    // Its timer runs: when it is there again, first.
    let far = match timer.map(|t| map::cooldown::told(lang, &t)) {
        Some(told) if !told.is_empty() => format!("{} · {far}", told[0]),
        _ => far,
    };
    let far_w = c.width(&far, sub_f);
    let up = (near.rise).map(|r| format!(" · {}", super::guide::rise_text(lang, r)));
    let at = map::spot(near.place).map(|s| format!(" · {}", s.word(lang)));
    let up_w = up.as_ref().map_or(0.0, |t| c.width(t, sub_f));
    let at_w = at.as_ref().map_or(0.0, |t| c.width(t, sub_f));
    // Its tags first, always (ticked by hand, comes back), as on the map's
    // card: what follows is cut to what they leave.
    let x = tag_pills(c, lang, near.place, (x, cy + 10.0 * k), k, HAND_ROW);
    let up = up.filter(|_| at.is_none() || far_w + up_w + at_w <= end - x);
    let far = cut(c, &far, sub_f, end - x);
    c.text(x, small_top(cy + 10.0 * k, sub_f), &far, sub_f, pal().muted);
    let mut x = x + c.width(&far, sub_f);
    for t in [up, at].into_iter().flatten() {
        let t = cut(c, &t, sub_f, end - x);
        c.text(x, small_top(cy + 10.0 * k, sub_f), &t, sub_f, accent);
        x += c.width(&t, sub_f);
    }
    // What it is, unless its name already says it (its kind, or one of it:
    // as the corner's card, `corner::kind_tag`).
    let kind = map::layer_name(lang, &data.layers[p.layer]);
    let named = map::place_name(lang, near.place);
    let what = format!(" · {kind}");
    if x < end && super::corner::kind_tag(lang, near.place, &named).is_some() {
        let what = cut(c, &what, sub_f, end - x);
        c.text(
            x,
            small_top(cy + 10.0 * k, sub_f),
            &what,
            sub_f,
            pal().subtle,
        );
    }
}

/// How wide [`confirm_glyph`] draws.
fn confirm_width(
    c: &mut paint::Canvas,
    device: super::Device,
    config: &super::Config,
    k: f32,
) -> f32 {
    let confirm = super::glyphs(device, config).confirm;
    confirm.first().map_or(0.0, |g| {
        super::prompt_width(c, std::slice::from_ref(g), "", k) - 8.0 * k
    })
}

/// The pad's (or keys') button that chooses, ending at `right`; its width.
fn confirm_glyph(c: &mut paint::Canvas, d: &BoardData, right: f32, cy: f32, k: f32) -> f32 {
    let confirm = super::glyphs(d.device, &d.config).confirm;
    let Some(g) = confirm.first() else {
        return 0.0;
    };
    let w = super::prompt_width(c, std::slice::from_ref(g), "", k) - 8.0 * k;
    super::glyph(c, g, right - w, cy, k);
    w
}

/// Two halves to choose from, the one on lit (the `first`, or the other):
/// the checklist's view, or the order of a line's places. `words`: what it
/// is, and the halves.
fn view_row(c: &mut paint::Canvas, words: [&str; 3], first: bool, at: &Row, d: &BoardData) {
    let (y, w, k, cy) = (at.y, at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    if at.chosen {
        card(c, at, 0.0, pal().page, accent);
    }
    let f = paint::font(14.0 * k, 600);
    let right = w - 10.0 * k;
    let title = checklist::word(lang, words[0]).to_uppercase();
    let half = 96.0 * k;
    let (h0, h1) = (y + 8.0 * k, y + at.ch - 8.0 * k);
    let x0 = right - 2.0 * half;
    // (On a narrow page there is no room for it.)
    if 10.0 * k + c.width(&title, f) <= x0 - 8.0 * k {
        c.text(10.0 * k, small_top(cy, f), &title, f, pal().muted);
    }
    // Chosen: the button that switches it, beside it.
    if at.chosen {
        confirm_glyph(c, d, x0 - 10.0 * k, cy, k);
    }
    c.rounded(x0, h0, right, h1, (h1 - h0) / 2.0, pal().card);
    for (i, (key, on)) in [(words[1], first), (words[2], !first)]
        .into_iter()
        .enumerate()
    {
        let x = x0 + i as f32 * half;
        if on {
            c.rounded(
                x + 2.0 * k,
                h0 + 2.0 * k,
                x + half - 2.0 * k,
                h1 - 2.0 * k,
                (h1 - h0) / 2.0,
                accent,
            );
        }
        let word = c.fitted(checklist::word(lang, key), f, half - 12.0 * k);
        let tw = c.width(&word, f);
        let rgb = if on { gui::on(accent) } else { pal().white };
        c.text(x + (half - tw) / 2.0, small_top(cy, f), &word, f, rgb);
    }
}

/// A trip from place to place: what it is, how far it is, and the button
/// that begins it, ends it, or leaves the next place out.
fn trip_row(c: &mut paint::Canvas, trip: &trip::Row, at: &Row, d: &BoardData) {
    let (w, k, cy) = (at.w, at.k, at.cy());
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    card(c, at, 0.0, pal().card, accent);
    let right = w - 14.0 * k;
    let (cx, r) = (14.0 * k + 15.0 * k, 15.0 * k);
    let (name, about) = trip_words(lang, trip);
    let word = (trip.act()).map(|act| super::action_word(lang, super::Action::Trip(act)));
    if let trip::Row::Skip { place, .. } = trip {
        let p = &map::data().places[*place];
        map_page::sign(c, (cx, cy), r, p.icon, map_page::Style::of(*place), false);
    } else {
        let on = matches!(trip, trip::Row::Stop { .. });
        let tour = matches!(
            trip,
            trip::Row::Go(trip::Kind::Tour)
                | trip::Row::Not(trip::Kind::Tour)
                | trip::Row::Stop {
                    kind: trip::Kind::Tour,
                    ..
                }
        );
        way_sign(c, (cx, cy), r, tour, if on { accent } else { pal().muted });
    }
    let x = cx + r + 12.0 * k;
    let f = paint::font(14.0 * k, 700);
    let mut end = right;
    if let Some(word) = word {
        let bw = (c.width(word, f) + 24.0 * k).min(w * 0.4);
        let (bx, by, bh) = (right - bw, cy - 13.0 * k, 26.0 * k);
        let (bg, fg) = if matches!(trip, trip::Row::Go(_)) {
            (accent, gui::on(accent))
        } else {
            (pal().track, pal().white)
        };
        let text = c.fitted(word, f, bw - 23.0 * k);
        c.rounded(bx, by, bx + bw, by + bh, bh / 2.0, bg);
        c.text(bx + 12.0 * k, small_top(cy, f), &text, f, fg);
        end = bx - 10.0 * k;
        if at.chosen {
            confirm_glyph(c, d, bx - 8.0 * k, cy, k);
            end -= confirm_width(c, d.device, &d.config, k) + 8.0 * k;
        }
    }
    let room = end - x;
    let lit = if word.is_some() {
        pal().white
    } else {
        pal().muted
    };
    let name_f = paint::font(15.5 * k, 600);
    let name = c.fitted(&name, name_f, room);
    let top = small_top(cy - 9.0 * k, name_f);
    c.text(x, top, &name, name_f, lit);
    let sub_f = paint::font(13.0 * k, 400);
    let sub = c.fitted(&about, sub_f, room);
    c.text(x, small_top(cy + 10.0 * k, sub_f), &sub, sub_f, pal().muted);
}

/// What a trip's row says: its name, and the line under it.
pub(crate) fn trip_words(lang: super::Lang, trip: &trip::Row) -> (String, String) {
    let of = |kind: trip::Kind| {
        checklist::text(
            lang,
            match kind {
                trip::Kind::Route => "@trip_route",
                trip::Kind::Tour => "@trip_tour",
                trip::Kind::Own => "@trip_own",
            },
        )
    };
    match trip {
        trip::Row::Go(kind) | trip::Row::Not(kind) => {
            let (name, about) = of(*kind);
            let many = super::config().tour_length.to_string();
            (name.to_owned(), about.replacen("{}", &many, 1))
        }
        trip::Row::Stop { kind, at, of: all } => {
            let about = match kind {
                trip::Kind::Route => {
                    checklist::word(lang, "@aim_left").replacen("{}", &at.to_string(), 1)
                }
                trip::Kind::Tour | trip::Kind::Own => format!("{at} / {all}"),
            };
            (of(*kind).0.to_owned(), about)
        }
        trip::Row::Skip { place, far } => {
            let now = checklist::word(lang, "@trip_now");
            let about = match far {
                Some(m) => format!("{now} · {}", super::guide::far_text(lang, *m)),
                None => now.to_owned(),
            };
            (map::place_name(lang, *place), about)
        }
    }
}

/// The sign of a trip: a line between dots, on to the next (the route), or
/// around to where it began (the tour).
pub(crate) fn way_sign(
    c: &mut paint::Canvas,
    (cx, cy): (f32, f32),
    r: f32,
    around: bool,
    rgb: paint::Rgb,
) {
    let t = r * 0.17;
    let dots: &[(f32, f32)] = if around {
        &[(0.0, -0.72), (0.72, 0.0), (0.0, 0.72), (-0.72, 0.0)]
    } else {
        &[(-0.75, 0.55), (-0.2, -0.45), (0.25, 0.45), (0.78, -0.55)]
    };
    let at = |(x, y): (f32, f32)| (cx + x * r, cy + y * r);
    for two in dots.windows(2) {
        c.line(at(two[0]), at(two[1]), t, rgb);
    }
    if around {
        c.line(at(dots[3]), at(dots[0]), t, rgb);
    }
    for &dot in dots {
        let (x, y) = at(dot);
        c.disc(x, y, r * 0.24, rgb);
    }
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
    } else if bg != pal().page {
        // (One of the page's own colour is the page as it is.)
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
    let rgb = gui::on(accent);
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

/// Where text in `f` starts so that its capitals stand in the middle of a
/// pill at `cy` (`small_top` puts them a little lower: seen in one).
pub(crate) fn pill_top(cy: f32, f: paint::Font) -> f32 {
    cy - 0.73 * f.1 as f32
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
    c.text(x + 8.0 * k, pill_top(cy, f), text, f, front);
    x
}

/// The words for ticking by hand as a tag: without their brackets, the
/// first letter big ("(zaznacz samemu)" is "Zaznacz samemu").
pub(crate) fn hand_tag(word: &str) -> String {
    let bare = word.trim_matches(|c: char| {
        matches!(c, '(' | ')' | '\u{ff08}' | '\u{ff09}') || c.is_whitespace()
    });
    let mut chars = bare.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// Its letters' size on a card at 1080 rows (as [`pill`]'s), and in a row.
pub(crate) const HAND_CARD: f32 = 13.0;
pub(crate) const HAND_ROW: f32 = 11.5;

/// How wide the pill of ticking by hand (`tags_of`) is, its letters `size`
/// high at 1080 rows.
#[cfg(test)]
pub(crate) fn hand_width(c: &mut paint::Canvas, lang: super::Lang, k: f32, size: f32) -> f32 {
    let tag = hand_tag(checklist::word(lang, "@by_hand"));
    tag_width(c, &tag, k, size)
}

/// How wide a tag's pill (`tag_pill`) of `text` is.
fn tag_width(c: &mut paint::Canvas, text: &str, k: f32, size: f32) -> f32 {
    let f = paint::font(size * k, 600);
    c.width(text, f) + 16.0 * k * size / HAND_CARD
}

/// A tag's pill of `text` on `back` from `left`, its middle at `cy`, its
/// letters `size` high at 1080 rows; where it ends.
fn tag_pill(
    c: &mut paint::Canvas,
    (text, back): (&str, paint::Rgb),
    (left, cy): Span,
    k: f32,
    size: f32,
) -> f32 {
    let f = paint::font(size * k, 600);
    let s = k * size / HAND_CARD;
    let right = left + tag_width(c, text, k, size);
    let (r, dark) = (11.0 * s, [0x10, 0x10, 0x12]);
    c.rounded(left, cy - r, right, cy + r, r, back);
    c.text(left + 8.0 * s, pill_top(cy, f), text, f, dark);
    right
}

/// A place's tags, as every view of it shows them, first: ticked by hand
/// ("Zaznacz samemu", yellow), and comes back once had ("Odnawia się",
/// `AGAIN`).
pub(crate) fn tags_of(lang: super::Lang, place: usize) -> Vec<(String, paint::Rgb)> {
    let mut tags = Vec::new();
    if map::by_hand(place) {
        tags.push((hand_tag(checklist::word(lang, "@by_hand")), ROBBED));
    }
    if map::cooldown::repeats(place) {
        tags.push((checklist::word(lang, "@again_tag").to_owned(), AGAIN));
    }
    tags
}

/// How wide `place`'s tags (`tag_pills`) are, with the gap after each.
pub(crate) fn tags_width(
    c: &mut paint::Canvas,
    lang: super::Lang,
    place: usize,
    k: f32,
    size: f32,
) -> f32 {
    (tags_of(lang, place).iter())
        .map(|(t, _)| tag_width(c, t, k, size) + 8.0 * k)
        .sum()
}

/// `place`'s tags (`tags_of`) from `left`, their middle at `cy`, always
/// (what follows them is cut to what they leave); where what follows
/// starts.
pub(crate) fn tag_pills(
    c: &mut paint::Canvas,
    lang: super::Lang,
    place: usize,
    (left, cy): Span,
    k: f32,
    size: f32,
) -> f32 {
    let mut x = left;
    for (text, back) in tags_of(lang, place) {
        x = tag_pill(c, (&text, back), (x, cy), k, size) + 8.0 * k;
    }
    x
}

/// `text` cut to `room` (with "…"), or nothing where not even "…" fits:
/// what follows the tags (`tag_pills`), which always show.
pub(crate) fn cut(c: &mut paint::Canvas, text: &str, f: paint::Font, room: f32) -> String {
    if c.width(text, f) <= room {
        text.to_owned()
    } else if c.width("…", f) > room {
        String::new()
    } else {
        c.fitted(text, f, room)
    }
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
        Item::AimHead(open) | Item::NearHead(open) => {
            if at.chosen {
                card(c, at, 0.0, pal().page, accent);
            }
            let f = paint::font(14.0 * k, 600);
            chevron(c, (18.0 * k, cy), 6.0 * k, *open, accent);
            let w = words(lang);
            let word = if *open { w.collapse } else { w.expand };
            c.text_right(right, small_top(cy, f), word, f, pal().muted);
            let mut room = right - c.width(word, f) - 16.0 * k - 34.0 * k;
            if at.chosen {
                let end = right - c.width(word, f) - 8.0 * k;
                room -= confirm_glyph(c, d, end, cy, k) + 8.0 * k;
            }
            let key = if matches!(item, Item::NearHead(_)) {
                "@near_title"
            } else {
                "@aim_title"
            };
            let title = checklist::word(lang, key).to_uppercase();
            let title = c.fitted(&title, f, room);
            c.text(34.0 * k, small_top(cy, f), &title, f, accent);
        }
        Item::Near(near) => near_row(c, near, at, d),
        Item::NearNone(range) => {
            let f = paint::font(13.5 * k, 400);
            let text = checklist::word(lang, "@near_none").replacen("{}", &range.to_string(), 1);
            let text = c.fitted(&text, f, right - 34.0 * k);
            c.text(34.0 * k, small_top(cy, f), &text, f, pal().subtle);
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
        Item::Aim(aim) => aim_row(c, aim, at, d),
        Item::View(simple) => {
            view_row(c, ["@view", "@view_simple", "@view_full"], *simple, at, d);
        }
        Item::Trip(trip) => trip_row(c, trip, at, d),
        Item::Order(near) => {
            view_row(c, ["@order", "@order_name", "@order_far"], !near, at, d);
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
                gui::word(PLATINUM)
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
            // In the simple view a thin bar under each, with its milestones.
            let simple = d.config.simple;
            let ny = if simple { cy - 5.0 * k } else { cy };
            c.text_right(end, small_top(ny, small_f), &count, small_f, rgb);
            let x = x + 42.0 * k;
            let f = paint::font(16.0 * k, 400);
            let room = end - c.width(&count, small_f) - 12.0 * k - x;
            let name = c.fitted(checklist::word(lang, goal.line.key), f, room);
            let rgb = if at.shown || at.chosen || goal.done() {
                pal().white
            } else {
                pal().name_locked
            };
            c.text(x, small_top(ny, f), &name, f, rgb);
            if simple {
                let of = if goal.done() {
                    goal.line_all()
                } else {
                    goal.line_need()
                };
                let by = cy + 11.0 * k;
                let t = 3.0 * k;
                let part = goal.have as f32 / of.max(1) as f32;
                let bar = if goal.done() { PLATINUM } else { accent };
                // (The track's own colour is some looks' page or lit row.)
                let track = paint::mix(pal().track, pal().muted, 0.35);
                c.rounded(x, by, end, by + t, t / 2.0, track);
                if part > 0.0 {
                    let fill = ((end - x) * part.min(1.0)).max(t);
                    c.rounded(x, by, x + fill, by + t, t / 2.0, bar);
                }
                if goal.counts_things() {
                    milestone_ticks(c, (x, end), by, t, k, (goal.have, of));
                }
            }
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
            // Where the game is read, the number only shows what there is.
            if !checklist::numbers_by_hand() {
                c.text_right(r, small_top(cy, f), &count, f, pal().white);
                *STEP_SPOTS.lock().unwrap_or_else(PoisonError::into_inner) =
                    ((0.0, 0.0), (0.0, 0.0));
                return;
            }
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
        Item::StatGroup(_) | Item::Stat(_) => super::stats_page::row(c, item, at, d),
        Item::AlbumSection(_) | Item::Tiles(_) => super::album::row(c, item, at, d),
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
                let dark = gui::on(accent);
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
            if let Some(far) = s.far {
                let t = super::guide::far_text(lang, far);
                c.text_right(r, small_top(cy, small_f), &t, small_f, pal().muted);
                r -= c.width(&t, small_f) + 12.0 * k;
            }
            // Its place's timer runs: when it is there again, before all.
            let timer = (map::place_of_step(&s.place_key()))
                .and_then(map::cooldown::status)
                .map(|t| map::cooldown::told(lang, &t))
                .and_then(|t| t.into_iter().next());
            let note = if timer.is_some() {
                Some("")
            } else if s.had == Had::Tried {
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
                let t = timer
                    .as_deref()
                    .unwrap_or_else(|| checklist::word(lang, note));
                let tw = c.width(t, f);
                // (The mark alone says it too, where the name is long.)
                let wide = c.width(s.step.name(lang), paint::font(17.0 * k, 600));
                let least = if alarmed || s.had == Had::Tried || timer.is_some() {
                    wide
                } else {
                    180.0 * k
                };
                if r - tw - x > least + 12.0 * k {
                    let rgb = if timer.is_some() {
                        accent
                    } else if s.had == Had::Tried {
                        gui::word(ROBBED)
                    } else if alarmed {
                        gui::word(RED_WORD)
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

/// The checklist and the list as the general settings make them, for the
/// tutorial, `w` wide: where the counts come from, a mission done and the
/// next one (its name hidden or not), and an achievement (to be ticked or
/// not).
pub(crate) fn sample_rows(d: &BoardData, w: f32, k: f32) -> Option<paint::Canvas> {
    let c = &d.config;
    let (lang, accent) = (c.lang, accent_of(c));
    let (high, gap) = (54.0 * k, 8.0 * k);
    let size = (w.round() as u32, (4.0 * high + 3.0 * gap).round() as u32);
    let mut cv = paint::Canvas::new(size.0, size.1)?;
    cv.fill(pal().page);
    let at = |i: u8| Row {
        y: f32::from(i) * (high + gap),
        w,
        ch: high,
        k,
        x0: 0.0,
        chosen: false,
        shown: false,
    };
    let f = paint::font(17.0 * k, 600);
    // Where the counts come from: read, to be read when asked, or ticked.
    let first = at(0);
    let reading = match c.checklist {
        checklist::Source::Auto => Some(Reading::Done),
        checklist::Source::Button => Some(Reading::Never),
        checklist::Source::Hand => None,
    };
    if let Some(reading) = reading {
        row(&mut cv, &Item::Reading(reading), &first, d);
    } else {
        card(&mut cv, &first, 0.0, pal().card, accent);
        tick_box(&mut cv, (12.0 * k, first.cy()), 22.0 * k, k, false, accent);
        let t = cv.fitted(checklist::word(lang, "@tick_group"), f, w - 60.0 * k);
        cv.text(46.0 * k, small_top(first.cy(), f), &t, f, pal().white);
    }
    // The missions.
    let name = checklist::word(lang, "@w_mission");
    for (i, done) in [(1, true), (2, false)] {
        let at = at(i);
        let cy = at.cy();
        let bg = if done { pal().card_done } else { pal().card };
        card(&mut cv, &at, 0.0, bg, accent);
        tick_box(&mut cv, (12.0 * k, cy), 22.0 * k, k, done, accent);
        let small = paint::font(14.5 * k, 400);
        let number = format!("0{i}");
        cv.text(46.0 * k, small_top(cy, small), &number, small, pal().subtle);
        let (x, mut right) = (80.0 * k, w - 12.0 * k);
        if !done {
            let dark = gui::on(accent);
            let next = checklist::word(lang, "@next");
            right = pill(&mut cv, right, cy, k, next, (accent, dark)) - 8.0 * k;
        }
        let f = paint::font(17.0 * k, if done { 400 } else { 600 });
        let hidden = !done && c.veil;
        let shown = if hidden {
            scrambled(name)
        } else {
            name.to_owned()
        };
        let shown = cv.fitted(&shown, f, right - x);
        let rgb = if done || hidden {
            pal().muted
        } else {
            pal().white
        };
        cv.text(x, small_top(cy, f), &shown, f, rgb);
        if hidden {
            let x1 = x + cv.width(&shown, f) + 10.0 * k;
            let half = high / 2.0 - 4.0 * k;
            cv.blur((x - 10.0 * k, cy - half, x1, cy + half), 4.5 * k);
        }
    }
    // The achievement, unless they are off.
    if !c.achievements {
        return Some(cv);
    }
    let at = at(3);
    let cy = at.cy();
    card(&mut cv, &at, 0.0, pal().card, accent);
    cv.rounded(
        9.0 * k,
        cy - 18.0 * k,
        45.0 * k,
        cy + 18.0 * k,
        7.0 * k,
        pal().tile,
    );
    cv.trophy(27.0 * k, cy, 21.0 * k, accent, pal().tile);
    let (x, mut right) = (58.0 * k, w - 12.0 * k);
    if c.edit {
        right -= 24.0 * k;
        tick_box(&mut cv, (right, cy), 24.0 * k, k, true, accent);
        let small = paint::font(15.0 * k, 600);
        let word = super::welcome::large(checklist::word(lang, "@tick"));
        right -= 10.0 * k + cv.width(&word, small);
        cv.text(right, small_top(cy, small), &word, small, pal().white);
        right -= 14.0 * k;
    }
    let sample = super::sample_data(c.clone());
    let entry = d.names.get(&1).cloned().or(sample.entry);
    let name = entry.map(|e| e.name).unwrap_or_default();
    let name = cv.fitted(&name, f, right - x);
    cv.text(x, small_top(cy, f), &name, f, pal().white);
    Some(cv)
}

/// A line's places in the order of how far they are, under what chooses it,
/// `w` by `h`: made up, for what is new.
pub(crate) fn sample_order(d: &BoardData, size: Span, k: f32) -> Option<paint::Canvas> {
    sample_list(d, size, k, vec![Item::Order(true)])
}

/// The same under a trip through them, about to begin, or under way (`on`).
pub(crate) fn sample_trip(d: &BoardData, size: Span, k: f32, on: bool) -> Option<paint::Canvas> {
    use trip::{Kind, Row};
    let layers = &map::data().layers;
    let place = layers.iter().find(|l| l.key == "flamingos")?.places.start;
    let rows = if on {
        [
            Row::Stop {
                kind: Kind::Tour,
                at: 3,
                of: 10,
            },
            Row::Skip {
                place,
                far: Some(45),
            },
        ]
    } else {
        [Row::Go(Kind::Route), Row::Go(Kind::Tour)]
    };
    sample_list(d, size, k, rows.into_iter().map(Item::Trip).collect())
}

/// The user's own route about to begin, over places.
pub(crate) fn sample_own(d: &BoardData, size: Span, k: f32) -> Option<paint::Canvas> {
    let row = Item::Trip(trip::Row::Go(trip::Kind::Own));
    sample_list(d, size, k, vec![row])
}

/// Things of the kinds that tick themselves here, most of them had.
pub(crate) fn sample_done(d: &BoardData, size: Span, k: f32) -> Option<paint::Canvas> {
    let layers = &map::data().layers;
    let kinds: Vec<_> = (["lootboxes", "scoops", "safes", "labs", "bottles"].into_iter())
        .filter_map(|key| layers.iter().find(|l| l.key == key))
        .filter(|l| !map::by_hand(l.places.start))
        .collect();
    let of = |i: usize| {
        let place = (kinds.get(i % kinds.len().max(1))?.places.clone()).nth(i / 2)?;
        Some(Item::Map(map::Row::Place {
            place,
            done: i % 5 != 3,
            far: None,
        }))
    };
    painted_list(d, size, k, (0..12).filter_map(of))
}

/// A line's places, made up, with `over` over them, the first of it chosen.
fn sample_list(d: &BoardData, size: Span, k: f32, over: Vec<Item>) -> Option<paint::Canvas> {
    let layers = &map::data().layers;
    let layer = layers.iter().find(|l| l.key == "flamingos")?;
    let far = [45, 120, 260, 410, 780, 950, 1_300, 1_600, 2_100, 2_400];
    let places = layer.places.clone().step_by(7).zip(far);
    let places = places.map(|(place, far)| {
        Item::Map(map::Row::Place {
            place,
            done: false,
            far: Some(far),
        })
    });
    painted_list(d, size, k, over.into_iter().chain(places))
}

/// `items` one under another, as many as have room, the first chosen.
fn painted_list(
    d: &BoardData,
    (w, h): Span,
    k: f32,
    items: impl Iterator<Item = Item>,
) -> Option<paint::Canvas> {
    let mut cv = paint::Canvas::new(w as u32, h as u32)?;
    cv.fill(pal().page);
    let (x, wide) = (12.0 * k, w - 24.0 * k);
    let mut list = paint::Canvas::new(wide as u32, h as u32)?;
    list.fill(pal().page);
    let mut y = 12.0 * k;
    for (i, item) in items.enumerate() {
        let ch = (item.height() - GAP) * k;
        // (Whole rows only.)
        if y + ch > h - 8.0 * k {
            break;
        }
        let at = Row {
            y,
            w: wide,
            ch,
            k,
            x0: 0.0,
            chosen: i == 0,
            shown: false,
        };
        row(&mut list, &item, &at, d);
        y += item.height() * k;
    }
    cv.paste(x.round(), 0.0, &mut list);
    Some(cv)
}

/// The mouse at `(x, y)` on the page moved or clicked: in the left column a
/// click chooses; in the right one it ticks. Whether to show it again.
pub(crate) fn pointer(b: &mut Board, x: f32, y: f32, click: bool) -> bool {
    if b.album.open.is_some() {
        return album::pointer(b, x, y, click);
    }
    let l = b.layout();
    let (left, right) = spans(l.bw);
    // (The statistics have no map, whatever line the checklist was last on.)
    let map = b.filter == Filter::Checklist && map::has(b.line);
    if map && (b.deep || x >= right.0) {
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
    let mut moved = GEAR_FOCUS.swap(false, Ordering::Relaxed) || crossed || b.selected != i;
    b.selected = i;
    if let Item::Tiles(row) = &b.items[i] {
        // (Between two of them, or past the last one: none.)
        let Some(col) = album::tile_at(row, right.1 - right.0, x - right.0) else {
            return moved;
        };
        moved |= std::mem::replace(&mut b.album.col, col) != col;
    }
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
    // A line (or a group of the statistics) is shown, and gone into only by
    // the right column itself (or, where a map is there, by another click).
    if matches!(
        b.items[i],
        Item::Goal(_) | Item::StatGroup(_) | Item::AlbumSection(_)
    ) {
        b.settle(false);
        if !moved && map {
            b.go_in();
        }
    } else if moved && matches!(b.items[i], Item::Near(_)) {
        // (A place nearby shows on the map first; another click guides.)
        b.settle(false);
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

    /// The first line near its end, chosen: its button's words are whole
    /// with the button that presses it beside them, in every language, for
    /// the pads and the keys.
    #[test]
    fn the_aim_button_fits_beside_its_glyph() {
        let mut c = paint::Canvas::new(1, 1).unwrap();
        let (left, _) = spans(1440.0);
        let right = left.1 - left.0 - 14.0;
        let f = paint::font(14.0, 700);
        for lang in super::super::Lang::ALL {
            let config = super::super::Config {
                lang,
                ..Default::default()
            };
            for device in [
                super::super::Device::Xbox,
                super::super::Device::PlayStation,
                super::super::Device::Keys,
            ] {
                let glyph_w = confirm_width(&mut c, device, &config, 1.0) + 8.0;
                assert!(glyph_w > 8.0, "{lang:?} {device:?}");
                let word = checklist::word(lang, "@aim_go");
                let bw = c.width(word, f) + 24.0;
                assert!(bw <= right - 14.0 - glyph_w, "{lang:?} {device:?}: {word}");
            }
        }
    }

    /// A place nearby, chosen: its button's words are whole with the button
    /// that presses it beside them and room left for its name, and the line
    /// when nothing is near is whole, in every language.
    #[test]
    fn the_nearby_rows_fit() {
        let mut c = paint::Canvas::new(1, 1).unwrap();
        let (left, _) = spans(1440.0);
        let w = left.1 - left.0;
        let right = w - 14.0;
        let f = paint::font(14.0, 700);
        let none_f = paint::font(13.5, 400);
        for lang in super::super::Lang::ALL {
            let config = super::super::Config {
                lang,
                ..Default::default()
            };
            for device in [
                super::super::Device::Xbox,
                super::super::Device::PlayStation,
                super::super::Device::Keys,
            ] {
                let glyph_w = confirm_width(&mut c, device, &config, 1.0) + 8.0;
                for key in ["@near_go", "@near_on", "@near_stop"] {
                    let word = checklist::word(lang, key);
                    let bw = c.width(word, f) + 24.0;
                    assert!(bw <= w * 0.5, "{lang:?}: {word}");
                    let name_room = right - bw - glyph_w - 10.0 - 56.0;
                    assert!(name_room >= 80.0, "{lang:?} {device:?}: {word}");
                }
            }
            let none = checklist::word(lang, "@near_none");
            assert_eq!(none.matches("{}").count(), 1, "{lang:?}");
            let none = none.replacen("{}", "1000", 1);
            assert!(c.width(&none, none_f) <= right - 34.0, "{lang:?}: {none}");
        }
    }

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
