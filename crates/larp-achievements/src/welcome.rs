//! The window the mod greets with, once, in eight pages: how the list opens
//! (and what is general), how the notices look, what shows over the game,
//! the places on the game's own map, their icons and what else the maps can
//! show, the game's GPS, and the list's window. Each setting is there once. The settings' last row opens it again.

pub(crate) mod news;

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::checklist::{self, word};
use super::gps::Part as GpsPart;
use super::map::MapOn;
use super::map_page::Shot;
use super::{
    ACCENT_CHOICES, Board, BoardData, Capture, Config, DEFAULT_ACCENT, Device, GREEN, Glyph, Image,
    Lang, NAV_BACK, NAV_CONFIRM, NAV_DOWN, NAV_FILTER, NAV_FILTER_BACK, NAV_LEFT, NAV_MENU,
    NAV_PAGE_DOWN, NAV_PAGE_UP, NAV_RIGHT, NAV_UP, Notice, NoticeData, NoticeTheme, Press, Prompts,
    ROWS, Row, Settings, accent_of, album, change_config, choose_theme, config, end_capture, gear,
    glyph, glyphs_own, gui, hex_text, host, key_or_pad, map_page, notice_canvas, paint, pal,
    pattern, photos, press, pressed_prompt, sample_data, scale, settings_step, small_top,
    use_list_look, words,
};

/// What is chosen in the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Key,
    Pad,
    /// By `NoticeTheme::ALL`, then the custom one.
    Theme(usize),
    /// The theme's own accent, then `ACCENT_CHOICES`.
    Accent(usize),
    /// Which map the places are on, by `MAPS`.
    Maps(usize),
    /// The notices' sound: left and right step through the styles.
    Sound,
    /// A setting of the gear, switched or stepped with left and right (on
    /// the page of what shows over the game, whose switches stand side by
    /// side, with the button only).
    Set(Row),
    /// The buttons to the next page and to the one before, by the page
    /// they are on.
    Next(usize),
    Back(usize),
    /// A page's tab: the mouse's (the shoulder buttons turn the pages).
    Tab(usize),
    /// The last page's button to the editor of the places.
    Arrange,
    Go,
    /// What is new after an update: its button to the tutorial, or the one
    /// that closes it.
    News(bool),
}

const PAGES: usize = 8;
/// The pages' names.
const TABS: [&str; PAGES] = [
    "@wp_start",
    "@wp_look",
    "@wp_game",
    "@map_tab",
    "@wp_icons",
    "@wp_extras",
    "@gps",
    "@wp_list",
];
/// What each is about, under the title.
const ABOUT: [&str; PAGES] = [
    "@w_about",
    "@wa_look",
    "@wa_game",
    "@wa_map",
    "@wa_icons",
    "@wa_extras",
    "@wa_gps",
    "@wa_list",
];
/// The page of what shows over the game, of the places on the game's map, of
/// their icons, of what else the maps can show.
const GAME_PAGE: usize = 2;
const MAP_PAGE: usize = 3;
const ICONS_PAGE: usize = 4;
const EXTRAS_PAGE: usize = 5;
/// "Better GPS".
const GPS_PAGE: usize = 6;
/// What is new: not one of the tutorial's pages.
const NEWS_PAGE: usize = PAGES;

/// The settings of the first page (under the openers), of the second
/// (under the themes, the accents and the sound), what shows over the game
/// (side by side), the places on the game's map, their icons, what else the
/// maps can show and the list's window's. ("Better GPS" has `GpsPart::ALL`.)
const START: [Row; 5] = [
    Row::Language,
    Row::Checklist,
    Row::Veil,
    Row::Achievements,
    Row::Edit,
];
const LOOK: [Row; 4] = [Row::FoundSound, Row::Position, Row::Seconds, Row::Sound];
const GAME: [Row; 3] = [Row::LinePopup, Row::Summary, Row::Nearby];
const MAP: [Row; 4] = [Row::SameFilter, Row::Minimap, Row::Mark, Row::Compass];
const ICONS: [Row; 6] = [
    Row::IconTheme,
    Row::IconSize,
    Row::IconOpacity,
    Row::MinimapMost,
    Row::SearchCircle,
    Row::TourLength,
];
const EXTRAS: [Row; 6] = [
    Row::MapColors,
    Row::Panel,
    Row::Trail,
    Row::Visits,
    Row::Teleport,
    Row::OwnPhotos,
];
/// Those of `EXTRAS` there are: nothing is said of the player's own photos
/// where none can be taken.
fn extra_rows() -> &'static [Row] {
    &EXTRAS[..EXTRAS.len() - usize::from(!photos::can())]
}
/// The maps the places can be on, side by side.
const MAPS: [MapOn; 3] = [MapOn::Page, MapOn::Game, MapOn::Both];
const LIST: [Row; 6] = [
    Row::Second,
    Row::WindowSize,
    Row::WindowSide,
    Row::Pattern,
    Row::SimpleView,
    Row::AlbumHides,
];

/// What up and down go through, each list on its page (down from the last
/// setting is the page's button).
const DOWNS: [&[Spot]; PAGES] = [
    &[
        Spot::Key,
        Spot::Pad,
        Spot::Set(Row::Language),
        Spot::Set(Row::Checklist),
        Spot::Set(Row::Veil),
        Spot::Set(Row::Achievements),
        Spot::Set(Row::Edit),
        Spot::Next(0),
    ],
    &[
        Spot::Sound,
        Spot::Set(Row::FoundSound),
        Spot::Set(Row::Position),
        Spot::Set(Row::Seconds),
        Spot::Set(Row::Sound),
        Spot::Next(1),
    ],
    &[
        Spot::Set(Row::Nearby),
        Spot::Set(Row::NearbyRange),
        Spot::Next(GAME_PAGE),
    ],
    &[
        Spot::Maps(0),
        Spot::Set(Row::SameFilter),
        Spot::Set(Row::Minimap),
        Spot::Set(Row::Mark),
        Spot::Set(Row::Compass),
        Spot::Next(MAP_PAGE),
    ],
    &[
        Spot::Set(Row::IconTheme),
        Spot::Set(Row::IconSize),
        Spot::Set(Row::IconOpacity),
        Spot::Set(Row::MinimapMost),
        Spot::Set(Row::SearchCircle),
        Spot::Set(Row::TourLength),
        Spot::Next(ICONS_PAGE),
    ],
    &[
        Spot::Set(Row::MapColors),
        Spot::Set(Row::Panel),
        Spot::Set(Row::Trail),
        Spot::Set(Row::Visits),
        Spot::Set(Row::Teleport),
        Spot::Set(Row::OwnPhotos),
        Spot::Next(EXTRAS_PAGE),
    ],
    &[
        Spot::Set(Row::OfGps(GpsPart::ALL[0])),
        Spot::Set(Row::OfGps(GpsPart::ALL[1])),
        Spot::Set(Row::OfGps(GpsPart::ALL[2])),
        Spot::Set(Row::OfGps(GpsPart::ALL[3])),
        Spot::Set(Row::OfGps(GpsPart::ALL[4])),
        Spot::Set(Row::OfGps(GpsPart::ALL[5])),
        Spot::Set(Row::OfGps(GpsPart::ALL[6])),
        Spot::Set(Row::OfGps(GpsPart::ALL[7])),
        Spot::Set(Row::OfGps(GpsPart::ALL[8])),
        Spot::Next(GPS_PAGE),
    ],
    &[
        Spot::Set(Row::Second),
        Spot::Set(Row::WindowSize),
        Spot::Set(Row::WindowSide),
        Spot::Set(Row::Pattern),
        Spot::Set(Row::SimpleView),
        Spot::Set(Row::AlbumHides),
        Spot::Arrange,
        Spot::Go,
    ],
];

/// Which page a spot is on.
fn page_of(spot: Spot) -> usize {
    match spot {
        Spot::News(_) => NEWS_PAGE,
        Spot::Key | Spot::Pad => 0,
        Spot::Theme(_) | Spot::Accent(_) | Spot::Sound => 1,
        Spot::Set(row) if START.contains(&row) => 0,
        Spot::Set(row) if LOOK.contains(&row) => 1,
        Spot::Set(row) if GAME.contains(&row) => GAME_PAGE,
        Spot::Set(Row::LineSize | Row::NearbyRange) => GAME_PAGE,
        Spot::Maps(_) => MAP_PAGE,
        Spot::Set(row) if MAP.contains(&row) => MAP_PAGE,
        Spot::Set(row) if ICONS.contains(&row) => ICONS_PAGE,
        Spot::Set(row) if EXTRAS.contains(&row) => EXTRAS_PAGE,
        Spot::Set(Row::OfGps(_)) => GPS_PAGE,
        Spot::Set(_) | Spot::Arrange | Spot::Go => PAGES - 1,
        Spot::Next(p) | Spot::Back(p) | Spot::Tab(p) => p.min(PAGES - 1),
    }
}

/// Where a page is gone into by its tab or a shoulder button, `theme`
/// being the theme in use.
fn first(page: usize, theme: usize) -> Spot {
    match page {
        0 => Spot::Key,
        1 => Spot::Theme(theme),
        GAME_PAGE => Spot::Set(GAME[0]),
        MAP_PAGE => Spot::Maps(map_now(config())),
        ICONS_PAGE => Spot::Set(ICONS[0]),
        EXTRAS_PAGE => Spot::Set(EXTRAS[0]),
        GPS_PAGE => Spot::Set(Row::OfGps(GpsPart::ALL[0])),
        _ => Spot::Set(LIST[0]),
    }
}

/// The page after `page`, or the one before: round.
fn turned(page: usize, forward: bool) -> usize {
    (page + if forward { 1 } else { PAGES - 1 }) % PAGES
}

/// A page's button forward (the last page's leaves), and back (the first
/// page has none: its button forward).
fn forward_button(page: usize) -> Spot {
    if page + 1 >= PAGES {
        Spot::Go
    } else {
        Spot::Next(page)
    }
}

fn back_button(page: usize) -> Spot {
    if page == 0 {
        Spot::Next(0)
    } else {
        Spot::Back(page)
    }
}

/// A setting's name, and what it does (the checklist's progress: what the
/// value chosen does).
fn named(c: &Config, row: Row) -> (&'static str, String) {
    let (lang, w) = (c.lang, words(c.lang));
    let (name, detail) = match row {
        Row::Language => (w.set_lang, word(lang, "@w_lang")),
        Row::Checklist => {
            let about = super::source_about(lang, c.checklist);
            return (word(lang, "@set"), about);
        }
        Row::Position => (w.set_position, word(lang, "@w_position")),
        Row::Seconds => (w.set_seconds, word(lang, "@w_seconds")),
        Row::Sound => (w.set_sound, word(lang, "@w_sound")),
        Row::LinePopup => (word(lang, "@line_popup"), about(lang, "@w_lines")),
        Row::Summary => (word(lang, "@summary"), about(lang, "@w_summary")),
        Row::Nearby => (word(lang, "@nearby"), about(lang, "@w_nearby")),
        Row::NearbyRange => checklist::text(lang, "@nearby_range"),
        Row::Second | Row::LineSize => {
            // (The first half of what the gear says: there is little room.)
            let of = if row == Row::Second {
                "@second"
            } else {
                "@line_size"
            };
            let (name, about) = checklist::text(lang, of);
            let half = about.split([';', '；', '。', '.']).next();
            (name, half.unwrap_or(about).trim_end())
        }
        Row::SameFilter => checklist::text(lang, "@same_filter"),
        Row::AlbumHides => checklist::text(lang, "@album_hides"),
        Row::Minimap => (word(lang, "@minimap"), word(lang, "@wm_mini")),
        Row::Compass => checklist::text(lang, "@compass"),
        Row::Mark => checklist::text(lang, "@game_map"),
        Row::IconTheme => checklist::text(lang, "@icon_theme"),
        Row::MinimapMost => checklist::text(lang, "@minimap_most"),
        Row::IconSize => checklist::text(lang, "@icon_size"),
        Row::IconOpacity => checklist::text(lang, "@icon_opacity"),
        Row::SearchCircle => checklist::text(lang, "@search_circle"),
        Row::TourLength => checklist::text(lang, "@tour_length"),
        Row::MapColors => checklist::text(lang, "@map_colors"),
        Row::Panel => checklist::text(lang, "@panel"),
        Row::Trail => checklist::text(lang, "@trail"),
        Row::Visits => checklist::text(lang, "@visits"),
        Row::OfGps(part) => checklist::text(lang, part.word()),
        Row::FoundSound => checklist::text(lang, "@found_sound"),
        Row::Achievements => checklist::text(lang, "@achievements"),
        Row::Edit => checklist::text(lang, "@edit"),
        Row::Teleport => checklist::text(lang, "@teleport"),
        Row::OwnPhotos => checklist::text(lang, "@own_photos"),
        Row::Pattern => checklist::text(lang, "@pattern"),
        Row::WindowSize => checklist::text(lang, "@w_size"),
        Row::WindowSide => checklist::text(lang, "@w_side"),
        Row::SimpleView => (word(lang, "@simple_view"), about(lang, "@w_simple")),
        _ => (word(lang, "@veil"), word(lang, "@w_veil")),
    };
    (name, detail.to_owned())
}

/// Whether a setting is a switch (shown as a pill), and on.
fn switch(c: &Config, row: Row) -> Option<bool> {
    match row {
        Row::LinePopup => Some(c.line_popup),
        Row::Summary => Some(c.summary),
        Row::Nearby => Some(c.nearby),
        Row::Veil => Some(c.veil),
        Row::Achievements => Some(c.achievements),
        Row::Edit => Some(c.edit),
        Row::Teleport => Some(c.teleport),
        Row::SameFilter => Some(c.same_filter),
        Row::AlbumHides => Some(c.album_hides),
        Row::Minimap => Some(c.on_minimap()),
        Row::Compass => Some(c.on_compass()),
        Row::Mark => Some(c.mark),
        Row::Panel => Some(c.progress_panel),
        Row::Trail => Some(c.trail),
        Row::Visits => Some(c.shop_visits),
        Row::OfGps(part) => part.switch(&c.gps),
        _ => None,
    }
}

/// What a setting is now.
fn value_word(c: &Config, row: Row) -> String {
    let w = words(c.lang);
    if let Some(on) = switch(c, row) {
        return if on { word(c.lang, "@on") } else { w.off }.to_owned();
    }
    match row {
        Row::Position if c.notice_at.is_some() => word(c.lang, "@custom_place").to_owned(),
        Row::Position => w.positions[usize::from(c.position.min(5))].to_owned(),
        Row::Seconds => format!("{}{}", c.seconds, w.secs),
        Row::Sound if c.sound => format!("{}%", c.volume),
        Row::Sound => w.off.to_owned(),
        Row::Language => {
            let lang = super::native_name(c.lang);
            match c.lang_from {
                super::LangFrom::Game => format!("{} ({lang})", w.lang_game),
                super::LangFrom::Windows => format!("Windows ({lang})"),
                super::LangFrom::Chosen => lang.to_owned(),
            }
        }
        Row::Checklist => c.checklist.label(c.lang).to_owned(),
        Row::SimpleView if c.simple => word(c.lang, "@view_simple").to_owned(),
        Row::SimpleView => word(c.lang, "@view_full").to_owned(),
        Row::NearbyRange => format!("{} m", c.nearby_range),
        Row::Second => super::chosen_screen(c, true),
        Row::IconTheme
        | Row::MinimapMost
        | Row::IconSize
        | Row::LineSize
        | Row::IconOpacity
        | Row::SearchCircle
        | Row::TourLength
        | Row::MapColors
        | Row::OwnPhotos
        | Row::FoundSound => c.own_word(row),
        Row::Pattern => word(c.lang, c.pattern.word()).to_owned(),
        Row::WindowSize => size_word(c),
        Row::OfGps(part) => part.value(&c.gps, c.lang),
        _ => side_word(c).to_owned(),
    }
}

/// Left, top, right and bottom.
type Area = [f32; 4];

/// What is where, and whether it steps back (the left of a stepped value).
type Hit = (Spot, Area, bool);

/// The list's window's size, as the gear shows it.
fn size_word(c: &Config) -> String {
    let (w, h) = (c.list_w, c.list_h);
    if w >= super::SIZE_FULL && h >= super::SIZE_FULL {
        word(c.lang, "@size_full").to_owned()
    } else if w == h {
        format!("{w}%")
    } else {
        format!("{w}% × {h}%")
    }
}

const SIDES: [&str; 3] = ["@side_middle", "@side_left", "@side_right"];

/// Where the list's window stands.
fn side_word(c: &Config) -> &'static str {
    if c.list_at.is_some() {
        return word(c.lang, "@custom_place");
    }
    word(c.lang, SIDES[usize::from(c.list_side.min(2))])
}

