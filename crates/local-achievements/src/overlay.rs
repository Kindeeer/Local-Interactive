//! The mod's host for the achievements: windows of its own over the game's
//! (the notice, the page, and the arrow to a place), the keyboard through a low-level
//! hook while the game is in front, and the pad through XInput.
//!
//! The windows are layered, topmost and never activated: the game keeps
//! the focus. The notice's and the arrow's let every click through; the page's takes the
//! clicks on the page itself (its see-through pixels let them through).
//! While the page shows, the keys go to it and not to the game; a pad's
//! buttons reach the game as well, as the mod cannot hold them back.

use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use larp_achievements::{self as page, Host, Image, LastInput, Painter};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BeginPaint,
    BitBlt, ClientToScreen, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, EndPaint, GdiFlush, GetDC, HALFTONE, HBITMAP, HDC, PAINTSTRUCT, ReleaseDC,
    SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, ReleaseCapture, SetCapture, ToUnicodeEx, VK_CAPITAL,
    VK_CONTROL, VK_LMENU, VK_MENU, VK_RMENU, VK_SHIFT,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_STATE,
};
use windows_sys::Win32::UI::WindowsAndMessaging as wm;

/// What the achievements asked to show.
struct Shown {
    anchor: u8,
    toast: Option<Painter>,
    slide: u32,
    board: Option<Painter>,
}

static SHOWN: Mutex<Shown> = Mutex::new(Shown {
    anchor: 0,
    toast: None,
    slide: 0,
    board: None,
});
static TOAST_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// Whether a repaint of the notice is waiting for its window.
static TOAST_ASKED: AtomicBool = AtomicBool::new(false);
static BOARD_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The page's window on another screen than the game's: an ordinary one, not
/// over the others there.
static ASIDE_WINDOW: AtomicIsize = AtomicIsize::new(0);
static GUIDE_WINDOW: AtomicIsize = AtomicIsize::new(0);
static CORNER_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// The window over the game's own map.
static MAP_WINDOW: AtomicIsize = AtomicIsize::new(0);
static COMPASS_WINDOW: AtomicIsize = AtomicIsize::new(0);
/// How far down the game's area a notice at the top middle reaches while it
/// shows (0: none there), for the arrow to keep below it.
static TOAST_LOW: AtomicU32 = AtomicU32::new(0);
/// What was used last: 0 nothing yet, 1 the keyboard or the mouse, 2 an
/// XInput pad, 3 a PlayStation pad.
static LAST_INPUT: AtomicU8 = AtomicU8::new(0);
/// The pad connected now, as `LAST_INPUT` has it (0: none): the prompts
/// until something is used.
static PAD_CONNECTED: AtomicU8 = AtomicU8::new(0);
/// Where the cursor was last seen, on the screen (`cursor_key`): a move to
/// the same place is none.
static CURSOR_AT: AtomicI64 = AtomicI64::new(i64::MIN);

fn cursor_key(at: POINT) -> i64 {
    (i64::from(at.x) << 32) | i64::from(at.y as u32)
}

/// What was used last: with nothing used yet, the pad connected (so a pad
/// player's first page shows its buttons), else none (the keyboard's).
fn last_input_code(last: u8, connected: u8) -> u8 {
    if last == 0 { connected } else { last }
}

const REPAINT_TOAST: u32 = wm::WM_APP + 1;
const REPAINT_BOARD: u32 = wm::WM_APP + 2;
/// From the keyboard hook: the page's key, the reveal key, a typed
/// character (in `wparam`), a key the page's gear waits for (`wparam`,
/// its virtual key). The hook only posts these, so that it answers
/// at once: Windows drops a hook that is slow, and the page's work
/// (reading icons, painting) is not.
const PAGE_KEY: u32 = wm::WM_APP + 3;
const REVEAL_KEY: u32 = wm::WM_APP + 4;
const TYPED: u32 = wm::WM_APP + 5;
const CAPTURED: u32 = wm::WM_APP + 6;
/// F11, while the page beside the game has the keys: the whole screen for it,
/// or not.
const FULL_KEY: u32 = wm::WM_APP + 8;
const VK_F11: u8 = 0x7A;
/// To the arrow's window: a place is guided to, its look comes quicker now.
const GUIDE_WAKE: u32 = wm::WM_APP + 7;

/// How often the page's thread ticks: while the page shows (or the game's
/// pause goes, or the editor of the places), and while it is shut (the pad
/// for the page's buttons held, where the game's window is).
const BOARD_TICK_MS: u32 = 16;
const BOARD_IDLE_MS: u32 = 50;
/// The same while the page only shows on another screen.
const BOARD_ASIDE_MS: u32 = 33;
/// How often the arrow looks: while guiding, and while not (its tick is
/// hurried by `GUIDE_WAKE` too).
const GUIDE_TICK_MS: u32 = 33;
const GUIDE_IDLE_MS: u32 = 500;
/// How often the card at a side looks: while one of its arrows turns to
/// its way, and else.
const CORNER_TURNING_MS: u32 = 50;
const CORNER_TICK_MS: u32 = 100;
/// The page's, the arrow's and the side card's ticks as they are set now.
static BOARD_TICK: AtomicU32 = AtomicU32::new(BOARD_TICK_MS);
static GUIDE_TICK: AtomicU32 = AtomicU32::new(GUIDE_IDLE_MS);
static CORNER_TICK: AtomicU32 = AtomicU32::new(CORNER_TICK_MS);

/// The tick (timer 1) of `hwnd` set to `ms`, where `now` (what it is set
/// to) is another.
fn retime(hwnd: HWND, now: &AtomicU32, ms: u32) {
    if now.swap(ms, Ordering::Relaxed) != ms {
        // SAFETY: the timer of a window of this thread.
        unsafe { wm::SetTimer(hwnd, 1, ms, None) };
    }
}

/// The page is shut and the picture of the game is over it yet, till it goes
/// on.
static COVERS: AtomicBool = AtomicBool::new(false);

/// Whether the picture of the game is to go: it covers a game that is not
/// waited for any more. (Not only as `pause::tick` tells of a change: the
/// page may be shut in the last moment it is waited for, and then the tick
/// sees none.)
fn uncovers(covers: bool, waited_for: bool) -> bool {
    covers && !waited_for
}

/// The game is let go of, or is just to be.
fn game_waited_for() -> bool {
    crate::pause::going() || crate::pause::to_go()
}

/// Whether the page's thread ticks quickly: the page shows (or the editor
/// of the places), or the game is let go of its pause, its Menu button
/// held for it.
fn board_busy() -> bool {
    page::game_held()
        || page::over_open()
        || page::over_place()
        || COVERS.load(Ordering::Relaxed)
        || page::arranging()
        || crate::pause::going()
        || crate::pause::button() != 0
        || crate::mark::runs()
        || crate::leave::runs()
}

/// The arrow's tick as guiding has it.
fn retime_guide(hwnd: HWND) {
    let ms = if page::guiding() {
        GUIDE_TICK_MS
    } else {
        GUIDE_IDLE_MS
    };
    retime(hwnd, &GUIDE_TICK, ms);
}

fn post(window: &AtomicIsize, message: u32) {
    post_with(window, message, 0);
}

/// A repaint of the page waits already: one shows all that changed by then.
static REPAINTS: AtomicBool = AtomicBool::new(false);

fn post_repaint() {
    if BOARD_WINDOW.load(Ordering::Relaxed) != 0 && !REPAINTS.swap(true, Ordering::AcqRel) {
        post(&BOARD_WINDOW, REPAINT_BOARD);
    }
}

#[cfg(feature = "pilot")]
pub fn press_the_pages_key() {
    post(&BOARD_WINDOW, PAGE_KEY);
}

fn post_with(window: &AtomicIsize, message: u32, wparam: WPARAM) {
    let hwnd = window.load(Ordering::Relaxed);
    if hwnd != 0 {
        // SAFETY: a window of ours; a message without pointers.
        unsafe { wm::PostMessageW(hwnd as HWND, message, wparam, 0) };
    }
}

pub struct Mod {
    /// Where the DLL is.
    pub folder: PathBuf,
}

impl Host for Mod {
    fn name(&self) -> &str {
        "Local-Interactive"
    }
    fn default_key(&self) -> u8 {
        0x76 // F7
    }
    fn title_id(&self) -> u32 {
        // The only title the mod knows the stub of.
        0x7952_987A
    }
    fn file(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn one_file(&self) -> Option<PathBuf> {
        let one = self.folder.join(crate::HOME).join(crate::ONE_FILE);
        Some(larp_achievements::kept_file(
            &self.folder.join(crate::ONE_FILE),
            one,
        ))
    }
    fn carried(&self, name: &str) -> Option<&'static [u8]> {
        crate::carried(name)
    }
    fn default_position(&self) -> u8 {
        1 // top, in the middle
    }
    fn credit(&self) -> Option<String> {
        Some(format!(
            "Local-Interactive {} · by Kindeeer",
            env!("CARGO_PKG_VERSION")
        ))
    }
    fn game_language(&self) -> Option<String> {
        // VODKA's and LarpCity's language setting, when the launcher sets one.
        std::env::var("LARP_GAME_LANGUAGE")
            .ok()
            .filter(|l| !l.is_empty() && !l.eq_ignore_ascii_case("auto"))
    }
    fn key(&self, name: &str) -> Option<u8> {
        page::keys::key(name)
    }
    fn key_name(&self, vk: u8) -> String {
        page::keys::key_name(vk)
    }
    fn last_input(&self) -> Option<LastInput> {
        match last_input_code(
            LAST_INPUT.load(Ordering::Relaxed),
            PAD_CONNECTED.load(Ordering::Relaxed),
        ) {
            1 => Some(LastInput::KeyboardMouse),
            2 => Some(LastInput::Pad),
            3 => Some(LastInput::PlayStationPad),
            _ => None,
        }
    }
    fn pad_kind(&self) -> Option<bool> {
        match PAD_CONNECTED.load(Ordering::Relaxed) {
            2 => Some(false),
            3 => Some(true),
            _ => None,
        }
    }
    fn note_input(&self, input: LastInput) {
        LAST_INPUT.store(
            match input {
                LastInput::KeyboardMouse => 1,
                LastInput::Pad => 2,
                LastInput::PlayStationPad => 3,
            },
            Ordering::Relaxed,
        );
    }
    fn read_counts(&self, wanted: page::Wanted) -> bool {
        crate::stats::ask(wanted, self.folder.clone());
        true
    }
    fn follow_counts(&self, wanted: page::Wanted, first: bool, again: bool) {
        crate::stats::follow(wanted, self.folder.clone(), first, again);
    }
    fn screens(&self) -> Vec<page::Screen> {
        let (devices, screens): (Vec<u32>, Vec<page::Screen>) =
            screens().into_iter().map(|(d, s, _)| (d, s)).unzip();
        let names = screen_names(&devices);
        (screens.into_iter().zip(names))
            .map(|(screen, name)| page::Screen { name, ..screen })
            .collect()
    }
    fn here(&self) -> Option<page::Here> {
        crate::here::here()
    }
    fn aim(&self, place: Option<(f32, f32)>) {
        crate::mark::aim(place);
    }
    fn mark(&self, place: Option<(f32, f32)>) {
        crate::mark::want(place);
    }
    fn marks_at_once(&self) -> bool {
        crate::straight::will()
    }
    fn photographs(&self) -> bool {
        crate::photo::can()
    }
    fn photograph(&self, most: (u32, u32)) -> Option<page::Shot> {
        crate::photo::take(most)
    }
    fn photos(&self) -> Option<PathBuf> {
        Some(self.folder.join(crate::HOME).join("photos"))
    }
    fn teleports(&self) -> bool {
        crate::tele::can() && crate::pause::comes()
    }
    fn teleport(&self, to: page::Teleport) {
        crate::tele::want(to);
    }
    fn leave_map(&self) {
        crate::leave::begin();
    }
    fn destination(&self) -> Option<(f32, f32)> {
        crate::tele::goal()
    }
    fn played_ms(&self) -> Option<u64> {
        crate::pause::played_ms()
    }
    fn profile(&self) -> [Option<f32>; 2] {
        crate::profile::scores()
    }
    fn open_page(&self, url: &str) {
        use windows_sys::Win32::UI::Shell::ShellExecuteW;
        use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (open, url) = (wide("open"), wide(url));
        // It may take its time: the page does not wait for it.
        std::thread::spawn(move || {
            // SAFETY: two texts that end in a zero; no window, no arguments.
            unsafe {
                ShellExecuteW(
                    std::ptr::null_mut(),
                    open.as_ptr(),
                    url.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null(),
                    SW_SHOWNORMAL,
                )
            };
        });
    }
    fn set_toast_anchor(&self, anchor: u8) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).anchor = anchor;
    }
    fn show_toast(&self, painter: Painter) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).toast = Some(painter);
        // One repaint waiting is enough: it paints what is asked for then.
        if !TOAST_ASKED.swap(true, Ordering::AcqRel) {
            post(&TOAST_WINDOW, REPAINT_TOAST);
        }
    }
    fn slide_toast(&self, off: u32) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).slide = off;
    }
    fn wait_frame(&self) {
        wait_frame();
    }
    fn hide_toast(&self) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).toast = None;
        post(&TOAST_WINDOW, REPAINT_TOAST);
        // (Asked by the thread that moved it, as the notice is over.)
        behind_the_game_again();
    }
    fn show_board(&self, painter: Painter) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).board = Some(painter);
        post_repaint();
    }
    fn hide_board(&self) {
        SHOWN.lock().unwrap_or_else(PoisonError::into_inner).board = None;
        post_repaint();
    }
}

// ------------------------------------------------------------ the game's window

fn own_process(hwnd: HWND) -> bool {
    let mut pid = 0u32;
    // SAFETY: a window handle (possibly stale); the id is written to `pid`.
    unsafe { wm::GetWindowThreadProcessId(hwnd, &mut pid) };
    pid == std::process::id()
}

fn ours(hwnd: HWND) -> bool {
    let h = hwnd as isize;
    h != 0
        && [
            &TOAST_WINDOW,
            &BOARD_WINDOW,
            &ASIDE_WINDOW,
            &GUIDE_WINDOW,
            &CORNER_WINDOW,
        ]
        .iter()
        .any(|w| h == w.load(Ordering::Relaxed))
}

/// Whether a window of this extended style can be the game's: one that
/// never comes in front is not. (Where the game's picture is of another
/// shape than the screen, VODKA has such a one behind it, as large as the
/// screen, for the black beside the picture.)
fn may_be_the_games(style: u32) -> bool {
    style & wm::WS_EX_NOACTIVATE == 0
}

/// Whether the game has a window (none any more as it quits).
pub fn game_is_there() -> bool {
    game_window().is_some()
}

/// The game's window: this process's largest visible top-level window (that
/// can come in front).
pub(crate) fn game_window() -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, best: LPARAM) -> i32 {
        // SAFETY: `best` is the `(HWND, i64)` handed to `EnumWindows` below.
        let best = unsafe { &mut *(best as *mut (HWND, i64)) };
        // SAFETY: plain queries of a window handle EnumWindows gave.
        unsafe {
            if !own_process(hwnd) || ours(hwnd) || wm::IsWindowVisible(hwnd) == 0 {
                return 1;
            }
            if !may_be_the_games(wm::GetWindowLongPtrW(hwnd, wm::GWL_EXSTYLE) as u32) {
                return 1;
            }
            let mut r: RECT = std::mem::zeroed();
            wm::GetClientRect(hwnd, &mut r);
            let area = i64::from(r.right - r.left) * i64::from(r.bottom - r.top);
            if area > best.1 {
                *best = (hwnd, area);
            }
        }
        1
    }
    // (Asked several times a tick: the last answer is kept for a moment while
    // that window is still there and shown.)
    static KEPT: std::sync::Mutex<Option<(usize, std::time::Instant)>> =
        std::sync::Mutex::new(None);
    let mut kept = KEPT
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    if let Some((hwnd, at)) = *kept {
        let hwnd = hwnd as HWND;
        // SAFETY: plain queries of a window handle (which may be gone).
        let there = unsafe { wm::IsWindow(hwnd) != 0 && wm::IsWindowVisible(hwnd) != 0 };
        if there && at.elapsed() < std::time::Duration::from_millis(500) {
            return Some(hwnd);
        }
    }
    let mut best: (HWND, i64) = (std::ptr::null_mut(), 0);
    // SAFETY: the callback reads `best` only during the call.
    unsafe { wm::EnumWindows(Some(each), &mut best as *mut _ as LPARAM) };
    let found = (best.1 > 0).then_some(best.0);
    *kept = found.map(|h| (h as usize, std::time::Instant::now()));
    found
}

/// Windows' `SetThreadDpiAwarenessContext` (Windows 10 1607 and later),
/// looked up once: on an older Windows there is none, and nothing changes.
fn set_dpi_context() -> Option<unsafe extern "system" fn(isize) -> isize> {
    type Set = unsafe extern "system" fn(isize) -> isize;
    static SET: std::sync::OnceLock<Option<Set>> = std::sync::OnceLock::new();
    *SET.get_or_init(|| {
        let user: Vec<u16> = "user32.dll".encode_utf16().chain([0]).collect();
        // SAFETY: a NUL-ended name; user32 is loaded already (the windows
        // are its), and the function found has the type it is given here.
        unsafe {
            let module = windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(user.as_ptr());
            if module.is_null() {
                return None;
            }
            windows_sys::Win32::System::LibraryLoader::GetProcAddress(
                module,
                c"SetThreadDpiAwarenessContext".as_ptr().cast(),
            )
            .map(|f| std::mem::transmute::<unsafe extern "system" fn() -> isize, Set>(f))
        }
    })
}

/// Windows' "per monitor, version 2" DPI awareness context.
const REAL_PIXELS: isize = -4;

/// Makes this thread see the screen in its real pixels, so that a window
/// it makes is drawn sharp at 150 % or 200 % scaling (a 4K screen) instead
/// of stretched, blurred, by Windows. Each thread that makes a window of
/// ours does this first. Returns the context it had.
fn real_pixels() -> Option<isize> {
    let set = set_dpi_context()?;
    // SAFETY: a context Windows defines; it changes this thread only.
    let was = unsafe { set(REAL_PIXELS) };
    (was != 0).then_some(was)
}

/// `f` run with this thread in real pixels, and its context put back: so
/// the game's place and the pointer are measured as the windows are,
/// whichever thread asks.
pub(crate) fn in_real_pixels<T>(f: impl FnOnce() -> T) -> T {
    let was = real_pixels();
    let done = f();
    if let (Some(was), Some(set)) = (was, set_dpi_context()) {
        // SAFETY: the context this thread had a moment ago.
        unsafe { set(was) };
    }
    done
}

/// The game window's client area on the screen, in real pixels: left, top,
/// width, height.
fn game_area() -> Option<(i32, i32, u32, u32)> {
    in_real_pixels(game_area_here)
}

/// `game_area` in this thread's own pixels.
fn game_area_here() -> Option<(i32, i32, u32, u32)> {
    let hwnd = game_window()?;
    // SAFETY: plain queries of the game's window.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        wm::GetClientRect(hwnd, &mut r);
        let mut p = POINT { x: 0, y: 0 };
        ClientToScreen(hwnd, &mut p);
        let (w, h) = (
            (r.right - r.left).max(0) as u32,
            (r.bottom - r.top).max(0) as u32,
        );
        (w > 0 && h > 0).then_some((p.x, p.y, w, h))
    }
}

/// The number in a screen's device name ("\\\\.\\DISPLAY2").
fn device_number(name: &[u16]) -> u32 {
    (name.iter())
        .filter_map(|&c| char::from_u32(u32::from(c))?.to_digit(10))
        .fold(0, |n, digit| n.wrapping_mul(10).wrapping_add(digit))
}

/// The names of the screens of these device numbers, as their makers gave
/// them; empty where there is none (a laptop's own screen, say). Kept for a
/// while: the gear's page asks each time it is painted.
fn screen_names(devices: &[u32]) -> Vec<String> {
    type Kept = (std::time::Instant, Vec<u32>, Vec<String>);
    static KEPT: Mutex<Option<Kept>> = Mutex::new(None);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((at, of, names)) = &*kept
        && of == devices
        && at.elapsed() < std::time::Duration::from_secs(10)
    {
        return names.clone();
    }
    let all = read_screen_names();
    let names: Vec<String> = (devices.iter())
        .map(|d| {
            let name = all.iter().find(|(device, _)| device == d);
            name.map(|(_, name)| name.clone()).unwrap_or_default()
        })
        .collect();
    *kept = Some((std::time::Instant::now(), devices.to_vec(), names.clone()));
    names
}

