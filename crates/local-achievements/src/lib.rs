//! Local-Interactive, by Kindeeer (github.com/Kindeeer): a mod for the
//! `mods` folder of VODKA, LarpCity (NVIDIA, AMD, Arc) and other builds
//! with the same loader, which keeps the title's achievement progress on
//! this PC and shows it: a notice when one unlocks, and a page of them on
//! F7 or the pad's own button. Copyright (C) 2026 Kindeeer,
//! GPL-3.0-or-later.
//!
//! The progress is what the title itself reports before each update to
//! `achievements.xboxlive.com` (`hook`); nothing is sent anywhere, no
//! account is used and the game's saves are never opened. The pictures,
//! names and sounds are in this DLL; the progress, settings and ticks are in
//! one file beside it (`local_achievements.txt`). A log of the last run is in
//! the temporary folder. Where the build has the achievements built in
//! (VODKA with them), the mod stands aside.

mod clocks;
mod drawn;
mod game_map;
mod gps;
mod here;
mod hook;
mod icons;
mod input;
mod knows;
mod leap;
mod leave;
mod list;
mod loot;
mod mark;
mod mem;
mod mouse;
mod native;
mod opened;
mod overlay;
mod pause;
mod photo;
#[cfg(feature = "pilot")]
mod pilot;
mod place;
mod profile;
mod ps;
mod stats;
mod straight;
mod tele;
mod theirs;
mod trigger;

/// The pictures and sounds the DLL carries (`build.rs`).
mod bundle {
    include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
}

/// What the DLL carries under `name`.
pub(crate) fn carried(name: &str) -> Option<&'static [u8]> {
    let mut all = bundle::FILES.iter();
    all.find(|(n, _)| *n == name).map(|(_, bytes)| *bytes)
}

use std::path::PathBuf;
use std::time::{Duration, Instant};

use windows_sys::Win32::Foundation::{CloseHandle, HINSTANCE};
use windows_sys::Win32::System::SystemServices::DLL_PROCESS_ATTACH;

/// Whether the build has the achievements built in (its event, see
/// `larp_achievements::BUILT_IN_EVENT`). Asked of every key and every
/// report: the answer is kept for a second.
pub(crate) fn built_in() -> bool {
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
    use windows_sys::Win32::System::Threading::OpenEventW;
    const SYNCHRONIZE: u32 = 0x0010_0000;
    static NAME: OnceLock<Vec<u16>> = OnceLock::new();
    static SINCE: OnceLock<Instant> = OnceLock::new();
    // When it was last asked, in ms from `SINCE` (0: never), and the answer.
    static ASKED: AtomicU64 = AtomicU64::new(0);
    static IS: AtomicBool = AtomicBool::new(false);
    let now = SINCE.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1;
    let last = ASKED.load(Ordering::Acquire);
    if last != 0 && now.saturating_sub(last) < 1000 {
        return IS.load(Ordering::Acquire);
    }
    let name = NAME.get_or_init(larp_achievements::built_in_event_name);
    // SAFETY: a NUL-terminated name; the handle, if any, is closed at once.
    let event = unsafe { OpenEventW(SYNCHRONIZE, 0, name.as_ptr()) };
    let is = !event.is_null();
    if is {
        // SAFETY: the handle just opened.
        unsafe { CloseHandle(event) };
    }
    IS.store(is, Ordering::Release);
    ASKED.store(now, Ordering::Release);
    is
}

/// The folder this DLL is in.
fn folder() -> PathBuf {
    use windows_sys::Win32::System::LibraryLoader::{
        GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS, GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
        GetModuleFileNameW, GetModuleHandleExW,
    };
    let mut module = std::ptr::null_mut();
    let mut name = [0u16; 1024];
    // SAFETY: an address inside this DLL; a buffer of its stated length.
    let len = unsafe {
        GetModuleHandleExW(
            GET_MODULE_HANDLE_EX_FLAG_FROM_ADDRESS | GET_MODULE_HANDLE_EX_FLAG_UNCHANGED_REFCOUNT,
            folder as *const u16,
            &mut module,
        );
        GetModuleFileNameW(module, name.as_mut_ptr(), name.len() as u32)
    };
    let dll = PathBuf::from(String::from_utf16_lossy(&name[..len as usize]));
    dll.parent().map(PathBuf::from).unwrap_or_default()
}

