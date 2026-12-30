//! What Windows is asked for elsewhere, asked of the C library: the local
//! time, the user's language, a file in memory.

use std::ffi::{c_char, c_int, c_long, c_void};
use std::os::fd::AsRawFd;
use std::path::Path;

/// `struct tm`, as glibc and musl have it.
#[repr(C)]
struct Tm {
    sec: c_int,
    min: c_int,
    hour: c_int,
    day: c_int,
    month: c_int,
    year: c_int,
    of_week: c_int,
    of_year: c_int,
    summer: c_int,
    offset: c_long,
    zone: *const c_char,
}

unsafe extern "C" {
    fn tzset();
    fn localtime_r(time: *const i64, out: *mut Tm) -> *mut Tm;
    fn mmap(at: *mut c_void, len: usize, prot: c_int, flags: c_int, fd: c_int, from: i64)
    -> *mut c_void;
}

/// Year, month, day, hour, minute and second here now, and how many seconds
/// that is ahead of UTC.
pub(crate) fn local_now() -> ([i64; 6], i64) {
    static ZONE: std::sync::Once = std::sync::Once::new();
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64);
    // SAFETY: a time and a place for its parts; the zone was read before.
    unsafe {
        ZONE.call_once(|| tzset());
        let mut t = std::mem::zeroed::<Tm>();
        if localtime_r(&now, &mut t).is_null() {
            return ([1970, 1, 1, 0, 0, 0], 0);
        }
        let parts = [t.year + 1900, t.month + 1, t.day, t.hour, t.min, t.sec];
        (parts.map(i64::from), i64::from(t.offset))
    }
}

/// The user's language, as a locale's name ("pl_PL"); empty: none is set.
pub(crate) fn locale() -> String {
    let of = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let set = of("LC_ALL").or_else(|| of("LC_MESSAGES")).or_else(|| of("LANG"));
    let set = set.unwrap_or_default();
    set.split(['.', '@']).next().unwrap_or_default().to_owned()
}

/// The file at `path` mapped to be read, for as long as the program runs.
pub(crate) fn map_file(path: &Path) -> Result<&'static [u8], String> {
    const READ: c_int = 1;
    const PRIVATE: c_int = 2;
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len() as usize;
    if len < 16 {
        return Err(format!("{len} bytes"));
    }
    // SAFETY: an open file, all of it, only to be read; the mapping keeps it.
    let at = unsafe { mmap(std::ptr::null_mut(), len, READ, PRIVATE, file.as_raw_fd(), 0) };
    if at as isize == -1 {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: the mapping of `len` bytes, never undone, never written.
    Ok(unsafe { std::slice::from_raw_parts(at.cast(), len) })
}