/// The name of each screen that is on, after its device number.
fn read_screen_names() -> Vec<(u32, String)> {
    use windows_sys::Win32::Devices::Display::{
        DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME, DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME,
        DISPLAYCONFIG_SOURCE_DEVICE_NAME, DISPLAYCONFIG_TARGET_DEVICE_NAME,
        DisplayConfigGetDeviceInfo, GetDisplayConfigBufferSizes, QDC_ONLY_ACTIVE_PATHS,
        QueryDisplayConfig,
    };
    // SAFETY: plain queries; the lists are as long as Windows asked for and
    // their lengths are given, and each packet tells its own kind and size.
    unsafe {
        let (mut paths, mut modes) = (0, 0);
        if GetDisplayConfigBufferSizes(QDC_ONLY_ACTIVE_PATHS, &mut paths, &mut modes) != 0 {
            return Vec::new();
        }
        let mut path = vec![std::mem::zeroed(); paths as usize];
        let mut mode = vec![std::mem::zeroed(); modes as usize];
        if QueryDisplayConfig(
            QDC_ONLY_ACTIVE_PATHS,
            &mut paths,
            path.as_mut_ptr(),
            &mut modes,
            mode.as_mut_ptr(),
            std::ptr::null_mut(),
        ) != 0
        {
            return Vec::new();
        }
        path.truncate(paths as usize);
        (path.iter())
            .filter_map(|p| {
                let mut source: DISPLAYCONFIG_SOURCE_DEVICE_NAME = std::mem::zeroed();
                source.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_SOURCE_NAME;
                source.header.size = size_of::<DISPLAYCONFIG_SOURCE_DEVICE_NAME>() as u32;
                source.header.adapterId = p.sourceInfo.adapterId;
                source.header.id = p.sourceInfo.id;
                let mut target: DISPLAYCONFIG_TARGET_DEVICE_NAME = std::mem::zeroed();
                target.header.r#type = DISPLAYCONFIG_DEVICE_INFO_GET_TARGET_NAME;
                target.header.size = size_of::<DISPLAYCONFIG_TARGET_DEVICE_NAME>() as u32;
                target.header.adapterId = p.targetInfo.adapterId;
                target.header.id = p.targetInfo.id;
                if DisplayConfigGetDeviceInfo((&raw mut source).cast()) != 0
                    || DisplayConfigGetDeviceInfo((&raw mut target).cast()) != 0
                {
                    return None;
                }
                let name = target.monitorFriendlyDeviceName;
                let end = name.iter().position(|&c| c == 0).unwrap_or(name.len());
                let name = String::from_utf16_lossy(&name[..end]);
                // (No longer than its row in the gear has room for.)
                let name = name.trim().chars().take(32).collect();
                Some((device_number(&source.viewGdiDeviceName), name))
            })
            .collect()
    }
}

/// A screen there is, after the number of its device, and where it is
/// without its taskbar, in real pixels: left, top, width, height.
type Placed = (u32, page::Screen, (i32, i32, u32, u32));

/// The screens there are, by the numbers Windows gave them, without names.
fn screens() -> Vec<Placed> {
    use windows_sys::Win32::Graphics::Gdi::{
        EnumDisplayMonitors, GetMonitorInfoW, HMONITOR, MONITOR_DEFAULTTONEAREST, MONITORINFOEXW,
        MonitorFromWindow,
    };
    struct Found {
        game: HMONITOR,
        all: Vec<Placed>,
    }
    unsafe extern "system" fn each(screen: HMONITOR, _: HDC, _: *mut RECT, found: LPARAM) -> i32 {
        // SAFETY: `found` is the `Found` handed to `EnumDisplayMonitors`
        // below; a query of the screen it gave, `cbSize` telling its kind.
        let (found, info) = unsafe {
            let mut info: MONITORINFOEXW = std::mem::zeroed();
            info.monitorInfo.cbSize = size_of::<MONITORINFOEXW>() as u32;
            if GetMonitorInfoW(screen, (&raw mut info).cast()) == 0 {
                return 1;
            }
            (&mut *(found as *mut Found), info)
        };
        let size = |r: RECT| {
            let (w, h) = (r.right - r.left, r.bottom - r.top);
            (w.max(0) as u32, h.max(0) as u32)
        };
        let (work, (width, height)) = (info.monitorInfo.rcWork, size(info.monitorInfo.rcMonitor));
        let (w, h) = size(work);
        let this = page::Screen {
            number: 0,
            name: String::new(),
            width,
            height,
            main: info.monitorInfo.dwFlags & wm::MONITORINFOF_PRIMARY != 0,
            game: screen == found.game,
        };
        let device = device_number(&info.szDevice);
        (found.all).push((device, this, (work.left, work.top, w, h)));
        1
    }
    let mut all = in_real_pixels(|| {
        let Some(game) = game_window() else {
            return Vec::new();
        };
        // SAFETY: a plain query; the callback has `found` only during the call.
        unsafe {
            let mut found = Found {
                game: MonitorFromWindow(game, MONITOR_DEFAULTTONEAREST),
                all: Vec::new(),
            };
            EnumDisplayMonitors(
                std::ptr::null_mut(),
                std::ptr::null(),
                Some(each),
                &mut found as *mut _ as LPARAM,
            );
            found.all
        }
    });
    all.sort_by_key(|(device, ..)| *device);
    for (number, (_, screen, _)) in (1..).zip(&mut all) {
        screen.number = number;
    }
    // (A test's: number 9 is the game's own, as if it were another one.)
    #[cfg(feature = "pilot")]
    if let Some((device, screen, at)) = all.iter().find(|s| s.1.game).cloned() {
        let game = false;
        let number = 9;
        all.push((
            device,
            page::Screen {
                number,
                game,
                ..screen
            },
            at,
        ));
    }
    all
}

/// Where the page goes on the screen chosen for it, where that is there and
/// not the game's.
fn other_screen() -> Option<(i32, i32, u32, u32)> {
    let to = page::board_screen();
    (screens().into_iter())
        .find(|(_, s, _)| s.number == to && !s.game)
        .map(|(.., at)| at)
}

/// Whether the game (or a window of ours) is in front, for the page: a test
/// build shows it behind other windows too. A screenshot tool in front
/// counts as the game, so that what is on the screen is in the picture.
fn game_in_front() -> bool {
    #[cfg(feature = "pilot")]
    if !crate::pilot::FRONT.load(Ordering::Acquire) {
        return true;
    }
    in_front() || shot_in_front()
}

/// Whether what is ours shows over the game: it is in front, or what is in
/// front is on another screen and nothing covers the game on its own. While
/// nothing is in front (the focus going from one window to another) the
/// last answer stays.
fn game_shown() -> bool {
    use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromWindow};
    static WAS: AtomicBool = AtomicBool::new(false);
    if game_in_front() {
        WAS.store(true, Ordering::Relaxed);
        return true;
    }
    let Some(game) = game_window() else {
        WAS.store(false, Ordering::Relaxed);
        return false;
    };
    // SAFETY: plain queries of window handles.
    let shown = unsafe {
        let front = wm::GetForegroundWindow();
        if front.is_null() {
            return WAS.load(Ordering::Relaxed);
        }
        let screen = MonitorFromWindow(game, MONITOR_DEFAULTTONULL);
        wm::IsIconic(game) == 0
            && !screen.is_null()
            && MonitorFromWindow(front, MONITOR_DEFAULTTONULL) != screen
            && !covered(game)
    };
    WAS.store(shown, Ordering::Relaxed);
    shown
}

/// Whether another program's window covers the game: what is on top at its
/// middle, or at most of five points over it, is not the game's (nor ours).
fn covered(game: HWND) -> bool {
    let Some((left, top, w, h)) = game_area() else {
        return true;
    };
    let at = |x: u32, y: u32| POINT {
        x: left + (w / 4 * x) as i32,
        y: top + (h / 4 * y) as i32,
    };
    let points = [at(2, 2), at(1, 1), at(3, 1), at(1, 3), at(3, 3)];
    let game_at = |p: POINT| {
        // SAFETY: plain queries; a hidden or click-through window is not
        // what `WindowFromPoint` gives.
        let root = unsafe { wm::GetAncestor(wm::WindowFromPoint(p), wm::GA_ROOT) };
        // (Ours, and the game's own other windows, are the game's.)
        !root.is_null() && (root == game || own_process(root))
    };
    let seen: Vec<bool> = points.into_iter().map(game_at).collect();
    !seen[0] || seen.iter().filter(|s| **s).count() < 3
}

/// The programs that take a picture of the screen, by their file's name:
/// Windows' own (the snip of Win+Shift+S, and the Snipping Tool) and a few
/// well known ones.
const SHOT_TOOLS: [&str; 6] = [
    "screenclippinghost.exe",
    "snippingtool.exe",
    "screensketch.exe",
    "sharex.exe",
    "lightshot.exe",
    "greenshot.exe",
];

/// Whether a screenshot tool is in front (see `SHOT_TOOLS`). The answer for
/// the last window asked about is kept, as it is asked at each repaint.
fn shot_in_front() -> bool {
    static LAST: AtomicIsize = AtomicIsize::new(0);
    static WAS: AtomicBool = AtomicBool::new(false);
    // SAFETY: a plain query.
    let front = unsafe { wm::GetForegroundWindow() };
    if front.is_null() {
        return false;
    }
    if LAST.swap(front as isize, Ordering::Relaxed) == front as isize {
        return WAS.load(Ordering::Relaxed);
    }
    let shot = program_of(front).is_some_and(|name| is_shot_tool(&name));
    WAS.store(shot, Ordering::Relaxed);
    shot
}

/// Whether `file` (a program's path or name) is one of `SHOT_TOOLS`.
fn is_shot_tool(file: &str) -> bool {
    let name = file
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(file)
        .to_ascii_lowercase();
    SHOT_TOOLS.contains(&name.as_str())
}

/// The path of the program that has `hwnd`.
fn program_of(hwnd: HWND) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
        QueryFullProcessImageNameW,
    };
    let mut pid = 0u32;
    // SAFETY: a window handle (possibly stale); the id is written to `pid`.
    unsafe { wm::GetWindowThreadProcessId(hwnd, &mut pid) };
    if pid == 0 {
        return None;
    }
    // SAFETY: opening a process to read its name only; closed below.
    let process = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if process.is_null() {
        return None;
    }
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: `buf` holds `len` characters; the handle is open.
    let ok = unsafe {
        QueryFullProcessImageNameW(process, PROCESS_NAME_WIN32, buf.as_mut_ptr(), &mut len)
    };
    // SAFETY: the handle opened above.
    unsafe { CloseHandle(process) };
    (ok != 0).then(|| String::from_utf16_lossy(&buf[..len as usize]))
}

/// The same, for the keyboard.
fn in_front() -> bool {
    // SAFETY: a plain query.
    let front = unsafe { wm::GetForegroundWindow() };
    !front.is_null() && own_process(front)
}

// ------------------------------------------------------------ painting

/// A 32-bit picture of `w` x `h`, its top row first.
fn bitmap_info(w: u32, h: u32) -> BITMAPINFO {
    // SAFETY: plain numbers.
    let mut info: BITMAPINFO = unsafe { std::mem::zeroed() };
    info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
    info.bmiHeader.biWidth = w as i32;
    info.bmiHeader.biHeight = -(h as i32);
    info.bmiHeader.biPlanes = 1;
    info.bmiHeader.biBitCount = 32;
    info.bmiHeader.biCompression = BI_RGB;
    info
}

/// Puts `pixels` (premultiplied BGRA, `w` x `h`) on `hwnd` at `(x, y)`.
#[cfg(test)]
fn put(hwnd: HWND, x: i32, y: i32, w: u32, h: u32, pixels: &[u32]) {
    // SAFETY: GDI objects made and freed here; the DIB holds `w * h` pixels.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        let dc = CreateCompatibleDC(screen);
        let info = bitmap_info(w, h);
        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(
            dc,
            &info,
            DIB_RGB_COLORS,
            &mut bits,
            std::ptr::null_mut(),
            0,
        );
        if !bitmap.is_null() && !bits.is_null() {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits.cast::<u32>(), (w * h) as usize);
            let old = SelectObject(dc, bitmap);
            let at = POINT { x, y };
            let size = SIZE {
                cx: w as i32,
                cy: h as i32,
            };
            let from = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            wm::UpdateLayeredWindow(
                hwnd,
                screen,
                &at,
                &size,
                dc,
                &from,
                0,
                &blend,
                wm::ULW_ALPHA,
            );
            SelectObject(dc, old);
            DeleteObject(bitmap);
            wm::SetWindowPos(
                hwnd,
                over_the_game(),
                0,
                0,
                0,
                0,
                wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE | wm::SWP_SHOWWINDOW,
            );
        }
        DeleteDC(dc);
        ReleaseDC(std::ptr::null_mut(), screen);
    }
}

/// An image's pixel at `i` as premultiplied BGRA: where its mask has it,
/// as opaque as its alpha says (wholly, without one); clear elsewhere.
fn bgra(image: &Image, i: usize) -> u32 {
    if image.mask.as_ref().is_some_and(|m| !m[i]) {
        return 0;
    }
    let [r, g, b] = image.pixels[i];
    let px = 0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
    match image.alpha.as_ref().map(|a| u32::from(a[i])) {
        Some(a) if a < 255 => premultiplied(px, a),
        _ => px,
    }
}

/// `px` (opaque or empty) at `alpha` of 255, premultiplied as the layered
/// window wants it.
fn premultiplied(px: u32, alpha: u32) -> u32 {
    let a = (px >> 24) * alpha / 255;
    let ch = |shift: u32| ((px >> shift) & 0xFF) * alpha / 255;
    a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
}

/// Black, a little more than half opaque (premultiplied): the game under the
/// editor of the places, as under a tool for screenshots.
const DIM: u32 = 0x9C00_0000;

/// `over` (premultiplied) on `under` (premultiplied too, as see-through as
/// it is): what shows through `over` is `under`.
fn over_seen_through(over: u32, under: u32) -> u32 {
    let through = 255 - (over >> 24);
    if through == 0 {
        return over;
    }
    let ch = |shift: u32| {
        let sum = ((over >> shift) & 0xFF) + ((under >> shift) & 0xFF) * through / 255;
        sum.min(255) << shift
    };
    ch(24) | ch(16) | ch(8) | ch(0)
}

/// `over` (premultiplied) on `under` (opaque, or nothing).
fn laid_on(over: u32, under: u32) -> u32 {
    let through = 255 - (over >> 24);
    if through == 0 || under == 0 {
        return over;
    }
    let ch = |shift: u32| {
        let sum = ((over >> shift) & 0xFF) + ((under >> shift) & 0xFF) * through / 255;
        sum.min(255) << shift
    };
    0xFF00_0000 | ch(16) | ch(8) | ch(0)
}

/// What was on the screen as the page opened, small, blurred and darker: it
/// is behind the page while the game is paused.
struct Backdrop {
    w: usize,
    h: usize,
    pixels: Vec<[u8; 3]>,
    /// The screen as it was, not blurred.
    seen: Vec<u32>,
}

impl Backdrop {
    /// So many times smaller than the screen.
    const SMALLER: u32 = 8;
    /// How much of the light is left, of 256.
    const LIGHT: u32 = 138;

    /// Of the screen's part at `(left, top)`, `w` x `h`; None when nothing
    /// can be seen there.
    fn of_screen(left: i32, top: i32, w: u32, h: u32) -> Option<Backdrop> {
        let small = (w / Self::SMALLER, h / Self::SMALLER);
        if small.0 < 8 || small.1 < 8 {
            return None;
        }
        let mut sheet = Sheet::new(small.0, small.1)?;
        // SAFETY: the screen's DC, given back, and the sheet's own.
        let ok = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            SetStretchBltMode(sheet.dc, HALFTONE);
            let (to, from) = (small, (w as i32, h as i32));
            let ok = StretchBlt(
                sheet.dc,
                0,
                0,
                to.0 as i32,
                to.1 as i32,
                screen,
                left,
                top,
                from.0,
                from.1,
                SRCCOPY,
            );
            GdiFlush();
            ReleaseDC(std::ptr::null_mut(), screen);
            ok != 0
        };
        let pixels: Vec<[u8; 3]> = (sheet.pixels().iter())
            .map(|px| [(px >> 16) as u8, (px >> 8) as u8, *px as u8])
            .collect();
        // (A screen that cannot be read is black.)
        let seen = pixels.iter().flatten().any(|&c| c > 12);
        (ok && seen).then(|| {
            let mut backdrop = Self::blurred(small.0 as usize, small.1 as usize, pixels);
            backdrop.seen = Self::as_it_is(left, top, w, h).unwrap_or_default();
            backdrop
        })
    }

    fn as_it_is(left: i32, top: i32, w: u32, h: u32) -> Option<Vec<u32>> {
        let mut sheet = Sheet::new(w, h)?;
        // SAFETY: as above.
        let ok = unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let (to, size) = (sheet.dc, (w as i32, h as i32));
            let ok = StretchBlt(
                to, 0, 0, size.0, size.1, screen, left, top, size.0, size.1, SRCCOPY,
            );
            GdiFlush();
            ReleaseDC(std::ptr::null_mut(), screen);
            ok != 0
        };
        ok.then(|| sheet.pixels().iter().map(|px| px | 0xFF00_0000).collect())
    }

    fn blurred(w: usize, h: usize, mut pixels: Vec<[u8; 3]>) -> Backdrop {
        const BY: usize = 2;
        let mut line: Vec<[u8; 3]> = Vec::new();
        // The mean of each and those beside it, thrice, is as good as round.
        let mut along = |pixels: &mut [[u8; 3]], from: usize, step: usize, n: usize| {
            line.clear();
            line.extend((0..n).map(|i| pixels[from + i * step]));
            for i in 0..n {
                let mut sum = [0u32; 3];
                for j in 0..=2 * BY {
                    let px = line[(i + j).saturating_sub(BY).min(n - 1)];
                    for (s, c) in sum.iter_mut().zip(px) {
                        *s += u32::from(c);
                    }
                }
                pixels[from + i * step] = sum.map(|s| (s / (2 * BY as u32 + 1)) as u8);
            }
        };
        for _ in 0..3 {
            for y in 0..h {
                along(&mut pixels, y * w, 1, w);
            }
            for x in 0..w {
                along(&mut pixels, x, w, h);
            }
        }
        for c in pixels.iter_mut().flatten() {
            *c = (u32::from(*c) * Self::LIGHT / 256) as u8;
        }
        let seen = Vec::new();
        Backdrop { w, h, pixels, seen }
    }

    /// As large as `w` x `h`, for the page's window.
    fn grown(&self, w: u32, h: u32) -> Vec<u32> {
        let (w, h) = (w as usize, h as usize);
        // Where each is among the small ones: the one before it, and how far
        // it is to the next, of 256.
        let among = |n: usize, small: usize| -> Vec<(usize, usize, u32)> {
            (0..n)
                .map(|i| {
                    let at = ((2 * i + 1) * small * 128 / n).saturating_sub(128);
                    let first = (at / 256).min(small - 1);
                    (first, (first + 1).min(small - 1), (at % 256) as u32)
                })
                .collect()
        };
        let (across, down) = (among(w, self.w), among(h, self.h));
        let mut out = Vec::with_capacity(w * h);
        let mut row: Vec<[u32; 3]> = Vec::new();
        for (above, below, part) in down {
            row.clear();
            let of = |y: usize| &self.pixels[y * self.w..][..self.w];
            row.extend(of(above).iter().zip(of(below)).map(|(a, b)| {
                std::array::from_fn(|c| u32::from(a[c]) * (256 - part) + u32::from(b[c]) * part)
            }));
            out.extend(across.iter().map(|&(left, right, part)| {
                let (a, b) = (row[left], row[right]);
                let ch = |c: usize| (a[c] * (256 - part) + b[c] * part) >> 16;
                0xFF00_0000 | ch(0) << 16 | ch(1) << 8 | ch(2)
            }));
        }
        out
    }
}

fn hide(hwnd: HWND) {
    // SAFETY: a window of ours.
    unsafe { wm::ShowWindow(hwnd, wm::SW_HIDE) };
}

/// The calling thread ahead of the game's own, which can keep every core
/// busy: the notice's threads only work a moment a frame.
fn ahead_of_the_game() {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_HIGHEST,
    };
    // SAFETY: this thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_HIGHEST) };
}

/// A window of ours that shows, no longer among those over all others.
fn fell_behind(visible: bool, style: u32) -> bool {
    visible && style & wm::WS_EX_TOPMOST == 0
}

/// Puts back over the game what was over it. As a program (or the game)
/// takes the game's window out of those over all others, Windows takes the
/// windows it owns out with it, and the game may come over them: the page
/// would have the pad and the keys, and nobody would see it.
fn stay_over() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    let often = Duration::from_millis(250);
    if LAST.get().is_some_and(|t| t.elapsed() < often) || !in_front() {
        return;
    }
    LAST.set(Some(Instant::now()));
    // From the lowest to the highest.
    for (window, name) in [
        (&COMPASS_WINDOW, "compass"),
        (&MAP_WINDOW, "map"),
        (&CORNER_WINDOW, "corner"),
        (&GUIDE_WINDOW, "guide"),
        (&BOARD_WINDOW, "page"),
        (&TOAST_WINDOW, "notice"),
    ] {
        let hwnd = window.load(Ordering::Relaxed) as HWND;
        // SAFETY: windows of ours, asked and placed without waiting for
        // their threads.
        unsafe {
            if hwnd.is_null()
                || !fell_behind(
                    wm::IsWindowVisible(hwnd) != 0,
                    wm::GetWindowLongPtrW(hwnd, wm::GWL_EXSTYLE) as u32,
                )
            {
                continue;
            }
            tracing::debug!(name, "put back over the game");
            wm::SetWindowPos(
                hwnd,
                over_the_game(),
                0,
                0,
                0,
                0,
                wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE | wm::SWP_ASYNCWINDOWPOS,
            );
        }
    }
}

