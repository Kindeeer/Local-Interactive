//! Local-Interactive in PengVIn, the native Linux build of the game: the
//! same achievements, checklist and map as in the Windows mod
//! (`local-achievements`), with the host's own interface in the place of
//! Windows'. The host calls `pengvin_mod_entry` before the game begins, and
//! from then on what `Callbacks` names.
//!
//! The game itself is the same program there, so what is read of it is
//! where it is on Windows; the modules that read it are the Windows mod's.
//! Each looks whether what it finds is what it knows, and does nothing
//! where it is not.
//!
//! Not here: the game standing still behind the page, its blurred picture
//! there, the page on another screen, photos of the places, and icons the
//! game draws itself.

mod abi;
#[path = "../../local-achievements/src/clocks.rs"]
#[allow(dead_code)]
mod clocks;
mod game;
#[cfg(feature = "native-custom-icons")]
#[path = "../../local-achievements/src/icons.rs"]
mod icons;
#[path = "../../local-achievements/src/game_map.rs"]
mod game_map;
#[path = "../../local-achievements/src/gps.rs"]
mod gps;
mod hands;
#[path = "../../local-achievements/src/here.rs"]
mod here;
#[path = "../../local-achievements/src/knows.rs"]
mod knows;
mod layers;
#[cfg(all(feature = "native-blip-test", not(feature = "native-custom-icons")))]
mod native_blip_test;
/// (A teleport chosen on the game's own map waits until the player leaves it:
/// the mod presses nothing of the game's here.)
mod leave {
    pub fn runs() -> bool {
        false
    }
}
#[path = "../../local-achievements/src/list.rs"]
mod list;
#[path = "../../local-achievements/src/loot.rs"]
mod loot;
#[cfg(all(test, windows))]
mod mock;
#[path = "../../local-achievements/src/opened.rs"]
mod opened;
mod pace;
#[path = "../../local-achievements/src/place.rs"]
mod place;
#[path = "../../local-achievements/src/profile.rs"]
mod profile;
mod show;
mod sound;
#[path = "../../local-achievements/src/stats.rs"]
#[allow(dead_code)]
mod stats;
#[path = "../../local-achievements/src/straight.rs"]
#[allow(dead_code)]
mod straight;
#[path = "../../local-achievements/src/tele.rs"]
#[allow(dead_code)]
mod tele;
#[path = "../../local-achievements/src/theirs.rs"]
mod theirs;
#[path = "../../local-achievements/src/trigger.rs"]
mod trigger;

use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

use larp_achievements::{self as page, Host, LastInput, Painter};

#[cfg(not(feature = "native-custom-icons"))]
pub(crate) use game::icons;
pub(crate) use game::{input, mem};
pub(crate) use pace as pause;

mod bundle {
    include!(concat!(env!("OUT_DIR"), "/bundle.rs"));
}

/// The mod's one file, as on Windows.
const ONE_FILE: &str = "local_achievements.txt";

/// (PengVIn has no achievements of this kind of its own.)
pub(crate) fn built_in() -> bool {
    false
}

struct Mod {
    /// Where its own files are.
    data: PathBuf,
}

