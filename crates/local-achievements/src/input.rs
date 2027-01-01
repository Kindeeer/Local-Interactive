//! Holding the game's input while the list is open: the pad at rest and no
//! keys, as the game reads them, until what was held is let go after it
//! closes (each handed back once nothing of it is pressed, or at the latest
//! `DRAIN` after).
//!
//! The game reads its pad and keyboard through GameInput (`gameinput.dll`,
//! imported by ordinal 1). Its import is found in the game's own image (the
//! one holding the achievements stub), the input object made with it, and a
//! reading taken: the readings' table of methods is shared, and three of
//! its slots (the keys' count, the keys, the pad's state) get ours in front.
//! They are the slots of the game's GameInput interface, so this holds on
//! any runtime that gives the game that interface. Nothing else changes;
//! where anything does not look as expected, nothing is touched.
//!
//! It is also where the game is held while the page shows, and its Menu
//! button pressed for it (`pause`).

use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Memory::{
    MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualProtect, VirtualQuery,
};

/// The readings' slots: the keys' count, the keys, the pad's state.
const KEY_COUNT: usize = 0x70 / 8;
const KEY_STATE: usize = 0x78 / 8;
const PAD_STATE: usize = 0xb0 / 8;
/// The input object's: `GetCurrentReading`, and both objects' `Release`.
const CURRENT_READING: usize = 0x20 / 8;
const RELEASE: usize = 0x10 / 8;
/// GameInput's kinds: the keyboard, the gamepad.
const KIND_KEYBOARD: u32 = 0x10;
const KIND_GAMEPAD: u32 = 0x4_0000;
/// A pad's state: its buttons, then two triggers and four stick axes.
pub(crate) const PAD_BYTES: usize = 4 + 6 * 4;
/// The longest the input stays held after the list closes, while something
/// is still pressed.
const DRAIN: Duration = Duration::from_millis(5000);

/// A weapon aimed is lowered so long after the trigger is let go.
const LOWERED: Duration = Duration::from_millis(1700);

type Create = unsafe extern "system" fn(*mut *const c_void) -> i32;
type Current =
    unsafe extern "system" fn(*const c_void, u32, *const c_void, *mut *const c_void) -> i32;
type Release = unsafe extern "system" fn(*const c_void) -> u32;
type KeyCount = unsafe extern "system" fn(*const c_void) -> u32;
type KeyState = unsafe extern "system" fn(*const c_void, u32, *mut c_void) -> u32;
type PadState = unsafe extern "system" fn(*const c_void, *mut u8) -> bool;

static ORIGINAL_COUNT: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_KEYS: AtomicUsize = AtomicUsize::new(0);
static ORIGINAL_PAD: AtomicUsize = AtomicUsize::new(0);

/// Whether the pad, and the keys, are still held since the list closed.
static PAD_HELD: AtomicBool = AtomicBool::new(false);
static KEYS_HELD: AtomicBool = AtomicBool::new(false);
/// When the left trigger was last seen pressed, in ms since `epoch()`; 0:
/// never.
static AIMED_AT: AtomicU64 = AtomicU64::new(0);
/// When the list was last seen open, in ms since `epoch()`.
static OPEN_AT: AtomicU64 = AtomicU64::new(0);

fn epoch() -> Instant {
    static AT: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    *AT.get_or_init(Instant::now)
}

/// The player goes faster than on foot, as last seen in play.
static DRIVES: AtomicBool = AtomicBool::new(false);

/// Looks how fast the player goes, now and then while in play. (Where the
/// camera is, which goes round the player as well: over some time only.)
pub fn look() {
    static LAST: Mutex<Option<(Instant, (f32, f32))>> = Mutex::new(None);
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if last.is_some_and(|(at, _)| now - at < Duration::from_millis(600)) {
        return;
    }
    let me = crate::here::here();
    let at = me.map(|h| (h.x, h.y));
    if let Some(me) = me {
        larp_achievements::went(me);
    }
    let was = std::mem::replace(&mut *last, at.map(|at| (now, at)));
    let drives = was.zip(at).is_some_and(|((t, a), b)| fast(a, b, now - t));
    DRIVES.store(drives, Ordering::Relaxed);
}

