//! What each button of the pad and each key does, by where it is pressed: in
//! the menu, on its map, on the game's own map, on the on-screen keyboard.
//! One button may do another thing in each of them, never two in one.

use std::sync::atomic::Ordering;
use std::sync::{Mutex, PoisonError};

use super::*;

/// Where an action is pressed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Place {
    /// The tabs, the lists, the settings.
    Menu,
    /// The menu's own map, while it has the pad.
    Map,
    /// The game's own map, over one of our places.
    Game,
    /// The on-screen keyboard.
    Typing,
}

/// An action that can be put on another button.
pub(crate) struct Act {
    pub(crate) place: Place,
    /// In the settings' file, after `pad_` or `key_`.
    pub(crate) name: &'static str,
    /// Its line of the languages' files: what it is called, what it does.
    pub(crate) word: &'static str,
    /// The pad's button (`PAD_*`; 0: none), and whether it can have one.
    pub(crate) pad: u32,
    pub(crate) on_pad: bool,
    /// The key with its modifiers (0: none), and whether it can have one.
    pub(crate) key: (u8, u8),
    pub(crate) on_keys: bool,
    pub(crate) nav: u32,
}

/// The pad's face buttons, shoulders, sticks and Start, as XInput has them.
const A: u32 = 0x1000;
const B: u32 = 0x2000;
const X: u32 = 0x4000;
const Y: u32 = 0x8000;
const LB: u32 = 0x100;
const RB: u32 = 0x200;
const LS: u32 = 0x40;
const RS: u32 = 0x80;
const START: u32 = 0x10;
const VIEW: u32 = 0x20;
const DPAD: u32 = PAD_UP | PAD_DOWN | PAD_LEFT | PAD_RIGHT;

/// An action on both the pad and the keys.
const fn act(
    place: Place,
    name: &'static str,
    word: &'static str,
    pad: u32,
    key: (u8, u8),
    nav: u32,
) -> Act {
    Act {
        place,
        name,
        word,
        pad,
        on_pad: true,
        key,
        on_keys: true,
        nav,
    }
}

/// One of the on-screen keyboard's: on the pad only.
const fn typed(name: &'static str, word: &'static str, pad: u32, nav: u32) -> Act {
    let mut a = act(Place::Typing, name, word, pad, (0, 0), nav);
    a.on_keys = false;
    a
}

pub(crate) const COUNT: usize = 29;

