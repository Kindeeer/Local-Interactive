//! The mouse while the page has the keys on another screen than the game's.
//!
//! What runs the game keeps the mouse in the game's window (it asks Windows
//! to at each of its looks at the mouse, many times a second), so it could
//! not go to the page. While the page has it, those calls do nothing: they
//! are answered here, in the import tables of the program's own modules.
//! What was asked last is done once the game has the mouse again.

use std::ffi::c_void;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use windows_sys::Win32::Foundation::RECT;
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};

use crate::input::{image_of, put, read_into, read_u32, read_u64};

type Clip = unsafe extern "system" fn(*const RECT) -> i32;
type SetPos = unsafe extern "system" fn(i32, i32) -> i32;

static CLIP: AtomicUsize = AtomicUsize::new(0);
static SET_POS: AtomicUsize = AtomicUsize::new(0);

/// Where the mouse was to be kept, as last asked while the page had it
/// (`Some(None)`: nowhere).
static ASKED: Mutex<Option<Option<[i32; 4]>>> = Mutex::new(None);

/// Whether the mouse is the page's, on another screen than the game's.
fn the_pages() -> bool {
    larp_achievements::board_aside() && larp_achievements::game_held()
}

unsafe extern "system" fn clip(area: *const RECT) -> i32 {
    if the_pages() {
        // SAFETY: an area of the caller's, or none.
        let area = unsafe { area.as_ref() }.map(|r| [r.left, r.top, r.right, r.bottom]);
        *ASKED.lock().unwrap_or_else(PoisonError::into_inner) = Some(area);
        return 1;
    }
    // SAFETY: Windows' own function, called as it was to be.
    unsafe { std::mem::transmute::<usize, Clip>(CLIP.load(Ordering::Acquire))(area) }
}

unsafe extern "system" fn set_pos(x: i32, y: i32) -> i32 {
    if the_pages() {
        return 1;
    }
    // SAFETY: as above.
    unsafe { std::mem::transmute::<usize, SetPos>(SET_POS.load(Ordering::Acquire))(x, y) }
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
/// page is on another screen on.
pub fn let_go() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        let name: Vec<u16> = "user32.dll\0".encode_utf16().collect();
        // SAFETY: a system DLL that is always there (this one uses it), and
        // two of its exports.
        let (clips, sets) = unsafe {
            let user = GetModuleHandleW(name.as_ptr());
            (
                GetProcAddress(user, c"ClipCursor".as_ptr().cast()),
                GetProcAddress(user, c"SetCursorPos".as_ptr().cast()),
            )
        };
        let (Some(clips), Some(sets)) = (clips, sets) else {
            return;
        };
        let to: [(usize, usize, &AtomicUsize); 2] = [
            (clips as usize, clip as *const () as usize, &CLIP),
            (sets as usize, set_pos as *const () as usize, &SET_POS),
        ];
        let modules = modules();
        let slots: usize = modules.iter().map(|&m| redirect(m, &to)).sum();
        tracing::info!(
            slots,
            modules = modules.len(),
            "the mouse can go to the page on another screen"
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

/// Points the slots of the import tables of the module at `base` that hold
/// one of the first addresses at the second; how many.
fn redirect(base: usize, to: &[(usize, usize, &AtomicUsize)]) -> usize {
    slots(base, |at, holds| {
        let Some((.., ours, was)) = to.iter().find(|t| t.0 == holds) else {
            return false;
        };
        // SAFETY: a slot of an import table, of a function called the same.
        unsafe { put(at, 0, *ours, was) }
    })
    .unwrap_or(0)
}

/// Goes through the import tables' slots of the module at `base`: `each` is
/// given where a slot is and what it holds; how many it was true for.
fn slots(base: usize, mut each: impl FnMut(usize, usize) -> bool) -> Option<usize> {
    let mut mz = [0u8; 2];
    (read_into(base, &mut mz) && mz == *b"MZ").then_some(())?;
    let pe = base + read_u32(base + 0x3c)? as usize;
    let size = read_u32(pe + 24 + 56)? as usize;
    // The optional header's data directories, the second being imports.
    let imports = read_u32(pe + 24 + 112 + 8)? as usize;
    (imports != 0 && imports < size).then_some(())?;
    let mut n = 0;
    for i in 0..4096 {
        let table = read_u32(base + imports + i * 20 + 16)? as usize;
        if table == 0 || table >= size {
            break;
        }
        for i in 0..8192 {
            let at = base + table + i * 8;
            match read_u64(at) {
                Some(holds) if holds != 0 => n += usize::from(each(at, holds as usize)),
                _ => break,
            }
        }
    }
    Some(n)
}

#[cfg(test)]
mod tests {
    use super::*;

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
            [c"ClipCursor", c"SetCursorPos"]
                .map(|f| GetProcAddress(user, f.as_ptr().cast()).unwrap() as usize)
        };
        for real in real {
            assert!(slots(base, |_, holds| holds == real).unwrap() >= 1);
        }
    }
}
