//! The game's memory as Windows gives it to the mod: what the modules that
//! only read the game's own tables go through. (On Linux, in PengVIn, the
//! host gives it: `local-interactive-linux`.)

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
};
use windows_sys::Win32::System::Threading::{
    GetCurrentProcess, GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
};

/// Smaller memory regions are not the game's heaps, nor larger ones.
const LEAST: usize = 1 << 16;
const MOST: usize = 1 << 32;

/// The game's own heaps: private memory it reads and writes, what is next to
/// each other as one.
pub(crate) fn regions() -> Vec<(usize, usize)> {
    let mut out: Vec<(usize, usize)> = Vec::new();
    let mut at = 0x1_0000usize;
    loop {
        // SAFETY: plain numbers, filled in by the query.
        let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
        // SAFETY: a query of this process's own address space.
        let got = unsafe { VirtualQuery(at as *const _, &mut info, size_of_val(&info)) };
        if got == 0 || info.RegionSize == 0 {
            break;
        }
        let base = info.BaseAddress as usize;
        if info.State == MEM_COMMIT
            && info.Type == MEM_PRIVATE
            && info.Protect == PAGE_READWRITE
            && info.RegionSize <= MOST
        {
            match out.last_mut() {
                Some(last) if last.0 + last.1 == base => last.1 += info.RegionSize,
                _ => out.push((base, info.RegionSize)),
            }
        }
        let Some(next) = base.checked_add(info.RegionSize) else {
            break;
        };
        at = next;
    }
    out.retain(|r| r.1 >= LEAST);
    out
}

/// Copies the memory at `base` into `to`: through the system, so that a
/// region the game frees meanwhile is a failure and not a crash.
pub(crate) fn copy(base: usize, to: &mut [u8]) -> bool {
    let mut got = 0usize;
    // SAFETY: this process's memory, into a buffer of its stated length.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            base as *const _,
            to.as_mut_ptr().cast(),
            to.len(),
            &mut got,
        )
    };
    ok != 0 && got == to.len()
}

/// This thread goes on behind the game's.
pub(crate) fn behind_the_game() {
    // SAFETY: this thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
}

/// Does `f`, which calls the game's function at `at` and nothing else; None:
/// it failed (not on Windows, where that would be the game's own end).
///
/// # Safety
/// The function is as `f` calls it, on a thread it may be called on.
pub(crate) unsafe fn game<R: Copy>(_at: usize, f: impl FnOnce() -> R) -> Option<R> {
    Some(f())
}

/// Puts a number of the game's elsewhere.
///
/// # Safety
/// It was just read there, is aligned, and of what the game changes itself,
/// on its own thread.
pub(crate) unsafe fn write(at: usize, number: u32) {
    // SAFETY: as the caller has it.
    unsafe { (at as *mut u32).write_volatile(number) };
}
