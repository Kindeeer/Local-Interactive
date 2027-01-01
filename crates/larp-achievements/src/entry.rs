//! Something typed in a window of its own over the page: the name of a set
//! of the filter, a note about a place. On a keyboard as in the search box,
//! with a pad on the on-screen keyboard.

use super::*;

/// What is typed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum About {
    /// The name of a set of what the map shows now.
    Set,
    /// A note about a place.
    Note(usize),
    /// The name of the profile of this number, or of a new one.
    Profile(Option<u32>),
    /// What the filter over the game's map looks for.
    Kinds,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) about: About,
    pub(crate) text: String,
    /// All of it is selected (Ctrl+A).
    all: bool,
    /// It could not be kept: there are as many as there can be.
    full: bool,
    /// The map was gone into, and is again afterwards.
    on_map: bool,
    /// The page only opened for it, over the game's own map: shut with it,
    /// and what its tab was.
    only: Option<Filter>,
}

/// Where its two buttons are, on the page in units: what keeps it, and what
/// does not.
static BUTTONS: Mutex<[[f32; 4]; 2]> = Mutex::new([[0.0; 4]; 2]);

impl About {
    /// How many characters it has at the most.
    fn most(self) -> usize {
        match self {
            About::Set => own::SET_NAME,
            About::Note(_) => own::NOTE,
            About::Profile(_) => profile::NAME,
            About::Kinds => 40,
        }
    }

    /// What is done with it, as a word of the languages' files.
    pub(crate) fn keeps(self) -> &'static str {
        match self {
            About::Kinds => "@b_search",
            _ => "@save",
        }
    }
}

/// Its window opens.
pub(super) fn open(b: &mut Board, about: About) {
    let text = match about {
        About::Set => String::new(),
        About::Note(place) => own::note(place).unwrap_or_default(),
        About::Profile(of) => of.map(profile::name).unwrap_or_default(),
        About::Kinds => map_page::sought(),
    };
    let on_map = map_focused();
    map::focus(false, false);
    GEAR_FOCUS.store(false, Ordering::Relaxed);
    b.focus = false;
    b.all = false;
    b.more = None;
    b.cursor = text.chars().count();
    b.device = device_now();
    b.keyboard = (b.device != Device::Keys).then(Osk::new);
    b.entry = Some(Entry {
        about,
        text,
        all: false,
        full: false,
        on_map,
        only: None,
    });
}

/// The page opens for `about` alone, over the game's own map, and shuts
/// with it; false: it is open and in use.
pub(crate) fn only(about: About) -> bool {
    {
        let mut b = board();
        if b.open {
            if !crate::only_shows() {
                return false;
            }
            // (It is there already, and is given the keys.)
            b.close();
        }
        let was = std::mem::replace(&mut b.filter, Filter::Map);
        crate::open_page(&mut b, false);
        open(&mut b, about);
        if let Some(e) = b.entry.as_mut() {
            (e.only, e.on_map) = (Some(was), false);
        }
    }
    ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    show_board();
    true
}

fn shut(b: &mut Board) {
    b.keyboard = None;
    b.cursor = usize::MAX;
    let was = b.entry.take();
    if was.as_ref().is_some_and(|e| e.on_map) {
        map::focus(true, false);
    }
    let kinds = was.as_ref().is_some_and(|e| e.about == About::Kinds);
    if let Some(filter) = was.and_then(|e| e.only) {
        b.narrow(filter);
        if !crate::hand_back(b) {
            b.close();
        }
        if kinds {
            map_page::filter_again();
        }
        return;
    }
    b.refresh();
    b.settle(true);
}

/// It is not kept: what was there before stays.
pub(super) fn leave(b: &mut Board) {
    shut(b);
}

/// It is kept: a set without a name is not, and one too many neither.
pub(super) fn done(b: &mut Board) {
    let Some(e) = b.entry.as_mut() else {
        return;
    };
    match e.about {
        About::Set if e.text.trim().is_empty() => return,
        About::Set => {
            if !map::sets::keep_as(&e.text) {
                e.full = true;
                return;
            }
        }
        About::Note(place) => own::set_note(place, &e.text),
        About::Profile(None) => {
            let done = profile::add(&e.text);
            saves_page::made(b, done);
        }
        About::Profile(Some(id)) => profile::rename(id, &e.text),
        About::Kinds => map_page::seek(&e.text),
    }
    shut(b);
}