/// All of them, each place's together.
pub(crate) const ACTS: [Act; COUNT] = [
    act(
        Place::Menu,
        "menu_tab_back",
        "@b_tab_back",
        LB,
        (0x09, MOD_SHIFT),
        NAV_FILTER_BACK,
    ),
    act(
        Place::Menu,
        "menu_tab_next",
        "@b_tab_next",
        RB,
        (0x09, 0),
        NAV_FILTER,
    ),
    act(
        Place::Menu,
        "menu_search",
        "@b_search",
        Y,
        (0x46, MOD_CTRL),
        NAV_SEARCH,
    ),
    act(
        Place::Menu,
        "menu_settings",
        "@b_settings",
        X,
        (0, 0),
        NAV_GEAR,
    ),
    act(
        Place::Menu,
        "menu_guide",
        "@b_guide",
        RS,
        (0x47, 0),
        NAV_GUIDE,
    ),
    act(
        Place::Menu,
        "menu_page_up",
        "@b_page_up",
        PAD_LT,
        (0x21, 0),
        NAV_PAGE_UP,
    ),
    act(
        Place::Menu,
        "menu_page_down",
        "@b_page_down",
        PAD_RT,
        (0x22, 0),
        NAV_PAGE_DOWN,
    ),
    {
        // (On the pad the settings' button tells it first.)
        let mut a = act(Place::Menu, "menu_code", "@b_code", 0, (0x43, 0), NAV_CODE);
        a.on_pad = false;
        a
    },
    act(Place::Map, "map_mark", "@b_mark", A, (0x0D, 0), NAV_CONFIRM),
    act(
        Place::Map,
        "map_guide",
        "@b_guide",
        RS,
        (0x47, 0),
        NAV_GUIDE,
    ),
    act(
        Place::Map,
        "map_photo",
        "@b_photo",
        Y,
        (0x45, 0),
        NAV_SEARCH,
    ),
    act(Place::Map, "map_me", "@b_me", LS, (0x24, 0), NAV_CAPS),
    act(Place::Map, "map_code", "@b_code", X, (0x43, 0), NAV_CODE),
    act(
        Place::Map,
        "map_zoom_out",
        "@b_zoom_out",
        PAD_LT,
        (0x21, 0),
        NAV_PAGE_UP,
    ),
    act(
        Place::Map,
        "map_zoom_in",
        "@b_zoom_in",
        PAD_RT,
        (0x22, 0),
        NAV_PAGE_DOWN,
    ),
    act(
        Place::Map,
        "map_tab_back",
        "@b_tab_back",
        LB,
        (0x09, MOD_SHIFT),
        NAV_FILTER_BACK,
    ),
    act(
        Place::Map,
        "map_tab_next",
        "@b_tab_next",
        RB,
        (0x09, 0),
        NAV_FILTER,
    ),
    act(Place::Map, "map_more", "@b_more", VIEW, (0x4E, 0), NAV_MORE),
    act(Place::Game, "game_mark", "@b_mark", X, (0x43, 0), OVER_MARK),
    act(
        Place::Game,
        "game_details",
        "@b_details",
        Y,
        (0x45, 0),
        OVER_DETAILS,
    ),
    act(
        Place::Game,
        "game_more",
        "@b_more",
        VIEW,
        (0x4E, 0),
        OVER_MORE,
    ),
    typed("typing_erase", "@b_erase", X, NAV_ERASE),
    typed("typing_space", "@b_space", Y, NAV_SEARCH),
    typed("typing_left", "@b_left", LB, NAV_FILTER_BACK),
    typed("typing_right", "@b_right_key", RB, NAV_FILTER),
    typed("typing_symbols", "@b_symbols", PAD_LT, NAV_PAGE_UP),
    typed("typing_accents", "@b_accents", PAD_RT, NAV_PAGE_DOWN),
    typed("typing_caps", "@b_caps", LS, NAV_CAPS),
    typed("typing_done", "@b_done", START, NAV_MENU),
];

/// On the game's own map, over one of our places.
pub(crate) const OVER_MARK: u32 = 1;
pub(crate) const OVER_DETAILS: u32 = 2;
pub(crate) const OVER_MORE: u32 = 4;

/// Where an action is among [`ACTS`].
pub(crate) const TAB_BACK: usize = 0;
pub(crate) const TAB_NEXT: usize = 1;
pub(crate) const SEARCH: usize = 2;
pub(crate) const SETTINGS: usize = 3;
pub(crate) const GUIDE: usize = 4;
pub(crate) const PAGE_UP: usize = 5;
pub(crate) const PAGE_DOWN: usize = 6;
pub(crate) const CODE: usize = 7;
pub(crate) const MAP_MARK: usize = 8;
pub(crate) const MAP_GUIDE: usize = 9;
pub(crate) const MAP_PHOTO: usize = 10;
pub(crate) const MAP_ME: usize = 11;
pub(crate) const MAP_CODE: usize = 12;
pub(crate) const ZOOM_OUT: usize = 13;
pub(crate) const ZOOM_IN: usize = 14;
pub(crate) const MAP_TAB_BACK: usize = 15;
pub(crate) const MAP_TAB_NEXT: usize = 16;
pub(crate) const MAP_MORE: usize = 17;
pub(crate) const GAME_MARK: usize = 18;
pub(crate) const GAME_DETAILS: usize = 19;
pub(crate) const GAME_MORE: usize = 20;
pub(crate) const ERASE: usize = 21;

/// What is on which button.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Binds {
    pub(crate) pad: [u32; COUNT],
    pub(crate) key: [(u8, u8); COUNT],
}

impl Default for Binds {
    fn default() -> Self {
        OWN
    }
}

