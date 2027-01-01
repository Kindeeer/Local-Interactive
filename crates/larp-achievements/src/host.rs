//! What the achievements need from the program they run in: VODKA's layer
//! (`larp-hle`), which draws them in its own overlay, or a mod, which draws
//! them in a window of its own. Set once with [`set_host`]; until then
//! (and in tests) nothing shows and no file is known.

use std::path::PathBuf;
use std::sync::OnceLock;

/// A picture painted for the overlay: `pixels` row by row, `mask` (when
/// given) the pixels that are part of it, `alpha` (when given) how opaque
/// each of those is, 0 to 255 (else wholly).
pub struct Image {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<[u8; 3]>,
    pub mask: Option<Vec<bool>>,
    pub alpha: Option<Vec<u8>>,
}

/// Paints the picture for an output `width` x `height`; `None` if it does
/// not fit. Called again whenever the output changes or the picture is
/// shown anew.
pub type Painter = std::sync::Arc<dyn Fn(u32, u32) -> Option<Image> + Send + Sync>;

/// What was used last, for the button prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LastInput {
    KeyboardMouse,
    Pad,
    PlayStationPad,
}

/// Where the player is in the world, in metres, and which way they look
/// (east and north, one long); `z` how high their feet are, about, in
/// metres over the sea.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Here {
    pub x: f32,
    pub y: f32,
    pub z: f32,
    pub ahead: (f32, f32),
}

/// A screen: its number, from 1 on, as Windows counts them, the name its
/// maker gave it (empty: it has none), its size in pixels, whether it is
/// Windows' main one, and whether the game is on it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Screen {
    pub number: u8,
    pub name: String,
    pub width: u32,
    pub height: u32,
    pub main: bool,
    pub game: bool,
}

/// `Host::slide_toast`'s notice wholly out of sight.
pub const SLIDE_GONE: u32 = 4096;

/// Where the player is to be taken at once.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Teleport {
    pub x: f32,
    pub y: f32,
    /// How high it is, where that is known.
    pub z: Option<f32>,
    /// How high what is known around there is, the lowest of it: where `z` is
    /// not known, what is much higher is a roof.
    pub street: Option<f32>,
    /// It is a thing to pick up: as near as one can stand. Else somewhere
    /// beside it, out in the open.
    pub close: bool,
    /// It may be under water: the player is put there, not up on it.
    pub under: bool,
}

/// The game's own picture, with nothing of ours: `bgra` row by row, four bytes
/// each (blue, green, red, 255).
pub struct Shot {
    pub width: u32,
    pub height: u32,
    pub bgra: Vec<u8>,
}