fn fast(a: (f32, f32), b: (f32, f32), took: Duration) -> bool {
    let way = (a.0 - b.0).hypot(a.1 - b.1);
    way > 6.0 && way > 8.0 * took.as_secs_f32() && way < 200.0 * took.as_secs_f32()
}

/// The pad was used last, not the keys.
static BY_PAD: AtomicBool = AtomicBool::new(false);

/// Whether a kind's input stays held: the list `open`, or that kind `held`
/// since it closed (`since` ago), not `at_rest` and not past `DRAIN`.
fn still_held(open: bool, held: bool, at_rest: bool, since: Duration) -> bool {
    open || held && !at_rest && since <= DRAIN
}

/// The pad is held as if the list had just closed, or not any more.
#[cfg(test)]
pub(crate) fn held_for_tests(on: bool) {
    OPEN_AT.store(ms(), Ordering::Relaxed);
    PAD_HELD.store(on, Ordering::Relaxed);
}

/// Whether a kind's input is held now; `held` is that kind's flag, and
/// `at_rest` whether the game's reading has nothing of it pressed.
fn holding(held: &AtomicBool, at_rest: bool) -> bool {
    let now = ms();
    // (While the destination is set on the game's map the pad is ours too.)
    // (And over the game's own map, while our filter is open there.)
    // (And while that map is left for a teleport.)
    let open = larp_achievements::game_held()
        || larp_achievements::over_open()
        || crate::mark::runs()
        || crate::leave::runs();
    if open {
        OPEN_AT.store(now, Ordering::Relaxed);
        PAD_HELD.store(true, Ordering::Relaxed);
        KEYS_HELD.store(true, Ordering::Relaxed);
    }
    let since = Duration::from_millis(now.saturating_sub(OPEN_AT.load(Ordering::Relaxed)));
    let keep = still_held(open, held.load(Ordering::Relaxed), at_rest, since);
    if !keep {
        held.store(false, Ordering::Relaxed);
    }
    keep
}

/// The pad's buttons as GameInput has them, by what XInput calls them.
pub(crate) const BUTTONS: [(u32, u32); 14] = [
    (0x10, 0x1),
    (0x20, 0x2),
    (0x1000, 0x4),
    (0x2000, 0x8),
    (0x4000, 0x10),
    (0x8000, 0x20),
    (0x1, 0x40),
    (0x2, 0x80),
    (0x4, 0x100),
    (0x8, 0x200),
    (0x100, 0x400),
    (0x200, 0x800),
    (0x40, 0x1000),
    (0x80, 0x2000),
];

/// What is held (keys by their number, buttons by their bit), and whether it
/// is ours: pressed over a place of ours on the game's own map, and so until
/// it is let go; the game has none of it. One held from before stays the
/// game's.
struct Held(Vec<(u32, u64, bool)>);

/// So long, in ms, one counts as held after it was seen: the game may ask
/// several pads or keyboards in turn, and only one of them has it.
const STILL: u64 = 60;

impl Held {
    /// `now`, in ms, before the ones held are told with [`Held::ours`].
    fn at(&mut self, now: u64) {
        self.0.retain(|h| now.saturating_sub(h.1) < STILL);
    }

    /// `one` is held; whether it is ours. `over`: it is where it is pressed.
    fn ours(&mut self, one: u32, now: u64, over: impl FnOnce() -> bool) -> bool {
        if let Some(h) = self.0.iter_mut().find(|h| h.0 == one) {
            h.1 = now;
            return h.2;
        }
        let ours = over();
        self.0.push((one, now, ours));
        ours
    }

    fn none_ours(&self) -> bool {
        !self.0.iter().any(|h| h.2)
    }
}

/// The time, in ms, by which presses are told apart.
fn ms() -> u64 {
    epoch().elapsed().as_millis() as u64
}

