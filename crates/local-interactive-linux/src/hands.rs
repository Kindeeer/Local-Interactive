//! The keyboard, the mouse and the pad, as the host tells of them: for the
//! page while it shows, else the game's.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::{self as page, LastInput, Mouse};

use crate::abi::{self, Pad};
use crate::game::host;
use crate::trigger::Trigger;

/// What the page's thread is to do, in this order.
pub enum Event {
    PageKey,
    RevealKey,
    Captured(u8, u8),
    Typed(u32),
    Mouse(Mouse),
    /// The filter over the game's own map: where (in pixels), whether
    /// clicked; its wheel.
    Filter((f32, f32), bool),
    FilterWheel(i32),
}

static EVENTS: Mutex<VecDeque<Event>> = Mutex::new(VecDeque::new());
/// (No more wait than this: a page's thread that hangs.)
const MOST_EVENTS: usize = 4096;

fn tell(event: Event) {
    let mut all = EVENTS.lock().unwrap_or_else(PoisonError::into_inner);
    if all.len() < MOST_EVENTS {
        all.push_back(event);
    }
    drop(all);
    crate::show::wake();
}

pub fn next_event() -> Option<Event> {
    (EVENTS.lock().unwrap_or_else(PoisonError::into_inner)).pop_front()
}

/// What was used last: 0 nothing yet, 1 the keyboard or the mouse, 2 a pad,
/// 3 a PlayStation pad; and the pad connected, by the same numbers.
static LAST_INPUT: AtomicU8 = AtomicU8::new(0);
static PAD_CONNECTED: AtomicU8 = AtomicU8::new(0);

pub fn last_input() -> Option<LastInput> {
    let last = LAST_INPUT.load(Ordering::Relaxed);
    let connected = PAD_CONNECTED.load(Ordering::Relaxed);
    match if last == 0 { connected } else { last } {
        1 => Some(LastInput::KeyboardMouse),
        2 => Some(LastInput::Pad),
        3 => Some(LastInput::PlayStationPad),
        _ => None,
    }
}

pub fn pad_kind() -> Option<bool> {
    match PAD_CONNECTED.load(Ordering::Relaxed) {
        2 => Some(false),
        3 => Some(true),
        _ => None,
    }
}

pub fn note_input(input: LastInput) {
    let n = match input {
        LastInput::KeyboardMouse => 1,
        LastInput::Pad => 2,
        LastInput::PlayStationPad => 3,
    };
    LAST_INPUT.store(n, Ordering::Relaxed);
}

/// The game's window has the keyboard (or the host does not say).
pub fn in_front() -> bool {
    // SAFETY: the host's own function, from any thread.
    (host().and_then(|h| h.input.window_focused)).is_none_or(|f| unsafe { f() })
}

/// The input is the page's, or its filter's over the game's own map.
fn ours() -> bool {
    page::game_held() || page::over_open()
}

fn ms() -> u64 {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    SINCE.get_or_init(Instant::now).elapsed().as_millis() as u64
}

// ------------------------------------------------------------ the keyboard

/// Keys held now, by virtual-key code.
static HELD: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// Keys whose going down went on to the game: their being let go does too.
static WENT_ON: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];
/// Enter, Space or Escape went down since the card at a side last looked.
static TAPPED: AtomicBool = AtomicBool::new(false);

fn held(vk: u8) -> bool {
    HELD[usize::from(vk)].load(Ordering::Relaxed)
}

/// The modifiers held now (`page::MOD_*`), left, right or not said which.
fn held_mods() -> u8 {
    let any = |keys: [u8; 3]| keys.into_iter().any(held);
    let mut mods = 0;
    for (keys, bit) in [
        ([0x11, 0xA2, 0xA3], page::MOD_CTRL),
        ([0x10, 0xA0, 0xA1], page::MOD_SHIFT),
        ([0x12, 0xA4, 0xA5], page::MOD_ALT),
    ] {
        if any(keys) {
            mods |= bit;
        }
    }
    mods
}

/// Alt, and not the right one, which types on some keyboards.
fn alt_alone() -> bool {
    held_mods() & page::MOD_ALT != 0 && !held(0xA5)
}

