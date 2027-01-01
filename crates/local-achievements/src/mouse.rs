//! The mouse while the page has the keys, or the filter over the game's map.
//!
//! What runs the game may keep the mouse in the game's window, or on one
//! spot in its middle (some ask Windows to at each of their looks at the
//! mouse, many times a second, some once as the game is clicked), so it
//! could not go to the page on another screen, nor move over one in front
//! of the game. While the page has it, those calls do nothing: they are
//! answered here, in the import tables of the program's own modules (by the
//! calls' names: another program may be in between there already). What
//! was asked last is done once the game has the mouse again.
//!
//! Beside a page on another screen the game goes on, and what runs it may
//! read the mouse itself (raw input) to turn the camera: it is told then
//! that the mouse stands and nothing on it is pressed.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
use windows_sys::Win32::UI::Input::{RAWINPUT, RAWINPUTHEADER, RAWMOUSE, RID_INPUT, RIM_TYPEMOUSE};

use crate::input::{image_of, put, read_into, read_u32, read_u64};

type Clip = unsafe extern "system" fn(*const RECT) -> i32;
type SetPos = unsafe extern "system" fn(i32, i32) -> i32;
type RawBuffer = unsafe extern "system" fn(*mut c_void, *mut u32, u32) -> u32;
type RawData = unsafe extern "system" fn(*mut c_void, u32, *mut c_void, *mut u32, u32) -> u32;

/// What was called before ours: Windows' own, and where another program
/// (an overlay's, a recorder's) had put its own in some of the modules, that
/// one. Each is still called by the module that did, so there is one of ours
/// for each (`N`).
type Were = [AtomicUsize; WAYS];
const WAYS: usize = 4;
static CLIP: Were = [const { AtomicUsize::new(0) }; WAYS];
static SET_POS: Were = [const { AtomicUsize::new(0) }; WAYS];
static RAW_DATA: Were = [const { AtomicUsize::new(0) }; WAYS];
static RAW_BUFFER: Were = [const { AtomicUsize::new(0) }; WAYS];

/// The address of `$ours` for each of the ways.
macro_rules! ways {
    ($ours:ident) => {
        [
            $ours::<0> as *const () as usize,
            $ours::<1> as *const () as usize,
            $ours::<2> as *const () as usize,
            $ours::<3> as *const () as usize,
        ]
    };
}

/// Where the mouse was to be kept, as last asked while the page had it
/// (`Some(None)`: nowhere).
static ASKED: Mutex<Option<Option<[i32; 4]>>> = Mutex::new(None);

/// Whether the mouse is the page's, or the filter's.
fn the_pages() -> bool {
    larp_achievements::game_held() || larp_achievements::over_open()
}

unsafe extern "system" fn clip<const N: usize>(area: *const RECT) -> i32 {
    if the_pages() {
        // SAFETY: an area of the caller's, or none.
        let area = unsafe { area.as_ref() }.map(|r| [r.left, r.top, r.right, r.bottom]);
        *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(area);
        return 1;
    }
    // SAFETY: Windows' own function, called as it was to be.
    unsafe { std::mem::transmute::<usize, Clip>(CLIP[N].load(Ordering::Acquire))(area) }
}

unsafe extern "system" fn set_pos<const N: usize>(x: i32, y: i32) -> i32 {
    if the_pages() {
        return 1;
    }
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, SetPos>(SET_POS[N].load(Ordering::Acquire))(x, y) }
}

unsafe extern "system" fn raw_data<const N: usize>(
    input: *mut c_void,
    what: u32,
    data: *mut c_void,
    size: *mut u32,
    header: u32,
) -> u32 {
    let own = RAW_DATA[N].load(Ordering::Acquire);
    // SAFETY: Windows' own function, called as it was to be.
    let got =
        unsafe { std::mem::transmute::<usize, RawData>(own)(input, what, data, size, header) };
    if larp_achievements::game_held()
        && what == RID_INPUT
        && !data.is_null()
        && got != u32::MAX
        && got as usize >= size_of::<RAWINPUT>()
    {
        // SAFETY: so many bytes were written there just now, a `RAWINPUT`.
        unsafe { rest(data.cast()) };
    }
    got
}

