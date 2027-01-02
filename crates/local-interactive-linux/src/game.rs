//! The host, and through it the game's memory.

use std::sync::OnceLock;

use crate::abi::{self, Host, Region, Text};

/// The host's functions, copied as it gave them.
struct Kept(Host);

// SAFETY: functions and numbers that the host has for as long as the game
// runs; those the mod calls from threads of its own are for any thread.
unsafe impl Send for Kept {}
unsafe impl Sync for Kept {}

static HOST: OnceLock<Kept> = OnceLock::new();

/// Keeps what the host gave: as much of it as it has, nothing for the rest.
/// False: it is not a host for this mod.
///
/// # Safety
/// `host` is what a host calls the mod's entry with.
pub unsafe fn keep(host: *const Host) -> bool {
    if host.is_null() {
        return false;
    }
    // SAFETY: these two are the first of every version.
    let (version, size) = unsafe { ((*host).abi_version, (*host).size as usize) };
    if version != 1 || size < abi::NEEDED {
        return false;
    }
    let mut mine = std::mem::MaybeUninit::<Host>::zeroed();
    // SAFETY: no more than either has; zeros are numbers and no function.
    let mine = unsafe {
        let n = size.min(size_of::<Host>());
        std::ptr::copy_nonoverlapping(host.cast::<u8>(), mine.as_mut_ptr().cast::<u8>(), n);
        mine.assume_init()
    };
    let _ = HOST.set(Kept(mine));
    true
}

pub fn host() -> Option<&'static Host> {
    #[cfg(all(test, windows))]
    crate::mock::keep();
    HOST.get().map(|h| &h.0)
}

/// Clear the active waypoint through PengVIn's native API.
#[cfg(feature = "native-custom-icons")]
pub(crate) fn clear_waypoint() -> bool {
    const SET_WAYPOINT_OFF: u64 = 0xFDF2_CBC6_0573_BE17;
    let Some(h) = host() else {
        return false;
    };
    if let (Some(exists), Some(invoke), Some(on_script_thread)) =
        (h.natives.exists, h.natives.invoke, h.natives.on_script_thread)
        && on_script_thread()
        && exists(SET_WAYPOINT_OFF)
    {
        // SAFETY: the native takes no arguments and returns nothing.
        return unsafe {
            invoke(SET_WAYPOINT_OFF, std::ptr::null(), 0, std::ptr::null_mut(), 0)
        };
    }
    false
}

/// A line for the mod's log, which the host keeps.
pub fn log(level: u8, line: &str) {
    if let Some(h) = host()
        && let Some(log) = h.log
    {
        // SAFETY: the host's own function, from any thread.
        unsafe { log(h.ctx, level, Text::of(line)) };
    }
}

/// How large the game's picture is, as the host says.
pub fn output_size() -> Option<(u32, u32)> {
    let h = host()?;
    let (mut wide, mut high) = (0, 0);
    // SAFETY: the host's own function, and two numbers of ours.
    unsafe { h.memory_ext.output_size?(h.memory_ext.ctx, &mut wide, &mut high) };
    (wide > 0 && high > 0).then_some((wide, high))
}

/// What the modules shared with the Windows mod read the game with.
pub mod input {
    use super::host;

    pub(crate) fn read_into(at: usize, buf: &mut [u8]) -> bool {
        let Some(read) = host().and_then(|h| h.memory.read) else {
            return false;
        };
        // SAFETY: the host reads what can be read there, into all of `buf`.
        unsafe { read(at, buf.as_mut_ptr(), buf.len()) }
    }

    pub(crate) fn read_u32(at: usize) -> Option<u32> {
        let mut b = [0u8; 4];
        read_into(at, &mut b).then(|| u32::from_le_bytes(b))
    }

    pub(crate) fn read_u64(at: usize) -> Option<u64> {
        let mut b = [0u8; 8];
        read_into(at, &mut b).then(|| u64::from_le_bytes(b))
    }

    /// Whether this entry jumps to executable code.
    #[cfg(feature = "native-custom-icons")]
    pub(crate) fn jumps_to_executable(at: usize, prefix: &[u8; 12]) -> bool {
        let relative = |i: usize| {
            let displacement = i32::from_le_bytes(std::array::from_fn(|n| prefix[i + n]));
            (at + i + 4).wrapping_add_signed(displacement as isize)
        };
        let target = match prefix {
            [0xe9, ..] => Some(relative(1)),
            [0xff, 0x25, ..] => read_u64(relative(2)).map(|value| value as usize),
            [0x48, 0xb8, address @ .., 0xff, 0xe0] => Some(u64::from_le_bytes(*address) as usize),
            _ => None,
        };
        let Some((target, h, query)) =
            target.and_then(|target| host().and_then(|h| Some((target, h, h.regions.query?))))
        else {
            return false;
        };
        let mut region = super::Region {
            size: size_of::<super::Region>() as u32,
            ..Default::default()
        };
        // SAFETY: the host query fills the provided ABI-sized region.
        (unsafe { query(h.regions.ctx, target, &mut region) })
            && region.state == super::abi::COMMIT
            && matches!(region.protect, 0x10 | 0x20 | 0x40 | 0x80)
    }