/// The gear's row a spot changes.
fn steps(spot: Spot) -> Option<Row> {
    match spot {
        Spot::Sound => Some(Row::SoundStyle),
        Spot::Set(row) => Some(row),
        _ => None,
    }
}

/// The gear's row left and right step at a spot: none where they go to
/// the switch beside.
fn slides(spot: Spot) -> Option<Row> {
    steps(spot).filter(|row| !GAME.contains(row))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Welcome {
    /// What is chosen, and so the page shown (`page_of`).
    pub(crate) spot: Spot,
    /// It was opened from the settings, and goes back to them.
    pub(crate) again: bool,
}

impl Welcome {
    /// Whether it shows the list's window, with the pattern's ground.
    pub(crate) fn shows_list(self) -> bool {
        page_of(self.spot) == PAGES - 1
    }
}

/// Where the ground of the list's window is in the picture as last painted,
/// in pixels: the snow falls there.
static GROUND: Mutex<Option<(u32, u32)>> = Mutex::new(None);

pub(crate) fn ground_at() -> Option<(u32, u32)> {
    *GROUND.lock().unwrap_or_else(PoisonError::into_inner)
}

const THEMES: usize = NoticeTheme::ALL.len() + 1;
const ACROSS: usize = 3;
const ACCENTS: usize = ACCENT_CHOICES.len() + 1;

/// The window's size, at 1080 rows, and the least room around it.
const WIDE: f32 = 1720.0;
const TALL: f32 = 984.0;
const AROUND: f32 = 40.0;

/// The window shows (for the place and the opacity of the page's picture).
static SHOWS: AtomicBool = AtomicBool::new(false);
/// Where what can be chosen is, as last painted, each 0 to 1 of the output.
static SPOTS: Mutex<Vec<Hit>> = Mutex::new(Vec::new());

pub(crate) fn shows() -> bool {
    SHOWS.load(Ordering::Acquire)
}

/// The window, in place of what the open page shows: its first page, on
/// the button forward.
pub(crate) fn open(b: &mut Board, again: bool) {
    let spot = Spot::Next(0);
    b.welcome = Some(Welcome { spot, again });
    b.settings = Some(Settings::default());
    b.keyboard = None;
    SHOWS.store(true, Ordering::Release);
}

/// The window is closed: it does not greet again.
pub(crate) fn closed(b: &mut Board) {
    SHOWS.store(false, Ordering::Release);
    let Some(w) = b.welcome.take() else {
        return;
    };
    if config().tutorial {
        change_config(|c| c.tutorial = false, "tutorial", "off");
    }
    if matches!(w.spot, Spot::News(_)) {
        news::closed();
    } else {
        news::seen();
    }
}

fn leave(b: &mut Board) {
    if b.welcome.is_some_and(|w| w.again) {
        closed(b);
        // Back on the row it was opened from, the last one: in sight.
        let mut s = Settings {
            row: ROWS.len() - 1,
            ..Settings::default()
        };
        b.settings = Some(s);
        s.follow(b.layout().view);
        b.settings = Some(s);
        // (What was set in the window shows in the list behind.)
        b.refresh();
        b.settle(true);
    } else {
        b.close();
    }
}

/// Which of the window's themes is in use (none: one of a file).
fn theme_now(c: &Config) -> Option<usize> {
    if c.custom {
        return Some(THEMES - 1);
    }
    let own = c.custom_theme.is_none();
    NoticeTheme::ALL.iter().position(|&t| own && t == c.theme)
}

fn set_theme(at: usize) {
    choose_theme(NoticeTheme::ALL.get(at).map_or("custom", |t| t.name()));
}

/// The colour an accent of the window sets. Plain green in the settings means
/// "the theme's own" (as up to 4.2.0), so that one is written a shade off it.
fn accent_at(at: usize) -> paint::Rgb {
    let mut rgb = at
        .checked_sub(1)
        .and_then(|i| ACCENT_CHOICES.get(i).copied())
        .unwrap_or(DEFAULT_ACCENT);
    if rgb == GREEN {
        rgb[2] += 1;
    }
    rgb
}

/// Which of the window's accents is in use.
fn accent_now(c: &Config) -> Option<usize> {
    let rgb = if c.custom && c.accent == DEFAULT_ACCENT {
        c.custom_accent
    } else {
        c.accent
    };
    (0..ACCENTS).find(|&i| accent_at(i) == rgb)
}

/// Which of `MAPS` is in use.
fn map_now(c: &Config) -> usize {
    MAPS.iter().position(|&m| m == c.maps).unwrap_or(0)
}

fn set_accent(at: usize) {
    let rgb = accent_at(at);
    if !config().custom {
        change_config(|c| c.accent = rgb, "accent", &hex_text(rgb));
        return;
    }
    // The custom style has its own, which the settings change too.
    super::set_custom_accent(rgb);
}

/// Where a move goes from `spot`, with these theme and accent in use (it
/// stays on its page).
fn moved(spot: Spot, nav: u32, theme: usize, accent: usize) -> Spot {
    let beside = |row: Row| {
        let at = GAME.iter().position(|&r| r == row)?;
        let to = if nav == NAV_LEFT {
            at.checked_sub(1)?
        } else {
            at + 1
        };
        GAME.get(to).map(|&r| Spot::Set(r))
    };
    let to = match (spot, nav) {
        // The themes, three across, then the accents and the sound.
        (Spot::Theme(i), NAV_LEFT) if i % ACROSS > 0 => Some(Spot::Theme(i - 1)),
        (Spot::Theme(i), NAV_RIGHT) if i % ACROSS + 1 < ACROSS && i + 1 < THEMES => {
            Some(Spot::Theme(i + 1))
        }
        (Spot::Theme(i), NAV_UP) if i >= ACROSS => Some(Spot::Theme(i - ACROSS)),
        (Spot::Theme(i), NAV_DOWN) if i + ACROSS < THEMES => Some(Spot::Theme(i + ACROSS)),
        (Spot::Theme(_), NAV_DOWN) => Some(Spot::Accent(accent)),
        (Spot::Accent(i), NAV_LEFT) if i > 0 => Some(Spot::Accent(i - 1)),
        (Spot::Accent(i), NAV_RIGHT) if i + 1 < ACCENTS => Some(Spot::Accent(i + 1)),
        (Spot::Accent(_), NAV_UP) => Some(Spot::Theme(theme.max(ACROSS))),
        (Spot::Accent(_), NAV_DOWN) => Some(Spot::Sound),
        (Spot::Sound, NAV_UP) => Some(Spot::Accent(accent)),
        (Spot::News(false), NAV_LEFT) => Some(Spot::News(true)),
        (Spot::News(true), NAV_RIGHT) => Some(Spot::News(false)),
        // The maps, side by side.
        (Spot::Maps(i), NAV_LEFT) if i > 0 => Some(Spot::Maps(i - 1)),
        (Spot::Maps(i), NAV_RIGHT) if i + 1 < MAPS.len() => Some(Spot::Maps(i + 1)),
        (Spot::Maps(_), NAV_DOWN) => Some(Spot::Set(MAP[0])),
        // What shows over the game, side by side.
        (Spot::Set(row), NAV_LEFT | NAV_RIGHT) if GAME.contains(&row) => beside(row),
        (Spot::Set(Row::LinePopup), NAV_DOWN) => Some(Spot::Set(Row::LineSize)),
        (Spot::Set(Row::LineSize), NAV_UP) => Some(Spot::Set(Row::LinePopup)),
        (Spot::Set(Row::LineSize | Row::Summary), NAV_DOWN) => Some(Spot::Next(GAME_PAGE)),
        // The buttons at the bottom: back, then forward.
        (Spot::Back(p), NAV_RIGHT) => Some(forward_button(p)),
        (Spot::Next(p), NAV_LEFT) if p > 0 => Some(Spot::Back(p)),
        (Spot::Go, NAV_LEFT) => Some(Spot::Back(PAGES - 1)),
        _ => None,
    };
    if let Some(to) = to {
        return to;
    }
    // Up and down a page's list (back's up is its button's).
    let from = match spot {
        Spot::Back(p) => forward_button(p),
        _ => spot,
    };
    for list in DOWNS {
        let Some(i) = list.iter().position(|&s| s == from) else {
            continue;
        };
        let there = |s: &Spot| match s {
            Spot::Set(Row::OwnPhotos) => photos::can(),
            _ => true,
        };
        let to = match nav {
            NAV_UP => list[..i].iter().rev().copied().find(there),
            NAV_DOWN if from == spot => list[i + 1..].iter().copied().find(there),
            _ => None,
        };
        return to.unwrap_or(spot);
    }
    spot
}

/// What is chosen is pressed.
fn choose(b: &mut Board, spot: Spot) {
    let to = match spot {
        Spot::Key | Spot::Pad => {
            let now = std::time::Instant::now();
            b.settings = Some(Settings::default());
            let wait = if spot == Spot::Key {
                Capture::Key
            } else {
                Capture::Pad {
                    armed: false,
                    held: 0,
                    since: now,
                    started: now,
                }
            };
            return super::wait_for(b, wait);
        }
        Spot::Theme(i) => return set_theme(i),
        Spot::Accent(i) => return set_accent(i),
        Spot::Maps(i) => {
            let on = MAPS[i.min(MAPS.len() - 1)];
            change_config(|c| c.maps = on, "places_on", on.name());
            return super::row_changed(b, Row::Maps);
        }
        Spot::Sound | Spot::Set(_) => {
            if let Some(row) = steps(spot) {
                settings_step(row, true);
                super::row_changed(b, row);
            }
            return;
        }
        // (On the button of the same kind on the page it goes to.)
        Spot::Next(p) => forward_button(p + 1),
        Spot::Back(p) => back_button(p.saturating_sub(1)),
        Spot::Tab(p) => first(p, theme_now(config()).unwrap_or(0)),
        Spot::Arrange => return super::open_arrange(b),
        Spot::News(false) if news::go_on() => {
            b.refresh();
            Spot::News(false)
        }
        Spot::Go | Spot::News(false) => return leave(b),
        Spot::News(true) => {
            news::seen();
            Spot::Next(0)
        }
    };
    if let Some(w) = &mut b.welcome {
        w.spot = to;
    }
}

/// The page's actions while the window shows.
pub(crate) fn input(b: &mut Board, acts: u32, pressed: u32) {
    let Some(mut w) = b.welcome else {
        return;
    };
    match b.settings.and_then(|s| s.capture) {
        // The pad's buttons are what is waited for (`pad_buttons`).
        Some(Capture::Pad { .. }) => return,
        Some(_) => {
            if pressed & NAV_BACK != 0 {
                end_capture(b);
            }
            return;
        }
        None => {}
    }
    for (bit, what) in [
        (NAV_UP, Press::Up),
        (NAV_DOWN, Press::Down),
        (NAV_LEFT, Press::Left),
        (NAV_RIGHT, Press::Right),
        (NAV_FILTER_BACK, Press::FilterBack),
        (NAV_FILTER, Press::Filter),
        (NAV_PAGE_UP, Press::PageUp),
        (NAV_PAGE_DOWN, Press::PageDown),
        (NAV_CONFIRM, Press::Confirm),
        (NAV_BACK, Press::Back),
    ] {
        if acts & bit != 0 {
            press(b, what);
        }
    }
    if pressed & NAV_BACK != 0 {
        return leave(b);
    }
    // Start (Menu, Options), the game's own pause button: the window's
    // last button, as it pauses the game to begin playing.
    if pressed & NAV_MENU != 0 {
        press(b, Press::Gear);
        return choose(b, Spot::Go);
    }
    let theme = theme_now(config()).unwrap_or(0);
    // The shoulder buttons (Tab, the triggers, Page Up and Down) turn the
    // pages, round.
    for (bits, forward) in [
        (NAV_FILTER | NAV_PAGE_DOWN, true),
        (NAV_FILTER_BACK | NAV_PAGE_UP, false),
    ] {
        if pressed & bits != 0 && page_of(w.spot) < PAGES {
            w.spot = first(turned(page_of(w.spot), forward), theme);
        }
    }
    let accent = accent_now(config()).unwrap_or(0);
    for nav in [NAV_UP, NAV_DOWN, NAV_LEFT, NAV_RIGHT] {
        if acts & nav == 0 {
            continue;
        }
        let row = slides(w.spot).filter(|_| nav & (NAV_LEFT | NAV_RIGHT) != 0);
        if let Some(row) = row {
            settings_step(row, nav == NAV_RIGHT);
            super::row_changed(b, row);
        } else {
            w.spot = match moved(w.spot, nav, theme, accent) {
                // (Up to the maps: to the one in use.)
                Spot::Maps(_) if nav == NAV_UP => Spot::Maps(map_now(config())),
                to => to,
            };
        }
    }
    b.welcome = Some(w);
    if pressed & NAV_CONFIRM != 0 {
        choose(b, w.spot);
    }
}

/// The mouse over the output (0 to 1 each way) moved or clicked; whether the
/// window is to be shown again.
pub(crate) fn pointer(b: &mut Board, x: f32, y: f32, click: bool) -> bool {
    let Some(mut w) = b.welcome else {
        return false;
    };
    if b.settings.is_some_and(|s| s.capture.is_some()) {
        if click {
            end_capture(b);
        }
        return click;
    }
    let hit = SPOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .find(|(_, [x0, y0, x1, y1], _)| (*x0..*x1).contains(&x) && (*y0..*y1).contains(&y))
        .map(|&(spot, _, back)| (spot, back));
    let Some((spot, back)) = hit else {
        return false;
    };
    // (A tab is not chosen by being over it: it would show its page.)
    if let Spot::Tab(_) = spot {
        if click {
            press(b, Press::Confirm);
            choose(b, spot);
        }
        return click;
    }
    let moved = std::mem::replace(&mut w.spot, spot) != spot;
    b.welcome = Some(w);
    if click {
        press(b, Press::Confirm);
        // The left of a stepped value steps back.
        match steps(spot) {
            Some(row) if back => settings_step(row, false),
            _ => choose(b, spot),
        }
    }
    moved || click
}

// ------------------------------------------------------------ the pads

/// A part of a pad, in a drawing `DRAWN` wide.
enum Part {
    /// The body: where its edge starts, then curves (two controls and an
    /// end each).
    Body((f32, f32), &'static [[f32; 6]]),
    Disc(f32, f32, f32),
    Box(f32, f32, f32, f32, f32),
}

/// What colour a part has.
#[derive(Clone, Copy)]
enum Ink {
    Body,
    Well,
    Light,
    Lit,
}

const DRAWN: f32 = 120.0;

/// Pads by their shapes only (no maker's marks), the button that opens the
/// list lit: one with the sticks apart, and one with a touch pad.
const PADS: [&[(Ink, Part)]; 2] = [
    &[
        (
            Ink::Body,
            Part::Body(
                (33.0, 13.0),
                &[
                    [39.0, 8.0, 46.0, 9.0, 50.0, 12.0],
                    [50.0, 12.0, 70.0, 12.0, 70.0, 12.0],
                    [74.0, 9.0, 81.0, 8.0, 87.0, 13.0],
                    [99.0, 19.0, 109.0, 45.0, 111.0, 62.0],
                    [112.0, 75.0, 104.0, 81.0, 97.0, 78.0],
                    [89.0, 75.0, 85.0, 62.0, 76.0, 58.0],
                    [76.0, 58.0, 44.0, 58.0, 44.0, 58.0],
                    [35.0, 62.0, 31.0, 75.0, 23.0, 78.0],
                    [16.0, 81.0, 8.0, 75.0, 9.0, 62.0],
                    [11.0, 45.0, 21.0, 19.0, 33.0, 13.0],
                ],
            ),
        ),
        (Ink::Well, Part::Disc(34.0, 28.0, 9.0)),
        (Ink::Light, Part::Disc(34.0, 28.0, 6.0)),
        (Ink::Well, Part::Disc(73.0, 45.0, 9.0)),
        (Ink::Light, Part::Disc(73.0, 45.0, 6.0)),
        (Ink::Light, Part::Box(44.0, 38.0, 49.0, 53.0, 1.2)),
        (Ink::Light, Part::Box(39.0, 43.0, 54.0, 48.0, 1.2)),
        (Ink::Light, Part::Disc(86.0, 20.5, 3.1)),
        (Ink::Light, Part::Disc(93.5, 28.0, 3.1)),
        (Ink::Light, Part::Disc(86.0, 35.5, 3.1)),
        (Ink::Light, Part::Disc(78.5, 28.0, 3.1)),
        (Ink::Well, Part::Disc(60.0, 21.0, 7.4)),
        (Ink::Lit, Part::Disc(60.0, 21.0, 5.6)),
    ],
    &[
        (
            Ink::Body,
            Part::Body(
                (27.0, 13.0),
                &[
                    [31.0, 9.0, 38.0, 9.0, 42.0, 11.0],
                    [42.0, 11.0, 78.0, 11.0, 78.0, 11.0],
                    [82.0, 9.0, 89.0, 9.0, 93.0, 13.0],
                    [101.0, 20.0, 110.0, 47.0, 112.0, 65.0],
                    [113.0, 78.0, 104.0, 83.0, 98.0, 77.0],
                    [92.0, 71.0, 90.0, 60.0, 82.0, 57.0],
                    [82.0, 57.0, 38.0, 57.0, 38.0, 57.0],
                    [30.0, 60.0, 28.0, 71.0, 22.0, 77.0],
                    [16.0, 83.0, 7.0, 78.0, 8.0, 65.0],
                    [10.0, 47.0, 19.0, 20.0, 27.0, 13.0],
                ],
            ),
        ),
        (Ink::Well, Part::Box(43.0, 13.0, 77.0, 33.0, 4.0)),
        (Ink::Light, Part::Box(25.7, 19.0, 30.3, 27.0, 1.2)),
        (Ink::Light, Part::Box(25.7, 30.0, 30.3, 38.0, 1.2)),
        (Ink::Light, Part::Box(18.5, 26.2, 26.5, 30.8, 1.2)),
        (Ink::Light, Part::Box(29.5, 26.2, 37.5, 30.8, 1.2)),
        (Ink::Light, Part::Disc(92.0, 20.5, 3.1)),
        (Ink::Light, Part::Disc(99.5, 28.5, 3.1)),
        (Ink::Light, Part::Disc(92.0, 36.5, 3.1)),
        (Ink::Light, Part::Disc(84.5, 28.5, 3.1)),
        (Ink::Well, Part::Disc(44.0, 47.0, 9.0)),
        (Ink::Light, Part::Disc(44.0, 47.0, 6.0)),
        (Ink::Well, Part::Disc(76.0, 47.0, 9.0)),
        (Ink::Light, Part::Disc(76.0, 47.0, 6.0)),
        (Ink::Well, Part::Disc(60.0, 41.0, 5.6)),
        (Ink::Lit, Part::Disc(60.0, 41.0, 4.2)),
    ],
];

/// The points of a body's edge, each put where it is drawn by `at`.
pub(crate) fn edge(
    from: (f32, f32),
    curves: &[[f32; 6]],
    at: impl Fn(f32, f32) -> (f32, f32),
) -> Vec<(f32, f32)> {
    const STEPS: u8 = 10;
    let mut p = from;
    let mut out = Vec::new();
    for &[ax, ay, bx, by, x, y] in curves {
        for i in 1..=STEPS {
            let t = f32::from(i) / f32::from(STEPS);
            let u = 1.0 - t;
            let on = |p: f32, a: f32, b: f32, q: f32| {
                u * u * u * p + 3.0 * u * u * t * a + 3.0 * u * t * t * b + t * t * t * q
            };
            out.push(at(on(p.0, ax, bx, x), on(p.1, ay, by, y)));
        }
        p = (x, y);
    }
    out
}

/// Both pads, the last ending at `right` and their middle at `cy`; where
/// they start. `under` is what they are drawn on.
pub(crate) fn pads(
    c: &mut paint::Canvas,
    right: f32,
    cy: f32,
    k: f32,
    accent: paint::Rgb,
    under: paint::Rgb,
) -> f32 {
    let (wide, gap) = (50.0 * k, 12.0 * k);
    let s = wide / DRAWN;
    let left = right - 2.0 * wide - gap;
    for (i, parts) in PADS.iter().enumerate() {
        let (x0, y0) = (left + i as f32 * (wide + gap), cy - 44.5 * s);
        let at = |x: f32, y: f32| (x0 + x * s, y0 + y * s);
        for (ink, part) in *parts {
            let rgb = match ink {
                Ink::Body => paint::mix(pal().white, under, 0.15),
                Ink::Well => under,
                Ink::Light => paint::mix(under, pal().white, 0.3),
                Ink::Lit => accent,
            };
            match *part {
                Part::Body(from, curves) => c.polygon(&edge(from, curves, at), rgb),
                Part::Disc(x, y, r) => {
                    let (x, y) = at(x, y);
                    c.disc(x, y, r * s, rgb);
                }
                Part::Box(ax, ay, bx, by, r) => {
                    let ((ax, ay), (bx, by)) = (at(ax, ay), at(bx, by));
                    c.rounded(ax, ay, bx, by, r * s, rgb);
                }
            }
        }
    }
    left
}

// ------------------------------------------------------------ painting

/// A font's size and weight, in the window's units.
type Pen = (f32, i32);

/// The window's picture, drawn on in units at 1080 rows.
struct Sheet {
    c: paint::Canvas,
    k: f32,
    /// Texts that did not fit, even smaller.
    cut: Vec<String>,
}

impl Sheet {
    fn font(&self, (px, weight): Pen) -> paint::Font {
        paint::font(px * self.k, weight)
    }

    fn wide(&mut self, t: &str, pen: Pen) -> f32 {
        let f = self.font(pen);
        self.c.width(t, f) / self.k
    }

    fn area(&mut self, [x0, y0, x1, y1]: Area, r: f32, rgb: paint::Rgb) {
        let k = self.k;
        self.c.rounded(x0 * k, y0 * k, x1 * k, y1 * k, r * k, rgb);
    }

    fn disc(&mut self, x: f32, y: f32, r: f32, rgb: paint::Rgb) {
        let k = self.k;
        self.c.disc(x * k, y * k, r * k, rgb);
    }

    /// Where `t` ends.
    fn text(&mut self, x: f32, top: f32, t: &str, pen: Pen, rgb: paint::Rgb) -> f32 {
        let (f, k) = (self.font(pen), self.k);
        self.c.text(x * k, top * k, t, f, rgb);
        x + self.wide(t, pen)
    }

    /// `t` as it fits in `room`: in smaller letters, at last cut.
    fn fit(&mut self, t: &str, (px, weight): Pen, room: f32) -> (String, Pen) {
        let mut pen = (px, weight);
        while self.wide(t, pen) > room && pen.0 > px * 0.76 {
            pen.0 -= 0.5;
        }
        let f = self.font(pen);
        let shown = self.c.fitted(t, f, room * self.k);
        if shown != t {
            self.cut.push(t.to_owned());
        }
        (shown, pen)
    }

    /// `t` from `x`, no wider than `room`, the small letters' middle at `cy`.
    fn line(&mut self, (x, cy): (f32, f32), t: &str, pen: Pen, rgb: paint::Rgb, room: f32) {
        let (t, pen) = self.fit(t, pen, room);
        self.text(x, small_top(cy, paint::font(pen.0, pen.1)), &t, pen, rgb);
    }

    /// The same with its middle at `x`.
    fn middle(&mut self, (x, cy): (f32, f32), t: &str, pen: Pen, rgb: paint::Rgb, room: f32) {
        let (t, pen) = self.fit(t, pen, room);
        let x = x - self.wide(&t, pen) / 2.0;
        self.text(x, small_top(cy, paint::font(pen.0, pen.1)), &t, pen, rgb);
    }

    /// A row's box, in the accent's frame when `on`; its colour.
    fn frame(&mut self, at: Area, on: bool, accent: paint::Rgb) -> paint::Rgb {
        if !on {
            self.area(at, 9.0, pal().card);
            return pal().card;
        }
        let lit = paint::mix(pal().card, pal().white, 0.07);
        self.area(at, 9.0, accent);
        self.area(grown(at, -3.0), 7.0, lit);
        lit
    }

    /// A small heading over what follows.
    fn heading(&mut self, x: f32, y: f32, t: &str) {
        self.text(x + 4.0, y, t, HEADING, pal().muted);
    }

    /// The width of a glyph drawn at `size`, in units.
    fn glyph_wide(&mut self, g: &Glyph, size: f32) -> Option<f32> {
        let mut scratch = paint::Canvas::new(1, 1)?;
        Some(glyph(&mut scratch, g, -1000.0, -1000.0, size * self.k) / self.k)
    }
}

fn grown([x0, y0, x1, y1]: Area, by: f32) -> Area {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

/// `t` with its first letter large.
pub(crate) fn large(t: &str) -> String {
    let mut chars = t.chars();
    chars.next().map_or_else(String::new, |c| {
        c.to_uppercase().collect::<String>() + chars.as_str()
    })
}

const DARK: paint::Rgb = [0x10, 0x10, 0x12];
/// Under the pictures of what shows over the game.
const SCENE: paint::Rgb = [0x3d, 0x2d, 0x4a];
const HEADING: Pen = (15.0, 600);
const NAME: Pen = (20.0, 600);
const DETAIL: Pen = (16.0, 400);
/// A row's height, and the room between rows.
const ROW: f32 = 58.0;
const GAP: f32 = 10.0;

pub(crate) fn paint(d: &BoardData, w: &Welcome, ow: u32, oh: u32) -> Option<Image> {
    let k = scale(oh)
        .min(oh as f32 / 1080.0)
        .min(ow as f32 / (WIDE + AROUND));
    let (iw, ih) = ((WIDE * k) as u32, (TALL * k) as u32);
    let mut s = Sheet {
        c: paint::Canvas::new(iw, ih)?,
        k,
        cut: Vec::new(),
    };
    let spots = draw(&mut s, d, w)?;
    if cfg!(test) {
        assert!(s.cut.is_empty(), "{:?}: {:?}", d.config.lang, s.cut);
    }
    // Where they are in the output: the window is in its middle.
    let (x0, y0) = ((ow - iw) as f32 / 2.0, (oh - ih) as f32 / 2.0);
    let x = |x: f32| (x0 + x * k) / ow as f32;
    let y = |y: f32| (y0 + y * k) / oh as f32;
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots
        .into_iter()
        .map(|(spot, [l, t, r, b], back)| (spot, [x(l), y(t), x(r), y(b)], back))
        .collect();
    let mask = gui::mask(&mut s.c, 18.0 * k, k);
    Some(Image {
        width: iw,
        height: ih,
        pixels: s.c.finish(),
        mask: Some(mask),
        alpha: None,
    })
}

fn draw(s: &mut Sheet, d: &BoardData, w: &Welcome) -> Option<Vec<Hit>> {
    use_list_look(&d.config);
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let k = s.k;
    gui::ground(&mut s.c, k);
    let (left, right) = (32.0, WIDE - 32.0);
    // The title.
    s.area([left, 28.0, left + 72.0, 100.0], 14.0, pal().badge);
    let (x, y) = ((left + 36.0) * k, 64.0 * k);
    s.c.trophy(x, y, 43.0 * k, accent, pal().badge);
    let page = page_of(w.spot);
    let (title, about) = if page == NEWS_PAGE {
        news::title(&d.config)
    } else {
        // (After the first start it is the guide, not a welcome.)
        let title = if w.again || !d.config.tutorial {
            format!("{} · {}", word(lang, "@tutorial"), host().name())
        } else {
            word(lang, "@w_title").replace("{}", host().name())
        };
        (title, word(lang, ABOUT[page]))
    };
    s.text(left + 92.0, 20.0, &title, (38.0, 600), pal().white);
    let room = right - left - 94.0;
    s.line((left + 94.0, 87.0), about, (18.0, 400), pal().muted, room);

    let mut spots = Vec::new();
    if page == NEWS_PAGE {
        news::draw(s, d, w.spot, [left, 124.0, right, TALL - 86.0], &mut spots)?;
        footer(&mut s.c, d, w, (left * k, (TALL - 43.0) * k), false, k);
        return Some(spots);
    }
    tabs(s, d, page, [left, 124.0, right, 172.0], &mut spots);
    let body = [left, 196.0, right, TALL - 86.0];
    match page {
        0 => start_page(s, d, w.spot, body, &mut spots)?,
        1 => look_page(s, d, w.spot, body, &mut spots)?,
        GAME_PAGE => game_page(s, d, w.spot, body, &mut spots)?,
        MAP_PAGE => map_tab(s, d, w.spot, body, &mut spots)?,
        ICONS_PAGE => icons_page(s, d, w.spot, body, &mut spots)?,
        EXTRAS_PAGE => extras_page(s, d, w.spot, body, &mut spots)?,
        GPS_PAGE => gps_page(s, d, w.spot, body, &mut spots)?,
        _ => list_page(s, d, w.spot, body, &mut spots)?,
    }

    // The buttons, then the prompts.
    let cy = TALL - 43.0;
    let pad = d.device != Device::Keys;
    let Prompts { filter, done, .. } = glyphs_own(d.device, &d.config);
    let ahead = forward_button(page);
    let (label, g) = if ahead == Spot::Go {
        // A pad's Start (Menu, Options) in front: it is the button's.
        (word(lang, "@w_go"), done.first().filter(|_| pad))
    } else {
        (word(lang, "@w_next"), filter.last())
    };
    let at = button(s, d, (right, cy), label, g, (true, w.spot == ahead))?;
    spots.push((ahead, at, false));
    let mut free = at[0];
    if page > 0 {
        let back = Spot::Back(page);
        let g = filter.first().filter(|_| filter.len() > 1);
        let label = large(words(lang).back);
        let at = button(s, d, (at[0] - 14.0, cy), &label, g, (false, w.spot == back))?;
        spots.push((back, at, false));
        free = at[0];
    }
    let waits = d.settings.is_some_and(|s| s.capture.is_some());
    let end = footer(&mut s.c, d, w, (left * k, cy * k), waits, k);
    super::paint_credit(&mut s.c, (end, (free - 24.0) * k), cy * k, k);
    Some(spots)
}

/// The pages' tabs, the one shown lit.
fn tabs(s: &mut Sheet, d: &BoardData, page: usize, at: Area, spots: &mut Vec<Hit>) {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let [x0, y0, x1, y1] = at;
    let gap = 10.0;
    let wide = (x1 - x0 - gap * (PAGES - 1) as f32) / PAGES as f32;
    let cy = (y0 + y1) / 2.0;
    let r = 13.0;
    for (i, key) in TABS.iter().enumerate() {
        let x = x0 + i as f32 * (wide + gap);
        let tab = [x, y0, x + wide, y1];
        let (back, front, disc, number) = if i == page {
            (accent, gui::on(accent), gui::on(accent), accent)
        } else {
            (pal().card, pal().muted, pal().track, pal().muted)
        };
        s.area(tab, 12.0, back);
        let (name, pen) = s.fit(word(lang, key), (18.0, 600), wide - 2.0 * r - 52.0);
        let start = x + (wide - 2.0 * r - 12.0 - s.wide(&name, pen)) / 2.0;
        s.disc(start + r, cy, r, disc);
        let n = (i + 1).to_string();
        s.middle((start + r, cy + 1.0), &n, (15.0, 700), number, 2.0 * r);
        let top = small_top(cy, paint::font(pen.0, pen.1));
        s.text(start + 2.0 * r + 12.0, top, &name, pen, front);
        spots.push((Spot::Tab(i), tab, false));
    }
}

/// A button at the bottom, its right end and middle at `(right, cy)`, a
/// glyph in front; filled with the accent when it is the first,
/// framed when chosen.
fn button(
    s: &mut Sheet,
    d: &BoardData,
    (right, cy): (f32, f32),
    label: &str,
    g: Option<&Glyph>,
    (first, chosen): (bool, bool),
) -> Option<Area> {
    let k = s.k;
    let g_w = match g {
        Some(g) => s.glyph_wide(g, 0.9)? + 10.0,
        None => 0.0,
    };
    let x = right - s.wide(label, NAME) - 64.0 - g_w;
    let at = [x, cy - 25.0, right, cy + 25.0];
    if chosen {
        s.area(grown(at, 6.0), 31.0, pal().white);
        s.area(grown(at, 3.0), 28.0, pal().page);
    }
    let waits = d.settings.is_some_and(|s| s.capture.is_some());
    let (back, front) = match (waits, first) {
        (true, _) => (pal().track, pal().subtle),
        (false, true) => (accent_of(&d.config), gui::on(accent_of(&d.config))),
        (false, false) => (pal().tile, pal().white),
    };
    s.area(at, 25.0, back);
    if let Some(g) = g {
        glyph(&mut s.c, g, (x + 22.0) * k, cy * k, 0.9 * k);
    }
    s.text(x + 32.0 + g_w, cy - 15.5, label, NAME, front);
    Some(at)
}

/// The first page: how the list opens, what is general, and where the
/// copies are and this window again.
fn start_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let lang = d.config.lang;
    let [x0, y0, x1, y1] = at;
    // (A little closer and lower: there are seven of them.)
    let (tall, gap) = (54.0, 7.5);
    s.heading(x0, y0, word(lang, "@w_open"));
    for (i, opens) in [Spot::Key, Spot::Pad].into_iter().enumerate() {
        let y = y0 + 32.0 + i as f32 * (tall + gap);
        let at = [x0, y, x1, y + tall];
        opener(s, d, opens, at, spot == opens)?;
        spots.push((opens, at, false));
    }
    let y = y0 + 32.0 + 2.0 * (tall + gap) + 16.0;
    s.heading(x0, y, &word(lang, "@head_general").to_uppercase());
    let mid = x0 + 1_010.0;
    for (i, &row) in START.iter().enumerate() {
        let y = y + 32.0 + i as f32 * (tall + gap);
        setting(s, d, row, [x0, y, mid, y + tall], spot, spots);
    }
    // What they make of the checklist and the list.
    let x = mid + 24.0;
    s.heading(x, y, word(lang, "@w_preview"));
    let k = s.k;
    let tall = 4.0 * (ROW + GAP) - GAP;
    let f = tall / 240.0;
    let mut rows = super::checklist_page::sample_rows(d, (x1 - x) * k, f * k)?;
    use_list_look(&d.config);
    let size = (rows.w, rows.h);
    let to = (x * k, (y + 32.0) * k);
    gui::see_through(&mut s.c, to, size, rows.words());
    s.c.lay(to.0, to.1, size, rows.words(), 9.0 * k);
    let (tall, gap) = (54.0, 7.0);
    let at = |i: f32| {
        let bottom = y1 - i * (tall + gap);
        [x0, bottom - tall, x1, bottom]
    };
    let [left, top, right, bottom] = at(2.0);
    let middle = (left + right) / 2.0;
    of_the_gear(
        s,
        lang,
        "@w_binds",
        checklist::text(lang, "@binds").0,
        [left, top, middle - GAP / 2.0, bottom],
    );
    let saves = word(lang, "@saves");
    let beside = [middle + GAP / 2.0, top, right, bottom];
    of_the_gear(s, lang, "@w_profile", saves, beside);
    of_the_gear(s, lang, "@w_copy", saves, at(1.0));
    of_the_gear(s, lang, "@w_again", word(lang, "@tutorial"), at(0.0));
    Some(())
}

/// The second page: the themes, the accents, the sound and where and how
/// long the notices show, beside a screen with one where it shows and one
/// large.
fn look_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let c = &d.config;
    let [x0, y0, x1, y1] = at;
    let mid = x0 + 968.0;
    s.heading(x0, y0, word(c.lang, "@w_theme"));
    let (gap, high) = (10.0, 128.0);
    let wide = (mid - x0 - gap * (ACROSS - 1) as f32) / ACROSS as f32;
    for i in 0..THEMES {
        let x = x0 + (i % ACROSS) as f32 * (wide + gap);
        let y = y0 + 32.0 + (i / ACROSS) as f32 * (high + gap);
        let at = [x, y, x + wide, y + high];
        theme(s, d, i, at, spot == Spot::Theme(i))?;
        spots.push((Spot::Theme(i), at, false));
    }
    let mut y = y0 + 32.0 + 2.0 * (high + gap);
    accents(s, d, [x0, y, mid, y + ROW], spot, spots);
    // (A little closer: there are six of them.)
    let step = ROW + 9.0;
    y += step;
    let at = [x0, y, mid, y + ROW];
    let back = sound(s, d, at, spot == Spot::Sound);
    spots.push((Spot::Sound, back, true));
    spots.push((Spot::Sound, at, false));
    for &row in &LOOK {
        y += step;
        setting(s, d, row, [x0, y, mid, y + ROW], spot, spots);
    }
    // The screen, with a notice as large as it is where it shows.
    let x = mid + 32.0;
    s.heading(x, y0, word(c.lang, "@w_preview"));
    let [a, b, r, e] = screen(s, (x, y0 + 32.0, x1), false);
    let f = (r - a) / 1920.0;
    let data = sample(d, c.clone());
    let place = |w: f32, h: f32| {
        let m = 28.0 * f;
        let (left, middle, right) = (a + m, (a + r - w) / 2.0, r - m - w);
        let (top, bottom) = (b + m, e - m - h);
        match c.position {
            1 => (middle, top),
            2 => (middle, bottom),
            3 => (right, bottom),
            4 => (left, top),
            5 => (left, bottom),
            _ => (right, top),
        }
    };
    // (Or where the player put it.)
    let place = |w: f32, h: f32| match c.notice_at {
        Some((px, py)) => (
            a + (f32::from(px) / 1000.0 * (r - a)).min(r - a - w).max(0.0),
            b + (f32::from(py) / 1000.0 * (e - b)).min(e - b - h).max(0.0),
        ),
        None => place(w, h),
    };
    let room = (r - a, e - b);
    picture(s, c, f, room, |k| notice_canvas(&data, k), place)?;
    preview(s, d, [x, e + 7.0 + 16.0, x1, y1])
}

/// The third page: what shows over the game, each switched over a picture
/// of it, and how far the nearby mark looks.
fn game_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let c = &d.config;
    let [x0, y0, x1, y1] = at;
    let gap = 24.0;
    let wide = (x1 - x0 - 2.0 * gap) / 3.0;
    let note_h = 52.0;
    for (i, &row) in GAME.iter().enumerate() {
        let x = x0 + i as f32 * (wide + gap);
        setting(s, d, row, [x, y0, x + wide, y0 + 64.0], spot, spots);
        let bottom = match i {
            0 => y1 - ROW - GAP,
            2 => y1 - note_h - GAP - ROW - GAP,
            _ => y1,
        };
        let card = [x, y0 + 64.0 + 12.0, x + wide, bottom];
        s.area(card, 9.0, SCENE);
        let room = (wide - 40.0, bottom - card[1] - 40.0);
        let (mx, my) = (x + wide / 2.0, (card[1] + bottom) / 2.0);
        let place = |w: f32, h: f32| (mx - w / 2.0, my - h / 2.0);
        let shown = if i == 0 {
            let mut n = sample(d, c.clone());
            n.notice = Notice::Line(Box::new(rose()));
            // (As large beside the largest as it is over the game.)
            let largest = super::LINE_WIDE * super::LINE_PART * 1.5;
            picture(
                s,
                c,
                room.0 / largest,
                room,
                |k| notice_canvas(&n, k),
                place,
            )?
        } else {
            let card = |k: f32| Some((super::corner::sample_card(c, i == 1, k)?, 16.0 * k));
            picture(s, c, 1.0, room, card, place)?
        };
        if switch(c, row) == Some(false) {
            dim(s, shown, SCENE);
        }
    }
    let size = [x0, y1 - ROW, x0 + wide, y1];
    setting(s, d, Row::LineSize, size, spot, spots);
    let x = x0 + 2.0 * (wide + gap);
    let y = y1 - note_h - GAP - ROW;
    setting(s, d, Row::NearbyRange, [x, y, x1, y + ROW], spot, spots);
    let kinds = word(c.lang, "@w_kinds");
    note(s, [x, y1 - note_h, x1, y1], (kinds, "", ""));
    Some(())
}