unsafe extern "system" fn raw_buffer<const N: usize>(
    data: *mut c_void,
    size: *mut u32,
    header: u32,
) -> u32 {
    let own = RAW_BUFFER[N].load(Ordering::Acquire);
    // SAFETY: Windows' own function, called as it was to be.
    let got = unsafe { std::mem::transmute::<usize, RawBuffer>(own)(data, size, header) };
    if larp_achievements::game_held() && !data.is_null() && got != u32::MAX {
        let mut at = data.cast::<u8>();
        for _ in 0..got {
            // SAFETY: so many inputs were written there just now, each as long
            // as its header says, the next at the next multiple of 8.
            unsafe {
                let raw = at.cast::<RAWINPUT>();
                let long = (&raw const (*raw).header.dwSize).read_unaligned() as usize;
                if long < size_of::<RAWINPUTHEADER>() {
                    break;
                }
                if long >= size_of::<RAWINPUT>() {
                    rest(raw);
                }
                at = at.add(long.next_multiple_of(8));
            }
        }
    }
    got
}

/// Of the mouse, `raw` tells that it is at rest.
///
/// # Safety
/// `raw` is one to be read and written, wherever it lies.
unsafe fn rest(raw: *mut RAWINPUT) {
    // SAFETY: as above; of the mouse where its kind says so.
    unsafe {
        if (&raw const (*raw).header.dwType).read_unaligned() == RIM_TYPEMOUSE {
            let mouse = &raw mut (*raw).data.mouse;
            mouse.write_unaligned(at_rest(mouse.read_unaligned()));
        }
    }
}

/// What the mouse tells, without its moves, its wheel and what goes down on
/// it (what is let go is told).
fn at_rest(mut mouse: RAWMOUSE) -> RAWMOUSE {
    const LET_GO: u16 = 0x2aa;
    // SAFETY: plain numbers, whichever way they are looked at.
    let buttons = unsafe { mouse.Anonymous.Anonymous.usButtonFlags };
    (mouse.usFlags, mouse.lLastX, mouse.lLastY) = (0, 0, 0);
    mouse.Anonymous.Anonymous.usButtonFlags = buttons & LET_GO;
    mouse.Anonymous.Anonymous.usButtonData = 0;
    mouse
}

/// What was asked of `ClipCursor` while the page had the mouse, once.
pub fn asked() -> Option<Option<RECT>> {
    let asked = (ASKED.lock().unwrap_or_else(PoisonError::into_inner)).take()?;
    Some(asked.map(|[left, top, right, bottom]| RECT {
        left,
        top,
        right,
        bottom,
    }))
}

/// Has the calls of the program's modules come here, from the first time the
/// page has the mouse on.
pub fn let_go() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        // SAFETY: a system DLL that is always there (this one uses it), and
        // four of its exports.
        let (clips, sets, raws, many) = unsafe {
            let user = GetModuleHandleW(name.as_ptr());
            (
                GetProcAddress(user, c"ClipCursor".as_ptr().cast()),
                GetProcAddress(user, c"SetCursorPos".as_ptr().cast()),
                GetProcAddress(user, c"GetRawInputData".as_ptr().cast()),
                GetProcAddress(user, c"GetRawInputBuffer".as_ptr().cast()),
            )
        };
        let (Some(clips), Some(sets), Some(raws), Some(many)) = (clips, sets, raws, many) else {
            return;
        };
        let to = [
            ("ClipCursor", clips as usize, ways!(clip), &CLIP),
            ("SetCursorPos", sets as usize, ways!(set_pos), &SET_POS),
            ("GetRawInputData", raws as usize, ways!(raw_data), &RAW_DATA),
            (
                "GetRawInputBuffer",
                many as usize,
                ways!(raw_buffer),
                &RAW_BUFFER,
            ),
        ];
        let modules = modules();
        let slots: usize = modules.iter().map(|&m| redirect(m, &to)).sum();
        tracing::info!(
            slots,
            modules = modules.len(),
            "the mouse is the page's while that is open"
        );
    });
}

