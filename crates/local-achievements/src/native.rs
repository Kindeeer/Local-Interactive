//! Where the game runs as a Windows program of its own: its code is this
//! process's program, not a console's that something here runs.
//!
//! What the mod stands in elsewhere is not used there: the game never asks
//! for a request's token (`hook`), nor GameInput for its pad (`input`), and
//! whatever made the program looks, as it starts, whether the first is as it
//! was. So nothing of the game is touched before it has begun, and then:
//!
//! - how far the achievements are is read from the game's own list of them,
//!   which it fills as a save is loaded and as it is played (only read);
//! - the pad and the keys are held behind the two functions of the game that
//!   read them once a frame: what those leave is put to rest, or ours put in
//!   its place.
//!
//! All of it is of one build of the game (1.0.2.1): where the code is
//! another, nothing is touched. Another mod may have put its own in front of
//! some of it: then ours goes in front of that.

use std::collections::BTreeMap;
use std::ffi::c_void;
use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};
use std::time::{Duration, Instant};

use windows_sys::Win32::System::Diagnostics::Debug::FlushInstructionCache;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Memory::{PAGE_EXECUTE_READWRITE, VirtualProtect};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::input::{executable, image_of, read_into, read_u32, read_u64};

/// Whether the game (its image holds `stub`) is this process's program.
pub fn is(stub: usize) -> bool {
    #[cfg(feature = "pilot")]
    if as_native() {
        return true;
    }
    // SAFETY: asks for the program's own handle, which is where it lies.
    let program = unsafe { GetModuleHandleW(std::ptr::null()) } as usize;
    program != 0 && image_of(stub) == Some(program)
}

/// A test of this in a game that is run the other way.
#[cfg(feature = "pilot")]
fn as_native() -> bool {
    std::env::var_os("LOCAL_ACHIEVEMENTS_AS_NATIVE").is_some()
}

// ------------------------------------------------------------ the achievements

/// The game's list: the one for all of them, then each by its number.
const LIST: usize = 0x713_4028;
const ROWS: usize = 55;
const ROW: usize = 0x28;
/// The number of the one for all.
const WHOLE: u32 = 1000;

/// The rows' numbers and percents, or None where that is no such list.
fn rows(bytes: &[u8]) -> Option<BTreeMap<u32, u8>> {
    let word = |row: usize, at: usize| {
        let at = row * ROW + at;
        let four = bytes.get(at..at + 4)?;
        Some(u32::from_le_bytes(four.try_into().ok()?))
    };
    let mut all = BTreeMap::new();
    for row in 0..ROWS {
        let (index, number, percent) = (word(row, 0xc)?, word(row, 0x10)?, word(row, 0x14)?);
        let its = if row == 0 { WHOLE } else { row as u32 };
        if index != row as u32 || number != its || percent > 100 {
            return None;
        }
        all.insert(number, percent as u8);
    }
    Some(all)
}

/// Those that went up since `was`, which has them from then on. (Another
/// save's lower ones are not told; they are when they go up again.)
fn went_up(was: &mut BTreeMap<u32, u8>, now: &BTreeMap<u32, u8>) -> BTreeMap<u32, u8> {
    let up = now.iter().map(|(&n, &p)| (n, p));
    let up = up
        .filter(|(n, p)| *p > was.get(n).copied().unwrap_or(0))
        .collect();
    was.clone_from(now);
    up
}

/// Looks at the list once a second for as long as the game runs.
fn follow(image: usize) {
    let (mut was, mut seen) = (BTreeMap::new(), false);
    loop {
        std::thread::sleep(Duration::from_secs(1));
        let mut bytes = [0u8; ROWS * ROW];
        if !read_into(image + LIST, &mut bytes) {
            continue;
        }
        let Some(now) = rows(&bytes) else {
            continue;
        };
        if !seen {
            seen = true;
            tracing::info!("the game's own list of achievements is read");
        }
        let up = went_up(&mut was, &now);
        if !up.is_empty() && !crate::built_in() {
            larp_achievements::noted(up);
        }
    }
}

// ------------------------------------------------------------ the pad and the keys