fn system_key_held() -> bool {
    held(0x5B) || held(0x5C)
}

/// The host tells of a key, on its thread for that; whether it is kept from
/// the game. (Nothing here waits for the page.)
pub fn on_key(vk: u8, down: bool) -> bool {
    let ours = is_ours(vk, down);
    let went_on = &WENT_ON[usize::from(vk)];
    if down {
        if !ours {
            went_on.store(true, Ordering::Relaxed);
        }
        ours
    } else {
        !went_on.swap(false, Ordering::Relaxed) && ours
    }
}

/// What the page does with a key that went `down` or was let go; whether it
/// is the page's, and not the game's.
fn is_ours(vk: u8, down: bool) -> bool {
    let was = HELD[usize::from(vk)].swap(down, Ordering::Relaxed);
    // The two keys of a place pointed at on the game's own map: which of
    // them is held as ours, until it is let go.
    static OVER_KEY: AtomicU8 = AtomicU8::new(0);
    let over_key = vk != 0 && OVER_KEY.load(Ordering::Relaxed) == vk;
    if over_key && !(down && was) {
        OVER_KEY.store(0, Ordering::Relaxed);
    }
    let first = down && !was;
    let keyboard = || LAST_INPUT.store(1, Ordering::Relaxed);
    // (Not Alt nor a system key, or what is held with one, nor a key of the
    // sound or the media: a pad's player presses those too.)
    let media = matches!(vk, 0x12 | 0x5B | 0x5C | 0xA4 | 0xA5 | 0xA6..=0xB7);
    if first && !alt_alone() && !system_key_held() && !media {
        keyboard();
    }
    if first && matches!(vk, 0x0D | 0x20 | 0x1B) {
        TAPPED.store(true, Ordering::Relaxed);
    }
    let filter = page::over_open();
    let open = page::game_held() || filter;
    let mods = held_mods();
    // The gear waits for a key: every key is its.
    if open && page::capturing_key() {
        if first {
            keyboard();
            tell(Event::Captured(vk, mods));
        }
        return true;
    }
    if system_key_held() {
        return false;
    }
    // The page's key, with just its modifiers held.
    if page::page_key() == Some(vk) {
        static AS_PAGE_KEY: AtomicBool = AtomicBool::new(false);
        if down && (mods == page::page_key_mods() || was && AS_PAGE_KEY.load(Ordering::Relaxed)) {
            if !was {
                keyboard();
                tell(Event::PageKey);
            }
            AS_PAGE_KEY.store(true, Ordering::Relaxed);
            return true;
        }
        if !down && AS_PAGE_KEY.swap(false, Ordering::Relaxed) {
            return true;
        }
    }
    if page::reveal_key_now() == Some(vk) && !(0x30..=0x5A).contains(&vk) {
        if first {
            tell(Event::RevealKey);
        }
        return true;
    }
    if first && !open && !alt_alone() && page::over_key(vk, mods) {
        keyboard();
        OVER_KEY.store(vk, Ordering::Relaxed);
        return true;
    }
    if over_key && (was || !down) {
        return true;
    }
    // While the page shows, every key is its (Alt+Tab is left alone).
    if open && !alt_alone() && !matches!(vk, 0x5B | 0x5C) {
        if down {
            keyboard();
            // (Delete types nothing: it is told as one that does.)
            if vk == 0x2E && !filter {
                tell(Event::Typed(0x7F));
            }
        }
        return true;
    }
    false
}

/// What was typed, as the host has it by the keyboard's layout.
fn typed() {
    let Some((ctx, drain)) = host().and_then(|h| Some((h.input_ext.ctx, h.input_ext.drain_typed?)))
    else {
        return;
    };
    let mut all = [0u32; 64];
    // SAFETY: the host's own function, into as much as there is.
    let n = unsafe { drain(ctx, all.as_mut_ptr(), all.len()) };
    if page::game_held() && !page::capturing_key() && !page::over_open() {
        for &ch in &all[..n.min(all.len())] {
            page::page_char(ch);
        }
    }
}

// ------------------------------------------------------------ the mouse

