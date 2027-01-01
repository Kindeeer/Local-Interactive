//! The page of the settings where the buttons are changed: the keyboard's
//! and the pad's, by where they are pressed.

use std::sync::{Mutex, PoisonError};
use std::time::Instant;

use super::binds::{self, ACTS, Act, Button, COUNT, OWN, Place};
use super::*;

/// The page as it stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Page {
    /// The pad's buttons, else the keyboard's.
    pad: bool,
    /// Which of [`kinds`]; after them, the button that puts all back.
    kind: usize,
    /// Which of its lines is chosen; None: the kinds are gone through.
    line: Option<usize>,
    /// How far the lines are scrolled, in units.
    scroll: u16,
    /// What was just changed, told until something is pressed.
    said: Option<Said>,
    /// Putting all back waits for a second press, until then.
    sure: Option<Instant>,
}

/// An action got a button, and the other one of its place what it had.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Said {
    act: usize,
    other: usize,
}

/// Where buttons are pressed, as the page has them one under the other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
    /// What opens the menu.
    All,
    At(Place),
    /// The mouse on the map: told only.
    Mouse,
}

fn kinds(pad: bool) -> [Kind; 5] {
    [
        Kind::All,
        Kind::At(Place::Menu),
        Kind::At(Place::Map),
        Kind::At(Place::Game),
        if pad {
            Kind::At(Place::Typing)
        } else {
            Kind::Mouse
        },
    ]
}

impl Kind {
    fn word(self) -> &'static str {
        match self {
            Kind::All => "@b_all",
            Kind::At(place) => place_word(place),
            Kind::Mouse => "@b_mouse",
        }
    }
}

fn place_word(place: Place) -> &'static str {
    match place {
        Place::Menu => "@b_in_menu",
        Place::Map => "@b_in_map",
        Place::Game => "@b_in_game",
        Place::Typing => "@b_typing",
    }
}

/// A line of a kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Line {
    /// What opens the menu: a key, or buttons held together.
    Opens,
    Act(usize),
    /// What is always the same: what it is called, and what it is on.
    Fixed(&'static str, Always),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Always {
    Choose,
    Confirm,
    Back,
    Stick,
    Opener,
    /// The game's own.
    Game,
    Mouse,
}

fn lines(pad: bool, kind: Kind) -> Vec<Line> {
    let place = match kind {
        Kind::All => return vec![Line::Opens],
        Kind::Mouse => {
            return ["@b_drag", "@b_wheel", "@b_click", "@b_right"]
                .map(|word| Line::Fixed(word, Always::Mouse))
                .to_vec();
        }
        Kind::At(place) => place,
    };
    let can = |a: &Act| a.place == place && if pad { a.on_pad } else { a.on_keys };
    let mut all: Vec<Line> = (0..COUNT)
        .filter(|&i| can(&ACTS[i]))
        .map(Line::Act)
        .collect();
    all.extend(match place {
        Place::Menu => vec![
            Line::Fixed("@b_choose", Always::Choose),
            Line::Fixed("@b_confirm", Always::Confirm),
            Line::Fixed("@b_back", Always::Back),
        ],
        Place::Map => vec![
            Line::Fixed("@b_move", if pad { Always::Stick } else { Always::Choose }),
            Line::Fixed("@b_leave", Always::Back),
        ],
        Place::Game => vec![
            Line::Fixed("@b_filter", Always::Opener),
            Line::Fixed("@b_route", Always::Game),
        ],
        Place::Typing => vec![
            Line::Fixed("@b_type", Always::Confirm),
            Line::Fixed("@b_close", Always::Back),
        ],
    });
    all
}

/// Whether the pad is a PlayStation one: the one there now, else the one
/// used last.
fn playstation(device: Device) -> bool {
    host().pad_kind().unwrap_or(device == Device::PlayStation)
}

impl Page {
    pub(super) fn new(device: Device) -> Page {
        Page {
            pad: device != Device::Keys,
            kind: 0,
            line: None,
            scroll: 0,
            said: None,
            sure: None,
        }
    }

    fn lines(&self) -> Vec<Line> {
        let kind = kinds(self.pad).get(self.kind).copied();
        kind.map_or(Vec::new(), |kind| lines(self.pad, kind))
    }

    /// The line chosen.
    pub(super) fn chosen(&self) -> Option<LineIs> {
        Some(match *self.lines().get(self.line?)? {
            Line::Opens => LineIs::Opens,
            Line::Act(i) => LineIs::Act(i),
            Line::Fixed(..) => LineIs::Fixed,
        })
    }