/// As they are until changed.
pub(crate) const OWN: Binds = {
    let mut own = Binds {
        pad: [0; COUNT],
        key: [(0, 0); COUNT],
    };
    let mut i = 0;
    while i < COUNT {
        own.pad[i] = ACTS[i].pad;
        own.key[i] = ACTS[i].key;
        i += 1;
    }
    own
};

/// A button of the pad, or a key with its modifiers; none of either.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Button {
    Pad(u32),
    Key(u8, u8),
}

impl Button {
    pub(crate) fn none(self) -> bool {
        matches!(self, Button::Pad(0) | Button::Key(0, _))
    }

    /// The same kind's "none".
    fn empty(self) -> Button {
        match self {
            Button::Pad(_) => Button::Pad(0),
            Button::Key(..) => Button::Key(0, 0),
        }
    }

    /// As the settings' file has it.
    fn text(self) -> String {
        match self {
            b if b.none() => "off".to_owned(),
            Button::Pad(bit) => combo_text(bit),
            Button::Key(vk, mods) => key_text(vk, mods),
        }
    }

    /// As a prompt shows it.
    pub(crate) fn glyph(self, playstation: bool) -> Option<Glyph> {
        match self {
            b if b.none() => None,
            Button::Pad(bit) => Some(pad_glyph(bit, playstation)),
            Button::Key(vk, mods) => Some(Glyph::Key(cap(vk, mods))),
        }
    }
}

/// A key as it is on the keyboard, with what is held with it: "Ctrl+F".
fn cap(vk: u8, mods: u8) -> String {
    let short = match vk {
        0x21 => "PgUp",
        0x22 => "PgDn",
        0x2D => "Ins",
        0x2E => "Del",
        0xBA => ";",
        0xBC => ",",
        0xBE => ".",
        0xBF => "/",
        0xC0 => "`",
        0xDB => "[",
        0xDC => "\\",
        0xDD => "]",
        0xDE => "'",
        _ => return key_text(vk, mods),
    };
    let held = (MOD_NAMES.iter()).filter(|(bit, _)| mods & bit != 0);
    held.map(|(_, name)| *name)
        .chain([short])
        .collect::<Vec<_>>()
        .join("+")
}

impl Binds {
    pub(crate) fn of(&self, i: usize, pad: bool) -> Button {
        if pad {
            Button::Pad(self.pad[i])
        } else {
            Button::Key(self.key[i].0, self.key[i].1)
        }
    }

    fn put(&mut self, i: usize, button: Button) {
        match button {
            Button::Pad(bit) => self.pad[i] = bit,
            Button::Key(vk, mods) => self.key[i] = (vk, mods),
        }
    }

    /// Who has `button` in `place`, not counting `i`.
    fn has(&self, place: Place, button: Button, i: usize) -> Option<usize> {
        let pad = matches!(button, Button::Pad(_));
        (0..COUNT).find(|&j| {
            j != i && ACTS[j].place == place && !button.none() && self.of(j, pad) == button
        })
    }

    /// `button` is `i`'s now; the one of the same place that had it gets
    /// what `i` had. Which one that is.
    pub(crate) fn swap(&mut self, i: usize, button: Button) -> Option<usize> {
        let had = self.of(i, matches!(button, Button::Pad(_)));
        let other = self.has(ACTS[i].place, button, i);
        if let Some(j) = other {
            self.put(j, had);
        }
        self.put(i, button);
        other
    }

    /// Whether the settings' button (or key) opens them from the map too:
    /// nothing else is on it there (its code gives way where none is told).
    pub(crate) fn opens_settings(&self, pad: bool) -> bool {
        let button = self.of(SETTINGS, pad);
        !button.none()
            && match self.has(Place::Map, button, COUNT) {
                Some(i) => pad && i == MAP_CODE,
                None => true,
            }
    }

    /// `(vk, mods)` opens the menu now: nothing else is on it.
    pub(crate) fn without(&mut self, vk: u8, mods: u8) {
        for key in &mut self.key {
            if *key == (vk, mods) {
                *key = (0, 0);
            }
        }
    }