impl Host for Mod {
    fn name(&self) -> &str {
        "Local-Interactive"
    }
    fn default_key(&self) -> u8 {
        0x76 // F7
    }
    fn title_id(&self) -> u32 {
        0x7952_987A
    }
    fn file(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn one_file(&self) -> Option<PathBuf> {
        Some(self.data.join(ONE_FILE))
    }
    fn carried(&self, name: &str) -> Option<&'static [u8]> {
        let mut all = bundle::FILES.iter();
        all.find(|(n, _)| *n == name).map(|(_, bytes)| *bytes)
    }
    fn default_position(&self) -> u8 {
        1 // top, in the middle
    }
    fn credit(&self) -> Option<String> {
        Some(format!(
            "Local-Interactive {} · by Kindeeer",
            env!("CARGO_PKG_VERSION")
        ))
    }
    fn key(&self, name: &str) -> Option<u8> {
        page::keys::key(name)
    }
    fn key_name(&self, vk: u8) -> String {
        page::keys::key_name(vk)
    }
    fn last_input(&self) -> Option<LastInput> {
        hands::last_input()
    }
    fn pad_kind(&self) -> Option<bool> {
        hands::pad_kind()
    }
    fn note_input(&self, input: LastInput) {
        hands::note_input(input);
    }
    fn read_counts(&self, wanted: page::Wanted) -> bool {
        stats::ask(wanted, self.data.clone());
        true
    }
    fn follow_counts(&self, wanted: page::Wanted, first: bool, again: bool) {
        stats::follow(wanted, self.data.clone(), first, again);
    }
    fn here(&self) -> Option<page::Here> {
        here::here()
    }
    fn mark(&self, place: Option<(f32, f32)>) {
        if straight::can() {
            straight::want(place);
        } else if place.is_some() {
            page::on_game_map(false);
        }
    }
    fn marks_at_once(&self) -> bool {
        straight::will()
    }
    fn teleports(&self) -> bool {
        tele::can() && pace::comes()
    }
    fn teleport(&self, to: page::Teleport) {
        tele::want(to);
    }
    fn destination(&self) -> Option<(f32, f32)> {
        tele::goal()
    }
    fn played_ms(&self) -> Option<u64> {
        pace::played_ms()
    }
    fn profile(&self) -> [Option<f32>; 2] {
        profile::scores()
    }
    fn play(&self, wav: &'static [u8]) -> bool {
        sound::play(wav)
    }
    fn open_page(&self, url: &str) {
        let mut open = std::process::Command::new("xdg-open");
        open.arg(url);
        // (The browser is waited for elsewhere, so that nothing of it stays.)
        std::thread::spawn(move || {
            if let Err(why) = open.status() {
                tracing::warn!(%why, "the browser could not be opened");
            }
        });
    }
    fn set_toast_anchor(&self, anchor: u8) {
        show::set_anchor(anchor);
    }
    fn show_toast(&self, painter: Painter) {
        show::toast(Some(painter));
    }
    fn slide_toast(&self, off: u32) {
        show::slide(off);
    }
    fn hide_toast(&self) {
        show::toast(None);
    }
    fn show_board(&self, painter: Painter) {
        show::board(Some(painter));
    }
    fn hide_board(&self) {
        show::board(None);
    }
}

/// The mod's log is the host's for it, a line at a time.
struct Log;

