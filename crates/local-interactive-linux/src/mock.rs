//! A host for the tests, on Windows: this process is the game, with an
//! image of its own that has what the mod reads of it, and a picture of
//! 1920 by 1080 that the mod draws over.

use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Mutex, Once, PoisonError};

use windows_sys::Win32::System::Diagnostics::Debug::{
    AddVectoredExceptionHandler, EXCEPTION_POINTERS, ReadProcessMemory, WriteProcessMemory,
};
use windows_sys::Win32::System::Memory::{
    MEM_COMMIT, MEM_RESERVE, MEMORY_BASIC_INFORMATION, PAGE_READWRITE, VirtualAlloc, VirtualQuery,
};
use windows_sys::Win32::System::Threading::GetCurrentProcess;

use crate::abi::{Callbacks, Host, Overlay, Pad, Region, Text};

pub const WIDE: usize = 1920;
pub const HIGH: usize = 1080;
const IMAGE: usize = 0xb06_d000;

fn lock<T>(m: &'static Mutex<T>) -> std::sync::MutexGuard<'static, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

static BASE: AtomicUsize = AtomicUsize::new(0);
static LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static BLOCKED: AtomicU32 = AtomicU32::new(0);
static FOCUS: AtomicBool = AtomicBool::new(false);
static CURSOR: AtomicBool = AtomicBool::new(false);
static WANTS_TEXT: AtomicBool = AtomicBool::new(false);
static TYPED: Mutex<Vec<u32>> = Mutex::new(Vec::new());
static POINTER: Mutex<(f32, f32)> = Mutex::new((400.0, 300.0));
static PAD: Mutex<Option<Pad>> = Mutex::new(None);
static PLAYED: Mutex<Vec<(u32, u16, usize)>> = Mutex::new(Vec::new());
/// What the game was called for, and the destination it has.
static CALLS: Mutex<Vec<(usize, Vec<u64>)>> = Mutex::new(Vec::new());
static PLACE: AtomicU64 = AtomicU64::new(0);

unsafe extern "C" fn log(_: usize, level: u8, line: Text) {
    assert!(level <= 3);
    lock(&LOG).push(unsafe { line.read() });
}

unsafe extern "C" fn read(at: usize, to: *mut u8, len: usize) -> bool {
    let mut got = 0;
    let me = unsafe { GetCurrentProcess() };
    let ok = unsafe { ReadProcessMemory(me, at as *const _, to.cast(), len, &mut got) };
    ok != 0 && got == len
}

unsafe extern "C" fn query(_: usize, at: usize, out: *mut Region) -> bool {
    assert_eq!(unsafe { (*out).size }, 48);
    let mut i: MEMORY_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    if unsafe { VirtualQuery(at as *const _, &mut i, size_of_val(&i)) } == 0 {
        return false;
    }
    let r = Region {
        size: 48,
        owner: 1,
        base: i.BaseAddress as usize,
        allocation_base: i.AllocationBase as usize,
        region_size: i.RegionSize as u64,
        state: i.State,
        protect: i.Protect,
        allocation_protect: i.AllocationProtect,
        kind: i.Type,
    };
    unsafe { out.write(r) };
    true
}

unsafe extern "C" fn write_there(at: usize, from: *const u8, len: usize) -> bool {
    let mut got = 0;
    let me = unsafe { GetCurrentProcess() };
    let ok = unsafe { WriteProcessMemory(me, at as *const _, from.cast(), len, &mut got) };
    ok != 0 && got == len
}

/// Every call faults, as where the game is not as we know it.
static FAILS: AtomicBool = AtomicBool::new(false);

/// Calls what is there, as PengVIn does: whole numbers only.
unsafe extern "C" fn call_win64(
    at: usize,
    arguments: *const u64,
    n: usize,
    returned: *mut u64,
    signal: *mut u32,
) -> bool {
    assert!((1..=8).contains(&n));
    if FAILS.load(Ordering::Relaxed) {
        unsafe { *signal = 11 };
        return false;
    }
    let mut with = [0u64; 4];
    for (i, w) in with.iter_mut().enumerate().take(n) {
        *w = unsafe { *arguments.add(i) };
    }
    unsafe {
        let f: extern "win64" fn(u64, u64, u64, u64) -> u64 = std::mem::transmute(at);
        *returned = f(with[0], with[1], with[2], with[3]);
        *signal = 0;
    }
    true
}

/// The game's image cannot be run here: whoever calls a function in it gets
/// here, with the numbers it was called with where Windows' compilers put
/// them, and goes on as if it had come back from it.
unsafe extern "system" fn called(info: *mut EXCEPTION_POINTERS) -> i32 {
    const RUN: usize = 8;
    let (record, c) = unsafe { (&*(*info).ExceptionRecord, &mut *(*info).ContextRecord) };
    let base = BASE.load(Ordering::Relaxed);
    let at = (c.Rip as usize).wrapping_sub(base);
    let run = record.ExceptionCode as u32 == 0xc000_0005 && record.ExceptionInformation[0] == RUN;
    if !run || at >= IMAGE {
        return 0;
    }
    let xmm = unsafe { c.Anonymous.Anonymous };
    let floats = [xmm.Xmm0, xmm.Xmm1, xmm.Xmm2, xmm.Xmm3].map(|x| f32::from_bits(x.Low as u32));
    c.Rax = unsafe { crate::mock::game::does(at, [c.Rcx, c.Rdx, c.R8, c.R9], floats) };
    c.Rip = unsafe { *(c.Rsp as *const u64) };
    c.Rsp += 8;
    -1
}

/// What the game's functions do that the mod calls.
mod game {
    use super::*;

    pub const ARROWS: usize = 0x914_b7e0;
    pub const ARROW: usize = 0x150;
    /// A yellow loot box beside the player, and where it is.
    pub const THE_BOX: u64 = 0x100;
    pub const BOX_AT: [f32; 3] = [-3880.0, 4690.0, 5.0];
    const PLAYER: u64 = 7;

    pub static DRIVES: AtomicBool = AtomicBool::new(false);
    pub static EMPTIED: AtomicBool = AtomicBool::new(false);
    pub static ME: Mutex<[f32; 3]> = Mutex::new([-3879.0, 4690.0, 5.0]);
    /// The game's own functions called: with which numbers of both kinds.
    #[allow(clippy::type_complexity)]
    pub static OWN: Mutex<Vec<(usize, [u64; 4], [f32; 4])>> = Mutex::new(Vec::new());

    fn two(a: f32, b: f32) -> u64 {
        u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32
    }
    fn one(bits: u64) -> f32 {
        f32::from_bits(bits as u32)
    }

    pub unsafe fn does(at: usize, with: [u64; 4], floats: [f32; 4]) -> u64 {
        let own = [
            0x39f_9760, 0x39f_9e60, 0x39f_4780, 0x39f_4620, 0x39f_a040, 0xd7_8c40, 0x2a_6520,
            0x2a7_80e0, 0x4b40, 0x4d9_dab0,
        ];
        if own.contains(&at) {
            lock(&OWN).push((at, with, floats));
            return unsafe { one_of_its_own(at, with) };
        }
        // (What a script hands over: its arguments, where the answer goes,
        // how many arguments there are.)
        let call = with[0] as *const u64;
        let (given, answer) = unsafe { (*call as *const u64, *call.add(1) as *mut u64) };
        let count = unsafe { *call.add(2) } as u32 as usize;
        let given: Vec<u64> = (0..count).map(|i| unsafe { *given.add(i) }).collect();
        lock(&CALLS).push((at, given.clone()));
        let out = unsafe { for_a_script(at, &given) };
        for (i, v) in out.into_iter().enumerate() {
            unsafe { *answer.add(i) = v };
        }
        0
    }

    unsafe fn one_of_its_own(at: usize, with: [u64; 4]) -> u64 {
        match at {
            // An arrow is made: the next that is free.
            0x39f_9760 => {
                let place: [f32; 3] = unsafe { *((with[0] + 0x40) as *const [f32; 3]) };
                let base = BASE.load(Ordering::Relaxed) + ARROWS;
                let slot = |n: u64| base + n as usize * ARROW;
                let free = (0..128).find(|&n| unsafe { *(slot(n) as *const u64) } == 0);
                let n = free.unwrap();
                unsafe {
                    *(slot(n) as *mut u64) = 1;
                    *((slot(n) + 0x120) as *mut [f32; 3]) = place;
                }
                n
            }
            0x39f_4620 => {
                let slot = BASE.load(Ordering::Relaxed) + ARROWS + with[0] as u32 as usize * ARROW;
                unsafe { *(slot as *mut u64) = 0 };
                0
            }
            // The things around: one.
            0xd7_8c40 => {
                unsafe {
                    *(with[0] as *mut u64) = THE_BOX;
                    *((with[0] + 0x8000) as *mut u32) = 1;
                }
                0
            }
            0x2a_6520 => {
                unsafe { *(with[1] as *mut [u64; 2]) = [with[0], 0] };
                0
            }
            // Another way is asked for: the game keeps with what.
            0x2a7_80e0 => {
                let kinds = unsafe { *((with[1] + 0x24) as *const u32) };
                lock(&WAY).as_ref().unwrap().kinds(kinds);
                0
            }
            _ => 0,
        }
    }

    unsafe fn for_a_script(at: usize, with: &[u64]) -> [u64; 4] {
        let yes = |yes: bool| [u64::from(yes), 0, 0, 0];
        match at {
            0x44c_3730 => {
                PLACE.store(with[0] | with[1] << 32, Ordering::Relaxed);
                [0; 4]
            }
            0x44b_e440 => [PLACE.load(Ordering::Relaxed), 0, 0, 0],
            0x450_13e0 => [PLAYER, 0, 0, 0],
            0x4bf_5050 if DRIVES.load(Ordering::Relaxed) => [9, 0, 0, 0],
            0x4a8_5110 => {
                assert_eq!(with, [9, 0, u64::from(u32::MAX)]);
                [PLAYER, 0, 0, 0]
            }
            0x3c0_9d00 => {
                let p = if with[0] == THE_BOX {
                    BOX_AT
                } else {
                    *lock(&ME)
                };
                [two(p[0], p[1]), two(p[2], 0.0), 0, 0]
            }
            0x3c0_a900 => [two(10.0, 0.0), 0, 0, 0],
            // Level ground at 5.
            0x3e8_5910 if one(with[1]) > 5.0 => {
                unsafe {
                    *(with[2] as *mut f32) = 5.0;
                    *(with[3] as *mut [f32; 3]) = [0.0, 0.0, 1.0];
                }
                yes(true)
            }
            0x3c0_a460 => [0x1bee_d6ba_c032_3ac3, 0, 0, 0],
            0x3c0_de70 => yes(EMPTIED.load(Ordering::Relaxed)),
            0x3c1_36d0 => {
                *lock(&ME) = [one(with[2]), one(with[2] >> 32), one(with[3])];
                [0; 4]
            }
            // Hers: one gym's membership. None of his things are there.
            0x3e8_a450 => yes(with[0] == 0xc000_0002),
            0x3e8_a820 => {
                assert_eq!((with[0], with.len()), (0xc000_0002, 3));
                yes(with[1] == u64::from(larp_achievements::memberships()[0]))
            }
            // A way, the thing, the player and the ground are there.
            0x3c0_d490 | 0x3c0_7510 | 0x450_3310 | 0x3c0_ce60 | 0x446_2e00 => yes(true),
            _ => [0; 4],
        }
    }

    /// The game's way to the destination: straight on to the east, with a
    /// turn to the left on it.
    pub struct Way(usize);
    pub static WAY: Mutex<Option<Way>> = Mutex::new(None);

    impl Way {
        const LEADS_TO: usize = 0x2_f990;

        pub fn made() {
            let big: &'static mut [u64] = vec![0u64; 0x6_0000 / 8].leak();
            let at = big.as_mut_ptr() as usize;
            let put = |to: usize, bytes: &[u8]| unsafe {
                std::ptr::copy_nonoverlapping(bytes.as_ptr(), (at + to) as *mut u8, bytes.len());
            };
            put(0x10, &30u32.to_le_bytes());
            for i in 0..30usize {
                for (n, v) in [-3879.0 + i as f32 * 10.0, 4690.0, 5.0].iter().enumerate() {
                    put(0xa0 + i * 16 + n * 4, &v.to_le_bytes());
                }
            }
            let turns: &'static [u32; 4] = Box::leak(Box::new([3, 1, 2, 2]));
            put(0x84, &1u32.to_le_bytes());
            put(0x88, &(turns.as_ptr() as u64).to_le_bytes());
            // It leads to an icon; one-way roads as they go, motorways too.
            let icon: &'static [u32; 8] = Box::leak(Box::new([0, 0, 0, 0, 0, 0, 77, 0]));
            put(Way::LEADS_TO, &[4]);
            put(Way::LEADS_TO + 0x34, &2u32.to_le_bytes());
            put(Way::LEADS_TO + 0x40, &1u32.to_le_bytes());
            put(Way::LEADS_TO + 0x70, &(icon.as_ptr() as u64).to_le_bytes());
            let base = BASE.load(Ordering::Relaxed);
            write(0x7bc_7e88, &(base + 0x745_7d40).to_le_bytes());
            write(0x745_7d40 + 0x30, &at.to_le_bytes());
            *lock(&WAY) = Some(Way(at));
        }
        pub fn kinds(&self, kinds: u32) {
            unsafe { *((self.0 + Way::LEADS_TO + 0x40) as *mut u32) = kinds };
        }
    }
}

unsafe extern "C" fn focus(_: usize, on: bool) -> bool {
    FOCUS.store(on, Ordering::Relaxed);
    true
}
unsafe extern "C" fn block_title(_: usize, mask: u32) {
    BLOCKED.fetch_or(mask, Ordering::Relaxed);
}
unsafe extern "C" fn pad_state(slot: u32, out: *mut Pad) -> bool {
    match (*lock(&PAD)).filter(|_| slot == 1) {
        Some(p) => {
            unsafe { out.write(p) };
            true
        }
        None => false,
    }
}
unsafe extern "C" fn pad_vendor(_: u32) -> u8 {
    2
}
unsafe extern "C" fn pointer_pos(x: *mut f32, y: *mut f32) -> bool {
    let at = *lock(&POINTER);
    unsafe { (*x, *y) = at };
    true
}
unsafe extern "C" fn set_cursor_visible(_: usize, on: bool) {
    CURSOR.store(on, Ordering::Relaxed);
}
unsafe extern "C" fn window_focused() -> bool {
    true
}
unsafe extern "C" fn set_want_text(_: usize, on: bool) {
    WANTS_TEXT.store(on, Ordering::Relaxed);
}
unsafe extern "C" fn drain_typed(_: usize, out: *mut u32, cap: usize) -> usize {
    let mut all = lock(&TYPED);
    let n = all.len().min(cap);
    for (i, ch) in all.drain(..n).enumerate() {
        unsafe { *out.add(i) = ch };
    }
    n
}
unsafe extern "C" fn play_pcm(
    _: usize,
    slot: u32,
    rate: u32,
    channels: u16,
    all: *const f32,
    n: usize,
    gain: f32,
) -> bool {
    assert!(slot < 8 && gain == 1.0 && !all.is_null());
    let all = unsafe { std::slice::from_raw_parts(all, n) };
    assert!(all.iter().all(|v| v.abs() <= 1.0));
    lock(&PLAYED).push((rate, channels, n));
    true
}

fn host() -> Host {
    static DATA: Mutex<Option<&'static str>> = Mutex::new(None);
    let data = *lock(&DATA).get_or_insert_with(|| {
        let exe = std::env::current_exe().unwrap();
        let dir = exe.with_file_name(format!("li-mock-{}", std::process::id()));
        String::leak(dir.to_string_lossy().into_owned())
    });
    // SAFETY: numbers, and functions that are none.
    let mut h: Host = unsafe { std::mem::zeroed() };
    h.abi_version = 1;
    h.size = size_of::<Host>() as u32;
    h.title_base = BASE.load(Ordering::Relaxed);
    h.title_image_size = IMAGE as u32;
    h.title_timestamp = 0x6af7_83d4;
    h.mod_id = Text::of("local-interactive");
    h.data_dir = Text::of(data);
    h.log = Some(log);
    h.memory.read = Some(read);
    h.memory.write = Some(write_there);
    h.memory.call_win64 = Some(call_win64);
    h.input.focus = Some(focus);
    h.input.block_title = Some(block_title);
    h.input.pad_state = Some(pad_state);
    h.input.pad_vendor = Some(pad_vendor);
    h.input.pointer_pos = Some(pointer_pos);
    h.input.set_cursor_visible = Some(set_cursor_visible);
    h.input.window_focused = Some(window_focused);
    h.input_ext.set_want_text = Some(set_want_text);
    h.input_ext.drain_typed = Some(drain_typed);
    h.audio.clip_play_pcm = Some(play_pcm);
    h.regions.query = Some(query);
    h
}

/// This process has the host.
pub fn keep() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        // SAFETY: memory of its own, as large as the game's image; only what
        // is written to is there.
        let base = unsafe { VirtualAlloc(std::ptr::null(), IMAGE, MEM_RESERVE, PAGE_READWRITE) };
        assert!(!base.is_null());
        BASE.store(base as usize, Ordering::Relaxed);
        assert!(!unsafe { AddVectoredExceptionHandler(1, Some(called)) }.is_null());
        assert!(unsafe { crate::game::keep(&host()) });
    });
}

