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
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU8, AtomicU32, Ordering};
use std::sync::{Mutex, PoisonError};

use larp_achievements::{self as page, Host, Image, LastInput, Painter};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, ClientToScreen,
    CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetDC,
    HALFTONE, HBITMAP, HDC, ReleaseDC, SRCCOPY, SelectObject, SetStretchBltMode, StretchBlt,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, ReleaseCapture, SetCapture, ToUnicodeEx, VK_CAPITAL,
    VK_CONTROL, VK_LMENU, VK_MENU, VK_RMENU, VK_SHIFT,
};
use windows_sys::Win32::UI::Input::XboxController::{
    XINPUT_GAMEPAD, XINPUT_GAMEPAD_A, XINPUT_GAMEPAD_B, XINPUT_GAMEPAD_DPAD_DOWN,
    XINPUT_GAMEPAD_DPAD_LEFT, XINPUT_GAMEPAD_DPAD_RIGHT, XINPUT_GAMEPAD_DPAD_UP,
    XINPUT_GAMEPAD_LEFT_SHOULDER, XINPUT_GAMEPAD_LEFT_THUMB, XINPUT_GAMEPAD_RIGHT_SHOULDER,
    XINPUT_GAMEPAD_RIGHT_THUMB, XINPUT_GAMEPAD_START, XINPUT_GAMEPAD_X, XINPUT_GAMEPAD_Y,
    XINPUT_STATE,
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
static GUIDE_WINDOW: AtomicIsize = AtomicIsize::new(0);
static LAST_INPUT: AtomicU8 = AtomicU8::new(0);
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
        "Local Achievements"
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
            "Local Achievements {} · by Kindeeer",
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
        match LAST_INPUT.load(Ordering::Relaxed) {
            1 => Some(LastInput::KeyboardMouse),
            2 => Some(LastInput::Pad),
            3 => Some(LastInput::PlayStationPad),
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
    fn follow_counts(&self, wanted: page::Wanted, first: bool) {
        crate::stats::follow(wanted, self.folder.clone(), first);
    }
    fn here(&self) -> Option<page::Here> {
        crate::here::here()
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
        && [&TOAST_WINDOW, &BOARD_WINDOW, &GUIDE_WINDOW]
            .iter()
            .any(|w| h == w.load(Ordering::Relaxed))
}

/// The game's window: this process's largest visible top-level window.
fn game_window() -> Option<HWND> {
    unsafe extern "system" fn each(hwnd: HWND, best: LPARAM) -> i32 {
        // SAFETY: `best` is the `(HWND, i64)` handed to `EnumWindows` below.
        let best = unsafe { &mut *(best as *mut (HWND, i64)) };
        // SAFETY: plain queries of a window handle EnumWindows gave.
        unsafe {
            if !own_process(hwnd) || ours(hwnd) || wm::IsWindowVisible(hwnd) == 0 {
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
    let mut best: (HWND, i64) = (std::ptr::null_mut(), 0);
    // SAFETY: the callback reads `best` only during the call.
    unsafe { wm::EnumWindows(Some(each), &mut best as *mut _ as LPARAM) };
    (best.1 > 0).then_some(best.0)
}

/// The game window's client area on the screen: left, top, width, height.
fn game_area() -> Option<(i32, i32, u32, u32)> {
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

/// Whether the game (or a window of ours) is in front, for the page: a test
/// build shows it behind other windows too. A screenshot tool in front
/// counts as the game, so that what is on the screen is in the picture.
fn game_in_front() -> bool {
    cfg!(feature = "pilot") || in_front() || shot_in_front()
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
                wm::HWND_TOPMOST,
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

/// An image's pixel at `i` as premultiplied BGRA: opaque where its mask
/// has it, clear elsewhere.
fn bgra(image: &Image, i: usize) -> u32 {
    if image.mask.as_ref().is_some_and(|m| !m[i]) {
        return 0;
    }
    let [r, g, b] = image.pixels[i];
    0xFF00_0000 | u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b)
}

/// `px` (opaque or empty) at `alpha` of 255, premultiplied as the layered
/// window wants it.
fn premultiplied(px: u32, alpha: u32) -> u32 {
    let a = (px >> 24) * alpha / 255;
    let ch = |shift: u32| ((px >> shift) & 0xFF) * alpha / 255;
    a << 24 | ch(16) << 16 | ch(8) << 8 | ch(0)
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
        (ok && seen).then(|| Self::blurred(small.0 as usize, small.1 as usize, pixels))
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
        Backdrop { w, h, pixels }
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

/// Waits for the screen's next refresh (every other one on a fast screen:
/// at most some 160 a second).
fn wait_frame() {
    use std::cell::Cell;
    use std::time::{Duration, Instant};
    thread_local! {
        static LAST: Cell<Option<Instant>> = const { Cell::new(None) };
    }
    const SHORTEST: Duration = Duration::from_millis(6);
    if LAST.get().is_none() {
        ahead_of_the_game();
    }
    let last = LAST.get().unwrap_or_else(Instant::now);
    for _ in 0..4 {
        // SAFETY: waits for the desktop's next composition.
        if unsafe { windows_sys::Win32::Graphics::Dwm::DwmFlush() } != 0
            || last.elapsed() >= SHORTEST
        {
            break;
        }
    }
    // No composition to wait for.
    if let Some(rest) = SHORTEST.checked_sub(last.elapsed()) {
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

    /// Shows it on `hwnd` at `(x, y)`.
    fn show(&mut self, hwnd: HWND, x: i32, y: i32) {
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
            // Over the game again now and then, not at every frame; the page
            // stays under a notice that shows (the settings' samples).
            if !self.up || self.raised.elapsed() > std::time::Duration::from_millis(500) {
                self.raised = std::time::Instant::now();
                let notice = TOAST_WINDOW.load(Ordering::Relaxed) as HWND;
                let under = hwnd != notice && wm::IsWindowVisible(notice) != 0;
                wm::SetWindowPos(
                    hwnd,
                    if under { notice } else { wm::HWND_TOPMOST },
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

fn toast_place(anchor: u8, slide: u32, (iw, ih): (u32, u32), (w, h): (u32, u32)) -> Option<Place> {
    let inset = (28 * h).div_ceil(1080);
    if iw + inset > w || ih + inset > h {
        return None;
    }
    let gone = i64::from(page::SLIDE_GONE);
    let slide = i64::from(slide).min(gone);
    // Rounded up, so that gone is gone.
    let off = |span: u32| (i64::from(span) * slide + gone - 1) / gone;
    let (wide, high) = (iw + inset, ih + inset);
    let (right, middle, bottom) = (w - wide, (w - iw) / 2, h - high);
    let edge = i64::from(inset);
    Some(match anchor {
        1 => Place {
            window: (middle, 0, iw, high),
            at: (0, edge - off(high)),
        },
        2 => Place {
            window: (middle, bottom, iw, high),
            at: (0, off(high)),
        },
        3 => Place {
            window: (right, bottom, wide, ih),
            at: (off(wide), 0),
        },
        4 => Place {
            window: (0, inset, wide, ih),
            at: (edge - off(wide), 0),
        },
        5 => Place {
            window: (0, bottom, wide, ih),
            at: (edge - off(wide), 0),
        },
        _ => Place {
            window: (right, inset, wide, ih),
            at: (off(wide), 0),
        },
    })
}

/// Puts `image` on a sheet `w` wide at `at`, the rest of it clear.
fn lay(sheet: &mut [u32], w: u32, image: &Image, at: (i64, i64), alpha: u32) {
    sheet.fill(0);
    for (row, line) in sheet.chunks_exact_mut(w as usize).enumerate() {
        let from_row = row as i64 - at.1;
        if from_row < 0 || from_row >= i64::from(image.height) {
            continue;
        }
        let from = from_row as usize * image.width as usize;
        let first = at.0.max(0);
        let last = (at.0 + i64::from(image.width)).min(i64::from(w));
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

fn repaint_toast(hwnd: HWND) {
    thread_local! {
        static SHEET: std::cell::RefCell<Option<Sheet>> = const { std::cell::RefCell::new(None) };
    }
    // Before what to show is read: a repaint asked for from here on is
    // another.
    TOAST_ASKED.store(false, Ordering::Release);
    let (painter, anchor, slide) = {
        let shown = SHOWN.lock().unwrap_or_else(PoisonError::into_inner);
        (shown.toast.clone(), shown.anchor, shown.slide)
    };
    SHEET.with_borrow_mut(|sheet| {
        let placed = (|| {
            let painter = painter.filter(|_| game_in_front())?;
            let (left, top, w, h) = game_area()?;
            let image = painter(w, h)?;
            let place = toast_place(anchor, slide, (image.width, image.height), (w, h))?;
            Some((left, top, image, place))
        })();
        let Some((left, top, image, place)) = placed else {
            match sheet {
                Some(sheet) => sheet.hide(hwnd),
                None => hide(hwnd),
            }
            return;
        };
        let (x, y, w, h) = place.window;
        if sheet.as_ref().is_none_or(|s| (s.w, s.h) != (w, h)) {
            let up = sheet.take().is_some_and(|s| s.up);
            *sheet = Sheet::new(w, h);
            if let Some(sheet) = sheet {
                sheet.up = up;
            }
        }
        let Some(sheet) = sheet else {
            return hide(hwnd);
        };
        let alpha = u32::from(page::notice_alpha());
        lay(sheet.pixels(), w, &image, place.at, alpha);
        sheet.show(hwnd, left + x as i32, top + y as i32);
    });
}

/// What the arrow last showed, and where.
#[derive(Clone, Copy, PartialEq)]
struct Guided {
    arrow: page::Arrow,
    at: (i32, i32),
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
        if !page::guiding() || page::board_open_now() || crate::pause::going() {
            return None;
        }
        // (The page's thread finds the game's window at every tick.)
        let (area, front) = (*PLACED.lock().unwrap_or_else(PoisonError::into_inner))?;
        if !front || !crate::pause::running() {
            return None;
        }
        let arrow = page::guide_now(crate::here::here())?;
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
    SHEET.with_borrow_mut(|sheet| {
        let shown = LAST.get();
        // The same: over the game again now and then, no more.
        if let (Some(was), Some(s)) = (shown, sheet.as_mut())
            && was.arrow == arrow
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
        // Top middle, or above the bottom where the notices are at the top.
        let inset = (28 * h).div_ceil(1080);
        let low = SHOWN.lock().unwrap_or_else(PoisonError::into_inner).anchor == 1;
        let y = if low { h - ih - 3 * inset } else { inset };
        let at = (left + ((w - iw) / 2) as i32, top + y as i32);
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
        LAST.set(Some(Guided { arrow, at }));
    });
}

unsafe extern "system" fn guide_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    guarded("the arrow", || match message {
        wm::WM_TIMER => {
            repaint_guide(hwnd);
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
}

impl Page {
    fn new(w: u32, h: u32, backdrop: Option<&Backdrop>) -> Option<Page> {
        let mut page = Page {
            sheet: Sheet::new(w, h)?,
            spot: (0, 0, 0, 0),
            behind: backdrop.map(|b| b.grown(w, h)),
        };
        page.clear();
        Some(page)
    }

    /// Only what is behind the page.
    fn clear(&mut self) {
        match &self.behind {
            Some(behind) => self.sheet.pixels().copy_from_slice(behind),
            None => self.sheet.pixels().fill(0),
        }
    }

    /// The page's picture at `spot`, at `alpha` of 255.
    fn lay(&mut self, image: &Image, spot: (u32, u32, u32, u32), alpha: u32) {
        if std::mem::replace(&mut self.spot, spot) != spot {
            self.clear();
        }
        let (w, h) = (self.sheet.w as usize, self.sheet.h as usize);
        let (x0, y0) = (spot.0 as usize, spot.1 as usize);
        let wide = image.width as usize;
        let behind = self.behind.as_deref();
        // SAFETY: as in `Sheet::pixels`; `behind` is another part of self.
        let pixels = unsafe { std::slice::from_raw_parts_mut(self.sheet.bits, w * h) };
        for row in 0..(image.height as usize).min(h.saturating_sub(y0)) {
            let start = (y0 + row) * w + x0;
            let n = wide.min(w.saturating_sub(x0));
            for (col, px) in pixels[start..start + n].iter_mut().enumerate() {
                let lit = bgra(image, row * wide + col);
                let lit = if alpha >= 255 {
                    lit
                } else {
                    premultiplied(lit, alpha)
                };
                *px = behind.map_or(lit, |b| laid_on(lit, b[start + col]));
            }
        }
    }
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
    if painter.is_none() {
        // (The game's pause menu is not shown as it goes.)
        if crate::pause::going() && game_in_front() && game_area().is_some() {
            PAGE.with_borrow_mut(|page| {
                if let Some(page) = page.as_mut().filter(|p| p.behind.is_some())
                    && let Some((left, top, ..)) = game_area()
                {
                    page.spot = (0, 0, 0, 0);
                    page.clear();
                    page.sheet.show(hwnd, left, top);
                }
            });
            return;
        }
        BACKDROP.set(None);
        SHOWS.set(false);
    }
    let (Some(painter), true, Some((left, top, w, h))) = (painter, game_in_front(), game_area())
    else {
        return gone();
    };
    let Some(image) = painter(w, h) else {
        return gone();
    };
    // What is behind, before the page is over it for the first time.
    if !SHOWS.replace(true) && page::game_held() {
        BACKDROP.set(Backdrop::of_screen(left, top, w, h));
        PAGE.set(None);
        crate::pause::pictured();
    } else if !page::game_held() && BACKDROP.take().is_some() {
        PAGE.set(None);
    }
    // The whole game area, the page where the settings put it: a click maps
    // to the page as it would on the game's own window.
    let (x0, y0) = (
        page::board_left(w, image.width),
        h.saturating_sub(image.height) / 2,
    );
    PAGE.with_borrow_mut(|kept| {
        if (kept.as_ref()).is_none_or(|p| (p.sheet.w, p.sheet.h) != (w, h)) {
            *kept = BACKDROP.with_borrow(|b| Page::new(w, h, b.as_ref()));
        }
        let Some(page) = kept else {
            return hide(hwnd);
        };
        let spot = (x0, y0, image.width, image.height);
        page.lay(&image, spot, u32::from(page::board_alpha()));
        page.sheet.show(hwnd, left, top);
    });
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
fn held_mods() -> u8 {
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

unsafe extern "system" fn keyboard(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == wm::HC_ACTION as i32 && !crate::built_in() {
        // SAFETY: for HC_ACTION, `lparam` is the key's KBDLLHOOKSTRUCT.
        let k = unsafe { &*(lparam as *const wm::KBDLLHOOKSTRUCT) };
        let vk = k.vkCode as u8;
        let down = matches!(wparam as u32, wm::WM_KEYDOWN | wm::WM_SYSKEYDOWN);
        let front = in_front();
        let was = note_key(vk, down, front);
        if !front {
            // SAFETY: passing the event on, as every hook must.
            return unsafe { wm::CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        }
        let alt_alone = held(VK_LMENU) && !held(VK_RMENU);
        // The gear waits for a key: every key is its (its own key too).
        let mods = held_mods();
        if page::board_open() && page::capturing_key() {
            if down && !was {
                LAST_INPUT.store(1, Ordering::Relaxed);
                post_with(
                    &BOARD_WINDOW,
                    CAPTURED,
                    WPARAM::from(vk) | WPARAM::from(mods) << 8,
                );
            }
            return 1;
        }
        // With a Windows key held, the keys are Windows' own shortcuts
        // (Win+Shift+S for a screenshot, Win+G, ...): they all go on.
        if windows_key_held() {
            // SAFETY: passing the event on, as every hook must.
            return unsafe { wm::CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) };
        }
        // The page's key, with just its modifiers held; let go, it is
        // swallowed if it went down as the page's.
        if page::page_key() == Some(vk) {
            static AS_PAGE_KEY: AtomicBool = AtomicBool::new(false);
            if down && (mods == page::page_key_mods() || was && AS_PAGE_KEY.load(Ordering::Relaxed))
            {
                if !was {
                    LAST_INPUT.store(1, Ordering::Relaxed);
                    post(&BOARD_WINDOW, PAGE_KEY);
                }
                AS_PAGE_KEY.store(true, Ordering::Relaxed);
                return 1;
            }
            if !down && AS_PAGE_KEY.swap(false, Ordering::Relaxed) {
                return 1;
            }
        }
        if page::reveal_key() == Some(vk) && !(0x30..=0x5A).contains(&vk) {
            if down && !was {
                post(&BOARD_WINDOW, REVEAL_KEY);
            }
            return 1;
        }
        // While the page shows, every key is the page's (Alt+Tab and the
        // like are left alone).
        if page::board_open() && !alt_alone && !matches!(vk, 0x5B | 0x5C) {
            if down {
                LAST_INPUT.store(1, Ordering::Relaxed);
                // Delete types nothing: it is sent as DEL (clears a
                // selected search).
                let ch = if vk == 0x2E {
                    Some(0x7F)
                } else {
                    typed(k.vkCode, k.scanCode)
                };
                if let Some(ch) = ch {
                    post_with(&BOARD_WINDOW, TYPED, ch as WPARAM);
                }
            }
            return 1;
        }
    }
    // SAFETY: passing the event on, as every hook must.
    unsafe { wm::CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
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

/// The pad: a PlayStation pad's if one is read (`ps`), else XInput's; and
/// whether it is a PlayStation pad.
fn pad() -> Option<(XINPUT_GAMEPAD, bool)> {
    #[cfg(feature = "pilot")]
    if true {
        return Some((crate::pilot::pad(), false));
    }
    if let Some(ps) = crate::ps::state() {
        return Some((ps, true));
    }
    let get = get_state()?;
    (0..4).find_map(|slot| {
        // SAFETY: room for the state.
        let mut state: XINPUT_STATE = unsafe { std::mem::zeroed() };
        (unsafe { get(slot, &mut state) } == 0).then_some((state.Gamepad, false))
    })
}

/// The pad's buttons seen down since the last tick (while the page shows).
static SEEN_BUTTONS: std::sync::atomic::AtomicU16 = std::sync::atomic::AtomicU16::new(0);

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
    let pressed = buttons != LAST_BUTTONS.swap(buttons, Ordering::Relaxed) && buttons != 0;
    if pressed || (moved && !WAS_MOVED.swap(true, Ordering::Relaxed)) {
        let playstation = state.is_some_and(|(_, ps)| ps);
        LAST_INPUT.store(if playstation { 3 } else { 2 }, Ordering::Relaxed);
    }
    if !moved {
        WAS_MOVED.store(false, Ordering::Relaxed);
    }
    let down = page::pad_button_down();
    if WAS_DOWN.swap(down, Ordering::Relaxed) != down && down && game_in_front() {
        page::page_key_pressed();
    }
    if !page::board_open() {
        return;
    }
    let searching = page::board_searching();
    let keys = [
        (0x26u16, page::NAV_UP),
        (0x28, page::NAV_DOWN),
        (0x25, page::NAV_LEFT),
        (0x27, page::NAV_RIGHT),
        (0x21, page::NAV_PAGE_UP),
        (0x22, page::NAV_PAGE_DOWN),
        (0x0D, page::NAV_CONFIRM),
        (0x20, page::NAV_CONFIRM),
        (0x1B, page::NAV_BACK),
        (0x09, page::NAV_FILTER),
        (0x24, page::NAV_CAPS),
        (0x47, page::NAV_GUIDE),
        (0x43, page::NAV_CODE),
    ];
    // With Alt held (Alt+Tab) they are not the page's.
    let alt_alone = held(VK_LMENU) && !held(VK_RMENU);
    let mut bits = keys
        .iter()
        .filter(|(vk, _)| {
            !alt_alone && !(searching && matches!(*vk, 0x20 | 0x43 | 0x47)) && held(*vk)
        })
        .fold(0, |all, (_, nav)| all | nav);
    let mut moves = Default::default();
    if let Some((g, _)) = state {
        for (button, nav) in [
            (XINPUT_GAMEPAD_DPAD_UP, page::NAV_UP),
            (XINPUT_GAMEPAD_DPAD_DOWN, page::NAV_DOWN),
            (XINPUT_GAMEPAD_DPAD_LEFT, page::NAV_LEFT),
            (XINPUT_GAMEPAD_DPAD_RIGHT, page::NAV_RIGHT),
            (XINPUT_GAMEPAD_LEFT_SHOULDER, page::NAV_FILTER_BACK),
            (XINPUT_GAMEPAD_RIGHT_SHOULDER, page::NAV_FILTER),
            (XINPUT_GAMEPAD_A, page::NAV_CONFIRM),
            (XINPUT_GAMEPAD_B, page::NAV_BACK),
            (XINPUT_GAMEPAD_X, page::NAV_ERASE | page::NAV_GEAR),
            (XINPUT_GAMEPAD_Y, page::NAV_SEARCH),
            (XINPUT_GAMEPAD_LEFT_THUMB, page::NAV_CAPS),
            (XINPUT_GAMEPAD_START, page::NAV_MENU),
            (XINPUT_GAMEPAD_RIGHT_THUMB, page::NAV_GUIDE),
        ] {
            if g.wButtons & button != 0 {
                bits |= nav;
            }
        }
        let stick = |v: i16| (f32::from(v) / 32767.0).max(-1.0);
        let trigger = |v: u8| f32::from(v) / 255.0;
        moves = (
            (stick(g.sThumbLX), stick(g.sThumbLY)),
            (stick(g.sThumbRX), stick(g.sThumbRY)),
            (trigger(g.bLeftTrigger), trigger(g.bRightTrigger)),
        );
        // (The map has the sticks and the triggers as they are.)
        let on_map = page::map_focused();
        let triggers = [&LEFT_TRIGGER, &RIGHT_TRIGGER].map(|t| t.pulse());
        // (A large photo of several has the stick to the sides, also on
        // the map.)
        let turning = page::photo_turns();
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
            (!on_map && triggers[0], page::NAV_PAGE_UP),
            (!on_map && triggers[1], page::NAV_PAGE_DOWN),
        ] {
            if on {
                bits |= nav;
            }
        }
    }
    page::board_input(bits);
    let (left, right, triggers) = moves;
    page::map_moves(left, right, triggers);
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
            return 0;
        }
        REVEAL_KEY => {
            page::reveal_key_pressed();
            return 0;
        }
        TYPED => {
            page::window_message(hwnd, wm::WM_CHAR, wparam, 0);
            return 0;
        }
        CAPTURED => {
            page::key_captured(wparam as u8, (wparam >> 8) as u8);
            return 0;
        }
        wm::WM_TIMER => {
            if crate::pause::tick() {
                repaint_board(hwnd);
            }
            greet();
            tick();
            let now = (game_area().unwrap_or_default(), game_in_front());
            let mut placed = PLACED.lock().unwrap_or_else(PoisonError::into_inner);
            if placed.is_none_or(|p| p != now) {
                *placed = Some(now);
                drop(placed);
                repaint_board(hwnd);
                post(&TOAST_WINDOW, REPAINT_TOAST);
            }
            return 0;
        }
        wm::WM_MOUSEACTIVATE => return wm::MA_NOACTIVATE as LRESULT,
        _ => {}
    }
    // Windows sends moves when the window is redrawn under a still cursor:
    // only a real move is the mouse's (else the pad's choice would jump
    // back to the card under the cursor).
    if message == wm::WM_MOUSEMOVE {
        static LAST_AT: AtomicIsize = AtomicIsize::new(-1);
        let at = lparam & 0xFFFF_FFFF;
        if LAST_AT.swap(at, Ordering::Relaxed) == at {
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
    if message != wm::WM_CHAR
        && let Some(r) = page::window_message(hwnd, message, wparam, lparam)
    {
        if matches!(message, wm::WM_MOUSEMOVE | wm::WM_LBUTTONDOWN) {
            LAST_INPUT.store(1, Ordering::Relaxed);
        }
        return r;
    }
    // SAFETY: the default handling of a window of ours.
    unsafe { wm::DefWindowProcW(hwnd, message, wparam, lparam) }
}

fn window(class: &str, proc: wm::WNDPROC, click_through: bool) -> HWND {
    let name: Vec<u16> = class.encode_utf16().chain([0]).collect();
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

/// Makes the windows and runs their thread: the keyboard hook, a tick
/// every 16 ms, and the repaints the achievements ask for.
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
        // times a second, at nothing while there is no place.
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
                wm::SetTimer(guide, 1, 33, None);
                let mut msg: wm::MSG = std::mem::zeroed();
                while wm::GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                    wm::DispatchMessageW(&msg);
                }
            }
        });
        let board = window("LocalAchievementsPage", Some(board_proc), false);
        if board.is_null() {
            tracing::warn!("the page's window could not be made; it will not show");
            return;
        }
        BOARD_WINDOW.store(board as isize, Ordering::Relaxed);
        // The keyboard hook on a thread of its own that does nothing else,
        // so that it always answers in time.
        std::thread::spawn(|| {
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
                if page::board_open()
                    && let Some((g, _)) = pad()
                {
                    SEEN_BUTTONS.fetch_or(g.wButtons, Ordering::Relaxed);
                    let now = since.elapsed().as_millis() as u64;
                    LEFT_TRIGGER.sample(g.bLeftTrigger, now);
                    RIGHT_TRIGGER.sample(g.bRightTrigger, now);
                }
                std::thread::sleep(std::time::Duration::from_millis(4));
            }
        });
        // SAFETY: a timer on our window, run by this thread's message loop
        // below.
        unsafe {
            wm::SetTimer(board, 1, 16, None);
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

    /// Alt+Tab out of the game: neither key stays held (a Tab that did
    /// took R1's place, and R1 did nothing).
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
        };
        let since = std::time::Instant::now();
        page.lay(&image, (130, 70, 2300, 1300), 230);
        println!("the page on it: {:?}", since.elapsed());
    }

    #[test]
    fn the_notice_slides_wholly_out() {
        let (image, game) = ((620, 130), (2560, 1440));
        for anchor in 0..6 {
            let at = |slide| toast_place(anchor, slide, image, game).unwrap();
            let seen = |p: &Place| {
                let part = |at: i64, size: u32, room: u32| {
                    ((at + i64::from(size)).min(i64::from(room)) - at.max(0)).max(0)
                };
                part(p.at.0, image.0, p.window.2) * part(p.at.1, image.1, p.window.3)
            };
            let (shown, half, gone) = (at(0), at(page::SLIDE_GONE / 2), at(page::SLIDE_GONE));
            assert_eq!(seen(&shown), 620 * 130, "anchor {anchor}");
            assert!((1..620 * 130).contains(&seen(&half)), "anchor {anchor}");
            assert_eq!(seen(&gone), 0, "anchor {anchor}");
            // The window stays put: only the notice in it moves.
            assert_eq!(shown.window, gone.window);
            let (x, y, w, h) = shown.window;
            assert!(x + w <= game.0 && y + h <= game.1);
        }
        assert!(toast_place(0, 0, (2550, 130), game).is_none());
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