/// The fourth page: which map the places are on, each shown; the game's
/// minimap, and what can be done on the game's map.
fn map_tab(s: &mut Sheet, d: &BoardData, spot: Spot, at: Area, spots: &mut Vec<Hit>) -> Option<()> {
    let c = &d.config;
    let k = s.k;
    let [x0, y0, x1, y1] = at;
    s.heading(x0, y0, &word(c.lang, "@maps").to_uppercase());
    let gap = 16.0;
    let wide = (x1 - x0 - 2.0 * gap) / 3.0;
    let scene = wide - 18.0;
    let tall = scene * 9.0 / 16.0;
    // The two maps.
    let size = ((scene * k).round() as u32, (tall * k).round() as u32);
    let y = y0 + 32.0;
    let low = y + tall + 18.0 + 60.0;
    // The minimap, larger than it is.
    let (top, mid) = (low + 20.0, x0 + 1_010.0);
    let room = [mid + 24.0, top, x1, y1];
    // (The game's compass over it.)
    let strip = 62.0;
    let mini_h = y1 - top - 32.0 - strip;
    let mini_w = (mini_h * 1.8).min(room[2] - room[0] - 32.0);
    let mini = ((mini_w * k).round() as u32, (mini_h * k).round() as u32);
    let tour = map_page::tour(c, size, mini)?;
    use_list_look(c);
    s.area(room, 9.0, SCENE);
    let x = (room[0] + room[2] - mini_w) / 2.0;
    s.c.lay(x * k, (top + 16.0 + strip) * k, mini, &tour.mini, 9.0 * k);
    let at = ((room[0] + room[2]) / 2.0 * k, (top + 45.0) * k);
    map_page::compass_strip(&mut s.c, c, at, mini_w / 2.0 * k, k * 0.6, c.on_compass())?;
    use_list_look(c);
    if !c.mark {
        // Our arrow over the game, in place of the way on the minimap.
        let (cx, cy) = ((x + mini_w + room[2]) / 2.0, (room[1] + room[3]) / 2.0);
        super::guide::Mark {
            at: (cx * k, (cy - 14.0) * k),
            disc: 24.0 * k,
            r: 16.0 * k,
            turn: 0.6,
            rise: 0,
            accent: accent_of(c),
        }
        .draw(&mut s.c);
        s.middle((cx, cy + 26.0), "120 m", (15.0, 600), pal().white, 70.0);
    }
    for (i, &on) in MAPS.iter().enumerate() {
        let x = x0 + i as f32 * (wide + gap);
        let at = [x, y, x + wide, low];
        let accent = accent_of(c);
        let chosen = spot == Spot::Maps(i);
        s.frame(at, chosen, accent);
        if c.maps == on && !chosen {
            s.area(at, 9.0, paint::mix(pal().card, accent, 0.16));
        }
        let place = ((x + 9.0) * k, (y + 9.0) * k);
        match on {
            MapOn::Page => s.c.lay(place.0, place.1, size, &tour.page, 7.0 * k),
            MapOn::Game => s.c.lay(place.0, place.1, size, &tour.game, 7.0 * k),
            MapOn::Both => {
                // The left of the one, the middle of the other.
                let half = size.0 / 2 - (3.0 * k) as u32;
                let part = |from: &[u32], x: u32| -> Vec<u32> {
                    let rows = from.chunks_exact(size.0 as usize);
                    rows.flat_map(|r| &r[x as usize..(x + half) as usize])
                        .copied()
                        .collect()
                };
                let (a, b) = (part(&tour.page, size.0 / 4), part(&tour.game, size.0 / 3));
                s.c.lay(place.0, place.1, (half, size.1), &a, 7.0 * k);
                let x = place.0 + (size.0 - half) as f32;
                s.c.lay(x, place.1, (half, size.1), &b, 7.0 * k);
            }
        }
        // Its name, and at the left whether it is the one.
        let cy = low - 34.0;
        s.disc(
            x + 34.0,
            cy,
            11.0,
            if chosen { pal().white } else { pal().muted },
        );
        s.disc(x + 34.0, cy, 9.0, pal().card);
        if c.maps == on {
            s.disc(x + 34.0, cy, 11.0, accent);
            s.disc(x + 34.0, cy, 4.5, gui::on(accent));
        }
        let about = word(c.lang, ["@wm_mod", "@wm_game", "@wm_both"][i]);
        labels(
            s,
            (x + 38.0, cy),
            on.label(c.lang),
            about,
            wide - 38.0 - 40.0,
        );
        spots.push((Spot::Maps(i), at, false));
    }
    // The minimap's switch and the route's, and what can be done there.
    let rows = &MAP;
    let (high, gap) = if rows.len() > 3 {
        (46.0, 4.0)
    } else {
        (56.0, 7.0)
    };
    for (i, &row) in rows.iter().enumerate() {
        let y = top + i as f32 * (high + gap);
        setting(s, d, row, [x0, y, mid, y + high], spot, spots);
    }
    let y = top + rows.len() as f32 * (high + gap);
    let pad = d.device != Device::Keys;
    let confirm = glyphs_own(d.device, c).confirm;
    let tips = [
        ("@wm_card", None),
        ("@wm_route", confirm.into_iter().next().filter(|_| pad)),
        (
            "@wm_filter",
            map_page::opener(c, d.device).into_iter().next(),
        ),
    ];
    let rgb = if c.on_games_map() {
        pal().white
    } else {
        pal().subtle
    };
    let step = (y1 - y) / tips.len() as f32;
    for (i, (key, g)) in tips.iter().enumerate() {
        let cy = y + (i as f32 + 0.5) * step;
        let mut left = x0 + 22.0;
        if let Some(g) = g {
            glyph(&mut s.c, g, left * k, cy * k, k);
            left += s.glyph_wide(g, 1.0)?.max(28.0) + 14.0;
        } else {
            s.disc(left + 14.0, cy, 6.0, accent_of(c));
            left += 42.0;
        }
        s.line((left, cy), word(c.lang, key), (17.0, 400), rgb, mid - left);
    }
    Some(())
}