/// Where a window of ours goes: over all others.
#[cfg(not(feature = "pilot"))]
fn over_the_game() -> HWND {
    wm::HWND_TOPMOST
}

/// In a test's build the same while the game is in front, else only just over
/// the game, under whatever covers it.
#[cfg(feature = "pilot")]
fn over_the_game() -> HWND {
    if in_front() {
        return wm::HWND_TOPMOST;
    }
    let mut at = game_window().unwrap_or(std::ptr::null_mut());
    // SAFETY: plain queries of windows.
    unsafe {
        while !at.is_null() {
            at = wm::GetWindow(at, wm::GW_HWNDPREV);
            if !at.is_null() && !own_process(at) && wm::IsWindowVisible(at) != 0 {
                let on_top = wm::GetWindowLongPtrW(at, wm::GWL_EXSTYLE) as u32 & wm::WS_EX_TOPMOST;
                return if on_top == 0 { at } else { wm::HWND_NOTOPMOST };
            }
        }
    }
    wm::HWND_NOTOPMOST
}

thread_local! {
    /// The priority a thread that waits for frames had before it was put
    /// ahead of the game; none while it is not.
    static RAISED: std::cell::Cell<Option<i32>> = const { std::cell::Cell::new(None) };
}

/// The thread that moves a notice back to the priority it had: the notice
/// is over (the worker that shows them does other work, and waits, too).
fn behind_the_game_again() {
    use windows_sys::Win32::System::Threading::{GetCurrentThread, SetThreadPriority};
    if let Some(was) = RAISED.take() {
        // SAFETY: this thread's own priority.
        unsafe { SetThreadPriority(GetCurrentThread(), was) };
    }
}

/// Waits for the screen's next refresh, or the one after on a fast screen:
/// some 60 a second (at most 75, as on a 75 Hz or a 144 Hz screen), as
/// smooth as the notice needs and no more of the game's time. The thread
/// is ahead of the game until the notice is hidden.
fn wait_frame() {
    // (One refresh at 60 and 75 Hz, two at 120 and 144 Hz, three at 165 Hz,
    // four at 240 Hz.)
    wait_refresh(std::time::Duration::from_millis(13));
}

/// Waits for the screen's next refresh that is no sooner than `shortest`
/// after the last one waited for.
fn wait_refresh(shortest: std::time::Duration) {
    use std::cell::Cell;
    use std::time::Instant;
    use windows_sys::Win32::System::Threading::{GetCurrentThread, GetThreadPriority};
    /// What `GetThreadPriority` gives when it fails.
    const NO_PRIORITY: i32 = i32::MAX;
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    if RAISED.get().is_none() {
        // SAFETY: this thread's own priority.
        let was = unsafe { GetThreadPriority(GetCurrentThread()) };
        if was != NO_PRIORITY {
            RAISED.set(Some(was));
        }
        ahead_of_the_game();
    }
    let last = LAST.get().unwrap_or_else(Instant::now);
    for _ in 0..8 {
        // SAFETY: waits for the desktop's next composition.
        if unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() } != 0
            || last.elapsed() >= shortest
        {
            break;
        }
    }
    // No composition to wait for.
    if let Some(rest) = shortest.checked_sub(last.elapsed()) {
        std::thread::sleep(rest);
    }
    LAST.set(Some(Instant::now()));
}

/// The notice's window's picture, kept from frame to frame, and how its
/// frames went (for the log).
struct Sheet {
    dc: HDC,
    bitmap: HBITMAP,
    bits: *mut u32,
    w: u32,
    h: u32,
    up: bool,
    raised: std::time::Instant,
    frames: u32,
    first: std::time::Instant,
    last: std::time::Instant,
    longest: std::time::Duration,
}

impl Sheet {
    fn new(w: u32, h: u32) -> Option<Sheet> {
        // SAFETY: GDI objects, freed in `drop`.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            let info = bitmap_info(w, h);
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            SelectObject(dc, bitmap);
            let now = std::time::Instant::now();
            Some(Sheet {
                dc,
                bitmap,
                bits: bits.cast(),
                w,
                h,
                up: false,
                raised: now,
                frames: 0,
                first: now,
                last: now,
                longest: std::time::Duration::ZERO,
            })
        }
    }

    fn pixels(&mut self) -> &mut [u32] {
        // SAFETY: the DIB holds `w * h` pixels and lives as long as this.
        unsafe { std::slice::from_raw_parts_mut(self.bits, (self.w * self.h) as usize) }
    }

    /// Shows it on `hwnd` at `(x, y)`, over the game.
    fn show(&mut self, hwnd: HWND, x: i32, y: i32) {
        self.put(hwnd, x, y);
        // Over the game again now and then, not at every frame; the page
        // stays under a notice that shows (the settings' samples).
        if !self.up || self.raised.elapsed() > std::time::Duration::from_millis(500) {
            self.raised = std::time::Instant::now();
            // SAFETY: windows of ours.
            unsafe {
                let notice = TOAST_WINDOW.load(Ordering::Relaxed) as HWND;
                let under = hwnd != notice && wm::IsWindowVisible(notice) != 0;
                wm::SetWindowPos(
                    hwnd,
                    if under { notice } else { over_the_game() },
                    0,
                    0,
                    0,
                    0,
                    wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE | wm::SWP_SHOWWINDOW,
                );
            }
        }
        let now = std::time::Instant::now();
        if self.up {
            self.longest = self.longest.max(now - self.last);
            self.frames += 1;
        } else {
            (self.up, self.first, self.frames) = (true, now, 0);
            self.longest = std::time::Duration::ZERO;
        }
        self.last = now;
    }

    /// The part of its picture at `spot` (left, top, width and height) onto
    /// `dc`, from its left and top.
    fn onto(&self, dc: HDC, (x, y, w, h): (u32, u32, u32, u32)) {
        // SAFETY: this sheet's own DC, and one the caller has.
        unsafe {
            GdiFlush();
            BitBlt(
                dc, 0, 0, w as i32, h as i32, self.dc, x as i32, y as i32, SRCCOPY,
            );
        }
    }

    /// Its picture on `hwnd` at `(x, y)`.
    fn put(&self, hwnd: HWND, x: i32, y: i32) {
        // SAFETY: a window of ours, and this sheet's own DC.
        unsafe {
            GdiFlush();
            let (at, from) = (POINT { x, y }, POINT { x: 0, y: 0 });
            let size = SIZE {
                cx: self.w as i32,
                cy: self.h as i32,
            };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            wm::UpdateLayeredWindow(
                hwnd,
                std::ptr::null_mut(),
                &at,
                &size,
                self.dc,
                &from,
                0,
                &blend,
                wm::ULW_ALPHA,
            );
        }
    }

    /// Takes it off the screen.
    fn hide(&mut self, hwnd: HWND) {
        hide(hwnd);
        if std::mem::take(&mut self.up) && self.frames > 0 {
            let seconds = (self.last - self.first).as_secs_f32().max(0.001);
            tracing::info!(
                frames = self.frames,
                per_second = (self.frames as f32 / seconds).round(),
                longest_ms = self.longest.as_millis() as u64,
                "the notice's frames"
            );
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // SAFETY: made in `new`, used nowhere else.
        unsafe {
            DeleteDC(self.dc);
            DeleteObject(self.bitmap);
        }
    }
}

/// Where the notice's window goes in a game of `w` x `h`: its place and
/// size (as far as the game's edge it slides to, the same all along), and
/// where the notice is in it at `slide`.
struct Place {
    window: (u32, u32, u32, u32),
    at: (i64, i64),
}

/// At the corner or side `anchor`, or at the player's own `spot` (from
/// where it slides in from the nearer side, left or right).
fn toast_place(
    anchor: u8,
    spot: Option<(u16, u16)>,
    slide: u32,
    (iw, ih): (u32, u32),
    (w, h): (u32, u32),
) -> Option<Place> {
    let inset = (28 * h).div_ceil(1080);
    if iw + inset > w || ih + inset > h {
        return None;
    }
    let gone = i64::from(page::SLIDE_GONE);
    let slide = i64::from(slide).min(gone);
    // Rounded up, so that gone is gone.
    let off = |span: u32| (i64::from(span) * slide + gone - 1) / gone;
    if let Some(spot) = spot {
        let (x, y) = page::spot_place(spot, (iw, ih), (w, h));
        return Some(if x + iw / 2 >= w / 2 {
            let wide = w - x;
            Place {
                window: (x, y, wide, ih),
                at: (off(wide), 0),
            }
        } else {
            let wide = x + iw;
            Place {
                window: (0, y, wide, ih),
                at: (i64::from(x) - off(wide), 0),
            }
        });
    }
    // From the edge it is nearest to; in the middle, from the top or bottom.
    let (x, y) = page::notice_place((iw, ih), (w, h), anchor);
    let (wide, down, up) = (x + iw, y + ih, h - y);
    Some(if x == (w - iw) / 2 {
        if y < h / 2 {
            Place {
                window: (x, 0, iw, down),
                at: (0, i64::from(y) - off(down)),
            }
        } else {
            Place {
                window: (x, y, iw, up),
                at: (0, off(up)),
            }
        }
    } else if x < w / 2 {
        Place {
            window: (0, y, wide, ih),
            at: (i64::from(x) - off(wide), 0),
        }
    } else {
        Place {
            window: (x, y, w - x, ih),
            at: (off(w - x), 0),
        }
    })
}

/// Puts `image` on a sheet `w` wide at `at`, the rest of it clear.
fn lay(sheet: &mut [u32], w: u32, image: &Image, at: (i64, i64), alpha: u32) {
    sheet.fill(0);
    lay_rows(sheet, w, image, at, alpha, None);
}

/// Puts `image` at `at` on a sheet `w` wide where `image` was laid the same
/// way before (`lay`, at `at` and `alpha`) as `was`: only what changed.
fn lay_again(sheet: &mut [u32], w: u32, image: &Image, at: (i64, i64), alpha: u32, was: &Image) {
    lay_rows(sheet, w, image, at, alpha, Some(was));
}

/// `image`'s rows on the sheet: all of each, or (with `was`) what changed.
fn lay_rows(
    sheet: &mut [u32],
    w: u32,
    image: &Image,
    at: (i64, i64),
    alpha: u32,
    was: Option<&Image>,
) {
    for (row, line) in sheet.chunks_exact_mut(w as usize).enumerate() {
        let from_row = row as i64 - at.1;
        if from_row < 0 || from_row >= i64::from(image.height) {
            continue;
        }
        let (mut first, mut last) = (0, i64::from(image.width));
        if let Some(was) = was {
            let Some((a, b)) = changed_in_row(was, image, from_row as usize) else {
                continue;
            };
            (first, last) = (a as i64, b as i64);
        }
        let from = from_row as usize * image.width as usize;
        let first = (at.0 + first).max(0);
        let last = (at.0 + last).min(i64::from(w));
        for col in first..last {
            let px = bgra(image, from + (col - at.0) as usize);
            line[col as usize] = if alpha >= 255 {
                px
            } else {
                premultiplied(px, alpha)
            };
        }
    }
}

/// Whether `new` can be laid over `old` by what changed: as large, both
/// with a mask (and an alpha) or neither.
fn comparable(old: &Image, new: &Image) -> bool {
    (old.width, old.height) == (new.width, new.height)
        && old.mask.is_some() == new.mask.is_some()
        && old.alpha.is_some() == new.alpha.is_some()
        && old.pixels.len() == new.pixels.len()
        && new.pixels.len() == (new.width * new.height) as usize
}

/// So many pixels of a row are looked at together.
const ALONG: usize = 32;

/// Whether the pixels `part` of the two, which are `comparable`, are the same.
fn same_in(old: &Image, new: &Image, part: std::ops::Range<usize>) -> bool {
    old.pixels[part.clone()] == new.pixels[part.clone()]
        && (old.mask.as_ref().zip(new.mask.as_ref()))
            .is_none_or(|(a, b)| a[part.clone()] == b[part.clone()])
        && (old.alpha.as_ref().zip(new.alpha.as_ref()))
            .is_none_or(|(a, b)| a[part.clone()] == b[part])
}

/// What of row `row` of `new` differs from `old` (a pixel, its mask or alpha),
/// from the first to past the last; none where nothing does. The two are
/// `comparable`.
fn changed_in_row(old: &Image, new: &Image, row: usize) -> Option<(usize, usize)> {
    let w = new.width as usize;
    let span = row * w..(row + 1) * w;
    let (a, b) = (&old.pixels[span.clone()], &new.pixels[span.clone()]);
    let (ma, mb) = (
        old.mask.as_ref().map(|m| &m[span.clone()]),
        new.mask.as_ref().map(|m| &m[span.clone()]),
    );
    let (aa, ab) = (
        old.alpha.as_ref().map(|m| &m[span.clone()]),
        new.alpha.as_ref().map(|m| &m[span]),
    );
    if a == b && ma == mb && aa == ab {
        return None;
    }
    let differs = |i: usize| {
        a[i] != b[i] || ma.map(|m| m[i]) != mb.map(|m| m[i]) || aa.map(|m| m[i]) != ab.map(|m| m[i])
    };
    let first = (0..w).find(|&i| differs(i))?;
    let last = (first..w).rev().find(|&i| differs(i))?;
    Some((first, last + 1))
}

fn repaint_toast(hwnd: HWND) {
    /// What is laid on the sheet now: the notice's picture, where and how
    /// opaque (a frame like the last but for its light changes only that).
    type Laid = (Image, (i64, i64), u32);
    thread_local! {
        static SHEET: std::cell::RefCell<Option<Sheet>> = const { std::cell::RefCell::new(None) };
        static LAID: std::cell::RefCell<Option<Laid>> = const { std::cell::RefCell::new(None) };
    }
    // Before what to show is read: a repaint asked for from here on is
    // another.
    TOAST_ASKED.store(false, Ordering::Release);
    let (painter, anchor, slide) = {
        let shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        (shown.toast.clone(), shown.anchor, shown.slide)
    };
    SHEET.with_borrow_mut(|sheet| {
        let spot = page::custom_spot(page::Element::Notice);
        let placed = (|| {
            // (Not over the editor of the places, which shows its own.)
            let painter = painter.filter(|_| game_shown() && !page::arranging())?;
            let (left, top, w, h) = game_area()?;
            let image = painter(w, h)?;
            let size = (image.width, image.height);
            let place = toast_place(anchor, spot, slide, size, (w, h))?;
            // How far down it reaches over the top middle, where the arrow is.
            let low = match spot {
                None if anchor == 1 => place.window.1 + place.window.3,
                None => 0,
                Some(spot) => {
                    let (x, y) = page::spot_place(spot, size, (w, h));
                    let over = x <= w / 2 && w / 2 <= x + size.0 && y < h / 2;
                    if over { y + size.1 } else { 0 }
                }
            };
            Some((left, top, image, place, low))
        })();
        let Some((left, top, image, place, low)) = placed else {
            TOAST_LOW.store(0, Ordering::Release);
            LAID.set(None);
            match sheet {
                Some(sheet) => sheet.hide(hwnd),
                None => hide(hwnd),
            }
            return;
        };
        let (x, y, w, h) = place.window;
        TOAST_LOW.store(low, Ordering::Release);
        if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            let up = sheet.take().is_some_and(|s| s.up);
            *sheet = Sheet::new(w, h);
            LAID.set(None);
            if let Some(sheet) = sheet {
                sheet.up = up;
            }
        }
        let Some(sheet) = sheet else {
            return hide(hwnd);
        };
        let alpha = u32::from(page::notice_alpha());
        LAID.with_borrow_mut(|laid| {
            let was = laid
                .take()
                .filter(|(was, at, a)| *at == place.at && *a == alpha && comparable(was, &image));
            match &was {
                Some((was, ..)) => lay_again(sheet.pixels(), w, &image, place.at, alpha, was),
                None => lay(sheet.pixels(), w, &image, place.at, alpha),
            }
            *laid = Some((image, place.at, alpha));
        });
        sheet.show(hwnd, left + x as i32, top + y as i32);
    });
}

/// What the arrow last showed, and where.
#[derive(Clone, Copy, PartialEq)]
struct Guided {
    arrow: page::Arrow,
    at: (i32, i32),
    /// The notice above it, as `TOAST_LOW`.
    low: u32,
    /// The game's area it was placed in, and the player's own spot for it.
    area: (i32, i32, u32, u32),
    spot: Option<(u16, u16)>,
}

/// The arrow to the place chosen on the map, over the game: only while
/// one is chosen and the game goes on in front, the page not showing and
/// where the player is known. Painted again only when it changes.
fn repaint_guide(hwnd: HWND) {
    use std::cell::{Cell, RefCell};
    thread_local! {
        static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
        static LAST: Cell<Option<Guided>> = const { Cell::new(None) };
    }
    let wanted = (|| {
        if !page::guiding() || page::game_stopped() || crate::pause::going() {
            return None;
        }
        // (The page's thread finds the game's window at every tick.)
        let (area, front) = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))?;
        if !front || !crate::pause::running() {
            return None;
        }
        // (Turning to its way rather than jumping there.)
        let arrow = page::guide_shown(crate::here::here())?;
        Some((arrow, area))
    })();
    let Some((arrow, (left, top, w, h))) = wanted else {
        if LAST.take().is_some() {
            hide(hwnd);
            SHEET.with_borrow_mut(|s| {
                if let Some(s) = s {
                    s.up = false;
                }
            });
        }
        return;
    };
    let low = TOAST_LOW.load(Ordering::Acquire);
    let area = (left, top, w, h);
    let spot = page::custom_spot(page::Element::Guide);
    SHEET.with_borrow_mut(|sheet| {
        let shown = LAST.get();
        // The same, where it was: over the game again now and then, no more.
        if let (Some(was), Some(s)) = (shown, sheet.as_mut())
            && was.arrow == arrow
            && was.low == low
            && was.area == area
            && was.spot == spot
        {
            if s.raised.elapsed() > std::time::Duration::from_secs(1) {
                s.show(hwnd, was.at.0, was.at.1);
            }
            return;
        }
        let Some(image) = page::guide_picture(arrow, h) else {
            return;
        };
        let (iw, ih) = (image.width, image.height);
        if iw > w || ih > h {
            return;
        }
        // Top middle, just under the game's compass and clear of the
        // game's subtitles below; just under a notice showing there. Or
        // where the player put it.
        let (under_compass, gap) = (page::guide_top_inset(h), (14 * h).div_ceil(1080));
        let (x, y) = match spot {
            Some(spot) => page::spot_place(spot, (iw, ih), (w, h)),
            None => ((w - iw) / 2, guide_top(under_compass, gap, low, ih, h)),
        };
        let at = (left + x as i32, top + y as i32);
        if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (iw, ih)) {
            let up = sheet.take().is_some_and(|s| s.up);
            *sheet = Sheet::new(iw, ih);
            if let Some(s) = sheet {
                s.up = up;
            }
        }
        let Some(s) = sheet else {
            return;
        };
        let alpha = u32::from(page::notice_alpha());
        lay(s.pixels(), iw, &image, (0, 0), alpha);
        s.show(hwnd, at.0, at.1);
        LAST.set(Some(Guided {
            arrow,
            at,
            low,
            area,
            spot,
        }));
    });
}

/// Where the arrow's top goes: `top` from the top, or `gap` under a notice
/// reaching `low` down, while that leaves it on the game's upper half.
fn guide_top(top: u32, gap: u32, low: u32, ih: u32, h: u32) -> u32 {
    let under = low + gap;
    if low > 0 && under + ih <= h / 2 {
        under.max(top)
    } else {
        top
    }
}

/// A button, key or click went down since the last look, with the game
/// itself in front (for the card at a side, which then goes): the pad's A
/// (the cross), Enter, Space, Escape or the left mouse button. A short tap
/// between two looks counts too (the keyboard's hook, the tick's pad and
/// the mouse's "pressed since").
fn pressed_now() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_LBUTTON};
    static HELD: AtomicBool = AtomicBool::new(false);
    // (Each asked every time: what went down elsewhere is not kept for when
    // the game comes in front.)
    let keys = TAPPED.swap(false, Ordering::Relaxed);
    let pad = PAD_TAPPED.swap(false, Ordering::Relaxed);
    // SAFETY: a plain query of the button's state.
    let mouse = unsafe { GetAsyncKeyState(i32::from(VK_LBUTTON)) } as u16;
    let down = mouse & 0x8000 != 0;
    let click = (down && !HELD.swap(down, Ordering::Relaxed)) || mouse & 1 != 0;
    if !down {
        HELD.store(false, Ordering::Relaxed);
    }
    in_front() && (keys || pad || click)
}

/// The pad's A (the cross) went down since `pressed_now` last looked.
static PAD_TAPPED: AtomicBool = AtomicBool::new(false);

/// A card shown at a side of the game: which, where on the screen, and the
/// game's area and the player's own spot it was placed by.
type Cornered = (
    page::Corner,
    (i32, i32),
    (i32, i32, u32, u32),
    Option<(u16, u16)>,
);