    fn go_to_kind(&mut self, kind: usize) {
        if self.kind != kind {
            (self.kind, self.scroll) = (kind, 0);
        }
        self.sure = None;
    }

    fn turn(&mut self, pad: bool) {
        *self = Page {
            pad,
            line: None,
            ..*self
        };
        (self.scroll, self.sure) = (0, None);
    }

    /// The chosen line is in sight.
    fn follow(&mut self, view: f32) {
        let m = Measures::of(self, view);
        if let Some(i) = self.line {
            let top = i as f32 * m.step;
            let scroll = f32::from(self.scroll).clamp((top + m.step - m.room).min(top), top);
            self.scroll = scroll.clamp(0.0, m.far()).ceil() as u16;
        }
    }

    pub(super) fn wheel(&mut self, by: f32, view: f32) {
        let far = Measures::of(self, view).far();
        self.scroll = (f32::from(self.scroll) + by).clamp(0.0, far).ceil() as u16;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LineIs {
    Opens,
    Act(usize),
    Fixed,
}

/// Where the lines are, in units from the top of the settings' room.
const TABS: f32 = 38.0;
const BODY: f32 = 94.0;

struct Measures {
    step: f32,
    /// How high what shows of them is, and all of them.
    room: f32,
    all: f32,
}

impl Measures {
    fn of(p: &Page, view: f32) -> Measures {
        let n = p.lines().len();
        let room = (view - BODY).max(100.0);
        let step = (room / n.max(1) as f32).clamp(50.0, 62.0);
        Measures {
            step,
            room,
            all: n as f32 * step,
        }
    }

    fn far(&self) -> f32 {
        (self.all - self.room).max(0.0)
    }
}

/// Changes the buttons and writes what is another now.
fn change(to: binds::Binds, more: Option<(&str, String)>, also: impl FnOnce(&mut Config)) {
    let mut set = to.lines(&config().binds);
    set.extend(more.map(|(n, v)| (n.to_owned(), v)));
    let set: Vec<(&str, &str)> = set.iter().map(|(n, v)| (&n[..], &v[..])).collect();
    change_settings(
        |c| {
            c.binds = to;
            also(c);
        },
        &set,
    );
}

/// Whether `button` may be put on the action `i` now.
pub(super) fn can(i: usize, button: Button) -> bool {
    let c = config();
    let taken = match button {
        Button::Key(vk, mods) => {
            c.key == Some(vk) && c.key_mods == mods || c.reveal_key == Some(vk)
        }
        Button::Pad(_) => false,
    };
    !taken && binds::may(ACTS[i].place, button)
}

/// The action `i` is on `button` now, and another one of its place on what
/// it had.
pub(super) fn put(b: &mut Board, i: usize, button: Button) {
    let mut all = config().binds;
    let other = all.swap(i, button);
    change(all, None, |_| {});
    if let Some(p) = b.settings.as_mut().and_then(|s| s.binds.as_mut()) {
        p.said = other.map(|other| Said { act: i, other });
    }
}

/// The chosen line as it was at first.
fn put_back(b: &mut Board, p: &Page) {
    match p.chosen() {
        Some(LineIs::Opens) => settings_default(if p.pad { Row::Pad } else { Row::Key }),
        // (Not where the menu is opened with it now.)
        Some(LineIs::Act(i)) => {
            let own = OWN.of(i, p.pad);
            if own.none() || can(i, own) {
                put(b, i, own);
            }
        }
        _ => {}
    }
}

/// All of the keyboard's, or of the pad's, as they were at first.
fn put_all_back(pad: bool) {
    let mut all = config().binds;
    if pad {
        all.pad = OWN.pad;
        change(all, Some(("pad_button", "on".into())), |c| {
            c.pad_open = PadOpen::Guide;
        });
    } else {
        all.key = OWN.key;
        let key = host().default_key();
        change(all, Some(("key", key_text(key, 0))), |c| {
            (c.key, c.key_mods) = (Some(key), 0);
        });
    }
}

/// What is chosen is pressed.
fn choose(b: &mut Board, mut p: Page) {
    let now = Instant::now();
    let kinds = kinds(p.pad).len();
    match p.chosen() {
        None if p.kind < kinds => p.line = Some(0),
        None => {
            if p.sure
                .is_some_and(|at| at.elapsed() < Duration::from_secs(5))
            {
                p.sure = None;
                put_all_back(p.pad);
            } else {
                p.sure = Some(now);
            }
        }
        Some(LineIs::Fixed) => {}
        Some(LineIs::Opens) => {
            let wait = if p.pad {
                Capture::Pad {
                    armed: false,
                    held: 0,
                    since: now,
                    started: now,
                }
            } else {
                Capture::Key
            };
            return wait_for(b, wait);
        }
        Some(LineIs::Act(act)) => {
            return wait_for(
                b,
                Capture::Act {
                    act,
                    pad: p.pad,
                    armed: false,
                    started: now,
                },
            );
        }
    }
    keep(b, p);
}

fn keep(b: &mut Board, mut p: Page) {
    p.follow(b.layout().view);
    if let Some(s) = b.settings.as_mut() {
        s.binds = Some(p);
    }
}

/// The page's input; false: back to the settings.
pub(super) fn input(b: &mut Board, mut p: Page, acts: u32, pressed: u32) -> bool {
    if p.said.take().is_some() && pressed != 0 {
        keep(b, p);
        return true;
    }
    if pressed & NAV_BACK != 0 {
        if p.line.take().is_none() {
            return false;
        }
        keep(b, p);
        return true;
    }
    for (nav, pad) in [(NAV_PAGE_UP, false), (NAV_PAGE_DOWN, true)] {
        if pressed & nav != 0 && p.pad != pad {
            p.turn(pad);
        }
    }
    let kinds = kinds(p.pad).len();
    let steps = i32::from(acts & NAV_DOWN != 0) - i32::from(acts & NAV_UP != 0);
    match p.line {
        None => {
            let to = p.kind.saturating_add_signed(steps as isize).min(kinds);
            p.go_to_kind(to);
            if acts & NAV_RIGHT != 0 && p.kind < kinds {
                p.line = Some(0);
            }
        }
        Some(i) => {
            let last = p.lines().len().saturating_sub(1);
            p.line = Some(i.saturating_add_signed(steps as isize).min(last));
            if acts & NAV_LEFT != 0 {
                p.line = None;
            } else if pressed & NAV_RIGHT != 0 && p.pad && p.chosen() == Some(LineIs::Opens) {
                settings_step(Row::Pad, true);
            }
        }
    }
    keep(b, p);
    if pressed & NAV_SEARCH != 0 {
        put_back(b, &p);
    } else if pressed & NAV_CONFIRM != 0 {
        choose(b, p);
    }
    true
}

/// What the mouse finds on the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Spot {
    Tab(bool),
    Kind(usize),
    Line(usize),
    /// Beside the chosen line's button: as it was at first; the next of what
    /// opens the menu on the pad.
    Default,
    Next,
}

/// Where they are on the page: left, top, right, bottom, in its units.
static SPOTS: Mutex<Vec<(Spot, [f32; 4])>> = Mutex::new(Vec::new());

/// The mouse at `(x, y)` on the page, in its units: whether it is to be
/// shown again.
pub(super) fn pointer(b: &mut Board, mut p: Page, x: f32, y: f32, click: bool) -> bool {
    if click && p.said.take().is_some() {
        keep(b, p);
        return true;
    }
    let spot = {
        let spots = SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let on = |r: &[f32; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
        // (The last one drawn is on top.)
        spots.iter().rev().find(|s| on(&s.1)).map(|s| s.0)
    };
    let was = p;
    match spot {
        None => return false,
        Some(Spot::Tab(pad)) if click && p.pad != pad => p.turn(pad),
        // (The kinds change by a click only: on the way to the lines the
        // mouse goes over others.)
        Some(Spot::Kind(i)) if click => {
            p.go_to_kind(i);
            p.line = None;
            if i == kinds(p.pad).len() {
                press(b, Press::Confirm);
                choose(b, p);
                return true;
            }
        }
        Some(Spot::Line(i)) => {
            p.line = Some(i);
            if click {
                press(b, Press::Confirm);
                choose(b, p);
                return true;
            }
        }
        Some(Spot::Default) if click => {
            press(b, Press::Search);
            put_back(b, &p);
            return true;
        }
        Some(Spot::Next) if click => settings_step(Row::Pad, true),
        _ => {}
    }
    if let Some(s) = b.settings.as_mut() {
        s.binds = Some(p);
    }
    click || p != was
}

/// How a button is told where it has none.
const NOWHERE: &str = "–";

fn drawn_on(c: &Config, i: usize, pad: bool, ps: bool) -> Vec<Glyph> {
    c.binds.of(i, pad).glyph(ps).into_iter().collect()
}

/// What a line that is always the same is on.
fn always(d: &BoardData, word: &str, on: Always, pad: bool, ps: bool) -> Vec<Glyph> {
    let key = |k: &str| Glyph::Key(k.into());
    let stick = Glyph::Shoulder(if ps { "L" } else { "LS" });
    match (on, pad) {
        (Always::Choose, true) => vec![Glyph::Dpad(ps)],
        (Always::Choose, false) => ["↑", "↓", "←", "→"].map(key).to_vec(),
        (Always::Confirm, true) => vec![pad_glyph(0x1000, ps)],
        (Always::Confirm, false) => vec![key("Enter"), key("Space")],
        (Always::Back, true) => vec![pad_glyph(0x2000, ps)],
        (Always::Back, false) => vec![key("Esc")],
        (Always::Stick, _) => vec![stick, Glyph::Shoulder(if ps { "R" } else { "RS" })],
        (Always::Opener, _) => {
            let device = match (pad, ps) {
                (false, _) => Device::Keys,
                (true, true) => Device::PlayStation,
                (true, false) => Device::Xbox,
            };
            map_page::opener(&d.config, device)
        }
        (Always::Game, true) => vec![pad_glyph(0x1000, ps)],
        (Always::Game, false) => Vec::new(),
        (Always::Mouse, _) if word == "@b_right" => vec![Glyph::Mouse],
        (Always::Mouse, _) => vec![Glyph::Mouse],
    }
}

/// The page, on `c` (the list's room, at `top` of the page).
pub(super) fn paint(
    c: &mut paint::Canvas,
    d: &BoardData,
    s: &Settings,
    p: &Page,
    top: f32,
    k: f32,
) -> Option<()> {
    let lang = d.config.lang;
    let word = |key| checklist::word(lang, key);
    let accent = accent_of(&d.config);
    let dark = crate::gui::on(accent);
    let ps = playstation(d.device);
    let (w, view) = (c.w as f32, c.h as f32 / k);
    let mut spots: Vec<(Spot, [f32; 4])> = Vec::new();
    // (From the canvas' pixels to the page's units.)
    let on_page = |r: [f32; 4]| {
        [
            r[0] / k + PAD,
            (r[1].max(0.0) + top) / k,
            r[2] / k + PAD,
            (r[3].min(view * k) + top) / k,
        ]
    };
    // Where this is.
    let f = paint::font(15.0 * k, 600);
    let (t, cy) = (words(lang).settings.to_uppercase(), 17.0 * k);
    c.text(4.0 * k, small_top(cy, f), &t, f, pal().muted);
    let mut x = 4.0 * k + c.width(&t, f) + 9.0 * k;
    c.text(x, small_top(cy, f), "›", f, pal().muted);
    x += c.width("›", f) + 9.0 * k;
    let title = checklist::text(lang, "@binds").0.to_uppercase();
    let bold = paint::font(15.0 * k, 700);
    c.text(x, small_top(cy, bold), &title, bold, accent);

    // The keyboard's, the pad's.
    let f = paint::font(18.0 * k, 600);
    let (y0, y1) = (TABS * k, (TABS + 42.0) * k);
    let mut x = 0.0;
    for (pad, key) in [(false, "@b_keys"), (true, "@b_pad")] {
        let on = p.pad == pad;
        let wide = c.width(word(key), f) + 46.0 * k;
        let (back, front) = if on {
            (accent, dark)
        } else {
            (pal().card, pal().muted)
        };
        c.rounded(x, y0, x + wide, y1, 10.0 * k, back);
        let middle = (y0 + y1) / 2.0;
        c.text(x + 23.0 * k, small_top(middle, f), word(key), f, front);
        spots.push((Spot::Tab(pad), on_page([x, y0, x + wide, y1])));
        x += wide + 10.0 * k;
    }
    if p.pad {
        let f = paint::font(16.0 * k, 400);
        let bold = paint::font(16.0 * k, 600);
        let cy = (y0 + y1) / 2.0;
        match host().pad_kind() {
            Some(ps) => {
                let name = if ps { "PlayStation" } else { "Xbox" };
                let start = w - c.width(name, bold);
                c.text(start, small_top(cy, bold), name, bold, pal().white);
                let t = c.fitted(word("@b_found"), f, start - x - 8.0 * k);
                c.text_right(start - 7.0 * k, small_top(cy, f), &t, f, pal().muted);
            }
            None => {
                let t = c.fitted(word("@b_no_pad"), f, w - x);
                c.text_right(w, small_top(cy, f), &t, f, pal().muted);
            }
        }
    }

    // Where they are pressed, one under the other.
    let left_w = (w * 0.27).clamp(230.0 * k, 330.0 * k);
    let room = view - BODY;
    let all = kinds(p.pad);
    let reset_h = 46.0;
    let step = ((room - reset_h - 16.0) / all.len() as f32).clamp(44.0, 71.0);
    let name_f = paint::font(18.0 * k, 600);
    let small_f = paint::font(14.0 * k, 400);
    for (i, kind) in all.iter().enumerate() {
        let (name, about) = checklist::text(lang, kind.word());
        let y = (BODY + i as f32 * step) * k;
        let r = [0.0, y, left_w, y + (step - 6.0) * k];
        let on = p.kind == i;
        if on && p.line.is_none() {
            c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, accent);
            let t = 3.0 * k;
            let back = paint::mix(pal().card, accent, 0.14);
            c.rounded(r[0] + t, r[1] + t, r[2] - t, r[3] - t, 7.0 * k, back);
        } else if on {
            c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, accent);
            let back = paint::mix(pal().card, accent, 0.14);
            c.rounded(r[0] + 5.0 * k, r[1], r[2], r[3], 7.0 * k, back);
        } else {
            c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, pal().card);
        }
        let middle = (r[1] + r[3]) / 2.0;
        let x = 20.0 * k;
        let (t, f) = gear_fit(c, name, name_f, left_w - x - 10.0 * k);
        if step >= 56.0 {
            c.text(x, small_top(middle - 11.0 * k, f), &t, f, pal().white);
            let (t, f) = gear_fit(c, about, small_f, left_w - x - 10.0 * k);
            c.text(x, small_top(middle + 13.0 * k, f), &t, f, pal().muted);
        } else {
            c.text(x, small_top(middle, f), &t, f, pal().white);
        }
        spots.push((Spot::Kind(i), on_page(r)));
    }
    // All of them back.
    {
        let y = (BODY + all.len() as f32 * step + 12.0) * k;
        let r = [0.0, y, left_w, y + reset_h * k];
        let on = p.kind == all.len();
        let line = if on { accent } else { pal().track };
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, line);
        let t = if on { 3.0 } else { 2.0 } * k;
        let back = if on { pal().card } else { pal().page };
        c.rounded(r[0] + t, r[1] + t, r[2] - t, r[3] - t, 7.0 * k, back);
        let sure = p
            .sure
            .is_some_and(|at| at.elapsed() < Duration::from_secs(5));
        let (t, rgb) = if sure && on {
            (word("@b_sure"), accent)
        } else {
            (word("@b_reset"), pal().white)
        };
        let (t, f) = gear_fit(c, t, paint::font(17.0 * k, 600), left_w - 20.0 * k);
        let x = (left_w - c.width(&t, f)) / 2.0;
        c.text(x, small_top((r[1] + r[3]) / 2.0, f), &t, f, rgb);
        spots.push((Spot::Kind(all.len()), on_page(r)));
    }

    // The lines of the one chosen, on their own canvas (they may scroll).
    let x0 = left_w + 16.0 * k;
    let m = Measures::of(p, view);
    let mut list = paint::Canvas::new((w - x0) as u32, (m.room * k) as u32)?;
    list.fill(pal().page);
    list.copy(c, x0, BODY * k);
    let scroll = f32::from(p.scroll).min(m.far());
    for (i, line) in p.lines().iter().enumerate() {
        let y = (i as f32 * m.step - scroll) * k;
        let h = (m.step - 5.0) * k;
        if y + h <= 0.0 || y >= list.h as f32 {
            continue;
        }
        let on = p.line == Some(i);
        let r = [0.0, y, list.w as f32, y + h];
        paint_line(&mut list, d, s, p, *line, r, (on, ps), k, &mut |spot, r| {
            let at = [
                r[0] + x0,
                r[1].max(0.0) + BODY * k,
                r[2] + x0,
                r[3] + BODY * k,
            ];
            spots.push((spot.unwrap_or(Spot::Line(i)), on_page(at)));
        })?;
    }
    c.paste(x0, BODY * k, &mut list);
    if m.far() > 0.0 {
        let (long, at) = (m.room * m.room / m.all, m.room * scroll / m.all);
        let (x, y) = (w - 3.0 * k, (BODY + at) * k);
        c.rounded(x, y, x + 3.0 * k, y + long * k, 1.5 * k, pal().subtle);
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    match (s.capture, p.said) {
        (Some(Capture::Act { act, pad, .. }), _) => {
            paint_wait(c, d, (act, pad, ps), s.refused, k)?;
        }
        (None, Some(said)) => paint_said(c, d, said, (p.pad, ps), k)?,
        _ => {}
    }
    Some(())
}