    /// The lines of the settings' file by which this differs from `was`.
    pub(crate) fn lines(&self, was: &Binds) -> Vec<(String, String)> {
        let mut all = Vec::new();
        for (i, a) in ACTS.iter().enumerate() {
            for (pad, kind) in [(true, "pad"), (false, "key")] {
                let now = self.of(i, pad);
                if now != was.of(i, pad) {
                    all.push((format!("{kind}_{}", a.name), now.text()));
                }
            }
        }
        all
    }
}

/// Whether `button` may be put on something in `place`: not what is always
/// the same there, nor what the game needs on its own map.
pub(crate) fn may(place: Place, button: Button) -> bool {
    match button {
        Button::Pad(bit) => {
            let fixed = match place {
                Place::Menu | Place::Typing => A | B | DPAD,
                Place::Map => B | DPAD,
                Place::Game => A | B | DPAD | LB | RB | PAD_LT | PAD_RT | START,
            };
            bit & fixed == 0 && PAD_NAMES.iter().any(|n| n.0 == bit)
        }
        Button::Key(vk, mods) => {
            // (Escape, Backspace, the arrows, Delete, the Windows keys;
            // what Windows or the search box does with others held: with
            // Alt they are Windows', Ctrl+A takes all, Ctrl+H erases.)
            let fixed = matches!(vk, 0 | 0x08 | 0x1B | 0x25..=0x28 | 0x2E | 0x5B..=0x5D)
                || is_modifier(vk)
                || mods & MOD_ALT != 0
                || mods == MOD_CTRL && matches!(vk, 0x41 | 0x48);
            let here = match place {
                Place::Menu | Place::Typing => matches!(vk, 0x0D | 0x20),
                Place::Map => matches!(vk, 0xBB | 0xBD | 0x6B | 0x6D),
                Place::Game => matches!(vk, 0x0D | 0x20),
            };
            !fixed && !here && host().key(&host().key_name(vk)) == Some(vk)
        }
    }
}

/// The settings' file's lines about them, as they are read.
#[derive(Default)]
pub(crate) struct Read {
    binds: Binds,
    pad: [bool; COUNT],
    key: [bool; COUNT],
}

impl Read {
    /// A line of the file; None: not one of these. False: not understood.
    pub(crate) fn line(&mut self, name: &str, value: &str) -> Option<bool> {
        let (kind, act) = name.split_once('_')?;
        let i = ACTS.iter().position(|a| a.name == act)?;
        let off = value.eq_ignore_ascii_case("off") || value.eq_ignore_ascii_case("none");
        let a = &ACTS[i];
        let button = match kind {
            "pad" if off => Some(Button::Pad(0)),
            "pad" => (PAD_NAMES.iter())
                .find(|n| n.1.iter().any(|n| n.eq_ignore_ascii_case(value)))
                .map(|n| Button::Pad(n.0)),
            "key" => key_setting(value)
                .map(|(k, mods)| k.map_or(Button::Key(0, 0), |k| Button::Key(k, mods))),
            _ => return None,
        };
        let button = button.filter(|&b| b.none() || may(a.place, b));
        let pad = kind == "pad";
        let Some(button) = button.filter(|_| if pad { a.on_pad } else { a.on_keys }) else {
            return Some(false);
        };
        self.binds.put(i, button);
        if pad {
            self.pad[i] = true;
        } else {
            self.key[i] = true;
        }
        Some(true)
    }

    /// All of them read: none of a place's is on two (of a line there and
    /// one left out, the one left out gives way).
    pub(crate) fn done(mut self) -> Binds {
        for pad in [true, false] {
            let told = if pad { self.pad } else { self.key };
            for i in (0..COUNT).filter(|&i| told[i]) {
                let button = self.binds.of(i, pad);
                while let Some(j) = self.binds.has(ACTS[i].place, button, i) {
                    let own = OWN.of(i, pad);
                    let free = self.binds.has(ACTS[i].place, own, COUNT).is_none();
                    let to = if !told[j] && free {
                        own
                    } else {
                        button.empty()
                    };
                    self.binds.put(j, to);
                }
            }
        }
        self.binds
    }
}

