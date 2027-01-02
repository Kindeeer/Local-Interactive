//! What the achievements ask to show over the game, painted on threads of
//! its own: the page, the notices, the arrow to a place, the card at a side
//! and our places on the game's own map.

use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Condvar, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::{self as page, Image, Painter};

use crate::hands::{self, Event};
use crate::layers::{self, Layer};
use crate::pace;
use crate::place::{bgra, guide_top, premultiplied, toast_place};

/// What the achievements asked to show.
struct Shown {
    toast: Option<Painter>,
    board: Option<Painter>,
    anchor: u8,
    slide: u32,
    /// It is to be painted (again).
    toast_asked: bool,
    board_asked: bool,
    /// Something waits for the page's thread.
    events: bool,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown {
    toast: None,
    board: None,
    anchor: 0,
    slide: 0,
    toast_asked: false,
    board_asked: false,
    events: false,
});
static TOAST: Condvar = Condvar::new();
static BOARD: Condvar = Condvar::new();
/// How far down a notice reaches where the arrow is.
static TOAST_LOW: AtomicU32 = AtomicU32::new(0);
/// The host closes: nothing is to be done any more.
static OVER: AtomicBool = AtomicBool::new(false);

fn shown() -> MutexGuard<'static, Shown> {
    SHOWN.lock().unwrap_or_else(PoisonError::into_inner)
}

pub fn set_anchor(anchor: u8) {
    shown().anchor = anchor;
}

pub fn slide(off: u32) {
    shown().slide = off;
}

pub fn toast(painter: Option<Painter>) {
    let mut s = shown();
    s.toast = painter;
    s.toast_asked = true;
    TOAST.notify_all();
}

pub fn board(painter: Option<Painter>) {
    let mut s = shown();
    s.board = painter;
    s.board_asked = true;
    BOARD.notify_all();
}

/// Something was pressed: the page's thread looks at once.
pub fn wake() {
    shown().events = true;
    BOARD.notify_all();
}

pub fn stop() {
    OVER.store(true, Ordering::Release);
    TOAST.notify_all();
    BOARD.notify_all();
}

fn over() -> bool {
    OVER.load(Ordering::Acquire)
}

/// A picture's pixels, premultiplied, as see-through as `alpha` of 255 has it.
fn pixels(image: &Image, alpha: u8) -> Vec<u32> {
    let all = 0..image.pixels.len();
    match u32::from(alpha) {
        255 => all.map(|i| bgra(image, i)).collect(),
        a => all.map(|i| premultiplied(bgra(image, i), a)).collect(),
    }
}

/// Where the notice is painted: only a picture that is there and fits.
fn paint_toast() -> bool {
    let (painter, anchor, slide) = {
        let s = shown();
        (s.toast.clone(), s.anchor, s.slide)
    };
    let painted = (|| {
        // (Not over the editor of the places, which shows its own.)
        let painter = painter.filter(|_| !page::arranging())?;
        let area = layers::area()?;
        let image = painter(area.0, area.1)?;
        let size = (image.width, image.height);
        let spot = page::custom_spot(page::Element::Notice);
        let place = toast_place(anchor, spot, slide, size, area)?;
        let low = match spot {
            None if anchor == 1 => place.window.1 + place.window.3,
            None => 0,
            Some(spot) => {
                let (x, y) = page::spot_place(spot, size, area);
                let over = x <= area.0 / 2 && area.0 / 2 <= x + size.0 && y < area.1 / 2;
                if over { y + size.1 } else { 0 }
            }
        };
        // The part of it that is within its own place, clear elsewhere.
        let (x, y, w, h) = place.window;
        let all = pixels(&image, page::notice_alpha());
        let mut sheet = vec![0u32; w as usize * h as usize];
        for (row, line) in all.chunks_exact(size.0 as usize).enumerate() {
            let to = row as i64 + place.at.1;
            if to < 0 || to >= i64::from(h) {
                continue;
            }
            let first = place.at.0.clamp(0, i64::from(w));
            let last = (place.at.0 + i64::from(size.0)).clamp(first, i64::from(w));
            let from = (first - place.at.0) as usize;
            let n = (last - first) as usize;
            let to = to as usize * w as usize + first as usize;
            sheet[to..to + n].copy_from_slice(&line[from..from + n]);
        }
        Some(((x as i32, y as i32), (w, h), sheet, low))
    })();
    match painted {
        Some((at, size, sheet, low)) => {
            TOAST_LOW.store(low, Ordering::Release);
            layers::put(Layer::Notice, at, size, &sheet, false);
            true
        }
        None => {
            TOAST_LOW.store(0, Ordering::Release);
            layers::hide(Layer::Notice);
            false
        }
    }
}

