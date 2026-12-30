//! The settings' page of "Better GPS": its settings one under the other, and
//! beside them what the chosen one does.

use std::sync::{Mutex, PoisonError};

use super::gps::{self, Part};
use super::*;

/// The page as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(super) struct Page {
    /// Which of [`Part::ALL`] is chosen.
    line: usize,
    /// How far they are scrolled, in units.
    scroll: u16,
}

/// Where the lines start, in units from the top of the settings' room.
const BODY: f32 = 38.0;
const COUNT: usize = Part::ALL.len();

/// How far apart the lines are, `view` of the room seen.
fn step(view: f32) -> f32 {
    ((view - BODY) / COUNT as f32).clamp(50.0, 68.0)
}

fn far(view: f32) -> f32 {
    (COUNT as f32 * step(view) - (view - BODY)).max(0.0)
}

impl Page {
    pub(super) fn part(&self) -> Part {
        Part::ALL[self.line.min(COUNT - 1)]
    }

    /// The chosen line is in sight.
    fn follow(&mut self, view: f32) {
        let (step, room) = (step(view), view - BODY);
        let top = self.line as f32 * step;
        let scroll = f32::from(self.scroll).clamp((top + step - room).min(top), top);
        self.scroll = scroll.clamp(0.0, far(view)).ceil() as u16;
    }

    pub(super) fn wheel(&mut self, by: f32, view: f32) {
        self.scroll = (f32::from(self.scroll) + by).clamp(0.0, far(view)).ceil() as u16;
    }
}

/// The page's input; false: back to the settings.
pub(super) fn input(b: &mut Board, mut p: Page, acts: u32, pressed: u32) -> bool {
    if pressed & NAV_BACK != 0 {
        return false;
    }
    let steps = isize::from(acts & NAV_DOWN != 0) - isize::from(acts & NAV_UP != 0);
    p.line = p.line.saturating_add_signed(steps).min(COUNT - 1);
    p.follow(b.layout().view);
    if let Some(s) = b.settings.as_mut() {
        s.gps = Some(p);
    }
    if pressed & NAV_SEARCH != 0 {
        gps::put_back(p.part());
    } else if pressed & NAV_CONFIRM != 0 || acts & NAV_RIGHT != 0 {
        gps::step(p.part(), true);
    } else if acts & NAV_LEFT != 0 {
        gps::step(p.part(), false);
    }
    true
}

/// Where the lines are on the page, and in them what steps back: left, top,
/// right, bottom, in its units.
type Spot = ([f32; 4], bool, usize);
static SPOTS: Mutex<Vec<Spot>> = Mutex::new(Vec::new());

