//! The settings' page of what is kept of the progress: the profiles one
//! under the other, and under the one in use the copies of it. All of them
//! are always there, each with the buttons of what can be done with it.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::*;

/// The page as it stands. What is chosen is known by what it is, not by
/// where: a copy may come or go while the page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Page {
    on: Line,
    /// Which of its buttons.
    button: usize,
    /// How far the lines are scrolled, in units.
    scroll: u16,
    /// What waits for a second press, since when.
    sure: Option<(Line, Does, Instant)>,
    /// What having the copy back changes, while that waits.
    then: copies::Then,
    /// What was just done, told until something is chosen.
    pub(super) said: Option<Said>,
}

/// A line of the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Line {
    /// A profile, by its number.
    Profile(u32),
    /// A copy is made now.
    Now,
    /// A copy of the profile in use, by when it was made.
    Copy(u64),
    /// Another profile is made.
    New,
}

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Does {
    Use,
    Rename,
    Delete,
    Keep,
    Restore,
    Make,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Said {
    Used,
    Gone,
    /// The only one does not go.
    Last,
    Kept,
    /// And whether what there was is in a copy of its own.
    Restored(bool),
    /// There are as many profiles as there can be.
    Full,
    Failed,
}

impl Line {
    fn does(self, now: u32) -> &'static [Does] {
        match self {
            Line::Profile(id) if id == now => &[Does::Rename, Does::Delete],
            Line::Profile(_) => &[Does::Use, Does::Rename, Does::Delete],
            Line::Now => &[Does::Keep],
            Line::Copy(_) => &[Does::Restore],
            Line::New => &[Does::Make],
        }
    }

    /// Whether it is under the profile in use.
    fn under(self) -> bool {
        matches!(self, Line::Now | Line::Copy(_))
    }
}

/// All the lines, in order.
pub(super) fn items() -> Vec<Line> {
    let (ids, now) = profile::ids();
    let mut out = Vec::new();
    for (i, id) in ids.into_iter().enumerate() {
        out.push(Line::Profile(id));
        if i == now {
            out.push(Line::Now);
            out.extend(copies::listed().iter().map(|o| Line::Copy(o.at)));
        }
    }
    out.push(Line::New);
    out
}

/// Where the lines start, in units from the top of the settings' room.
const BODY: f32 = 38.0;
/// How far in what is under a profile is.
const IN: f32 = 34.0;

fn far(n: usize, view: f32) -> f32 {
    (n as f32 * ROW_STEP - (view - BODY)).max(0.0)
}

impl Page {
    pub(super) fn new() -> Page {
        Page {
            on: Line::Profile(profile::id()),
            button: 0,
            scroll: 0,
            sure: None,
            then: copies::Then::default(),
            said: None,
        }
    }

    /// Another line, or another button of it, is chosen.
    fn choose(&mut self, on: Line, button: usize) {
        if (self.on, self.button) != (on, button) {
            (self.on, self.button) = (on, button);
            (self.sure, self.said) = (None, None);
        }
    }

    /// Where the chosen line is among `all`: one that went leaves the
    /// profile in use chosen.
    fn at(&mut self, all: &[Line]) -> usize {
        if let Some(at) = all.iter().position(|i| *i == self.on) {
            return at;
        }
        (self.on, self.button) = (Line::Profile(profile::id()), 0);
        all.iter().position(|i| *i == self.on).unwrap_or(0)
    }

    /// The chosen line is in sight.
    fn follow(&mut self, view: f32) {
        let all = items();
        let (at, room) = (self.at(&all), view - BODY);
        let top = at as f32 * ROW_STEP;
        let scroll = f32::from(self.scroll).clamp((top + ROW_STEP - room).min(top), top);
        self.scroll = scroll.clamp(0.0, far(all.len(), view)).ceil() as u16;
    }