struct Pointer {
    /// Where it is, in pixels of the game's picture.
    at: (f32, f32),
    held: u32,
    /// When the host last told of the mouse by itself (`ms`).
    told: Option<u64>,
}

static POINTER: Mutex<Pointer> = Mutex::new(Pointer {
    at: (-1.0, -1.0),
    held: 0,
    told: None,
});
const LEFT: u32 = 1;
const RIGHT: u32 = 2;

/// Fits the host's pointer from output pixels into the overlay's area.
fn fit_pointer(
    (x, y): (f32, f32),
    (area_w, area_h): (u32, u32),
    (out_w, out_h): (u32, u32),
) -> (f32, f32) {
    let (aw, ah, ow, oh) = (area_w as f32, area_h as f32, out_w as f32, out_h as f32);
    if !(aw > 0.0 && ah > 0.0 && ow > 0.0 && oh > 0.0) {
        return (x, y);
    }
    let scale = (aw / ow).min(ah / oh);
    (
        (aw - ow * scale) * 0.5 + x * scale,
        (ah - oh * scale) * 0.5 + y * scale,
    )
}

/// The pointer in the game's picture, in the overlay's pixels, if the host knows.
fn pointer() -> Option<(f32, f32)> {
    let ask = host()?.input.pointer_pos?;
    let (mut x, mut y) = (0.0, 0.0);
    // SAFETY: the host's own function, into two numbers of ours.
    if !(unsafe { ask(&mut x, &mut y) } && x.is_finite() && y.is_finite()) {
        return None;
    }
    // The host answers in output pixels; the overlay draws on the swapchain, which can be smaller.
    Some(match (crate::layers::area(), crate::game::output_size()) {
        (Some(area), Some(output)) => fit_pointer((x, y), area, output),
        _ => (x, y),
    })
}

/// The wheel, 120 a notch, whether the host counts notches or so.
fn wheel(by: i32) -> i16 {
    let by = if by.abs() < 30 { by * 120 } else { by };
    by.clamp(-1200, 1200) as i16
}

/// The host tells of the mouse, on its thread for that; whether it is kept
/// from the game.
pub fn on_mouse(held: u32, moved: (i32, i32), turned: i32) -> bool {
    if !ours() {
        // (What is held as the page opens is no click on it.)
        let mut p = POINTER.lock().unwrap_or_else(PoisonError::into_inner);
        p.held = held;
        return false;
    }
    mouse(held, moved, turned, true);
    true
}

fn mouse(held: u32, moved: (i32, i32), turned: i32, told: bool) {
    let Some((w, h)) = crate::layers::area() else {
        return;
    };
    let (w, h) = (w as f32, h as f32);
    let mut p = POINTER.lock().unwrap_or_else(PoisonError::into_inner);
    if told {
        p.told = Some(ms());
    } else if p.told.is_some() {
        return;
    }
    let was = (p.at, p.held);
    // (Where the host has no pointer, it goes as the mouse moves.)
    p.at = pointer().unwrap_or_else(|| {
        let (x, y) = if p.at.0 < 0.0 { (w / 2.0, h / 2.0) } else { p.at };
        (
            (x + moved.0 as f32).clamp(0.0, w),
            (y + moved.1 as f32).clamp(0.0, h),
        )
    });
    p.held = held;
    let (at, pressed, let_go) = (p.at, held & !was.1, was.1 & !held);
    drop(p);
    if at != was.0 && was.0.0 >= 0.0 || pressed != 0 {
        LAST_INPUT.store(1, Ordering::Relaxed);
    }
    let (x, y) = (at.0 / w, at.1 / h);
    if page::over_open() {
        if at != was.0 || pressed & LEFT != 0 {
            tell(Event::Filter(at, pressed & LEFT != 0));
        }
        if turned != 0 {
            let rows = i32::from(wheel(turned)) / 120;
            tell(Event::FilterWheel(rows));
        }
        return;
    }
    // (The first look only tells where it is: it did not move.)
    if at != was.0 && was.0.0 >= 0.0 {
        tell(Event::Mouse(Mouse::Move(x, y, held & LEFT != 0)));
    }
    if pressed & LEFT != 0 {
        tell(Event::Mouse(Mouse::Press(x, y)));
    }
    if let_go & LEFT != 0 {
        tell(Event::Mouse(Mouse::Release));
    }
    if pressed & RIGHT != 0 {
        tell(Event::Mouse(Mouse::Right));
    }
    if turned != 0 {
        tell(Event::Mouse(Mouse::Wheel(wheel(turned))));
    }
}