/// The bases of the program's modules: those beside its .exe and in the
/// folders in there, but this one.
fn modules() -> Vec<usize> {
    use windows_sys::Win32::System::ProcessStatus::{
        K32EnumProcessModules, K32GetModuleFileNameExW,
    };
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let ours = image_of(modules as *const () as usize);
    let Some(home) = std::env::current_exe()
        .ok()
        .and_then(|exe| Some(exe.parent()?.to_string_lossy().to_lowercase()))
    else {
        return Vec::new();
    };
    let mut all = vec![std::ptr::null_mut::<c_void>(); 1024];
    let mut bytes = 0;
    // SAFETY: a list of the stated length, and queries of this process.
    unsafe {
        let long = size_of_val(&all[..]) as u32;
        if K32EnumProcessModules(GetCurrentProcess(), all.as_mut_ptr(), long, &mut bytes) == 0 {
            return Vec::new();
        }
        all.truncate(bytes as usize / size_of::<*mut c_void>());
        (all.into_iter())
            .filter(|&m| Some(m as usize) != ours)
            .filter(|&m| {
                let mut name = [0u16; 1024];
                let n = K32GetModuleFileNameExW(
                    GetCurrentProcess(),
                    m,
                    name.as_mut_ptr(),
                    name.len() as u32,
                );
                let name = String::from_utf16_lossy(&name[..n as usize]).to_lowercase();
                name.starts_with(&home)
            })
            .map(|m| m as usize)
            .collect()
    }
}

/// A test's: the program's modules take the game's window for the one in
/// front though it is not, and move and keep no cursor, read no keys.
#[cfg(feature = "pilot")]
pub fn as_if_in_front() -> usize {
    unsafe extern "system" fn yes(_: usize, _: usize) -> i32 {
        1
    }
    unsafe extern "system" fn none(vk: i32) -> i16 {
        let held = crate::pilot::KEY.load(Ordering::Acquire);
        if held != 0 && vk == held as i32 {
            i16::MIN
        } else {
            0
        }
    }
    unsafe extern "system" fn front() -> usize {
        crate::overlay::game_window().map_or(0, |w| w as usize)
    }
    let to = [
        ("ClipCursor", yes as *const () as usize),
        ("SetCursorPos", yes as *const () as usize),
        ("SetForegroundWindow", yes as *const () as usize),
        ("GetAsyncKeyState", none as *const () as usize),
        ("GetForegroundWindow", front as *const () as usize),
    ];
    let modules = modules();
    let mut n = 0;
    for (call, ours) in to {
        for &m in &modules {
            let some = slots(m, |at, holds, name| {
                let were: &'static AtomicUsize = Box::leak(Box::new(AtomicUsize::new(holds)));
                // SAFETY: a slot of an import table, of a call that takes
                // and gives no more than ours.
                name == Some(call) && unsafe { put(at, 0, ours, were) }
            });
            n += some.unwrap_or(0);
        }
    }
    n
}

/// A call to come here: its name, Windows' own address of it, ours for each
/// of the ways, and what was called before.
type To = (&'static str, usize, [usize; WAYS], &'static Were);

/// Points the slots of the import tables of the module at `base` that are of
/// one of `to` at ours; how many.
fn redirect(base: usize, to: &[To]) -> usize {
    slots(base, |at, holds, name| {
        let Some((.., ours, were)) = to.iter().find(|t| t.1 == holds || name == Some(t.0)) else {
            return false;
        };
        if ours.contains(&holds) {
            return true;
        }
        let free = |w: &AtomicUsize| [0, holds].contains(&w.load(Ordering::Acquire));
        let Some(way) = were.iter().position(free) else {
            return false;
        };
        // SAFETY: a slot of an import table, of a function called the same.
        unsafe { put(at, 0, ours[way], &were[way]) }
    })
    .unwrap_or(0)
}

