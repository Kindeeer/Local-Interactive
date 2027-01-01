//! A picture of the game as it is now, for the player's own photos of the
//! places (`own_photos`): what Windows has of the game's own window, so
//! without the windows of ours over it, nor of any other program.
//!
//! Windows' screen capture (`Windows.Graphics.Capture`) hands a copy of one
//! frame to a Direct3D device of our own: nothing of the game's is hooked,
//! asked or waited for, and all of the work is on the thread that asks. Each
//! picture opens it and shuts it again; nothing runs between two of them.
//!
//! Only where that can be done with no yellow frame around the game (Windows
//! 11), and not under Wine, which has none of it: elsewhere `can` is false
//! and the setting is not there. The functions are looked up as they are
//! needed, so that the mod loads without them.

use std::ffi::c_void;
use std::ptr::{null, null_mut};
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use larp_achievements::Shot;
use windows_sys::Win32::Foundation::{HWND, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
use windows_sys::Win32::UI::WindowsAndMessaging as wm;
use windows_sys::core::GUID;

/// The first Windows that needs no frame around what is captured.
const WINDOWS_11: u32 = 22_000;
/// A frame comes with the game's next one: after so long there is none.
const FRAME: Duration = Duration::from_millis(700);
/// So many times in a row it failed: it cannot be done here.
const FAILS: u32 = 3;

static FAILED: AtomicU32 = AtomicU32::new(0);

// ------------------------------------------------------------ the interfaces

const fn guid(data1: u32, data2: u16, data3: u16, data4: u64) -> GUID {
    GUID {
        data1,
        data2,
        data3,
        data4: data4.to_be_bytes(),
    }
}

const ITEM_INTEROP: GUID = guid(0x3628e81b, 0x3cac, 0x4c60, 0xb7f4_23ce0e0c3356);
const ITEM: GUID = guid(0x79c3f95b, 0x31f7, 0x4ec2, 0xa464_632ef5d30760);
const POOL_STATICS: GUID = guid(0x589b103f, 0x6bbc, 0x5df5, 0xa991_02e28b3b66d5);
const SESSION_STATICS: GUID = guid(0x2224a540, 0x5974, 0x49aa, 0xb232_0882536f4cb5);
const SESSION: GUID = guid(0x814e42a9, 0xf70f, 0x4ad7, 0x939b_fddcc6eb880d);
const SESSION_CURSOR: GUID = guid(0x2c39ae40, 0x7d2e, 0x5044, 0x804e_8b6799d4cf9e);
const SESSION_BORDER: GUID = guid(0xf2cdd966, 0x22ae, 0x5ea1, 0x9596_3a289344c3be);
const CLOSABLE: GUID = guid(0x30d5a829, 0x7fa4, 0x4026, 0x83bb_d75bae4ea99e);
const DXGI_ACCESS: GUID = guid(0xa9b3d012, 0x3df2, 0x4ee3, 0xb8d1_8695f457d3c1);
const DXGI_DEVICE: GUID = guid(0x54ec77fa, 0x1377, 0x44e6, 0x8c32_88fd5f44c84c);
const TEXTURE: GUID = guid(0x6f15aaf2, 0xd208, 0x4e89, 0x9ab4_489535d34f9c);

/// Where in each interface its functions are, counted from its first one.
/// (The three of every COM object come first, and three more of WinRT's.)
mod at {
    pub const QUERY: usize = 0;
    pub const RELEASE: usize = 2;
    // Of an object of WinRT, the first of its own.
    pub const FIRST: usize = 6;
    pub const ITEM_SIZE: usize = 7;
    pub const POOL_NEXT_FRAME: usize = 7;
    pub const POOL_SESSION: usize = 10;
    pub const FRAME_SURFACE: usize = 6;
    pub const FRAME_SIZE: usize = 8;
    /// The second of a pair of a session's: the one that sets it.
    pub const SET: usize = 7;
    // Of a plain COM object, the first of its own.
    pub const PLAIN: usize = 3;
    pub const DEVICE_TEXTURE: usize = 5;
    pub const CONTEXT_MAP: usize = 14;
    pub const CONTEXT_UNMAP: usize = 15;
    pub const CONTEXT_COPY_PART: usize = 46;
}

type Hr = i32;
type Out = *mut *mut c_void;

/// A COM object of ours to let go of.
struct Com(*mut c_void);

impl Com {
    /// Its function number `at`, as an `F`.
    ///
    /// # Safety
    /// `F` is that function's own type.
    unsafe fn function<F: Copy>(&self, at: usize) -> F {
        const { assert!(size_of::<F>() == size_of::<usize>()) };
        // SAFETY: a live object begins with a pointer to its functions.
        unsafe {
            let functions = *self.0.cast::<*const usize>();
            std::mem::transmute_copy(&*functions.add(at))
        }
    }

    /// The object `make` puts out, if it does.
    fn made(what: &'static str, make: impl FnOnce(Out) -> Hr) -> Result<Com, Failed> {
        let mut out = null_mut();
        let hr = make(&mut out);
        // (Taken first: it is let go of even where the answer is odd.)
        let com = (!out.is_null()).then(|| Com(out));
        match com {
            Some(com) if hr >= 0 => Ok(com),
            _ => Err(Failed(what, hr)),
        }
    }

    fn query(&self, what: &'static str, id: &GUID) -> Result<Com, Failed> {
        type Query = unsafe extern "system" fn(*mut c_void, *const GUID, Out) -> Hr;
        // SAFETY: the first function of every COM object.
        Com::made(what, |out| unsafe {
            self.function::<Query>(at::QUERY)(self.0, id, out)
        })
    }

    /// A switch of the session's set to off.
    fn switched_off(&self, what: &'static str, id: &GUID) -> Result<(), Failed> {
        type Set = unsafe extern "system" fn(*mut c_void, u8) -> Hr;
        let of = self.query(what, id)?;
        // SAFETY: these interfaces are one value: asked for, then set.
        good(what, unsafe { of.function::<Set>(at::SET)(of.0, 0) })
    }

    /// Stops what it does at once, not only as the last of it is let go of.
    fn close(&self) {
        type Close = unsafe extern "system" fn(*mut c_void) -> Hr;
        if let Ok(of) = self.query("close", &CLOSABLE) {
            // SAFETY: the only function of that interface.
            unsafe { of.function::<Close>(at::FIRST)(of.0) };
        }
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        type Release = unsafe extern "system" fn(*mut c_void) -> u32;
        // SAFETY: the reference this one has, given back once.
        unsafe { self.function::<Release>(at::RELEASE)(self.0) };
    }
}

/// What did not go, and what Windows said of it.
#[derive(Debug)]
struct Failed(&'static str, Hr);

fn good(what: &'static str, hr: Hr) -> Result<(), Failed> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(Failed(what, hr))
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Size {
    w: i32,
    h: i32,
}

/// `D3D11_TEXTURE2D_DESC`.
#[repr(C)]
struct TextureDesc {
    w: u32,
    h: u32,
    mips: u32,
    array: u32,
    format: u32,
    samples: [u32; 2],
    usage: u32,
    bind: u32,
    cpu: u32,
    misc: u32,
}

/// `D3D11_BOX`.
#[repr(C)]
struct Part {
    left: u32,
    top: u32,
    front: u32,
    right: u32,
    bottom: u32,
    back: u32,
}

/// `D3D11_MAPPED_SUBRESOURCE`.
#[repr(C)]
struct Mapped {
    data: *const u8,
    row: u32,
    depth: u32,
}

/// `DXGI_FORMAT_B8G8R8A8_UNORM`, and the same as WinRT's pixel format.
const BGRA: u32 = 87;

// ------------------------------------------------------------- the functions

type CreateDevice = unsafe extern "system" fn(
    *mut c_void,
    i32,
    *mut c_void,
    u32,
    *const i32,
    u32,
    u32,
    Out,
    *mut i32,
    Out,
) -> Hr;
type WrapDevice = unsafe extern "system" fn(*mut c_void, Out) -> Hr;
type Initialize = unsafe extern "system" fn(i32) -> Hr;
type Uninitialize = unsafe extern "system" fn();
type Factory = unsafe extern "system" fn(*mut c_void, *const GUID, Out) -> Hr;
type NewString = unsafe extern "system" fn(*const u16, u32, Out) -> Hr;
type DropString = unsafe extern "system" fn(*mut c_void) -> Hr;

/// What is used of Windows' own libraries, looked up once.
struct Api {
    create_device: CreateDevice,
    wrap_device: WrapDevice,
    initialize: Initialize,
    uninitialize: Uninitialize,
    factory: Factory,
    new_string: NewString,
    drop_string: DropString,
}

/// The function `name` of the system's library `library`, as an `F`.
///
/// # Safety
/// `F` is that function's own type.
unsafe fn found<F: Copy>(library: &str, name: &std::ffi::CStr) -> Option<F> {
    use windows_sys::Win32::System::LibraryLoader::{
        GetProcAddress, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW,
    };
    const { assert!(size_of::<F>() == size_of::<usize>()) };
    let wide: Vec<u16> = library.encode_utf16().chain([0]).collect();
    // SAFETY: terminated names; a library of Windows' own folder, which stays
    // loaded; the function found is of the type the caller says.
    unsafe {
        let module = LoadLibraryExW(wide.as_ptr(), null_mut(), LOAD_LIBRARY_SEARCH_SYSTEM32);
        if module.is_null() {
            return None;
        }
        let f = GetProcAddress(module, name.as_ptr().cast())?;
        Some(std::mem::transmute_copy(&f))
    }
}

fn api() -> Option<&'static Api> {
    static API: std::sync::OnceLock<Option<Api>> = std::sync::OnceLock::new();
    API.get_or_init(|| {
        // SAFETY: each with the type Windows' headers give it.
        unsafe {
            Some(Api {
                create_device: found("d3d11.dll", c"D3D11CreateDevice")?,
                wrap_device: found("d3d11.dll", c"CreateDirect3D11DeviceFromDXGIDevice")?,
                initialize: found("combase.dll", c"RoInitialize")?,
                uninitialize: found("combase.dll", c"RoUninitialize")?,
                factory: found("combase.dll", c"RoGetActivationFactory")?,
                new_string: found("combase.dll", c"WindowsCreateString")?,
                drop_string: found("combase.dll", c"WindowsDeleteString")?,
            })
        }
    })
    .as_ref()
}

/// WinRT, in use on this thread as long as this is kept.
struct Runtime(&'static Api, bool);

impl Runtime {
    fn new(api: &'static Api) -> Runtime {
        const MULTITHREADED: i32 = 1;
        // SAFETY: undone in `drop` where it was done. (A thread that has it
        // another way already can use it as it is.)
        let done = unsafe { (api.initialize)(MULTITHREADED) } >= 0;
        Runtime(api, done)
    }

    /// The part `id` of what makes the objects of the class `name`.
    fn factory(&self, name: &'static str, id: &GUID) -> Result<Com, Failed> {
        let wide: Vec<u16> = name.encode_utf16().collect();
        let mut text = null_mut();
        // SAFETY: a text of its stated length, let go of below.
        good(name, unsafe {
            (self.0.new_string)(wide.as_ptr(), wide.len() as u32, &mut text)
        })?;
        let made = Com::made(name, |out| {
            // SAFETY: the text just made.
            unsafe { (self.0.factory)(text, id, out) }
        });
        // SAFETY: the same, once.
        unsafe { (self.0.drop_string)(text) };
        made
    }
}

impl Drop for Runtime {
    fn drop(&mut self) {
        if self.1 {
            // SAFETY: as it was begun on this thread.
            unsafe { (self.0.uninitialize)() };
        }
    }
}

// ----------------------------------------------------------- whether it can

/// The number of this Windows, as it is (0: Wine's, whatever it says it is).
fn windows() -> u32 {
    #[repr(C)]
    struct Version {
        size: u32,
        major: u32,
        minor: u32,
        build: u32,
        platform: u32,
        pack: [u16; 128],
    }
    type Get = unsafe extern "system" fn(*mut Version) -> i32;
    type Wine = unsafe extern "system" fn() -> *const u8;
    // SAFETY: both of the type they have; `size` tells the record's.
    unsafe {
        if found::<Wine>("ntdll.dll", c"wine_get_version").is_some() {
            return 0;
        }
        let Some(get) = found::<Get>("ntdll.dll", c"RtlGetVersion") else {
            return 0;
        };
        let mut v: Version = std::mem::zeroed();
        v.size = size_of::<Version>() as u32;
        if get(&mut v) == 0 { v.build } else { 0 }
    }
}

/// Whether Windows says that it can.
fn supported() -> bool {
    type Asked = unsafe extern "system" fn(*mut c_void, *mut u8) -> Hr;
    if windows() < WINDOWS_11 {
        return false;
    }
    let Some(api) = api() else {
        return false;
    };
    let runtime = Runtime::new(api);
    let name = "Windows.Graphics.Capture.GraphicsCaptureSession";
    let Ok(of) = runtime.factory(name, &SESSION_STATICS) else {
        return false;
    };
    let mut yes = 0u8;
    // SAFETY: the interface's only function, with where to put its answer.
    let hr = unsafe { of.function::<Asked>(at::FIRST)(of.0, &mut yes) };
    hr >= 0 && yes != 0
}

/// Whether pictures of the game can be taken here. (Asked by each painting
/// of the settings: the answer is kept.)
pub fn can() -> bool {
    static CAN: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    FAILED.load(Ordering::Relaxed) < FAILS
        && *CAN.get_or_init(|| {
            // (On a thread of its own: the one that asks has its own ways.)
            let can = std::thread::spawn(supported).join().unwrap_or(false);
            tracing::info!(can, "photos: pictures of the game");
            can
        })
}

// ----------------------------------------------------------------- a picture

/// The game's picture now, no larger than `most`; None: there is none (the
/// game is minimized, say). It takes its time: not on a thread that paints.
pub fn take(most: (u32, u32)) -> Option<Shot> {
    use windows_sys::Win32::System::Threading::{
        GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_BELOW_NORMAL,
    };
    if !can() {
        return None;
    }
    if !plays() {
        return None;
    }
    // (The game comes first.)
    // SAFETY: this thread's own priority.
    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_BELOW_NORMAL) };
    let game = crate::overlay::game_window()?;
    // SAFETY: a plain query.
    if unsafe { wm::IsIconic(game) } != 0 {
        return None;
    }
    let began = Instant::now();
    match of_window(game, most) {
        Ok(shot) => {
            FAILED.store(0, Ordering::Relaxed);
            let took = began.elapsed().as_millis() as u64;
            tracing::info!(w = shot.width, h = shot.height, took, "photos: taken");
            Some(shot)
        }
        Err(Failed(what, hr)) => {
            FAILED.fetch_add(1, Ordering::Relaxed);
            tracing::warn!(what, hr = format_args!("{hr:#x}"), "photos: not taken");
            None
        }
    }
}

/// The game is played, and shows it: neither its own map nor a menu is
/// open, nor the mod's page over it. (Where that cannot be told, it is.)
fn plays() -> bool {
    use larp_achievements::{board_aside, board_open_now};
    let (goes, stood) = crate::pause::goes_or_stands();
    (!board_open_now() || board_aside())
        && !crate::game_map::Watch::open()
        && (goes || stood < Duration::from_millis(400))
}

/// Where the inside of `hwnd` is in the whole of it, as Windows captures it
/// (with its title, if it has one): left, top, width, height.
fn inside(hwnd: HWND) -> Option<[i32; 4]> {
    use windows_sys::Win32::Graphics::Dwm::{DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute};
    crate::overlay::in_real_pixels(|| {
        // SAFETY: plain queries of a window, each with room for its answer.
        unsafe {
            let (mut all, mut client): (RECT, RECT) = std::mem::zeroed();
            let hr = DwmGetWindowAttribute(
                hwnd,
                DWMWA_EXTENDED_FRAME_BOUNDS as u32,
                (&raw mut all).cast(),
                size_of::<RECT>() as u32,
            );
            let mut at = POINT { x: 0, y: 0 };
            if hr < 0
                || wm::GetClientRect(hwnd, &mut client) == 0
                || ClientToScreen(hwnd, &mut at) == 0
            {
                return None;
            }
            let (w, h) = (client.right - client.left, client.bottom - client.top);
            Some([at.x - all.left, at.y - all.top, w, h])
        }
    })
}

/// The part `[left, top, width, height]` asked for of what is `size` large:
/// as much of it as there is; None: nothing.
fn within([x, y, w, h]: [i32; 4], size: Size) -> Option<[u32; 4]> {
    let (x0, y0) = (x.clamp(0, size.w.max(0)), y.clamp(0, size.h.max(0)));
    let (x1, y1) = (
        (x.saturating_add(w)).clamp(x0, size.w.max(0)),
        (y.saturating_add(h)).clamp(y0, size.h.max(0)),
    );
    let part = [x0, y0, x1 - x0, y1 - y0].map(|v| v as u32);
    (part[2] >= 16 && part[3] >= 16).then_some(part)
}

/// How large `w` x `h` is made to be no larger than `most`.
fn fitted((w, h): (u32, u32), most: (u32, u32)) -> (u32, u32) {
    let by = (most.0 as f32 / w as f32)
        .min(most.1 as f32 / h as f32)
        .min(1.0);
    let of = |v: u32, most: u32| ((v as f32 * by).round() as u32).clamp(1, most.max(1));
    (of(w, most.0), of(h, most.1))
}

fn of_window(hwnd: HWND, most: (u32, u32)) -> Result<Shot, Failed> {
    let api = api().ok_or(Failed("functions", 0))?;
    // (First made, last let go of.)
    let runtime = Runtime::new(api);
    let (device, context) = device(api)?;
    let wrapped = {
        let dxgi = device.query("dxgi device", &DXGI_DEVICE)?;
        // SAFETY: a device, and where to put the object about it.
        Com::made("device", |out| unsafe { (api.wrap_device)(dxgi.0, out) })?
    };
    let item = item(&runtime, hwnd)?;
    let mut size = Size::default();
    type SizeOf = unsafe extern "system" fn(*mut c_void, *mut Size) -> Hr;
    // SAFETY: the item's size, and where to put it.
    good("size", unsafe {
        item.function::<SizeOf>(at::ITEM_SIZE)(item.0, &mut size)
    })?;
    if size.w < 16 || size.h < 16 {
        return Err(Failed("size", 0));
    }
    let pool = {
        type Create =
            unsafe extern "system" fn(*mut c_void, *mut c_void, i32, i32, Size, Out) -> Hr;
        let name = "Windows.Graphics.Capture.Direct3D11CaptureFramePool";
        let of = runtime.factory(name, &POOL_STATICS)?;
        // SAFETY: room for one frame of the window's size.
        Com::made("pool", |out| unsafe {
            of.function::<Create>(at::FIRST)(of.0, wrapped.0, BGRA as i32, 1, size, out)
        })?
    };
    let session = {
        type Session = unsafe extern "system" fn(*mut c_void, *mut c_void, Out) -> Hr;
        // SAFETY: a session of that item for that pool.
        Com::made("session", |out| unsafe {
            pool.function::<Session>(at::POOL_SESSION)(pool.0, item.0, out)
        })?
    };
    // (Without a frame around the game, or not at all.)
    session.switched_off("frame", &SESSION_BORDER)?;
    let _ = session.switched_off("cursor", &SESSION_CURSOR);
    type Start = unsafe extern "system" fn(*mut c_void) -> Hr;
    let session = session.query("session", &SESSION)?;
    // SAFETY: the only function of a session.
    let started = good("start", unsafe {
        session.function::<Start>(at::FIRST)(session.0)
    });
    let shot = started
        .and_then(|()| next_frame(&pool))
        .and_then(|frame| read(&device, &context, &frame, hwnd, most));
    session.close();
    pool.close();
    shot
}

/// A Direct3D device of our own, and what it is told with.
fn device(api: &Api) -> Result<(Com, Com), Failed> {
    const HARDWARE: i32 = 1;
    /// With pictures as Windows' own are (`BGRA_SUPPORT`).
    const FLAGS: u32 = 0x20;
    const SDK: u32 = 7;
    let mut context = null_mut();
    // SAFETY: the default adapter's device, and where to put both.
    let device = Com::made("device", |out| unsafe {
        (api.create_device)(
            null_mut(),
            HARDWARE,
            null_mut(),
            FLAGS,
            null(),
            0,
            SDK,
            out,
            null_mut(),
            &mut context,
        )
    });
    let context = (!context.is_null()).then(|| Com(context));
    Ok((device?, context.ok_or(Failed("context", 0))?))
}

/// The game's window as something to capture.
fn item(runtime: &Runtime, hwnd: HWND) -> Result<Com, Failed> {
    type ForWindow = unsafe extern "system" fn(*mut c_void, HWND, *const GUID, Out) -> Hr;
    let name = "Windows.Graphics.Capture.GraphicsCaptureItem";
    let of = runtime.factory(name, &ITEM_INTEROP)?;
    // SAFETY: the first function of that interface, of a window there is.
    Com::made("window", |out| unsafe {
        of.function::<ForWindow>(at::PLAIN)(of.0, hwnd, &ITEM, out)
    })
}

/// The first frame that comes.
fn next_frame(pool: &Com) -> Result<Com, Failed> {
    type Next = unsafe extern "system" fn(*mut c_void, Out) -> Hr;
    let since = Instant::now();
    loop {
        // SAFETY: the frame there is, or nothing.
        let frame = Com::made("frame", |out| unsafe {
            pool.function::<Next>(at::POOL_NEXT_FRAME)(pool.0, out)
        });
        match frame {
            Ok(frame) => return Ok(frame),
            // (None yet.)
            Err(Failed(_, hr)) if hr >= 0 && since.elapsed() < FRAME => {
                std::thread::sleep(Duration::from_millis(4));
            }
            Err(e) => return Err(e),
        }
    }
}

/// What `frame` shows of the inside of `hwnd`, no larger than `most`.
fn read(
    device: &Com,
    context: &Com,
    frame: &Com,
    hwnd: HWND,
    most: (u32, u32),
) -> Result<Shot, Failed> {
    type Surface = unsafe extern "system" fn(*mut c_void, Out) -> Hr;
    type SizeOf = unsafe extern "system" fn(*mut c_void, *mut Size) -> Hr;
    type Interface = unsafe extern "system" fn(*mut c_void, *const GUID, Out) -> Hr;
    type NewTexture =
        unsafe extern "system" fn(*mut c_void, *const TextureDesc, *const c_void, Out) -> Hr;
    type CopyPart = unsafe extern "system" fn(
        *mut c_void,
        *mut c_void,
        u32,
        u32,
        u32,
        u32,
        *mut c_void,
        u32,
        *const Part,
    );
    type Map =
        unsafe extern "system" fn(*mut c_void, *mut c_void, u32, u32, u32, *mut Mapped) -> Hr;
    type Unmap = unsafe extern "system" fn(*mut c_void, *mut c_void, u32);
    const STAGING: u32 = 3;
    const CPU_READ: u32 = 0x2_0000;
    const MAP_READ: u32 = 1;
    let mut size = Size::default();
    // SAFETY: the size of what the frame has of the window.
    good("frame's size", unsafe {
        frame.function::<SizeOf>(at::FRAME_SIZE)(frame.0, &mut size)
    })?;
    // SAFETY: the frame's surface, and the texture that it is.
    let texture = unsafe {
        let surface = Com::made("surface", |out| {
            frame.function::<Surface>(at::FRAME_SURFACE)(frame.0, out)
        })?;
        let of = surface.query("surface", &DXGI_ACCESS)?;
        Com::made("texture", |out| {
            of.function::<Interface>(at::PLAIN)(of.0, &TEXTURE, out)
        })?
    };
    let part = inside(hwnd).and_then(|part| within(part, size));
    let [x, y, w, h] = part.ok_or(Failed("inside", 0))?;
    let desc = TextureDesc {
        w,
        h,
        mips: 1,
        array: 1,
        format: BGRA,
        samples: [1, 0],
        usage: STAGING,
        bind: 0,
        cpu: CPU_READ,
        misc: 0,
    };
    // SAFETY: a texture the processor can read, as large as the part.
    let mine = Com::made("copy", |out| unsafe {
        device.function::<NewTexture>(at::DEVICE_TEXTURE)(device.0, &desc, null(), out)
    })?;
    let of = Part {
        left: x,
        top: y,
        front: 0,
        right: x + w,
        bottom: y + h,
        back: 1,
    };
    let mut mapped = Mapped {
        data: null(),
        row: 0,
        depth: 0,
    };
    // SAFETY: the part is within the frame's texture (its content is never
    // larger than the pool's frames, made of that size) and as large as the
    // copy; the copy is read only while it is mapped, row by row.
    unsafe {
        let copy: CopyPart = context.function(at::CONTEXT_COPY_PART);
        copy(context.0, mine.0, 0, 0, 0, 0, texture.0, 0, &of);
        let map: Map = context.function(at::CONTEXT_MAP);
        good("map", map(context.0, mine.0, 0, MAP_READ, 0, &mut mapped))?;
        let row = |y: u32| {
            let from = mapped.data.add(y as usize * mapped.row as usize);
            std::slice::from_raw_parts(from, w as usize * 4)
        };
        let shot = smaller(row, (w, h), fitted((w, h), most));
        let unmap: Unmap = context.function(at::CONTEXT_UNMAP);
        unmap(context.0, mine.0, 0);
        Ok(shot)
    }
}

/// A picture of `w` x `h` (BGRA, by its rows) made `to` large: each pixel the
/// mean of those it is of.
fn smaller<'a>(row: impl Fn(u32) -> &'a [u8], (w, h): (u32, u32), to: (u32, u32)) -> Shot {
    // Which of them each is of: from, to, by their number.
    let spans = |n: u32, of: u32| -> Vec<(usize, usize)> {
        let at = |i: u32| (u64::from(i) * u64::from(of) / u64::from(n)) as usize;
        (0..n).map(|i| (at(i), at(i + 1).max(at(i) + 1))).collect()
    };
    let (across, down) = (spans(to.0, w), spans(to.1, h));
    let mut bgra = Vec::with_capacity(to.0 as usize * to.1 as usize * 4);
    let mut sums = vec![[0u32; 3]; to.0 as usize];
    for (y0, y1) in down {
        sums.fill([0; 3]);
        for y in y0..y1 {
            let line = row(y as u32);
            for (sum, &(x0, x1)) in sums.iter_mut().zip(&across) {
                for px in line[x0 * 4..x1 * 4].chunks_exact(4) {
                    for (s, c) in sum.iter_mut().zip(px) {
                        *s += u32::from(*c);
                    }
                }
            }
        }
        for (sum, &(x0, x1)) in sums.iter().zip(&across) {
            let n = ((x1 - x0) * (y1 - y0)) as u32;
            let [b, g, r] = sum.map(|s| ((s + n / 2) / n) as u8);
            bgra.extend([b, g, r, 0xff]);
        }
    }
    Shot {
        width: to.0,
        height: to.1,
        bgra,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_no_larger_than_asked() {
        let most = (1280, 720);
        assert_eq!(fitted((2560, 1440), most), (1280, 720));
        assert_eq!(fitted((3440, 1440), most), (1280, 536));
        assert_eq!(fitted((1080, 1920), most), (405, 720));
        // (Never made larger.)
        assert_eq!(fitted((800, 600), most), (800, 600));
    }

    #[test]
    fn only_what_is_there_is_read() {
        let size = Size { w: 1000, h: 600 };
        assert_eq!(within([8, 31, 984, 561], size), Some([8, 31, 984, 561]));
        // The window was made smaller meanwhile, or is partly nowhere.
        assert_eq!(within([8, 31, 1984, 961], size), Some([8, 31, 992, 569]));
        assert_eq!(within([-8, -8, 1016, 616], size), Some([0, 0, 1000, 600]));
        assert_eq!(within([1200, 0, 100, 100], size), None);
        assert_eq!(within([0, 0, i32::MAX, 4], size), None);
    }

    #[test]
    fn a_smaller_picture_is_the_mean_of_it() {
        // Four by two: the left half dark, the right one light.
        let line = [
            [0, 10, 20, 9],
            [2, 12, 22, 9],
            [200, 0, 0, 9],
            [100, 0, 0, 9],
        ]
        .concat();
        let shot = smaller(|_| &line, (4, 2), (2, 1));
        assert_eq!((shot.width, shot.height), (2, 1));
        assert_eq!(shot.bgra, [1, 11, 21, 255, 150, 0, 0, 255]);
        // As large as it was: as it was, but wholly opaque.
        let same = smaller(|_| &line, (4, 2), (4, 2));
        assert_eq!(same.bgra[..8], [0, 10, 20, 255, 2, 12, 22, 255]);
    }

    /// A window of ours is taken without the one that is over it, owned by
    /// it as the mod's are by the game's, and without its title.
    #[test]
    #[ignore = "shows two windows on the screen for a moment"]
    fn a_window_is_taken_without_ours_over_it() {
        use windows_sys::Win32::Graphics::Gdi::{CreateSolidBrush, UpdateWindow};
        assert!(can());
        // (`PHOTO_AT=x,y`: elsewhere, on another screen.)
        let at = std::env::var("PHOTO_AT").unwrap_or_default();
        let (x, y) = at.split_once(',').unwrap_or(("60", "60"));
        let (x, y): (i32, i32) = (x.parse().unwrap(), y.parse().unwrap());
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        // SAFETY: two plain windows of this thread, shown and destroyed.
        unsafe {
            let make = |class: &str, rgb: u32, style: u32, more: u32, owner: HWND, at: [i32; 4]| {
                let name = wide(class);
                let mut of: wm::WNDCLASSW = std::mem::zeroed();
                of.lpfnWndProc = Some(wm::DefWindowProcW);
                of.lpszClassName = name.as_ptr();
                of.hbrBackground = CreateSolidBrush(rgb);
                wm::RegisterClassW(&of);
                let [x, y, w, h] = at;
                let (menu, module) = (null_mut(), null_mut());
                let hwnd = wm::CreateWindowExW(
                    more,
                    name.as_ptr(),
                    name.as_ptr(),
                    style,
                    x,
                    y,
                    w,
                    h,
                    owner,
                    menu,
                    module,
                    null(),
                );
                wm::ShowWindow(hwnd, wm::SW_SHOWNOACTIVATE);
                UpdateWindow(hwnd);
                hwnd
            };
            let (titled, bare) = (wm::WS_OVERLAPPEDWINDOW, wm::WS_POPUP);
            let front = wm::WS_EX_TOPMOST | wm::WS_EX_NOACTIVATE;
            let game = make(
                "photo-game",
                0x0000_c800,
                titled,
                front,
                null_mut(),
                [x, y, 640, 400],
            );
            let over = make(
                "photo-over",
                0x0000_00ff,
                bare,
                front,
                game,
                [x + 100, y + 100, 200, 120],
            );
            let end = Instant::now() + Duration::from_millis(600);
            let mut m: wm::MSG = std::mem::zeroed();
            while Instant::now() < end {
                while wm::PeekMessageW(&mut m, null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                    wm::DispatchMessageW(&m);
                }
                std::thread::sleep(Duration::from_millis(5));
            }
            let mut client: RECT = std::mem::zeroed();
            wm::GetClientRect(game, &mut client);
            let hwnd = game as usize;
            let began = Instant::now();
            let shot = std::thread::spawn(move || of_window(hwnd as HWND, (1280, 720)));
            while !shot.is_finished() {
                while wm::PeekMessageW(&mut m, null_mut(), 0, 0, wm::PM_REMOVE) != 0 {
                    wm::DispatchMessageW(&m);
                }
                std::thread::sleep(Duration::from_millis(1));
            }
            println!("took {:?}", began.elapsed());
            let shot = shot.join().unwrap().unwrap();
            wm::DestroyWindow(over);
            wm::DestroyWindow(game);
            assert!(shot.width <= client.right as u32 + 1 && shot.width > 300);
            let green = |px: &[u8]| px[1] > 150 && px[0] < 60 && px[2] < 60;
            let of = shot.bgra.chunks_exact(4).filter(|px| green(px)).count();
            let all = (shot.width * shot.height) as usize;
            assert!(of * 100 > all * 99, "{of} of {all}");
        }
    }
}