/// The game's button that sets a destination is pressed for it: since when,
/// in ms since `epoch()` (0: not).
static CONFIRMS: AtomicU64 = AtomicU64::new(0);
/// So long it is held, and so long it waits for the pad to be let go.
const CONFIRMED: u64 = 90;
const CONFIRM_WAITS: u64 = 1500;

/// The game is to have its confirm button pressed, once the pad is let go
/// of.
pub fn confirm() {
    let now = ms();
    CONFIRM_ASKED.store(now.max(1), Ordering::Relaxed);
}
static CONFIRM_ASKED: AtomicU64 = AtomicU64::new(0);

/// Whether that is to be held now, at `now` ms, the pad being the game's.
fn confirms(now: u64) -> bool {
    let asked = CONFIRM_ASKED.swap(0, Ordering::Relaxed);
    if asked != 0 && now.saturating_sub(asked) < CONFIRM_WAITS {
        CONFIRMS.store(now.max(1), Ordering::Relaxed);
    }
    let since = CONFIRMS.load(Ordering::Relaxed);
    let on = since != 0 && now.saturating_sub(since) < CONFIRMED;
    if !on {
        CONFIRMS.store(0, Ordering::Relaxed);
    }
    on
}

/// A key as GameInput tells of it: its scan code, its character, its virtual
/// key and whether it is a dead one.
const KEY_BYTES: usize = 12;
const KEYS: usize = 32;

/// The keys held while our places are on the game's own map.
static HELD_KEYS: Mutex<Held> = Mutex::new(Held(Vec::new()));

/// The keys of a reading but ours, and how many they are; None: none of them
/// is ours.
///
/// # Safety
/// `this` is a reading of the game's.
unsafe fn keys_without_ours(this: *const c_void) -> Option<([u8; KEY_BYTES * KEYS], u32)> {
    let time = ms();
    let mut held = HELD_KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    held.at(time);
    if held.none_ours() && !larp_achievements::over_shown() {
        held.0.clear();
        return None;
    }
    let mut all = [0u8; KEY_BYTES * KEYS];
    // SAFETY: the slot's own method, with room for so many keys.
    let n = unsafe {
        std::mem::transmute::<usize, KeyState>(ORIGINAL_KEYS.load(Ordering::Acquire))(
            this,
            KEYS as u32,
            all.as_mut_ptr().cast(),
        )
    };
    let n = (n as usize).min(KEYS);
    let mods = crate::overlay::held_mods();
    let mut kept = 0;
    for i in 0..n {
        let vk = all[i * KEY_BYTES + 8];
        let over = || larp_achievements::over_key(vk, mods);
        if !held.ours(vk.into(), time, over) {
            all.copy_within(i * KEY_BYTES..(i + 1) * KEY_BYTES, kept * KEY_BYTES);
            kept += 1;
        }
    }
    // (None is ours: the reading as it is, however many keys it has.)
    (kept < n).then_some((all, kept as u32))
}

unsafe extern "system" fn key_count(this: *const c_void) -> u32 {
    crate::pause::wait_here();
    // SAFETY: the slot's own method, called as the game called it.
    let count = unsafe {
        std::mem::transmute::<usize, KeyCount>(ORIGINAL_COUNT.load(Ordering::Acquire))(this)
    };
    if count != 0 {
        BY_PAD.store(false, Ordering::Relaxed);
    }
    if holding(&KEYS_HELD, count == 0) {
        return 0;
    }
    // SAFETY: as above.
    unsafe { keys_without_ours(this) }.map_or(count, |k| k.1)
}

unsafe extern "system" fn key_state(this: *const c_void, count: u32, out: *mut c_void) -> u32 {
    if holding(&KEYS_HELD, false) {
        return 0;
    }
    // SAFETY: as above; the game passes room for `count` keys.
    if let Some((keys, n)) = unsafe { keys_without_ours(this) }.filter(|_| !out.is_null()) {
        let n = n.min(count);
        unsafe {
            std::ptr::copy_nonoverlapping(keys.as_ptr(), out.cast(), n as usize * KEY_BYTES);
        }
        return n;
    }
    // SAFETY: as above.
    unsafe {
        std::mem::transmute::<usize, KeyState>(ORIGINAL_KEYS.load(Ordering::Acquire))(
            this, count, out,
        )
    }
}