/// What is held, as last looked at: a button held while what it does
/// changes does nothing until it is let go.
struct Held {
    /// Where it was, and whether something was typed.
    at: (Option<Place>, bool),
    /// Buttons that wait to be let go.
    stale: u32,
    /// The keys: 0 not held, else held since with these modifiers and
    /// `DOWN`; `STALE`: waiting to be let go.
    keys: [u8; 256],
}

const DOWN: u8 = 0x80;
const STALE: u8 = 0xFF;

static HELD: Mutex<Held> = Mutex::new(Held {
    at: (None, false),
    stale: 0,
    keys: [0; 256],
});

/// The search's key, held since it opened the search box: it types nothing
/// there (0: none).
static FINDING: AtomicU32 = AtomicU32::new(0);

pub(crate) fn finds() -> bool {
    FINDING.load(Ordering::Relaxed) != 0
}

/// Where the buttons are pressed now (None: where they are always the
/// same), whether something is typed, and whether the settings show.
pub(crate) fn now() -> (Option<Place>, bool, bool) {
    if over_open() {
        return (None, false, false);
    }
    let b = board();
    let settings = b.settings.is_some();
    let place = if b.welcome.is_some() || b.arrange.is_some() {
        None
    } else if b.keyboard.is_some() {
        Some(Place::Typing)
    } else if map_focused() && !settings {
        Some(Place::Map)
    } else {
        Some(Place::Menu)
    };
    let typing = b.open && (b.focus || b.entry.is_some()) && !map_focused();
    (place, typing, settings)
}

/// Whether a key types something in the search box.
fn types(vk: u8, mods: u8) -> bool {
    const BOTH: u8 = MOD_CTRL | MOD_ALT;
    // (Ctrl and Alt together are AltGr.)
    let alone = mods & BOTH == 0 || mods & BOTH == BOTH;
    alone && matches!(vk, 0x08 | 0x20 | 0x2E | 0x30..=0x5A | 0x60..=0x6F | 0xBA..=0xE2)
}

/// The actions (`NAV_*`) held now, of the pad's buttons `pad` (`PAD_*`) and
/// of the keys (`held`, with the modifiers `mods`).
pub fn actions_held(pad: u32, held: &dyn Fn(u8) -> bool, mods: u8) -> u32 {
    let (place, typing, settings) = now();
    actions_at(&config().binds, (place, typing, settings), pad, held, mods)
}