/// The functions that read the pad into one of the game's four pads, and
/// the keyboards into its table; the first of a frame is the keyboards'.
const READ_PAD: usize = 0x7a_4150;
const READ_KEYS: usize = 0x43a_1c30;
/// How both begin (registers put by, nothing that says where it lies).
const BEGIN: [u8; 12] = [
    0x41, 0x57, 0x41, 0x56, 0x41, 0x55, 0x41, 0x54, 0x56, 0x57, 0x55, 0x53,
];
/// The two of the game's that put a stick, moved so far, into a pad: the
/// left one's and the right one's, and how both begin.
const PUT_STICKS: [usize; 2] = [0x1f_ec90, 0x20c_d2b0];
const STICK_BEGIN: [u8; 5] = [0x56, 0x48, 0x83, 0xec, 0x60];
/// The keys' two tables of 256 bytes, and which of them holds.
const KEY_TABLES: usize = 0x9ab_17e8;
const KEY_TABLE: usize = 0x9ab_1ae8;

/// Where one of the game's pads has what was read of it: the buttons (a bit
/// for each number) as the game asks for them, the sticks as it does, how
/// far each button is pressed (the two triggers first), whether there is a
/// pad (one byte: those after it tell whether there was one the frame
/// before, and whether there ever was), the sticks as read (up is below
/// zero), and the buttons as read.
const BUTTONS: usize = 0x30;
const MOVED: usize = 0x38;
const PRESSED: usize = 0x48;
const THERE: usize = 0x45c;
const STICKS: usize = 0x498;
const READ: usize = 0x4a8;

/// The game's numbers for the buttons, by what GameInput calls them.
const NUMBERS: [(u32, u32); 14] = [
    (0x400, 2),
    (0x800, 3),
    (0x20, 4),
    (0x8, 5),
    (0x4, 6),
    (0x10, 7),
    (0x2, 8),
    (0x1000, 9),
    (0x2000, 0xa),
    (0x1, 0xb),
    (0x40, 0xc),
    (0x200, 0xd),
    (0x80, 0xe),
    (0x100, 0xf),
];

static IMAGE: AtomicUsize = AtomicUsize::new(0);
static READS_PAD: AtomicUsize = AtomicUsize::new(0);
static READS_KEYS: AtomicUsize = AtomicUsize::new(0);
/// The two that put a stick into a pad; 0: what is there is not known.
static PUTS_STICK: [AtomicUsize; 2] = [const { AtomicUsize::new(0) }; 2];

type ReadPad = unsafe extern "system" fn(*mut u8);
type ReadKeys = unsafe extern "system" fn();
type Stick = unsafe extern "system" fn(*mut u8, f32, f32);

/// The game's buttons as GameInput would tell of them.
fn told(read: u32) -> u32 {
    let on = NUMBERS.iter().filter(|b| read & (1 << b.1) != 0);
    on.fold(0, |all, b| all | b.0)
}

/// Behind the game's reading of a pad.
unsafe extern "system" fn pad(one: *mut u8) {
    crate::pause::wait_here();
    // SAFETY: the function as it was, called as the game called it; then one
    // of the game's pads, which that function has just written, on the same
    // thread.
    unsafe {
        std::mem::transmute::<usize, ReadPad>(READS_PAD.load(Ordering::Acquire))(one);
        let _ = std::panic::catch_unwind(|| between(one));
    }
}

/// What was read of a pad, looked at by the mod and, where that has another
/// for the game, changed.
///
/// # Safety
/// `one` is one of the game's pads, as its function leaves it.
unsafe fn between(one: *mut u8) {
    // SAFETY: by contract, all within the pad.
    let word = |at: usize| unsafe { one.add(at).cast::<u32>().read() };
    let level = |at: usize| f32::from_bits(word(at));
    // SAFETY: by contract.
    let there = || unsafe { one.add(THERE).read() } == 1;
    // (The pilot's pad is there though none is: the first the game asks for.
    // It is put there as the game's own reading leaves one.)
    #[cfg(feature = "pilot")]
    {
        static FIRST: AtomicUsize = AtomicUsize::new(0);
        let me = one as usize;
        let first = FIRST.compare_exchange(0, me, Ordering::AcqRel, Ordering::Acquire);
        let by_sdl = crate::pilot::BY_SDL.load(Ordering::Acquire);
        if !by_sdl && (first == Ok(0) || first == Err(me)) {
            // SAFETY: by contract.
            unsafe {
                one.add(THERE).cast::<[u8; 3]>().write([1; 3]);
                put(one, &crate::pilot::as_the_game_reads_it());
            }
        }
    }
    if !there() || crate::built_in() {
        return;
    }
    static HELD: std::sync::Once = std::sync::Once::new();
    HELD.call_once(|| tracing::info!("the game reads a pad, and the mod sees it first"));
    let read = word(READ);
    let mut state = [0u8; crate::input::PAD_BYTES];
    let axes = [
        level(PRESSED),
        level(PRESSED + 4),
        level(STICKS),
        -level(STICKS + 4),
        level(STICKS + 8),
        -level(STICKS + 12),
    ];
    state[..4].copy_from_slice(&told(read).to_le_bytes());
    for (to, v) in state[4..].chunks_exact_mut(4).zip(axes) {
        to.copy_from_slice(&v.to_le_bytes());
    }
    let was = state;
    crate::input::between(&mut state, true);
    if state != was {
        // SAFETY: by contract.
        unsafe { put(one, &state) };
    }
}