/// The program around the achievements.
pub trait Host: Send + Sync {
    /// The program's name, for the settings' file ("VODKA").
    fn name(&self) -> &str {
        "VODKA"
    }
    /// Who made it, small at the page's bottom right; none by default.
    fn credit(&self) -> Option<String> {
        None
    }
    /// Where notices show unless the settings say: 0 top right, 1 top
    /// middle, 2 bottom middle, 3 bottom right.
    fn default_position(&self) -> u8 {
        0
    }
    /// The key that shows the page unless the settings name another.
    fn default_key(&self) -> u8 {
        0x73 // F4
    }
    /// The running title's id (for its built-in list).
    fn title_id(&self) -> u32;
    /// Where a file of the achievements' named `name` lives; `None` while
    /// that is not known.
    fn file(&self, name: &str) -> Option<PathBuf>;
    /// The one file that has them all as its parts, when the program keeps
    /// them so; `file` is not asked then for what is written.
    fn one_file(&self) -> Option<PathBuf> {
        None
    }
    /// A picture or sound the program carries, by the name it would have as
    /// a file (`achievements-icons/1.png`).
    fn carried(&self, _name: &str) -> Option<&'static [u8]> {
        None
    }
    /// The language the game is told to use, if the program sets one.
    fn game_language(&self) -> Option<String> {
        None
    }
    /// A key's virtual-key code from its name (`F4`, `Tab`...).
    fn key(&self, name: &str) -> Option<u8>;
    /// A key's name, as on its key.
    fn key_name(&self, vk: u8) -> String;
    /// What was used last.
    fn last_input(&self) -> Option<LastInput>;
    /// The pad that is connected: whether a PlayStation one.
    fn pad_kind(&self) -> Option<bool> {
        None
    }
    /// Tells the program the user switched to `input`.
    fn note_input(&self, _input: LastInput) {}
    /// The game's own picture of a button (its prompt icon `number`, the
    /// PlayStation look when `playstation`), once the game has loaded them.
    fn button_picture(
        &self,
        _playstation: bool,
        _number: u32,
    ) -> Option<larp_formats::gfx::Picture> {
        None
    }
    /// Starts reading the counts the running game keeps, for the checklist:
    /// they come through `counts_read`. False when the program cannot.
    fn read_counts(&self, _wanted: crate::Wanted) -> bool {
        false
    }
    /// As `read_counts`, a little later and more than once: a save may be
    /// being loaded (surely so when it is the `first`; when it is not, the
    /// title tells `again` what it told of the one before), and what the game
    /// has of it is there only for a moment. It comes through `counts_read`
    /// when it is found.
    fn follow_counts(&self, _wanted: crate::Wanted, _first: bool, _again: bool) {}
    /// The screens there are, the game's among them, for the page to be put
    /// on one of the others.
    fn screens(&self) -> Vec<Screen> {
        Vec::new()
    }
    /// Where the player is now, and which way they look, for the map.
    fn here(&self) -> Option<Here> {
        None
    }
    /// The place there is the one chosen on the page: its map's cursor may be
    /// taken there already, so that [`Host::mark`] is quick. None: none is.
    fn aim(&self, _place: Option<(f32, f32)>) {}
    /// Sets the place there as the destination on the game's own map: behind
    /// the page while the game is paused for it, else once the page is shut.
    /// None: the one that still waits is not to be set.
    fn mark(&self, _place: Option<(f32, f32)>) {}
    /// Whether `mark` sets it at once, with nothing opened or paused for it.
    fn marks_at_once(&self) -> bool {
        false
    }
    /// Whether the player can be taken elsewhere at once.
    fn teleports(&self) -> bool {
        false
    }
    /// Takes the player there, once the page is shut and the game goes on.
    fn teleport(&self, _to: Teleport) {}
    /// Leaves the game's own map, which the player has open, for the game to
    /// go on. (A teleport waits for that.)
    fn leave_map(&self) {}
    /// Where the destination on the game's own map is, if there is one.
    fn destination(&self) -> Option<(f32, f32)> {
        None
    }
    /// How long the game went on (its clocks running: not paused, not in
    /// its menus) since the program started, in milliseconds; None where
    /// that cannot be told. The places' timers go by it.
    fn played_ms(&self) -> Option<u64> {
        None
    }
    /// The criminal profiles of Jason and Lucia (-100 to +10), as far as
    /// they are known now; asking looks for them where they are not.
    fn profile(&self) -> [Option<f32>; 2] {
        [None, None]
    }
    /// Plays a WAV (16 bits, as loud as it is to be), in place of the one
    /// that plays; false: the program has no way of its own, and Windows
    /// plays it.
    fn play(&self, _wav: &'static [u8]) -> bool {
        false
    }
    /// Whether pictures of the game can be taken, with nothing of ours in
    /// them.
    fn photographs(&self) -> bool {
        false
    }
    /// What the game shows now, no larger than `most`. It takes a moment: on
    /// a thread of its own.
    fn photograph(&self, _most: (u32, u32)) -> Option<Shot> {
        None
    }
    /// The folder the player's own photos are kept in, made as it is needed.
    fn photos(&self) -> Option<PathBuf> {
        None
    }
    /// Opens a web page in the user's browser (or a folder); nothing else goes online.
    fn open_page(&self, _url: &str) {}
    /// Where notices show: 0 top right, 1 top left, 2 bottom right, 3 bottom left.
    fn set_toast_anchor(&self, anchor: u8);
    /// Shows (or repaints) the notice.
    fn show_toast(&self, painter: Painter);
    /// Moves the notice off its place: 0 shown, `SLIDE_GONE` out of sight.
    fn slide_toast(&self, off: u32);
    /// Waits until the next frame of the notice is worth painting.
    fn wait_frame(&self) {
        std::thread::sleep(std::time::Duration::from_millis(16));
    }
    fn hide_toast(&self);
    /// Shows (or repaints) the page.
    fn show_board(&self, painter: Painter);
    fn hide_board(&self);
}

/// Nothing to show on and no files: tests, and before [`set_host`].
struct NoHost;

impl Host for NoHost {
    // (The tests' pictures have the mod's name.)
    #[cfg(test)]
    fn name(&self) -> &str {
        "Local-Interactive"
    }
    #[cfg(test)]
    fn credit(&self) -> Option<String> {
        Some("Local-Interactive 7.0.0 · by Kindeeer".into())
    }
    fn title_id(&self) -> u32 {
        0
    }
    fn file(&self, _: &str) -> Option<PathBuf> {
        None
    }
    fn key(&self, name: &str) -> Option<u8> {
        crate::keys::key(name)
    }
    fn key_name(&self, vk: u8) -> String {
        crate::keys::key_name(vk)
    }
    fn last_input(&self) -> Option<LastInput> {
        None
    }
    fn set_toast_anchor(&self, _: u8) {}
    fn show_toast(&self, _: Painter) {}
    fn slide_toast(&self, _: u32) {}
    fn hide_toast(&self) {}
    fn show_board(&self, _: Painter) {}
    fn hide_board(&self) {}
}

static HOST: OnceLock<&'static dyn Host> = OnceLock::new();

/// Sets the program around the achievements; only the first call counts.
pub fn set_host(host: &'static dyn Host) {
    let _ = HOST.set(host);
}

pub(crate) fn host() -> &'static dyn Host {
    HOST.get().copied().unwrap_or(&NoHost)
}