/// The fifth page: how the places' icons are drawn, how large and how opaque
/// they are, how many are on the minimap and how long a tour is, over some of
/// them from near and beside both maps with them so.
fn icons_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let (c, k) = (&d.config, s.k);
    let [x0, y0, x1, y1] = at;
    let mid = x0 + 736.0;
    s.heading(x0, y0, &word(c.lang, "@wp_icons").to_uppercase());
    let high = 70.0;
    for (i, &row) in ICONS.iter().enumerate() {
        let y = y0 + 32.0 + i as f32 * (high + 14.0);
        setting(s, d, row, [x0, y, mid, y + high], spot, spots);
    }
    // Some of them from near, on a piece of the map.
    let from = y0 + 32.0 + ICONS.len() as f32 * (high + 14.0) + 8.0;
    let near = (
        ((mid - x0) * k).round() as u32,
        ((y1 - from) * k).round() as u32,
    );
    let icons = map_page::icons_near(c, near, k)?;
    s.c.lay(x0 * k, from * k, near, &icons, 9.0 * k);
    let x = mid + 32.0;
    s.heading(x, y0, word(c.lang, "@w_preview"));
    // The game's map, and its minimap under it.
    let (top, low) = (y0 + 32.0, y1 - 272.0);
    let px = |w: f32, h: f32| ((w * k).round() as u32, (h * k).round() as u32);
    let (wide, tall) = (x1 - x - 18.0, low - 16.0 - top - 18.0);
    let mini_h = y1 - low - 32.0;
    let mini_w = mini_h * 1.8;
    let (map, mini) = (px(wide, tall), px(mini_w, mini_h));
    let shown = map_page::icons(c, map, mini)?;
    use_list_look(c);
    s.area([x, top, x1, low - 16.0], 9.0, pal().card);
    s.c.lay((x + 9.0) * k, (top + 9.0) * k, map, &shown[0], 7.0 * k);
    s.area([x, low, x1, y1], 9.0, SCENE);
    let left = (x + x1 - mini_w) / 2.0;
    s.c.lay(left * k, (low + 16.0) * k, mini, &shown[1], 9.0 * k);
    Some(())
}

/// What else the maps can show, over a corner of the game's and beside the
/// mod's own with it.
fn extras_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let (c, k) = (&d.config, s.k);
    let [x0, y0, x1, y1] = at;
    let mid = x0 + 736.0;
    s.heading(x0, y0, &word(c.lang, "@wp_extras").to_uppercase());
    let high = 60.0;
    let rows = extra_rows();
    for (i, &row) in rows.iter().enumerate() {
        let y = y0 + 32.0 + i as f32 * (high + 11.0);
        setting(s, d, row, [x0, y, mid, y + high], spot, spots);
    }
    let low = y0 + 32.0 + rows.len() as f32 * (high + 11.0) + 12.0;
    s.heading(x0, low, &word(c.lang, "@w_game_map").to_uppercase());
    let x = mid + 32.0;
    s.heading(x, y0, &word(c.lang, "@w_page_map").to_uppercase());
    let areas = [[x, y0 + 32.0, x1, y1], [x0, low + 32.0, mid, y1]];
    let sizes = areas.map(|[x0, y0, x1, y1]| {
        let px = |v: f32| ((v - 18.0) * k).round() as u32;
        (px(x1 - x0), px(y1 - y0))
    });
    let shown = map_page::extras(c, sizes, k)?;
    use_list_look(c);
    for ((at, size), picture) in areas.into_iter().zip(sizes).zip(shown.iter()) {
        s.area(at, 9.0, pal().card);
        let (x, y) = ((at[0] + 9.0) * k, (at[1] + 9.0) * k);
        s.c.lay(x, y, size, picture, 7.0 * k);
    }
    Some(())
}