fn actions_at(
    all: &Binds,
    (place, typing, settings): (Option<Place>, bool, bool),
    pad: u32,
    held: &dyn Fn(u8) -> bool,
    mods: u8,
) -> u32 {
    let mut h = HELD.lock().unwrap_or_else(PoisonError::into_inner);
    for (vk, was) in h.keys.iter_mut().enumerate() {
        *was = match (held(vk as u8), *was) {
            (false, _) => 0,
            (true, 0) => mods | DOWN,
            (true, was) => was,
        };
    }
    h.stale &= pad;
    if h.at != (place, typing) {
        h.at = (place, typing);
        h.stale = pad;
        for was in h.keys.iter_mut().filter(|w| **w != 0) {
            *was = STALE;
        }
    }
    let finding = FINDING.load(Ordering::Relaxed);
    if finding != 0 && h.keys[finding as usize & 0xFF] == 0 {
        FINDING.store(0, Ordering::Relaxed);
    }
    let binds = if place.is_some() { all } else { &OWN };
    let of = place.unwrap_or(Place::Menu);
    let mut navs = 0;
    // What is always the same.
    for (bit, vk, nav) in [
        (PAD_UP, 0x26, NAV_UP),
        (PAD_DOWN, 0x28, NAV_DOWN),
        (PAD_LEFT, 0x25, NAV_LEFT),
        (PAD_RIGHT, 0x27, NAV_RIGHT),
        (B, 0x1B, NAV_BACK),
    ] {
        if pad & bit != 0 || h.keys[vk] != 0 {
            navs |= nav;
        }
    }
    let live = pad & !h.stale;
    let down = |vk: u8| !matches!(h.keys[usize::from(vk)], 0 | STALE);
    let pressed = |(vk, with): (u8, u8)| {
        vk != 0 && h.keys[usize::from(vk)] == with | DOWN && !(typing && types(vk, with))
    };
    if of != Place::Map && (live & A != 0 || down(0x0D) || down(0x20) && !typing) {
        navs |= NAV_CONFIRM;
    }
    let here = |i: &usize| ACTS[*i].place == of;
    let on_pad = |bit: u32| (0..COUNT).filter(here).any(|i| binds.pad[i] == bit);
    let on_key = |key: (u8, u8)| (0..COUNT).filter(here).any(|i| binds.key[i] == key);
    for i in (0..COUNT).filter(here) {
        // (How far a trigger is pressed is how fast the map zooms:
        // `map_zoom`.)
        if live & binds.pad[i] != 0 && !matches!(i, ZOOM_OUT | ZOOM_IN) {
            navs |= ACTS[i].nav;
        }
        // (Space is another Enter.)
        let key = binds.key[i];
        let too = key == (0x0D, 0) && !on_key((0x20, 0)) && pressed((0x20, 0));
        if pressed(key) || too {
            navs |= if i == SEARCH { NAV_FIND } else { ACTS[i].nav };
        }
    }
    // What the menu has, also from its map, where nothing there is on it.
    if of == Place::Map {
        if live & binds.pad[SETTINGS] != 0 && binds.opens_settings(true)
            || pressed(binds.key[SETTINGS]) && binds.opens_settings(false)
        {
            navs |= NAV_GEAR;
        }
        let find = binds.key[SEARCH];
        if pressed(find) && !on_key(find) {
            navs |= NAV_FIND;
        }
    }
    if live & START != 0 && !on_pad(START) {
        navs |= NAV_MENU;
    }
    if place.is_none() && live & LS != 0 {
        navs |= NAV_CAPS;
    }
    // The on-screen keyboard with the keys, as they always were there.
    if of == Place::Typing {
        for (vk, with, nav) in [
            (0x09, MOD_SHIFT, NAV_FILTER_BACK),
            (0x09, 0, NAV_FILTER),
            (0x21, 0, NAV_PAGE_UP),
            (0x22, 0, NAV_PAGE_DOWN),
            (0x24, 0, NAV_CAPS),
        ] {
            if pressed((vk, with)) {
                navs |= nav;
            }
        }
    }
    // Delete puts a setting back.
    if settings && pressed((0x2E, 0)) {
        navs |= NAV_SEARCH;
    }
    if navs & NAV_FIND != 0 && types(binds.key[SEARCH].0, binds.key[SEARCH].1) {
        FINDING.store(u32::from(binds.key[SEARCH].0), Ordering::Relaxed);
    }
    navs
}

/// How fast the map zooms out and in, 0 to 1: of the triggers' `far`, or of
/// the buttons that zoom instead.
pub fn map_zoom(pad: u32, far: (f32, f32)) -> (f32, f32) {
    let of = |i: usize| match config().binds.pad[i] {
        PAD_LT => far.0,
        PAD_RT => far.1,
        bit if pad & bit != 0 => 1.0,
        _ => 0.0,
    };
    (of(ZOOM_OUT), of(ZOOM_IN))
}

#[cfg(test)]
mod tests {
    use super::*;
    // (One at a time: what is held is kept for all.)
    use crate::tests::PAGE as ONE;

    fn at(binds: &Binds, place: Place, pad: u32, keys: &[u8], mods: u8) -> u32 {
        let held = |vk: u8| keys.contains(&vk);
        let now = (Some(place), false, false);
        actions_at(binds, now, pad, &held, mods)
    }

