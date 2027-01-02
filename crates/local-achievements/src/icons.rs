//! Our places as icons of the game's own map and minimap: the game is asked
//! for an icon at each, with a picture of ours and what it is called, and
//! draws them as it does its own. They stay where they are at any speed, the
//! map's cross is drawn to them, and one can be chosen as the destination.
//!
//! None is left once neither the map nor the minimap shows: with ours there
//! the game now and then had one of them all over the screen (at 4K, soon
//! after a save was loaded; whichever style they had). The minimap's are
//! drawn by the game too, and the destination is set as one without an icon
//! if its own goes.
//!
//! No file of the game's is touched, and none of its code: the pictures and
//! what tells of them are in the running game's memory, where its own are,
//! and gone with it. (They are not in its saves.) What is called is of one
//! build of the game (1.0.2.1), and called only where its code is, byte for
//! byte, the one known; elsewhere, or should it not work, the places are
//! drawn over the map by us (`overlay`).
//!
//! It is all done on the game's own thread, where that asks for its pad or
//! its keys, some of it each frame; which icons there are to be is found on
//! the thread of the window over the map.

use std::collections::{HashMap, HashSet};
use std::ffi::CString;
use std::hash::{DefaultHasher, Hash, Hasher};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use larp_achievements::Sign;

use crate::input::{read_into, read_u32, read_u64};
use crate::straight::sum;

/// Whether another mod's jump stands in front of `at`.
#[cfg(windows)]
fn someone_in_front(at: usize) -> bool {
    crate::native::elsewhere(at)
}

#[cfg(not(windows))]
fn someone_in_front(at: usize) -> bool {
    let mut b = [0u8; 12];
    read_into(at, &mut b)
        && (b[0] == 0xe9
            || (b[0] == 0xff && b[1] == 0x25)
            || (b[0] == 0x48 && b[1] == 0xb8 && b[10] == 0xff && b[11] == 0xe0))
}

fn put_bytes(at: usize, bytes: &[u8]) -> bool {
    #[cfg(windows)]
    {
        // SAFETY: the caller has the game's memory to write, as it always had.
        unsafe { std::ptr::copy_nonoverlapping(bytes.as_ptr(), at as *mut u8, bytes.len()) };
        true
    }
    #[cfg(not(windows))]
    {
        // SAFETY: as the caller has it; the host writes what can be written.
        unsafe { crate::mem::write_bytes(at, bytes) }
    }
}

fn copy_bytes(from: usize, to: usize, len: usize) -> bool {
    if len == 0 {
        return true;
    }
    let mut bytes = vec![0u8; len];
    read_into(from, &mut bytes) && put_bytes(to, &bytes)
}

fn bump_u8(at: usize) {
    let mut byte = [0u8; 1];
    if read_into(at, &mut byte) {
        byte[0] = byte[0].wrapping_add(1);
        put_bytes(at, &byte);
    }
}

fn store_list_pointer(at: usize, value: usize) -> bool {
    #[cfg(windows)]
    {
        // SAFETY: as the game had it: the pointer word of one of its lists.
        unsafe { (*((at) as *const AtomicUsize)).store(value, Ordering::SeqCst) };
        true
    }
    #[cfg(not(windows))]
    {
        put_bytes(at, &value.to_le_bytes())
    }
}

fn store_count(at: usize, value: u16) -> bool {
    #[cfg(windows)]
    {
        // SAFETY: as the game had it: the count word of one of its lists.
        unsafe { (*((at) as *const std::sync::atomic::AtomicU16)).store(value, Ordering::SeqCst) };
        true
    }
    #[cfg(not(windows))]
    {
        put_bytes(at, &value.to_le_bytes())
    }
}

fn bump_held(at: usize) {
    #[cfg(windows)]
    {
        // SAFETY: as the game had it: how many hold this icon.
        unsafe { (*((at) as *const AtomicU8)).fetch_add(1, Ordering::SeqCst) };
    }
    #[cfg(not(windows))]
    bump_u8(at);
}

/// The game's functions: makes an icon of a style at a place, finds one by
/// its number, takes it away, gives it another style on top, and what it is
/// called; makes such a text, and lets it go.
const MAKE: usize = 0xc1_c150;
const FIND: usize = 0xc1_a850;
const TAKE: usize = 0x1f_13d0;
const CHANGE: usize = 0xc1_bb10;
const CALL: usize = 0xc1_b770;
const TEXT: usize = 0x375_e010;
const NO_TEXT: usize = 0xc1_b950;
/// Room in its memory; a picture for its screen; a book of pictures, a
/// picture put into one, whether there is one of a name, and one put among
/// those it draws from.
const ROOM: usize = 0x4f9_7130;
const PICTURE: usize = 0x34_beb0;
const BOOK: usize = 0x1d5_a370;
const INTO: usize = 0x5c0_61f0;
const IS_THERE: usize = 0x1d5_a310;
const KEEP: usize = 0x1d5_a3e0;
/// Its icons are only touched between these two.
const LOCK: usize = 0x4b40;
const UNLOCK: usize = 0x4d9_dab0;
/// (Not called; how the two lists below are looked through.)
const LOOK_SPRITE: usize = 0x1cc_3750;
const LOOK_STYLE: usize = 0x13c_ac80;
/// Mods with icons of their own put a jump in front of these two, answer for
/// theirs and leave the rest, ours too, to the game: then only what is behind
/// the jump is looked at, from `BEHIND` on, and what `sum` makes of that.
const LOOKS_THROUGH: [(usize, u64); 2] = [
    (LOOK_SPRITE, 0x9466_374e_8a48_83ef),
    (LOOK_STYLE, 0xa5ea_5d9e_23e3_f678),
];
const BEHIND: usize = 20;
/// So much of each is looked at, and what `sum` makes of it.
const LONG: usize = 0x40;
/// There the first of the two asks for its thread's own memory, in nine
/// bytes that builds of the game change each in its way: not looked at.
const THREADS: std::ops::Range<usize> = 0x12..0x1b;
const CODE: [(usize, u64); 17] = [
    (MAKE, 0xec13_da9c_b440_2043),
    (FIND, 0xaea2_a951_b4b0_7b9a),
    (TAKE, 0x2a07_5290_b5c7_c4aa),
    (CHANGE, 0x182a_b780_6781_9b63),
    (CALL, 0x7c16_7cf4_31a4_22fc),
    (TEXT, 0xe918_69b9_a125_1d73),
    (NO_TEXT, 0xf023_d588_84aa_0f4d),
    (ROOM, 0x1a16_989e_3273_48d3),
    (PICTURE, 0x92ed_a645_e5b1_99f1),
    (BOOK, 0x29b2_e77e_73ce_1499),
    (INTO, 0x081d_3cbf_5ebb_6a8c),
    (IS_THERE, 0x120e_868a_9dc0_9927),
    (KEEP, 0x9f4f_31a6_f820_eee7),
    (LOCK, 0x1bcb_fa1f_2c90_83d2),
    (UNLOCK, 0x1512_f5f7_4941_012a),
    (LOOK_SPRITE, 0x93e4_8519_fa64_7be8),
    (LOOK_STYLE, 0xab5c_b49f_61ca_84b4),
];