fn toasts() {
    let mut asked = false;
    while !over() {
        let mut s = shown();
        if !s.toast_asked && !asked {
            s = TOAST.wait(s).unwrap_or_else(PoisonError::into_inner);
        }
        s.toast_asked = false;
        let wanted = s.toast.is_some();
        drop(s);
        // (One that could not be shown yet is tried again: the game's size
        // may not be known.)
        asked = wanted && !paint_toast();
        if !wanted {
            paint_toast();
        }
        if asked {
            std::thread::sleep(Duration::from_millis(100));
        }
    }
}

/// Paints the page, or takes it away.
fn paint_board() {
    let painter = (shown().board.clone())
        // (A page shown late, after it was closed, is not painted.)
        .filter(|_| page::board_open_now());
    let painted = (|| {
        let painter = painter?;
        let (w, h) = layers::area()?;
        let image = painter(w, h)?;
        let at = (
            page::board_left(w, image.width) as i32,
            page::board_top(h, image.height) as i32,
        );
        let size = (image.width, image.height);
        Some((at, size, pixels(&image, page::board_alpha())))
    })();
    match painted {
        Some((at, size, pixels)) => layers::put(Layer::Page, at, size, &pixels, page::arranging()),
        None => layers::hide(Layer::Page),
    }
}

/// Greets with the welcome window, once: the game has drawn for a moment
/// (or, where that cannot be told, runs for longer).
struct Greeting {
    since: Option<Instant>,
    done: bool,
}

impl Greeting {
    fn look(&mut self) {
        if self.done {
            return;
        }
        let draws = pace::draws();
        let there = draws != Some(false) && layers::area().is_some() && hands::in_front();
        if !there || page::board_open_now() {
            self.since = None;
            return;
        }
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() >= Duration::from_millis(if draws.is_some() { 1500 } else { 25_000 }) {
            self.done = true;
            let shown = page::greet();
            tracing::info!(shown, "the welcome window");
        }
    }
}

fn happened(event: Event) {
    match event {
        Event::PageKey => page::page_key_pressed(),
        Event::RevealKey => page::reveal_key_pressed(),
        Event::Captured(vk, mods) => page::key_captured(vk, mods),
        Event::Typed(ch) => page::page_char(ch),
        // (Of a page that was shut meanwhile: nobody's.)
        Event::Mouse(what) if page::board_open() => page::page_mouse(what),
        Event::Mouse(_) => {}
        Event::Filter(at, clicked) => page::over_filter_pointer(at, clicked),
        Event::FilterWheel(rows) => page::over_filter_wheel(rows),
    }
}

/// The game goes on, no page over it: where the player went, and what was
/// opened around them and elsewhere.
fn plays() {
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_none_or(|at| at.elapsed() >= Duration::from_millis(600)) {
        *last = Some(Instant::now());
        if let Some(me) = crate::here::here() {
            page::went(me);
        }
    }
    crate::loot::tick();
    crate::theirs::tick();
    crate::opened::tick();
    crate::knows::tick();
}

/// The page's thread: what is pressed, the pad, the game's clocks and the
/// page's painting.
fn boards() {
    let mut greeting = Greeting {
        since: None,
        done: false,
    };
    let (mut area, mut snowed) = (None, None::<Instant>);
    while !over() {
        while let Some(event) = hands::next_event() {
            happened(event);
        }
        pace::look();
        if crate::straight::tick().is_some() {
            page::on_game_map(false);
        }
        page::timers_tick();
        greeting.look();
        hands::tick();
        if !page::board_open_now() && pace::running() {
            plays();
        }
        let now = layers::area();
        let snows =
            page::snowing().is_some_and(|every| snowed.is_none_or(|t| t.elapsed() >= every));
        let asked = std::mem::take(&mut shown().board_asked);
        // (Shut without a word: the page's own thread may have closed it.)
        let gone = !page::board_open_now() && layers::shows(Layer::Page);
        if asked || gone || snows || now != area {
            if snows {
                snowed = Some(Instant::now());
            }
            if now != area {
                area = now;
                shown().toast_asked = true;
                TOAST.notify_all();
            }
            paint_board();
        }
        let every = if page::board_open_now() || page::over_open() {
            Duration::from_millis(16)
        } else {
            Duration::from_millis(50)
        };
        let s = shown();
        if !s.events && !s.board_asked {
            let (mut s, _) = (BOARD.wait_timeout(s, every)).unwrap_or_else(PoisonError::into_inner);
            s.events = false;
        } else {
            let mut s = s;
            s.events = false;
        }
    }
}

