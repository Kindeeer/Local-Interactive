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

    /// The game's image, where `address` is in it.
    pub(crate) fn image_of(address: usize) -> Option<usize> {
        let h = host()?;
        let size = h.title_image_size as usize;
        (h.title_base != 0 && address.checked_sub(h.title_base)? < size).then_some(h.title_base)
    }
}

/// The same, for those that look through all of its memory.
pub mod mem {
    use std::sync::atomic::{AtomicU32, Ordering};

    use super::{Region, abi, host};

    /// Smaller memory regions are not the game's heaps, nor larger ones.
    const LEAST: usize = 1 << 16;
    const MOST: usize = 1 << 32;
    /// (So that a host that says the same again and again ends it.)
    const ASKED: usize = 1 << 20;

    /// The game's own heaps: private memory it reads and writes, what is
    /// next to each other as one.
    pub(crate) fn regions() -> Vec<(usize, usize)> {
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
pub mod icons {
    pub fn place_of(_: u32) -> Option<usize> {
        None
    }
}