/// The card at a side of the game (what the last session did, or what is
/// nearby), as the achievements say: shown, moved or hidden.
fn repaint_corner(hwnd: HWND) {
    use std::cell::RefCell;
    thread_local! {
        static SHEET: RefCell<Option<Sheet>> = const { RefCell::new(None) };
        /// The card shown, where, and the game's area and the player's own
        /// spot it was placed by.
        static LAST: RefCell<Option<Cornered>> = const { RefCell::new(None) };
    }
    let pressed = pressed_now();
    let wanted = (|| {
        if crate::pause::going() {
            return None;
        }
        let (area, front) = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))?;
        // (On the title screen the game's clocks stand but it draws: the
        // last session shows there alone; what is nearby as it goes on.)
        let running = crate::pause::running();
        if !front || !(running || crate::pause::draws() == Some(true)) {
            return None;
        }
        let card = page::corner_now(crate::here::here(), pressed, page::game_stopped())?;
        if card.left == running {
            return None;
        }
        Some((card, area))
    })();
    let Some((card, (left, top, w, h))) = wanted else {
        if LAST.take().is_some() {
            hide(hwnd);
            SHEET.with_borrow_mut(|s| {
                if let Some(s) = s {
                    s.up = false;
                }
            });
        }
        return;
    };
    // In the middle of the game (what the last session did); at the right,
    // a third down, clear of the notices above (what is nearby); or where
    // the player put them.
    let element = if card.left {
        page::Element::Summary
    } else {
        page::Element::Nearby
    };
    let (area, spot) = ((left, top, w, h), page::custom_spot(element));
    SHEET.with_borrow_mut(|sheet| {
        let same = LAST.with_borrow(|last| {
            last.as_ref()
                .filter(|(was, _, at_area, at_spot)| {
                    *was == card && *at_area == area && *at_spot == spot
                })
                .map(|(_, at, ..)| *at)
        });
        if let (Some(at), Some(s)) = (same, sheet.as_mut()) {
            if s.raised.elapsed() > std::time::Duration::from_secs(1) {
                s.show(hwnd, at.0, at.1);
            }
            return;
        }
        let Some(image) = page::corner_picture(&card, h) else {
            return;
        };
        let (iw, ih) = (image.width, image.height);
        let inset = (36 * h).div_ceil(1080);
        if iw + 2 * inset > w || ih > h {
            if let Some(s) = sheet.as_mut() {
                s.hide(hwnd);
            }
            return;
        }
        let (x, y) = page::element_place(element, (iw, ih), (w, h));
        let at = (left + x as i32, top + y as i32);
        if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (iw, ih)) {
            let up = sheet.take().is_some_and(|s| s.up);
            *sheet = Sheet::new(iw, ih);
            if let Some(s) = sheet {
                s.up = up;
            }
        }
        let Some(s) = sheet else {
            return;
        };
        let alpha = u32::from(page::notice_alpha());
        lay(s.pixels(), iw, &image, (0, 0), alpha);
        s.show(hwnd, at.0, at.1);
        LAST.set(Some((card, at, area, spot)));
    });
}

unsafe extern "system" fn corner_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the side card", || match message {
        wm::WM_TIMER => {
            repaint_corner(hwnd);
            let ms = if page::corner_turning() {
                CORNER_TURNING_MS
            } else {
                CORNER_TICK_MS
            };
            retime(hwnd, &CORNER_TICK, ms);
            0
        }
        wm::WM_MOUSEACTIVATE => wm::MA_NOACTIVATE as LRESULT,
        wm::WM_NCHITTEST => wm::HTTRANSPARENT as LRESULT,
        // SAFETY: the default handling of a window of ours.
        _ => unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) },
    })
}

unsafe extern "system" fn guide_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the arrow", || match message {
        wm::WM_TIMER | GUIDE_WAKE => {
            repaint_guide(hwnd);
            retime_guide(hwnd);
            0
        }
        wm::WM_MOUSEACTIVATE => wm::MA_NOACTIVATE as LRESULT,
        wm::WM_NCHITTEST => wm::HTTRANSPARENT as LRESULT,
        // SAFETY: the default handling of a window of ours.
        _ => unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) },
    })
}

/// The page's picture, kept while it shows and let go with it (15 MB at
/// 2560x1440, and as much for what is behind it).
struct Page {
    sheet: Sheet,
    /// Where the page is on it.
    spot: (u32, u32, u32, u32),
    /// What is behind it (none: the game itself is).
    behind: Option<Vec<u32>>,
    /// The picture laid on it last, how opaque and whether dimmed: the next
    /// lays only what changed (the map moved, a card chosen).
    laid: Option<(Image, u32, bool)>,
}

impl Page {
    fn new(w: u32, h: u32, backdrop: Option<&Backdrop>) -> Option<Page> {
        let mut page = Page {
            sheet: Sheet::new(w, h)?,
            spot: (0, 0, 0, 0),
            behind: backdrop.map(|b| b.grown(w, h)),
            laid: None,
        };
        page.clear();
        Some(page)
    }

    /// The part of it a window beside the game shows: the page alone, or all
    /// there is where it has the whole screen.
    fn shown(&self) -> (u32, u32, u32, u32) {
        if page::aside_full() {
            (0, 0, self.sheet.w, self.sheet.h)
        } else {
            self.spot
        }
    }

    /// Only what is behind the page.
    fn clear(&mut self) {
        self.laid = None;
        match &self.behind {
            Some(behind) => self.sheet.pixels().copy_from_slice(behind),
            None => self.sheet.pixels().fill(0),
        }
    }

    /// The page's picture at `spot`, at `alpha` of 255; where it has
    /// nothing, the game dimmed when `dim` (the editor of the places).
    /// Only what changed since the last is laid, where that was at the
    /// same spot the same way.
    fn lay(&mut self, image: Image, spot: (u32, u32, u32, u32), alpha: u32, dim: bool) {
        if std::mem::replace(&mut self.spot, spot) != spot {
            self.clear();
        }
        let was = (self.laid.take())
            .filter(|(was, a, d)| *a == alpha && *d == dim && comparable(was, &image))
            .map(|(was, ..)| was);
        let laid_as = (alpha, dim);
        let (w, h) = (self.sheet.w as usize, self.sheet.h as usize);
        let (x0, y0) = (spot.0 as usize, spot.1 as usize);
        let wide = image.width as usize;
        let behind = self.behind.as_deref();
        // (What is behind a paused game is dimmed already.)
        let dim = dim && behind.is_none();
        // SAFETY: as in `Sheet::pixels`; `behind` is another part of self.
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.sheet.bits, w * h) };
        for row in 0..(image.height as usize).min(h.saturating_sub(y0)) {
            let start = (y0 + row) * w + x0;
            let n = wide.min(w.saturating_sub(x0));
            let (first, last) = match &was {
                Some(was) => match changed_in_row(was, &image, row) {
                    Some((a, b)) => (a.min(n), b.min(n)),
                    None => continue,
                },
                None => (0, n),
            };
            // (Snow changes a little all along a row: what lies between stays.)
            let mut same = false;
            for (col, px) in (first..last).zip(pixels[start + first..start + last].iter_mut()) {
                if (col - first) % ALONG == 0 {
                    let part = row * wide + col..row * wide + (col + ALONG).min(last);
                    same = was.as_ref().is_some_and(|was| same_in(was, &image, part));
                }
                if same {
                    continue;
                }
                let lit = match bgra(&image, row * wide + col) {
                    0 if dim => DIM,
                    // (Partly see-through: the dimmed game through it.)
                    lit if dim && lit >> 24 < 0xFF => over_seen_through(lit, DIM),
                    lit => lit,
                };
                let lit = if alpha >= 255 {
                    lit
                } else {
                    premultiplied(lit, alpha)
                };
                *px = behind.map_or(lit, |b| laid_on(lit, b[start + col]));
            }
        }
        self.laid = Some((image, laid_as.0, laid_as.1));
    }
}

thread_local! {
    /// When the snow on the page was last moved on.
    static SNOWED: std::cell::Cell<Option<std::time::Instant>> =
        const { std::cell::Cell::new(None) };
}

fn repaint_board(hwnd: HWND) {
    thread_local! {
        static PAGE: std::cell::RefCell<Option<Page>> = const { std::cell::RefCell::new(None) };
        static BACKDROP: std::cell::RefCell<Option<Backdrop>> =
            const { std::cell::RefCell::new(None) };
        /// The page was shown and not closed since.
        static SHOWS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }
    let gone = || {
        PAGE.set(None);
        hide(hwnd);
    };
    let painter = SHOWN
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .board
        .clone()
        // (A page shown late, after it was closed, is not painted.)
        .filter(|_| page::board_open_now());
    let aside = page::board_aside();
    if let Some(painter) = painter.as_ref().filter(|_| aside) {
        repaint_aside(painter);
    } else {
        hide_aside();
    }
    // (Over the game there is nothing of one on another screen. Asked again:
    // that screen may be gone.)
    let painter = painter.filter(|_| page::game_stopped());
    if painter.is_none() {
        // (The game's pause menu is not shown as it goes.)
        if game_waited_for() && game_shown() && game_area().is_some() {
            COVERS.store(true, Ordering::Relaxed);
            PAGE.with_borrow_mut(|page| {
                if let Some(page) = page.as_mut().filter(|p| p.behind.is_some())
                    && let Some((left, top, ..)) = game_area()
                {
                    page.spot = (0, 0, 0, 0);
                    page.clear();
                    // (The game as it was: it goes on from about there.)
                    BACKDROP.with_borrow(|b| {
                        let seen = b.as_ref().map(|b| b.seen.as_slice());
                        let all = page.sheet.pixels();
                        if let Some(seen) = seen.filter(|s| s.len() == all.len()) {
                            all.copy_from_slice(seen);
                        }
                    });
                    // (The page is closed: the clicks are the game's.)
                    let_clicks_through(hwnd, true);
                    page.sheet.show(hwnd, left, top);
                }
            });
            return;
        }
        BACKDROP.set(None);
        SHOWS.set(false);
    }
    COVERS.store(false, Ordering::Relaxed);
    let (Some(painter), true, Some((left, top, w, h))) = (painter, game_shown(), game_area())
    else {
        return gone();
    };
    let Some(image) = painter(w, h) else {
        return gone();
    };
    // What is behind, before the page is over it for the first time.
    if !SHOWS.replace(true) && page::game_stopped() {
        BACKDROP.set(Backdrop::of_screen(left, top, w, h));
        PAGE.set(None);
        crate::pause::pictured();
    } else if !page::game_stopped() && BACKDROP.take().is_some() {
        PAGE.set(None);
    }
    // The whole game area, the page where the settings put it: a click maps
    // to the page as it would on the game's own window.
    PAGE.with_borrow_mut(|kept| {
        if (kept.as_ref()).is_none_or(|p| (p.sheet.w, p.sheet.h) != (w, h)) {
            *kept = BACKDROP.with_borrow(|b| Page::new(w, h, b.as_ref()));
        }
        let Some(page) = kept else {
            return hide(hwnd);
        };
        let spot = (
            page::board_left(w, image.width),
            page::board_top(h, image.height),
            image.width,
            image.height,
        );
        page.lay(
            image,
            spot,
            u32::from(page::board_alpha()),
            page::arranging(),
        );
        let_clicks_through(hwnd, false);
        page.sheet.show(hwnd, left, top);
    });
}

/// The page on another screen, in a window of its own there.
struct Beside {
    /// On a sheet as large as the room there is for the window's inside;
    /// the window shows the part of it the page is on.
    page: Page,
    /// Whether it had the keys, as last painted.
    held: bool,
    /// What it has where the page has nothing.
    ground: u32,
}

thread_local! {
    static BESIDE: std::cell::RefCell<Option<Beside>> = const { std::cell::RefCell::new(None) };
}

/// How much wider and higher the window `hwnd` is than what it shows inside.
fn frame_of(hwnd: HWND) -> (i32, i32) {
    let zero = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    let (mut whole, mut inside) = (zero, zero);
    // SAFETY: plain queries of a window of ours.
    unsafe {
        // (Minimized it has no inside: as it is made then.)
        if wm::IsIconic(hwnd) != 0 {
            wm::AdjustWindowRectEx(&mut whole, ASIDE_STYLE, 0, ASIDE_EX);
        } else {
            wm::GetWindowRect(hwnd, &mut whole);
            wm::GetClientRect(hwnd, &mut inside);
        }
    }
    (
        (whole.right - whole.left) - (inside.right - inside.left),
        (whole.bottom - whole.top) - (inside.bottom - inside.top),
    )
}

/// The page on the screen beside the game's: a window as any other, there as
/// long as the game is; in front of the others as it comes or takes the keys.
fn repaint_aside(painter: &Painter) {
    let hwnd = ASIDE_WINDOW.load(Ordering::Relaxed) as HWND;
    // (No game's window, or a minimized one: it stays as it is, soon there is
    // one again.)
    if game_area().is_none() {
        return;
    }
    let Some(room) = other_screen() else {
        page::other_screen_gone();
        return hide_aside();
    };
    if hwnd.is_null() {
        return hide_aside();
    }
    let full = page::aside_full();
    let turned = framed_for(hwnd, full);
    let (left, top, w, h) = if full { whole_screen(room) } else { room };
    let frame = frame_of(hwnd);
    let room = |whole: u32, frame: i32| whole.saturating_sub(frame.max(0) as u32).max(1);
    let (inside_w, inside_h) = (room(w, frame.0), room(h, frame.1));
    let Some(image) = painter(inside_w, inside_h) else {
        return hide_aside();
    };
    let held = page::game_held();
    BESIDE.with_borrow_mut(|kept| {
        let same = (kept.as_ref())
            .is_some_and(|b| (b.page.sheet.w, b.page.sheet.h) == (inside_w, inside_h));
        let first = kept.is_none();
        // (Its corners are not cut there: the window has edges of its own.)
        let ground = page::page_ground();
        if !same || kept.as_ref().is_some_and(|b| b.ground != ground) {
            let held = kept.as_ref().is_some_and(|b| b.held);
            *kept = Page::new(inside_w, inside_h, None).map(|mut page| {
                page.behind = Some(vec![ground; inside_w as usize * inside_h as usize]);
                page.clear();
                Beside { page, held, ground }
            });
        }
        let Some(beside) = kept else {
            return hide(hwnd);
        };
        let spot = (
            page::board_left(inside_w, image.width),
            page::board_top(inside_h, image.height),
            image.width,
            image.height,
        );
        let was = beside.page.spot;
        beside.page.lay(image, spot, 255, page::arranging());
        // SAFETY: a window of ours; plain queries and changes of it.
        let iconic = unsafe { wm::IsIconic(hwnd) } != 0;
        let (wide, high) = if full { (w, h) } else { (spot.2, spot.3) };
        let size = (wide as i32 + frame.0, high as i32 + frame.1);
        let new = first || turned;
        if new || !iconic && (was.2, was.3) != (spot.2, spot.3) {
            let mut at: RECT = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            if full {
                (at.left, at.top) = (left, top);
            } else if new {
                let size = (size.0.max(0) as u32, size.1.max(0) as u32);
                let (x, y) = page::aside_place(size, (w, h));
                (at.left, at.top) = (left + x as i32, top + y as i32);
            } else {
                // SAFETY: as above.
                unsafe { wm::GetWindowRect(hwnd, &mut at) };
                // (Sized by its lower left corner, its right edge stays.)
                if page::board_sized() {
                    at.left += spot.0 as i32 - was.0 as i32;
                }
            }
            let (x, y) = kept_in((at.left, at.top), size, (left, top, w, h));
            let how = wm::SWP_NOZORDER | wm::SWP_NOACTIVATE | wm::SWP_NOCOPYBITS;
            // SAFETY: as above.
            unsafe {
                wm::SetWindowPos(hwnd, std::ptr::null_mut(), x, y, size.0, size.1, how);
            }
        }
        if first {
            tracing::info!(left, top, w, h, "the page is on another screen");
        }
        let comes = first || held && !beside.held;
        beside.held = held;
        if comes {
            if iconic {
                // SAFETY: as above.
                unsafe { wm::ShowWindow(hwnd, wm::SW_SHOWNOACTIVATE) };
            }
            in_front_there(hwnd);
        }
        // SAFETY: a window of ours and its own DC, given back.
        unsafe {
            let dc = GetDC(hwnd);
            beside.page.sheet.onto(dc, beside.page.shown());
            ReleaseDC(hwnd, dc);
        }
    });
}

/// Gives the window the frame it has, or none where it has the whole screen;
/// whether that is another now.
fn framed_for(hwnd: HWND, full: bool) -> bool {
    let style = if full { ASIDE_FULL } else { ASIDE_STYLE };
    // SAFETY: plain queries and changes of a window of ours.
    unsafe {
        let now = wm::GetWindowLongPtrW(hwnd, wm::GWL_STYLE) as u32;
        if (now & wm::WS_CAPTION == wm::WS_CAPTION) != full {
            return false;
        }
        if wm::IsIconic(hwnd) != 0 {
            wm::ShowWindow(hwnd, wm::SW_SHOWNOACTIVATE);
        }
        let shows = wm::GetWindowLongPtrW(hwnd, wm::GWL_STYLE) as u32 & wm::WS_VISIBLE;
        wm::SetWindowLongPtrW(hwnd, wm::GWL_STYLE, (style | shows) as isize);
        let how = wm::SWP_NOMOVE
            | wm::SWP_NOSIZE
            | wm::SWP_NOZORDER
            | wm::SWP_NOACTIVATE
            | wm::SWP_FRAMECHANGED;
        wm::SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, how);
    }
    true
}

/// All of the screen whose room for windows is `room`: what is under the
/// taskbar too.
fn whole_screen(room: (i32, i32, u32, u32)) -> (i32, i32, u32, u32) {
    use windows_sys::Win32::Graphics::Gdi::{
        GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromPoint,
    };
    let middle = POINT {
        x: room.0 + room.2 as i32 / 2,
        y: room.1 + room.3 as i32 / 2,
    };
    // SAFETY: plain queries, with a structure of the size it says.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(
            MonitorFromPoint(middle, MONITOR_DEFAULTTONEAREST),
            &mut info,
        ) == 0
        {
            return room;
        }
        let r = info.rcMonitor;
        (
            r.left,
            r.top,
            (r.right - r.left).max(1) as u32,
            (r.bottom - r.top).max(1) as u32,
        )
    }
}

/// Where a window `size` large goes that was to be `at`: wholly on the screen,
/// or at its left and top where it is larger.
fn kept_in(
    at: (i32, i32),
    size: (i32, i32),
    (left, top, w, h): (i32, i32, u32, u32),
) -> (i32, i32) {
    let on = |at: i32, size: i32, from: i32, long: u32| at.min(from + long as i32 - size).max(from);
    (on(at.0, size.0, left, w), on(at.1, size.1, top, h))
}

fn hide_aside() {
    if BESIDE.take().is_some() {
        ASIDE_UP.store(false, Ordering::Relaxed);
        hide(ASIDE_WINDOW.load(Ordering::Relaxed) as HWND);
    }
}

/// How the page's window beside the game is made: one that can be moved,
/// minimized and shut, with its button in the taskbar; it never takes the
/// keyboard from the game by itself.
const ASIDE_STYLE: u32 =
    wm::WS_OVERLAPPED | wm::WS_CAPTION | wm::WS_SYSMENU | wm::WS_MINIMIZEBOX | wm::WS_MAXIMIZEBOX;
/// And with the whole screen for it: without a frame.
const ASIDE_FULL: u32 = wm::WS_POPUP | wm::WS_SYSMENU | wm::WS_MINIMIZEBOX;
const ASIDE_EX: u32 = wm::WS_EX_APPWINDOW | wm::WS_EX_NOACTIVATE;

fn window_beside() -> HWND {
    let wide = |text: &str| -> Vec<u16> { text.encode_utf16().chain([0]).collect() };
    let (class, title) = (wide("LocalAchievementsBeside"), wide("Local-Interactive"));
    real_pixels();
    // SAFETY: a class and a window of ours, with NUL-terminated names; the
    // attribute is a BOOL.
    unsafe {
        let instance =
            windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let class_info = wm::WNDCLASSW {
            lpfnWndProc: Some(aside_proc),
            hInstance: instance,
            lpszClassName: class.as_ptr(),
            hCursor: wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW),
            ..std::mem::zeroed()
        };
        wm::RegisterClassW(&class_info);
        let hwnd = wm::CreateWindowExW(
            ASIDE_EX,
            class.as_ptr(),
            title.as_ptr(),
            ASIDE_STYLE,
            0,
            0,
            200,
            200,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        );
        if hwnd.is_null() {
            return hwnd;
        }
        let dark: i32 = 1;
        windows_sys::Win32::Graphics::Dwm::DwmSetWindowAttribute(
            hwnd,
            windows_sys::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            (&raw const dark).cast(),
            4,
        );
        for (which, side) in [
            (wm::ICON_SMALL, wm::SM_CXSMICON),
            (wm::ICON_BIG, wm::SM_CXICON),
        ] {
            let icon = icon(wm::GetSystemMetrics(side).max(16) as u32);
            if !icon.is_null() {
                wm::SendMessageW(hwnd, wm::WM_SETICON, which as WPARAM, icon as LPARAM);
            }
        }
        hwnd
    }
}