/// `state` (as GameInput would tell it) is what was read of a pad.
///
/// # Safety
/// `one` is one of the game's pads, as its function leaves it.
unsafe fn put(one: *mut u8, state: &[u8; crate::input::PAD_BYTES]) {
    // SAFETY: by contract, all within the pad.
    let read = unsafe { one.add(READ).cast::<u32>().read() };
    let buttons = u32::from_le_bytes(state[..4].try_into().unwrap_or_default());
    let axis = |i: usize| {
        let at = 4 + i * 4;
        f32::from_le_bytes(state[at..at + 4].try_into().unwrap_or_default())
    };
    // SAFETY: as above.
    let put = |at: usize, v: u32| unsafe { one.add(at).cast::<u32>().write(v) };
    let mut on = read;
    for (bit, number) in NUMBERS {
        let down = buttons & bit != 0;
        on = on & !(1 << number) | u32::from(down) << number;
        let far = if down { 1.0f32 } else { 0.0 };
        put(PRESSED + number as usize * 4, far.to_bits());
    }
    put(READ, on);
    put(BUTTONS, on);
    for i in 0..2 {
        put(PRESSED + i * 4, axis(i).to_bits());
    }
    let sticks = [axis(2), -axis(3), axis(4), -axis(5)];
    for (i, v) in sticks.iter().enumerate() {
        put(STICKS + i * 4, v.to_bits());
    }
    for (i, puts) in PUTS_STICK.iter().enumerate() {
        let (x, y) = (sticks[i * 2], sticks[i * 2 + 1]);
        match puts.load(Ordering::Acquire) {
            // (Without the game's own rest around the middle.)
            0 => {
                put(MOVED + i * 8, x.to_bits());
                put(MOVED + i * 8 + 4, y.to_bits());
            }
            // SAFETY: the game's own function, or another mod's in front of
            // it (`hold`), called as the game's own reading does for the same
            // pad.
            at => unsafe { std::mem::transmute::<usize, Stick>(at)(one, x, y) },
        }
    }
}

/// Behind the game's reading of the keyboards.
unsafe extern "system" fn keys() {
    crate::pause::wait_here();
    // SAFETY: the function as it was; then the table it has just filled, on
    // the thread that does.
    unsafe {
        std::mem::transmute::<usize, ReadKeys>(READS_KEYS.load(Ordering::Acquire))();
        let image = IMAGE.load(Ordering::Acquire);
        let holds = ((image + KEY_TABLE) as *const u32).read() & 1;
        let table = (image + KEY_TABLES + holds as usize * 256) as *mut [u8; 256];
        let _ = std::panic::catch_unwind(|| {
            let mut now = table.read();
            if !crate::built_in() && crate::input::between_keys(&mut now) {
                table.write(now);
            }
        });
    }
}

/// What lies where one of the game's functions begins.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Begins {
    /// Its own code.
    Itself,
    /// A jump to somebody else's in its place.
    Elsewhere(usize),
    /// Something the mod does not know.
    Unknown,
}