/// What is locked; the icons; all books, and what they are of.
const LOCKED: usize = 0xaad_44e0;
const ICONS: usize = 0x999_abd0;
const BOOKS: usize = 0xab4_2e88;
const BOOKS_OF: usize = 0x61c_f7c0;
/// The two lists, in order of their keys: what there is to draw (sprites),
/// and how icons are (styles). Where each is, then how many it has.
const SPRITES: usize = 0x999_a9c8;
const STYLES: usize = 0x999_aa00;
/// One of a list: its key first.
const SPRITE: usize = 16;
const STYLE: usize = 40;
/// Ours have keys above all of the game's own, one after the other.
const OURS: u32 = 0xffff_0000;
/// So many different pictures at the most (all there can be of what is not
/// done are some 1330).
const PICTURES: usize = 1600;
/// From so many on, those that stand for several look like one.
const FEW: usize = 1400;
/// How large their pictures are, in pixels: the game's own map sprites are
/// 128, and larger at so many lines of its window and above.
const SIDES: (i32, usize, usize) = (1440, 128, 192);

/// The game's own style ours are put on (a safehouse's), and its sprite,
/// which ours are made like; and the one of its shops, which are not at the
/// minimap's edge when far.
const BASE: u32 = 0xfa79_d23f;
const LIKE: u32 = 0x9386_a142;
const SHOPS: u32 = 0xff09_764c;
/// What a style is made of: a sprite, a colour (of the sign, and of what is
/// under it), how its sign thins to a dot as the map is zoomed out, and
/// where it shows; and the last with this in it.
const OF_SPRITE: usize = 0x631_61f0;
const OF_COLOUR: usize = 0x631_63c0;
const OF_ZOOM: usize = 0x631_a590;
const OF_WHERE: usize = 0x631_a200;
/// The gun stores' zoom range: hidden far out, a dot, then the whole sign.
const GUN_ZOOM: u32 = 0xc695_ebb8;
const NEAR_ONLY: u32 = -5i32 as u32;
/// In that, for the world itself (an icon of the shops' is seen there from
/// some 25 m on): what it is told by, and that it is not seen, as ours are.
const IN_THE_WORLD: u32 = 0xc06e_0b70;
const NEVER: u32 = -88i32 as u32;
/// What a place is told by, and of which kind.
const PLACE_OF: usize = 0x66e_0090;
const PLACE_KIND: u16 = 0x168;
/// In a sprite: its book, the picture in it, and two more that ours have
/// not (what is under it, and a second one).
const SPRITE_LONG: usize = 0x70;
const SPRITE_BOOK: usize = 8;
const SPRITE_PICTURE: usize = 0x40;
const SPRITE_NONE: [usize; 2] = [0x54, 0x5c];
/// In a sprite: its picture's width and height, twice, in pixels.
const SPRITE_SIDE: std::ops::Range<usize> = 0x20..0x30;
/// In an icon: its sprite's key, its number, its own scale, and by how many
/// it is held.
const ICON_SPRITE: usize = 0x100;
const ICON_NUMBER: usize = 0x140;
const ICON_HELD: usize = 0x149;
const ICON_SCALE: usize = 0xE8;
/// How large ours are: the icon's own scale multiplies the game's normal
/// map style (0.9). At 1.0 the 128-pixel pictures match its own markers,
/// and the game's hover modifier scales them together without inflating
/// the map's selector ring.
const SCALE: f32 = 1.0;
/// For so many frames the icon's own scale is set again after it is made,
/// before the game finishes setting up its style.
const SETTLING: u8 = 3;

/// In one frame so many icons come or go (all go as the map and minimap
/// shut), and so many pictures are made.
const A_FRAME: usize = 48;
const PICTURES_A_FRAME: usize = 2;
/// For so many frames the destination is looked after, its icon gone.
const LEFT: u32 = 90;
/// How often it is looked whether they are all there still.
const LOOKS: Duration = Duration::from_secs(1);
/// The one chosen as the destination stays for so long though it is to go:
/// by then the thread that finds them knows of it.
const STAYS: Duration = Duration::from_secs(2);
/// So near the destination an icon is it (metres).
const IT: f32 = 1.5;
/// So many that could not be made in a row, and it is left.
const FAILS: u32 = 40;
/// Its lists may be as they are not known for so many frames: a save is
/// being loaded.
const WAITED: u32 = 1200;

/// An icon there is to be.
struct Want {
    place: usize,
    at: [f32; 3],
    look: u64,
    scale: f32,
    name: CString,
}

/// A picture not made yet.
struct Picture {
    look: u64,
    side: u16,
    px: Vec<u8>,
}