unsafe extern "system" fn pad_state(this: *const c_void, out: *mut u8) -> bool {
    crate::pause::wait_here();
    // SAFETY: as above.
    let ok = unsafe {
        std::mem::transmute::<usize, PadState>(ORIGINAL_PAD.load(Ordering::Acquire))(this, out)
    };
    if out.is_null() {
        return ok;
    }
    // SAFETY: the game passes room for a pad's state.
    let state = unsafe { std::slice::from_raw_parts_mut(out, PAD_BYTES) };
    #[cfg(feature = "pilot")]
    if ok {
        state.copy_from_slice(&crate::pilot::as_the_game_reads_it());
    }
    between(state, ok)
}

/// Between what was read of a pad (`ok`: there is one) and the game: held
/// while the list is open, without the buttons that are ours, or with what
/// the mod does for the player. Whether the game has a pad then.
pub(crate) fn between(state: &mut [u8], ok: bool) -> bool {
    if ok {
        if f32::from_le_bytes(state[4..8].try_into().unwrap_or_default()) > 0.1 {
            let now = ms();
            AIMED_AT.store(now.max(1), Ordering::Relaxed);
        }
        if !at_rest(state) {
            BY_PAD.store(true, Ordering::Relaxed);
        }
        let now = u32::from_le_bytes(state[..4].try_into().unwrap_or_default());
        let kept = {
            static HELD: Mutex<Held> = Mutex::new(Held(Vec::new()));
            let time = ms();
            let mut held = HELD.lock().unwrap_or_else(PoisonError::into_inner);
            held.at(time);
            let ours = larp_achievements::over_buttons();
            (BUTTONS.iter())
                .filter(|b| now & b.1 != 0)
                .filter(|b| held.ours(b.1, time, || ours & b.0 != 0))
                .fold(now, |all, b| all & !b.1)
        };
        static KEPT: AtomicBool = AtomicBool::new(false);
        if holding(&PAD_HELD, at_rest(state)) {
            if !at_rest(state) && !KEPT.swap(true, Ordering::Relaxed) {
                tracing::info!("the pad is used, and the game has none of it");
            }
            state.fill(0);
            let by_pad = BY_PAD.load(Ordering::Relaxed);
            if let Some(x) = crate::pause::nudge().filter(|_| by_pad) {
                state[20..24].copy_from_slice(&x.to_le_bytes());
            }
        } else {
            KEPT.store(false, Ordering::Relaxed);
            let on = if confirms(ms()) { 0x4 } else { 0 };
            state[..4].copy_from_slice(&(kept | on).to_le_bytes());
            let axis =
                |i: usize| f32::from_le_bytes(state[i..i + 4].try_into().unwrap_or_default());
            if let Some((x, y)) = crate::drawn::stick((axis(12), axis(16))) {
                state[12..16].copy_from_slice(&x.to_le_bytes());
                state[16..20].copy_from_slice(&y.to_le_bytes());
            }
        }
    }
    let button = crate::pause::button();
    if button != 0 {
        state.fill(0);
        state[..4].copy_from_slice(&button.to_le_bytes());
        crate::pause::read();
        return true;
    }
    if let Some(buttons) = crate::leave::buttons() {
        state.fill(0);
        state[..4].copy_from_slice(&buttons.to_le_bytes());
        return true;
    }
    if let Some(pad) = crate::mark::pad() {
        state[..4].copy_from_slice(&pad.buttons.to_le_bytes());
        let axes = [pad.out, pad.into, pad.stick.0, pad.stick.1, 0.0, 0.0];
        for (to, v) in state[4..].chunks_exact_mut(4).zip(axes) {
            to.copy_from_slice(&v.to_le_bytes());
        }
        return true;
    }
    ok
}