    pub(super) fn wheel(&mut self, by: f32, view: f32) {
        let far = far(items().len(), view);
        self.scroll = (f32::from(self.scroll) + by).clamp(0.0, far).ceil() as u16;
    }

    fn armed(&self, on: Line, does: Does) -> bool {
        (self.sure)
            .is_some_and(|(i, d, at)| (i, d) == (on, does) && at.elapsed() < Duration::from_secs(5))
    }

    /// The chosen button is pressed.
    fn act(&mut self) -> Option<entry::About> {
        let on = self.on;
        let does = on.does(profile::id());
        let does = *does.get(self.button.min(does.len() - 1))?;
        let sure = self.armed(on, does);
        (self.sure, self.said) = (None, None);
        let told = |done: bool, said: Said| Some(if done { said } else { Said::Failed });
        match (does, on) {
            (Does::Rename, Line::Profile(id)) => return Some(entry::About::Profile(Some(id))),
            (Does::Make, _) if profile::ids().0.len() < profile::MOST => {
                return Some(entry::About::Profile(None));
            }
            (Does::Make, _) => self.said = Some(Said::Full),
            (Does::Use, Line::Profile(id)) => {
                let at = profile::ids().0.iter().position(|i| *i == id);
                let done = at.is_some_and(profile::switch);
                self.said = told(done, Said::Used);
                self.button = 0;
            }
            (Does::Delete, _) if profile::ids().0.len() < 2 => self.said = Some(Said::Last),
            (Does::Delete, Line::Profile(id)) if sure => {
                self.said = told(profile::drop_of(id), Said::Gone);
                (self.on, self.button) = (Line::Profile(profile::id()), 0);
            }
            (Does::Keep, _) => {
                let made = copies::keep(copies::Kind::Hand);
                self.said = told(made.is_some(), Said::Kept);
            }
            (Does::Restore, Line::Copy(at)) if sure => {
                let newest = || copies::listed().first().map(|o| o.at);
                let was = newest();
                let done = copies::restore(at);
                // (What there was is the first now, to go back to; none is
                // made of the very same.)
                let first = newest().filter(|_| done && newest() != was);
                self.said = told(done, Said::Restored(first.is_some()));
                if let Some(at) = first {
                    self.on = Line::Copy(at);
                }
            }
            (Does::Restore, Line::Copy(at)) => match copies::then(at) {
                Some(then) => {
                    self.then = then;
                    self.sure = Some((on, does, Instant::now()));
                }
                None => self.said = Some(Said::Failed),
            },
            _ => self.sure = Some((on, does, Instant::now())),
        }
        None
    }
}

fn keep(b: &mut Board, mut p: Page) {
    p.follow(b.layout().view);
    if let Some(s) = b.settings.as_mut() {
        s.saves = Some(p);
    }
}

/// The chosen button is pressed, and what it did shows.
fn act(b: &mut Board, mut p: Page) {
    let typed = p.act();
    keep(b, p);
    match typed {
        Some(about) => entry::open(b, about),
        None if p.said.is_some() => b.refresh(),
        None => {}
    }
}

/// A new profile was named, or could not be made.
pub(super) fn made(b: &mut Board, done: bool) {
    let mut p = Page::new();
    p.said = Some(if done { Said::Used } else { Said::Failed });
    keep(b, p);
}

/// The page's input; false: back to the settings.
pub(super) fn input(b: &mut Board, mut p: Page, acts: u32, pressed: u32) -> bool {
    if pressed & NAV_BACK != 0 {
        return false;
    }
    let all = items();
    let gone = !all.contains(&p.on);
    let at = p.at(&all);
    if gone && pressed & NAV_CONFIRM != 0 {
        // (A copy no longer whole: what is chosen now was not asked about.)
        (p.sure, p.said) = (None, Some(Said::Failed));
        keep(b, p);
        return true;
    }
    let steps = isize::from(acts & NAV_DOWN != 0) - isize::from(acts & NAV_UP != 0);
    if steps != 0 {
        let to = at.saturating_add_signed(steps).min(all.len() - 1);
        p.choose(all[to], if to == at { p.button } else { 0 });
    }
    let side = isize::from(acts & NAV_RIGHT != 0) - isize::from(acts & NAV_LEFT != 0);
    if side != 0 {
        let last = p.on.does(profile::id()).len() - 1;
        p.choose(p.on, p.button.saturating_add_signed(side).min(last));
    }
    if pressed & NAV_CONFIRM != 0 {
        act(b, p);
    } else {
        keep(b, p);
    }
    true
}