/// What is asked for since the game's thread last looked.
#[derive(Default)]
struct Asked {
    icons: Option<Vec<Want>>,
    pictures: Vec<Picture>,
}

static ASKED: Mutex<Asked> = Mutex::new(Asked {
    icons: None,
    pictures: Vec::new(),
});
/// Something is asked for, or not done yet.
static WAITS: AtomicBool = AtomicBool::new(false);
/// The destination may have changed: look at once for one of ours.
static LOOK_NOW: AtomicBool = AtomicBool::new(false);

/// The destination was just set: look at once for whether it is one of ours.
pub fn look_soon() {
    LOOK_NOW.store(true, Ordering::Release);
    WAITS.store(true, Ordering::Release);
}
/// 0: not looked yet, 1: the game can be asked, 2: not this one.
static CAN: AtomicU8 = AtomicU8::new(0);
/// The place whose icon is the destination, plus one; 0: none is.
static CHOSEN: AtomicUsize = AtomicUsize::new(0);
/// The numbers the game gave our icons, and their places.
static NUMBERS: Mutex<Vec<(u32, usize)>> = Mutex::new(Vec::new());

/// Whether `code` is how the function at `at` begins, `is` being what `sum`
/// makes of the game's own; `jumps`: whether another mod is in front of it.
fn known(at: usize, is: u64, code: &mut [u8; LONG], jumps: impl Fn() -> bool) -> bool {
    if at == LOCK {
        code[THREADS].fill(0);
    }
    if sum(code) == is {
        return true;
    }
    let behind = LOOKS_THROUGH.iter().find(|l| l.0 == at).map(|l| l.1);
    let changed = behind == Some(sum(&code[BEHIND..])) && jumps();
    if changed {
        tracing::info!(
            at = format_args!("{at:#x}"),
            "another mod has icons of its own"
        );
    }
    changed
}

/// Whether the game can be asked for icons.
pub fn can() -> bool {
    match CAN.load(Ordering::Acquire) {
        0 => {
            let image = crate::here::image();
            if image == 0 {
                return false;
            }
            let can = CODE.iter().all(|&(at, is)| {
                let mut code = [0u8; LONG];
                read_into(image + at, &mut code)
                    && known(at, is, &mut code, || someone_in_front(image + at))
            });
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "asking the game for icons");
            can
        }
        can => can == 1,
    }
}

/// For the pilot: the places drawn by us, as if the game could not.
#[cfg(feature = "pilot")]
pub static OFF: AtomicBool = AtomicBool::new(false);

/// There is no room for more pictures (each theme and size of the icons has
/// its own): from then on the places are drawn by us.
static FULL: AtomicBool = AtomicBool::new(false);

/// Whether the game draws our places: chosen so, it can, and it comes for
/// what it is asked (else nobody would draw them).
pub fn drawn_by_the_game() -> bool {
    #[cfg(feature = "pilot")]
    if OFF.load(Ordering::Acquire) {
        return false;
    }
    larp_achievements::signs_by_the_game()
        && can()
        && crate::pause::comes()
        && !FULL.load(Ordering::Acquire)
}

fn give_up(why: &'static str) {
    CAN.store(2, Ordering::Release);
    tracing::warn!(why, "the game is asked for no more icons");
}

/// The place whose icon is the destination.
pub fn chosen() -> Option<usize> {
    CHOSEN.load(Ordering::Acquire).checked_sub(1)
}

/// The place whose icon has this number of the game's.
pub fn place_of(number: u32) -> Option<usize> {
    let all = NUMBERS.lock().unwrap_or_else(PoisonError::into_inner);
    all.iter().find(|n| n.0 == number).map(|n| n.1)
}

/// What was asked for last, on the thread that asks.
#[derive(Default)]
pub struct Asks {
    last: Vec<(usize, u64)>,
    pictures: HashSet<u64>,
    /// How large they are; 0: none was made yet.
    side: usize,
}

impl Asks {
    /// There are to be icons for these, and no others; the game's window is
    /// so many `lines` high, and a height that is not known this.
    pub fn want(&mut self, signs: &[Sign], lines: i32, height: f32) {
        self.want_at(signs, lines, height, 1.0);
    }

    /// The same, every icon `factor` times as large (the minimap's are
    /// smaller than the map's).
    pub fn want_at(&mut self, signs: &[Sign], lines: i32, height: f32, factor: f32) {
        let look_at = |s: &Sign| {
            let look = s.look();
            if factor == 1.0 {
                return look;
            }
            let mut h = DefaultHasher::new();
            (look, factor.to_bits()).hash(&mut h);
            h.finish()
        };
        let now: Vec<(usize, u64)> = signs.iter().map(|s| (s.place, look_at(s))).collect();
        if now == self.last {
            return;
        }
        if self.side == 0 {
            self.side = if lines > SIDES.0 { SIDES.2 } else { SIDES.1 };
        }
        let mut pictures = Vec::new();
        let mut icons = Vec::with_capacity(signs.len());
        // (Larger than usual they have more pixels, too.)
        let size = larp_achievements::icons_size();
        let side = if size > 1.0 { SIDES.2 } else { self.side };
        for s in signs {
            let (mut s, mut look) = (*s, look_at(s));
            if self.pictures.len() >= FEW && !self.pictures.contains(&look) {
                s = s.alone();
                look = look_at(&s);
            }
            if !self.pictures.contains(&look) {
                let px = (self.pictures.len() < PICTURES).then(|| s.picture(side));
                let Some(px) = px.flatten() else {
                    if self.pictures.len() >= PICTURES && !FULL.swap(true, Ordering::AcqRel) {
                        tracing::info!("no room for more pictures of icons");
                    }
                    continue;
                };
                pictures.push(Picture {
                    look,
                    side: side as u16,
                    px,
                });
                self.pictures.insert(look);
            }
            icons.push(Want {
                place: s.place,
                at: [s.at.0, s.at.1, s.at.2.unwrap_or(height)],
                look,
                scale: SCALE * size * factor,
                name: CString::new(s.name()).unwrap_or_default(),
            });
        }
        self.last = now;
        let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
        asked.icons = Some(icons);
        asked.pictures.append(&mut pictures);
        WAITS.store(true, Ordering::Release);
    }
}