/// The same for the keys, in a table with a byte for each by its virtual
/// key; whether the table is another now.
pub(crate) fn between_keys(table: &mut [u8; 256]) -> bool {
    let down = |table: &[u8; 256]| table.iter().any(|&k| k != 0);
    let any = down(table);
    if any {
        BY_PAD.store(false, Ordering::Relaxed);
    }
    if holding(&KEYS_HELD, !any) {
        table.fill(0);
        return any;
    }
    let time = ms();
    let mut held = HELD_KEYS.lock().unwrap_or_else(PoisonError::into_inner);
    held.at(time);
    if held.none_ours() && !larp_achievements::over_shown() {
        held.0.clear();
        return false;
    }
    let mods = crate::overlay::held_mods();
    let mut less = false;
    for (vk, k) in table.iter_mut().enumerate().filter(|(_, k)| **k != 0) {
        if held.ours(vk as u32, time, || {
            larp_achievements::over_key(vk as u8, mods)
        }) {
            *k = 0;
            less = true;
        }
    }
    less
}

/// Whether the player aims a weapon, or did just now: the game opens its map
/// only once it is lowered, up to 2 s after its button (its menu at once).
/// (In a vehicle that goes it is the brake.)
pub fn aims() -> bool {
    if DRIVES.load(Ordering::Relaxed) {
        return false;
    }
    let at = AIMED_AT.load(Ordering::Relaxed);
    let now = ms();
    at != 0 && now.saturating_sub(at) < LOWERED.as_millis() as u64
}

/// Whether a pad's state has nothing pressed and its sticks and triggers
/// near rest.
fn at_rest(state: &[u8]) -> bool {
    let buttons = u32::from_le_bytes(state[..4].try_into().unwrap_or_default());
    buttons == 0
        && state[4..]
            .chunks_exact(4)
            .map(|b| f32::from_le_bytes(b.try_into().unwrap_or_default()).abs())
            .all(|v| v < 0.25)
}

pub(crate) fn read_u32(at: usize) -> Option<u32> {
    let mut b = [0u8; 4];
    read_into(at, &mut b).then(|| u32::from_le_bytes(b))
}

pub(crate) fn read_u64(at: usize) -> Option<u64> {
    let mut b = [0u8; 8];
    read_into(at, &mut b).then(|| u64::from_le_bytes(b))
}

pub(crate) fn read_into(at: usize, buf: &mut [u8]) -> bool {
    use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
    use windows_sys::Win32::System::Threading::GetCurrentProcess;
    let mut got = 0usize;
    // SAFETY: reads this process's memory into `buf`; an unreadable page
    // fails the call instead of faulting.
    let ok = unsafe {
        ReadProcessMemory(
            GetCurrentProcess(),
            at as *const c_void,
            buf.as_mut_ptr().cast(),
            buf.len(),
            &mut got,
        )
    };
    ok != 0 && got == buf.len()
}