/// The window's icon, `side` pixels each way; null: there is none.
fn icon(side: u32) -> wm::HICON {
    use windows_sys::Win32::Graphics::Gdi::{CreateBitmap, DeleteObject};
    let px = page::window_picture(side);
    if px.len() != (side * side) as usize {
        return std::ptr::null_mut();
    }
    let long = side as i32;
    // SAFETY: bitmaps of as many pixels as handed over, freed after the icon
    // has its own.
    unsafe {
        let colour = CreateBitmap(long, long, 1, 32, px.as_ptr().cast());
        let mask = CreateBitmap(long, long, 1, 1, std::ptr::null());
        let info = wm::ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: mask,
            hbmColor: colour,
        };
        let icon = wm::CreateIconIndirect(&info);
        DeleteObject(colour);
        DeleteObject(mask);
        icon
    }
}

/// Whether the mouse, pressed at `at` in the window beside the game, was on
/// the page's button for the whole screen (it did that then).
fn full_button(at: LPARAM) -> bool {
    let of = BESIDE.with_borrow(|b| {
        let page = &b.as_ref()?.page;
        Some((page.spot, page.shown(), (page.sheet.w, page.sheet.h)))
    });
    of.is_some_and(|(spot, shown, area)| {
        let x = f32::from(at as u16 as i16) + shown.0 as f32;
        let y = f32::from((at >> 16) as u16 as i16) + shown.1 as f32;
        page::aside_pressed((x, y), area, (spot.2, spot.3))
    })
}

/// Which part of the room the window beside the game shows, if `hwnd` is it.
fn part_beside(hwnd: HWND) -> Option<page::PagePart> {
    if hwnd as isize != ASIDE_WINDOW.load(Ordering::Relaxed) {
        return None;
    }
    BESIDE.with_borrow(|b| {
        let page = &b.as_ref()?.page;
        let shown = page.shown();
        Some(((shown.0, shown.1), (page.sheet.w, page.sheet.h)))
    })
}

unsafe extern "system" fn aside_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the page's window beside the game", || {
        aside_message(hwnd, message, wparam, lparam)
    })
}

fn aside_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        wm::WM_CLOSE => {
            page::aside_shut();
            hide_aside();
            0
        }
        // (Made the largest by its frame: the whole screen, as by F11.)
        wm::WM_SYSCOMMAND if wparam as u32 & 0xFFF0 == wm::SC_MAXIMIZE => {
            page::aside_full_switch();
            0
        }
        wm::WM_KEYDOWN if wparam == WPARAM::from(VK_F11) => {
            page::aside_full_switch();
            0
        }
        wm::WM_LBUTTONDOWN if full_button(lparam) => 0,
        wm::WM_ERASEBKGND => 1,
        wm::WM_PAINT => {
            // SAFETY: a window of ours, painted between the two calls.
            unsafe {
                let mut paint: PAINTSTRUCT = std::mem::zeroed();
                let dc = BeginPaint(hwnd, &mut paint);
                // (Painted while it is being made: it is, right after.)
                BESIDE.with(|b| {
                    if let Ok(b) = b.try_borrow()
                        && let Some(b) = b.as_ref()
                    {
                        b.page.sheet.onto(dc, b.page.shown());
                    }
                });
                EndPaint(hwnd, &paint);
            }
            0
        }
        wm::WM_EXITSIZEMOVE => {
            left_there(hwnd);
            0
        }
        // (What is not of its inside is Windows' own: its frame and buttons.)
        wm::WM_MOUSEMOVE..=wm::WM_MOUSELAST | wm::WM_MOUSEACTIVATE | wm::WM_SETCURSOR => {
            board_message(hwnd, message, wparam, lparam)
        }
        // SAFETY: the default handling of a window of ours.
        _ => unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The window beside the game was moved by its title: it is kept on the
/// screen chosen for it, and comes there the next time.
fn left_there(hwnd: HWND) {
    if page::aside_full() {
        return;
    }
    let Some(area) = other_screen() else {
        return;
    };
    let mut at = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: plain queries and changes of a window of ours.
    unsafe {
        if wm::IsIconic(hwnd) != 0 || wm::GetWindowRect(hwnd, &mut at) == 0 {
            return;
        }
        let size = (at.right - at.left, at.bottom - at.top);
        let (x, y) = kept_in((at.left, at.top), size, area);
        if (x, y) != (at.left, at.top) {
            let how = wm::SWP_NOZORDER | wm::SWP_NOACTIVATE | wm::SWP_NOSIZE;
            wm::SetWindowPos(hwnd, std::ptr::null_mut(), x, y, 0, 0, how);
        }
        let (left, top, w, h) = area;
        let from = ((x - left) as f32, (y - top) as f32);
        page::aside_moved(from, (size.0 as u32, size.1 as u32), (w, h));
    }
}

/// Shows `hwnd` over the other windows, without its staying over them: put
/// among those always over the others, and out again.
fn in_front_there(hwnd: HWND) {
    // (Not taken out again where it is to stay there: `keep_in_sight`.)
    let stays = ASIDE_UP.load(Ordering::Relaxed);
    let ways = [wm::HWND_TOPMOST, wm::HWND_NOTOPMOST];
    for after in ways.into_iter().take(if stays { 1 } else { 2 }) {
        // SAFETY: a window of ours.
        unsafe {
            wm::SetWindowPos(
                hwnd,
                after,
                0,
                0,
                0,
                0,
                wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE | wm::SWP_SHOWWINDOW,
            )
        };
    }
}

/// Now and then whether the screen the page is on is still there: unplugged
/// or turned off, the page would keep the keys and be seen nowhere.
fn see_the_other_screen() {
    const EVERY: std::time::Duration = std::time::Duration::from_secs(1);
    thread_local! {
        static LOOKED: std::cell::Cell<Option<std::time::Instant>> =
            const { std::cell::Cell::new(None) };
    }
    if LOOKED.get().is_some_and(|at| at.elapsed() < EVERY) {
        return;
    }
    LOOKED.set(Some(std::time::Instant::now()));
    if !page::board_aside() {
        // (It is there by itself, as soon as there is something to press.)
        if game_shown() && GREETED.load(Ordering::Relaxed) {
            page::aside_by_itself();
        }
        return;
    }
    // (A minimized game is on no screen: nothing is told by it.)
    if game_area().is_some() && other_screen().is_none() {
        tracing::info!("the page's screen is gone");
        page::other_screen_gone();
    }
}

/// Where the page's window beside the game is, on the screen.
fn beside_at() -> Option<(i32, i32, u32, u32)> {
    let hwnd = ASIDE_WINDOW.load(Ordering::Relaxed) as HWND;
    let mut at = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: a plain query of a window of ours.
    let there = !hwnd.is_null() && unsafe { wm::GetWindowRect(hwnd, &mut at) } != 0;
    let long = |from: i32, to: i32| (to - from).max(0) as u32;
    there.then(|| {
        (
            at.left,
            at.top,
            long(at.left, at.right),
            long(at.top, at.bottom),
        )
    })
}

/// The page on the other screen is kept over all others there.
static ASIDE_UP: AtomicBool = AtomicBool::new(false);

/// While the page on the other screen has the keys and the pad it is over all
/// others there, so that what one steers is seen; until another program is
/// gone to (that is over it then), and again as the pad is used (`pressed`).
/// One that only shows is a window as any other.
fn keep_in_sight(pressed: bool) {
    // Whether `other` is on the screen the page is on.
    let on_its_screen = |other: HWND| {
        use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONEAREST, MonitorFromWindow};
        let page = ASIDE_WINDOW.load(Ordering::Relaxed) as HWND;
        // SAFETY: plain queries of window handles.
        unsafe {
            MonitorFromWindow(other, MONITOR_DEFAULTTONEAREST)
                == MonitorFromWindow(page, MONITOR_DEFAULTTONEAREST)
        }
    };
    static FRONT: AtomicIsize = AtomicIsize::new(0);
    static HAD: AtomicBool = AtomicBool::new(false);
    if !page::board_aside() || BESIDE.with_borrow(Option::is_none) {
        HAD.store(false, Ordering::Relaxed);
        return;
    }
    let (held, ours) = (page::game_held(), in_front());
    // SAFETY: a plain query.
    let front = unsafe { wm::GetForegroundWindow() };
    let went = FRONT.swap(front as isize, Ordering::Relaxed) != front as isize;
    let up = ASIDE_UP.load(Ordering::Relaxed);
    // (With the whole screen it is over the taskbar as well, until another
    // program is in front on that screen.)
    let alone = page::aside_full() && (ours || front.is_null() || !on_its_screen(front));
    let to = held && (ours || pressed || up && !went) || alone;
    if HAD.swap(held, Ordering::Relaxed) != held || to != up {
        tracing::info!(held, ours, to, "the page on another screen");
    }
    if ASIDE_UP.swap(to, Ordering::Relaxed) == to {
        return;
    }
    let hwnd = ASIDE_WINDOW.load(Ordering::Relaxed) as HWND;
    let under = |after: HWND| {
        let how = wm::SWP_NOMOVE | wm::SWP_NOSIZE | wm::SWP_NOACTIVATE;
        // SAFETY: a window of ours, and one that may be gone.
        unsafe { wm::SetWindowPos(hwnd, after, 0, 0, 0, 0, how) };
    };
    if to {
        return under(wm::HWND_TOPMOST);
    }
    under(wm::HWND_NOTOPMOST);
    if !ours && !front.is_null() {
        under(front);
    }
}

/// The mouse is free while the page has the keys, where the game keeps it in
/// its window or on one spot (`mouse`); to a page on another screen it is
/// also put, with the keys used; and all as it was after.
fn free_the_mouse() {
    thread_local! {
        static KEPT_IN: std::cell::Cell<Option<RECT>> = const { std::cell::Cell::new(None) };
        static WAS_FREE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
        /// Where the mouse was before it was put on the page.
        static WAS_AT: std::cell::Cell<Option<POINT>> = const { std::cell::Cell::new(None) };
    }
    let has = page::game_held() || page::over_open();
    if has {
        crate::mouse::let_go();
    }
    let free = has && in_front();
    let was_free = WAS_FREE.replace(free);
    // SAFETY: plain queries and changes of where the mouse may go; the areas
    // are ours.
    unsafe {
        if free {
            let mut now: RECT = std::mem::zeroed();
            let all = (
                wm::GetSystemMetrics(wm::SM_CXVIRTUALSCREEN),
                wm::GetSystemMetrics(wm::SM_CYVIRTUALSCREEN),
            );
            if wm::GetClipCursor(&mut now) != 0
                && (now.right - now.left < all.0 || now.bottom - now.top < all.1)
            {
                KEPT_IN.set(Some(now));
                wm::ClipCursor(std::ptr::null());
            }
            let mut at = POINT { x: 0, y: 0 };
            if !was_free
                && page::board_aside()
                && LAST_INPUT.load(Ordering::Relaxed) == 1
                && let Some((left, top, w, h)) = beside_at()
                && wm::GetCursorPos(&mut at) != 0
                && !((left..left + w as i32).contains(&at.x)
                    && (top..top + h as i32).contains(&at.y))
            {
                let to = POINT {
                    x: left + (w / 2) as i32,
                    y: top + (h / 2) as i32,
                };
                // (Put there: no move of the mouse's.)
                CURSOR_AT.store(cursor_key(to), Ordering::Relaxed);
                wm::SetCursorPos(to.x, to.y);
                WAS_AT.set(Some(at));
            }
        } else if was_free {
            let (kept, at) = (KEPT_IN.take(), WAS_AT.take());
            let asked = crate::mouse::asked();
            if in_front() {
                if let Some(at) = at {
                    wm::SetCursorPos(at.x, at.y);
                }
                match asked.unwrap_or(kept) {
                    Some(area) => wm::ClipCursor(&area),
                    None => wm::ClipCursor(std::ptr::null()),
                };
            }
        } else if !has {
            // (Asked behind another program: old by the next time.)
            crate::mouse::asked();
        }
    }
}

// ------------------------------------------------------------ the keyboard

/// Keys held now, by virtual-key code (as the hook saw them).
static HELD: [AtomicBool; 256] = [const { AtomicBool::new(false) }; 256];

fn held(vk: u16) -> bool {
    HELD[usize::from(vk as u8)].load(Ordering::Relaxed)
}

/// Notes a key that went down or was let go, and says whether it was held.
/// Its going down counts only with the game in front; its being let go
/// always does: Alt+Tab's go elsewhere, and Tab would stay held for good
/// (and R1, the same action, do nothing).
fn note_key(vk: u8, down: bool, front: bool) -> bool {
    let key = &HELD[usize::from(vk)];
    if front || !down {
        key.swap(down, Ordering::Relaxed)
    } else {
        key.load(Ordering::Relaxed)
    }
}

/// Lets go of every key: the game is not in front, and what is let go there
/// may never be seen (the lock screen, an administrator's window).
fn let_go_of_keys() {
    for key in &HELD {
        key.store(false, Ordering::Relaxed);
    }
}

/// The modifiers held now (`page::MOD_*`).
pub(crate) fn held_mods() -> u8 {
    let either = |l: u8, r: u8| held(u16::from(l)) || held(u16::from(r));
    let mut mods = 0;
    if either(0xA2, 0xA3) {
        mods |= page::MOD_CTRL;
    }
    if either(0xA0, 0xA1) {
        mods |= page::MOD_SHIFT;
    }
    if either(0xA4, 0xA5) {
        mods |= page::MOD_ALT;
    }
    mods
}

/// The character a key types, as the game's keyboard layout has it.
fn typed(vk: u32, scan: u32) -> Option<u16> {
    let mut state = [0u8; 256];
    for (i, s) in state.iter_mut().enumerate() {
        if HELD[i].load(Ordering::Relaxed) {
            *s = 0x80;
        }
    }
    let altgr = held(VK_RMENU);
    for (on, vk) in [
        (held(0xA0) || held(0xA1) || held(VK_SHIFT), VK_SHIFT),
        (held(0xA2) || held(0xA3) || altgr, VK_CONTROL),
        (held(VK_LMENU) || altgr, VK_MENU),
    ] {
        if on {
            state[usize::from(vk as u8)] = 0x80;
        }
    }
    // SAFETY: a plain query of the toggle.
    if unsafe { GetKeyState(i32::from(VK_CAPITAL)) } & 1 != 0 {
        state[usize::from(VK_CAPITAL as u8)] = 0x01;
    }
    let mut out = [0u16; 4];
    // SAFETY: the foreground window's layout; buffers of their stated size;
    // flag 4 leaves the keyboard's dead-key state alone.
    let n = unsafe {
        let front = wm::GetForegroundWindow();
        let layout = GetKeyboardLayout(wm::GetWindowThreadProcessId(front, std::ptr::null_mut()));
        ToUnicodeEx(
            vk,
            scan,
            state.as_ptr(),
            out.as_mut_ptr(),
            out.len() as i32,
            4,
            layout,
        )
    };
    (n == 1).then_some(out[0])
}

/// Whether a Windows key is held (left or right).
fn windows_key_held() -> bool {
    held(0x5B) || held(0x5C)
}

/// Whether a key down is the keyboard played with, for the prompts: not
/// Alt (Alt+Tab), a Windows key or what is held with one (Win+G,
/// Win+Shift+S), nor a key of the browser, the sound or the media, which
/// a pad player may press as well.
fn plays_with_keys(vk: u8, alt_alone: bool, windows_held: bool) -> bool {
    !alt_alone && !windows_held && !matches!(vk, 0x12 | 0x5B | 0x5C | 0xA4 | 0xA5 | 0xA6..=0xB7)
}

/// Enter, Space or Escape went down with the game in front, since the card
/// at a side last looked (`pressed_now`): a short tap too.
static TAPPED: AtomicBool = AtomicBool::new(false);

/// Keys whose going down went on to the game: their being let go does too,
/// or they would stay held there (and in Windows) once the page is shut.
struct WentOn([AtomicBool; 256]);

static WENT_ON: WentOn = WentOn([const { AtomicBool::new(false) }; 256]);