/// An icon there is.
struct Icon {
    at: [f32; 3],
    number: u32,
    look: u64,
    scale: f32,
    settling: u8,
}

/// A list of the game's with room at its end for ours.
struct List {
    /// Where it is told of in the image, and how long one of it is.
    at: usize,
    each: usize,
    /// Ours, as they are in it; where we put it last, how many of the game's
    /// are in it, and how many it was told to have in all.
    ours: Vec<Vec<u8>>,
    is: usize,
    theirs: usize,
    told: usize,
}

impl List {
    const fn new(at: usize, each: usize) -> List {
        List {
            at,
            each,
            ours: Vec::new(),
            is: 0,
            theirs: 0,
            told: 0,
        }
    }

    /// Where it is now and how many it has.
    fn now(&self, image: usize) -> Option<(usize, usize)> {
        let from = read_u64(image + self.at)? as usize;
        let n = (read_u32(image + self.at + 8)? & 0xffff) as usize;
        (from > 0x1_0000 && (100..20_000).contains(&n)).then_some((from, n))
    }

    /// Whether it is as we left it.
    fn is_ours(&self, image: usize) -> bool {
        self.is != 0 && self.now(image) == Some((self.is, self.told))
    }

    /// Sees to it that it has room for ours, and all of them. On the game's
    /// thread, once in a frame at the most.
    ///
    /// # Safety
    /// The game's code is the one known (`can`).
    unsafe fn ready(&mut self, game: &Game) -> Ready {
        if self.is_ours(game.image) {
            if self.told < self.theirs + self.ours.len() {
                self.tell(game.image);
            }
            return Ready::Yes;
        }
        // It is the game's own: the first time, or as it loaded it anew. A
        // longer one is put in its place.
        let Some((from, n)) = self.now(game.image) else {
            return Ready::No;
        };
        let Some(theirs) = in_order(from, n, self.each) else {
            return Ready::No;
        };
        // SAFETY: what is copied is the list as long as it says it is, into
        // room made for it by the game (which frees it as its own).
        unsafe {
            let to = game.room((n + PICTURES) * self.each);
            if to == 0 || !copy_bytes(from, to, theirs * self.each) {
                return Ready::No;
            }
            for (i, one) in self.ours.iter().enumerate() {
                if !self.put(to, theirs + i, one) {
                    return Ready::No;
                }
            }
            if !store_list_pointer(game.image + self.at, to) {
                return Ready::No;
            }
            self.is = to;
        }
        // (How many it has is told in a later frame: something may be
        // looking through the one before, which stays.)
        self.theirs = theirs;
        self.told = n;
        Ready::Soon
    }

    /// Adds one, its key the next of ours; the list is ready, and has room.
    fn add(&mut self, game: &Game, one: Vec<u8>) -> bool {
        if !self.put(self.is, self.theirs + self.ours.len(), &one) {
            return false;
        }
        self.ours.push(one);
        self.tell(game.image);
        true
    }

    fn put(&self, list: usize, i: usize, one: &[u8]) -> bool {
        debug_assert_eq!(one.len(), self.each);
        put_bytes(list + i * self.each, one)
    }