fn buttons_of_the_mouse() -> u32 {
    host()
        .and_then(|h| Some((h.input_more.ctx, h.input_more.mouse_buttons?)))
        // SAFETY: the host's own function, from any thread.
        .map_or(0, |(ctx, f)| unsafe { f(ctx) })
}

/// A button, key or click went down since the last look (for the card at a
/// side, which then goes).
pub fn pressed_now() -> bool {
    static CLICK: AtomicBool = AtomicBool::new(false);
    let keys = TAPPED.swap(false, Ordering::Relaxed);
    let pad = PAD_TAPPED.swap(false, Ordering::Relaxed);
    let down = buttons_of_the_mouse() & LEFT != 0;
    let click = down && !CLICK.swap(down, Ordering::Relaxed);
    if !down {
        CLICK.store(false, Ordering::Relaxed);
    }
    in_front() && (keys || pad || click)
}

// ------------------------------------------------------------ the pad

/// The host's buttons and the page's (XInput's) for them.
const BUTTONS: [(u32, u32); 14] = [
    (1, 0x10),        // menu
    (2, 0x20),        // view
    (4, A),           // A
    (8, 0x2000),      // B
    (16, 0x4000),     // X
    (32, 0x8000),     // Y
    (64, page::PAD_UP),
    (128, page::PAD_DOWN),
    (256, page::PAD_LEFT),
    (512, page::PAD_RIGHT),
    (1024, 0x100),    // the left shoulder
    (2048, 0x200),    // the right one
    (4096, 0x40),     // the left stick
    (8192, 0x80),     // the right one
];
const A: u32 = 0x1000;

fn as_the_pages(host: u32) -> u32 {
    let on = BUTTONS.iter().filter(|b| host & b.0 != 0);
    on.fold(0, |all, b| all | b.1)
}

fn as_the_hosts(page: u32) -> u32 {
    let on = BUTTONS.iter().filter(|b| page & b.1 != 0);
    on.fold(0, |all, b| all | b.0)
}

/// Buttons seen down since the last tick: a quick press lands between two.
static SEEN: AtomicU32 = AtomicU32::new(0);
static PAD_TAPPED: AtomicBool = AtomicBool::new(false);
static LEFT_TRIGGER: Trigger = Trigger::new();
static RIGHT_TRIGGER: Trigger = Trigger::new();

/// The pad used last of those connected: its state, the page's buttons down
/// on it, whether it is a PlayStation pad.
fn pad() -> Option<(Pad, u32, bool)> {
    static SLOT: AtomicU32 = AtomicU32::new(0);
    let h = host()?;
    let state = h.input.pad_state?;
    let read = |slot: u32| {
        let mut p = Pad::default();
        // SAFETY: the host's own function, into a pad of ours.
        unsafe { state(slot, &mut p) }.then_some((slot, p))
    };
    let last = SLOT.load(Ordering::Relaxed);
    let all = || (0..4).filter_map(read);
    let (slot, p) = (read(last).filter(|p| used(&p.1)))
        .or_else(|| all().find(|p| used(&p.1)))
        .or_else(|| read(last))
        .or_else(|| all().next())?;
    SLOT.store(slot, Ordering::Relaxed);
    let mut on = as_the_pages(p.buttons);
    // SAFETY (both): the host's own functions, from any thread.
    if let Some(extras) = h.input_more.pad_extras
        && unsafe { extras(h.input_more.ctx, slot) } & abi::EXTRA_GUIDE != 0
    {
        on |= page::PAD_GUIDE;
    }
    let playstation = (h.input.pad_vendor).is_some_and(|f| unsafe { f(slot) } == abi::PLAYSTATION);
    Some((p, on, playstation))
}