    #[test]
    fn as_they_always_were() {
        for i in 0..COUNT {
            let a = &ACTS[i];
            for pad in [true, false] {
                let own = OWN.of(i, pad);
                assert!(own.none() || may(a.place, own), "{} {pad}", a.name);
                assert_eq!(OWN.has(a.place, own, i), None, "{} {pad}", a.name);
            }
            assert_eq!(ACTS.iter().filter(|b| b.name == a.name).count(), 1);
        }
        assert_eq!(ACTS[MAP_CODE].name, "map_code");
        assert_eq!(ACTS[MAP_MORE].name, "map_more");
        assert_eq!(ACTS[GAME_DETAILS].name, "game_details");
        assert_eq!(ACTS[GAME_MORE].name, "game_more");
        assert_eq!(ACTS[ERASE + 7].name, "typing_done");
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        for (place, pad, nav) in [
            (Place::Menu, A, NAV_CONFIRM),
            (Place::Menu, X, NAV_GEAR),
            (Place::Menu, START, NAV_MENU),
            (Place::Menu, RS, NAV_GUIDE),
            (Place::Menu, PAD_LT, NAV_PAGE_UP),
            (Place::Map, A, NAV_CONFIRM),
            (Place::Map, X, NAV_CODE | NAV_GEAR),
            (Place::Map, Y, NAV_SEARCH),
            (Place::Map, LS, NAV_CAPS),
            (Place::Map, PAD_LT, 0),
            (Place::Map, START, NAV_MENU),
            (Place::Typing, Y, NAV_SEARCH),
            (Place::Typing, X, NAV_ERASE),
            (Place::Typing, START, NAV_MENU),
            (Place::Typing, PAD_RT, NAV_PAGE_DOWN),
        ] {
            at(&OWN, place, 0, &[], 0);
            assert_eq!(at(&OWN, place, pad, &[], 0), nav, "{place:?} {pad:x}");
        }
        for (place, key, mods, nav) in [
            (Place::Menu, 0x20, 0, NAV_CONFIRM),
            (Place::Menu, 0x09, 0, NAV_FILTER),
            (Place::Menu, 0x09, MOD_SHIFT, NAV_FILTER_BACK),
            (Place::Menu, 0x46, MOD_CTRL, NAV_FIND),
            (Place::Menu, 0x46, 0, 0),
            (Place::Menu, 0x47, 0, NAV_GUIDE),
            (Place::Map, 0x46, MOD_CTRL, NAV_FIND),
            (Place::Map, 0x20, 0, NAV_CONFIRM),
            (Place::Map, 0x0D, 0, NAV_CONFIRM),
            (Place::Map, 0x21, 0, NAV_PAGE_UP),
            (Place::Map, 0x43, 0, NAV_CODE),
            (Place::Map, 0x4E, 0, NAV_MORE),
            (Place::Map, 0x1B, 0, NAV_BACK),
        ] {
            at(&OWN, place, 0, &[], 0);
            assert_eq!(at(&OWN, place, 0, &[key], mods), nav, "{place:?} {key:x}");
        }
    }

    /// The one asked for: guiding on the button that marked.
    #[test]
    fn two_of_a_place_change_places() {
        let mut b = OWN;
        assert_eq!(b.swap(MAP_GUIDE, Button::Pad(A)), Some(MAP_MARK));
        assert_eq!((b.pad[MAP_GUIDE], b.pad[MAP_MARK]), (A, RS));
        // (The menu's is another place's.)
        assert_eq!(b.pad[GUIDE], RS);
        assert_eq!(b.swap(MAP_GUIDE, Button::Pad(A)), None);
        let lines = b.lines(&OWN);
        let told = |n: &str, v: &str| lines.contains(&(n.to_owned(), v.to_owned()));
        assert!(lines.len() == 2 && told("pad_map_guide", "A") && told("pad_map_mark", "RS"));
        let mut read = Read::default();
        for (n, v) in &lines {
            assert_eq!(read.line(n, v), Some(true));
        }
        assert_eq!(read.done(), b);
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        at(&b, Place::Map, 0, &[], 0);
        assert_eq!(at(&b, Place::Map, A, &[], 0), NAV_GUIDE);
        assert_eq!(at(&b, Place::Map, RS, &[], 0), NAV_CONFIRM);
        // Pressed in the menu to go to the map, it does not guide there too.
        at(&b, Place::Menu, 0, &[], 0);
        assert_eq!(at(&b, Place::Menu, A, &[], 0), NAV_CONFIRM);
        assert_eq!(at(&b, Place::Map, A, &[], 0), 0);
        assert_eq!(at(&b, Place::Map, 0, &[], 0), 0);
        assert_eq!(at(&b, Place::Map, A, &[], 0), NAV_GUIDE);
    }