/// Where the lines and their buttons are on the page: left, top, right,
/// bottom, in its units.
type Spot = ([f32; 4], Line, Option<usize>);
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
    let Some((_, on, button)) = spot else {
        return false;
    };
    let was = p;
    let stays = if on == p.on { p.button } else { 0 };
    p.choose(on, button.unwrap_or(stays));
    if let Some(s) = b.settings.as_mut() {
        s.saves = Some(p);
    }
    // (A line with one button does it wherever it is clicked.)
    if click && (button.is_some() || !matches!(on, Line::Profile(_))) {
        press(b, Press::Confirm);
        act(b, p);
        return true;
    }
    p != was
}

impl Said {
    fn text(self, lang: Lang, name: &str) -> String {
        let (words, word) = (words(lang), |key| checklist::word(lang, key));
        match self {
            Said::Used => word("@saves_used").replace("{}", name),
            Said::Gone => word("@own_profile_gone").replace("{}", name),
            Said::Last => word("@own_profile_one").to_owned(),
            Said::Kept => words.backed_up.to_owned(),
            Said::Restored(false) => words.restored.to_owned(),
            Said::Restored(true) => {
                let first = word("@copy_undo").replace("{}", word("@saves"));
                format!("{}. {first}", words.restored)
            }
            Said::Full => word("@saves_full").to_owned(),
            Said::Failed => word("@not_done").to_owned(),
        }
    }
}