/// More than a stick that rests a little aside.
fn used(p: &Pad) -> bool {
    p.buttons != 0 || p.triggers.iter().any(|&t| t > 0.25) || p.sticks.iter().any(|v| v.abs() > 0.37)
}

/// The page was shut with something held on the pad: it is not the game's
/// until all is let go, for so long at the most. (Its sticks and triggers;
/// its buttons are kept by themselves, below.)
static STILL_OURS: AtomicU64 = AtomicU64::new(0);
const AT_MOST: u64 = 5000;

fn still_ours(p: Option<&Pad>) -> bool {
    if ours() {
        STILL_OURS.store(ms() + AT_MOST, Ordering::Relaxed);
        return true;
    }
    let until = STILL_OURS.load(Ordering::Relaxed);
    if until == 0 {
        return false;
    }
    let still = ms() < until && p.is_none_or(used);
    if !still {
        STILL_OURS.store(0, Ordering::Relaxed);
    }
    still
}

/// So many pads the host tells of.
const PADS: usize = 8;
/// The buttons down on each as last told, and those of them that are kept
/// from the game till they are let go. (By the pad: one that lies still
/// beside it, as Steam's own does, has nothing held.)
static DOWN: [AtomicU32; PADS] = [const { AtomicU32::new(0) }; PADS];
static KEPT: [AtomicU32; PADS] = [const { AtomicU32::new(0) }; PADS];

/// Of the buttons on a pad now, `down` the last time and `kept` from the game
/// then, those to be kept: what went down while it was `taken` is, until it
/// is let go, so that the press that shuts the page is none in the game.
fn kept_of(buttons: u32, down: u32, kept: u32, taken: u32) -> u32 {
    (kept | buttons & !down & taken) & buttons
}

/// The host tells of a pad, on its thread for that; what of it is kept from
/// the game.
pub fn on_gamepad(slot: u32, connected: bool, p: &Pad) -> u32 {
    let ours = ours();
    let all = if ours { u32::MAX } else { 0 };
    let Some((down, kept)) = DOWN.get(slot as usize).zip(KEPT.get(slot as usize)) else {
        return all;
    };
    if !connected {
        down.store(0, Ordering::Relaxed);
        kept.store(0, Ordering::Relaxed);
        return 0;
    }
    SEEN.fetch_or(as_the_pages(p.buttons), Ordering::Relaxed);
    let was = down.swap(p.buttons, Ordering::Relaxed);
    // (Without the page, those for a place pointed at on the game's map.)
    let taken = all | as_the_hosts(page::over_buttons());
    let now = kept_of(p.buttons, was, kept.load(Ordering::Relaxed), taken);
    kept.store(now, Ordering::Relaxed);
    all | now
}

/// Reads the pad often while it is the page's.
pub fn read_the_pad() {
    let since = Instant::now();
    loop {
        let ours = ours() || page::over_place();
        if ours && let Some((p, on, _)) = pad() {
            SEEN.fetch_or(on, Ordering::Relaxed);
            let now = since.elapsed().as_millis() as u64;
            let level = |v: f32| (v.clamp(0.0, 1.0) * 255.0) as u8;
            LEFT_TRIGGER.sample(level(p.triggers[0]), now);
            RIGHT_TRIGGER.sample(level(p.triggers[1]), now);
        }
        std::thread::sleep(Duration::from_millis(if ours { 4 } else { 50 }));
    }
}

// ------------------------------------------------------------ both

/// On the game's thread, each frame: what is the page's is not the game's
/// in this one.
pub fn keep_from_the_game() {
    let Some((ctx, block)) = host().and_then(|h| Some((h.input.ctx, h.input.block_title?))) else {
        return;
    };
    let mask = if ours() {
        abi::BLOCK_KEYBOARD | abi::BLOCK_ALL_PAD | abi::BLOCK_MOUSE
    } else if still_ours(pad().map(|p| p.0).as_ref()) {
        abi::BLOCK_ALL_PAD
    } else {
        return;
    };
    // SAFETY: the host's own function, on the game's thread.
    unsafe { block(ctx, mask) };
}