    #[test]
    fn the_file_by_hand() {
        let read = |lines: &[(&str, &str)]| {
            let mut r = Read::default();
            let ok: Vec<_> = lines.iter().map(|(n, v)| r.line(n, v)).collect();
            (r.done(), ok)
        };
        // One line only: the other gives way.
        let (b, _) = read(&[("pad_map_guide", "cross")]);
        assert_eq!((b.pad[MAP_GUIDE], b.pad[MAP_MARK]), (A, RS));
        // The same on two: the first has it.
        let (b, ok) = read(&[("pad_map_guide", "Y"), ("pad_map_me", "Y")]);
        assert_eq!(ok, [Some(true); 2]);
        assert_eq!((b.pad[MAP_GUIDE], b.pad[MAP_ME]), (Y, 0));
        for i in 0..COUNT {
            assert_eq!(b.has(ACTS[i].place, b.of(i, true), i), None);
        }
        // What cannot be there, and what is none of these.
        for (n, v) in [
            ("pad_menu_search", "A"),
            ("pad_game_mark", "LT"),
            ("pad_map_guide", "Q"),
            ("key_menu_guide", "Enter"),
            ("key_typing_caps", "K"),
            ("pad_menu_code", "LS"),
        ] {
            let (b, ok) = read(&[(n, v)]);
            assert_eq!((ok[0], b), (Some(false), OWN), "{n}");
        }
        assert_eq!(read(&[("pad_x", "A"), ("volume", "3")]).1, [None, None]);
        let (b, _) = read(&[("key_menu_settings", "Ctrl+S"), ("key_map_me", "off")]);
        assert_eq!(b.key[SETTINGS], (0x53, MOD_CTRL));
        assert_eq!(b.key[MAP_ME], (0, 0));
    }

    #[test]
    fn letters_type_and_keys_wait() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let typing = |keys: &[u8], mods| {
            let held = |vk: u8| keys.contains(&vk);
            actions_at(&OWN, (Some(Place::Menu), true, false), 0, &held, mods)
        };
        typing(&[], 0);
        assert_eq!(typing(&[0x47], 0), 0);
        assert_eq!(typing(&[0x20], 0), 0);
        typing(&[], 0);
        assert_eq!(typing(&[0x46], MOD_CTRL), NAV_FIND);
        // Shift let go before Tab: it is not another Tab.
        at(&OWN, Place::Menu, 0, &[], 0);
        assert_eq!(
            at(&OWN, Place::Menu, 0, &[0x09], MOD_SHIFT),
            NAV_FILTER_BACK
        );
        assert_eq!(at(&OWN, Place::Menu, 0, &[0x09], 0), NAV_FILTER_BACK);
        at(&OWN, Place::Menu, 0, &[], 0);
        // The search on a letter: that letter, held, types nothing.
        let mut b = OWN;
        b.swap(SEARCH, Button::Key(0x46, 0));
        assert_eq!(at(&b, Place::Menu, 0, &[0x46], 0), NAV_FIND);
        assert!(finds());
        at(&b, Place::Menu, 0, &[], 0);
        assert!(!finds());
    }

    #[test]
    fn the_settings_from_the_map() {
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut b = OWN;
        // The code elsewhere: the settings' button is free there.
        b.swap(MAP_CODE, Button::Pad(LS));
        at(&b, Place::Map, 0, &[], 0);
        assert_eq!(at(&b, Place::Map, X, &[], 0), NAV_CAPS);
        assert!(!b.opens_settings(true));
        b.pad[MAP_ME] = 0;
        assert!(b.opens_settings(true));
        at(&b, Place::Map, 0, &[], 0);
        assert_eq!(at(&b, Place::Map, X, &[], 0), NAV_GEAR);
        assert_eq!(at(&b, Place::Map, LS, &[], 0), NAV_CODE);
    }
}