    /// The game's image, where `address` is in it.
    pub(crate) fn image_of(address: usize) -> Option<usize> {
        let h = host()?;
        let size = h.title_image_size as usize;
        (h.title_base != 0 && address.checked_sub(h.title_base)? < size).then_some(h.title_base)
    }
}

/// The same, for those that look through all of its memory.
pub mod mem {
    use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

    use super::{Region, abi, host};

    /// Smaller memory regions are not the game's heaps, nor larger ones. (Here
    /// the game's own can be one of several GB.)
    const LEAST: usize = 1 << 16;
    const MOST: usize = 1 << 36;
    /// (So that a host that says the same again and again ends it.)
    const ASKED: usize = 1 << 20;

    /// The game's own heaps: private memory it reads and writes, what is
    /// next to each other as one. As the system lists it; where it does not,
    /// as the host has it.
    pub(crate) fn regions() -> Vec<(usize, usize)> {
        let listed = std::fs::read_to_string("/proc/self/maps").unwrap_or_default();
        let listed = in_the_list(&listed);
        if listed.is_empty() {
            of_the_host()
        } else {
            listed
        }
    }

    /// Of `/proc/self/maps`: memory with no file behind it, the heap and the
    /// stack, and the game's own, which is a memfd's. A file's or a device's
    /// (`/dmabuf:` and the like) is left out, as what is mapped is on Windows.
    fn in_the_list(text: &str) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let (Some(at), Some(may)) = (fields.next(), fields.next()) else {
                continue;
            };
            // (After its offset, its device and its inode.)
            let own = match fields.nth(3) {
                None => true,
                Some(name) => matches!(name, "[heap]" | "[stack]") || name.starts_with("/memfd:"),
            };
            let number = |t: &str| usize::from_str_radix(t, 16).ok();
            let ends = (at.split_once('-')).and_then(|(a, b)| Some((number(a)?, number(b)?)));
            let Some((base, end)) = ends.filter(|_| own && may.starts_with("rw")) else {
                continue;
            };
            let long = end.saturating_sub(base);
            if long == 0 || long > MOST {
                continue;
            }
            match out.last_mut() {
                Some(last) if last.0 + last.1 == base => last.1 += long,
                _ => out.push((base, long)),
            }
        }
        out.retain(|r| r.1 >= LEAST);
        out
    }

    #[test]
    fn the_games_memory_is_in_the_list() {
        let text = "\
00400000-00500000 r-xp 00000000 08:02 173521      /usr/bin/pengvin
00500000-00600000 rw-p 00100000 08:02 173521      /usr/bin/pengvin
01000000-01100000 rw-p 00000000 00:00 0           [heap]
10000000-10100000 rw-p 00000000 00:00 0
10100000-10200000 rw-p 00000000 00:00 0
10200000-10300000 r--p 00000000 00:00 0
20000000-20001000 rw-p 00000000 00:00 0
200000000-400000000 rw-s 00000000 00:01 2048      /memfd:title (deleted)
500000000-500100000 rw-s 00000000 00:0e 77        /dmabuf:
600000000-600100000 rw-s 00000000 00:06 90        /dev/nvidiactl
7ffc00000000-7ffc00100000 rw-p 00000000 00:00 0   [stack]
not a line
";
        let is = [
            (0x100_0000, 0x10_0000),
            (0x1000_0000, 0x20_0000),
            (0x2_0000_0000, 0x2_0000_0000),
            (0x7ffc_0000_0000, 0x10_0000),
        ];
        assert_eq!(in_the_list(text), is);
        assert!(in_the_list("").is_empty());
    }

    fn of_the_host() -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        let Some((ctx, query)) = host().and_then(|h| Some((h.regions.ctx, h.regions.query?)))
        else {
            return out;
        };
        let mut at = 0x1_0000usize;
        for _ in 0..ASKED {
            let mut r = Region {
                size: size_of::<Region>() as u32,
                ..Region::default()
            };
            // SAFETY: the host's own function, from any thread, into `r`.
            if !unsafe { query(ctx, at, &mut r) } || r.region_size == 0 {
                break;
            }
            let long = r.region_size as usize;
            if r.owner == abi::OF_THE_GAME
                && r.state == abi::COMMIT
                && r.kind == abi::PRIVATE
                && r.protect == abi::READ_WRITE
                && long <= MOST
            {
                match out.last_mut() {
                    Some(last) if last.0 + last.1 == r.base => last.1 += long,
                    _ => out.push((r.base, long)),
                }
            }
            match r.base.checked_add(long) {
                Some(next) if next > at => at = next,
                _ => break,
            }
        }
        out.retain(|r| r.1 >= LEAST);
        out
    }

    pub(crate) fn copy(base: usize, to: &mut [u8]) -> bool {
        super::input::read_into(base, to)
    }

    /// (How much of the memory a look left out: none of it here.)
    pub(crate) static LEFT_OUT: AtomicU64 = AtomicU64::new(0);

    /// (On Windows only what is in the PC's memory.)
    pub(crate) fn copy_present(base: usize, to: &mut [u8]) -> bool {
        copy(base, to)
    }

    /// The PC's memory in bytes: what is free of it, and all.
    pub(crate) fn free_ram() -> (u64, u64) {
        free_in(&std::fs::read_to_string("/proc/meminfo").unwrap_or_default())
    }

    fn free_in(text: &str) -> (u64, u64) {
        let of = |name: &str| {
            let line = text.lines().find_map(|l| l.strip_prefix(name))?;
            line.split_whitespace().next()?.parse::<u64>().ok()
        };
        let bytes = |name| of(name).unwrap_or(0) << 10;
        (bytes("MemAvailable:"), bytes("MemTotal:"))
    }

    #[test]
    fn the_free_memory_is_read() {
        let text = "MemTotal:       32765432 kB\nMemFree:  1 kB\nMemAvailable:   20000000 kB\n";
        assert_eq!(free_in(text), (20_000_000 << 10, 32_765_432 << 10));
        assert_eq!(free_in(""), (0, 0));
    }

    /// This thread goes on behind the game's.
    pub(crate) fn behind_the_game() {
        #[cfg(target_os = "linux")]
        {
            unsafe extern "C" {
                fn setpriority(which: i32, who: u32, nice: i32) -> i32;
            }
            // SAFETY: this thread's own (0), to one that waits for others.
            unsafe { setpriority(0, 0, 10) };
        }
    }

    /// So many calls may fail; then none is made any more.
    const FAILS: u32 = 8;
    static FAILED: AtomicU32 = AtomicU32::new(0);

    /// Does `f`, which calls the game's function at `at` and nothing else;
    /// None: it failed. The host does it, so that a fault in it only fails
    /// the call. (It hands over whole numbers alone, so what it calls is one
    /// of ours, and that calls the game's.)
    ///
    /// # Safety
    /// The function is as `f` calls it, on a thread it may be called on.
    pub(crate) unsafe fn game<R: Copy>(at: usize, f: impl FnOnce() -> R) -> Option<R> {
        struct Job<F, R> {
            f: Option<F>,
            got: Option<R>,
        }
        unsafe extern "win64" fn run<R, F: FnOnce() -> R>(job: *mut Job<F, R>) {
            // SAFETY: `game`'s own, for this call.
            let job = unsafe { &mut *job };
            if let Some(f) = job.f.take() {
                job.got = Some(f());
            }
        }
        fn runs<R, F: FnOnce() -> R>(_: &F) -> usize {
            run::<R, F> as unsafe extern "win64" fn(*mut Job<F, R>) as usize
        }
        if FAILED.load(Ordering::Relaxed) >= FAILS {
            return None;
        }
        let call = host()?.memory.call_win64?;
        let one_of_ours = runs(&f);
        let mut job = Job {
            f: Some(f),
            got: None,
        };
        let arguments = [&raw mut job as u64];
        let (mut returned, mut signal) = (0u64, 0u32);
        // SAFETY: as the caller has it; the job outlives the call.
        let ok = unsafe {
            call(
                one_of_ours,
                arguments.as_ptr(),
                1,
                &mut returned,
                &mut signal,
            )
        };
        if !ok {
            let last = FAILED.fetch_add(1, Ordering::Relaxed) + 1 >= FAILS;
            let at = at.wrapping_sub(crate::here::image());
            tracing::warn!(
                signal,
                at = format_args!("{at:#x}"),
                last,
                "a function of the game's failed"
            );
            return None;
        }
        // SAFETY: written by the call, by an address it was told.
        unsafe { (&raw const job.got).read_volatile() }
    }

    /// Puts a number of the game's elsewhere.
    ///
    /// # Safety
    /// It was just read there, is aligned, and of what the game changes
    /// itself, on its own thread.
    pub(crate) unsafe fn write(at: usize, number: u32) {
        let bytes = number.to_le_bytes();
        // SAFETY: as the caller has it; the host writes what can be written.
        let ok = (host().and_then(|h| h.memory.write))
            .is_some_and(|write| unsafe { write(at, bytes.as_ptr(), bytes.len()) });
        if !ok {
            static SAID: std::sync::Once = std::sync::Once::new();
            SAID.call_once(|| tracing::warn!("a number of the game's could not be changed"));
        }
    }
}

/// Icons of ours the game draws itself: not here.
#[cfg(not(feature = "native-custom-icons"))]
pub mod icons {
    /// Whether the game's own table of them is where it is known to be.
    pub fn can() -> bool {
        crate::straight::can()
    }
    pub fn place_of(_: u32) -> Option<usize> {
        None
    }
}