/// A line of the list, in `r`; what the mouse finds of it goes to `spot`
/// (None: the line itself).
/// With what the page's key goes to another mod that has it too: the page
/// takes it only with just its own modifiers held, and the others look only
/// at the key. None for a key of more than one.
fn shared(c: &Config) -> Option<String> {
    let key = c.key.filter(|_| c.key_mods == 0)?;
    Some(checklist::word(c.lang, "@key_others").replace("{}", &key_text(key, MOD_SHIFT)))
}

#[allow(clippy::too_many_arguments)]
fn paint_line(
    c: &mut paint::Canvas,
    d: &BoardData,
    s: &Settings,
    p: &Page,
    line: Line,
    r: [f32; 4],
    (on, ps): (bool, bool),
    k: f32,
    spot: &mut dyn FnMut(Option<Spot>, [f32; 4]),
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let fixed = matches!(line, Line::Fixed(..));
    let back = if on {
        paint::mix(pal().card, accent, 0.14)
    } else if fixed {
        paint::mix(pal().card, pal().page, 0.45)
    } else {
        pal().card
    };
    if on {
        let ring = if fixed { pal().track } else { accent };
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, ring);
        let t = 3.0 * k;
        c.rounded(r[0] + t, r[1] + t, r[2] - t, r[3] - t, 7.0 * k, back);
    } else {
        c.rounded(r[0], r[1], r[2], r[3], 9.0 * k, back);
    }
    spot(None, r);
    let cy = (r[1] + r[3]) / 2.0;
    let right = r[2] - 22.0 * k;
    let words = words(lang);
    let (name, about) = match line {
        Line::Opens if p.pad => (words.set_pad, checklist::word(lang, "@w_pad")),
        Line::Opens => (words.set_key, words.set_key_detail),
        Line::Act(i) => checklist::text(lang, ACTS[i].word),
        Line::Fixed(word, _) => checklist::text(lang, word),
    };
    // (Which of the two mods opens with a key both have is settled there.)
    let others = (line == Line::Opens && !p.pad)
        .then(|| shared(&d.config))
        .flatten()
        .map(|more| {
            let stop = match lang {
                Lang::Ja | Lang::ZhHans | Lang::ZhHant => "。",
                _ => ". ",
            };
            format!("{about}{stop}{more}")
        });
    let mut about = others.as_deref().unwrap_or(about);
    let mut left;
    match line {
        Line::Opens => {
            let waits = matches!(s.capture, Some(Capture::Key | Capture::Pad { .. }));
            let row = if p.pad { Row::Pad } else { Row::Key };
            let mut end = right;
            if p.pad && !waits {
                // (The next: the pad's own button, or none.)
                let f = paint::font(22.0 * k, 600);
                c.text_right(right, cy - 18.5 * k, "›", f, pal().muted);
                end -= 22.0 * k;
            }
            if p.pad && waits {
                about = words.pad_cancel;
            }
            // (What the pad's buttons are drawn as goes by the pad there.)
            left = key_or_pad(c, d, s, row, waits, back, (end, cy), k)?;
            if p.pad && !waits {
                spot(Some(Spot::Next), [left, r[1], r[2], r[3]]);
            }
        }
        Line::Act(i) => {
            let on_it = drawn_on(&d.config, i, p.pad, ps);
            if on_it.is_empty() {
                let f = paint::font(18.0 * k, 600);
                c.text_right(right, small_top(cy, f), NOWHERE, f, pal().muted);
                left = right - c.width(NOWHERE, f);
            } else {
                left = glyphs_right(c, &on_it, " ", right, cy, k)?;
            }
        }
        Line::Fixed(word, always_on) => {
            let f = paint::font(14.0 * k, 400);
            let t = checklist::word(
                lang,
                if always_on == Always::Game {
                    "@b_games"
                } else {
                    "@b_always"
                },
            );
            c.text_right(right, small_top(cy, f), t, f, pal().subtle);
            let x = right - c.width(t, f) - 14.0 * k;
            c.lock(x, cy, 15.0 * k, pal().subtle, back);
            left = x - 16.0 * k;
            let on_it = always(d, word, always_on, p.pad, ps);
            if !on_it.is_empty() {
                left = glyphs_right(c, &on_it, " ", left, cy, k)?;
            }
        }
    }
    // As it was at first, where it is another now.
    let other = match line {
        Line::Act(i) => d.config.binds.of(i, p.pad) != OWN.of(i, p.pad),
        Line::Opens if p.pad => d.config.pad_open != PadOpen::Guide,
        Line::Opens => (d.config.key, d.config.key_mods) != (Some(host().default_key()), 0),
        Line::Fixed(..) => false,
    };
    if on && other && s.capture.is_none() {
        let f = paint::font(15.0 * k, 600);
        let g = (d.device != Device::Keys)
            .then(|| glyphs(d.device, &d.config).search.into_iter().next())
            .flatten();
        let gw = match &g {
            Some(g) => {
                glyph(&mut paint::Canvas::new(1, 1)?, g, -1000.0, -1000.0, k * 0.8) + 7.0 * k
            }
            None => 0.0,
        };
        let (x1, half) = (left - 16.0 * k, 15.0 * k);
        let x0 = x1 - c.width(words.default, f) - gw - 24.0 * k;
        c.rounded(x0, cy - half, x1, cy + half, half, pal().pill);
        if let Some(g) = &g {
            glyph(c, g, x0 + 8.0 * k, cy, k * 0.8);
        }
        c.text(
            x0 + 12.0 * k + gw,
            small_top(cy, f),
            words.default,
            f,
            pal().muted,
        );
        spot(Some(Spot::Default), [x0, cy - half, x1, cy + half]);
        left = x0;
    }
    let (x, room) = (22.0 * k, left - 40.0 * k);
    let name_rgb = if fixed { pal().muted } else { pal().white };
    let (t, f) = gear_fit(c, name, paint::font(19.0 * k, 600), room);
    if about.is_empty() {
        c.text(x, small_top(cy, f), &t, f, name_rgb);
        return Some(());
    }
    c.text(x, small_top(cy - 10.5 * k, f), &t, f, name_rgb);
    let (t, f) = gear_fit(c, about, paint::font(15.0 * k, 400), room);
    let rgb = if fixed { pal().subtle } else { pal().muted };
    c.text(x, small_top(cy + 12.0 * k, f), &t, f, rgb);
    Some(())
}