/// What the `bytes` at `at` are, the game's own being `own`; `word` reads the
/// eight at an address. (Without `own` only who is in front is told.)
fn begins(at: usize, bytes: &[u8; 12], own: &[u8], word: impl Fn(usize) -> Option<u64>) -> Begins {
    if !own.is_empty() && bytes.starts_with(own) {
        return Begins::Itself;
    }
    let far = |i: usize| {
        let far = i32::from_le_bytes([bytes[i], bytes[i + 1], bytes[i + 2], bytes[i + 3]]);
        (at + i + 4).wrapping_add_signed(far as isize)
    };
    let to = match bytes {
        // jmp there
        [0xe9, ..] => Some(far(1)),
        // jmp [there]
        [0xff, 0x25, ..] => word(far(2)).map(|to| to as usize),
        // mov rax, there; jmp rax
        [0x48, 0xb8, to @ .., 0xff, 0xe0] => {
            let to: [u8; 8] = *to;
            Some(u64::from_le_bytes(to) as usize)
        }
        _ => None,
    };
    to.map_or(Begins::Unknown, Begins::Elsewhere)
}

/// What is at `at`, and its bytes.
pub(crate) fn look(at: usize, own: &[u8]) -> (Begins, [u8; 12]) {
    let mut bytes = [0u8; 12];
    if !read_into(at, &mut bytes) {
        return (Begins::Unknown, bytes);
    }
    let is = match begins(at, &bytes, own, read_u64) {
        Begins::Elsewhere(to) if !executable(to) => Begins::Unknown,
        is => is,
    };
    (is, bytes)
}

/// Whether somebody else's code is in front of the function at `at`: a jump
/// to code that is there.
pub(crate) fn elsewhere(at: usize) -> bool {
    matches!(look(at, &[]).0, Begins::Elsewhere(_))
}

/// Puts `ours` in front of the function at `at`, and what was there in `was`.
fn stand_before(at: usize, ours: usize, was: &AtomicUsize) -> Result<(), &'static str> {
    let page = crate::hook::page_near(at).ok_or("no room near it")?;
    let mut code = Vec::with_capacity(48);
    code.extend(crate::hook::jump_to(ours));
    code.extend([0xcc, 0xcc]);
    match look(at, &BEGIN).0 {
        Begins::Elsewhere(to) => was.store(to, Ordering::Release),
        Begins::Itself => {
            was.store(page + code.len(), Ordering::Release);
            code.extend(BEGIN);
            code.extend(crate::hook::jump_to(at + BEGIN.len()));
        }
        _ => return Err("its code is another"),
    }
    // SAFETY: the page is ours, read-write-execute, and large enough.
    unsafe { std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len()) };
    let far = i32::try_from(page as i64 - (at as i64 + 5)).map_err(|_| "too far")?;
    let mut eight = [0u8; 8];
    if !at.is_multiple_of(8) || !read_into(at, &mut eight) {
        return Err("its code is not readable");
    }
    // (The game runs: all of it at once, and only the jump is another.)
    eight[0] = 0xe9;
    eight[1..5].copy_from_slice(&far.to_le_bytes());
    let mut old = 0u32;
    // SAFETY: the function's first bytes, looked at above, on their own
    // eight; writable for the write, then as they were.
    unsafe {
        if VirtualProtect(at as *const c_void, 8, PAGE_EXECUTE_READWRITE, &mut old) == 0 {
            return Err("it could not be made writable");
        }
        (*(at as *const AtomicU64)).store(u64::from_le_bytes(eight), Ordering::Release);
        VirtualProtect(at as *const c_void, 8, old, &mut old);
        FlushInstructionCache(GetCurrentProcess(), at as *const c_void, 8);
    }
    Ok(())
}

/// The game's pad and keys, held while the list is open: what of them could
/// not be is told.
fn hold(image: usize) -> Result<(), String> {
    let mut known = true;
    for (at, puts) in PUT_STICKS.into_iter().zip(&PUTS_STICK) {
        let (is, bytes) = look(image + at, &STICK_BEGIN);
        if is != Begins::Itself {
            tracing::info!(
                ?is,
                at = format_args!("{at:#x}"),
                bytes = format_args!("{bytes:02x?}"),
                "another mod or the port has changed how a stick is read"
            );
        }
        known &= is != Begins::Unknown;
        let calls = if is == Begins::Unknown { 0 } else { image + at };
        puts.store(calls, Ordering::Release);
    }
    // (Changed in a way not known: other code of the game's tells the build.)
    if !known && !crate::straight::can() {
        return Err("the game is another build".into());
    }
    if read_u32(image + KEY_TABLE).is_none_or(|holds| holds > 1) {
        return Err("the game's keys are another build's".into());
    }
    IMAGE.store(image, Ordering::Release);
    // (Each for itself: either brings the mod onto the game's thread.)
    let mut not = Vec::new();
    for (name, at, ours, was) in [
        ("pad", READ_PAD, pad as *const () as usize, &READS_PAD),
        ("keys", READ_KEYS, keys as *const () as usize, &READS_KEYS),
    ] {
        if let Err(why) = stand_before(image + at, ours, was) {
            let bytes = look(image + at, &BEGIN).1;
            not.push(format!("the {name}, {why} ({at:#x}: {bytes:02x?})"));
        }
    }
    if not.is_empty() {
        Ok(())
    } else {
        Err(not.join("; "))
    }
}