/// Puts `ch` in where the cursor is (`None`: takes the one before it out);
/// false when nothing changed.
pub(super) fn type_in(b: &mut Board, ch: Option<char>) -> bool {
    let Some(e) = b.entry.as_mut() else {
        return false;
    };
    if std::mem::take(&mut e.all) {
        e.text.clear();
        b.cursor = 0;
        if ch.is_none() {
            return true;
        }
    }
    let mut chars: Vec<char> = e.text.chars().collect();
    let at = b.cursor.min(chars.len());
    match ch {
        None if at == 0 => return false,
        None => {
            chars.remove(at - 1);
            b.cursor = at - 1;
        }
        // A space starts nothing.
        Some(' ') if chars.is_empty() => return false,
        Some(ch) if !ch.is_control() && chars.len() < e.about.most() => {
            chars.insert(at, ch);
            b.cursor = at + 1;
        }
        Some(_) => return false,
    }
    e.text = chars.into_iter().collect();
    e.full = false;
    true
}

/// A character typed on a keyboard.
pub(super) fn char(b: &mut Board, ch: char) -> bool {
    let Some(e) = b.entry.as_mut() else {
        return false;
    };
    // (Escape, Enter and Tab come as characters too.)
    let changed = match ch {
        '\u{1}' => {
            e.all = !e.text.is_empty();
            e.all
        }
        '\u{8}' => type_in(b, None),
        // Ctrl+Backspace: the word before the cursor.
        '\u{7f}' => {
            let before: Vec<char> = e.text.chars().take(b.cursor).collect();
            let word = before.iter().rev();
            let spaces = word.clone().take_while(|c| **c == ' ').count();
            let n = spaces + word.skip(spaces).take_while(|c| **c != ' ').count();
            (0..n.max(1)).fold(false, |any, _| type_in(b, None) || any)
        }
        ch if ch.is_control() => false,
        ch => type_in(b, Some(ch)),
    };
    // (Typed on a keyboard: the pad's is put away.)
    b.keyboard = None;
    changed
}

/// The actions held, as `board_input` takes them.
pub(super) fn input(b: &mut Board, acts: u32, pressed: u32) {
    if b.device == Device::Keys {
        b.keyboard = None;
    } else if b.keyboard.is_none() {
        // (A pad was taken up: what it pressed only opens its keyboard.)
        b.keyboard = Some(Osk::new());
        return;
    }
    if let Some(osk) = b.keyboard {
        keyboard_input(b, osk, acts, pressed);
        return;
    }
    if pressed & NAV_BACK != 0 {
        leave(b);
    } else if pressed & NAV_CONFIRM != 0 {
        done(b);
    } else {
        let len = (b.entry.as_ref()).map_or(0, |e| e.text.chars().count());
        if acts & NAV_LEFT != 0 {
            b.cursor = b.cursor.min(len).saturating_sub(1);
        }
        if acts & NAV_RIGHT != 0 {
            b.cursor = (b.cursor + 1).min(len);
        }
    }
}

/// A click at `(x, y)` of the page, in units.
pub(super) fn click(b: &mut Board, (x, y): (f32, f32)) -> bool {
    let spots = *BUTTONS.lock().unwrap_or_else(PoisonError::into_inner);
    let on = |r: [f32; 4]| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y);
    if on(spots[0]) {
        done(b);
    } else if on(spots[1]) {
        leave(b);
    } else {
        return false;
    }
    true
}