/// The host hands the mouse, the pointer and what is typed to the mod while
/// the page has them. Asked for each time: another mod may have had them as
/// the page opened. The pointer is out of the way of a pad.
fn take_hold() {
    static HAS: AtomicBool = AtomicBool::new(false);
    static REFUSED: AtomicBool = AtomicBool::new(false);
    let ours = ours();
    let changed = HAS.swap(ours, Ordering::Relaxed) != ours;
    if !changed && !ours {
        return;
    }
    let Some(h) = host() else {
        return;
    };
    // SAFETY (all): the host's own functions.
    if let Some(focus) = h.input.focus {
        let refused = !unsafe { focus(h.input.ctx, ours) } && ours;
        if refused && !REFUSED.load(Ordering::Relaxed) {
            tracing::warn!("another mod has the keys and the mouse");
        }
        REFUSED.store(refused, Ordering::Relaxed);
    }
    if let Some(cursor) = h.input.set_cursor_visible {
        let by_mouse = matches!(last_input(), None | Some(LastInput::KeyboardMouse));
        unsafe { cursor(h.input.ctx, ours && by_mouse && in_front()) };
    }
    if !changed {
        return;
    }
    if let Some(want) = h.input_ext.set_want_text {
        unsafe { want(h.input_ext.ctx, ours) };
    }
    let mut p = POINTER.lock().unwrap_or_else(PoisonError::into_inner);
    p.told = None;
    p.at = (-1.0, -1.0);
}