/// "Better GPS": what it has, beside pictures of what each does.
fn gps_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let (c, k) = (&d.config, s.k);
    let accent = accent_of(c);
    let [x0, y0, x1, y1] = at;
    let mid = x0 + 736.0;
    s.heading(x0, y0, &word(c.lang, "@gps").to_uppercase());
    let high = 57.0;
    for (i, part) in GpsPart::ALL.into_iter().enumerate() {
        let y = y0 + 32.0 + i as f32 * (high + 9.0);
        setting(s, d, Row::OfGps(part), [x0, y, mid, y + high], spot, spots);
    }
    let end = y0 + 32.0 + GpsPart::ALL.len() as f32 * (high + 9.0);
    let note = word(c.lang, "@gps_note");
    s.line(
        (x0 + 4.0, end + 14.0),
        note,
        (16.0, 400),
        pal().subtle,
        mid - x0 - 8.0,
    );
    let x = mid + 32.0;
    s.heading(x, y0, word(c.lang, "@w_preview"));
    // Two small ones, the road, two maps of ways, and a tour beside it.
    let (top, gap) = (y0 + 32.0, 12.0);
    let (row, half) = ((y1 - top - 2.0 * gap) / 3.0, (x1 - x - gap) / 2.0);
    let of = |across: usize, down: usize| {
        let (x, y) = (
            x + across as f32 * (half + gap),
            top + down as f32 * (row + gap),
        );
        [x, y, x + half, y + row]
    };
    for (what, at) in [
        (Shot::OnFoot, of(0, 0)),
        (Shot::InVehicle, of(1, 0)),
        (Shot::Road, of(0, 1)),
        (Shot::Tour, of(1, 1)),
        (Shot::Motorways, of(0, 2)),
        (Shot::OneWay, of(1, 2)),
    ] {
        let on = matches!(spot, Spot::Set(Row::OfGps(part)) if part.shot() == what);
        s.area(at, 9.0, if on { accent } else { pal().card });
        let [x0, y0, x1, y1] = grown(at, -4.0);
        let px = |v: f32| (v * k).round() as u32;
        let size = (px(x1 - x0), px(y1 - y0));
        let picture = map_page::shot(c, what, size)?;
        s.c.lay(x0 * k, y0 * k, size, &picture, 6.0 * k);
    }
    use_list_look(c);
    Some(())
}

/// The last page: the list's window and what it shows, beside a screen
/// with the window on it as large as it is and where it stands.
fn list_page(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let c = &d.config;
    let [x0, y0, x1, _] = at;
    let mid = x0 + 736.0;
    s.heading(x0, y0, &word(c.lang, "@head_window").to_uppercase());
    let high = 70.0;
    for (i, &row) in LIST.iter().enumerate() {
        let y = y0 + 32.0 + i as f32 * (high + 14.0);
        setting(s, d, row, [x0, y, mid, y + high], spot, spots);
    }
    let y = y0 + 32.0 + LIST.len() as f32 * (high + 14.0);
    arrange_row(s, d, [x0, y, mid, y + high], spot, spots)?;
    let x = mid + 32.0;
    s.heading(x, y0, word(c.lang, "@w_preview"));
    // (Paused, the game is blurred behind the list.)
    let [a, b, r, _] = if super::elsewhere(c) {
        two_screens(s, (x, y0 + 32.0, x1))
    } else {
        screen(s, (x, y0 + 32.0, x1), true)
    };
    let f = (r - a) / 1920.0;
    let (bw, bh) = super::page_size_of(c, (1920.0, 1080.0));
    let (left, top) = match c.list_at {
        Some((px, py)) => (
            (f32::from(px) / 1000.0 * 1920.0).min(1920.0 - bw).max(0.0),
            (f32::from(py) / 1000.0 * 1080.0).min(1080.0 - bh).max(0.0),
        ),
        None => (
            super::side_offset(1920.0, bw, c.list_side),
            (1080.0 - bh) / 2.0,
        ),
    };
    let (left, top) = (a + left * f, b + top * f);
    window(s, c, [left, top, left + bw * f, top + bh * f], f);
    let what = [
        size_word(c),
        side_word(c).to_owned(),
        value_word(c, Row::SimpleView),
        value_word(c, Row::Pattern),
    ]
    .join(" · ");
    let cy = y0 + 32.0 + (x1 - x) * 9.0 / 16.0 + 30.0;
    s.middle(
        ((x + x1) / 2.0, cy),
        &what,
        (17.0, 600),
        pal().muted,
        x1 - x,
    );
    // The album's tiles, the found ones with their names always.
    let gap = 12.0;
    let wide = (x1 - x - 3.0 * gap) / 4.0;
    let (top, under) = (cy + 24.0, 34.0);
    let accent = accent_of(c);
    for (i, name) in album::examples(c.lang).into_iter().enumerate() {
        let had = i % 2 == 0;
        let x = x + i as f32 * (wide + gap);
        let bottom = top + 62.0 + under;
        s.area([x, top, x + wide, bottom], 9.0, pal().card);
        let rgb = if had {
            paint::mix(pal().card, accent, 0.6)
        } else {
            pal().track
        };
        s.area([x, top, x + wide, bottom - under], 9.0, rgb);
        let (name, rgb) = match (had, c.album_hides) {
            (true, _) => (name.as_str(), pal().white),
            (false, true) => ("???", pal().subtle),
            (false, false) => (name.as_str(), pal().muted),
        };
        let at = (x + wide / 2.0, bottom - under / 2.0);
        s.middle(at, name, (14.5, 600), rgb, wide - 16.0);
    }
    Some(())
}

/// The row with the button to the editor of the places: its name, what it does, and the button (filled with the accent, the move
/// mark in it), the confirm button before it when chosen. It stands out:
/// tinted with the accent, its mark at the left.
fn arrange_row(
    s: &mut Sheet,
    d: &BoardData,
    at: Area,
    spot: Spot,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let me = Spot::Arrange;
    let on = spot == me;
    s.frame(at, on, accent);
    let [x0, y, x1, y1] = at;
    // Tinted with the accent (not when chosen, the confirm button's disc
    // to be seen on it).
    if !on {
        s.area(at, 9.0, paint::mix(pal().card, accent, 0.1));
    }
    let k = s.k;
    super::feature_stripe(
        &mut s.c,
        [x0 + 8.0, y + 14.0, x0 + 13.0, y1 - 14.0].map(|v| v * k),
        accent,
    );
    let cy = (y + y1) / 2.0;
    let label = large(word(lang, "@enter"));
    let end = x1 - 24.0;
    let pen = (16.0, 700);
    let f = s.font(pen);
    let start = super::arrange_button(
        &mut s.c,
        (end * k, cy * k),
        &label,
        (f, 34.0 * k),
        accent,
        false,
    ) / k;
    // Chosen: the button that opens it, before it.
    let button = on
        .then(|| glyphs_own(d.device, &d.config).confirm.into_iter().next())
        .flatten();
    let left = match &button {
        Some(g) => {
            let x = start - 10.0 - s.glyph_wide(g, 1.0)?;
            glyph(&mut s.c, g, x * k, cy * k, k);
            x
        }
        None => start,
    };
    let (name, about) = (word(lang, "@arrange"), word(lang, "@arrange_about"));
    labels(s, (x0, cy), name, about, left - x0 - 22.0 - 12.0);
    spots.push((me, at, false));
    Some(())
}

/// The list's window as the pages show it, `w` x `h` pixels, at `f` of its
/// size (for the editor of the places).
pub(crate) fn list_sketch(c: &Config, (w, h): (u32, u32), f: f32) -> Option<paint::Canvas> {
    use_list_look(c);
    let mut s = Sheet {
        c: paint::Canvas::new(w, h)?,
        k: 1.0,
        cut: Vec::new(),
    };
    s.c.fill(pal().page);
    window(&mut s, c, [0.0, 0.0, w as f32, h as f32], f);
    Some(s.c)
}

/// A screen of 16:9, `x0` to `x1` wide from `y0`, with a scene of a game on
/// it, blurred when `blurred`; where the scene is.
fn screen(s: &mut Sheet, (x0, y0, x1): (f32, f32, f32), blurred: bool) -> Area {
    let outer = [x0, y0, x1, y0 + (x1 - x0) * 9.0 / 16.0];
    s.area(outer, 12.0, [0x08, 0x08, 0x0a]);
    let inner = grown(outer, -7.0);
    let [a, b, r, e] = inner;
    let (w, h) = (r - a, e - b);
    // A sky at dusk, the sun low over the sea, towers on the shore.
    s.area(inner, 0.0, [0x3a, 0x4a, 0x86]);
    s.area([a, b + h * 0.3, r, e], 0.0, [0x7a, 0x5f, 0x9e]);
    s.area([a, b + h * 0.48, r, e], 0.0, [0xc9, 0x77, 0x8a]);
    s.disc(a + w * 0.72, b + h * 0.6, h * 0.11, [0xf7, 0xc0, 0x6e]);
    s.area([a, b + h * 0.62, r, e], 0.0, [0x24, 0x4c, 0x78]);
    s.area([a, b + h * 0.66, r, b + h * 0.67], 0.0, [0x5a, 0x7d, 0xa8]);
    let towers = [0.2, 0.34, 0.26, 0.44, 0.3, 0.18, 0.24, 0.12];
    for (i, tall) in towers.into_iter().enumerate() {
        let x = a + w * (0.03 + 0.055 * i as f32);
        let top = b + h * (0.62 - tall * 0.6);
        s.area(
            [x, top, x + w * 0.045, b + h * 0.63],
            0.0,
            [0x2a, 0x22, 0x40],
        );
    }
    s.area(
        [a, b + h * 0.6, a + w * 0.5, b + h * 0.64],
        0.0,
        [0x2a, 0x22, 0x40],
    );
    if blurred {
        let k = s.k;
        s.c.blur((a * k, b * k, r * k, e * k), 5.0 * k);
    }
    inner
}

/// The game's screen, played on, and beside it a larger one for the list's
/// window: where that shows.
fn two_screens(s: &mut Sheet, (x0, y0, x1): (f32, f32, f32)) -> Area {
    let wide = x1 - x0;
    let (small, large) = (wide * 0.35, wide * 0.63);
    let middle = y0 + wide * 9.0 / 32.0;
    let half = |w: f32| w * 9.0 / 32.0;
    screen(s, (x0, middle - half(small), x0 + small), false);
    let own = [x1 - large, middle - half(large), x1, middle + half(large)];
    s.area(own, 12.0, [0x08, 0x08, 0x0a]);
    let inner = grown(own, -7.0);
    s.area(inner, 0.0, [0x1d, 0x2b, 0x45]);
    inner
}

/// The list's window, `f` of its size: its header and the checklist, as
/// its view shows it.
fn window(s: &mut Sheet, c: &Config, at: Area, f: f32) {
    let accent = accent_of(c);
    let [x0, y0, x1, y1] = at;
    let round = (18.0 * f).max(3.0);
    s.area(at, round, pal().page);
    let patterned = c.pattern != pattern::Pattern::NONE;
    if patterned || gui::worn() {
        let k = s.k;
        let (w, h) = (((x1 - x0) * k).round(), ((y1 - y0) * k).round());
        if let Some(mut own) = paint::Canvas::new(w as u32, h as u32) {
            pattern::ground(&mut own, (0.0, 0.0), (w, h), f * k);
            let size = (own.w, own.h);
            s.c.lay(x0 * k, y0 * k, size, own.words(), round * k);
            if patterned {
                *GROUND.lock().unwrap_or_else(PoisonError::into_inner) =
                    Some(((x0 * k).round() as u32, (y0 * k).round() as u32));
            }
        }
    }
    let p = 28.0 * f;
    s.area(
        [x0 + p, y0 + p, x0 + p + 64.0 * f, y0 + p + 64.0 * f],
        12.0 * f,
        pal().badge,
    );
    s.disc(x0 + p + 32.0 * f, y0 + p + 32.0 * f, 16.0 * f, accent);
    let x = x0 + p + 88.0 * f;
    let name = [x, y0 + p + 6.0 * f, x + 320.0 * f, y0 + p + 26.0 * f];
    s.area(name, 10.0 * f, paint::mix(pal().page, pal().white, 0.7));
    let bar = [x, y0 + p + 42.0 * f, x1 - p, y0 + p + 54.0 * f];
    s.area(bar, 6.0 * f, pal().track);
    let done = [x, bar[1], x + (bar[2] - x) * 0.42, bar[3]];
    s.area(done, 6.0 * f, accent);
    // The checklist's sections and lines, top down: in the simple view one
    // section open, each line with its bar and milestones; in the full one
    // "expand all" first, several open, lines without bars.
    #[derive(Clone, Copy)]
    enum Shown {
        Unfold,
        Head(bool),
        Line,
    }
    let mut shown = Vec::new();
    if !c.simple {
        shown.push(Shown::Unfold);
    }
    for part in 0..4 {
        let open = if c.simple { part == 0 } else { part < 2 };
        shown.push(Shown::Head(open));
        if open {
            shown.extend(std::iter::repeat_n(
                Shown::Line,
                if c.simple { 5 } else { 3 },
            ));
        }
    }
    let (top, bottom) = (y0 + 130.0 * f, y1 - 56.0 * f);
    let (left, right) = (x0 + p, x1 - p);
    let (gap, m) = (8.0 * f, 12.0 * f);
    let lit = paint::mix(pal().card, pal().white, 0.45);
    let mut y = top;
    for (i, what) in shown.into_iter().enumerate() {
        let high = match what {
            Shown::Unfold => 26.0,
            Shown::Head(_) => 46.0,
            Shown::Line if c.simple => 58.0,
            Shown::Line => 42.0,
        } * f;
        if y + high > bottom {
            break;
        }
        let cy = y + high / 2.0;
        match what {
            Shown::Unfold => {
                let w = 150.0 * f;
                s.area(
                    [right - w, cy - 6.0 * f, right, cy + 6.0 * f],
                    6.0 * f,
                    accent,
                );
                let w = 110.0 * f;
                s.area(
                    [left, cy - 6.0 * f, left + w, cy + 6.0 * f],
                    6.0 * f,
                    pal().track,
                );
            }
            Shown::Head(open) => {
                let head = paint::mix(pal().card, pal().white, 0.08);
                s.area([left, y, right, y + high], 9.0 * f, head);
                let mark = if open { accent } else { pal().track };
                s.disc(left + m + 7.0 * f, cy, 7.0 * f, mark);
                let x = left + 2.0 * m + 14.0 * f;
                let name = [x, cy - 7.0 * f, x + (right - x) * 0.4, cy + 7.0 * f];
                s.area(name, 7.0 * f, lit);
                let count = [right - m - 70.0 * f, cy - 6.0 * f, right - m, cy + 6.0 * f];
                s.area(count, 6.0 * f, pal().track);
            }
            Shown::Line => {
                let x = left + 18.0 * f;
                s.area([x, y, right, y + high], 9.0 * f, pal().card);
                let icon = high - 2.0 * m;
                let icon_at = [x + m, y + m, x + m + icon, y + m + icon];
                s.area(icon_at, 6.0 * f, pal().track);
                let t = x + 2.0 * m + icon;
                let end = right - m;
                if c.simple {
                    let line = [t, y + m, t + (end - t) * 0.45, y + m + 12.0 * f];
                    s.area(line, 6.0 * f, lit);
                    let fill = [0.8, 0.35, 0.6, 0.15, 1.0, 0.5][i % 6];
                    let by = y + high - m - 6.0 * f;
                    s.area([t, by, end, by + 6.0 * f], 3.0 * f, pal().track);
                    s.area([t, by, t + (end - t) * fill, by + 6.0 * f], 3.0 * f, accent);
                    // Its milestones.
                    for at in [0.25, 0.5, 0.75] {
                        let tx = t + (end - t) * at;
                        s.area(
                            [tx - f, by - 3.0 * f, tx + f, by + 9.0 * f],
                            0.0,
                            pal().muted,
                        );
                    }
                } else {
                    let line = [t, cy - 6.0 * f, t + (end - t) * 0.45, cy + 6.0 * f];
                    s.area(line, 6.0 * f, lit);
                    let count = [end - 60.0 * f, cy - 5.0 * f, end, cy + 5.0 * f];
                    s.area(count, 5.0 * f, pal().track);
                }
            }
        }
        y += high + gap;
    }
    // The prompts at the bottom.
    for j in 0..4 {
        let x = x0 + p + j as f32 * 150.0 * f;
        let y = y1 - 34.0 * f;
        s.disc(x + 10.0 * f, y, 10.0 * f, pal().track);
        s.area(
            [x + 26.0 * f, y - 5.0 * f, x + 100.0 * f, y + 5.0 * f],
            5.0 * f,
            pal().tile,
        );
    }
}

/// A sample notice's data, in `config`'s look.
fn sample(d: &BoardData, config: Config) -> NoticeData {
    let mut data = sample_data(config);
    data.entry = d.names.get(&1).cloned().or(data.entry);
    data.done = 12;
    data
}