impl WentOn {
    /// Whether a key's event is kept from the game, `ours` as the page has it.
    fn keeps(&self, vk: u8, down: bool, ours: bool) -> bool {
        let went_on = &self.0[usize::from(vk)];
        if down {
            // (Held on as the page opens, its repeats are the page's.)
            if !ours {
                went_on.store(true, Ordering::Relaxed);
            }
            ours
        } else {
            !went_on.swap(false, Ordering::Relaxed) && ours
        }
    }
}

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // (Nothing here waits on a lock: Windows drops a hook that is slow, and
    // the page holds its own while it reads files.)
    if code == wm::HC_ACTION as i32 && !crate::built_in() {
        // SAFETY: for HC_ACTION, `lparam` is the key's KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam as *const wm::KBDLLHOOKSTRUCT) };
        let down = matches!(wparam as u32, wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN);
        if WENT_ON.keeps(k.vkCode as u8, down, is_ours(k, down)) {
            return 1;
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { wm::CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

/// What the page does with a key that went `down` or was let go; whether it
/// is the page's, and not the game's.
fn is_ours(k: &wm::KBDLLHOOKSTRUCT, down: bool) -> bool {
    let vk = k.vkCode as u8;
    let front = in_front();
    let was = note_key(vk, down, front);
    // The two keys of a place pointed at on the game's own map: which of
    // them is held as ours, until it is let go.
    static OVER_KEY: AtomicU8 = AtomicU8::new(0);
    let over_key = vk != 0 && OVER_KEY.load(Ordering::Relaxed) == vk;
    if over_key && !(down && was) {
        OVER_KEY.store(0, Ordering::Relaxed);
    }
    if !front {
        return false;
    }
    let alt_alone = held(VK_LMENU) && !held(VK_RMENU);
    // A key played with in the game makes the prompts the keyboard's, as
    // a pad's button makes them the pad's (`tick`); not one a program
    // sent, nor Windows' own (`plays_with_keys`).
    if down
        && !was
        && k.flags & wm::LLKHF_INJECTED == 0
        && plays_with_keys(vk, alt_alone, windows_key_held())
    {
        LAST_INPUT.store(1, Ordering::Relaxed);
    }
    if down && !was && matches!(vk, 0x0D | 0x20 | 0x1B) {
        TAPPED.store(true, Ordering::Relaxed);
    }
    let filter = page::over_open();
    let open = page::game_held() || filter;
    // The gear waits for a key: every key is its (its own key too).
    let mods = held_mods();
    if open && page::capturing_key() {
        if down && !was {
            LAST_INPUT.store(1, Ordering::Relaxed);
            post_with(
                &BOARD_WINDOW,
                CAPTURED,
                WPARAM::from(vk) | WPARAM::from(mods) << 8,
            );
        }
        return true;
    }
    // With a Windows key held, the keys are Windows' own shortcuts
    // (Win+Shift+S for a screenshot, Win+G, ...): they all go on.
    if windows_key_held() {
        return false;
    }
    // The page's key, with just its modifiers held; let go, it is
    // swallowed if it went down as the page's.
    if page::page_key() == Some(vk) {
        static AS_PAGE_KEY: AtomicBool = AtomicBool::new(false);
        if down && (mods == page::page_key_mods() || was && AS_PAGE_KEY.load(Ordering::Relaxed)) {
            if !was {
                LAST_INPUT.store(1, Ordering::Relaxed);
                post(&BOARD_WINDOW, PAGE_KEY);
            }
            AS_PAGE_KEY.store(true, Ordering::Relaxed);
            return true;
        }
        if !down && AS_PAGE_KEY.swap(false, Ordering::Relaxed) {
            return true;
        }
    }
    if page::reveal_key_now() == Some(vk) && !(0x30..=0x5A).contains(&vk) {
        if down && !was {
            post(&BOARD_WINDOW, REVEAL_KEY);
        }
        return true;
    }
    if vk == VK_F11 && mods == 0 && page::game_held() && page::board_aside() {
        if down && !was {
            post(&BOARD_WINDOW, FULL_KEY);
        }
        return true;
    }
    if down && !was && !open && !alt_alone && page::over_key(vk, mods) {
        LAST_INPUT.store(1, Ordering::Relaxed);
        OVER_KEY.store(vk, Ordering::Relaxed);
        return true;
    }
    if over_key && (was || !down) {
        return true;
    }
    // While the page shows, every key is the page's (Alt+Tab and the
    // like are left alone).
    if open && !alt_alone && !matches!(vk, 0x5B | 0x5C) {
        if down {
            LAST_INPUT.store(1, Ordering::Relaxed);
            // Delete types nothing: it is sent as DEL (clears a
            // selected search).
            let ch = if vk == 0x2E {
                Some(0x7F)
            } else {
                typed(k.vkCode, k.scanCode)
            };
            if let Some(ch) = ch.filter(|_| !filter) {
                post_with(&BOARD_WINDOW, TYPED, ch as WPARAM);
            }
        }
        return true;
    }
    false
}

// ------------------------------------------------------------ the pad

type GetState = unsafe extern "system" fn(u32, *mut XINPUT_STATE) -> u32;

/// `XInputGetStateEx` (`xinput1_4.dll`'s ordinal 100, with the guide button),
/// or `XInputGetState`.
fn get_state() -> Option<GetState> {
    static FOUND: std::sync::OnceLock<Option<GetState>> = std::sync::OnceLock::new();
    *FOUND.get_or_init(|| {
        use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
        let name: Vec<u16> = "xinput1_4.dll\0".encode_utf16().collect();
        // SAFETY: a system DLL, and exports whose signature is XInputGetState's.
        unsafe {
            let module = LoadLibraryW(name.as_ptr());
            if module.is_null() {
                return None;
            }
            GetProcAddress(module, 100 as *const u8)
                .or_else(|| GetProcAddress(module, c"XInputGetState".as_ptr().cast()))
                .map(|f| std::mem::transmute::<_, GetState>(f))
        }
    })
}

const GUIDE: u16 = crate::ps::GUIDE;

/// The pad: of a PlayStation pad that is read (`ps`) and an XInput pad, the
/// one used last (with both there and neither used yet, the PlayStation
/// pad); and whether it is a PlayStation pad.
fn pad() -> Option<(XINPUT_GAMEPAD, bool)> {
    #[cfg(feature = "pilot")]
    if true {
        return Some((crate::pilot::pad(), false));
    }
    let ps = crate::ps::state();
    let xinput = xinput_pad();
    either_pad(ps, xinput, &PADS_USED)
}

/// What each of the two pads was doing as last seen (`used`), and which
/// was used last: what `either_pad` goes by.
struct PadsUsed {
    /// The PlayStation pad's and the XInput pad's, as `pad_use` has them.
    seen: [AtomicU32; 2],
    /// The XInput pad was used after the PlayStation pad.
    xinput: AtomicBool,
}

static PADS_USED: PadsUsed = PadsUsed {
    seen: [AtomicU32::new(0), AtomicU32::new(0)],
    xinput: AtomicBool::new(false),
};

/// What a pad is doing, in one number: its buttons, and whether a stick or
/// a trigger is past its dead zone. Zero: nothing.
fn pad_use(g: &XINPUT_GAMEPAD) -> u32 {
    let moved = [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY]
        .iter()
        .any(|&v| i32::from(v).abs() > 12_000)
        || g.bLeftTrigger > 64
        || g.bRightTrigger > 64;
    u32::from(g.wButtons) | u32::from(moved) << 16
}

/// Of the PlayStation pad and the XInput pad, those connected, the one used
/// last: one is used when what it does changes to something (a button
/// down, a stick pushed). An idle pad does not take the prompts from one
/// played with.
fn either_pad(
    ps: Option<XINPUT_GAMEPAD>,
    xinput: Option<XINPUT_GAMEPAD>,
    used: &PadsUsed,
) -> Option<(XINPUT_GAMEPAD, bool)> {
    for (i, pad) in [ps, xinput].iter().enumerate() {
        let now = pad.as_ref().map_or(0, pad_use);
        if used.seen[i].swap(now, Ordering::Relaxed) != now && now != 0 {
            used.xinput.store(i == 1, Ordering::Relaxed);
        }
    }
    match (ps, xinput) {
        (Some(ps), Some(_)) if !used.xinput.load(Ordering::Relaxed) => Some((ps, true)),
        (_, Some(x)) => Some((x, false)),
        (Some(ps), None) => Some((ps, true)),
        (None, None) => None,
    }
}

/// The XInput pad, if one is connected.
fn xinput_pad() -> Option<XINPUT_GAMEPAD> {
    let get = get_state()?;
    let read = |slot: u32| {
        // SAFETY: room for the state.
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        (unsafe { get(slot, &mut state) } == 0).then_some(state.Gamepad)
    };
    // The slot that had a pad is read each time; the empty ones (slow to ask)
    // once a second.
    let had = PAD_SLOT.load(Ordering::Relaxed);
    if had < 4
        && let Some(pad) = read(had)
    {
        return Some(pad);
    }
    let now = PAD_SINCE
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64;
    let last = PAD_ASKED.load(Ordering::Relaxed);
    if had < 4 || now.saturating_sub(last) >= 1000 || last == 0 {
        PAD_ASKED.store(now.max(1), Ordering::Relaxed);
        let found = (0..4).find_map(|slot| read(slot).map(|p| (slot, p)));
        PAD_SLOT.store(found.map_or(u32::MAX, |f| f.0), Ordering::Relaxed);
        return found.map(|f| f.1);
    }
    None
}

/// The XInput slot a pad was last read in (or none), and when the empty ones
/// were last asked, in ms from [`PAD_SINCE`].
static PAD_SLOT: std::sync::atomic::AtomicU32 = std::sync::atomic::AtomicU32::new(u32::MAX);
static PAD_ASKED: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
static PAD_SINCE: std::sync::OnceLock<std::time::Instant> = std::sync::OnceLock::new();

/// The pad's buttons seen down since the last tick (while the page shows).
static SEEN_BUTTONS: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

/// The welcome window had its turn (it is over the game, before the page is
/// on another screen by itself).
static GREETED: AtomicBool = AtomicBool::new(false);

/// Greets with the welcome window, once, at the game's title screen: the game
/// in front has drawn for a moment (or, where that cannot be told, has had a
/// window for longer).
fn greet() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    thread_local! {
        static SINCE: Cell<Option<Instant>> = const { Cell::new(None) };
        static DONE: Cell<bool> = const { Cell::new(false) };
    }
    if DONE.get() {
        return;
    }
    let draws = crate::pause::draws();
    let there = draws != Some(false) && game_in_front() && game_area().is_some();
    if !there || page::board_open_now() {
        return SINCE.set(None);
    }
    let since = SINCE.get().unwrap_or_else(Instant::now);
    SINCE.set(Some(since));
    let enough = Duration::from_millis(if draws.is_some() { 1500 } else { 25_000 });
    if since.elapsed() >= enough {
        DONE.set(true);
        let shown = page::greet();
        GREETED.store(true, Ordering::Relaxed);
        tracing::info!(shown, "the welcome window");
    }
}

/// A tick of the page's input: the pad, and the keys held.
fn tick() {
    static WAS_DOWN: AtomicBool = AtomicBool::new(false);
    static WAS_MOVED: AtomicBool = AtomicBool::new(false);
    static LAST_BUTTONS: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);
    if !in_front() {
        let_go_of_keys();
    }
    let mut state = pad();
    PAD_CONNECTED.store(
        state.map_or(0, |(_, ps)| if ps { 3 } else { 2 }),
        Ordering::Relaxed,
    );
    // Where the cursor is while the page is shut, and the filter and the
    // details over the game's map: the move Windows sends as they show under
    // it is no mouse's.
    if !page::board_open_now() && !page::over_open() {
        let mut at = POINT { x: 0, y: 0 };
        // SAFETY: a point of ours.
        if in_real_pixels(|| unsafe { wm::GetCursorPos(&mut at) }) != 0 {
            CURSOR_AT.store(cursor_key(at), Ordering::Relaxed);
        }
    }
    // A press between two ticks counts as held for this one (it shows as
    // let go at the next).
    let seen = SEEN_BUTTONS.swap(0, Ordering::Relaxed);
    if let Some((g, _)) = &mut state {
        g.wButtons |= seen;
    }
    let buttons = state.map_or(0, |(g, _)| g.wButtons);
    // All of it, the triggers held down too, for buttons held together.
    page::pad_buttons(state.map_or(0, |(g, _)| {
        u32::from(g.wButtons)
            | if g.bLeftTrigger > 128 {
                page::PAD_LT
            } else {
                0
            }
            | if g.bRightTrigger > 128 {
                page::PAD_RT
            } else {
                0
            }
    }));
    if buttons & GUIDE != 0 {
        page::pad_button_held();
    }
    // A stick or a trigger moved past its dead zone counts as the pad used,
    // as a button does (on going over, so a drifting stick does not take
    // the prompts back from the keyboard).
    let moved = state.is_some_and(|(g, _)| {
        [g.sThumbLX, g.sThumbLY, g.sThumbRX, g.sThumbRY]
            .iter()
            .any(|&v| i32::from(v).abs() > 12_000)
            || g.bLeftTrigger > 64
            || g.bRightTrigger > 64
    });
    let before = LAST_BUTTONS.swap(buttons, Ordering::Relaxed);
    if buttons & !before & XINPUT_GAMEPAD_A != 0 && in_front() {
        PAD_TAPPED.store(true, Ordering::Relaxed);
    }
    let pressed = buttons != before && buttons != 0;
    if pressed || (moved && !WAS_MOVED.swap(true, Ordering::Relaxed)) {
        let playstation = state.is_some_and(|(_, ps)| ps);
        LAST_INPUT.store(if playstation { 3 } else { 2 }, Ordering::Relaxed);
    }
    if !moved {
        WAS_MOVED.store(false, Ordering::Relaxed);
    }
    keep_in_sight(pressed || moved);
    // The pad goes to the game also while the front window is on another
    // screen: its button opens the page whenever the game shows (the keys
    // only with the game in front, as they go to the front window).
    let down = page::pad_button_down();
    if WAS_DOWN.swap(down, Ordering::Relaxed) != down && down && game_shown() {
        page::page_key_pressed();
    }
    // (With Alt held (Alt+Tab) the keys are not the page's.)
    let alt_alone = held(VK_LMENU) && !held(VK_RMENU);
    let on_key = |vk: u8| !alt_alone && held(u16::from(vk));
    // A place pointed at on the game's own map, not while the page is used.
    if !page::game_held() {
        page::over_tick(u32::from(buttons), &on_key, held_mods(), down);
    }
    page::aside_tick();
    let filter = page::over_open();
    if !page::board_open() && !filter {
        return;
    }
    // (Only shown on another screen: the map goes on, the pad is the game's.)
    if !page::game_held() && !filter {
        return page::map_moves((0.0, 0.0), (0.0, 0.0), (0.0, 0.0));
    }
    // The page is out of sight, another program in front of the game: the
    // pad may be that one's.
    if !filter && page::game_stopped() && !game_shown() {
        page::board_input(0);
        return page::map_moves((0.0, 0.0), (0.0, 0.0), (0.0, 0.0));
    }
    // The buttons and the keys, by what each does where the page is now.
    let triggers = [&LEFT_TRIGGER, &RIGHT_TRIGGER].map(|t| t.pulse());
    let on_pad = state.map_or(0, |(g, _)| {
        let mut on = u32::from(g.wButtons);
        for (pressed, bit) in triggers.iter().zip([page::PAD_LT, page::PAD_RT]) {
            if *pressed {
                on |= bit;
            }
        }
        on
    });
    let mut bits = page::actions_held(on_pad, &on_key, held_mods());
    let mut moves = Default::default();
    if let Some((g, _)) = state {
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        let trigger = |v: u8| f32::from(v) / 255.0;
        moves = (
            (stick(g.sThumbLX), stick(g.sThumbLY)),
            (stick(g.sThumbRX), stick(g.sThumbRY)),
            page::map_zoom(on_pad, (trigger(g.bLeftTrigger), trigger(g.bRightTrigger))),
        );
        // (The map has the sticks as they are, and the
        // editor of the places the left stick.)
        let on_map = !filter && (page::map_focused() || page::arranging());
        // (A large photo of several has the stick to the sides, also on
        // the map.)
        let turning = !filter && page::photo_turns();
        let side = page::photo_stick(stick(g.sThumbLX));
        let (left, right) = if turning {
            (side == page::NAV_LEFT, side == page::NAV_RIGHT)
        } else {
            let x = stick(g.sThumbLX);
            (!on_map && x < -0.5, !on_map && x > 0.5)
        };
        for (on, nav) in [
            (!on_map && stick(g.sThumbLY) > 0.5, page::NAV_UP),
            (!on_map && stick(g.sThumbLY) < -0.5, page::NAV_DOWN),
            (left, page::NAV_LEFT),
            (right, page::NAV_RIGHT),
        ] {
            if on {
                bits |= nav;
            }
        }
    }
    if filter {
        if page::over_input(bits) {
            // (The game's own button, for the place pointed at there.)
            crate::input::confirm();
        }
        return;
    }
    page::board_input(bits);
    let (left, right, triggers) = moves;
    if page::arranging() {
        page::arrange_stick(left);
    } else {
        page::map_moves(left, right, triggers);
    }
}

/// A trigger's presses, as the page takes them: one press each time it
/// goes down, also when it was let go only part of the way. A change must
/// last a moment, and presses come at most so often: a trigger that shakes
/// (DualSense's adaptive triggers) does not press again and again.
struct Trigger {
    state: Mutex<TriggerState>,
    /// Presses not yet given to the page.
    presses: std::sync::atomic::AtomicU32,
    /// The last tick gave one (so the next gives none: the page sees each
    /// press as down, then up).
    pulsed: AtomicBool,
}

#[derive(Clone, Copy)]
struct TriggerState {
    down: bool,
    /// The lowest (while up) or highest (while down) it went.
    extreme: u8,
    /// Since when it looks to have changed (down while up, up while down).
    changing_since: Option<u64>,
    /// When it last pressed, in ms.
    pressed_at: Option<u64>,
}

/// How long a press or a let-go must last, and the least time between two
/// presses, in ms.
const TRIGGER_PRESS_MS: u64 = 16;
const TRIGGER_RELEASE_MS: u64 = 40;
const TRIGGER_EVERY_MS: u64 = 120;

impl Trigger {
    const fn new() -> Trigger {
        Trigger {
            state: Mutex::new(TriggerState {
                down: false,
                extreme: 0,
                changing_since: None,
                pressed_at: None,
            }),
            presses: std::sync::atomic::AtomicU32::new(0),
            pulsed: AtomicBool::new(false),
        }
    }

    /// A reading (0 up, 255 down) at `now` ms, as often as the pad is read.
    fn sample(&self, value: u8, now: u64) {
        let mut state = self.state.lock().unwrap_or_else(PoisonError::into_inner);
        let st = &mut *state;
        if st.down {
            st.extreme = st.extreme.max(value);
            // Up past a fifth, or back a quarter of the way from where it got.
            let up = value < 48 || value.saturating_add(64) <= st.extreme;
            match (up, st.changing_since) {
                (false, _) => st.changing_since = None,
                (true, None) => st.changing_since = Some(now),
                (true, Some(since)) if now - since >= TRIGGER_RELEASE_MS => {
                    st.down = false;
                    st.extreme = value;
                    st.changing_since = None;
                }
                (true, Some(_)) => {}
            }
        } else {
            st.extreme = st.extreme.min(value);
            // Down past a third, and a quarter of the way past where it
            // rested.
            let down = value > 84 && value >= st.extreme.saturating_add(64);
            match (down, st.changing_since) {
                (false, _) => st.changing_since = None,
                (true, None) => st.changing_since = Some(now),
                (true, Some(since)) if now - since >= TRIGGER_PRESS_MS => {
                    st.down = true;
                    st.extreme = value;
                    st.changing_since = None;
                    if st.pressed_at.is_none_or(|at| now - at >= TRIGGER_EVERY_MS) {
                        st.pressed_at = Some(now);
                        self.presses.fetch_add(1, Ordering::Relaxed);
                    }
                }
                (true, Some(_)) => {}
            }
        }
    }

    /// Whether this tick shows a press.
    fn pulse(&self) -> bool {
        let was = self.pulsed.load(Ordering::Relaxed);
        let now = !was
            && self
                .presses
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_sub(1))
                .is_ok();
        self.pulsed.store(now, Ordering::Relaxed);
        now
    }
}

static LEFT_TRIGGER: Trigger = Trigger::new();
static RIGHT_TRIGGER: Trigger = Trigger::new();

// ------------------------------------------------------------ the windows

/// Runs what a window is sent: a fault in it is noted and the game goes on
/// (one that left the window's procedure would end it).
fn guarded(what: &str, f: impl FnOnce() -> LRESULT) -> LRESULT {
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or_else(|fault| {
        static NOTED: AtomicU32 = AtomicU32::new(0);
        if NOTED.fetch_add(1, Ordering::Relaxed) < 20 {
            let fault = fault
                .downcast_ref::<String>()
                .map(String::as_str)
                .or_else(|| fault.downcast_ref::<&str>().copied())
                .unwrap_or("?");
            tracing::error!(what, fault, "a fault of the mod's; the game goes on");
        }
        0
    })
}

unsafe extern "system" fn toast_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the notice", || {
        toast_message(hwnd, message, wparam, lparam)
    })
}

fn toast_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        REPAINT_TOAST => {
            repaint_toast(hwnd);
            0
        }
        wm::WM_MOUSEACTIVATE => wm::MA_NOACTIVATE as LRESULT,
        wm::WM_NCHITTEST => wm::HTTRANSPARENT as LRESULT,
        // SAFETY: the default handling of a window of ours.
        _ => unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// The game area the windows were last put on, and whether the game was in
/// front, to repaint when either changes.
static PLACED: Mutex<Option<((i32, i32, u32, u32), bool)>> = Mutex::new(None);

unsafe extern "system" fn board_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the page", || board_message(hwnd, message, wparam, lparam))
}

fn board_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        REPAINT_BOARD => {
            REPAINTS.store(false, Ordering::Release);
            repaint_board(hwnd);
            return 0;
        }
        PAGE_KEY => {
            page::page_key_pressed();
            if board_busy() {
                retime(hwnd, &BOARD_TICK, BOARD_TICK_MS);
            }
            return 0;
        }
        REVEAL_KEY => {
            page::reveal_key_pressed();
            return 0;
        }
        FULL_KEY => {
            page::aside_full_switch();
            return 0;
        }
        TYPED => {
            page::window_message(hwnd, wm::WM_CHAR, wparam, 0, None);
            return 0;
        }
        CAPTURED => {
            page::key_captured(wparam as u8, (wparam >> 8) as u8);
            return 0;
        }
        wm::WM_TIMER => {
            let changed = crate::pause::tick();
            if changed || uncovers(COVERS.load(Ordering::Relaxed), game_waited_for()) {
                repaint_board(hwnd);
            }
            // (Asked here too: the game may not ask for its pad.)
            crate::mark::pad();
            crate::leave::buttons();
            page::timers_tick();
            greet();
            tick();
            see_the_other_screen();
            stay_over();
            free_the_mouse();
            let now = (game_area().unwrap_or_default(), game_shown());
            let mut placed = PLACED.lock().unwrap_or_else(PoisonError::into_inner);
            if placed.is_none_or(|p| p != now) {
                *placed = Some(now);
                drop(placed);
                repaint_board(hwnd);
                post(&TOAST_WINDOW, REPAINT_TOAST);
            }
            // Quick while the page shows, seldom while it is shut; the
            // arrow's look quick as soon as a place is guided to.
            let ms = if board_busy() {
                BOARD_TICK_MS
            } else if page::board_open_now() {
                BOARD_ASIDE_MS
            } else {
                BOARD_IDLE_MS
            };
            retime(hwnd, &BOARD_TICK, ms);
            // (The snow last: what was pressed goes before it.)
            if page::snowing()
                .is_some_and(|every| SNOWED.get().is_none_or(|t| t.elapsed() >= every))
            {
                SNOWED.set(Some(std::time::Instant::now()));
                repaint_board(hwnd);
            }
            if page::guiding() && GUIDE_TICK.load(Ordering::Relaxed) != GUIDE_TICK_MS {
                post(&GUIDE_WINDOW, GUIDE_WAKE);
            }
            return 0;
        }
        wm::WM_MOUSEACTIVATE => return wm::MA_NOACTIVATE as LRESULT,
        _ => {}
    }
    // Our window takes the click and is never made active: the game is
    // brought in front instead, else the keyboard stays with the window that
    // had it (on another screen) and the page's keys are not ours.
    // Not by one that only shows on another screen: the mouse stays there.
    if page::game_held() && brings_game_forward(message, in_front()) {
        bring_game_forward();
    }
    // Windows sends moves when the window is redrawn under a still cursor
    // (and when the page opens under it): only a real move is the mouse's
    // (else the pad's choice would jump back to the card under the cursor,
    // and the prompts to the keyboard's). Where the cursor was is kept
    // while the page is shut too (`tick`).
    if message == wm::WM_MOUSEMOVE {
        let mut at = POINT {
            x: i32::from(lparam as u16 as i16),
            y: i32::from((lparam >> 16) as u16 as i16),
        };
        // SAFETY: a window of ours, and a point of ours.
        unsafe { ClientToScreen(hwnd, &mut at) };
        if CURSOR_AT.swap(cursor_key(at), Ordering::Relaxed) == cursor_key(at) {
            return 0;
        }
    }
    // The map dragged past the page's edge is still dragged.
    // SAFETY: a window of ours, on its own thread.
    unsafe {
        match message {
            wm::WM_LBUTTONDOWN if page::board_open() => {
                SetCapture(hwnd);
            }
            wm::WM_LBUTTONUP => {
                ReleaseCapture();
            }
            _ => {}
        }
    }
    let shown = !page::game_held();
    // (One that only shows has the keys and the pad by any click on it.)
    if goes_down(message) {
        page::clicked_on_aside();
    }
    if message != wm::WM_CHAR
        && let Some(r) = page::window_message(hwnd, message, wparam, lparam, part_beside(hwnd))
    {
        if matches!(message, wm::WM_MOUSEMOVE | wm::WM_LBUTTONDOWN) {
            LAST_INPUT.store(1, Ordering::Relaxed);
        }
        // (One that only showed has the keys by this click.)
        if shown && page::game_held() && brings_game_forward(message, in_front()) {
            bring_game_forward();
        }
        return r;
    }
    // SAFETY: the default handling of a window of ours.
    unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Whether `message` to the page's window is a click (any button going
