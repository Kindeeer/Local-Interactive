//! What PengVIn and a mod of its give each other, as its interface (version
//! 1, as of 1.7) lays it out in memory. Parts the mod does not use are only
//! as large as they are.

use std::ffi::c_void;

/// Text: where it is and how many bytes.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Text {
    pub data: *const u8,
    pub len: usize,
}

impl Text {
    pub fn of(s: &str) -> Text {
        Text {
            data: s.as_ptr(),
            len: s.len(),
        }
    }

    /// # Safety
    /// It is one the host gave, as it gave it.
    pub unsafe fn read(self) -> String {
        if self.data.is_null() || self.len == 0 {
            return String::new();
        }
        // SAFETY: as the caller has it.
        let bytes = unsafe { std::slice::from_raw_parts(self.data, self.len) };
        String::from_utf8_lossy(bytes).into_owned()
    }
}

#[repr(C)]
#[derive(Clone, Copy, Default, Debug, PartialEq)]
pub struct Pad {
    pub buttons: u32,
    pub triggers: [f32; 2],
    /// Left x and y, right x and y.
    pub sticks: [f32; 4],
}

/// A part of the memory, with Windows' numbers.
#[repr(C)]
#[derive(Clone, Copy, Default, Debug)]
pub struct Region {
    pub size: u32,
    pub owner: u32,
    pub base: usize,
    pub allocation_base: usize,
    pub region_size: u64,
    pub state: u32,
    pub protect: u32,
    pub allocation_protect: u32,
    pub kind: u32,
}

/// A part of the interface the mod does not use, `N` words large.
type Unused<const N: usize> = [usize; N];