/// A line of the checklist gone up, made up.
pub(super) fn rose() -> checklist::Rose {
    checklist::Rose {
        key: "doubloons",
        have: 34,
        of: 50,
        by: 1,
        whole: false,
        lines: (12, 42),
        today: 7,
        best: 12,
        best_now: false,
    }
}

/// A picture `make` paints at a scale, `size` times the window's but no
/// larger than `room`, where `place` puts it by its width and height; where
/// it is. (The list's look is `look`'s again after.)
fn picture(
    s: &mut Sheet,
    look: &Config,
    size: f32,
    (room_w, room_h): (f32, f32),
    make: impl Fn(f32) -> Option<(paint::Canvas, f32)>,
    place: impl Fn(f32, f32) -> (f32, f32),
) -> Option<Area> {
    let k = s.k;
    let (mut c, mut r) = make(size * k)?;
    let fit = (room_w * k / c.w as f32).min(room_h * k / c.h as f32);
    if fit < 1.0 {
        (c, r) = make(size * k * fit)?;
    }
    let (w, h) = (c.w as f32 / k, c.h as f32 / k);
    let (x, y) = place(w, h);
    gui::lay(&mut s.c, (x * k, y * k), &mut c, r, size * k * fit.min(1.0));
    use_list_look(look);
    Some([x, y, x + w, y + h])
}

/// What is in `at` faded into `under` (a picture of what is off).
fn dim(s: &mut Sheet, [x0, y0, x1, y1]: Area, under: paint::Rgb) {
    let k = s.k;
    let (w, h) = (s.c.w as usize, s.c.h as usize);
    let px = |v: f32, n: usize| ((v * k).round().max(0.0) as usize).min(n);
    let (x0, x1, y0, y1) = (px(x0, w), px(x1, w), px(y0, h), px(y1, h));
    let all = s.c.words();
    for y in y0..y1 {
        for p in &mut all[y * w + x0..y * w + x1] {
            let [b, g, r, _] = p.to_le_bytes();
            let [r, g, b] = paint::mix([r, g, b], under, 0.62);
            *p = u32::from_le_bytes([b, g, r, 0]);
        }
    }
}

/// The row of the key, or of the pad.
fn opener(s: &mut Sheet, d: &BoardData, spot: Spot, at: Area, on: bool) -> Option<()> {
    let (lang, words) = (d.config.lang, words(d.config.lang));
    let under = s.frame(at, on, accent_of(&d.config));
    let [x0, y, x1, y1] = at;
    let cy = (y + y1) / 2.0;
    let (row, name, detail) = if spot == Spot::Key {
        (Row::Key, words.set_key, words.set_key_detail)
    } else {
        (Row::Pad, words.set_pad, word(lang, "@w_pad"))
    };
    let set = d.settings.unwrap_or_default();
    let waits = match set.capture {
        Some(Capture::Key) => row == Row::Key,
        Some(Capture::Pad { .. }) => row == Row::Pad,
        _ => false,
    };
    let k = s.k;
    let place = ((x1 - 24.0) * k, cy * k);
    let value = key_or_pad(&mut s.c, d, &set, row, waits, under, place, k)? / k;
    let mut room = value - x0 - 22.0 - 18.0;
    if !waits {
        // The button, a pad's own for it in front when it is chosen.
        let button = (on && d.device != Device::Keys)
            .then(|| glyphs_own(d.device, &d.config).confirm.into_iter().next())
            .flatten();
        let label = large(words.change);
        let pen = (15.0, 600);
        let (before, after, rgb) = match &button {
            Some(g) => (4.6 + s.glyph_wide(g, 0.8)? + 7.0, 10.0, pal().white),
            None => (14.0, 14.0, pal().muted),
        };
        let end = value - 18.0;
        let start = end - before - s.wide(&label, pen) - after;
        s.area([start, cy - 15.0, end, cy + 15.0], 15.0, pal().tile);
        if let Some(g) = &button {
            glyph(&mut s.c, g, (start + 4.6) * k, cy * k, 0.8 * k);
        }
        s.text(start + before, cy - 12.5, &label, pen, rgb);
        room = start - x0 - 22.0 - 12.0;
    }
    let detail = if waits && row == Row::Pad {
        words.pad_cancel
    } else {
        detail
    };
    labels(s, (x0, cy), name, detail, room);
    Some(())
}

/// A row's name, and what it does under it, around its middle `cy`.
fn labels(s: &mut Sheet, (x0, cy): (f32, f32), name: &str, detail: &str, room: f32) {
    let (t, pen) = s.fit(name, NAME, room);
    s.text(x0 + 22.0, cy - 26.0, &t, pen, pal().white);
    let (t, pen) = s.fit(detail, DETAIL, room);
    s.text(x0 + 22.0, cy + 1.0, &t, pen, pal().muted);
}

/// A setting's row: its name and what it does, and at the right a switch's
/// pill, or its value; between arrows where left and right change it (a
/// click left of the value's middle steps back). A switch chosen has the
/// button that switches it beside it.
fn setting(s: &mut Sheet, d: &BoardData, row: Row, at: Area, spot: Spot, spots: &mut Vec<Hit>) {
    let c = &d.config;
    let (lang, w) = (c.lang, words(c.lang));
    let accent = accent_of(c);
    let me = Spot::Set(row);
    let on = spot == me;
    s.frame(at, on, accent);
    let [x0, y, x1, y1] = at;
    let cy = (y + y1) / 2.0;
    let end = x1 - 24.0;
    let value = value_word(c, row);
    let arrow = (22.0, 600);
    let arrow_w = s.wide("›", arrow);
    let arrow_rgb = if on { pal().white } else { pal().muted };
    let mut start = if let Some(lit) = switch(c, row) {
        // (Side by side, left and right go to the switch beside: no arrows.)
        let arrows = slides(me).is_some();
        let pen = (15.0, 600);
        let pill = s.wide(word(lang, "@on"), pen).max(s.wide(w.off, pen)) + 28.0;
        let right = if arrows { end - arrow_w - 12.0 } else { end };
        let at = [right - pill, cy - 14.0, right, cy + 14.0];
        let (back, front) = if lit {
            (accent, gui::on(accent))
        } else {
            (pal().track, pal().muted)
        };
        s.area(at, 14.0, back);
        s.middle((right - pill / 2.0, cy), &value, pen, front, pill - 16.0);
        let mut start = right - pill;
        if arrows {
            start -= 12.0 + arrow_w;
            s.line((start, cy), "‹", arrow, arrow_rgb, arrow_w + 1.0);
            s.line((end - arrow_w, cy), "›", arrow, arrow_rgb, arrow_w + 1.0);
        }
        start
    } else {
        let pen = (17.0, 600);
        let most = (x1 - x0) * 0.42 - 2.0 * (arrow_w + 12.0);
        let room = s.wide(&value, pen).max(150.0).min(most.max(150.0));
        let start = end - room - 2.0 * (arrow_w + 12.0);
        s.line((start, cy), "‹", arrow, arrow_rgb, arrow_w + 1.0);
        s.line((end - arrow_w, cy), "›", arrow, arrow_rgb, arrow_w + 1.0);
        let middle = (start + end) / 2.0;
        s.middle((middle, cy), &value, pen, pal().white, room + 1.0);
        spots.push((me, [start - 8.0, y, middle, y1], true));
        start
    };
    if on && switch(c, row).is_some() {
        let confirm = glyphs_own(d.device, c).confirm;
        if let Some(g) = confirm.first() {
            let gw = s.glyph_wide(g, 1.0).unwrap_or(26.0);
            let x = start - 12.0 - gw;
            let k = s.k;
            let pressed = d.pressed == Some(Press::Confirm);
            super::pressed_glyph(&mut s.c, g, x * k, cy * k, k, pressed);
            start = x;
        }
    }
    let (name, detail) = named(c, row);
    labels(s, (x0, cy), name, &detail, start - x0 - 22.0 - 16.0);
    spots.push((me, at, false));
}

/// The notices' sound, stepped through with arrows (it plays as it changes);
/// where a click steps back.
fn sound(s: &mut Sheet, d: &BoardData, at: Area, on: bool) -> Area {
    let lang = d.config.lang;
    s.frame(at, on, accent_of(&d.config));
    let [x0, y, x1, y1] = at;
    let cy = (y + y1) / 2.0;
    let pen = (18.0, 600);
    let value = d.config.sound_style.label(lang);
    let arrow = (22.0, 600);
    let end = x1 - 24.0;
    let right_arrow = end - s.wide("›", arrow);
    let value_end = right_arrow - 12.0;
    let value_start = value_end - s.wide(value, pen);
    let left_arrow = value_start - 12.0 - s.wide("‹", arrow);
    let rgb = if on { pal().white } else { pal().muted };
    s.text(left_arrow, cy - 15.5, "‹", arrow, rgb);
    s.text(value_start, cy - 13.5, value, pen, pal().white);
    s.text(right_arrow, cy - 15.5, "›", arrow, rgb);
    let (name, detail) = checklist::text(lang, "@sound_style");
    labels(s, (x0, cy), name, detail, left_arrow - x0 - 22.0 - 12.0);
    [left_arrow - 8.0, y, (value_start + value_end) / 2.0, y1]
}

/// What the settings' row `name` is for, by the text `key`.
fn of_the_gear(s: &mut Sheet, lang: Lang, key: &str, name: &str, at: Area) {
    let text = word(lang, key);
    let (before, after) = text.split_once("{}").unwrap_or((text, ""));
    note(s, at, (before, name, after));
}

/// A card with the gear and a text, its middle part bold (it is the
/// settings' word).
fn note(s: &mut Sheet, at: Area, (before, bold, after): (&str, &str, &str)) {
    let [x0, y0, x1, y1] = at;
    let (k, cy) = (s.k, (y0 + y1) / 2.0);
    s.area(at, 9.0, pal().card);
    s.disc(x0 + 38.0, cy, 16.0, pal().track);
    let (x, y) = ((x0 + 38.0) * k, cy * k);
    gear(&mut s.c, x, y, 8.0 * k, pal().muted, pal().track);
    // (The bold part is a little wider than the rest.)
    let whole = format!("{before}{bold}{after}");
    let (_, pen) = s.fit(&whole, (17.0, 400), x1 - x0 - 70.0 - 26.0);
    let top = small_top(cy, paint::font(pen.0, pen.1));
    let x = s.text(x0 + 70.0, top, before, pen, pal().muted);
    let x = s.text(x, top, bold, (pen.0, 600), pal().white);
    s.text(x, top, after, pen, pal().muted);
}

/// A notice in the look of `config` at `size`, its middle at `(x, y)`, no
/// larger than `room`.
fn notice(
    s: &mut Sheet,
    d: &BoardData,
    config: Config,
    size: f32,
    (x, y): (f32, f32),
    room: (f32, f32),
) -> Option<Area> {
    let data = sample(d, config);
    let place = |w: f32, h: f32| (x - w / 2.0, y - h / 2.0);
    picture(s, &d.config, size, room, |k| notice_canvas(&data, k), place)
}

/// A theme's tile: a small notice over its name.
fn theme(s: &mut Sheet, d: &BoardData, i: usize, at: Area, on: bool) -> Option<()> {
    let (lang, words) = (d.config.lang, words(d.config.lang));
    let accent = accent_of(&d.config);
    s.frame(at, on, accent);
    let [x0, y0, x1, y1] = at;
    let name = y1 - 41.0;
    let inner = [x0 + 9.0, y0 + 9.0, x1 - 9.0, name - 8.0];
    s.area(inner, 6.0, pal().track);
    let (mx, my) = ((x0 + x1) / 2.0, (inner[1] + inner[3]) / 2.0);
    let room = inner[2] - inner[0] - 16.0;
    match NoticeTheme::ALL.get(i) {
        Some(&theme) => {
            let mut config = d.config.clone();
            (config.theme, config.custom, config.custom_theme) = (theme, false, None);
            let high = inner[3] - inner[1] - 6.0;
            notice(s, d, config, 0.52, (mx, my), (room, high))?;
        }
        None => {
            let k = s.k;
            let (x, y) = ((mx - 51.0) * k, (my - 11.0) * k);
            gear(&mut s.c, x, y, 12.0 * k, pal().white, pal().track);
            for (j, at) in [4, 7, 2].into_iter().enumerate() {
                let x = mx - 17.0 + 30.0 * j as f32;
                s.disc(x, my - 11.0, 9.0, ACCENT_CHOICES[at]);
            }
            let own = word(lang, "@w_own");
            s.middle((mx, my + 20.0), own, (14.0, 400), pal().muted, room);
        }
    }
    let (back, front) = if theme_now(&d.config) == Some(i) {
        (accent, gui::on(accent))
    } else {
        (pal().track, pal().muted)
    };
    s.area([x0 + 9.0, name, x1 - 9.0, name + 32.0], 16.0, back);
    let label = words.themes.get(i).copied().unwrap_or(words.custom);
    s.middle((mx, name + 16.0), label, (16.0, 600), front, room);
    Some(())
}

fn accents(s: &mut Sheet, d: &BoardData, at: Area, spot: Spot, spots: &mut Vec<Hit>) {
    let (lang, words) = (d.config.lang, words(d.config.lang));
    let accent = accent_of(&d.config);
    let under = s.frame(at, matches!(spot, Spot::Accent(_)), accent);
    let [x0, y, x1, y1] = at;
    let cy = (y + y1) / 2.0;
    let now = accent_now(&d.config);
    let (step, r) = (36.0, 11.0);
    let first = x1 - 24.0 - r - step * (ACCENT_CHOICES.len() - 1) as f32;
    let (label, pen) = (word(lang, "@w_from"), (15.0, 600));
    let end = first - r - 14.0;
    let start = end - s.wide(label, pen) - 28.0;
    let pill = [start, cy - 15.0, end, cy + 15.0];
    if spot == Spot::Accent(0) {
        s.area(grown(pill, 5.0), 20.0, pal().white);
        s.area(grown(pill, 2.5), 17.5, under);
    }
    let (back, front) = if now == Some(0) {
        (accent, gui::on(accent))
    } else {
        (pal().track, pal().muted)
    };
    s.area(pill, 15.0, back);
    s.text(start + 14.0, cy - 12.5, label, pen, front);
    spots.push((Spot::Accent(0), [start, y, end + 4.0, y1], false));
    for (i, &rgb) in ACCENT_CHOICES.iter().enumerate() {
        let x = first + step * i as f32;
        // A ring around the one chosen, a dot in the one in use.
        if spot == Spot::Accent(i + 1) {
            s.disc(x, cy, r + 5.5, pal().white);
            s.disc(x, cy, r + 3.0, under);
        }
        s.disc(x, cy, r, rgb);
        if now == Some(i + 1) {
            s.disc(x, cy, 4.5, DARK);
        }
        let half = step / 2.0;
        spots.push((Spot::Accent(i + 1), [x - half, y, x + half, y1], false));
    }
    let room = start - x0 - 22.0 - 12.0;
    labels(s, (x0, cy), words.set_accent, words.set_accent_detail, room);
}

/// How an unlocked one shows, large.
fn preview(s: &mut Sheet, d: &BoardData, at: Area) -> Option<()> {
    let [x0, y0, x1, y1] = at;
    s.area(at, 9.0, SCENE);
    let mx = (x0 + x1) / 2.0;
    let at = (mx, (y0 + y1 - 64.0) / 2.0 + 4.0);
    let room = (x1 - x0 - 60.0, y1 - y0 - 104.0);
    notice(s, d, d.config.clone(), 1.6, at, room)?;
    // How long it stays, of the longest it can.
    let (long, pen) = (value_word(&d.config, Row::Seconds), (15.0, 600));
    let (left, right, cy) = (x0 + 90.0, x1 - 90.0 - 44.0, y1 - 54.0);
    let most = super::SECONDS[super::SECONDS.len() - 1] as f32;
    let part = (d.config.seconds as f32 / most).min(1.0);
    s.area(
        [left, cy - 3.0, right, cy + 3.0],
        3.0,
        paint::mix(SCENE, [0xff; 3], 0.18),
    );
    let till = left + (right - left) * part;
    let mut accent = accent_of(&d.config);
    let mut shown = word(d.config.lang, "@w_shown");
    if gui::worn() {
        accent = gui::read_on(SCENE, accent);
        // (The list has the theme's colours then, not the notice's.)
        shown = shown.split(['.', '。', '，']).next().unwrap_or(shown);
    }
    s.area([left, cy - 3.0, till, cy + 3.0], 3.0, accent);
    s.line((right + 12.0, cy), &long, pen, [0xff; 3], 60.0);
    let room = x1 - x0 - 40.0;
    s.middle((mx, y1 - 25.0), shown, DETAIL, [0xd9, 0xcf, 0xe2], room);
    Some(())
}