/// A card in the middle of `c`, all else darker: `high` units, `about` its
/// first word small, `name` under it large. Where its left, top and right
/// are, and where what follows starts.
fn card(
    c: &mut paint::Canvas,
    (about, name): (&str, &str),
    high: f32,
    accent: paint::Rgb,
    k: f32,
) -> [f32; 4] {
    // (Into the page's own colour: it has no edge around it.)
    let page = pal().page;
    for px in c.words() {
        let part = |by: u32, to: u8| (((*px >> by & 0xff) * 70 + u32::from(to) * 186) >> 8) << by;
        *px = *px & 0xff00_0000 | part(16, page[0]) | part(8, page[1]) | part(0, page[2]);
    }
    let (w, h) = (c.w as f32, c.h as f32);
    let wide = (640.0 * k).min(w - 20.0 * k);
    let high = (high * k).min(h - 4.0 * k);
    let (x0, y0) = ((w - wide) / 2.0, (h - high) / 2.0);
    c.rounded(x0, y0, x0 + wide, y0 + high, 18.0 * k, accent);
    let t = 2.0 * k;
    c.rounded(
        x0 + t,
        y0 + t,
        x0 + wide - t,
        y0 + high - t,
        16.0 * k,
        pal().card,
    );
    let mut middle = |t: &str, f: paint::Font, cy: f32, rgb| {
        let (t, f) = gear_fit(c, t, f, wide - 40.0 * k);
        let x = x0 + (wide - c.width(&t, f)) / 2.0;
        c.text(x, small_top(cy, f), &t, f, rgb);
    };
    let about = about.to_uppercase();
    middle(&about, paint::font(16.0 * k, 700), y0 + 38.0 * k, accent);
    middle(name, paint::font(30.0 * k, 600), y0 + 78.0 * k, pal().white);
    [x0, y0, x0 + wide, y0 + 110.0 * k]
}