    /// Tells it how many it has.
    fn tell(&mut self, image: usize) {
        let told = self.theirs + self.ours.len();
        if store_count(image + self.at + 8, told as u16) {
            self.told = told;
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum Ready {
    Yes,
    /// In the next frame.
    Soon,
    No,
}

/// How many of a list are the game's, if it is in order: any of ours are
/// after all of them.
fn in_order(from: usize, n: usize, each: usize) -> Option<usize> {
    let mut all = vec![0u8; n * each];
    if !read_into(from, &mut all) {
        return None;
    }
    let keys: Vec<u32> = (all.chunks_exact(each))
        .map(|o| u32::from_le_bytes([o[0], o[1], o[2], o[3]]))
        .collect();
    (keys.windows(2).all(|k| k[0] < k[1])).then(|| keys.partition_point(|&k| k < OURS))
}

/// The game's functions, by its image.
struct Game {
    image: usize,
}

#[cfg(windows)]
type One = unsafe extern "system" fn(usize) -> usize;
#[cfg(not(windows))]
type One = unsafe extern "win64" fn(usize) -> usize;
#[cfg(windows)]
type Two = unsafe extern "system" fn(usize, usize) -> usize;
#[cfg(not(windows))]
type Two = unsafe extern "win64" fn(usize, usize) -> usize;
#[cfg(windows)]
type Three = unsafe extern "system" fn(usize, usize, usize) -> usize;
#[cfg(not(windows))]
type Three = unsafe extern "win64" fn(usize, usize, usize) -> usize;
#[cfg(windows)]
type Four = unsafe extern "system" fn(usize, usize, usize, usize) -> usize;
#[cfg(not(windows))]
type Four = unsafe extern "win64" fn(usize, usize, usize, usize) -> usize;
#[cfg(windows)]
type Ten = unsafe extern "system" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> usize;
#[cfg(not(windows))]
type Ten = unsafe extern "win64" fn(
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
    usize,
) -> usize;

/// Calls the game's function at `at`, as a `$kind`.
#[cfg(windows)]
macro_rules! ask {
    ($game:expr, $kind:ty, $at:expr, $($with:expr),*) => {
        std::mem::transmute::<usize, $kind>($game.image + $at)($($with),*)
    };
}

#[cfg(not(windows))]
macro_rules! ask {
    ($game:expr, $kind:ty, $at:expr, $($with:expr),*) => {
        crate::mem::game($game.image + $at, || {
            let f: $kind = std::mem::transmute($game.image + $at);
            f($($with),*)
        })
        .unwrap_or(0)
    };
}

impl Game {
    /// Room for so many bytes, the game's own.
    ///
    /// # Safety
    /// As all below: the game's code is the one known (`can`), and the
    /// thread is one of the game's.
    unsafe fn room(&self, long: usize) -> usize {
        // SAFETY: as the caller has it.
        unsafe { ask!(self, One, ROOM, long) }
    }

    /// The one of a list with this key.
    fn one_of(&self, list: usize, each: usize, key: u32) -> Option<usize> {
        let (from, n) = List::new(list, each).now(self.image)?;
        let mut all = vec![0u8; n * each];
        let there = read_into(from, &mut all);
        let is = |one: &[u8]| one.starts_with(&key.to_le_bytes());
        (all.chunks_exact(each).position(is))
            .filter(|_| there)
            .map(|i| from + i * each)
    }

    /// The game's own sprite ours are made like.
    fn sprite(&self) -> Option<[u8; SPRITE_LONG]> {
        let at = read_u64(self.one_of(SPRITES, SPRITE, LIKE)? + 8)? as usize;
        let mut sprite = [0u8; SPRITE_LONG];
        read_into(at, &mut sprite).then_some(sprite)
    }

    /// The part of the shops' style that has them on the minimap only where
    /// it shows them, and never in the world: one of our own like it, for
    /// theirs may go. (What it is, how many more there are of it, twice, and
    /// where those are.)
    fn near_only(&self) -> Option<u64> {
        let style = self.one_of(STYLES, STYLE, SHOPS)?;
        let (n, parts) = (read_u32(style + 0x14)?, read_u64(style + 0x18)? as usize);
        (0..n.min(64) as usize)
            .filter_map(|i| read_u64(parts + i * 8))
            .find(|&p| {
                read_u64(p as usize) == Some((self.image + OF_WHERE) as u64)
                    && read_u32(p as usize + 8) == Some(NEAR_ONLY)
            })
            .and_then(|p| {
                let mut part = [0u64; 4];
                for (i, w) in part.iter_mut().enumerate() {
                    *w = read_u64(p as usize + i * 8)?;
                }
                let more = (part[2] & 0xffff) as usize;
                let mut list = vec![0u8; more.min(64) * 12];
                if more > 64 || !read_into(part[3] as usize, &mut list) {
                    return None;
                }
                let mut words = vec![0u32; more.max(1) * 3];
                for (w, b) in words.iter_mut().zip(list.chunks_exact(4)) {
                    *w = u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
                }
                let mut world = words.chunks_exact_mut(3);
                world.find(|one| one[0] == IN_THE_WORLD)?[2] = NEVER;
                part[3] = words.leak().as_ptr() as u64;
                let part: &'static [u64; 4] = Box::leak(Box::new(part));
                Some(part.as_ptr() as u64)
            })
    }

    /// Hands the game a picture under a name; the book it is in.
    unsafe fn picture(&self, name: u32, picture: &Picture) -> Option<u64> {
        let books = self.image + BOOKS;
        if read_u64(books) != Some((self.image + BOOKS_OF) as u64) {
            return None;
        }
        let book = 0x4c6f_6361_0000_0000 | u64::from(name);
        let (side, px) = (picture.side.to_le_bytes(), &picture.px);
        // How wide and high, one of it, of one size, its kind (four bytes a
        // pixel), all of it.
        let told: [u8; 16] = [
            side[0], side[1], side[0], side[1], 1, 0, 1, 0x1c, 0xff, 0, 1, 0, 0, 0, 0, 0,
        ];
        let from = [px.as_ptr() as usize, px.len(), 0, 0, 0];
        let none = [0u64; 6];
        // SAFETY: as the caller has it; what is handed over lives as long
        // as the call, and the book is the game's own from then on.
        unsafe {
            if ask!(self, Two, IS_THERE, books, book as usize) as u8 != 0 {
                return None;
            }
            let picture = ask!(
                self,
                Ten,
                PICTURE,
                0,
                told.as_ptr() as usize,
                0,
                2,
                from.as_ptr() as usize,
                8,
                0,
                none.as_ptr() as usize,
                0,
                0
            );
            if picture == 0 {
                return None;
            }
            let made = self.room(0x40);
            if made == 0 {
                return None;
            }
            ask!(self, One, BOOK, made);
            ask!(self, Three, INTO, made, name as usize, picture);
            let mut slot = NO_SLOT;
            let all = books;
            ask!(
                self,
                Four,
                KEEP,
                &raw const all as usize,
                &raw mut slot as usize,
                book as usize,
                made
            );
            (slot & NO_SLOT != NO_SLOT).then_some(book)
        }
    }
}

/// No room for another book.
const NO_SLOT: u32 = 0x3f_ffff;

#[derive(Default)]
struct Made {
    /// Those there are, by place, and those there are to be.
    icons: HashMap<usize, Icon>,
    want: Vec<Want>,
    pictures: Vec<Picture>,
    /// What ours are made like: a sprite, and where the shops' show.
    like: Option<([u8; SPRITE_LONG], u64)>,
    /// By look: the style with its picture.
    styles: HashMap<u64, u32>,
    lists: Option<[List; 2]>,
    looked: Option<Instant>,
    /// The destination's icon, since when.
    chosen: Option<(usize, Instant)>,
    /// The icon the destination was last put on, and one to put it on next
    /// (outside the icons' lock).
    attached: Option<u32>,
    attach: Option<u32>,
    /// Where it was, gone as the map was shut, and for so many frames more
    /// it is looked whether that is still the destination.
    left: Option<((f32, f32), u32)>,
    fails: u32,
    waited: u32,
    /// How long the frames it did something in took it: how many, all of
    /// them, the longest; told now and then.
    frames: (u32, Duration, Duration),
}

static MADE: Mutex<Option<Made>> = Mutex::new(None);

/// On the game's thread, where it asks for its pad or its keys: some of what
/// is asked for is done.
pub fn on_the_games_thread() {
    static NEXT: Mutex<Option<Instant>> = Mutex::new(None);
    let waits = WAITS.load(Ordering::Acquire);
    if !waits {
        // (Now and then it is looked whether they are there still.)
        let Ok(mut next) = NEXT.try_lock() else {
            return;
        };
        if next.is_some_and(|n| Instant::now() < n) {
            return;
        }
        *next = Some(Instant::now() + LOOKS);
    }
    if !can() {
        return;
    }
    let Ok(mut made) = MADE.try_lock() else {
        return;
    };
    let made = made.get_or_insert_default();
    if waits && let Ok(mut asked) = ASKED.try_lock() {
        if let Some(icons) = asked.icons.take() {
            made.want = icons;
        }
        made.pictures.append(&mut asked.pictures);
        WAITS.store(false, Ordering::Release);
    }
    if made.want.is_empty() && made.icons.is_empty() {
        made.attach = None;
        made.attached = None;
        made.keep_the_destination();
        return;
    }
    let game = Game {
        image: crate::here::image(),
    };
    let Some(icons) = read_u64(game.image + ICONS).filter(|&i| i > 0x1_0000) else {
        return;
    };
    // SAFETY: the game's code is the one known (`can`), and this is its
    // thread; its icons are locked meanwhile, as it does itself.
    let began = Instant::now();
    let more = unsafe {
        ask!(game, One, LOCK, game.image + LOCKED);
        let more = made.step(&game, icons as usize);
        ask!(game, One, UNLOCK, game.image + LOCKED);
        more
    };
    if let Some(number) = made.attach.take() {
        let still = made.icons.values().any(|i| i.number == number);
        if still && crate::straight::on_icon(number) {
            made.attached = Some(number);
        }
    }
    // (The map may be open again before the game let go of it.)
    made.keep_the_destination();
    // (On the game's thread nothing is waited for: else the next time.)
    let told = NUMBERS.try_lock().map(|mut all| {
        all.clear();
        all.extend(made.icons.iter().map(|(&place, i)| (i.number, place)));
    });
    made.took(began.elapsed());
    if more || told.is_err() {
        WAITS.store(true, Ordering::Release);
    }
    if made.fails >= FAILS {
        give_up("they are not made");
    }
}

impl Made {
    /// The destination was an icon that went as the map was shut: the game
    /// lets go of it some frames later, and then it is set there without one.
    fn keep_the_destination(&mut self) {
        if let Some((at, frames)) = self.left {
            let done = crate::straight::stays(at) || frames == 0;
            self.left = (!done).then(|| (at, frames - 1));
            WAITS.fetch_or(!done, Ordering::AcqRel);
        }
    }

    fn took(&mut self, t: Duration) {
        let f = &mut self.frames;
        *f = (f.0 + 1, f.1 + t, f.2.max(t));
        if f.0 >= 200 {
            let ms = |d: Duration| d.as_secs_f64() * 1000.0;
            tracing::debug!(
                icons = self.icons.len(),
                looks = self.styles.len(),
                each_ms = ms(f.1) / f64::from(f.0),
                longest_ms = ms(f.2),
                "the game's icons"
            );
            *f = Default::default();
        }
    }

    /// Some of it; whether there is more to do.
    unsafe fn step(&mut self, game: &Game, icons: usize) -> bool {
        let now = Instant::now();
        if LOOK_NOW.swap(false, Ordering::AcqRel)
            || self.looked.is_none_or(|t| now - t >= LOOKS)
        {
            self.looked = Some(now);
            // SAFETY: as the caller has it.
            unsafe { self.look(game, icons, now) };
        }
        // SAFETY: as the caller has it.
        match unsafe { self.ready(game) } {
            Ready::Yes => self.waited = 0,
            Ready::Soon => return true,
            Ready::No if self.waited < WAITED => {
                self.waited += 1;
                return true;
            }
            Ready::No => self.fails = FAILS,
        }
        let wanted: HashMap<usize, (u64, [f32; 2])> = (self.want.iter())
            .map(|w| (w.place, (w.look, [w.at[0], w.at[1]])))
            .collect();
        // Those that go: no longer asked for, looking otherwise, or to be
        // somewhere else (the middle of a circle, or the exact place).
        let is = |i: &Icon| (i.look, [i.at[0], i.at[1]]);
        let goes = |i: (&usize, &Icon)| wanted.get(i.0) != Some(&is(i.1));
        let moved = |i: (&usize, &Icon)| wanted.get(i.0).is_some_and(|w| w.1 != is(i.1).1);
        if self.icons.iter().any(goes) {
            // (It may have been chosen just now.)
            self.look_for_the_chosen(now);
        }
        let shut = self.want.is_empty();
        let stays = |place: &usize| {
            (self.chosen)
                .filter(|_| !shut)
                .is_some_and(|c| c.0 == *place && (wanted.contains_key(place) || now - c.1 < STAYS))
        };
        // The one under the cross waits till that is off it (it may only be
        // one of several now, as the map is zoomed): the game would go on
        // telling of it. Not while the kinds are chosen: it may be hidden.
        let under = (!shut && !larp_achievements::over_filter_open())
            .then(crate::game_map::pointed_at)
            .flatten();
        let mut go: Vec<usize> = (self.icons.iter())
            .filter(|&(place, i)| {
                let stays = stays(place) && !moved((place, i));
                goes((place, i)) && !stays && under != Some(i.number)
            })
            .map(|i| *i.0)
            .collect();
        let mut more = false;
        if shut {
            let at = (self.chosen.take())
                .and_then(|c| self.icons.get(&c.0))
                .map(|i| ((i.at[0], i.at[1]), LEFT));
            self.left = at.or(self.left);
        } else {
            more = go.len() > A_FRAME || (self.chosen).is_some_and(|c| !wanted.contains_key(&c.0));
            go.truncate(A_FRAME);
        }
        let leaving = if shut {
            None
        } else {
            self.chosen.and_then(|c| {
                (go.contains(&c.0) && self.icons.contains_key(&c.0)).then(|| {
                    let i = &self.icons[&c.0];
                    ((i.at[0], i.at[1]), LEFT)
                })
            })
        };
        // SAFETY: as the caller has it.
        unsafe { self.take(game, icons, go) };
        if leaving.is_some() {
            self.left = self.left.or(leaving);
        }
        // Those that come.
        if self.fails >= FAILS {
            self.want.clear();
        }
        let (mut some, mut pictures) = (0, 0);
        let mut added = false;
        for i in 0..self.want.len() {
            let w = &self.want[i];
            if self.icons.contains_key(&w.place) {
                continue;
            }
            if some == A_FRAME || pictures == PICTURES_A_FRAME {
                more = true;
                break;
            }
            let look = w.look;
            if !self.styles.contains_key(&look) {
                pictures += 1;
                // SAFETY: as the caller has it; the lists are ready.
                match unsafe { self.style(game, look) } {
                    Some(style) => _ = self.styles.insert(look, style),
                    None => {
                        self.fails = FAILS;
                        break;
                    }
                }
            }
            let Some(&style) = self.styles.get(&look) else {
                continue;
            };
            some += 1;
            // SAFETY: as the caller has it.
            match unsafe { make(game, icons, &self.want[i], style) } {
                Some(number) => {
                    self.fails = 0;
                    let Want {
                        place, at, scale, ..
                    } = self.want[i];
                    self.icons.insert(
                        place,
                        Icon {
                            at,
                            number,
                            look,
                            scale,
                            settling: SETTLING,
                        },
                    );
                    added = true;
                }
                None => self.fails += 1,
            }
        }
        if added {
            self.look_for_the_chosen(now);
        }
        // (The game sets up a new icon's style a frame or so later, which
        // writes its own scale; put ours back until it settles.)
        let mut settling = false;
        for icon in self.icons.values_mut() {
            if icon.settling == 0 {
                continue;
            }
            // SAFETY: as the caller has it.
            if let Some(at) = unsafe { ours(game, icons, icon.number) } {
                let bytes = icon.scale.to_le_bytes();
                put_bytes(at + ICON_SCALE, &[bytes, bytes].concat());
            }
            icon.settling -= 1;
            settling |= icon.settling > 0;
        }
        more |= settling;
        if self.fails >= FAILS {
            // It does not work: none of them is left on its map.
            let all = self.icons.keys().copied().collect();
            // SAFETY: as the caller has it.
            unsafe { self.take(game, icons, all) };
            return false;
        }
        more
    }

    /// The icons of these places go.
    unsafe fn take(&mut self, game: &Game, icons: usize, places: Vec<usize>) {
        for place in places {
            if let Some(icon) = self.icons.remove(&place) {
                // SAFETY: as the caller has it; it is ours (`ours`).
                unsafe {
                    if ours(game, icons, icon.number).is_some() {
                        ask!(game, Two, TAKE, icons, icon.number as usize);
                    }
                }
            }
        }
    }

    /// Whether those there were are there still (a save loaded may take
    /// them), and which of them is the destination.
    unsafe fn look(&mut self, game: &Game, icons: usize, now: Instant) {
        let before = self.icons.len();
        // SAFETY: as the caller has it.
        self.icons.retain(|_, i| {
            let there = unsafe { ours(game, icons, i.number) }.is_some();
            if there {
                i.settling = i.settling.max(1);
            }
            there
        });
        if self.icons.len() != before {
            tracing::info!(gone = before - self.icons.len(), "icons went by themselves");
        }
        self.look_for_the_chosen(now);
    }

    /// Which of them is the destination.
    fn look_for_the_chosen(&mut self, now: Instant) {
        let it = crate::straight::destination().and_then(|to| {
            (self.icons.iter())
                .map(|(&place, i)| {
                    (
                        place,
                        i.number,
                        (i.at[0] - to.0).hypot(i.at[1] - to.1),
                    )
                })
                .filter(|i| i.2 < IT)
                .min_by(|a, b| a.2.total_cmp(&b.2))
                .map(|(place, number, _)| (place, number))
        });
        match it {
            Some((_, number)) if self.attached != Some(number) => self.attach = Some(number),
            Some(_) => {}
            None => {
                self.attached = None;
                self.attach = None;
            }
        }
        self.chosen = it.map(|(p, _)| {
            let was = self.chosen.filter(|c| c.0 == p);
            was.unwrap_or((p, now))
        });
        CHOSEN.store(it.map_or(0, |(p, _)| p + 1), Ordering::Release);
    }

    /// Whether all is there to make them of.
    unsafe fn ready(&mut self, game: &Game) -> Ready {
        if self.like.is_none() {
            self.like = game.sprite().zip(game.near_only());
            if self.like.is_none() {
                return Ready::No;
            }
        }
        let lists = (self.lists)
            .get_or_insert_with(|| [List::new(SPRITES, SPRITE), List::new(STYLES, STYLE)]);
        // SAFETY: as the caller has it.
        let all = lists.each_mut().map(|l| unsafe { l.ready(game) });
        [Ready::No, Ready::Soon]
            .into_iter()
            .find(|r| all.contains(r))
            .unwrap_or(Ready::Yes)
    }

    /// A style with this look's picture; the lists are ready.
    unsafe fn style(&mut self, game: &Game, look: u64) -> Option<u32> {
        let at = self.pictures.iter().position(|p| p.look == look)?;
        let picture = self.pictures.swap_remove(at);
        let [sprites, kinds] = self.lists.as_mut()?;
        // (Its lists are looked through by halves: ours in order too.)
        let next = sprites.ours.len();
        if next >= PICTURES {
            return None;
        }
        let key = OURS | next as u32;
        let (mut sprite, near) = self.like?;
        // SAFETY: as the caller has it. What is leaked stays as long as the
        // game may look at it: till it ends.
        unsafe {
            let book = game.picture(0x4c49_0000 | next as u32, &picture)?;
            sprite[SPRITE_BOOK..SPRITE_BOOK + 8].copy_from_slice(&book.to_le_bytes());
            sprite[SPRITE_PICTURE..SPRITE_PICTURE + 4]
                .copy_from_slice(&(0x4c49_0000 | next as u32).to_le_bytes());
            for none in SPRITE_NONE {
                sprite[none..none + 4].fill(0);
            }
            let side = f32::from(picture.side).to_le_bytes();
            for one in sprite[SPRITE_SIDE].chunks_exact_mut(4) {
                one.copy_from_slice(&side);
            }
            #[repr(align(16))]
            struct Aligned([u8; SPRITE_LONG]);
            let sprite: &'static Aligned = Box::leak(Box::new(Aligned(sprite)));
            let one = [u64::from(key), &raw const sprite.0 as u64];
            if !sprites.add(game, bytes(&one)) {
                return None;
            }
            let part = |of: usize, a: u64, b: u64| -> u64 {
                let part: &'static [u64; 3] = Box::leak(Box::new([(game.image + of) as u64, a, b]));
                part.as_ptr() as u64
            };
            // (White: as painted.)
            let parts: &'static [u64; 5] = Box::leak(Box::new([
                part(OF_SPRITE, u64::from(key), 0),
                part(OF_COLOUR, 0x08, 0x1_ffff_ffff),
                part(OF_COLOUR, 0x10, 0x1_ffff_ffff),
                part(OF_ZOOM, u64::from(GUN_ZOOM), 0),
                near,
            ]));
            let n = parts.len() as u64;
            let one = [u64::from(key), 0, n | n << 32, parts.as_ptr() as u64, 0];
            if !kinds.add(game, bytes(&one)) {
                return None;
            }
            Some(key)
        }
    }
}