fn footer(
    c: &mut paint::Canvas,
    d: &BoardData,
    w: &Welcome,
    (x, cy): (f32, f32),
    waits: bool,
    k: f32,
) -> f32 {
    let (lang, words) = (d.config.lang, words(d.config.lang));
    let rgb = pal().muted;
    if waits {
        let esc = [Glyph::Key("Esc".into())];
        return pressed_prompt(c, &esc, words.cancel, x, cy, k, rgb, &[]);
    }
    let Prompts {
        mut choose,
        confirm,
        back,
        filter,
        done,
        ..
    } = glyphs_own(d.device, &d.config);
    let keys = d.device == Device::Keys;
    if keys {
        choose.splice(2..2, [Glyph::Key("←".into()), Glyph::Key("→".into())]);
    }
    // The glyphs shown pressed: by what each does, or all for one thing.
    let lit = |what: &[Press], n: usize| -> Vec<usize> {
        let at = d.pressed.and_then(|p| what.iter().position(|&w| w == p));
        match at {
            Some(i) if n == what.len() => vec![i],
            Some(_) => (0..n).collect(),
            None => Vec::new(),
        }
    };
    // (The mouse is beside the keys.)
    let moves = [Press::Up, Press::Down, Press::Left, Press::Right];
    let mut moving = lit(&moves, choose.len().min(moves.len()));
    moving.truncate(1);
    let next = word(lang, "@w_next").to_lowercase();
    let does: &str = match w.spot {
        Spot::Key | Spot::Pad | Spot::Sound | Spot::Set(_) => words.change,
        Spot::Next(_) => &next,
        Spot::Back(_) => words.back,
        Spot::Arrange | Spot::News(true) => word(lang, "@enter"),
        Spot::News(false) if news::more(&d.config) => &next,
        Spot::News(false) => words.close,
        _ => word(lang, "@w_pick"),
    };
    let sides = [Press::FilterBack, Press::Filter];
    let mut prompts = vec![
        (&choose[..], words.choose, moving),
        (&confirm[..], does, lit(&[Press::Confirm], confirm.len())),
    ];
    let news = matches!(w.spot, Spot::News(_));
    if !news {
        prompts.push((&filter[..], words.section_jump, lit(&sides, filter.len())));
    }
    if !keys && !news {
        prompts.push((&done[..], word(lang, "@w_go"), lit(&[Press::Gear], 1)));
    }
    // (On the button that closes too, once is enough.)
    if w.spot != Spot::News(false) || news::more(&d.config) {
        prompts.push((&back[..1], words.close, lit(&[Press::Back], 1)));
    }
    let mut x = x;
    for (glyphs, label, lit) in prompts {
        x = pressed_prompt(c, glyphs, label, x, cy, k, rgb, &lit) + 34.0 * k;
    }
    x - 34.0 * k
}

/// What a text's second half says (after its "|"), else the text.
fn about(lang: Lang, key: &str) -> &'static str {
    let (name, about) = checklist::text(lang, key);
    if about.is_empty() { name } else { about }
}