/// Its window, in the middle of `area` (x, y, width and height, in pixels).
pub(super) fn paint(
    c: &mut paint::Canvas,
    d: &BoardData,
    e: &Entry,
    (x0, y0, wide, high): (f32, f32, f32, f32),
    k: f32,
) {
    let (lang, accent) = (d.config.lang, accent_of(&d.config));
    let word = |key: &str| checklist::word(lang, key);
    let w = (760.0 * k).min(wide);
    let m = 24.0 * k;
    let inner = w - 2.0 * m;
    let title_f = paint::font(20.0 * k, 600);
    let small_f = paint::font(15.0 * k, 400);
    let f = paint::font(18.0 * k, 400);
    let title = match e.about {
        About::Set => word("@set_name").to_owned(),
        About::Note(place) => format!("{}: {}", word("@note"), map::place_name(lang, place)),
        About::Profile(None) => word("@own_profile_new").to_owned(),
        About::Profile(_) => word("@own_profile_name").to_owned(),
        About::Kinds => format!("{}: {}", word("@el_filter"), word("@b_search")),
    };
    let at = d.cursor.min(e.text.chars().count());
    let before: String = e.text.chars().take(at).collect();
    let after: String = e.text.chars().skip(at).collect();
    let caret = if e.all { "" } else { "|" };
    let shown = format!("{before}{caret}{after}");
    let lines = map_page::wrapped(c, &shown, f, inner - 28.0 * k, 9);
    let least = if matches!(e.about, About::Note(_)) {
        3
    } else {
        1
    };
    let rows = lines.len().max(least);
    let (step, field) = (26.0 * k, 26.0 * k * rows as f32 + 20.0 * k);
    let h = 20.0 * k + 30.0 * k + 10.0 * k + field + 16.0 * k + 36.0 * k + 20.0 * k;
    let (x, y) = (x0 + (wide - w) / 2.0, y0 + ((high - h) / 2.0).max(0.0));
    let (e1, r) = (1.5 * k, 16.0 * k);
    c.rounded(x - e1, y - e1, x + w + e1, y + h + e1, r + e1, pal().track);
    c.rounded(x, y, x + w, y + h, r, pal().page);
    let mut top = y + 20.0 * k;
    let title = c.fitted(&title, title_f, inner);
    let cy = top + 15.0 * k;
    c.text(x + m, small_top(cy, title_f), &title, title_f, pal().white);
    top += 40.0 * k;
    // What is typed, in a box with the accent's edge.
    let (l, right) = (x + m, x + w - m);
    c.rounded(l, top, right, top + field, 9.0 * k, accent);
    let t = 2.0 * k;
    c.rounded(
        l + t,
        top + t,
        right - t,
        top + field - t,
        7.0 * k,
        pal().card,
    );
    for (i, line) in lines.iter().enumerate() {
        let cy = top + 10.0 * k + step * (i as f32 + 0.5);
        let line = line.trim_end();
        if e.all {
            let tw = c.width(line, f);
            let (a, b) = (cy - 12.0 * k, cy + 12.0 * k);
            c.rounded(l + 11.0 * k, a, l + 17.0 * k + tw, b, 4.0 * k, accent);
        }
        let rgb = if e.all { pal().page } else { pal().white };
        c.text(l + 14.0 * k, small_top(cy, f), line, f, rgb);
    }
    top += field + 16.0 * k;
    // How long it is, or why it is not kept; and its two buttons.
    let cy = top + 18.0 * k;
    let mut spots = [[0.0; 4]; 2];
    let mut end = right;
    let button_f = paint::font(16.0 * k, 600);
    let cancel = welcome::large(words(lang).cancel);
    for (i, (word, back, rgb)) in [
        (word(e.about.keeps()), accent, crate::gui::on(accent)),
        (cancel.as_str(), pal().card, pal().white),
    ]
    .into_iter()
    .enumerate()
    {
        let tw = c.width(word, button_f) + 36.0 * k;
        let left = end - tw;
        c.rounded(left, top, end, top + 36.0 * k, 18.0 * k, back);
        c.text(
            left + 18.0 * k,
            small_top(cy, button_f),
            word,
            button_f,
            rgb,
        );
        spots[i] = [left / k, top / k, end / k, (top + 36.0 * k) / k];
        end = left - 12.0 * k;
    }
    let (told, rgb) = if e.full {
        (word("@sets_full").to_owned(), accent)
    } else {
        let n = e.text.chars().count();
        (format!("{n} / {}", e.about.most()), pal().muted)
    };
    let told = c.fitted(&told, small_f, end - l);
    c.text(l, small_top(cy, small_f), &told, small_f, rgb);
    *BUTTONS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
}