impl Write for Log {
    fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
        /// (`LOG_INFO`.)
        const INFO: u8 = 2;
        for line in String::from_utf8_lossy(bytes).lines() {
            game::log(INFO, line);
        }
        Ok(bytes.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}

/// The folder the host names, wherever the game works from later.
fn folder(named: String) -> Option<PathBuf> {
    (!named.is_empty())
        .then(|| std::path::absolute(&named).ok())
        .flatten()
}

fn start(data: PathBuf, beside: Option<PathBuf>) {
    if let Err(why) = std::fs::create_dir_all(&data) {
        tracing::warn!(%why, "the mod's folder could not be made; nothing is kept");
    }
    let pack = page::PACK_FILE;
    // (Or among the mods, where the Windows mod has it beside its own file.)
    let mods = beside.as_deref().and_then(Path::parent);
    let places = [beside.as_deref(), Some(&data), mods];
    let places: Vec<PathBuf> =
        (places.into_iter().flatten().map(|d: &Path| d.join(pack))).collect();
    match page::open_pack(&places) {
        Ok(at) => tracing::info!(at = %at.display(), "the photo pack"),
        Err(why) => {
            tracing::warn!(%why, "no photo pack: the map's places show without their photos");
        }
    }
    static MOD: OnceLock<Mod> = OnceLock::new();
    page::set_host(MOD.get_or_init(|| Mod { data }));
    // (The settings read before the first key.)
    let _ = page::page_key();
    READY.store(true, Ordering::Release);
    show::run();
}

/// The mod began, and what the host tells of can be answered.
static READY: AtomicBool = AtomicBool::new(false);

/// What the host calls ends here, whatever happens in it.
fn guarded<T>(otherwise: T, f: impl FnOnce() -> T) -> T {
    if !READY.load(Ordering::Acquire) {
        return otherwise;
    }
    std::panic::catch_unwind(std::panic::AssertUnwindSafe(f)).unwrap_or(otherwise)
}

/// Each frame, on the game's thread for its scripts.
unsafe extern "C" fn tick(_: usize, _: u32, _: f64, _player_ready: bool) {
    /// The game runs: its image is as it stays.
    static RUNS: AtomicBool = AtomicBool::new(false);
    guarded((), || {
        if !RUNS.swap(true, Ordering::AcqRel)
            && let Some(h) = game::host()
        {
            here::found(h.title_base);
            let image = here::image();
            if image != 0 {
                std::thread::spawn(move || list::follow(image));
            }
        }
        pace::came();
        hands::keep_from_the_game();
        straight::on_the_games_thread();
        loot::on_the_games_thread();
        gps::on_the_games_thread();
        tele::on_the_games_thread();
        knows::on_the_games_thread();
        #[cfg(all(feature = "native-blip-test", not(feature = "native-custom-icons")))]
        native_blip_test::tick(_player_ready);
        #[cfg(feature = "native-custom-icons")]
        icons::on_the_games_thread();
    });
}

unsafe extern "C" fn overlay(_: usize, o: *const abi::Overlay) {
    guarded((), || {
        // SAFETY: the host's, for this call.
        if let Some(o) = unsafe { o.as_ref() } {
            unsafe { layers::draw(o) };
        }
    });
}

unsafe extern "C" fn on_key(_: usize, vk: u8, down: bool, _: u16, _: u8) -> bool {
    guarded(false, || hands::on_key(vk, down))
}

unsafe extern "C" fn on_mouse(_: usize, held: u8, dx: i32, dy: i32, wheel: i32) -> bool {
    guarded(false, || hands::on_mouse(u32::from(held), (dx, dy), wheel))
}

unsafe extern "C" fn on_gamepad(
    _: usize,
    slot: u32,
    connected: bool,
    pad: *mut abi::Pad,
) -> u32 {
    guarded(0, || {
        // SAFETY: the host's, for this call.
        unsafe { pad.as_ref() }.map_or(0, |p| hands::on_gamepad(slot, connected, p))
    })
}

unsafe extern "C" fn shutdown(_: usize) {
    guarded((), show::stop);
}

/// The host begins the mod.
///
/// # Safety
/// The host calls it, with what its interface says.
#[unsafe(no_mangle)]
pub unsafe extern "C" fn pengvin_mod_entry(
    host: *const abi::Host,
    callbacks: *mut abi::Callbacks,
) -> bool {
    // SAFETY: as the caller has it.
    if callbacks.is_null() || !unsafe { game::keep(host) } {
        return false;
    }
    let begun = std::panic::catch_unwind(|| {
        let h = game::host()?;
        let _ = tracing_subscriber::fmt()
            .with_writer(|| Log)
            .with_ansi(false)
            .without_time()
            .with_max_level(tracing::Level::INFO)
            .try_init();
        // SAFETY: the host's texts, during its call.
        let (data, beside) = unsafe { (h.data_dir.read(), h.mod_dir.read()) };
        tracing::info!(
            version = env!("CARGO_PKG_VERSION"),
            interface = h.size,
            game = format_args!("{:#x}", h.title_timestamp),
            size = format_args!("{:#x}", h.title_image_size),
            "Local-Interactive by Kindeeer (github.com/Kindeeer)"
        );
        let Some(data) = folder(data) else {
            tracing::warn!("the host gave no folder for the mod; it does nothing");
            return None;
        };
        let beside = folder(beside);
        let thread = std::thread::Builder::new().name("li-start".into());
        thread.spawn(move || start(data, beside)).ok()
    });
    if !matches!(begun, Ok(Some(_))) {
        return false;
    }
    // SAFETY: the host's, to be written now.
    unsafe {
        callbacks.write(abi::Callbacks {
            size: size_of::<abi::Callbacks>() as u32,
            user: 0,
            tick: Some(tick),
            overlay: Some(overlay),
            on_key: Some(on_key),
            on_mouse: Some(on_mouse),
            on_gamepad: Some(on_gamepad),
            shutdown: Some(shutdown),
        });
    }
    true
}