/// A picture as a PNG file, for the pictures the tests write.
#[cfg(test)]
pub(crate) fn tests_png(path: &std::path::Path, w: u32, h: u32, rgb: &[[u8; 3]]) {
    tests::png(path, w, h, rgb);
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::super::{Column, Filter, Progress};
    use super::*;

    /// Every spot, by moving on its page, turning pages and the buttons.
    fn reached() -> Vec<Spot> {
        let mut seen = vec![Spot::Next(0)];
        let mut i = 0;
        while i < seen.len() {
            let at = seen[i];
            let page = page_of(at);
            let mut to: Vec<Spot> = [NAV_UP, NAV_DOWN, NAV_LEFT, NAV_RIGHT]
                .into_iter()
                .map(|nav| moved(at, nav, 4, 2))
                .collect();
            to.push(first(turned(page, true), 4));
            to.push(first(turned(page, false), 4));
            match at {
                Spot::Next(p) => to.push(forward_button(p + 1)),
                Spot::Back(p) => to.push(back_button(p - 1)),
                _ => {}
            }
            for spot in to {
                if !seen.contains(&spot) {
                    seen.push(spot);
                }
            }
            i += 1;
        }
        seen
    }

    #[test]
    fn every_spot_is_reached() {
        let seen = reached();
        // The openers, four settings and the button; the themes, accents,
        // the sound, four settings and two buttons; five settings and two
        // buttons; three maps, four settings and two buttons; six settings
        // and two buttons; six and two; nine and two; six, the places' editor and two
        // buttons.
        let look = THEMES + ACCENTS + 1 + 4 + 2;
        assert_eq!(seen.len(), 8 + look + 7 + 9 + 8 + 8 + 11 + 9);
        for page in 0..PAGES {
            assert!(seen.contains(&first(page, 4)));
            assert!(seen.contains(&forward_button(page)));
            // Moving stays on the page.
            for &spot in seen.iter().filter(|&&s| page_of(s) == page) {
                for nav in [NAV_UP, NAV_DOWN, NAV_LEFT, NAV_RIGHT] {
                    assert_eq!(page_of(moved(spot, nav, 4, 2)), page, "{spot:?}");
                }
            }
        }
        // Down each list and back up.
        for list in DOWNS {
            for pair in list.windows(2) {
                assert_eq!(moved(pair[0], NAV_DOWN, 4, 2), pair[1]);
                assert_eq!(moved(pair[1], NAV_UP, 4, 2), pair[0]);
            }
        }
        assert_eq!(moved(Spot::Accent(9), NAV_UP, 4, 2), Spot::Theme(4));
        assert_eq!(moved(Spot::Accent(9), NAV_DOWN, 4, 2), Spot::Sound);
        assert_eq!(moved(Spot::Sound, NAV_UP, 4, 2), Spot::Accent(2));
        assert_eq!(moved(Spot::Theme(0), NAV_LEFT, 4, 2), Spot::Theme(0));
        // The overlays side by side, the range under the last.
        let game = GAME.map(Spot::Set);
        assert_eq!(moved(game[0], NAV_RIGHT, 4, 2), game[1]);
        assert_eq!(moved(game[2], NAV_LEFT, 4, 2), game[1]);
        assert_eq!(moved(game[2], NAV_RIGHT, 4, 2), game[2]);
        assert_eq!(moved(game[1], NAV_DOWN, 4, 2), Spot::Next(GAME_PAGE));
        let size = Spot::Set(Row::LineSize);
        assert_eq!(moved(game[0], NAV_DOWN, 4, 2), size);
        assert_eq!(moved(size, NAV_UP, 4, 2), game[0]);
        assert_eq!(moved(size, NAV_DOWN, 4, 2), Spot::Next(GAME_PAGE));
        // The buttons: back beside forward, both up to the last setting.
        let back = Spot::Back(PAGES - 1);
        assert_eq!(moved(Spot::Go, NAV_LEFT, 4, 2), back);
        assert_eq!(moved(back, NAV_RIGHT, 4, 2), Spot::Go);
        assert_eq!(moved(back, NAV_UP, 4, 2), Spot::Arrange);
        let view = Spot::Set(Row::AlbumHides);
        assert_eq!(moved(view, NAV_DOWN, 4, 2), Spot::Arrange);
        assert_eq!(moved(Spot::Arrange, NAV_DOWN, 4, 2), Spot::Go);
        assert_eq!(page_of(Spot::Arrange), PAGES - 1);
        let sound = Spot::Set(Row::Sound);
        assert_eq!(moved(sound, NAV_DOWN, 4, 2), Spot::Next(1));
        assert_eq!(moved(Spot::Next(0), NAV_LEFT, 4, 2), Spot::Next(0));
        // The pages turn round.
        assert_eq!(turned(PAGES - 1, true), 0);
        assert_eq!(turned(0, false), PAGES - 1);
        assert_eq!(forward_button(PAGES - 1), Spot::Go);
        assert_eq!(back_button(0), Spot::Next(0));
    }

    /// The settings of a page's list.
    fn page_list(page: usize) -> Vec<Spot> {
        let list = DOWNS[page].iter().copied();
        list.filter(|s| matches!(s, Spot::Set(_))).collect()
    }

    /// All the gear has is here, once (what is not set but done is told of
    /// on the first page), and no text of a page is there twice.
    #[test]
    fn each_setting_is_here_once() {
        let mut here = vec![Row::Key, Row::Pad, Row::Theme, Row::SoundStyle];
        here.extend([Row::NearbyRange, Row::LineSize, Row::Arrange, Row::Maps]);
        here.extend(START.into_iter().chain(LOOK).chain(GAME));
        here.extend(MAP.into_iter().chain(ICONS).chain(EXTRAS).chain(LIST));
        // (Those of "Better GPS" are on its own tab.)
        let gps = GpsPart::ALL.map(Row::OfGps);
        here.extend(gps);
        let on_page = page_list(GPS_PAGE);
        assert_eq!(on_page, gps.map(Spot::Set));
        for (i, row) in here.iter().enumerate() {
            assert!(!here[..i].contains(row), "{row:?} twice");
        }
        let mut told = vec![Row::Binds, Row::Saves, Row::Tutorial];
        told.extend([Row::Export, Row::Import, Row::Fit, Row::FitAll]);
        told.extend([Row::ClearTrail, Row::LangFile]);
        for row in ROWS.iter().filter(|r| !r.is_head()) {
            assert!(here.contains(row) != told.contains(row), "{row:?}");
        }
        for lang in Lang::ALL {
            let c = Config {
                lang,
                ..Config::default()
            };
            let mut said: Vec<String> = ABOUT.map(|k| word(lang, k).to_owned()).to_vec();
            said.extend(["@wm_mod", "@wm_game", "@wm_both"].map(|k| word(lang, k).to_owned()));
            said.extend(["@wm_card", "@wm_route", "@wm_filter"].map(|k| word(lang, k).to_owned()));
            for row in START
                .into_iter()
                .chain(LOOK)
                .chain(GAME)
                .chain(MAP)
                .chain(ICONS)
                .chain(EXTRAS)
                .chain(gps)
                .chain(LIST)
            {
                let (name, about) = named(&c, row);
                said.extend([name.to_owned(), about]);
            }
            for (i, text) in said.iter().enumerate() {
                assert!(!said[..i].contains(text), "{lang:?}: {text}");
            }
        }
    }

    #[test]
    fn what_steps_is_a_row_of_the_gear() {
        let rows = START.into_iter().chain(LOOK).chain(GAME).chain(MAP);
        for row in rows.chain(ICONS).chain(EXTRAS).chain(LIST) {
            assert_eq!(steps(Spot::Set(row)), Some(row));
        }
        assert_eq!(steps(Spot::Sound), Some(Row::SoundStyle));
        assert_eq!(steps(Spot::Go), None);
        // The overlays' switches are side by side: left and right go there.
        assert_eq!(slides(Spot::Set(Row::Nearby)), None);
        for row in [Row::NearbyRange, Row::LineSize] {
            assert_eq!(slides(Spot::Set(row)), Some(row));
        }
        let mut c = Config {
            list_w: 100,
            list_h: 100,
            ..Config::default()
        };
        assert_eq!(size_word(&c), "100%");
        c.list_side = 9;
        assert_eq!(side_word(&c), word(c.lang, "@side_right"));
    }

    #[test]
    fn the_accents_are_told_apart() {
        let mut c = Config::default();
        for i in 0..ACCENTS {
            c.accent = accent_at(i);
            assert_eq!(accent_now(&c), Some(i));
        }
        c.accent = DEFAULT_ACCENT;
        c.custom = true;
        for i in 0..ACCENTS {
            c.custom_accent = accent_at(i);
            assert_eq!(accent_now(&c), Some(i));
        }
        // One chosen over a look with an accent of its own stays.
        c.custom = false;
        c.theme = NoticeTheme::PlayStation;
        use_list_look(&c);
        for i in 1..ACCENTS {
            c.accent = accent_at(i);
            assert_eq!(accent_of(&c), accent_at(i));
            // Read back from the file it is the same one.
            let text = format!("accent = {}", hex_text(c.accent));
            assert_eq!(crate::parse_config(&text).0.accent, c.accent);
        }
        // A file of 4.2.0 where nobody chose a colour has the theme's now.
        let old = crate::parse_config("accent = #6BBF3A").0;
        assert_eq!(old.accent, DEFAULT_ACCENT);
        c.accent = accent_at(0);
        assert_ne!(accent_of(&c), DEFAULT_ACCENT);
    }

    pub(super) fn data(config: Config, device: Device, spot: Spot) -> BoardData {
        BoardData {
            aside: None,
            games_map: false,
            items: Vec::new(),
            got: Progress::new(),
            config,
            names: BTreeMap::new(),
            selected: 0,
            scroll: 0.0,
            filter: Filter::All,
            search: String::new(),
            focus: false,
            all: false,
            keyboard: None,
            cursor: 0,
            settings: Some(Settings::default()),
            welcome: Some(Welcome { spot, again: false }),
            arrange: None,
            entry: None,
            more: None,
            on_gear: false,
            whole: None,
            found: None,
            no_pack: false,
            on_map: false,
            photo: false,
            turns: false,
            here: false,
            pressed: None,
            device,
            other: Column::default(),
            deep: false,
            line: None,
            group: None,
            album: album::At::NEW,
            icons: BTreeMap::new(),
            offset: 0,
        }
    }

    /// The settings of a look all other than at first.
    fn other(lang: Lang) -> Config {
        Config {
            lang,
            checklist: checklist::Source::Button,
            veil: false,
            edit: true,
            achievements: false,
            theme: NoticeTheme::PlayStation,
            accent: ACCENT_CHOICES[4],
            position: 5,
            seconds: 12,
            line_popup: false,
            line_size: 150,
            summary: false,
            nearby_range: 100,
            maps: MapOn::Game,
            minimap: Some(false),
            same_filter: false,
            album_hides: true,
            mark: false,
            found_sound: super::super::FoundSound::Off,
            icon_theme: super::super::IconTheme::Pixelart,
            icon_size: 150,
            icon_opacity: 50,
            minimap_most: super::super::ALL_ICONS,
            search_circle: 60,
            tour_length: 20,
            map_colors: map_page::MapColors::Night,
            progress_panel: true,
            trail: true,
            shop_visits: true,
            teleport: true,
            own_photos: 500,
            photos_told: true,
            gps: super::super::Gps {
                on_foot: 50,
                in_vehicle: 200,
                arrows: true,
                arrow_color: super::super::ArrowColor::Yellow,
                keep_goal: true,
                short_tours: true,
                no_motorways: true,
                wrong_way: true,
                signals: true,
            },
            list_w: 70,
            list_h: 70,
            list_side: 1,
            simple: false,
            pattern: pattern::Pattern::parse("halloween").unwrap(),
            ..Config::default()
        }
    }

    /// What a setting changes is seen on its page, besides in its own row.
    #[test]
    fn each_change_is_seen() {
        type Change = fn(&mut Config);
        let of_gps = |part| Spot::Set(Row::OfGps(part));
        let changes: [(Spot, Change); 46] = [
            (Spot::Set(Row::Second), |c| c.second = 99),
            (Spot::Set(Row::Checklist), |c| {
                c.checklist = checklist::Source::Button
            }),
            (Spot::Set(Row::Checklist), |c| {
                c.checklist = checklist::Source::Hand
            }),
            (Spot::Set(Row::Veil), |c| c.veil = !c.veil),
            (Spot::Set(Row::Achievements), |c| {
                c.achievements = !c.achievements
            }),
            (Spot::Set(Row::Edit), |c| c.edit = !c.edit),
            (Spot::Theme(2), |c| c.theme = NoticeTheme::PlayStation),
            (Spot::Accent(4), |c| c.accent = accent_at(4)),
            (Spot::Set(Row::Position), |c| c.position = 5),
            (Spot::Set(Row::Seconds), |c| c.seconds += 1),
            (Spot::Set(Row::LinePopup), |c| c.line_popup = !c.line_popup),
            (Spot::Set(Row::LineSize), |c| c.line_size = 110),
            (Spot::Set(Row::Summary), |c| c.summary = !c.summary),
            (Spot::Set(Row::Nearby), |c| c.nearby = !c.nearby),
            (Spot::Set(Row::NearbyRange), |c| c.nearby_range = 200),
            (Spot::Set(Row::Minimap), |c| {
                c.minimap = Some(!c.on_minimap())
            }),
            (Spot::Set(Row::Compass), |c| {
                c.compass = Some(!c.on_compass())
            }),
            (Spot::Set(Row::SameFilter), |c| {
                c.same_filter = !c.same_filter
            }),
            (Spot::Set(Row::Mark), |c| c.mark = !c.mark),
            (Spot::Set(Row::IconTheme), |c| {
                c.icon_theme = super::super::IconTheme::Glass
            }),
            (Spot::Set(Row::IconSize), |c| c.icon_size = 110),
            (Spot::Set(Row::IconOpacity), |c| c.icon_opacity = 90),
            (Spot::Set(Row::MinimapMost), |c| c.minimap_most = 5),
            (Spot::Set(Row::SearchCircle), |c| c.search_circle = 50),
            (Spot::Set(Row::TourLength), |c| c.tour_length = 15),
            (Spot::Set(Row::MapColors), |c| {
                c.map_colors = map_page::MapColors::Night
            }),
            (Spot::Set(Row::Panel), |c| c.progress_panel = true),
            (Spot::Set(Row::Trail), |c| c.trail = true),
            (Spot::Set(Row::Visits), |c| c.shop_visits = true),
            (Spot::Set(Row::Teleport), |c| c.teleport = true),
            (Spot::Set(Row::OwnPhotos), |c| c.own_photos = 250),
            (Spot::Maps(0), |c| c.maps = MapOn::Page),
            (of_gps(GpsPart::OnFoot), |c| c.gps.on_foot = 110),
            (of_gps(GpsPart::InVehicle), |c| c.gps.in_vehicle = 90),
            (of_gps(GpsPart::Arrows), |c| c.gps.arrows = true),
            // (Seen with the arrows.)
            (of_gps(GpsPart::ArrowColor), |c| {
                c.gps.arrows = true;
                c.gps.arrow_color = super::super::ArrowColor::Blue;
            }),
            (of_gps(GpsPart::Signals), |c| c.gps.signals = true),
            (of_gps(GpsPart::NoMotorways), |c| c.gps.no_motorways = true),
            (of_gps(GpsPart::WrongWay), |c| c.gps.wrong_way = true),
            (of_gps(GpsPart::KeepGoal), |c| c.gps.keep_goal = true),
            (of_gps(GpsPart::ShortTours), |c| c.gps.short_tours = true),
            (Spot::Set(Row::WindowSize), |c| {
                (c.list_w, c.list_h) = (80, 80)
            }),
            (Spot::Set(Row::WindowSide), |c| c.list_side = 1),
            (Spot::Set(Row::Pattern), |c| {
                c.pattern = c.pattern.step(true)
            }),
            (Spot::Set(Row::SimpleView), |c| c.simple = !c.simple),
            (Spot::Set(Row::AlbumHides), |c| {
                c.album_hides = !c.album_hides
            }),
        ];
        let drawn = |config: &Config, spot: Spot| {
            let d = data(config.clone(), Device::Xbox, spot);
            let mut s = Sheet {
                c: paint::Canvas::new(WIDE as u32, TALL as u32).unwrap(),
                k: 1.0,
                cut: Vec::new(),
            };
            let spots = draw(&mut s, &d, &Welcome { spot, again: false }).unwrap();
            (s.c.words().to_vec(), spots)
        };
        for (i, (spot, change)) in changes.into_iter().enumerate() {
            let before = Config::default();
            let mut after = before.clone();
            change(&mut after);
            assert!(before != after, "{i} {spot:?}");
            let ((a, spots), (b, _)) = (drawn(&before, spot), drawn(&after, spot));
            let own = spots.iter().filter(|h| h.0 == spot).map(|h| h.1);
            let own = own.reduce(|a, b| {
                [
                    a[0].min(b[0]),
                    a[1].min(b[1]),
                    a[2].max(b[2]),
                    a[3].max(b[3]),
                ]
            });
            let [x0, y0, x1, y1] = own.unwrap();
            let wide = WIDE as usize;
            let seen = (a.iter().zip(&b).enumerate())
                .filter(|(at, (a, b))| {
                    let (x, y) = ((at % wide) as f32, (at / wide) as f32);
                    a != b && !((x0..x1).contains(&x) && (y0..y1).contains(&y))
                })
                .count();
            assert!(seen > 80, "{i} {spot:?}: {seen}");
        }
    }

    /// The version is on every page of the tour, whatever the language and
    /// what it is steered with: at least its number has room.
    #[test]
    fn the_version_has_room() {
        for lang in Lang::ALL {
            for device in [Device::Xbox, Device::PlayStation, Device::Keys] {
                for page in 0..PAGES {
                    let config = Config {
                        lang,
                        ..Config::default()
                    };
                    let spot = forward_button(page);
                    let d = data(config, device, spot);
                    let mut s = Sheet {
                        c: paint::Canvas::new(WIDE as u32, TALL as u32).unwrap(),
                        k: 1.0,
                        cut: Vec::new(),
                    };
                    let w = Welcome { spot, again: false };
                    let left = |h: &Hit| matches!(h.0, Spot::Next(_) | Spot::Back(_) | Spot::Go);
                    let spots = draw(&mut s, &d, &w).unwrap();
                    let free = spots.iter().filter(|h| left(h)).map(|h| h.1[0]);
                    let free = free.fold(f32::MAX, f32::min) - 24.0;
                    let end = footer(&mut s.c, &d, &w, (32.0, TALL - 43.0), false, 1.0);
                    let wide = s.c.width("5.0.0", paint::font(15.0, 400));
                    assert!(free - wide > end + 24.0, "{lang:?} {device:?} {page}");
                }
            }
        }
    }

    /// The snow falls in the list's window, and only there.
    #[test]
    fn it_snows_in_the_lists_window() {
        let spot = Spot::Set(Row::Pattern);
        let config = Config {
            pattern: pattern::Pattern::parse("christmas").unwrap(),
            ..Config::default()
        };
        let d = data(config, Device::Xbox, spot);
        assert!(super::super::snows_on(&d));
        let w = Welcome { spot, again: false };
        let paint = || paint(&d, &w, 1920, 1080);
        let plain = paint().unwrap();
        let wide = plain.width as usize;
        // (The ground last painted is kept for all: a test beside this one
        // may have just painted another, so a few tries.)
        let fell = (0..20).any(|_| {
            let still = pattern::Still::default();
            let snowed = pattern::snowed(&still, (1920, 1080), ground_at, paint).unwrap();
            let on: Vec<usize> = (0..plain.pixels.len())
                .filter(|&i| plain.pixels[i] != snowed.pixels[i])
                .collect();
            on.len() > 100
                && (on.iter()).all(|i| i % wide > 800 && (200..760).contains(&(i / wide)))
        });
        assert!(fell);
        let mut start = data(Config::default(), Device::Xbox, Spot::Key);
        start.config.pattern = d.config.pattern;
        assert!(!super::super::snows_on(&start));
    }

    /// Each page in every language, switches on and off: no text is cut,
    /// and what it shows to choose is what moving there reaches.
    #[test]
    #[cfg_attr(feature = "portable", ignore = "measured with Windows' own letters")]
    fn every_page_is_painted() {
        let seen = reached();
        let mut cut = Vec::new();
        for lang in Lang::ALL {
            for page in 0..PAGES {
                for (device, on) in [(Device::PlayStation, true), (Device::Keys, false)] {
                    let config = Config {
                        lang,
                        line_popup: on,
                        summary: on,
                        nearby: on,
                        veil: on,
                        simple: on,
                        edit: on,
                        mark: on,
                        maps: if on { MapOn::Both } else { MapOn::Page },
                        pattern: pattern::Pattern::NONE.step(!on),
                        list_side: u8::from(on),
                        ..Config::default()
                    };
                    let spot = forward_button(page);
                    let d = data(config, device, spot);
                    let k = 1.0;
                    let mut s = Sheet {
                        c: paint::Canvas::new(WIDE as u32, TALL as u32).unwrap(),
                        k,
                        cut: Vec::new(),
                    };
                    let spots = draw(&mut s, &d, &Welcome { spot, again: false }).unwrap();
                    cut.extend(s.cut.iter().map(|t| format!("{lang:?} {page}: {t}")));
                    let mut shown: Vec<Spot> = Vec::new();
                    for &(spot, [x0, y0, x1, y1], _) in &spots {
                        assert!(x0 >= 0.0 && y0 >= 0.0 && x1 <= WIDE && y1 <= TALL);
                        if !matches!(spot, Spot::Tab(_)) && !shown.contains(&spot) {
                            shown.push(spot);
                        }
                    }
                    let mut wanted: Vec<Spot> = seen
                        .iter()
                        .copied()
                        .filter(|&s| page_of(s) == page)
                        .collect();
                    let key = |s: &Spot| format!("{s:?}");
                    shown.sort_by_key(key);
                    wanted.sort_by_key(key);
                    assert_eq!(shown, wanted, "{lang:?} {page}");
                    // Each setting chosen (a switch with its button beside it).
                    for spot in wanted {
                        if !matches!(spot, Spot::Set(_) | Spot::Key | Spot::Pad) {
                            continue;
                        }
                        let d = data(d.config.clone(), device, spot);
                        let mut s = Sheet {
                            c: paint::Canvas::new(WIDE as u32, TALL as u32).unwrap(),
                            k,
                            cut: Vec::new(),
                        };
                        draw(&mut s, &d, &Welcome { spot, again: false }).unwrap();
                        cut.extend(s.cut.into_iter().map(|t| format!("{lang:?} {spot:?}: {t}")));
                    }
                }
            }
        }
        assert!(cut.is_empty(), "{cut:#?}");
    }

    /// The pages in Polish as PNG files, to look at (with
    /// `cargo test -- --ignored`), in `WELCOME_PNG` or the scratch folder.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn the_pages_as_pictures() {
        let dir = std::env::var_os("WELCOME_PNG").map_or_else(
            || std::env::temp_dir().join("tut"),
            std::path::PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let spots = [
            Spot::Set(Row::Checklist),
            Spot::Theme(0),
            Spot::Set(Row::Summary),
            Spot::Set(Row::Minimap),
            Spot::Set(Row::IconSize),
            Spot::Set(Row::Panel),
            Spot::Set(Row::OfGps(GpsPart::Arrows)),
            Spot::Set(Row::Pattern),
        ];
        for (page, spot) in spots.into_iter().enumerate() {
            let config = Config {
                lang: Lang::Pl,
                summary: page != 2,
                pattern: pattern::Pattern::parse("christmas").unwrap(),
                ..Config::default()
            };
            let d = data(config, Device::Xbox, spot);
            if page == 0 {
                // (As the settings open it.)
                let image = paint(&d, &Welcome { spot, again: true }, 1920, 1080).unwrap();
                let path = dir.join("guide.png");
                png(&path, image.width, image.height, &image.pixels);
            }
            let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
            png(
                &dir.join(format!("page{}.png", page + 1)),
                image.width,
                image.height,
                &image.pixels,
            );
        }
        // The same after each setting is changed.
        for (page, spot) in spots.into_iter().enumerate() {
            let d = data(other(Lang::Pl), Device::Xbox, spot);
            let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
            let name = format!("page{}-after.png", page + 1);
            png(&dir.join(name), image.width, image.height, &image.pixels);
        }
        // The icons in each theme.
        for theme in super::super::IconTheme::ALL {
            let spot = Spot::Set(Row::IconTheme);
            let config = Config {
                lang: Lang::Pl,
                icon_theme: theme,
                ..Config::default()
            };
            let d = data(config, Device::Xbox, spot);
            let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
            let name = format!("icons-{}.png", theme.name());
            png(&dir.join(name), image.width, image.height, &image.pixels);
            // And all there is besides, among it a photo of the player's own.
            let spot = Spot::Set(Row::OwnPhotos);
            let config = Config {
                icon_theme: theme,
                ..other(Lang::Pl)
            };
            let d = data(config, Device::Xbox, spot);
            let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
            let name = format!("extras-{}.png", theme.name());
            png(&dir.join(name), image.width, image.height, &image.pixels);
        }
        // The list on another screen than the game.
        let spot = Spot::Set(Row::Second);
        let config = Config {
            second: 99,
            ..other(Lang::Pl)
        };
        let d = data(config, Device::Xbox, spot);
        let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
        png(
            &dir.join("page7-screen.png"),
            image.width,
            image.height,
            &image.pixels,
        );
        // The button to the editor of the places chosen, on a pad.
        let spot = Spot::Arrange;
        let config = Config {
            lang: Lang::Pl,
            ..Config::default()
        };
        let d = data(config, Device::Xbox, spot);
        let image = paint(&d, &Welcome { spot, again: false }, 1920, 1080).unwrap();
        png(
            &dir.join("page7-arrange.png"),
            image.width,
            image.height,
            &image.pixels,
        );
    }

    /// The editor of the places in Polish at 1920x1080 as PNG files, over a
    /// made-up game dimmed as the host dims it: as it opens, with the
    /// "nearby" mark chosen (the others faded) and with it dragged to the
    /// middle (with `cargo test -- --ignored`), in `ARRANGE_PNG` or the
    /// scratch folder.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn the_editor_as_a_picture() {
        use super::super::{Arrange, ArrangeFrom, Element, paint_arrange};
        let dir = std::env::var_os("ARRANGE_PNG").map_or_else(
            || std::env::temp_dir().join("arrange"),
            std::path::PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let config = Config {
            lang: Lang::Pl,
            ..Config::default()
        };
        // The game behind: the pages' own scene, as large as the screen.
        let mut scene = Sheet {
            c: paint::Canvas::new(1920, 1080).unwrap(),
            k: 1.0,
            cut: Vec::new(),
        };
        screen(&mut scene, (-7.0, -7.0, 1927.0), false);
        let behind = scene.c.finish();
        let mut a = Arrange {
            chosen: Element::Notice,
            moved: None,
            grab: None,
            dragged: false,
            snap: (None, None),
            picked: false,
            from: ArrangeFrom::Settings,
        };
        for (name, device) in [("editor", Device::Xbox), ("editor-keys", Device::Keys)] {
            let mut d = data(config.clone(), device, Spot::Next(0));
            d.welcome = None;
            let image = paint_arrange(&d, &a, 1920, 1080).unwrap();
            let shown = dimmed(&image, &behind);
            png(&dir.join(format!("{name}.png")), 1920, 1080, &shown);
        }
        // The "nearby" mark chosen, the others faded.
        a.chosen = Element::Nearby;
        a.picked = true;
        let mut d = data(config.clone(), Device::Keys, Spot::Next(0));
        d.welcome = None;
        let image = paint_arrange(&d, &a, 1920, 1080).unwrap();
        let shown = dimmed(&image, &behind);
        png(&dir.join("editor-dol.png"), 1920, 1080, &shown);
        // And taken and dragged to the middle.
        a.moved = Some((770.0, 300.0));
        a.grab = Some((30.0, 30.0));
        a.snap = (Some(960.0), None);
        let mut d = data(config, Device::Keys, Spot::Next(0));
        d.welcome = None;
        let image = paint_arrange(&d, &a, 1920, 1080).unwrap();
        let shown = dimmed(&image, &behind);
        png(&dir.join("editor-drag.png"), 1920, 1080, &shown);
    }

    /// `image` over `behind`, which shows dimmed where it is not painted
    /// (as the host's `DIM`: 0x9C of 0xFF black), and through it where it
    /// is see-through.
    fn dimmed(image: &Image, behind: &[[u8; 3]]) -> Vec<[u8; 3]> {
        let mask = image.mask.as_ref().unwrap();
        (image.pixels.iter().zip(behind).zip(mask).enumerate())
            .map(|(i, ((&px, b), &on))| {
                let dim = b.map(|c| (u32::from(c) * (255 - 0x9C) / 255) as u8);
                let a = image.alpha.as_ref().map_or(255, |a| u32::from(a[i]));
                if !on {
                    dim
                } else if a >= 255 {
                    px
                } else {
                    std::array::from_fn(|n| {
                        ((u32::from(px[n]) * a + u32::from(dim[n]) * (255 - a)) / 255) as u8
                    })
                }
            })
            .collect()
    }

    /// A picture as a PNG file (stored, not packed).
    pub(super) fn png(path: &std::path::Path, w: u32, h: u32, rgb: &[[u8; 3]]) {
        fn crc(data: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &b in data {
                c ^= u32::from(b);
                for _ in 0..8 {
                    c = if c & 1 != 0 {
                        0xEDB8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                }
            }
            !c
        }
        let mut raw = Vec::new();
        for y in 0..h as usize {
            raw.push(0u8);
            for p in &rgb[y * w as usize..(y + 1) * w as usize] {
                raw.extend_from_slice(p);
            }
        }
        let mut z = vec![0x78, 0x01];
        for (i, block) in raw.chunks(65_535).enumerate() {
            let last = (i + 1) * 65_535 >= raw.len();
            z.push(u8::from(last));
            z.extend((block.len() as u16).to_le_bytes());
            z.extend((!(block.len() as u16)).to_le_bytes());
            z.extend_from_slice(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + u32::from(x)) % 65_521;
            b = (b + a) % 65_521;
        }
        z.extend(((b << 16) | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut c = kind.to_vec();
            c.extend_from_slice(data);
            out.extend_from_slice(&c);
            out.extend(crc(&c).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend(w.to_be_bytes());
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 2, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        std::fs::write(path, out).unwrap();
    }
}
