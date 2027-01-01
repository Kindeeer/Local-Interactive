//! The game's memory as Windows gives it to the mod: what the modules that
//! only read the game's own tables go through. (On Linux, in PengVIn, the
//! host gives it: `local-interactive-linux`.)

use std::sync::atomic::{AtomicU64, Ordering};

use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_PRIVATE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualQuery,
};
use windows_sys::Win32::System::ProcessStatus::K32QueryWorkingSetEx;
use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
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

/// How much [`copy_present`] left out since the last look through all of it
/// began.
pub(crate) static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

/// The PC's memory in bytes: what is free of it, and all.
pub(crate) fn free_ram() -> (u64, u64) {
    // SAFETY: plain numbers, filled in by the query, which is told its length.
    unsafe {
        let mut m: MEMORYSTATUSEX = std::mem::zeroed();
        m.dwLength = size_of_val(&m) as u32;
        GlobalMemoryStatusEx(&mut m);
        (m.ullAvailPhys, m.ullTotalPhys)
    }
}

/// As [`copy`], but only of the pages that are in the PC's memory; the others
/// are as zeros, and where there is none it is false. To read a page brings
/// it there: a port gives back those whose content it has on the card (some
/// gigabytes, which stay the game's), and a look would fetch them all again.
pub(crate) fn copy_present(base: usize, to: &mut [u8]) -> bool {
    const PAGE: usize = 1 << 12;
    const MANY: usize = 512;
    if to.is_empty() {
        return true;
    }
    let first = base & !(PAGE - 1);
    let n = (base + to.len() - first).div_ceil(PAGE);
    if n > MANY {
        return copy(base, to);
    }
    // Each page's address, and in its place the answer: bit 0 is whether it
    // is there.
    let mut pages = [[0usize; 2]; MANY];
    for (i, page) in pages[..n].iter_mut().enumerate() {
        page[0] = first + i * PAGE;
    }
    // SAFETY: this process, and `n` entries of two words as the query has
    // them.
    let ok = unsafe {
        K32QueryWorkingSetEx(
            GetCurrentProcess(),
            pages.as_mut_ptr().cast(),
            (n * size_of::<[usize; 2]>()) as u32,
        )
    };
    let there = |i: usize| ok == 0 || pages[i][1] & 1 == 1;
    let many = (0..n).filter(|&i| there(i)).count();
    LEFT_OUT.fetch_add(((n - many) * PAGE) as u64, Ordering::Relaxed);
    if many == n {
        return copy(base, to);
    }
    let end = base + to.len();
    let mut i = 0;
    while i < n {
        let is = there(i);
        let from = i;
        while i < n && there(i) == is {
            i += 1;
        }
        let part = (first + from * PAGE).max(base)..(first + i * PAGE).min(end);
        let part = &mut to[part.start - base..part.end - base];
        if !is {
            part.fill(0);
        } else if !copy((first + from * PAGE).max(base), part) {
            return false;
        }
    }
    many > 0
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Pages that are not in the PC's memory are not brought there.
    #[test]
    fn what_is_not_there_is_left_out() {
        use windows_sys::Win32::System::Memory::{
            MEM_RELEASE, MEM_RESERVE, VirtualAlloc, VirtualFree,
        };
        const PAGE: usize = 1 << 12;
        let size = 64 * PAGE;
        // SAFETY: memory of our own, written within its size, freed at the
        // end.
        unsafe {
            let how = MEM_COMMIT | MEM_RESERVE;
            let at = VirtualAlloc(std::ptr::null(), size, how, PAGE_READWRITE);
            assert!(!at.is_null());
            let base = at as usize;
            let mut to = vec![7u8; size];
            // Nothing of it yet, and the look does not change that.
            assert!(!copy_present(base, &mut to) && !copy_present(base, &mut to));
            for page in [3, 4, 9] {
                at.cast::<u8>()
                    .add(page * PAGE)
                    .write_bytes(page as u8, PAGE);
            }
            to.fill(7);
            assert!(copy_present(base, &mut to));
            for (i, page) in to.chunks(PAGE).enumerate() {
                let is = if [3, 4, 9].contains(&i) { i as u8 } else { 0 };
                assert!(page.iter().all(|b| *b == is), "{i}");
            }
            // From the middle of one to the middle of another.
            let mut part = vec![7u8; 2 * PAGE];
            assert!(copy_present(base + 2 * PAGE + 8, &mut part));
            assert_eq!((part[0], part[PAGE - 8], part[2 * PAGE - 1]), (0, 3, 4));
            assert!(!copy_present(base + 20 * PAGE, &mut part));
            VirtualFree(at, 0, MEM_RELEASE);
        }
    }
}