fn bytes(words: &[u64]) -> Vec<u8> {
    words.iter().flat_map(|w| w.to_le_bytes()).collect()
}

/// The icon of this number, if there is one and it is of ours.
unsafe fn ours(game: &Game, icons: usize, number: u32) -> Option<usize> {
    // SAFETY: as the caller has it.
    let icon = unsafe { ask!(game, Two, FIND, icons, number as usize) };
    (icon != 0 && read_u32(icon + ICON_SPRITE).is_some_and(|s| s >= OURS)).then_some(icon)
}

/// Asks for an icon; its number.
unsafe fn make(game: &Game, icons: usize, w: &Want, style: u32) -> Option<u32> {
    // SAFETY: as the caller has it: the game takes the place it is handed,
    // and what is written to is the icon it returned.
    unsafe {
        let mut place = game.room(0x20);
        if place == 0 {
            return None;
        }
        let mut made = [0u8; 0x20];
        made[..8].copy_from_slice(&((game.image + PLACE_OF) as u64).to_le_bytes());
        made[8..16].copy_from_slice(&u64::from(PLACE_KIND).to_le_bytes());
        for (i, v) in [w.at[0], w.at[1], w.at[2], 0.0].into_iter().enumerate() {
            made[16 + i * 4..20 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        if !put_bytes(place, &made) {
            return None;
        }
        let icon = ask!(
            game,
            Three,
            MAKE,
            icons,
            BASE as usize,
            &raw mut place as usize
        );
        if icon == 0 {
            return None;
        }
        bump_held(icon + ICON_HELD);
        ask!(game, Two, CHANGE, icon, style as usize);
        if !w.name.is_empty() {
            let mut text = [0u64; 2];
            let at = &raw mut text as usize;
            ask!(game, Three, TEXT, at, w.name.as_ptr() as usize, 1);
            ask!(game, Two, CALL, icon, at);
            ask!(game, One, NO_TEXT, at);
        }
        let scale = w.scale.to_le_bytes();
        put_bytes(icon + ICON_SCALE, &[scale, scale].concat());
        read_u32(icon + ICON_NUMBER)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_mod_in_front_of_how_icons_are_found_is_let_be() {
        let own = [7u8; LONG];
        let is = sum(&own);
        assert!(known(FIND, is, &mut own.clone(), || false));
        // Any other of the functions is called: it has to be the game's.
        let mut other = own;
        other[..5].copy_from_slice(&[0xe9, 0, 1, 0, 0]);
        assert!(!known(FIND, is, &mut other.clone(), || true));
        assert!(!known(LOOK_STYLE, is, &mut other, || true));
    }

    /// The same with the game's own code, where its file is given: a jump of
    /// five bytes, as VISE puts it there, and one of fourteen.
    #[test]
    fn icons_are_the_games_with_a_mod_in_front() {
        let Some(path) = std::env::var_os("LOCAL_ACHIEVEMENTS_GAME") else {
            return;
        };
        let file = std::fs::read(path).unwrap();
        let word = |at: usize| u32::from_le_bytes(file[at..at + 4].try_into().unwrap()) as usize;
        let pe = word(0x3c);
        let first = pe + 24 + (word(pe + 20) & 0xffff);
        let (from, raw) = (word(first + 12), word(first + 20));
        for (at, is) in CODE {
            let of: [u8; LONG] = file[at - from + raw..][..LONG].try_into().unwrap();
            assert!(at == LOCK || known(at, is, &mut of.clone(), || false));
            let looks = LOOKS_THROUGH.iter().any(|l| l.0 == at);
            let far = [
                0xff, 0x25, 0, 0, 0, 0, 0xbc, 0x9a, 0x78, 0x56, 0x34, 0x12, 0, 0,
            ];
            for jump in [&[0xe9, 1, 2, 3, 4][..], &far[..]] {
                let mut with = of;
                with[..jump.len()].copy_from_slice(jump);
                assert_eq!(known(at, is, &mut with.clone(), || true), looks);
                // Something else there, or what is behind it is another's.
                assert!(!known(at, is, &mut with.clone(), || false));
                with[LONG - 1] ^= 1;
                assert!(!known(at, is, &mut with, || true));
            }
        }
    }
}