/// Writes into the game's image.
fn write(at: usize, bytes: &[u8]) {
    let to = BASE.load(Ordering::Relaxed) + at;
    // SAFETY: within the image; the pages are made if they are not there.
    unsafe {
        let made = VirtualAlloc(to as *const _, bytes.len(), MEM_COMMIT, PAGE_READWRITE);
        assert!(!made.is_null());
        std::ptr::copy_nonoverlapping(bytes.as_ptr(), to as *mut u8, bytes.len());
    }
}

// ------------------------------------------------------------ what it draws

struct Canvas {
    size: (usize, usize),
    rgba: Vec<u8>,
}
static CANVASES: Mutex<Vec<Option<Canvas>>> = Mutex::new(Vec::new());
static PICTURE: Mutex<Vec<[f32; 3]>> = Mutex::new(Vec::new());
static UPLOADED: AtomicUsize = AtomicUsize::new(0);

fn blend(at: usize, c: [f32; 3], a: f32) {
    let px = &mut lock(&PICTURE)[at];
    for (to, from) in px.iter_mut().zip(c) {
        *to = *to * (1.0 - a) + from * a;
    }
}

unsafe extern "C" fn rect(
    _: usize,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
    _: f32,
) {
    for y in y as usize..(y + h) as usize {
        for x in x as usize..(x + w) as usize {
            blend(y * WIDE + x, [r, g, b], a);
        }
    }
}
unsafe extern "C" fn canvas_create(_: usize, w: u32, h: u32) -> u32 {
    assert!((1..=8192).contains(&w) && (1..=8192).contains(&h));
    let size = (w as usize, h as usize);
    let mut all = lock(&CANVASES);
    all.push(Some(Canvas {
        size,
        rgba: vec![0; size.0 * size.1 * 4],
    }));
    all.len() as u32
}
unsafe extern "C" fn canvas_destroy(_: usize, id: u32) {
    assert!(lock(&CANVASES)[id as usize - 1].take().is_some());
}
unsafe extern "C" fn canvas_update_rect(
    _: usize,
    id: u32,
    x: u32,
    y: u32,
    w: u32,
    h: u32,
    rgba: *const u8,
    len: usize,
    stride: u32,
) -> i32 {
    let [x, y, w, h, stride] = [x, y, w, h, stride].map(|v| v as usize);
    let mut all = lock(&CANVASES);
    let c = all[id as usize - 1].as_mut().unwrap();
    assert!(w > 0 && h > 0 && x + w <= c.size.0 && y + h <= c.size.1);
    assert!(stride >= w * 4 && len >= (h - 1) * stride + w * 4);
    let from = unsafe { std::slice::from_raw_parts(rgba, len) };
    for row in 0..h {
        let to = ((y + row) * c.size.0 + x) * 4;
        c.rgba[to..to + w * 4].copy_from_slice(&from[row * stride..][..w * 4]);
    }
    UPLOADED.fetch_add(w * h, Ordering::Relaxed);
    1
}
unsafe extern "C" fn canvas_draw(
    _: usize,
    id: u32,
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    r: f32,
    g: f32,
    b: f32,
    a: f32,
) -> i32 {
    assert_eq!([r, g, b, a], [1.0; 4]);
    let all = lock(&CANVASES);
    let c = all[id as usize - 1].as_ref().unwrap();
    assert_eq!((w as usize, h as usize), c.size);
    let mut picture = lock(&PICTURE);
    for row in 0..c.size.1 {
        for col in 0..c.size.0 {
            let (px, py) = (x as i32 + col as i32, y as i32 + row as i32);
            if !(0..WIDE as i32).contains(&px) || !(0..HIGH as i32).contains(&py) {
                continue;
            }
            let from = &c.rgba[(row * c.size.0 + col) * 4..][..4];
            let a = f32::from(from[3]) / 255.0;
            let to = &mut picture[py as usize * WIDE + px as usize];
            for i in 0..3 {
                to[i] = to[i] * (1.0 - a) + f32::from(from[i]) / 255.0 * a;
            }
        }
    }
    1
}