/// The mouse at `(x, y)` on the page, in its units: whether it is to be
/// shown again.
pub(super) fn pointer(b: &mut Board, mut p: Page, x: f32, y: f32, click: bool) -> bool {
    let spot = {
        let spots = SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let on = |r: &[f32; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
        // (The last one drawn is on top.)
        spots.iter().rev().find(|s| on(&s.0)).copied()
    };
    let Some((_, back, line)) = spot else {
        return false;
    };
    let moved = std::mem::replace(&mut p.line, line) != line;
    if let Some(s) = b.settings.as_mut() {
        s.gps = Some(p);
    }
    if click {
        press(b, if back { Press::Left } else { Press::Confirm });
        gps::step(p.part(), !back);
    }
    moved || click
}

/// What the prompts under the page tell: whether the chosen line can be
/// put back.
pub(super) fn puts_back(c: &Config, p: &Page) -> bool {
    !p.part().as_at_first(&c.gps)
}

/// The page, on `c` (the list's room, at `top` of the page).
pub(super) fn paint(
    c: &mut paint::Canvas,
    d: &BoardData,
    p: &Page,
    top: f32,
    k: f32,
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let (w, view) = (c.w as f32, c.h as f32 / k);
    // Where this is.
    let f = paint::font(15.0 * k, 600);
    let (t, cy) = (words(lang).settings.to_uppercase(), 17.0 * k);
    c.text(4.0 * k, small_top(cy, f), &t, f, pal().muted);
    let mut x = 4.0 * k + c.width(&t, f) + 9.0 * k;
    c.text(x, small_top(cy, f), "›", f, pal().muted);
    x += c.width("›", f) + 9.0 * k;
    let title = checklist::text(lang, "@gps").0.to_uppercase();
    let bold = paint::font(15.0 * k, 700);
    c.text(x, small_top(cy, bold), &title, bold, accent);

    // The settings, on their own canvas (they may scroll).
    let left_w = (w * 0.5).round();
    let (step, room) = (step(view), view - BODY);
    let mut list = paint::Canvas::new(left_w as u32, (room * k) as u32)?;
    list.fill(pal().page);
    list.copy(c, 0.0, BODY * k);
    let scroll = f32::from(p.scroll).min(far(view));
    let mut spots = Vec::new();
    for (i, part) in Part::ALL.into_iter().enumerate() {
        let y = (i as f32 * step - scroll) * k;
        let r = [0.0, y, left_w - 8.0 * k, y + (step - 6.0) * k];
        if r[3] <= 0.0 || y >= list.h as f32 {
            continue;
        }
        let middle = paint_line(&mut list, d, part, r, p.line == i, k);
        let on_page = |x0: f32, x1: f32| {
            [
                x0 / k + PAD,
                (r[1].max(0.0) + top) / k + BODY,
                x1 / k + PAD,
                (r[3].min(room * k) + top) / k + BODY,
            ]
        };
        spots.push((on_page(r[0], r[2]), false, i));
        if let Some((x0, x1)) = middle {
            spots.push((on_page(x0, x1), true, i));
        }
    }
    c.paste(0.0, BODY * k, &mut list);
    if far(view) > 0.0 {
        let all = COUNT as f32 * step;
        let (long, at) = (room * room / all, room * scroll / all);
        let (x, y) = (left_w - 4.0 * k, (BODY + at) * k);
        c.rounded(x, y, x + 3.0 * k, y + long * k, 1.5 * k, pal().subtle);
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;

    // What the chosen one does: shown, and told.
    let part = p.part();
    let x0 = left_w + 12.0 * k;
    let (y0, y1) = (BODY * k, (view - 6.0) * k);
    c.rounded(x0, y0, w, y1, 12.0 * k, pal().card);
    let edge = 10.0 * k;
    let wide = (w - x0 - 2.0 * edge) as u32;
    let high = (wide as f32 * 0.8).min((y1 - y0) * 0.64) as u32;
    let picture = map_page::shot(&d.config, part.shot(), (wide, high))?;
    c.lay(x0 + edge, y0 + edge, (wide, high), &picture, 8.0 * k);
    let (name, about) = checklist::text(lang, part.word());
    let x = x0 + 22.0 * k;
    let room = w - x - 22.0 * k;
    let mut y = y0 + edge + high as f32 + 18.0 * k;
    let (t, f) = gear_fit(c, name, paint::font(21.0 * k, 600), room);
    c.text(x, y, &t, f, pal().white);
    y += 33.0 * k;
    let f = paint::font(16.0 * k, 400);
    let note = match part {
        Part::OnFoot | Part::InVehicle => checklist::word(lang, "@gps_note"),
        _ => "",
    };
    for (text, rgb) in [(about, pal().muted), (note, pal().subtle)] {
        for line in map_page::wrapped(c, text, f, room, 4) {
            c.text(x, y, &line, f, rgb);
            y += 22.0 * k;
        }
        y += 6.0 * k;
    }
    #[cfg(test)]
    if y > y1 + 6.0 * k {
        let mut cut = GEAR_CUT.lock().unwrap_or_else(PoisonError::into_inner);
        cut.push(about.to_owned());
    }
    Some(())
}

/// A setting's line in `r`: its name, and its switch or its value between
/// arrows; from where to where a click steps that back.
fn paint_line(
    c: &mut paint::Canvas,
    d: &BoardData,
    part: Part,
    r: [f32; 4],
    on: bool,
    k: f32,
) -> Option<(f32, f32)> {
    let lang = d.config.lang;
    let gps = &d.config.gps;
    let accent = accent_of(&d.config);
    if on {
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, accent);
        let t = 3.0 * k;
        let back = paint::mix(pal().card, accent, 0.14);
        c.rounded(r[0] + t, r[1] + t, r[2] - t, r[3] - t, 7.0 * k, back);
    } else {
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, pal().card);
    }
    let cy = (r[1] + r[3]) / 2.0;
    let right = r[2] - 18.0 * k;
    let value = part.value(gps, lang);
    let mut back = None;
    let left = if let Some(lit) = part.switch(gps) {
        let f = paint::font(15.0 * k, 600);
        let words = [checklist::word(lang, "@on"), words(lang).off];
        let pill = words.map(|t| c.width(t, f)).into_iter().fold(0.0, f32::max) + 28.0 * k;
        let (behind, front) = if lit {
            (accent, gui::on(accent))
        } else {
            (pal().track, pal().muted)
        };
        let half = 14.0 * k;
        c.rounded(right - pill, cy - half, right, cy + half, half, behind);
        let x = right - (pill + c.width(&value, f)) / 2.0;
        c.text(x, small_top(cy, f), &value, f, front);
        right - pill
    } else {
        let (f, arrow) = (paint::font(17.0 * k, 600), paint::font(22.0 * k, 600));
        let rgb = if on { pal().white } else { pal().muted };
        let one = c.width("›", arrow);
        let (value, f) = gear_fit(c, &value, f, 130.0 * k);
        let wide = c.width(&value, f).max(56.0 * k);
        let start = right - wide - 2.0 * (one + 10.0 * k);
        c.text(start, small_top(cy, arrow), "‹", arrow, rgb);
        c.text(right - one, small_top(cy, arrow), "›", arrow, rgb);
        let middle = (start + right) / 2.0;
        let x = middle - c.width(&value, f) / 2.0;
        c.text(x, small_top(cy, f), &value, f, pal().white);
        back = Some((start - 8.0 * k, middle));
        if part == Part::ArrowColor {
            c.disc(start - 18.0 * k, cy, 8.0 * k, gps.arrow_color.rgb());
            start - 28.0 * k
        } else {
            start
        }
    };
    let (name, f) = gear_fit(
        c,
        checklist::text(lang, part.word()).0,
        paint::font(18.0 * k, 600),
        left - r[0] - 30.0 * k,
    );
    c.text(r[0] + 18.0 * k, small_top(cy, f), &name, f, pal().white);
    back
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The page with each of its lines chosen.
    pub(crate) fn looks() -> Vec<(String, Settings)> {
        let page = |line| Page { line, scroll: 0 };
        let set = |line| Settings {
            gps: Some(page(line)),
            ..Settings::default()
        };
        (0..COUNT)
            .map(|i| (Part::ALL[i].name().to_owned(), set(i)))
            .collect()
    }

    /// Every line can be brought in sight, on a small page too.
    #[test]
    fn each_line_comes_in_sight() {
        for view in [400.0, 520.0, 652.0] {
            let mut p = Page::default();
            for line in (0..COUNT).chain((0..COUNT).rev()) {
                p.line = line;
                p.follow(view);
                let top = line as f32 * step(view) - f32::from(p.scroll);
                assert!(
                    top >= 0.0 && top + step(view) <= view - BODY + 1.0,
                    "{line}: {top}"
                );
            }
            assert_eq!(p.scroll, 0);
        }
    }
}