#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::type_complexity)]
pub struct Natives {
    pub resolve: Option<unsafe extern "C" fn(Text) -> u64>,
    pub exists: Option<extern "C" fn(u64) -> bool>,
    pub invoke: Option<unsafe extern "C" fn(u64, *const u64, usize, *mut u64, usize) -> bool>,
    pub on_script_thread: Option<extern "C" fn() -> bool>,
    pub script_thread: Option<extern "C" fn() -> usize>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Memory {
    pub read: Option<unsafe extern "C" fn(usize, *mut u8, usize) -> bool>,
    pub write: Option<unsafe extern "C" fn(usize, *const u8, usize) -> bool>,
    pub is_readable: Option<unsafe extern "C" fn(usize, usize) -> bool>,
    pub find_pattern: Option<unsafe extern "C" fn(usize, usize, Text) -> usize>,
    pub call_win64:
        Option<unsafe extern "C" fn(usize, *const u64, usize, *mut u64, *mut u32) -> bool>,
    pub title_tls_block: Option<unsafe extern "C" fn() -> usize>,
    pub win32_tid: Option<unsafe extern "C" fn() -> u32>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Input {
    pub ctx: usize,
    pub focus: Option<unsafe extern "C" fn(usize, bool) -> bool>,
    pub block_title: Option<unsafe extern "C" fn(usize, u32)>,
    pub is_key_down: Option<unsafe extern "C" fn(u8) -> bool>,
    pub pad_state: Option<unsafe extern "C" fn(u32, *mut Pad) -> bool>,
    pub pad_vendor: Option<unsafe extern "C" fn(u32) -> u8>,
    pub pointer_pos: Option<unsafe extern "C" fn(*mut f32, *mut f32) -> bool>,
    pub set_cursor_visible: Option<unsafe extern "C" fn(usize, bool)>,
    pub window_focused: Option<unsafe extern "C" fn() -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Audio {
    pub ctx: usize,
    pub clip_play_file: usize,
    #[allow(clippy::type_complexity)]
    pub clip_play_pcm:
        Option<unsafe extern "C" fn(usize, u32, u32, u16, *const f32, usize, f32) -> bool>,
    pub rest: Unused<19>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct MemoryExt {
    pub ctx: usize,
    pub rest: Unused<5>,
    pub output_size: Option<unsafe extern "C" fn(usize, *mut u32, *mut u32)>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputExt {
    pub ctx: usize,
    pub block_key: Option<unsafe extern "C" fn(usize, u8)>,
    pub inject_key: Option<unsafe extern "C" fn(usize, u8, bool) -> bool>,
    pub set_want_text: Option<unsafe extern "C" fn(usize, bool)>,
    pub drain_typed: Option<unsafe extern "C" fn(usize, *mut u32, usize) -> usize>,
    pub focus_held: Option<unsafe extern "C" fn(usize) -> bool>,
    pub set_pad_keys: Option<unsafe extern "C" fn(usize, bool)>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Regions {
    pub ctx: usize,
    pub query: Option<unsafe extern "C" fn(usize, usize, *mut Region) -> bool>,
}

#[repr(C)]
#[derive(Clone, Copy)]
pub struct InputMore {
    pub ctx: usize,
    pub mouse_buttons: Option<unsafe extern "C" fn(usize) -> u32>,
    pub pad_extras: Option<unsafe extern "C" fn(usize, u32) -> u32>,
    pub pointer_view: usize,
    pub rumble: usize,
}

/// What the host gives a mod.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Host {
    pub abi_version: u32,
    /// How much of all this the host has.
    pub size: u32,
    pub title_base: usize,
    pub title_image_size: u32,
    pub title_timestamp: u32,
    pub mod_id: Text,
    pub data_dir: Text,
    pub ctx: usize,
    pub log: Option<unsafe extern "C" fn(usize, u8, Text)>,
    pub toast: Option<unsafe extern "C" fn(usize, Text, u32)>,
    pub actions: Unused<2>,
    pub config: Unused<14>,
    pub natives: Natives,
    pub memory: Memory,
    pub hooks: Unused<8>,
    pub input: Input,
    pub audio: Audio,
    pub events: Unused<4>,
    pub world: Unused<7>,
    pub mod_dir: Text,
    pub actions_ext: Unused<4>,
    pub memory_ext: MemoryExt,
    pub gpu_ext: Unused<16>,
    pub fibers: Unused<4>,
    pub draw2d: Unused<10>,
    pub input_ext: InputExt,
    pub natives_ext: Unused<4>,
    pub texture_layers: Unused<4>,
    pub screens: Unused<4>,
    pub programs: Unused<2>,
    pub register_command: usize,
    pub title_dir: Text,
    pub session: Unused<5>,
    pub regions: Regions,
    pub detours: Unused<5>,
    pub code: Unused<7>,
    pub input_more: InputMore,
    pub pause_menu: Unused<3>,
    pub native_watch: Unused<3>,
    pub keyboard: Unused<4>,
    pub net: Unused<2>,
    pub saves: Unused<4>,
    pub detours_more: Unused<2>,
    pub window: Unused<3>,
    pub http: Unused<3>,
    pub phone: Unused<10>,
    pub files: Unused<3>,
    pub calls: Unused<3>,
}

/// So much of it the mod needs: what the version its `mod.toml` names has.
pub const NEEDED: usize = std::mem::offset_of!(Host, phone);

/// What the host draws the mod's pictures with; only during its call.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::type_complexity)]
pub struct Overlay {
    pub size: u32,
    pub ctx: usize,
    pub width: f32,
    pub height: f32,
    /// x, y, wide, high, red, green, blue, alpha, how round.
    pub rect: Option<unsafe extern "C" fn(usize, f32, f32, f32, f32, f32, f32, f32, f32, f32)>,
    pub outline: usize,
    pub line: usize,
    pub text: usize,
    pub measure: usize,
    pub image: usize,
    pub push_clip: usize,
    pub pop_clip: usize,
    pub canvas_create: Option<unsafe extern "C" fn(usize, u32, u32) -> u32>,
    pub canvas_update: usize,
    pub canvas_draw: Option<
        unsafe extern "C" fn(usize, u32, f32, f32, f32, f32, f32, f32, f32, f32) -> i32,
    >,
    pub canvas_destroy: Option<unsafe extern "C" fn(usize, u32)>,
    pub image_calls: Unused<5>,
    pub canvas_update_rect: Option<
        unsafe extern "C" fn(usize, u32, u32, u32, u32, u32, *const u8, usize, u32) -> i32,
    >,
    pub rest: Unused<5>,
}

/// What the mod gives the host: what it is to call, and when.
#[repr(C)]
#[derive(Clone, Copy)]
#[allow(clippy::type_complexity)]
pub struct Callbacks {
    pub size: u32,
    pub user: usize,
    /// Each frame, on the game's thread that runs its scripts.
    pub tick: Option<unsafe extern "C" fn(usize, u32, f64, bool)>,
    pub overlay: Option<unsafe extern "C" fn(usize, *const Overlay)>,
    pub on_key: Option<unsafe extern "C" fn(usize, u8, bool, u16, u8) -> bool>,
    pub on_mouse: Option<unsafe extern "C" fn(usize, u8, i32, i32, i32) -> bool>,
    pub on_gamepad: Option<unsafe extern "C" fn(usize, u32, bool, *mut Pad) -> u32>,
    pub shutdown: Option<unsafe extern "C" fn(usize)>,
}

/// `block_title`'s: the keyboard, the whole pad, the mouse.
pub const BLOCK_KEYBOARD: u32 = 1;
pub const BLOCK_ALL_PAD: u32 = 4;
pub const BLOCK_MOUSE: u32 = 8;

/// `Region`'s: the game's own memory, private, there, read and written.
pub const OF_THE_GAME: u32 = 1;
pub const COMMIT: u32 = 0x1000;
pub const PRIVATE: u32 = 0x2_0000;
pub const READ_WRITE: u32 = 4;

/// A PlayStation pad, of `pad_vendor`; the pad's own button, of `pad_extras`.
pub const PLAYSTATION: u8 = 2;
pub const EXTRA_GUIDE: u32 = 1;

const _: () = {
    use std::mem::{offset_of, size_of};
    assert!(size_of::<*const c_void>() == 8);
    assert!(size_of::<Text>() == 16);
    assert!(size_of::<Pad>() == 28);
    assert!(size_of::<Region>() == 48);
    assert!(size_of::<Natives>() == 40);
    assert!(size_of::<Memory>() == 56);
    assert!(size_of::<Input>() == 72);
    assert!(size_of::<Audio>() == 176);
    assert!(size_of::<MemoryExt>() == 56);
    assert!(size_of::<InputExt>() == 56);
    assert!(size_of::<InputMore>() == 40);
    assert!(size_of::<Overlay>() == 208);
    assert!(size_of::<Callbacks>() == 64);
    assert!(size_of::<Host>() == 1752);
    assert!(offset_of!(Host, actions) == 80);
    assert!(offset_of!(Host, mod_dir) == 704);
    assert!(offset_of!(Host, title_dir) == 1224);
    assert!(NEEDED == 1624);
};