/// A tick of the page's input: the pad, and the keys held.
pub fn tick() {
    static WAS_DOWN: AtomicBool = AtomicBool::new(false);
    static WAS_MOVED: AtomicBool = AtomicBool::new(false);
    static LAST_BUTTONS: AtomicU32 = AtomicU32::new(0);
    take_hold();
    if !in_front() {
        // (What is let go elsewhere may never be told.)
        HELD.iter().for_each(|k| k.store(false, Ordering::Relaxed));
    }
    if ours() {
        mouse(buttons_of_the_mouse(), (0, 0), 0, false);
        typed();
    }
    let state = pad();
    let kind = state.map_or(0, |(.., ps)| if ps { 3 } else { 2 });
    PAD_CONNECTED.store(kind, Ordering::Relaxed);
    let seen = SEEN.swap(0, Ordering::Relaxed);
    let buttons = state.map_or(0, |s| s.1 | seen);
    let level = |i: usize| state.map_or(0.0, |s| s.0.triggers[i].clamp(0.0, 1.0));
    let stick = |i: usize| state.map_or(0.0, |s| s.0.sticks[i].clamp(-1.0, 1.0));
    let (lt, rt) = (level(0), level(1));
    let pressed_far = |v: f32, bit: u32| if v > 0.5 { bit } else { 0 };
    page::pad_buttons(buttons | pressed_far(lt, page::PAD_LT) | pressed_far(rt, page::PAD_RT));
    if buttons & page::PAD_GUIDE != 0 {
        page::pad_button_held();
    }
    // A stick or a trigger moved well past its rest is the pad used.
    let moved = state.is_some_and(|s| used(&Pad { buttons: 0, ..s.0 }));
    let before = LAST_BUTTONS.swap(buttons, Ordering::Relaxed);
    if buttons & !before & A != 0 {
        PAD_TAPPED.store(true, Ordering::Relaxed);
    }
    let pressed = buttons != before && buttons != 0;
    if pressed || moved && !WAS_MOVED.swap(true, Ordering::Relaxed) {
        LAST_INPUT.store(kind.max(2), Ordering::Relaxed);
    }
    if !moved {
        WAS_MOVED.store(false, Ordering::Relaxed);
    }
    let down = page::pad_button_down();
    if WAS_DOWN.swap(down, Ordering::Relaxed) != down && down {
        page::page_key_pressed();
    }
    let on_key = |vk: u8| !alt_alone() && held(vk);
    if !page::game_held() {
        page::over_tick(buttons, &on_key, held_mods(), down);
    }
    let filter = page::over_open();
    if !page::board_open() && !filter {
        return;
    }
    if !page::game_held() && !filter {
        return page::map_moves((0.0, 0.0), (0.0, 0.0), (0.0, 0.0));
    }
    // The buttons and the keys, by what each does where the page is now.
    let mut on_pad = buttons;
    for (trigger, bit) in [
        (&LEFT_TRIGGER, page::PAD_LT),
        (&RIGHT_TRIGGER, page::PAD_RT),
    ] {
        if trigger.pulse() {
            on_pad |= bit;
        }
    }
    let mut bits = page::actions_held(on_pad, &on_key, held_mods());
    let zoom = page::map_zoom(on_pad, (lt, rt));
    if state.is_some() {
        // (The map has the sticks as they are, the editor the left one.)
        let on_map = !filter && (page::map_focused() || page::arranging());
        let turning = !filter && page::photo_turns();
        let side = page::photo_stick(stick(0));
        let (left, right) = if turning {
            (side == page::NAV_LEFT, side == page::NAV_RIGHT)
        } else {
            (!on_map && stick(0) < -0.5, !on_map && stick(0) > 0.5)
        };
        for (on, nav) in [
            (!on_map && stick(1) > 0.5, page::NAV_UP),
            (!on_map && stick(1) < -0.5, page::NAV_DOWN),
            (left, page::NAV_LEFT),
            (right, page::NAV_RIGHT),
        ] {
            if on {
                bits |= nav;
            }
        }
    }
    if filter {
        page::over_input(bits);
        return;
    }
    page::board_input(bits);
    if page::arranging() {
        page::arrange_stick((stick(0), stick(1)));
    } else {
        page::map_moves((stick(0), stick(1)), (stick(2), stick(3)), zoom);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buttons_are_the_pages_and_back() {
        let all = (1 << 14) - 1;
        assert_eq!(as_the_pages(all).count_ones(), 14);
        assert_eq!(as_the_hosts(as_the_pages(all)), all);
        assert_eq!(as_the_pages(4 | 64), 0x1000 | page::PAD_UP);
        assert_eq!(as_the_pages(1 << 20), 0);
    }

    #[test]
    fn the_press_that_shuts_the_page_is_none_in_the_game() {
        const B: u32 = 8;
        const X: u32 = 16;
        // Down while the page has the pad, and held on as it shuts.
        let kept = kept_of(B, 0, 0, u32::MAX);
        assert_eq!(kept, B);
        let kept = kept_of(B, B, kept, 0);
        assert_eq!(kept, B);
        // Another beside it is the game's. Let go, the next press is too.
        assert_eq!(kept_of(B | X, B, kept, 0), B);
        assert_eq!(kept_of(0, B, kept, 0), 0);
        assert_eq!(kept_of(B, 0, 0, 0), 0);
        // One held before the page opened stays the game's after it.
        assert_eq!(kept_of(X, X, 0, u32::MAX), 0);
    }

    #[test]
    fn a_wheel_goes_by_notches() {
        assert_eq!((wheel(1), wheel(-2), wheel(120)), (120, -240, 120));
        assert_eq!(wheel(i32::MAX), 1200);
    }

    #[test]
    fn the_pointer_fits_the_overlay() {
        assert_eq!(
            fit_pointer((1280.0, 720.0), (1920, 1080), (2560, 1440)),
            (960.0, 540.0)
        );
        assert_eq!(
            fit_pointer((0.0, 0.0), (1920, 1080), (2560, 1440)),
            (0.0, 0.0)
        );
        assert_eq!(
            fit_pointer((2560.0, 1440.0), (1920, 1080), (2560, 1440)),
            (1920.0, 1080.0)
        );
        // Letterboxed: a 16:9 output centred in a 16:10 overlay.
        assert_eq!(
            fit_pointer((0.0, 0.0), (1920, 1200), (2560, 1440)),
            (0.0, 60.0)
        );
        assert_eq!(
            fit_pointer((2560.0, 1440.0), (1920, 1200), (2560, 1440)),
            (1920.0, 1140.0)
        );
        assert_eq!(
            fit_pointer((12.0, 34.0), (0, 1080), (2560, 1440)),
            (12.0, 34.0)
        );
    }
}