/// A blue-green game, seen behind what the mod shows.
fn behind(at: usize) -> [f32; 3] {
    let (x, y) = ((at % WIDE) as f32, (at / WIDE) as f32);
    [
        0.1,
        0.25 + 0.3 * y / HIGH as f32,
        0.3 + 0.3 * x / WIDE as f32,
    ]
}

/// The host has the mod draw over a new frame; how many pixels of it are
/// not the game's.
fn draw(cb: &Callbacks) -> usize {
    *lock(&PICTURE) = (0..WIDE * HIGH).map(behind).collect();
    let mut o: Overlay = unsafe { std::mem::zeroed() };
    o.size = size_of::<Overlay>() as u32;
    (o.width, o.height) = (WIDE as f32, HIGH as f32);
    o.rect = Some(rect);
    o.canvas_create = Some(canvas_create);
    o.canvas_draw = Some(canvas_draw);
    o.canvas_destroy = Some(canvas_destroy);
    o.canvas_update_rect = Some(canvas_update_rect);
    unsafe { cb.overlay.unwrap()(cb.user, &o) };
    let picture = lock(&PICTURE);
    (picture.iter().enumerate())
        .filter(|(at, px)| **px != behind(*at))
        .count()
}

/// The frame as a BMP, where `LI_PICTURES` names a folder.
fn save(name: &str) {
    let Some(dir) = std::env::var_os("LI_PICTURES").map(std::path::PathBuf::from) else {
        return;
    };
    let mut out = b"BM".to_vec();
    out.extend(((54 + WIDE * HIGH * 3) as u32).to_le_bytes());
    out.extend([0; 4]);
    out.extend(54u32.to_le_bytes());
    out.extend(40u32.to_le_bytes());
    out.extend((WIDE as i32).to_le_bytes());
    out.extend((-(HIGH as i32)).to_le_bytes());
    out.extend([1, 0, 24, 0]);
    out.extend([0; 24]);
    for px in lock(&PICTURE).iter() {
        out.extend([px[2], px[1], px[0]].map(|v| (v * 255.0).round() as u8));
    }
    std::fs::write(dir.join(format!("{name}.bmp")), out).unwrap();
}

mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    const LIST: usize = 0x713_4028;
    /// A loot box far away, opened with no mod there.
    const OPENED: [f32; 3] = [-7019.0, 286.0, 10.0];

    /// The game's list of achievements, `percent` of the seventh done.
    fn list(percent: u32) {
        let mut bytes = vec![0u8; 55 * 0x28];
        for row in 0..55u32 {
            let number = if row == 0 { 1000 } else { row };
            let done = if row == 7 { percent } else { 0 };
            for (at, v) in [(0xc, row), (0x10, number), (0x14, done)] {
                let at = row as usize * 0x28 + at;
                bytes[at..at + 4].copy_from_slice(&v.to_le_bytes());
            }
        }
        write(LIST, &bytes);
    }

    /// All of the game's code, from its file: its first section.
    fn the_games_code(file: &[u8]) {
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let pe = word(0x3c);
        let first = pe + 24 + (word(pe + 20) & 0xffff);
        let (to, long, from) = (word(first + 12), word(first + 16), word(first + 20));
        write(to, &file[from..from + long]);
    }

    /// The camera, behind the player, who looks north.
    fn camera() {
        let [x, y, z] = *lock(&game::ME);
        let m = [
            1.0f32,
            0.0,
            0.0,
            0.0,
            0.0,
            0.0,
            1.0,
            0.0,
            0.0,
            -1.0,
            0.0,
            0.0,
            x,
            y - 3.0,
            z + 1.5,
            1.0,
        ];
        let bytes = |all: &[f32]| {
            all.iter()
                .flat_map(|v| v.to_le_bytes())
                .collect::<Vec<u8>>()
        };
        write(0xa21_0d10, &[0; 8]);
        write(0xa94_bbb0 + 0xc0, &bytes(&m));
        write(0xa94_bbb0 + 0x6d0, &bytes(&[0.1, 5000.0, 50.0, 1.78]));
    }

    struct Game {
        cb: Callbacks,
        began: Instant,
        frame: u32,
    }

    impl Game {
        /// A frame of the game's: its clocks go on, its scripts run.
        fn frame(&mut self) {
            let ms = 5000 + self.began.elapsed().as_millis() as u32;
            for at in crate::clocks::CLOCKS {
                write(at, &ms.to_le_bytes());
            }
            BLOCKED.store(0, Ordering::Relaxed);
            self.frame += 1;
            unsafe { self.cb.tick.unwrap()(self.cb.user, self.frame, 0.016, true) };
            std::thread::sleep(Duration::from_millis(10));
        }

        /// Frames until the mod shows as `is` has it (of all the pixels).
        fn until(&mut self, what: &str, is: impl Fn(usize) -> bool) -> usize {
            let since = Instant::now();
            loop {
                for _ in 0..8 {
                    self.frame();
                }
                let n = draw(&self.cb);
                if is(n) {
                    // (Whatever is painted yet, painted.)
                    for _ in 0..60 {
                        self.frame();
                    }
                    return draw(&self.cb);
                }
                assert!(
                    since.elapsed() < Duration::from_secs(40),
                    "{what}: {n} pixels; {:#?}",
                    lock(&LOG)
                );
            }
        }

        fn key(&mut self, vk: u8) -> [bool; 2] {
            let on_key = self.cb.on_key.unwrap();
            [true, false].map(|down| {
                let kept = unsafe { on_key(self.cb.user, vk, down, 0, 0) };
                for _ in 0..6 {
                    self.frame();
                }
                kept
            })
        }

        fn mouse(&mut self, at: (f32, f32), held: u8, wheel: i32) -> bool {
            *lock(&POINTER) = at;
            let kept = unsafe { self.cb.on_mouse.unwrap()(self.cb.user, held, 0, 0, wheel) };
            for _ in 0..6 {
                self.frame();
            }
            kept
        }

        fn pad(&mut self, buttons: u32) -> u32 {
            let mut p = Pad {
                buttons,
                ..Pad::default()
            };
            *lock(&PAD) = Some(p);
            let kept = unsafe { self.cb.on_gamepad.unwrap()(self.cb.user, 1, true, &mut p) };
            // (Another beside it, with nothing pressed, and one not there.)
            let mut other = Pad::default();
            for (slot, there) in [(0, true), (2, false)] {
                unsafe { self.cb.on_gamepad.unwrap()(self.cb.user, slot, there, &mut other) };
            }
            for _ in 0..10 {
                self.frame();
            }
            kept
        }
    }

    /// In a process of its own, as a game is: the tests beside it are of a
    /// mod with no game.
    #[test]
    fn it_runs_in_a_host() {
        by_itself("mock::tests::the_whole_mod");
    }

    /// What it has the game do; only where there is a game's file.
    #[test]
    fn it_asks_the_game() {
        by_itself("mock::tests::what_the_game_does_for_it");
    }

    fn by_itself(name: &str) {
        let me = std::env::current_exe().unwrap();
        let run = std::process::Command::new(me)
            .args([name, "--exact", "--ignored", "--nocapture"])
            .output()
            .unwrap();
        let said = String::from_utf8_lossy(&run.stdout).into_owned();
        let failed = String::from_utf8_lossy(&run.stderr).into_owned();
        assert!(
            run.status.success() && said.contains("1 passed"),
            "{said}{failed}"
        );
    }

    #[test]
    #[ignore = "run by it_runs_in_a_host"]
    fn the_whole_mod() {
        let big = WIDE * HIGH / 4;
        keep();
        let h = host();
        // One that is too old, or none, is refused.
        let mut cb: Callbacks = unsafe { std::mem::zeroed() };
        let mut old = h;
        old.size = 720;
        assert!(!unsafe { crate::pengvin_mod_entry(&old, &mut cb) });
        assert!(!unsafe { crate::pengvin_mod_entry(std::ptr::null(), &mut cb) });
        assert!(cb.tick.is_none());

        list(0);
        // The code of the game's that is known, where there is a game's file.
        let file = std::env::var_os("LOCAL_ACHIEVEMENTS_GAME").map(|p| std::fs::read(p).unwrap());
        if let Some(file) = &file {
            the_games_code(file);
        }
        assert!(unsafe { crate::pengvin_mod_entry(&h, &mut cb) });
        assert_eq!(cb.size, 64);
        let mut g = Game {
            cb,
            began: Instant::now(),
            frame: 0,
        };

        // The welcome window comes by itself, and has the keys.
        let n = g.until("the welcome window", |n| n > big / 2);
        save("1-welcome");
        println!("the welcome window: {n}");
        assert!(FOCUS.load(Ordering::Relaxed) && CURSOR.load(Ordering::Relaxed));
        assert!(WANTS_TEXT.load(Ordering::Relaxed));
        g.frame();
        assert_eq!(BLOCKED.load(Ordering::Relaxed), 1 | 4 | 8);
        assert_eq!(g.key(0x57), [true, true]);
        assert_eq!(g.pad(0), u32::MAX);
        let _ = g.key(0x1B);
        g.until("shut", |n| n < 1000);
        assert!(!FOCUS.load(Ordering::Relaxed) && !CURSOR.load(Ordering::Relaxed));
        g.frame();
        assert_eq!(BLOCKED.load(Ordering::Relaxed), 0);
        // The game has its keys and its pad again.
        assert_eq!(g.key(0x57), [false, false]);
        assert_eq!((g.pad(4), g.pad(0)), (0, 0));
        assert!(!g.mouse((500.0, 500.0), 1, 0));
        g.mouse((500.0, 500.0), 0, 0);

        // The page by its key.
        assert_eq!(g.key(0x76), [true, true]);
        let n = g.until("the page", |n| n > big);
        save("2-page");
        println!("the page: {n}");
        // The mouse over it, and its wheel.
        let before = lock(&PICTURE).clone();
        assert!(g.mouse((960.0, 540.0), 0, 0));
        for _ in 0..3 {
            assert!(g.mouse((960.0, 560.0), 0, -1));
        }
        for _ in 0..40 {
            g.frame();
        }
        draw(&g.cb);
        save("3-wheel");
        assert!(before != *lock(&PICTURE), "the wheel did nothing");
        // Its other pages, by the pad (the right shoulder).
        for i in 0..4 {
            assert_eq!(g.pad(2048), u32::MAX);
            g.pad(0);
            assert!(!CURSOR.load(Ordering::Relaxed), "the pointer is in a pad's way");
            for _ in 0..60 {
                g.frame();
            }
            draw(&g.cb);
            save(&format!("4-tab-{i}"));
        }
        // What is painted anew is told alone.
        UPLOADED.store(0, Ordering::Relaxed);
        g.mouse((700.0, 400.0), 0, 0);
        draw(&g.cb);
        println!("told anew: {}", UPLOADED.load(Ordering::Relaxed));
        assert_eq!(g.key(0x76), [true, true]);
        g.until("shut again", |n| n < 1000);

        // An achievement is got: a notice, with its sound.
        lock(&PLAYED).clear();
        list(100);
        let n = g.until("a notice", |n| n > 5000);
        save("5-notice");
        println!("the notice: {n}");
        let played = lock(&PLAYED).clone();
        println!("{played:?}");
        assert!(played.iter().any(|p| p.0 >= 8000 && p.1 == 1 && p.2 > 1000));
        g.until("the notice gone", |n| n == 0);

        // The destination, by the game's own function on its thread.
        if file.is_some() {
            assert!(crate::straight::can());
            crate::straight::want(Some((100.0, -250.5)));
            for _ in 0..30 {
                g.frame();
            }
            let calls = lock(&CALLS).clone();
            let set: Vec<_> = calls.iter().filter(|c| c.0 == 0x44c_3730).collect();
            assert_eq!(set.len(), 1, "asked again though it is there");
            assert_eq!(set[0].1[0], u64::from(100.0f32.to_bits()));
            assert_eq!(set[0].1[1], u64::from((-250.5f32).to_bits()));
            assert_eq!(calls.last().unwrap().0, 0x44b_e440);
        }

        unsafe { g.cb.shutdown.unwrap()(g.cb.user) };
        for line in lock(&LOG).iter() {
            println!("{line}");
        }
        let kept = crate::folder(unsafe { h.data_dir.read() }).unwrap();
        println!(
            "{:?}",
            std::fs::read_dir(&kept)
                .unwrap()
                .flatten()
                .map(|e| e.path())
                .collect::<Vec<_>>()
        );
        assert!(kept.join(crate::ONE_FILE).is_file());
        std::fs::remove_dir_all(kept).unwrap();
    }

    #[test]
    #[ignore = "run by it_asks_the_game"]
    fn what_the_game_does_for_it() {
        let Some(file) = std::env::var_os("LOCAL_ACHIEVEMENTS_GAME") else {
            return;
        };
        keep();
        let h = host();
        list(0);
        the_games_code(&std::fs::read(file).unwrap());
        // The minimap, how near it is; no arrow yet; what was opened before.
        let minimap: &'static mut [u64] = vec![0u64; 0x800].leak();
        let near: &'static mut [f32; 4] = Box::leak(Box::new([10.0; 4]));
        let near = near.as_mut_ptr();
        minimap[0x498 / 8] = near as u64;
        write(0x74f_c260, &(minimap.as_ptr() as u64).to_le_bytes());
        write(game::ARROWS, &[0; 128 * game::ARROW]);
        write(0x914_b3d0, &[0; 4]);
        write(0x914_b5d8, &[0; 4]);
        let mut row = 0x1bee_d6ba_c032_3ac3u64.to_le_bytes().to_vec();
        row.extend(OPENED.iter().flat_map(|v| v.to_le_bytes()));
        row.extend([1, 0, 0, 0]);
        let row: &'static [u8] = row.leak();
        let mut head = [1u32, 1].map(u32::to_le_bytes).concat();
        head.extend((row.as_ptr() as u64).to_le_bytes());
        write(0x76d_47d8, &head);
        game::Way::made();
        // An encounter that will not come again, and one that will.
        let mut group = vec![0x80u8; 16];
        (group[3], group[4]) = (0x33, 0x33);
        group.resize(0x110, 0);
        for (i, name, until) in [
            (3, 0xc9bd_000b_00ffu64, u32::MAX),
            (4, 0x8cb9_46ac_0204, 77),
        ] {
            group[16 + i * 16..][..8].copy_from_slice(&name.to_le_bytes());
            group[16 + i * 16 + 8..][..4].copy_from_slice(&until.to_le_bytes());
        }
        let group: &'static [u8] = group.leak();
        let mut head = [1u32, 2].map(u32::to_le_bytes).concat();
        head.extend((group.as_ptr() as u64).to_le_bytes());
        write(0x7bd_6130, &head);
        camera();

        let data = crate::folder(unsafe { h.data_dir.read() }).unwrap();
        std::fs::create_dir_all(&data).unwrap();
        let settings = "tutorial = off\nnews_seen = 9.0.0\nteleport = on\n\
            gps_minimap_in_vehicle = 150\ngps_arrows = on\ngps_turn_signals = on\n\
            gps_avoid_motorways = on\n";
        let kept = format!("[[achievements.ini]]\n{settings}");
        std::fs::write(data.join(crate::ONE_FILE), kept).unwrap();
        let mut cb: Callbacks = unsafe { std::mem::zeroed() };
        assert!(unsafe { crate::pengvin_mod_entry(&h, &mut cb) });
        let mut g = Game {
            cb,
            began: Instant::now(),
            frame: 0,
        };
        let mut goes = |ms: u64| {
            let since = Instant::now();
            while since.elapsed() < Duration::from_millis(ms) {
                camera();
                g.frame();
            }
            draw(&g.cb);
        };
        let said = |what: &str| lock(&LOG).iter().any(|l| l.contains(what));
        let own = |at: usize| -> Vec<([u64; 4], [f32; 4])> {
            let all = lock(&game::OWN);
            (all.iter().filter(|c| c.0 == at))
                .map(|c| (c.1, c.2))
                .collect()
        };
        let asked = |at: usize| -> Vec<Vec<u64>> {
            let all = lock(&CALLS);
            (all.iter().filter(|c| c.0 == at))
                .map(|c| c.1.clone())
                .collect()
        };

        // The game's compass is on the screen: the places ahead are at it,
        // and go as it does.
        let compass: &'static mut [u32; 4] = Box::leak(Box::new([4, 0, 0, 88]));
        let compass = compass.as_mut_ptr();
        write(0x74d_dc08 + 88 * 8, &(compass as u64).to_le_bytes());
        let at_it = || {
            let (x, y, w, h) = larp_achievements::compass_place((WIDE as u32, HIGH as u32));
            let picture = lock(&PICTURE);
            (y as usize..y as usize + h as usize)
                .flat_map(|row| (x as usize..x as usize + w as usize).map(move |x| row * WIDE + x))
                .filter(|&at| picture[at] != behind(at))
                .count()
        };
        // (The size of the picture is known once one was drawn.)
        goes(300);
        let stood = std::mem::replace(&mut *lock(&game::ME), [-1200.0, 1200.0, 5.0]);
        goes(1500);
        save("6-compass");
        let there = at_it();
        unsafe { compass.write_volatile(2) };
        goes(700);
        save("7-no-compass");
        println!("at the compass: {there}, then {}", at_it());
        assert!(there > 200 && at_it() == 0, "{there}, {}", at_it());
        *lock(&game::ME) = stood;

        // On foot: what is around, with the number that is none of the whole
        // ones; the box is ticked once it is empty, not before.
        goes(4500);
        let gathered = own(0xd7_8c40);
        assert!(!gathered.is_empty(), "{:#?}", lock(&LOG));
        assert!(
            gathered
                .iter()
                .all(|c| c.0[1] as u32 == 0x802 && c.1[3] == 5.5)
        );
        assert!(!said("emptied: ticked"));
        game::EMPTIED.store(true, Ordering::Relaxed);
        goes(6500);
        assert!(said("emptied: ticked"), "{:#?}", lock(&LOG));
        assert!(said("opened before: ticked"), "{:#?}", lock(&LOG));
        assert!(own(0x39f_9760).is_empty());

        // Driving: the minimap, the arrows, the signal, the way.
        game::DRIVES.store(true, Ordering::Relaxed);
        goes(2500);
        assert_eq!(unsafe { near.read_volatile() }, 15.0, "{:#?}", lock(&LOG));
        let (made, sized) = (own(0x39f_9760).len(), own(0x39f_9e60));
        assert!((20..=30).contains(&made), "{made} arrows");
        assert!(sized.iter().all(|c| c.1[1] == 2.0 && c.0[2] as u32 == 0));
        assert_eq!((sized.len(), own(0x39f_4780).len()), (made, made));
        assert_eq!(asked(0x4a9_38a0)[0], [9, 0, 1, 1]);
        let ways = [0x4b40, 0x2a7_80e0, 0x4d9_dab0].map(|at| own(at).len());
        assert_eq!(ways, [1; 3], "another way is asked for once");
        // Nearer to them: they fade, and go.
        lock(&game::ME)[0] += 14.0;
        goes(600);
        let faded = own(0x39f_a040);
        assert!(!faded.is_empty() && faded.iter().all(|c| (0.1..1.0).contains(&c.1[1])));
        assert!(!own(0x39f_4620).is_empty());
        // Out of it: all as the game had it.
        game::DRIVES.store(false, Ordering::Relaxed);
        goes(1200);
        assert_eq!(unsafe { near.read_volatile() }, 10.0);
        assert_eq!(own(0x39f_4620).len(), own(0x39f_9760).len());
        assert_eq!(asked(0x4a9_38a0).last().unwrap(), &[9, 0, 1, 0]);

        // Elsewhere at once: held, put there, and let go.
        assert!(crate::tele::can());
        crate::tele::want(larp_achievements::Teleport {
            x: -3700.0,
            y: 4600.0,
            z: Some(5.0),
            street: None,
            close: false,
            under: false,
        });
        goes(2500);
        let me = *lock(&game::ME);
        assert!(
            (me[0] + 3700.0).hypot(me[1] - 4600.0) < 5.0 && me[2] < 7.0,
            "{me:?}"
        );
        let held: Vec<u64> = asked(0x3c0_8a00).iter().map(|c| c[2]).collect();
        assert_eq!(held, [1, 0]);

        // What the game knows, told of three times: the one encounter and the
        // one membership.
        let known = || {
            let all = lock(&LOG);
            (all.iter()
                .filter(|l| l.contains("the game knows of them: ticked places=1")))
            .count()
        };
        for _ in 0..8 {
            if known() < 2 {
                goes(1500);
            }
        }
        assert_eq!(known(), 2, "{:#?}", lock(&LOG));
        assert!(!said("failed"));

        // Every call faults: nothing more is ticked, and it soon asks no more.
        FAILS.store(true, Ordering::Relaxed);
        let before = lock(&LOG).len();
        game::DRIVES.store(true, Ordering::Relaxed);
        goes(4000);
        let failed = |last| {
            let last = format!("last={last}");
            let all = lock(&LOG);
            (all.iter()
                .filter(|l| l.contains("failed") && l.contains(&last)))
            .count()
        };
        assert_eq!((failed(false), failed(true)), (7, 1), "{:#?}", lock(&LOG));
        assert!(!lock(&LOG)[before..].iter().any(|l| l.contains("ticked")));

        unsafe { g.cb.shutdown.unwrap()(g.cb.user) };
        for line in lock(&LOG).iter() {
            println!("{line}");
        }
        std::fs::remove_dir_all(data).unwrap();
    }
}