/// A line's texts: its name, and what is told under it.
fn told(d: &BoardData, p: &Page, item: Line, names: &[String]) -> (String, String) {
    let lang = d.config.lang;
    let (words, word) = (words(lang), |key| checklist::word(lang, key));
    match item {
        Line::Profile(id) => {
            let (ids, now) = profile::ids();
            let at = ids.iter().position(|i| *i == id).unwrap_or(0);
            let name = names.get(at).cloned().unwrap_or_default();
            let about = if p.armed(item, Does::Delete) {
                checklist::text(lang, "@own_profile_drop").1.to_owned()
            } else if at == now {
                checklist::text(lang, "@own_profile").1.to_owned()
            } else {
                word("@saves_others").replace("{}", &copies::count(id).to_string())
            };
            (name, about)
        }
        Line::Now => (words.set_backup.into(), words.set_backup_detail.into()),
        Line::New => {
            let (name, about) = checklist::text(lang, "@own_profile_new");
            (format!("+ {name}"), about.to_owned())
        }
        Line::Copy(at) => {
            let fill = |key: &'static str, all: &[usize]| {
                all.iter().fold(word(key).to_owned(), |t, n| {
                    t.replacen("{}", &n.to_string(), 1)
                })
            };
            let about = if p.armed(item, Does::Restore) {
                let copies::Then { unlocked, ticks } = p.then;
                fill("@copy_then", &[unlocked.0, unlocked.1, ticks.0, ticks.1])
            } else {
                let all = copies::listed();
                (all.iter().find(|o| o.at == at)).map_or_else(String::new, |o| {
                    let has = fill("@copy_has", &[o.unlocked, o.ticks]);
                    let same = if o.same { word("@copy_now") } else { "" };
                    let dot = if o.same { " · " } else { "" };
                    format!("{} · {has}{dot}{same}", word(o.kind.word()))
                })
            };
            (when_text(at, 0, lang), about)
        }
    }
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
    let (names, now) = profile::names(lang);
    // Where this is, and what it is about or what was just done.
    let (title, about) = checklist::text(lang, "@saves");
    let bold = paint::font(15.0 * k, 700);
    let (x, cy) = (4.0 * k, 17.0 * k);
    let title = title.to_uppercase();
    c.text(x, small_top(cy, bold), &title, bold, accent);
    let x = x + c.width(&title, bold) + 14.0 * k;
    let (t, rgb) = match p.said {
        Some(said) => (said.text(lang, &names[now]), pal().white),
        None => (about.to_owned(), pal().muted),
    };
    let weight = if p.said.is_some() { 600 } else { 400 };
    let (t, f) = gear_fit(c, &t, paint::font(15.0 * k, weight), w - x);
    c.text(x, small_top(cy, f), &t, f, rgb);

    // The lines, on their own canvas (they may scroll).
    let all = items();
    let room = view - BODY;
    let mut list = paint::Canvas::new(c.w, (room * k) as u32)?;
    list.fill(pal().page);
    list.copy(c, 0.0, BODY * k);
    let scroll = f32::from(p.scroll).min(far(all.len(), view));
    let mut spots = Vec::new();
    let bar = if far(all.len(), view) > 0.0 {
        12.0
    } else {
        0.0
    };
    for (i, &item) in all.iter().enumerate() {
        let y = (i as f32 * ROW_STEP - scroll) * k;
        let x = if item.under() { IN * k } else { 0.0 };
        let r = [x, y, w - bar * k, y + ROW_TALL * k];
        if r[3] <= 0.0 || y >= list.h as f32 {
            continue;
        }
        let on_page = |x0: f32, x1: f32| {
            [
                x0 / k + PAD,
                (r[1].max(0.0) + top) / k + BODY,
                x1 / k + PAD,
                (r[3].min(room * k) + top) / k + BODY,
            ]
        };
        spots.push((on_page(r[0], r[2]), item, None));
        let used = item == Line::Profile(profile::id());
        for (i, (x0, x1)) in paint_line(&mut list, d, p, item, (r, used), &names, k) {
            spots.push((on_page(x0, x1), item, Some(i)));
        }
    }
    c.paste(0.0, BODY * k, &mut list);
    if bar > 0.0 {
        let all = all.len() as f32 * ROW_STEP;
        let (long, at) = (room * room / all, room * scroll / all);
        let (x, y) = (w - 4.0 * k, (BODY + at) * k);
        c.rounded(x, y, x + 3.0 * k, y + long * k, 1.5 * k, pal().subtle);
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    Some(())
}