/// The mod's own folder, beside the dll: all it writes goes there.
pub(crate) const HOME: &str = "Local-interactives";
/// The file of the settings and ticks, in it (and of 3.0's tests, beside the dll).
pub(crate) const ONE_FILE: &str = "local_achievements.txt";

/// The log of the last run, in the same folder.
const LOG: &str = "local-interactive.log";
/// Its name before 7.0.0.
const OLD_LOG: &str = "local_achievements.log";

fn start() {
    let folder = folder();
    let home = folder.join(HOME);
    let log = match std::fs::create_dir_all(&home) {
        Ok(()) => home.join(LOG),
        Err(_) => std::env::temp_dir().join(LOG),
    };
    if let Ok(log) = std::fs::File::create(log) {
        let _ = tracing_subscriber::fmt()
            .with_writer(std::sync::Mutex::new(log))
            .with_ansi(false)
            .with_max_level(if cfg!(feature = "pilot") {
                tracing::Level::DEBUG
            } else {
                tracing::Level::INFO
            })
            .try_init();
        // One left by an older version would only be sent in by mistake.
        let _ = std::fs::remove_file(home.join(OLD_LOG));
    }
    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        folder = %folder.display(),
        "Local-Interactive by Kindeeer (github.com/Kindeeer): looking for the game"
    );
    #[cfg(feature = "pilot")]
    pilot::run(&folder);
    // The photo pack: beside the dll, else in the mod's folder.
    let pack = larp_achievements::PACK_FILE;
    match larp_achievements::open_pack(&[folder.join(pack), home.join(pack)]) {
        Ok(at) => tracing::info!(at = %at.display(), "the photo pack"),
        Err(why) => {
            tracing::warn!(%why, "no photo pack: the map's places show without their photos")
        }
    }
    static MOD: std::sync::OnceLock<overlay::Mod> = std::sync::OnceLock::new();
    let host = MOD.get_or_init(|| overlay::Mod { folder });
    larp_achievements::set_host(host);
    // The one file of 3.0's tests, beside the dll; else the folder of the
    // versions before 3.0.
    let one = host.folder.join(HOME).join(ONE_FILE);
    larp_achievements::move_file_in(&host.folder.join(ONE_FILE), &one);
    larp_achievements::move_in(&host.folder.join("local-achievements"));
    // The title is mapped after the mods load: look for it for a while.
    let since = Instant::now();
    let stub = loop {
        let found = hook::find();
        match found.as_slice() {
            [stub] => break *stub,
            [] if since.elapsed() < Duration::from_secs(30 * 60) => {
                std::thread::sleep(Duration::from_secs(1))
            }
            [] => {
                tracing::warn!(
                    "the game's achievement reports were not found; the mod does nothing"
                );
                return;
            }
            more => {
                tracing::warn!(
                    places = more.len(),
                    "the game's achievement reports match in several places; the mod does nothing"
                );
                return;
            }
        }
    };
    if built_in() {
        tracing::info!("this build has the achievements built in; the mod stands aside");
        return;
    }
    if native::is(stub) {
        here::found(stub);
        native::begin(stub);
        ps::run();
        overlay::run();
        return;
    }
    match hook::install(stub) {
        Ok(()) => tracing::info!(
            at = format_args!("{stub:#x}"),
            "reading the game's achievement reports"
        ),
        // (The map, the checklist and what is read of the game's memory do
        // not need it.)
        Err(e) => tracing::warn!(
            at = format_args!("{stub:#x}"),
            "not hooked: {e}; new achievements are not seen"
        ),
    }
    input::hold(stub);
    here::found(stub);
    ps::run();
    overlay::run();
}

/// Starts the mod on its own thread (nothing runs under the loader lock).
#[unsafe(no_mangle)]
pub extern "system" fn DllMain(_: HINSTANCE, reason: u32, _: *mut std::ffi::c_void) -> i32 {
    if reason == DLL_PROCESS_ATTACH && std::env::var_os("LOCAL_ACHIEVEMENTS_OFF").is_none() {
        std::thread::spawn(|| {
            if std::panic::catch_unwind(start).is_err() {
                tracing::warn!("the mod stopped on an error");
            }
        });
    }
    1
}