/// What waits to be pressed for the action `act`.
fn paint_wait(
    c: &mut paint::Canvas,
    d: &BoardData,
    (act, pad, ps): (usize, bool, bool),
    refused: bool,
    k: f32,
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let a = &ACTS[act];
    let place = checklist::text(lang, place_word(a.place)).0;
    let name = checklist::text(lang, a.word).0;
    let [x0, _, x1, y] = card(c, (place, name), 270.0, accent, k);
    let was = drawn_on(&d.config, act, pad, ps);
    // What it is on, and what it will be on.
    let f = paint::font(24.0 * k, 600);
    let cy = y + 28.0 * k;
    let middle = (x0 + x1) / 2.0;
    let half = c.width("→", f) / 2.0;
    c.text(middle - half, small_top(cy, f), "→", f, pal().muted);
    if was.is_empty() {
        c.text_right(middle - 34.0 * k, small_top(cy, f), NOWHERE, f, pal().muted);
    } else {
        glyphs_right(c, &was, " ", middle - 34.0 * k, cy, k * 1.2)?;
    }
    let (qx, r) = (middle + 52.0 * k, 18.0 * k);
    c.ring(qx, cy, r, 2.0 * k, accent);
    let qf = paint::font(20.0 * k, 700);
    let half = c.width("?", qf) / 2.0;
    c.text(qx - half, small_top(cy, qf), "?", qf, accent);
    let (t, rgb) = match (refused, pad) {
        (true, _) => (
            checklist::word(lang, "@b_refused"),
            crate::gui::word([0xff, 0x8a, 0x80]),
        ),
        (_, true) => (checklist::word(lang, "@b_press"), pal().white),
        (_, false) => (words(lang).press_key, pal().white),
    };
    let (t, f) = gear_fit(c, t, paint::font(18.0 * k, 400), x1 - x0 - 40.0 * k);
    let half = c.width(&t, f) / 2.0;
    c.text(middle - half, small_top(cy + 54.0 * k, f), &t, f, rgb);
    // How to leave it: the pad's own way too.
    let mut out = vec![Glyph::Key("Esc".into())];
    if pad || d.device != Device::Keys {
        out.insert(0, pad_glyph(0x2000, ps));
    }
    let word = words(lang).cancel;
    let wide = prompt_width(c, &out, word, k * 0.9);
    let cy = cy + 98.0 * k;
    prompt(c, &out, word, middle - wide / 2.0, cy, k * 0.9, pal().muted);
    Some(())
}