/// A line in `r` (the profile in use, or not); from where to where its
/// buttons are.
fn paint_line(
    c: &mut paint::Canvas,
    d: &BoardData,
    p: &Page,
    item: Line,
    (r, used): ([f32; 4], bool),
    names: &[String],
    k: f32,
) -> Vec<(usize, (f32, f32))> {
    let lang = d.config.lang;
    let (words, word) = (words(lang), |key| checklist::word(lang, key));
    let accent = accent_of(&d.config);
    let on = p.on == item;
    let card = if used {
        paint::mix(pal().card, accent, 0.14)
    } else {
        pal().card
    };
    if on {
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, accent);
        let t = 3.0 * k;
        let back = paint::mix(card, pal().white, 0.07);
        c.rounded(r[0] + t, r[1] + t, r[2] - t, r[3] - t, 7.0 * k, back);
    } else {
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, card);
    }
    if used {
        let edge = [
            r[0] + 8.0 * k,
            r[1] + 14.0 * k,
            r[0] + 13.0 * k,
            r[3] - 14.0 * k,
        ];
        feature_stripe(c, edge, accent);
    }
    let cy = (r[1] + r[3]) / 2.0;
    let mut end = r[2] - 12.0 * k;
    let mut out = Vec::new();
    // Its buttons, the last one outermost.
    if matches!(item, Line::Profile(_) | Line::Copy(_)) {
        let f = paint::font(15.0 * k, 600);
        for (i, &does) in item.does(profile::id()).iter().enumerate().rev() {
            let sure = p.armed(item, does);
            let t = match does {
                Does::Restore if sure => words.press_again,
                Does::Restore => words.set_restore,
                Does::Delete if sure => word("@saves_sure"),
                Does::Delete => checklist::text(lang, "@own_profile_drop").0,
                Does::Rename => word("@saves_rename"),
                _ => word("@saves_use"),
            };
            let (x0, half) = (end - c.width(t, f) - 28.0 * k, 16.0 * k);
            let (back, front) = if on && p.button == i {
                (accent, gui::on(accent))
            } else {
                (pal().track, pal().white)
            };
            c.rounded(x0, cy - half, end, cy + half, half, back);
            c.text(x0 + 14.0 * k, small_top(cy, f), t, f, front);
            out.push((i, (x0, end)));
            end = x0 - 8.0 * k;
        }
    } else if item == Line::Now {
        let (t, rgb) = match copies::newest() {
            Some(at) => {
                let when = when_text(at, 0, lang);
                (word("@copy_last").replace("{}", &when), pal().white)
            }
            None => (words.backup_none.to_owned(), pal().muted),
        };
        let f = paint::font(16.0 * k, 600);
        end -= 6.0 * k;
        c.text_right(end, small_top(cy, f), &t, f, rgb);
        end -= c.width(&t, f) + 8.0 * k;
    }
    let (name, about) = told(d, p, item, names);
    let x = r[0] + if used { 26.0 } else { 18.0 } * k;
    let room = end - x - 10.0 * k;
    let name_f = paint::font(19.0 * k, 600);
    // (That it is in use, in a pill after its name.)
    let pill_f = paint::font(13.0 * k, 700);
    let pill = word("@saves_now");
    let wide = if used {
        c.width(pill, pill_f) + 32.0 * k
    } else {
        0.0
    };
    let name = c.fitted(&name, name_f, room - wide);
    let name_cy = cy - 13.0 * k;
    c.text(x, small_top(name_cy, name_f), &name, name_f, pal().white);
    if used {
        let x0 = x + c.width(&name, name_f) + 12.0 * k;
        let half = 9.5 * k;
        let x1 = x0 + wide - 12.0 * k;
        c.rounded(x0, name_cy - half, x1, name_cy + half, half, accent);
        let rgb = gui::on(accent);
        c.text(x0 + 10.0 * k, small_top(name_cy, pill_f), pill, pill_f, rgb);
    }
    let (t, f) = gear_fit(c, &about, paint::font(15.0 * k, 400), room);
    c.text(x, small_top(cy + 10.0 * k, f), &t, f, pal().muted);
    out
}

/// For the tests: the chosen line, its button, and what is told.
#[cfg(test)]
impl Page {
    pub(super) fn is(&self) -> (Line, usize, Option<Said>) {
        (self.on, self.button, self.said)
    }

    pub(super) fn at_item(on: Line, button: usize) -> Page {
        Page {
            on,
            button,
            ..Page::new()
        }
    }

    pub(super) fn say(mut self, said: Said) -> Page {
        self.said = Some(said);
        self
    }

    pub(super) fn asks(&self) -> bool {
        self.sure.is_some()
    }
}

/// The middle of a line's left end and of its first button, as painted.
#[cfg(test)]
pub(super) fn spots(of: Line) -> ((f32, f32), (f32, f32)) {
    let spots = SPOTS.lock().unwrap();
    let at = |button: Option<usize>| {
        let s = spots.iter().find(|s| (s.1, s.2) == (of, button));
        let r = s.expect("painted").0;
        let x = button.map_or(r[0] + 5.0, |_| (r[0] + r[2]) / 2.0);
        (x, (r[1] + r[3]) / 2.0)
    };
    (at(None), at(Some(0)))
}