/// The base of the image holding `address`, if it starts with a PE header.
pub(crate) fn image_of(address: usize) -> Option<usize> {
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of this process's address space into `info`.
    let got = unsafe {
        VirtualQuery(
            address as *const c_void,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    let base = info.AllocationBase as usize;
    (got != 0 && base != 0).then_some(())?;
    let mut mz = [0u8; 2];
    (read_into(base, &mut mz) && mz == *b"MZ").then_some(())?;
    let pe = base + read_u32(base + 0x3c)? as usize;
    (read_u32(pe)? == 0x4550).then_some(base)
}

/// Whether `address` is in committed, executable memory.
pub(crate) fn executable(address: usize) -> bool {
    use windows_sys::Win32::System::Memory::{
        MEM_COMMIT, PAGE_EXECUTE, PAGE_EXECUTE_READ, PAGE_EXECUTE_READWRITE, PAGE_EXECUTE_WRITECOPY,
    };
    let mut info: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    // SAFETY: a query of this process's address space into `info`.
    let got = unsafe {
        VirtualQuery(
            address as *const c_void,
            &mut info,
            size_of::<MEMORY_BASIC_INFORMATION>(),
        )
    };
    got != 0
        && info.State == MEM_COMMIT
        && info.Protect
            & (PAGE_EXECUTE | PAGE_EXECUTE_READ | PAGE_EXECUTE_READWRITE | PAGE_EXECUTE_WRITECOPY)
            != 0
}

/// The slot of the image's import table holding `dll`'s first import.
fn import_slot(base: usize, dll: &str) -> Option<usize> {
    let pe = base + read_u32(base + 0x3c)? as usize;
    let size = read_u32(pe + 24 + 56)? as usize;
    // The optional header's data directories, the second being imports.
    let imports = read_u32(pe + 24 + 112 + 8)? as usize;
    if imports == 0 || imports >= size {
        return None;
    }
    // A descriptor's module name, if it is one ("GameInput.dll").
    let name_of = |at: usize| -> Option<Vec<u8>> {
        let name = read_u32(at + 12)? as usize;
        if name == 0 || name >= size {
            return None;
        }
        let mut text = [0u8; 64];
        read_into(base + name, &mut text);
        let end = text.iter().position(|&b| b == 0)?;
        let text = &text[..end];
        let plausible = end > 4
            && text.iter().all(|b| b.is_ascii_graphic())
            && text[end - 4..].eq_ignore_ascii_case(b".dll");
        plausible.then(|| text.to_vec())
    };
    let slot_of = |at: usize| Some(base + read_u32(at + 16)? as usize);
    // Forward to the terminator, as the game was built.
    for i in 0..4096 {
        let at = base + imports + i * 20;
        let Some(name) = name_of(at) else {
            break;
        };
        if name.eq_ignore_ascii_case(dll.as_bytes()) {
            return slot_of(at);
        }
    }
    // VODKA points the directory at its terminator (it binds the imports
    // itself): the descriptors are still there, just before it.
    for i in 1..4096 {
        let Some(at) = imports.checked_sub(i * 20).map(|rva| base + rva) else {
            break;
        };
        let Some(name) = name_of(at) else {
            break;
        };
        if name.eq_ignore_ascii_case(dll.as_bytes()) {
            return slot_of(at);
        }
    }
    None
}

/// Puts `ours` in `table`'s slot `slot`, keeping what was there in
/// `original` (a slot that has it already stays as it is: `original` is not
/// to be ours).
///
/// # Safety
/// `table` must be a table of methods, with at least `slot + 1` slots.
pub(crate) unsafe fn put(table: usize, slot: usize, ours: usize, original: &AtomicUsize) -> bool {
    let at = table + slot * 8;
    let Some(was) = read_u64(at) else {
        return false;
    };
    if was as usize == ours {
        return true;
    }
    original.store(was as usize, Ordering::Release);
    let mut old = 0;
    // SAFETY: the slot is the table's; made writable just for the store.
    unsafe {
        if VirtualProtect(at as *const c_void, 8, PAGE_READWRITE, &mut old) == 0 {
            return false;
        }
        (*(at as *const AtomicUsize)).store(ours, Ordering::Release);
        VirtualProtect(at as *const c_void, 8, old, &mut old);
    }
    true
}

/// Holds the game's input while the list is open, once the game (whose
/// image holds `stub`) has GameInput bound; tries for a while on its own
/// thread.
pub fn hold(stub: usize) {
    std::thread::spawn(move || {
        let since = Instant::now();
        let mut last = "";
        loop {
            match try_hold(stub) {
                Ok(()) => {
                    tracing::info!("the game's pad and keys are held while the list is open");
                    return;
                }
                Err(why) if since.elapsed() > Duration::from_secs(10 * 60) => {
                    tracing::warn!("the game's input is not held while the list is open: {why}");
                    return;
                }
                Err(why) => {
                    if why != last {
                        tracing::info!("the game's input is not held yet: {why}");
                        last = why;
                    }
                    std::thread::sleep(Duration::from_secs(2));
                }
            }
        }
    });
}

fn try_hold(stub: usize) -> Result<(), &'static str> {
    let base = image_of(stub).ok_or("the game's image not found")?;
    let slot = import_slot(base, "gameinput.dll").ok_or("no GameInput import")?;
    let create = read_u64(slot).ok_or("its import not readable")? as usize;
    // Unbound, it still holds the ordinal (high bit) or nothing.
    if create == 0 || create >> 63 != 0 || !executable(create) || image_of(create) == Some(base) {
        return Err("GameInput not bound yet");
    }
    // SAFETY: the game's own `GameInputCreate`, as it calls it.
    let create: Create = unsafe { std::mem::transmute(create) };
    let mut input = std::ptr::null();
    if unsafe { create(&mut input) } < 0 || input.is_null() {
        return Err("no input object");
    }
    let input_table = read_u64(input as usize).ok_or("no input table")? as usize;
    let method = |table: usize, slot: usize| read_u64(table + slot * 8).map(|f| f as usize);
    let current: Current = unsafe {
        std::mem::transmute(method(input_table, CURRENT_READING).ok_or("no reading method")?)
    };
    let release_input: Release =
        unsafe { std::mem::transmute(method(input_table, RELEASE).ok_or("no release")?) };
    let mut reading = std::ptr::null();
    for kind in [KIND_GAMEPAD, KIND_KEYBOARD] {
        // SAFETY: the input object's own method, with room for the reading.
        if unsafe { current(input, kind, std::ptr::null(), &mut reading) } >= 0
            && !reading.is_null()
        {
            break;
        }
        reading = std::ptr::null();
    }
    let result = if reading.is_null() {
        Err("no reading yet")
    } else {
        let table = read_u64(reading as usize).ok_or("no reading table")? as usize;
        let release: Release =
            unsafe { std::mem::transmute(method(table, RELEASE).ok_or("no release")?) };
        // SAFETY: the readings' table, of at least 25 slots (to 0xc0).
        let done = unsafe {
            put(
                table,
                KEY_COUNT,
                key_count as *const () as usize,
                &ORIGINAL_COUNT,
            ) && put(
                table,
                KEY_STATE,
                key_state as *const () as usize,
                &ORIGINAL_KEYS,
            ) && put(
                table,
                PAD_STATE,
                pad_state as *const () as usize,
                &ORIGINAL_PAD,
            )
        };
        // SAFETY: the reference handed to us.
        unsafe { release(reading) };
        if done {
            Ok(())
        } else {
            Err("the readings' table not writable")
        }
    };
    // SAFETY: the reference `GameInputCreate` handed to us.
    unsafe { release_input(input) };
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A button pressed over a place is ours until it is let go; one held
    /// from before stays the game's.
    #[test]
    fn a_button_over_a_place_is_ours_till_let_go() {
        let mut held = Held(Vec::new());
        let mut told = |now: u64, on: &[u32], over: &[u32]| -> Vec<u32> {
            held.at(now);
            let game = on.iter().copied();
            game.filter(|&one| !held.ours(one, now, || over.contains(&one)))
                .collect()
        };
        assert_eq!(told(0, &[1], &[]), [1]);
        assert_eq!(told(10, &[1], &[1, 2]), [1]);
        assert_eq!(told(20, &[1, 2], &[1, 2]), [1]);
        // (Another pad, with nothing held, asked in between.)
        assert!(told(30, &[], &[1, 2]).is_empty());
        // Off the place, held on.
        assert_eq!(told(40, &[2, 3], &[]), [3]);
        assert!(told(50, &[], &[]).is_empty());
        assert_eq!(told(200, &[2], &[]), [2]);
    }

    /// Tried again after a part of it was done, what was there is kept.
    #[test]
    fn what_was_there_is_not_ours() {
        let table = [7usize, 8];
        let was = AtomicUsize::new(0);
        for _ in 0..2 {
            // SAFETY: a table of two.
            assert!(unsafe { put(table.as_ptr() as usize, 1, 9, &was) });
            assert_eq!(was.load(Ordering::Relaxed), 8);
        }
    }

    /// The brake is told from aiming by how fast the player goes: not as
    /// the camera goes round them, nor put elsewhere at once.
    #[test]
    fn a_vehicle_goes_faster_than_the_player() {
        let took = Duration::from_millis(600);
        assert!(fast((0.0, 0.0), (9.0, 3.0), took));
        assert!(!fast((0.0, 0.0), (4.0, 0.0), took));
        assert!(!fast((0.0, 0.0), (5.0, 2.0), took));
        assert!(!fast((0.0, 0.0), (900.0, 0.0), took));
    }

    #[test]
    fn a_pad_at_rest_is_seen() {
        let mut state = [0u8; PAD_BYTES];
        assert!(at_rest(&state));
        state[4..8].copy_from_slice(&0.1f32.to_le_bytes());
        assert!(at_rest(&state));
        state[8..12].copy_from_slice(&(-0.9f32).to_le_bytes());
        assert!(!at_rest(&state));
        let mut state = [0u8; PAD_BYTES];
        state[0] = 0x10;
        assert!(!at_rest(&state));
    }

    #[test]
    fn what_is_held_is_handed_back_at_rest() {
        let ms = Duration::from_millis;
        // Held while the list is open, pressed or not.
        assert!(still_held(true, true, true, ms(0)));
        assert!(still_held(true, false, false, ms(9000)));
        // After it closes: held while a button pressed meanwhile is down,
        // handed back as soon as nothing is pressed.
        assert!(still_held(false, true, false, ms(16)));
        assert!(still_held(false, true, false, ms(3000)));
        assert!(!still_held(false, true, true, ms(16)));
        // Once handed back, it is not taken again.
        assert!(!still_held(false, false, false, ms(100)));
        // Held down for long, it is handed back all the same.
        assert!(still_held(false, true, false, DRAIN));
        assert!(!still_held(false, true, false, DRAIN + ms(1)));
    }

    /// The game's GameInput import, read from the game's file
    /// (`LOCAL_ACHIEVEMENTS_GAME`) mapped by hand.
    #[test]
    fn finds_the_game_input_import() {
        let Some(path) = std::env::var_os("LOCAL_ACHIEVEMENTS_GAME") else {
            return;
        };
        let file = std::fs::read(path).unwrap();
        let u32_at = |o: usize| u32::from_le_bytes(file[o..o + 4].try_into().unwrap());
        let pe = u32_at(0x3c) as usize;
        let sections = usize::from(u16::from_le_bytes([file[pe + 6], file[pe + 7]]));
        let optional = usize::from(u16::from_le_bytes([file[pe + 20], file[pe + 21]]));
        let image_size = u32_at(pe + 24 + 56) as usize;
        let headers = u32_at(pe + 24 + 60) as usize;
        let mut image = vec![0u8; image_size];
        image[..headers].copy_from_slice(&file[..headers]);
        for i in 0..sections {
            let s = pe + 24 + optional + i * 40;
            let (va, raw_size, raw) = (
                u32_at(s + 12) as usize,
                u32_at(s + 16) as usize,
                u32_at(s + 20) as usize,
            );
            let n = raw_size.min(image_size - va);
            image[va..va + n].copy_from_slice(&file[raw..raw + n]);
        }
        let base = image.as_ptr() as usize;
        let slot = import_slot(base, "GameInput.dll").expect("an import");
        // Ordinal 1, unbound.
        assert_eq!(read_u64(slot), Some(0x8000_0000_0000_0001));
        // As VODKA maps it: the directory at its terminator.
        let dir = pe + 24 + 112 + 8;
        let imports = u32::from_le_bytes(image[dir..dir + 4].try_into().unwrap()) as usize;
        let count = (0..)
            .take_while(|i| image[imports + i * 20 + 12..imports + i * 20 + 16] != [0; 4])
            .count();
        let terminator = (imports + count * 20) as u32;
        image[dir..dir + 4].copy_from_slice(&terminator.to_le_bytes());
        assert_eq!(
            import_slot(image.as_ptr() as usize, "gameinput.dll"),
            Some(slot)
        );
    }
}