/// Two that changed places: what each is on now.
fn paint_said(
    c: &mut paint::Canvas,
    d: &BoardData,
    said: Said,
    (pad, ps): (bool, bool),
    k: f32,
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let place = checklist::text(lang, place_word(ACTS[said.act].place)).0;
    let [x0, _, x1, y] = card(
        c,
        (place, checklist::word(lang, "@b_swapped")),
        250.0,
        accent,
        k,
    );
    let f = paint::font(20.0 * k, 600);
    for (i, act) in [said.act, said.other].into_iter().enumerate() {
        let cy = y + (28.0 + 50.0 * i as f32) * k;
        let on = drawn_on(&d.config, act, pad, ps);
        let end = x0 + 170.0 * k;
        if on.is_empty() {
            c.text_right(end, small_top(cy, f), NOWHERE, f, pal().muted);
        } else {
            glyphs_right(c, &on, " ", end, cy, k * 1.1)?;
        }
        let name = checklist::text(lang, ACTS[act].word).0;
        let (t, f) = gear_fit(c, name, f, x1 - end - 40.0 * k);
        c.text(end + 20.0 * k, small_top(cy, f), &t, f, pal().white);
    }
    Some(())
}

/// What the prompts under the page tell: whether the chosen line can be
/// changed, and put back.
pub(super) fn does(p: &Page) -> (bool, bool) {
    match p.chosen() {
        None => (true, false),
        Some(LineIs::Fixed) => (false, false),
        Some(_) => (true, true),
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;

    /// The page's looks to draw: what they are called, the device and the
    /// page itself.
    pub(crate) fn looks() -> Vec<(String, Device, Settings)> {
        let mut out = Vec::new();
        let now = Instant::now();
        for pad in [false, true] {
            let device = if pad {
                Device::PlayStation
            } else {
                Device::Keys
            };
            for kind in 0..=kinds(pad).len() {
                let page = Page {
                    pad,
                    kind,
                    line: (kind < 5).then_some(kind % 2),
                    sure: (kind == 5).then_some(now),
                    ..Page::new(device)
                };
                let set = Settings {
                    binds: Some(page),
                    ..Settings::default()
                };
                let name = format!("{}-{kind}", if pad { "pad" } else { "keys" });
                out.push((name, device, set));
            }
            let act = binds::MAP_GUIDE;
            let other = binds::MAP_MARK;
            let mut page = Page {
                kind: 2,
                line: Some(1),
                ..Page::new(device)
            };
            let wait = Capture::Act {
                act,
                pad,
                armed: true,
                started: now,
            };
            for (name, capture, refused) in [("wait", Some(wait), false), ("no", Some(wait), true)]
            {
                let set = Settings {
                    binds: Some(page),
                    capture,
                    refused,
                    ..Settings::default()
                };
                out.push((format!("{name}-{pad}"), device, set));
            }
            page.said = Some(Said { act, other });
            let set = Settings {
                binds: Some(page),
                ..Settings::default()
            };
            out.push((format!("said-{pad}"), device, set));
        }
        out
    }
}