/// down) that brings the game in front: one of the process's windows is
/// not in front (`front`) already.
fn brings_game_forward(message: u32, front: bool) -> bool {
    !front && goes_down(message)
}

/// Whether `message` is a button of the mouse going down.
fn goes_down(message: u32) -> bool {
    matches!(
        message,
        wm::WM_LBUTTONDOWN | wm::WM_RBUTTONDOWN | wm::WM_MBUTTONDOWN | wm::WM_XBUTTONDOWN
    )
}

/// Puts the game's window in front, with the keyboard: allowed, as the
/// click it follows came to this process.
fn bring_game_forward() {
    // (A test's does not take the keyboard from whoever uses the PC.)
    #[cfg(feature = "pilot")]
    if !crate::pilot::FRONT.load(Ordering::Acquire) {
        return;
    }
    let Some(game) = game_window() else {
        return;
    };
    // SAFETY: a plain call on the game's window (which may be gone).
    if unsafe { wm::SetForegroundWindow(game) } == 0 {
        tracing::debug!("the game could not be brought in front after a click on the page");
    }
}

/// Lets the clicks through `hwnd` to what is under it, or takes them.
fn let_clicks_through(hwnd: HWND, through: bool) {
    let flag = wm::WS_EX_TRANSPARENT as i32;
    // SAFETY: plain queries and changes of a window of ours.
    unsafe {
        let ex = wm::GetWindowLongW(hwnd, wm::GWL_EXSTYLE);
        let want = if through { ex | flag } else { ex & !flag };
        if want != ex {
            wm::SetWindowLongW(hwnd, wm::GWL_EXSTYLE, want);
        }
    }
}

fn window(class: &str, proc: wm::WNDPROC, click_through: bool) -> HWND {
    let name: Vec<u16> = class.encode_utf16().chain([0]).collect();
    // (In real pixels: the window, and all this thread does with it.)
    real_pixels();
    // SAFETY: a class and a window of ours, with NUL-terminated names.
    unsafe {
        let instance =
            windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
        let class_info = wm::WNDCLASSW {
            lpfnWndProc: proc,
            hInstance: instance,
            lpszClassName: name.as_ptr(),
            hCursor: wm::LoadCursorW(std::ptr::null_mut(), wm::IDC_ARROW),
            ..std::mem::zeroed()
        };
        wm::RegisterClassW(&class_info);
        let mut ex =
            wm::WS_EX_LAYERED | wm::WS_EX_TOPMOST | wm::WS_EX_TOOLWINDOW | wm::WS_EX_NOACTIVATE;
        if click_through {
            ex |= wm::WS_EX_TRANSPARENT;
        }
        wm::CreateWindowExW(
            ex,
            name.as_ptr(),
            name.as_ptr(),
            wm::WS_POPUP,
            0,
            0,
            1,
            1,
            std::ptr::null_mut(),
            std::ptr::null_mut(),
            instance,
            std::ptr::null(),
        )
    }
}

/// So long after it is read the game's map is on the screen as it was.
const MAP_BEHIND: std::time::Duration = std::time::Duration::from_millis(40);
/// How often it is looked whether the game's map is open.
const MAP_ASKED: std::time::Duration = std::time::Duration::from_millis(60);

/// So long after it is read the minimap is on the screen as it was.
const RADAR_BEHIND: std::time::Duration = std::time::Duration::from_millis(45);

/// The same window over the game's minimap, while that shows.
#[derive(Default)]
struct OverTheMinimap {
    watch: crate::game_map::RadarWatch,
    mini: page::MiniMap,
    sheet: Option<Sheet>,
    /// What it shows, as last painted.
    last: Option<((i32, i32, u32, u32), page::GameMap, page::Shown)>,
    /// How many places are on the window as it is on the screen.
    pins: usize,
    /// (For the log: how many were painted and how many of them shown, and
    /// how long that took.)
    took: (u32, u32, std::time::Duration),
}

/// Whether a picture of `now` places is to be shown over one of `was`: an
/// empty one only takes the last places off.
fn is_seen(now: usize, was: usize) -> bool {
    now > 0 || was > 0
}

impl OverTheMinimap {
    /// Puts our places on it as it shows now; false: it does not.
    fn put(&mut self, hwnd: HWND) -> bool {
        let area = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))
            .filter(|p| p.1 && page::on_the_minimap() && !page::game_stopped())
            .map(|p| p.0);
        let now = area.and_then(|(left, top, w, h)| {
            let shows = self.watch.shows()?;
            let (x, y, w, h) = page::minimap_place((w, h), shows);
            let map = self.watch.look(RADAR_BEHIND)?;
            let near = crate::here::here().is_none_or(|from| map.seen_from_near(&from));
            near.then_some(((left + x, top + y, w, h), map, shows))
        });
        let Some((at, map, shows)) = now else {
            self.hide(hwnd);
            return false;
        };
        if self.last != Some((at, map, shows)) {
            let (x, y, w, h) = at;
            if self.sheet.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
                self.mini = page::MiniMap::default();
                self.sheet = Sheet::new(w, h);
            }
            if let Some(s) = &mut self.sheet {
                let t = std::time::Instant::now();
                let pins = self.mini.draw(&map, shows, s.pixels(), (w, h));
                if is_seen(pins, self.pins) {
                    s.show(hwnd, x, y);
                    self.pins = pins;
                    self.took.1 += 1;
                }
                self.took.0 += 1;
                self.took.2 += t.elapsed();
            }
            self.last = Some((at, map, shows));
        }
        true
    }

    fn hide(&mut self, hwnd: HWND) {
        if let Some(mut s) = self.sheet.take() {
            s.hide(hwnd);
            tracing::debug!(
                painted = self.took.0,
                shown = self.took.1,
                each_ms = self.took.2.as_secs_f32() * 1000.0 / self.took.0.max(1) as f32,
                pins = self.pins,
                "the minimap is gone"
            );
            self.took = Default::default();
            self.pins = 0;
            self.watch.shut();
            self.last = None;
            behind_the_game_again();
        }
    }
}

/// The places at the compass move at every refresh, up to some 240 a second.
const COMPASS_EVERY: std::time::Duration = std::time::Duration::from_micros(3_500);

/// The window over the game's compass, and its thread: the places near the
/// player in a row over it, while it shows.
fn over_the_games_compass(hwnd: HWND) {
    /// Looked at anew so often though the player stands still: a place may be
    /// done, or others chosen.
    const ANEW: std::time::Duration = std::time::Duration::from_millis(250);
    let mut painted = std::time::Instant::now();
    let mut ways = crate::game_map::Ways::default();
    let mut row = page::Compass::default();
    let mut sheet: Option<Sheet> = None;
    let mut last = None;
    // How many places are on the window as it is on the screen.
    let mut signs = 0;
    loop {
        // SAFETY: this thread's own messages.
        unsafe {
            let mut msg: wm::MSG = std::mem::zeroed();
            while wm::PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                wm::DispatchMessageW(&msg);
            }
        }
        let area = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))
            .filter(|p| p.1 && page::at_the_compass() && !page::game_stopped())
            .map(|p| p.0)
            .filter(|_| crate::game_map::compass_shows());
        let now = area.and_then(|area| Some((area, ways.look(RADAR_BEHIND)?)));
        let Some((area, from)) = now else {
            if let Some(mut s) = sheet.take() {
                s.hide(hwnd);
                tracing::debug!(signs, "the compass is gone");
                (last, signs) = (None, 0);
                behind_the_game_again();
            }
            ways.shut();
            std::thread::sleep(MAP_ASKED);
            continue;
        };
        if last != Some((area, from)) || painted.elapsed() >= ANEW {
            painted = std::time::Instant::now();
            let (left, top, w, h) = area;
            let (x, y, wide, high) = page::compass_place((w, h));
            if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (wide, high)) {
                row = page::Compass::default();
                sheet = Sheet::new(wide, high);
            }
            if let Some(s) = &mut sheet {
                let now = row.draw(&from, (w, h), s.pixels(), (wide, high));
                if is_seen(now, signs) {
                    s.show(hwnd, left + x, top + y);
                    signs = now;
                }
            }
            last = Some((area, from));
        }
        // (As often as the screen shows another picture, as the game's own
        // move beside them; there is little to paint.)
        wait_refresh(COMPASS_EVERY);
    }
}

/// Which places the game is asked to draw itself (`icons`).
#[derive(Default)]
struct ByTheGame {
    signs: page::Signs,
    asks: crate::icons::Asks,
    looked: Option<std::time::Instant>,
    /// The destination, and whether it was done as it was chosen.
    chosen: Option<(usize, bool)>,
}

impl ByTheGame {
    /// How often those on the open map are found, as it is moved.
    const ON: std::time::Duration = std::time::Duration::from_millis(120);

    /// The game's map is open and shows this, or is shut: then there are
    /// none (see `icons`).
    fn look(&mut self, map: Option<&page::GameMap>) {
        let Some(map) = map else {
            self.asks.want(&[], 0, 0.0);
            self.chosen = None;
            return;
        };
        if self.looked.is_some_and(|t| t.elapsed() < Self::ON) {
            return;
        }
        let placed = *PLACED.lock().unwrap_or_else(PoisonError::into_inner);
        let Some((area, true)) = placed else {
            return;
        };
        if page::game_stopped() || !crate::icons::can() {
            return;
        }
        self.looked = Some(std::time::Instant::now());
        let Some(here) = crate::here::here() else {
            return;
        };
        let drawn = crate::icons::drawn_by_the_game();
        let mut signs = if drawn {
            self.signs.on(map, (area.2, area.3))
        } else {
            Vec::new()
        };
        // (The one that is the destination stays, wherever, till it is done.)
        let chosen =
            (crate::icons::chosen().filter(|_| drawn)).and_then(|p| Some((p, self.signs.of(p)?)));
        self.chosen = chosen.map(|(p, (sign, done))| {
            let was = self.chosen.filter(|c| c.0 == p).is_none_or(|c| c.1);
            if (!done || was) && signs.iter().all(|s| s.place != p) {
                signs.push(sign);
            }
            (p, done && was)
        });
        self.asks.want(&signs, area.3 as i32, here.z);
    }
}

/// The window over the game's own map, and its thread: our places on it
/// while the player has it open. Nothing is painted while it stands still,
/// and nothing is kept while it is shut.
fn over_the_games_map(hwnd: HWND) {
    let mut watch = crate::game_map::Watch::default();
    let mut over = page::OverMap::default();
    let mut sheet: Option<Sheet> = None;
    let mut last = None;
    let mut filtered = false;
    let mut minimap = OverTheMinimap::default();
    let mut icons = ByTheGame::default();
    let mut sizes = crate::game_map::Follow::NEW;
    // Since when the map stands, and how it shows since then.
    let mut stood: Option<(std::time::Instant, page::GameMap)> = None;
    // (For the log: how many were painted, and how long that and showing
    // them took.)
    let mut took = (
        0u32,
        std::time::Duration::ZERO,
        std::time::Duration::ZERO,
        0usize,
    );
    loop {
        // SAFETY: this thread's own messages.
        unsafe {
            let mut msg: wm::MSG = std::mem::zeroed();
            while wm::PeekMessageW(&mut msg, std::ptr::null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                wm::DispatchMessageW(&msg);
            }
        }
        sizes.look();
        let area = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))
            .filter(|p| p.1 && page::over_games_map() && !page::game_stopped())
            .map(|p| p.0)
            .filter(|_| crate::game_map::Watch::open());
        let now = area.and_then(|area| Some((area, watch.look(MAP_BEHIND)?)));
        icons.look(now.as_ref().map(|n| &n.1));
        let Some((area, map)) = now else {
            if let Some(mut s) = sheet.take() {
                s.hide(hwnd);
                page::over_map_shown(false);
                crate::drawn::shows(false);
                let each = |d: std::time::Duration| d.as_secs_f32() * 1000.0 / took.0.max(1) as f32;
                tracing::debug!(
                    painted = took.0,
                    paint_ms = each(took.1),
                    show_ms = each(took.2),
                    pins = took.3,
                    "the game's map is shut"
                );
                took = Default::default();
                over = page::OverMap::default();
                behind_the_game_again();
            }
            if area.is_none() {
                watch.shut();
            }
            last = None;
            if area.is_none() && minimap.put(hwnd) {
                wait_frame();
            } else {
                minimap.hide(hwnd);
                std::thread::sleep(MAP_ASKED);
            }
            continue;
        };
        minimap.hide(hwnd);
        let (left, top, w, h) = area;
        let filter = page::over_open();
        if filter != filtered {
            // (Its rows take the mouse; without it all goes through.)
            let_clicks_through(hwnd, !filter);
            filtered = filter;
        }
        let by_the_game = crate::icons::drawn_by_the_game();
        // (As it is before it is painted: the filter opens again as our places
        // show, and would be there for the pad and in no picture.)
        let of = Some((area, map, page::over_map_for(), by_the_game));
        if last != of || over.waits() {
            if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
                over = page::OverMap::default();
                sheet = Sheet::new(w, h);
            }
            if sheet.is_none() {
                // (Nothing to paint on: nothing is there to be steered.)
                page::over_map_shown(false);
                crate::drawn::shows(false);
            }
            if let Some(s) = &mut sheet {
                let t = std::time::Instant::now();
                took.3 = over.draw(&map, s.pixels(), (w, h), by_the_game);
                let painted = std::time::Instant::now();
                s.show(hwnd, left, top);
                page::over_map_shown(true);
                crate::drawn::shows(true);
                took.0 += 1;
                took.1 += painted - t;
                took.2 += painted.elapsed();
            }
            last = of;
        }
        if !map.by_cross() || filter {
            crate::drawn::let_go();
        }
        if stood.as_ref().is_none_or(|s| !map.stands_as(&s.1)) {
            stood = Some((std::time::Instant::now(), map));
        }
        if let Some((since, _)) = stood {
            // (It stands: the cross goes to a pin it was left near.)
            // (To the game's own icons it goes by itself.)
            let on = if !map.by_cross() || filter || by_the_game {
                crate::drawn::On::NotOurs
            } else if map.on_its_sign {
                crate::drawn::On::TheirSign
            } else {
                crate::drawn::On::Pins(over.close())
            };
            crate::drawn::stands(since, &on);
        }
        wait_frame();
    }
}

unsafe extern "system" fn over_map_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the filter over the game's map", || {
        over_map_message(hwnd, message, wparam, lparam)
    })
}

fn over_map_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        wm::WM_MOUSEACTIVATE => wm::MA_NOACTIVATE as LRESULT,
        wm::WM_MOUSEMOVE | wm::WM_LBUTTONDOWN => {
            // (Windows sends moves as the window shows and is painted, too:
            // they chose the row under a cursor that lay still, and made the
            // prompts the keyboard's in a pad player's hands.)
            let mut now = POINT {
                x: i32::from(lparam as u16 as i16),
                y: i32::from((lparam >> 16) as u16 as i16),
            };
            // SAFETY: a window of ours, and a point of ours.
            unsafe { ClientToScreen(hwnd, &mut now) };
            let same = CURSOR_AT.swap(cursor_key(now), Ordering::Relaxed) == cursor_key(now);
            if same && message == wm::WM_MOUSEMOVE {
                return 0;
            }
            LAST_INPUT.store(1, Ordering::Relaxed);
            let at = |by: u32| f32::from((lparam >> by) as u16 as i16);
            page::over_filter_pointer((at(0), at(16)), message == wm::WM_LBUTTONDOWN);
            0
        }
        wm::WM_MOUSEWHEEL => {
            page::over_filter_wheel(i32::from((wparam >> 16) as u16 as i16) / 120);
            0
        }
        // SAFETY: the default handling of a window of ours.
        _ => unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