/// Comes back once the game has begun, that is, once whatever made the
/// program has put its own reading of the pad there: before, it looks
/// whether the game is as it was, and does not start it if not. Some never
/// put anything there: there it has begun once the game filled its own list
/// (empty in its file), and a little later, for those that do so late.
fn begun(image: usize) {
    /// So long that takes at the most, and so long the rest of it.
    const AT_MOST: Duration = Duration::from_secs(180);
    const REST: Duration = Duration::from_secs(3);
    const LATE: Duration = Duration::from_secs(15);
    let mut runs: Option<Instant> = None;
    let since = Instant::now();
    #[cfg(feature = "pilot")]
    if as_native() {
        std::thread::sleep(REST);
        return;
    }
    while look(image + READ_KEYS, &BEGIN).0 == Begins::Itself && since.elapsed() < AT_MOST {
        let mut bytes = [0u8; ROWS * ROW];
        if runs.is_none() && read_into(image + LIST, &mut bytes) && rows(&bytes).is_some() {
            runs = Some(Instant::now());
        }
        if runs.is_some_and(|at| at.elapsed() >= LATE) {
            break;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    tracing::info!(
        seconds = since.elapsed().as_secs(),
        list = runs.is_some(),
        "the game has begun"
    );
    std::thread::sleep(REST);
}

/// What another mod may have done by now, for a test of it (the pilot's
/// `LOCAL_ACHIEVEMENTS_TRY=sticks`): its own code is in front of the two
/// that put a stick into a pad.
#[cfg(feature = "pilot")]
fn others(image: usize) -> Option<()> {
    let asked = std::env::var("LOCAL_ACHIEVEMENTS_TRY").unwrap_or_default();
    if asked == "sticks" {
        for at in PUT_STICKS.map(|at| image + at) {
            let page = crate::hook::page_near(at)?;
            let mut code = STICK_BEGIN.to_vec();
            code.extend(crate::hook::jump_to(at + STICK_BEGIN.len()));
            let far = i32::try_from(page as i64 - (at as i64 + 5)).ok()?;
            let mut eight = read_u64(at)?.to_le_bytes();
            eight[0] = 0xe9;
            eight[1..5].copy_from_slice(&far.to_le_bytes());
            let mut old = 0;
            // SAFETY: as in `stand_before`.
            unsafe {
                std::ptr::copy_nonoverlapping(code.as_ptr(), page as *mut u8, code.len());
                VirtualProtect(at as *const c_void, 8, PAGE_EXECUTE_READWRITE, &mut old);
                (*(at as *const AtomicU64)).store(u64::from_le_bytes(eight), Ordering::Release);
                VirtualProtect(at as *const c_void, 8, old, &mut old);
            }
        }
    }
    Some(())
}

/// Waits until the game (its image holds `stub`) has begun, then follows its
/// list of achievements and holds its input.
pub fn begin(stub: usize) {
    let Some(image) = image_of(stub) else {
        return;
    };
    tracing::info!("the game is a program of its own here");
    begun(image);
    #[cfg(feature = "pilot")]
    others(image);
    match hold(image) {
        Ok(()) => tracing::info!("the game's pad and keys are held while the list is open"),
        Err(why) => {
            tracing::warn!("the game's input is not held while the list is open: {why}");
        }
    }
    std::thread::spawn(move || follow(image));
}

#[cfg(test)]
mod tests {
    use super::*;

    fn list(percent: impl Fn(usize) -> u32) -> Vec<u8> {
        let mut bytes = vec![0u8; ROWS * ROW];
        for row in 0..ROWS {
            let number = if row == 0 { WHOLE } else { row as u32 };
            for (at, v) in [(0xc, row as u32), (0x10, number), (0x14, percent(row))] {
                bytes[row * ROW + at..row * ROW + at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        bytes
    }

    #[test]
    fn the_games_list_is_read() {
        let all = rows(&list(|row| row as u32)).unwrap();
        assert_eq!(all.len(), ROWS);
        assert_eq!((all[&WHOLE], all[&1], all[&54]), (0, 1, 54));
        // Not filled yet, another build's, or more than a percent.
        assert_eq!(rows(&vec![0; ROWS * ROW]), None);
        assert_eq!(rows(&list(|_| 101)), None);
        assert_eq!(rows(&[0; 8]), None);
    }

    #[test]
    fn only_what_went_up_is_told() {
        let of = |all: &[(u32, u8)]| all.iter().copied().collect::<BTreeMap<_, _>>();
        let mut was = BTreeMap::new();
        assert!(went_up(&mut was, &of(&[(1, 0), (2, 0)])).is_empty());
        assert_eq!(went_up(&mut was, &of(&[(1, 40), (2, 0)])), of(&[(1, 40)]));
        assert!(went_up(&mut was, &of(&[(1, 40), (2, 0)])).is_empty());
        // Another save, then further on in it.
        assert!(went_up(&mut was, &of(&[(1, 10), (2, 0)])).is_empty());
        let up = went_up(&mut was, &of(&[(1, 20), (2, 100)]));
        assert_eq!(up, of(&[(1, 20), (2, 100)]));
    }

    #[test]
    fn who_reads_the_pad_is_seen() {
        let is = |bytes: &[u8; 12]| {
            begins(0x1000, bytes, &BEGIN, |at| {
                (at == 0x1106).then_some(0x7ff0_1234_5678)
            })
        };
        assert_eq!(is(&BEGIN), Begins::Itself);
        let mut jump = BEGIN;
        jump[..5].copy_from_slice(&[0xe9, 0xfb, 0x0f, 0, 0]);
        assert_eq!(is(&jump), Begins::Elsewhere(0x2000));
        jump[1..5].copy_from_slice(&(-0x805i32).to_le_bytes());
        assert_eq!(is(&jump), Begins::Elsewhere(0x800));
        assert_eq!(is(&[0x90; 12]), Begins::Unknown);
        // Through a word, and by a register.
        jump[..6].copy_from_slice(&[0xff, 0x25, 0, 1, 0, 0]);
        assert_eq!(is(&jump), Begins::Elsewhere(0x7ff0_1234_5678));
        jump[2] = 8;
        assert_eq!(is(&jump), Begins::Unknown);
        let far = [
            0x48, 0xb8, 0x78, 0x56, 0x34, 0x12, 0xf0, 0x7f, 0, 0, 0xff, 0xe0,
        ];
        assert_eq!(is(&far), Begins::Elsewhere(0x7ff0_1234_5678));
    }

    static WAS: AtomicUsize = AtomicUsize::new(0);
    static CALLED: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

    fn called(who: u8) {
        CALLED.lock().unwrap().push(who);
    }

    unsafe extern "system" fn ours() {
        called(b'o');
        // SAFETY: what `stand_before` found there.
        unsafe { std::mem::transmute::<usize, ReadKeys>(WAS.load(Ordering::Acquire))() };
    }

    unsafe extern "system" fn ports() {
        called(b'p');
    }

    static MODS_WAS: AtomicUsize = AtomicUsize::new(0);

    unsafe extern "system" fn mods() {
        called(b'm');
        // SAFETY: what the test put there.
        unsafe { std::mem::transmute::<usize, ReadKeys>(MODS_WAS.load(Ordering::Acquire))() };
    }

    /// The reading of the pad as others leave it: the port's jump of five
    /// bytes (what is after it is filled up), or a mod's of fourteen over
    /// that, which are the jump and, right behind it, where it goes. Ours is
    /// in front of either, all of them are called, and what is after the
    /// first five bytes stays as it was: some mods look at it.
    #[test]
    fn every_mod_in_front_of_the_pad_is_still_called() {
        for mod_too in [false, true] {
            let at = crate::hook::page_near(called as *const () as usize).unwrap();
            let (relay, mut code) = (at + 0x100, [0xccu8; 32]);
            code[0] = 0xe9;
            code[1..5].copy_from_slice(&(0x100i32 - 5).to_le_bytes());
            let to_ports = crate::hook::jump_to(ports as *const () as usize);
            if mod_too {
                MODS_WAS.store(relay, Ordering::Release);
                code[..14].copy_from_slice(&crate::hook::jump_to(mods as *const () as usize));
                assert_eq!(code[..6], [0xff, 0x25, 0, 0, 0, 0]);
            }
            // SAFETY: a page of ours, just made, writable and executable.
            unsafe {
                std::ptr::copy_nonoverlapping(code.as_ptr(), at as *mut u8, code.len());
                std::ptr::copy_nonoverlapping(to_ports.as_ptr(), relay as *mut u8, 14);
            }
            assert!(elsewhere(at));
            stand_before(at, ours as *const () as usize, &WAS).unwrap();
            let mut now = [0u8; 32];
            assert!(read_into(at, &mut now));
            assert_eq!((now[0], &now[5..]), (0xe9, &code[5..]));
            CALLED.lock().unwrap().clear();
            // SAFETY: the jumps made above, to functions of this test.
            unsafe { std::mem::transmute::<usize, ReadKeys>(at)() };
            let all: &[u8] = if mod_too { b"omp" } else { b"op" };
            assert_eq!(*CALLED.lock().unwrap(), all);
        }
    }

    /// The sticks' functions: as they are, and with another mod's in front.
    #[test]
    fn a_stick_changed_by_another_mod_is_still_known() {
        let is = |bytes: &[u8; 12]| begins(0x1000, bytes, &STICK_BEGIN, |_| None);
        let own = [
            0x56, 0x48, 0x83, 0xec, 0x60, 0xc5, 0x78, 0x29, 0x44, 0x24, 0x50, 0xc5,
        ];
        assert_eq!(is(&own), Begins::Itself);
        let mut jump = own;
        jump[..5].copy_from_slice(&[0xe9, 0xfb, 0x0f, 0, 0]);
        assert_eq!(is(&jump), Begins::Elsewhere(0x2000));
        assert_eq!(is(&[0xcc; 12]), Begins::Unknown);
    }

    /// A pad as the game leaves it: it was there the frame before as well,
    /// which the bytes next to `THERE` say (issue 13: all four were read as
    /// one, and no pad was ever held). While that is so nothing of it reaches
    /// the game.
    #[test]
    fn a_pad_that_is_there_is_held() {
        let mut one = [0u32; 0x500 / 4];
        let at = one.as_mut_ptr().cast::<u8>();
        let set = |i: usize, v: u32| unsafe { at.add(i).cast::<u32>().write(v) };
        // (Zero below zero is zero.)
        let get = |i: usize| unsafe { at.add(i).cast::<u32>().read() } & !(1 << 31);
        let pressed = |there: u32| {
            set(THERE, there);
            for i in [READ, BUTTONS] {
                set(i, 1 << 6);
            }
            set(PRESSED + 6 * 4, 1.0f32.to_bits());
            for i in 0..4 {
                set(STICKS + i * 4, 1.0f32.to_bits());
                set(MOVED + i * 4, 1.0f32.to_bits());
            }
            // SAFETY: as long as one of the game's.
            unsafe { between(at) };
            [
                READ,
                BUTTONS,
                PRESSED + 6 * 4,
                STICKS,
                STICKS + 12,
                MOVED,
                MOVED + 12,
            ]
            .map(get)
        };
        let all = |v: u32, f: u32| [v, v, f, f, f, f, f];
        let rest = 1.0f32.to_bits();
        // Nothing holds it.
        assert_eq!(pressed(0x01_0101), all(1 << 6, rest));
        crate::input::held_for_tests(true);
        // Come just now, there for longer, and none at all.
        assert_eq!(pressed(0x01_0001), all(0, 0));
        assert_eq!(pressed(0x01_0101), all(0, 0));
        assert_eq!(pressed(0x01_0100), all(1 << 6, rest));
        crate::input::held_for_tests(false);
    }

    /// Every button has its number, and none has another's.
    #[test]
    fn the_buttons_are_the_games() {
        assert_eq!(told(0), 0);
        assert_eq!(told(1 << 6), 0x4);
        assert_eq!(told(0xfffc), 0x3fff);
        for (bit, _) in crate::input::BUTTONS.map(|b| (b.1, b.0)) {
            assert_eq!(NUMBERS.iter().filter(|b| b.0 == bit).count(), 1, "{bit:#x}");
        }
    }
}