/// Goes through the import tables' slots of the module at `base`: `each` is
/// given where a slot is, what it holds and the name it is of, where that is
/// told; how many it was true for.
fn slots(base: usize, mut each: impl FnMut(usize, usize, Option<&str>) -> bool) -> Option<usize> {
    /// Longer than the names looked for.
    const NAME: usize = 24;
    let mut mz = [0u8; 2];
    (read_into(base, &mut mz) && mz == *b"MZ").then_some(())?;
    let pe = base + read_u32(base + 0x3c)? as usize;
    let size = read_u32(pe + 24 + 56)? as usize;
    // The optional header's data directories, the second being imports.
    let imports = read_u32(pe + 24 + 112 + 8)? as usize;
    (imports != 0 && imports < size).then_some(())?;
    let mut n = 0;
    for i in 0..4096 {
        let of = base + imports + i * 20;
        let table = read_u32(of + 16)? as usize;
        if table == 0 || table >= size {
            break;
        }
        let names = read_u32(of).map_or(0, |at| at as usize);
        let name = |i: usize, to: &mut [u8; NAME]| {
            let at = read_u64(base + names + i * 8).filter(|_| names != 0 && names < size)?;
            // (By its number only, where the highest bit is set.)
            let at = usize::try_from(at).ok().filter(|&at| at < size)?;
            read_into(base + at + 2, to).then_some(())?;
            to.iter().position(|b| *b == 0)
        };
        for i in 0..8192 {
            let at = base + table + i * 8;
            match read_u64(at) {
                Some(holds) if holds != 0 => {
                    let mut text = [0u8; NAME];
                    let long = name(i, &mut text);
                    let name = long.and_then(|n| std::str::from_utf8(&text[..n]).ok());
                    n += usize::from(each(at, holds as usize, name));
                }
                _ => break,
            }
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What runs the game is told of no move and nothing pressed, only of
    /// what is let go.
    #[test]
    fn a_mouse_at_rest_only_lets_go() {
        // SAFETY: plain numbers.
        let mut m: RAWMOUSE = unsafe { std::mem::zeroed() };
        (m.usFlags, m.lLastX, m.lLastY) = (1, 40, -7);
        m.Anonymous.Anonymous.usButtonFlags = 0x1 | 0x8 | 0x400;
        m.Anonymous.Anonymous.usButtonData = 120;
        let m = at_rest(m);
        // SAFETY: as above.
        let (flags, data) = unsafe {
            let b = m.Anonymous.Anonymous;
            (b.usButtonFlags, b.usButtonData)
        };
        assert_eq!((m.usFlags, m.lLastX, m.lLastY), (0, 0, 0));
        assert_eq!((flags, data), (0x8, 0));
    }

    /// Of an input wherever it lies, only the mouse's is changed.
    #[test]
    fn only_the_mouse_is_put_to_rest() {
        for (kind, moved) in [(RIM_TYPEMOUSE, 0), (RIM_TYPEMOUSE + 1, 40)] {
            let mut bytes = [0u8; size_of::<RAWINPUT>() + 4];
            let raw = bytes[4..].as_mut_ptr().cast::<RAWINPUT>();
            // SAFETY: there is room for one there; plain numbers.
            let x = unsafe {
                (&raw mut (*raw).header.dwType).write_unaligned(kind);
                (&raw mut (*raw).data.mouse.lLastX).write_unaligned(40);
                rest(raw);
                (&raw const (*raw).data.mouse.lLastX).read_unaligned()
            };
            assert_eq!(x, moved);
        }
    }

    /// The calls of a module (here the tests' own) are found in its import
    /// tables, by what they call.
    #[test]
    fn a_module_s_calls_are_found_in_its_import_tables() {
        // (Used here, so imported.)
        use windows_sys::Win32::UI::WindowsAndMessaging as wm;
        std::hint::black_box([
            wm::ClipCursor as *const () as usize,
            wm::SetCursorPos as *const () as usize,
        ]);
        let base = image_of(the_pages as *const () as usize).unwrap();
        let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        // SAFETY: a system DLL's exports.
        let real = unsafe {
            let user = GetModuleHandleW(name.as_ptr());
            [c"ClipCursor", c"SetCursorPos"].map(|f| {
                let real = GetProcAddress(user, f.as_ptr().cast()).unwrap();
                (f.to_str().unwrap(), real as usize)
            })
        };
        for (f, real) in real {
            assert!(slots(base, |_, holds, _| holds == real).unwrap() >= 1);
            // By its name the same, whatever is in between.
            assert!(slots(base, |_, _, name| name == Some(f)).unwrap() >= 1);
            assert!(slots(base, |_, holds, name| holds == real && name == Some(f)).unwrap() >= 1);
        }
    }
}