/// Makes the windows and runs their thread: the keyboard hook, a tick
/// every 16 ms (50 ms while the page is shut), and the repaints the
/// achievements ask for.
pub fn run() {
    std::thread::spawn(|| {
        // The notice on a thread of its own, so that it moves smoothly
        // whatever the page and the pad are at.
        std::thread::spawn(|| {
            let toast = window("LocalAchievementsNotice", Some(toast_proc), true);
            if toast.is_null() {
                tracing::warn!("the notice's window could not be made; notices will not show");
                return;
            }
            TOAST_WINDOW.store(toast as isize, Ordering::Relaxed);
            ahead_of_the_game();
            // A notice asked for before there was a window.
            post(&TOAST_WINDOW, REPAINT_TOAST);
            // SAFETY: this thread's message loop.
            unsafe {
                let mut msg: wm::MSG = std::mem::zeroed();
                while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    wm::DispatchMessageW(&msg);
                }
            }
        });
        // The arrow to a place, on a thread of its own too: a look 30
        // times a second while there is a place, twice a second while not.
        std::thread::spawn(|| {
            let guide = window("LocalAchievementsGuide", Some(guide_proc), true);
            if guide.is_null() {
                tracing::warn!("the arrow's window could not be made; it will not show");
                return;
            }
            GUIDE_WINDOW.store(guide as isize, Ordering::Relaxed);
            // SAFETY: a timer on our window, run by this thread's message
            // loop below.
            unsafe {
                wm::SetTimer(guide, 1, GUIDE_TICK.load(Ordering::Relaxed), None);
                let mut msg: wm::MSG = std::mem::zeroed();
                while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    wm::DispatchMessageW(&msg);
                }
            }
        });
        // The card at a side (what the last session did, what is nearby):
        // a look ten times a second.
        std::thread::spawn(|| {
            let corner = window("LocalAchievementsCorner", Some(corner_proc), true);
            if corner.is_null() {
                tracing::warn!("the side card's window could not be made; it will not show");
                return;
            }
            CORNER_WINDOW.store(corner as isize, Ordering::Relaxed);
            // SAFETY: a timer on our window, run by this thread's message
            // loop below.
            unsafe {
                wm::SetTimer(corner, 1, CORNER_TICK.load(Ordering::Relaxed), None);
                let mut msg: wm::MSG = std::mem::zeroed();
                while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    wm::DispatchMessageW(&msg);
                }
            }
        });
        // Our places on the game's own map, on a thread of its own.
        std::thread::spawn(|| {
            let hwnd = window("LocalAchievementsGameMap", Some(over_map_proc), true);
            if hwnd.is_null() {
                tracing::warn!("the window over the game's map could not be made");
                return;
            }
            MAP_WINDOW.store(hwnd as isize, Ordering::Relaxed);
            // (A fault of ours: it begins anew, a few times.)
            for _ in 0..3 {
                guarded("the places over the game's map", || {
                    over_the_games_map(hwnd);
                    0
                });
                page::over_map_shown(false);
                crate::drawn::shows(false);
                hide(hwnd);
                std::thread::sleep(MAP_ASKED);
            }
        });
        // The places at the game's compass, on one of its own as well.
        std::thread::spawn(|| {
            let hwnd = window("LocalAchievementsCompass", Some(wm::DefWindowProcW), true);
            if hwnd.is_null() {
                tracing::warn!("the compass's window could not be made; no places will show on it");
                return;
            }
            COMPASS_WINDOW.store(hwnd as isize, Ordering::Relaxed);
            for _ in 0..3 {
                guarded("the places at the game's compass", || {
                    over_the_games_compass(hwnd);
                    0
                });
                hide(hwnd);
                std::thread::sleep(MAP_ASKED);
            }
        });
        let board = window("LocalAchievementsPage", Some(board_proc), false);
        if board.is_null() {
            tracing::warn!("the page's window could not be made; it will not show");
            return;
        }
        BOARD_WINDOW.store(board as isize, Ordering::Relaxed);
        let aside = window_beside();
        ASIDE_WINDOW.store(aside as isize, Ordering::Relaxed);
        // The keyboard hook on a thread of its own that does nothing else,
        // so that it always answers in time.
        std::thread::spawn(|| {
            // (Windows takes away a hook that is late.)
            ahead_of_the_game();
            // (The settings read before the first key: the hook then only
            // looks at what is read already.)
            let _ = (page::page_key(), crate::built_in());
            // SAFETY: a hook procedure of this module, run by this thread's
            // message loop below.
            unsafe {
                let module =
                    windows_sys::Win32::System::LibraryLoader::GetModuleHandleW(std::ptr::null());
                if wm::SetWindowsHookExW(wm::WH_KEYBOARD_LL, Some(keyboard), module, 0).is_null() {
                    tracing::warn!(
                        "the keyboard hook could not be set; the page's key will not work"
                    );
                    return;
                }
                let mut msg: wm::MSG = std::mem::zeroed();
                while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    wm::DispatchMessageW(&msg);
                }
            }
        });
        // The pad, read often while the page shows: a quick press lands
        // between two ticks (or while the page is painted) and would be
        // lost.
        std::thread::spawn(|| {
            let since = std::time::Instant::now();
            loop {
                let ours = page::game_held() || page::over_open() || page::over_place();
                if ours && let Some((g, _)) = pad() {
                    SEEN_BUTTONS.fetch_or(g.wButtons, Ordering::Relaxed);
                    let now = since.elapsed().as_millis() as u64;
                    LEFT_TRIGGER.sample(g.bLeftTrigger, now);
                    RIGHT_TRIGGER.sample(g.bRightTrigger, now);
                }
                // (Seldom while the page is shut.)
                let ms = if ours { 4 } else { 50 };
                std::thread::sleep(std::time::Duration::from_millis(ms));
            }
        });
        // SAFETY: a timer on our window, run by this thread's message loop
        // below.
        unsafe {
            wm::SetTimer(board, 1, BOARD_TICK.load(Ordering::Relaxed), None);
            let mut msg: wm::MSG = std::mem::zeroed();
            while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                wm::TranslateMessage(&msg);
                wm::DispatchMessageW(&msg);
            }
        }
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A key held as the page opens is let go in the game too, whatever
    /// opened; one of the page's own is not heard of there.
    #[test]
    fn a_key_held_as_the_page_opens_is_let_go_in_the_game() {
        let w = WentOn([const { AtomicBool::new(false) }; 256]);
        // W goes down in the game, repeats and is let go with the page open.
        assert!(!w.keeps(0x57, true, false));
        assert!(w.keeps(0x57, true, true));
        assert!(!w.keeps(0x57, false, true));
        // Pressed on the page it is all the page's.
        assert!(w.keeps(0x57, true, true));
        assert!(w.keeps(0x57, false, true));
        // Let go once the page is shut: the game may hear of that.
        assert!(w.keeps(0x57, true, true));
        assert!(!w.keeps(0x57, false, false));
    }

    /// Only what shows and is out of the windows over all others is put back.
    #[test]
    fn what_fell_behind_the_game_is_told() {
        assert!(fell_behind(true, wm::WS_EX_LAYERED));
        assert!(!fell_behind(true, wm::WS_EX_LAYERED | wm::WS_EX_TOPMOST));
        assert!(!fell_behind(false, 0));
    }

    /// As VODKA 0.9.1 has them (23 December 2026): the game's own, and the
    /// black behind it.
    #[test]
    fn the_black_beside_the_picture_is_not_the_game() {
        assert!(may_be_the_games(0) && may_be_the_games(wm::WS_EX_TOPMOST));
        assert!(!may_be_the_games(0x0800_0080));
    }

    #[test]
    fn an_empty_minimap_is_shown_only_to_clear_it() {
        assert!(!is_seen(0, 0));
        assert!(is_seen(0, 3) && is_seen(3, 0) && is_seen(3, 3));
    }

    /// The game's picture is left over a shut page only while the game is
    /// waited for, whether or not a change was told.
    #[test]
    fn a_picture_does_not_stay_over_the_game() {
        assert!(uncovers(true, false));
        assert!(!uncovers(true, true));
        assert!(!uncovers(false, false));
        assert!(!uncovers(false, true));
    }

    /// With nothing used yet, a connected pad's prompts show (a PlayStation
    /// pad's its own); once something is used, that.
    #[test]
    fn a_connected_pad_gives_the_first_prompts() {
        assert_eq!(last_input_code(0, 0), 0);
        assert_eq!(last_input_code(0, 2), 2);
        assert_eq!(last_input_code(0, 3), 3);
        assert_eq!(last_input_code(1, 3), 1);
        assert_eq!(last_input_code(2, 0), 2);
        // Places on the screen, negative ones too, are told apart.
        let key = |x, y| cursor_key(POINT { x, y });
        assert_ne!(key(-1, 5), key(5, -1));
        assert_ne!(key(0, -1), key(-1, 0));
        assert_eq!(key(-1920, 1080), key(-1920, 1080));
    }

    /// A click on the page, of any button, brings the game in front when
    /// another program has the keyboard; nothing else does, and nothing
    /// does while the game is in front already.
    #[test]
    fn a_click_on_the_page_brings_the_game_forward() {
        for down in [
            wm::WM_LBUTTONDOWN,
            wm::WM_RBUTTONDOWN,
            wm::WM_MBUTTONDOWN,
            wm::WM_XBUTTONDOWN,
        ] {
            assert!(brings_game_forward(down, false));
            assert!(!brings_game_forward(down, true));
        }
        for other in [
            wm::WM_MOUSEMOVE,
            wm::WM_LBUTTONUP,
            wm::WM_RBUTTONUP,
            wm::WM_MOUSEWHEEL,
            wm::WM_KEYDOWN,
            wm::WM_TIMER,
        ] {
            assert!(!brings_game_forward(other, false));
        }
    }

    /// The screenshot tools are known by their program's name, wherever it
    /// is and however it is written.
    #[test]
    fn screenshot_tools_are_known() {
        assert!(is_shot_tool(
            r"C:\Windows\SystemApps\MicrosoftWindows.Client.Core_cw5n1h2txyewy\ScreenClippingHost.exe"
        ));
        assert!(is_shot_tool(
            r"C:\Program Files\WindowsApps\X\SnippingTool\SnippingTool.exe"
        ));
        assert!(is_shot_tool("ShareX.exe"));
        assert!(!is_shot_tool(r"C:\Windows\explorer.exe"));
        assert!(!is_shot_tool(r"C:\Games\vodka.exe"));
    }

    /// The keys held are one for the whole program: one test at a time.
    static KEYS: Mutex<()> = Mutex::new(());

    /// Win+Shift+S over the page: with a Windows key held the keys are
    /// Windows' (the hook passes them on), and not once it is let go.
    #[test]
    fn a_windows_key_held_is_seen() {
        let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
        let_go_of_keys();
        assert!(!windows_key_held());
        note_key(0x5B, true, true);
        assert!(windows_key_held());
        note_key(0xA0, true, true);
        note_key(b'S', true, true);
        assert!(windows_key_held());
        note_key(b'S', false, true);
        note_key(0xA0, false, true);
        note_key(0x5B, false, true);
        assert!(!windows_key_held());
        note_key(0x5C, true, true);
        assert!(windows_key_held());
        note_key(0x5C, false, true);
        assert!(!windows_key_held());
    }

    /// A pad player's Win+G, Win+Shift+S or the volume keys leave the pad's
    /// prompts; a key played with is the keyboard's.
    #[test]
    fn windows_and_media_keys_are_no_keyboard_play() {
        assert!(plays_with_keys(b'W', false, false));
        assert!(plays_with_keys(0x0D, false, false));
        assert!(!plays_with_keys(b'G', false, true));
        assert!(!plays_with_keys(0xA0, false, true));
        assert!(!plays_with_keys(b'S', false, true));
        assert!(!plays_with_keys(0x5B, false, false));
        assert!(!plays_with_keys(b'W', true, false));
        for vk in [0xA6, 0xAD, 0xAE, 0xAF, 0xB0, 0xB3, 0xB7] {
            assert!(!plays_with_keys(vk, false, false), "{vk:#x}");
        }
    }

    /// An idle PlayStation pad does not take the prompts from an XInput pad
    /// played with, nor the other way round; with neither used yet, the
    /// PlayStation pad's.
    #[test]
    fn the_pad_used_last_is_the_one() {
        let used = PadsUsed {
            seen: [AtomicU32::new(0), AtomicU32::new(0)],
            xinput: AtomicBool::new(false),
        };
        // SAFETY: plain numbers.
        let idle: XINPUT_GAMEPAD = unsafe { std::mem::zeroed() };
        let with = |buttons: u16, lx: i16| XINPUT_GAMEPAD {
            wButtons: buttons,
            sThumbLX: lx,
            ..idle
        };
        let is_ps = |ps, x| either_pad(ps, x, &used).map(|p| p.1);
        assert_eq!(is_ps(None, None), None);
        assert_eq!(is_ps(Some(idle), None), Some(true));
        assert_eq!(is_ps(None, Some(idle)), Some(false));
        assert_eq!(is_ps(Some(idle), Some(idle)), Some(true));
        // The XInput pad's A, held: the XInput pad's, also while it is held
        // and after it is let go.
        assert_eq!(
            is_ps(Some(idle), Some(with(XINPUT_GAMEPAD_A, 0))),
            Some(false)
        );
        assert_eq!(
            is_ps(Some(idle), Some(with(XINPUT_GAMEPAD_A, 0))),
            Some(false)
        );
        assert_eq!(is_ps(Some(idle), Some(idle)), Some(false));
        // A stick a little off its middle is nothing; pushed it is the pad.
        assert_eq!(is_ps(Some(with(0, 3000)), Some(idle)), Some(false));
        assert_eq!(is_ps(Some(with(0, 20_000)), Some(idle)), Some(true));
        let pad = either_pad(Some(with(0, 20_000)), Some(idle), &used).unwrap();
        assert_eq!(pad.0.sThumbLX, 20_000);
        // The one used gone: the other.
        assert_eq!(is_ps(None, Some(idle)), Some(false));
    }

    /// Alt+Tab out of the game: neither key stays held (a Tab that did
    /// took R1's place, and R1 did nothing).
    #[test]
    fn the_arrow_stays_on_top_and_under_a_notice() {
        // Never down at the subtitles: at the top, or just under a notice.
        // (Under the game's compass, by itself.)
        let top = page::guide_top_inset(1080);
        assert_eq!(top, 108);
        assert_eq!(guide_top(top, 14, 0, 80, 1080), 108);
        assert_eq!(guide_top(top, 14, 160, 80, 1080), 174);
        // A notice reaching too far down leaves it at the top.
        assert_eq!(guide_top(top, 14, 500, 80, 1080), 108);
        // One above the compass's bottom leaves it under the compass.
        assert_eq!(guide_top(top, 14, 40, 80, 1080), 108);
    }

    #[test]
    fn alt_tab_leaves_no_key_held() {
        let _keys = KEYS.lock().unwrap_or_else(PoisonError::into_inner);
        const TAB: u8 = 0x09;
        assert!(!note_key(VK_LMENU as u8, true, true));
        assert!(!note_key(TAB, true, true));
        assert!(held(0x09) && held(VK_LMENU));
        // Let go over another window.
        assert!(note_key(TAB, false, false));
        assert!(note_key(VK_LMENU as u8, false, false));
        assert!(!held(0x09) && !held(VK_LMENU));
        // Pressed there, it is not the game's.
        assert!(!note_key(TAB, true, false));
        assert!(!held(0x09));
        // Let go where it is not seen at all.
        note_key(TAB, true, true);
        let_go_of_keys();
        assert!(!held(0x09));
    }

    #[test]
    fn what_is_behind_is_blurred_and_darker() {
        // Half white, half black.
        let (w, h) = (40, 20);
        let half = |i: usize| if i % w < w / 2 { [255; 3] } else { [0; 3] };
        let small = Backdrop::blurred(w, h, (0..w * h).map(half).collect());
        let (light, dark) = (small.pixels[0][0], small.pixels[w - 1][0]);
        assert!((130..=138).contains(&light) && dark == 0);
        let middle = small.pixels[w / 2][0];
        assert!((30..110).contains(&middle), "{middle}");
        let large = small.grown(320, 160);
        assert_eq!(large.len(), 320 * 160);
        assert!(large.iter().all(|px| px >> 24 == 255));
        assert_eq!(large[0] & 0xFF, u32::from(light));
        // It goes over from the one to the other little by little.
        let row: Vec<u32> = large[..320].iter().map(|px| px & 0xFF).collect();
        assert!(row.windows(2).all(|p| p[0] >= p[1] && p[0] - p[1] < 8));
        // The page on it.
        assert_eq!(laid_on(0xFF11_2233, 0xFF44_5566), 0xFF11_2233);
        assert_eq!(laid_on(0, 0xFF44_5566), 0xFF44_5566);
        assert_eq!(laid_on(0, 0), 0);
        assert_eq!(laid_on(0x8040_4040, 0xFF80_8080), 0xFF7F_7F7F);
    }

    /// How long the first showing takes at 2560x1440.
    #[test]
    #[ignore = "measures"]
    fn how_long_the_blur_takes() {
        let since = std::time::Instant::now();
        let small = Backdrop::of_screen(0, 0, 2560, 1440);
        println!("from the screen: {:?}", since.elapsed());
        let small = small.unwrap_or_else(|| Backdrop::blurred(320, 180, vec![[90; 3]; 320 * 180]));
        let since = std::time::Instant::now();
        let mut page = Page::new(2560, 1440, Some(&small)).unwrap();
        println!("grown: {:?}", since.elapsed());
        let image = Image {
            width: 2300,
            height: 1300,
            pixels: vec![[40, 40, 44]; 2300 * 1300],
            mask: None,
            alpha: None,
        };
        let since = std::time::Instant::now();
        page.lay(image, (130, 70, 2300, 1300), 230, false);
        println!("the page on it: {:?}", since.elapsed());
    }

    /// What changed laid alone over the last picture comes out as the new
    /// one laid whole: the notice's light moved, a part of the page changed
    /// (on the game, dimmed, on what is behind it; see-through or not).
    #[test]
    fn what_changed_alone_is_laid_as_the_whole_would_be() {
        let (w, h) = (60u32, 20u32);
        let image = |light: u32| Image {
            width: w,
            height: h,
            pixels: (0..w * h)
                .map(|i| {
                    let v = if i % 37 == light {
                        250
                    } else {
                        (i % 251) as u8
                    };
                    [v, v / 2, 255 - v]
                })
                .collect(),
            mask: Some((0..w * h).map(|i| i % 13 != light % 13).collect()),
            alpha: None,
        };
        let (sw, sh) = (80u32, 24u32);
        for alpha in [255, 210] {
            for at in [(7, 2), (-5, 0), (30, 10)] {
                let mut whole = vec![0u32; (sw * sh) as usize];
                lay(&mut whole, sw, &image(9), at, alpha);
                let mut again = vec![0u32; (sw * sh) as usize];
                lay(&mut again, sw, &image(3), at, alpha);
                lay_again(&mut again, sw, &image(9), at, alpha, &image(3));
                assert!(whole == again, "{alpha} {at:?}");
            }
        }
        let behind = Backdrop::blurred(20, 10, (0..200).map(|i| [i as u8, 90, 30]).collect());
        for (backdrop, dim, alpha) in [
            (None, false, 255),
            (None, true, 230),
            (Some(&behind), false, 230),
        ] {
            let spot = (5, 6, w, h);
            let mut whole = Page::new(100, 40, backdrop).unwrap();
            whole.lay(image(9), spot, alpha, dim);
            let mut kept = Page::new(100, 40, backdrop).unwrap();
            kept.lay(image(3), spot, alpha, dim);
            kept.lay(image(9), spot, alpha, dim);
            assert!(whole.sheet.pixels() == kept.sheet.pixels(), "{dim} {alpha}");
            // Laid the same again, nothing changes.
            kept.lay(image(9), spot, alpha, dim);
            assert!(whole.sheet.pixels() == kept.sheet.pixels());
        }
    }

    /// Partly see-through pixels (the editor's faded ones) show the game
    /// dimmed through them; their alpha changed alone is laid as the whole
    /// would be.
    #[test]
    fn faded_pixels_show_the_dimmed_game_through() {
        let (w, h) = (16u32, 4u32);
        let image = |a: u8| Image {
            width: w,
            height: h,
            pixels: vec![[0xff; 3]; (w * h) as usize],
            mask: Some((0..w * h).map(|i| i % 5 != 0).collect()),
            alpha: Some(
                (0..w * h)
                    .map(|i| if i % 3 == 0 { a } else { 255 })
                    .collect(),
            ),
        };
        let mut page = Page::new(20, 6, None).unwrap();
        page.lay(image(128), (0, 0, w, h), 255, true);
        let px = page.sheet.pixels();
        // Clear: the game dimmed; whole: white; half: white over the dim.
        assert_eq!(px[0], DIM);
        assert_eq!(px[1], 0xFFFF_FFFF);
        assert_eq!(px[3], 0xCD80_8080);
        let mut kept = Page::new(20, 6, None).unwrap();
        kept.lay(image(40), (0, 0, w, h), 255, true);
        kept.lay(image(128), (0, 0, w, h), 255, true);
        assert!(page.sheet.pixels() == kept.sheet.pixels());
    }

    #[test]
    fn the_notice_slides_wholly_out() {
        let (image, game) = ((620, 130), (2560, 1440));
        let spots = [
            None,
            Some((0, 0)),
            Some((1000, 1000)),
            Some((400, 300)),
            Some((700, 0)),
        ];
        for (anchor, spot) in (0..6).flat_map(|a| spots.map(|s| (a, s))) {
            let at = |slide| toast_place(anchor, spot, slide, image, game).unwrap();
            let seen = |p: &Place| {
                let part = |at: i64, size: u32, room: u32| {
                    ((at + i64::from(size)).min(i64::from(room)) - at.max(0)).max(0)
                };
                part(p.at.0, image.0, p.window.2) * part(p.at.1, image.1, p.window.3)
            };
            let (shown, half, gone) = (at(0), at(page::SLIDE_GONE / 2), at(page::SLIDE_GONE));
            assert_eq!(seen(&shown), 620 * 130, "anchor {anchor}");
            // (The edge it comes from may be further away than its own size.)
            assert!(half.at != shown.at, "anchor {anchor}, {spot:?}");
            assert_eq!(seen(&gone), 0, "anchor {anchor}");
            // The window stays put: only the notice in it moves.
            assert_eq!(shown.window, gone.window);
            let (x, y, w, h) = shown.window;
            assert!(x + w <= game.0 && y + h <= game.1);
        }
        assert!(toast_place(0, None, 0, (2550, 130), game).is_none());
        // At the player's spot, kept on the screen.
        let at = |spot| {
            let p = toast_place(0, Some(spot), 0, image, game).unwrap();
            (p.window.0 as i64 + p.at.0, p.window.1 as i64 + p.at.1)
        };
        assert_eq!(at((1000, 1000)), (2560 - 620, 1440 - 130));
        assert_eq!(at((0, 500)), (0, 720));
        assert_eq!(at((500, 0)), (1280, 0));
    }

    /// The frames a notice gets, with every core busy as under the game
    /// (an all but see-through one at the corner of the screen).
    #[test]
    #[ignore = "shows a window and loads every core"]
    fn frames_under_load() {
        use std::time::{Duration, Instant};
        static DONE: AtomicBool = AtomicBool::new(false);
        let cores = std::thread::available_parallelism().map_or(8, |n| n.get());
        for _ in 0..cores * 2 {
            std::thread::spawn(|| {
                while !DONE.load(Ordering::Relaxed) {
                    std::hint::spin_loop();
                }
            });
        }
        let (w, h) = (820, 175);
        let image = Image {
            width: w,
            height: h,
            pixels: vec![[40, 40, 44]; (w * h) as usize],
            mask: None,
            alpha: None,
        };
        let toast = window("LocalAchievementsNoticeTest", Some(toast_proc), true);
        let report = |name: &str, frame: &mut dyn FnMut()| {
            let (start, mut last) = (Instant::now(), Instant::now());
            let (mut frames, mut longest) = (0, Duration::ZERO);
            while start.elapsed() < Duration::from_secs(3) {
                frame();
                frames += 1;
                longest = longest.max(last.elapsed());
                last = Instant::now();
            }
            println!("{name}: {} a second, longest {longest:?}", frames / 3);
        };
        let pixels = vec![premultiplied(0xFF28_282C, 3); (w * h) as usize];
        report("before", &mut || {
            put(toast, 0, 0, w, h, &pixels);
            std::thread::sleep(Duration::from_millis(33));
        });
        let mut sheet = Sheet::new(w, h).unwrap();
        report("now", &mut || {
            lay(sheet.pixels(), w, &image, (0, 0), 3);
            sheet.show(toast, 0, 0);
            wait_frame();
        });
        let start = Instant::now();
        for _ in 0..200 {
            lay(sheet.pixels(), w, &image, (0, 0), 3);
            sheet.show(toast, 0, 0);
        }
        println!("one frame's work: {:?}", start.elapsed() / 200);
        sheet.hide(toast);
        DONE.store(true, Ordering::Relaxed);
    }

    #[test]
    fn a_trigger_let_go_part_way_presses_again() {
        let t = Trigger::new();
        let mut now = 0;
        let mut feed = |values: &[u8], ms: u64| {
            for &v in values {
                t.sample(v, now);
                now += ms;
            }
        };
        // Down and held, then back to the middle only for a moment, down
        // again; then a tap.
        feed(&[0; 5], 4);
        feed(&[220; 30], 4);
        feed(&[120; 15], 4);
        feed(&[240; 30], 4);
        feed(&[0; 15], 4);
        feed(&[200; 10], 4);
        feed(&[0; 15], 4);
        assert_eq!(t.presses.load(Ordering::Relaxed), 3);
        let shown: Vec<bool> = (0..7).map(|_| t.pulse()).collect();
        assert_eq!(shown, [true, false, true, false, true, false, false]);
    }

    #[test]
    fn a_shaking_trigger_presses_once() {
        let t = Trigger::new();
        // Held down, shaking between 150 and 255 every 12 ms.
        for i in 0..200u64 {
            t.sample(if i % 3 == 0 { 150 } else { 255 }, i * 4);
        }
        assert_eq!(t.presses.load(Ordering::Relaxed), 1);
    }
}