/// The game goes on in front, the page not over it: its size.
fn played() -> Option<(u32, u32)> {
    let there = !page::game_stopped() && pace::running() && hands::in_front();
    layers::area().filter(|_| there)
}

/// The arrow to the place chosen on the map.
fn guides() {
    let mut last = None;
    while !over() {
        let guiding = page::guiding();
        let wanted = (|| {
            let area = played().filter(|_| guiding)?;
            // (Turning to its way rather than jumping there.)
            Some((page::guide_shown(crate::here::here())?, area))
        })();
        match wanted {
            None => {
                if last.take().is_some() {
                    layers::hide(Layer::Guide);
                }
            }
            Some((arrow, area)) => {
                let low = TOAST_LOW.load(Ordering::Acquire);
                let spot = page::custom_spot(page::Element::Guide);
                if last != Some((arrow, area, low, spot))
                    && let Some(image) = page::guide_picture(arrow, area.1)
                {
                    let ((w, h), size) = (area, (image.width, image.height));
                    if size.0 <= w && size.1 <= h {
                        let (top, gap) = (page::guide_top_inset(h), (14 * h).div_ceil(1080));
                        let (x, y) = match spot {
                            Some(spot) => page::spot_place(spot, size, area),
                            None => ((w - size.0) / 2, guide_top(top, gap, low, size.1, h)),
                        };
                        let pixels = pixels(&image, page::notice_alpha());
                        layers::put(Layer::Guide, (x as i32, y as i32), size, &pixels, false);
                        last = Some((arrow, area, low, spot));
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(if guiding { 33 } else { 500 }));
    }
}

/// The card at a side of the game: what the last session did, on the title
/// screen, or what is nearby.
fn corners() {
    let mut last = None;
    while !over() {
        let pressed = hands::pressed_now();
        let wanted = (|| {
            let area = layers::area().filter(|_| hands::in_front())?;
            let running = pace::running();
            if !(running || pace::draws() == Some(true)) {
                return None;
            }
            let card = page::corner_now(crate::here::here(), pressed, page::game_stopped())?;
            (card.left != running).then_some((card, area))
        })();
        match wanted {
            None => {
                if last.take().is_some() {
                    layers::hide(Layer::Corner);
                }
            }
            Some((card, area)) => {
                let element = if card.left {
                    page::Element::Summary
                } else {
                    page::Element::Nearby
                };
                let spot = page::custom_spot(element);
                let same =
                    (last.as_ref()).is_some_and(|(c, a, s)| *c == card && *a == area && *s == spot);
                if !same && let Some(image) = page::corner_picture(&card, area.1) {
                    let size = (image.width, image.height);
                    let inset = (36 * area.1).div_ceil(1080);
                    if size.0 + 2 * inset <= area.0 && size.1 <= area.1 {
                        let (x, y) = page::element_place(element, size, area);
                        let pixels = pixels(&image, page::notice_alpha());
                        layers::put(Layer::Corner, (x as i32, y as i32), size, &pixels, false);
                        last = Some((card, area, spot));
                    } else {
                        layers::hide(Layer::Corner);
                    }
                }
            }
        }
        let ms = if page::corner_turning() { 50 } else { 100 };
        std::thread::sleep(Duration::from_millis(ms));
    }
}

/// So long after it is read the game's map is on the screen as it was, its
/// minimap, and how often it is looked whether either is there.
const MAP_BEHIND: Duration = Duration::from_millis(40);
const RADAR_BEHIND: Duration = Duration::from_millis(45);
const MAP_ASKED: Duration = Duration::from_millis(60);
const A_FRAME: Duration = Duration::from_millis(16);

/// Our places over the game's minimap, while that shows: only where the
/// game cannot draw them itself.
#[derive(Default)]
struct OverTheMinimap {
    watch: crate::game_map::RadarWatch,
    mini: page::MiniMap,
    sheet: (Vec<u32>, (u32, u32)),
    last: Option<((u32, u32), page::GameMap, page::Shown)>,
    pins: usize,
}

impl OverTheMinimap {
    /// The minimap as it shows now, if it shows.
    fn ready(&mut self) -> Option<((u32, u32), page::GameMap, page::Shown)> {
        let there = page::on_the_minimap() && !page::game_stopped() && hands::in_front();
        let now = (|| {
            let area = layers::area().filter(|_| there)?;
            let shows = self.watch.shows()?;
            let map = self.watch.look(RADAR_BEHIND)?;
            let near = crate::here::here().is_none_or(|from| map.seen_from_near(&from));
            near.then_some((area, map, shows))
        })();
        if now.is_none() {
            self.hide();
        }
        now
    }

    /// Puts them there as it shows now; false: it does not. `native`: the
    /// game draws them itself, so nothing of ours is shown over it.
    fn put(
        &mut self,
        now: Option<((u32, u32), page::GameMap, page::Shown)>,
        native: bool,
    ) -> bool {
        let Some((area, map, shows)) = now else {
            self.hide();
            return false;
        };
        if native {
            if self.last.take().is_some() {
                layers::hide(Layer::Map);
                self.sheet = Default::default();
                self.mini = page::MiniMap::default();
                self.pins = 0;
            }
            return true;
        }
        if self.last != Some((area, map, shows)) {
            let (x, y, w, h) = page::minimap_place(area, shows);
            if self.sheet.1 != (w, h) {
                self.mini = page::MiniMap::default();
                self.sheet = (vec![0; w as usize * h as usize], (w, h));
            }
            let pins = self.mini.draw(&map, shows, &mut self.sheet.0, (w, h));
            // (An empty one only takes the last places off.)
            if pins > 0 || self.pins > 0 {
                layers::put(Layer::Map, (x, y), (w, h), &self.sheet.0, false);
            }
            self.pins = pins;
            self.last = Some((area, map, shows));
        }
        true
    }

    fn hide(&mut self) {
        if self.last.take().is_some() {
            layers::hide(Layer::Map);
        }
        self.watch.shut();
        self.sheet = Default::default();
        self.mini = page::MiniMap::default();
        self.pins = 0;
    }
}

/// Which places the game is asked to draw itself (`icons`).
#[derive(Default)]
struct ByTheGame {
    signs: page::Signs,
    mini: page::MiniMap,
    asks: crate::icons::Asks,
    looked: Option<Instant>,
    /// The destination, and whether it was done as it was chosen.
    chosen: Option<(usize, bool)>,
}

impl ByTheGame {
    /// How often those on the map or minimap are found, as they are moved.
    const ON: Duration = Duration::from_millis(120);

    /// The game's map or minimap shows this (or both do not: then there are
    /// none), and `drawn`: the game draws places itself.
    fn look(
        &mut self,
        map: Option<&page::GameMap>,
        mini: Option<&page::GameMap>,
        drawn: bool,
        size: (u32, u32),
    ) {
        if map.is_none() && mini.is_none() {
            self.asks.want(&[], 0, 0.0);
            self.chosen = None;
            return;
        }
        if self.looked.is_some_and(|t| t.elapsed() < Self::ON) {
            return;
        }
        if page::game_stopped() {
            return;
        }
        if !crate::icons::can() {
            self.asks.want(&[], 0, 0.0);
            self.chosen = None;
            return;
        }
        self.looked = Some(Instant::now());
        let Some(here) = crate::here::here() else {
            return;
        };
        let mut signs = if !drawn {
            Vec::new()
        } else if let Some(map) = map {
            self.signs.on(map, size)
        } else {
            self.mini.signs((here.x, here.y))
        };
        if map.is_some() {
            // (The one that is the destination stays, wherever, till it is done.)
            let chosen = (crate::icons::chosen().filter(|_| drawn))
                .and_then(|p| Some((p, self.signs.of(p)?)));
            self.chosen = chosen.map(|(p, (sign, done))| {
                let was = self.chosen.filter(|c| c.0 == p).is_none_or(|c| c.1);
                if (!done || was) && signs.iter().all(|s| s.place != p) {
                    signs.push(sign);
                }
                (p, done && was)
            });
        } else {
            self.chosen = None;
        }
        let scale = if map.is_some() {
            1.0
        } else {
            MINIMAP_SCALE
        };
        self.asks.want_at(&signs, size.1 as i32, here.z, scale);
    }
}

/// The minimap's signs are smaller than the open map's same game signs.
const MINIMAP_SCALE: f32 = 0.75;

/// Our places on the game's own map while the player has it open.
fn maps() {
    let mut watch = crate::game_map::Watch::default();
    let mut on = page::OverMap::default();
    let mut sheet: (Vec<u32>, (u32, u32)) = Default::default();
    let mut last = None;
    let mut minimap = OverTheMinimap::default();
    let mut sizes = crate::game_map::Follow::NEW;
    let mut by_the_game = ByTheGame::default();
    let mut up = false;
    while !over() {
        sizes.look();
        let area = layers::area()
            .filter(|_| page::over_games_map() && !page::game_stopped() && hands::in_front())
            .filter(|_| crate::game_map::Watch::open());
        let now = area.and_then(|area| Some((area, watch.look(MAP_BEHIND)?)));
        let mini = if area.is_none() { minimap.ready() } else { None };
        let drawn = crate::icons::drawn_by_the_game();
        let view = now
            .as_ref()
            .map(|n| (n.0, &n.1))
            .or(mini.as_ref().map(|n| (n.0, &n.1)));
        by_the_game.look(
            now.as_ref().map(|n| &n.1),
            mini.as_ref().map(|n| &n.1),
            drawn,
            view.map_or((0, 0), |v| v.0),
        );
        let Some((area, map)) = now else {
            if std::mem::take(&mut up) {
                layers::hide(Layer::Map);
                page::over_map_shown(false);
                on = page::OverMap::default();
                sheet = Default::default();
            }
            last = None;
            if area.is_none() {
                watch.shut();
            }
            if area.is_none() && minimap.put(mini, drawn) {
                std::thread::sleep(A_FRAME);
            } else {
                minimap.hide();
                std::thread::sleep(MAP_ASKED);
            }
            continue;
        };
        minimap.hide();
        if last.as_ref() != Some(&(area, map, page::over_map_for(), drawn)) || on.waits() {
            if sheet.1 != area {
                on = page::OverMap::default();
                sheet = (vec![0; area.0 as usize * area.1 as usize], area);
            }
            on.draw(&map, &mut sheet.0, area, drawn);
            layers::put(Layer::Map, (0, 0), area, &sheet.0, false);
            page::over_map_shown(true);
            up = true;
            last = Some((area, map, page::over_map_for(), drawn));
        }
        std::thread::sleep(A_FRAME);
    }
}

/// The places near the player in a row at the game's compass, while it shows.
fn compasses() {
    /// (They move with the game's own, which turns at every frame.)
    const EVERY: Duration = Duration::from_millis(7);
    /// (Looked at anew so often though the player stands still: a place may
    /// be done, or others chosen.)
    const ANEW: Duration = Duration::from_millis(250);
    let mut painted = Instant::now();
    let mut ways = crate::game_map::Ways::default();
    let mut row = page::Compass::default();
    let mut sheet: (Vec<u32>, (u32, u32)) = Default::default();
    let (mut last, mut signs) = (None, 0);
    while !over() {
        let area = layers::area()
            .filter(|_| page::at_the_compass() && !page::game_stopped() && hands::in_front())
            .filter(|_| crate::game_map::compass_shows());
        let now = area.and_then(|area| Some((area, ways.look(RADAR_BEHIND)?)));
        let Some((area, from)) = now else {
            if last.take().is_some() {
                layers::hide(Layer::Compass);
                (sheet, signs) = Default::default();
            }
            ways.shut();
            std::thread::sleep(MAP_ASKED);
            continue;
        };
        if last != Some((area, from)) || painted.elapsed() >= ANEW {
            painted = Instant::now();
            let (x, y, w, h) = page::compass_place(area);
            if sheet.1 != (w, h) {
                row = page::Compass::default();
                sheet = (vec![0; w as usize * h as usize], (w, h));
            }
            let now = row.draw(&from, area, &mut sheet.0, (w, h));
            // (An empty one only takes the last places off.)
            if now > 0 || signs > 0 {
                layers::put(Layer::Compass, (x, y), (w, h), &sheet.0, false);
            }
            signs = now;
            last = Some((area, from));
        }
        std::thread::sleep(EVERY);
    }
}

/// Runs one of these on a thread of its own; a fault of ours in it begins it
/// anew, a few times.
fn keep(name: &'static str, layer: Option<Layer>, f: fn()) {
    let thread = std::thread::Builder::new().name(name.into());
    let made = thread.spawn(move || {
        for _ in 0..3 {
            if std::panic::catch_unwind(f).is_ok() {
                return;
            }
            tracing::warn!("{name} stopped on an error");
            if let Some(layer) = layer {
                layers::hide(layer);
            }
            if layer == Some(Layer::Map) {
                page::over_map_shown(false);
            }
            std::thread::sleep(Duration::from_secs(1));
        }
    });
    if made.is_err() {
        tracing::warn!("{name} could not be begun");
    }
}

pub fn run() {
    keep("li-notice", Some(Layer::Notice), toasts);
    keep("li-page", Some(Layer::Page), boards);
    keep("li-arrow", Some(Layer::Guide), guides);
    keep("li-card", Some(Layer::Corner), corners);
    keep("li-map", Some(Layer::Map), maps);
    keep("li-compass", Some(Layer::Compass), compasses);
    keep("li-pad", None, hands::read_the_pad);
}
