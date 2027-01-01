//! The player's own photos of the places (`own_photos`): as something is
//! picked up or done, the game's picture of that moment is kept on this PC,
//! and the place's card shows it before the map's own photos of the place.
//!
//! They are JPEGs in a folder beside the mod's file, one folder for each of
//! the user's profiles: `photos\<profile>\<place>.jpg`. No more of them are
//! taken once all in `photos` have the room given them; none ever goes by
//! itself. Nothing is sent anywhere: "share" writes a copy with the place's
//! name under it to `photos\to-share` and opens that folder.
//!
//! Off by default, and not there at all where the program cannot take the
//! game's picture (`Host::photographs`).

use std::collections::{HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};

use super::checklist::{self, Had};
use super::{Lang, Shot, config, host, map, paint, profile};

/// How large one is at most, as the largest of the map's own are.
const MOST: (u32, u32) = (1280, 720);
/// How much room they may have, in MB: the setting's steps (0: off).
pub(crate) const ROOMS: [u16; 5] = [0, 250, 500, 1000, 2000];
const MB: u64 = 1_000_000;
/// The player is still there: no farther from the place's point, in metres.
/// (The game tells of some a few seconds after.)
const NEAR: f32 = 80.0;
/// So long it is tried again while the game shows its map, its menu or
/// nothing at all.
const TRIES: Duration = Duration::from_secs(6);
const TRY_EVERY: Duration = Duration::from_millis(400);
/// So many wait at most.
const WAIT: usize = 4;
/// The numbers of the photos of the player's own, by their places: past all
/// those of the map's.
const OWN: usize = 1 << 24;

/// The folder of the copies to share.
const TO_SHARE: &str = "to-share";

// ------------------------------------------------------------- what there is

/// What is in the folder.
struct Index {
    /// That of the profile in use.
    folder: PathBuf,
    have: HashSet<usize>,
    /// How much room all of them have by now, those of the other profiles
    /// and the copies too.
    bytes: u64,
}

/// As last looked at; None: to be looked at anew.
static INDEX: Mutex<Option<Index>> = Mutex::new(None);

fn index() -> MutexGuard<'static, Option<Index>> {
    INDEX.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `f` of what there is; None where there is no folder for them.
fn with<T>(f: impl FnOnce(&Index) -> T) -> Option<T> {
    if index().is_none() {
        // (Not with it held: the profile is asked for its number.)
        let read = Index::read(&host().photos()?, profile::id());
        index().get_or_insert(read);
    }
    index().as_ref().map(f)
}

impl Index {
    fn read(all: &Path, profile: u32) -> Index {
        let folder = all.join(profile.to_string());
        let files = |dir: &Path| std::fs::read_dir(dir).into_iter().flatten().flatten();
        let have = files(&folder)
            .filter_map(|e| place_in(e.file_name().to_str()?))
            .collect();
        let size = |e: std::fs::DirEntry| e.metadata().map_or(0, |m| m.len());
        let bytes = files(all).flat_map(|dir| files(&dir.path())).map(size);
        Index {
            bytes: bytes.sum(),
            folder,
            have,
        }
    }
}

/// The files changed, or whose they are: looked at anew when asked for.
pub(crate) fn let_go() {
    *index() = None;
}

/// The same, and none of the pictures made of them is of use.
pub(crate) fn others() {
    let_go();
    super::map_page::own_photos_changed();
    super::album::own_photos_changed();
    *super::PAGE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The same, and what shows them is painted anew.
fn changed() {
    others();
    checklist::progress_changed();
    super::refresh_board();
}

/// The file's name of the place `key`: what a name of a file cannot have is
/// written by its number.
fn file_of(key: &str) -> String {
    let mut out = String::new();
    for b in key.bytes() {
        if b.is_ascii_alphanumeric() || b == b'_' || b == b'-' {
            out.push(b.into());
        } else {
            out.push_str(&format!("%{b:02x}"));
        }
    }
    out + ".jpg"
}

/// The place whose file is named so.
fn place_in(file: &str) -> Option<usize> {
    let name = file.strip_suffix(".jpg")?;
    let mut key = Vec::new();
    let mut rest = name.as_bytes();
    while let Some((&b, after)) = rest.split_first() {
        rest = after;
        if b == b'%' {
            let of = std::str::from_utf8(rest.get(..2)?).ok()?;
            key.push(u8::from_str_radix(of, 16).ok()?);
            rest = &rest[2..];
        } else {
            key.push(b);
        }
    }
    map::place_of(std::str::from_utf8(&key).ok()?)
}

/// The number of the player's own photo of `place`, if there is one.
pub(crate) fn of(place: usize) -> Option<usize> {
    with(|i| i.have.contains(&place))?.then_some(OWN + place)
}

/// The place that the player's own photo of this number is of.
pub(crate) fn place(photo: usize) -> Option<usize> {
    photo.checked_sub(OWN)
}

/// One of them as it was taken.
fn whole(place: usize) -> Option<paint::Icon> {
    let key = map::data().places.get(place)?.key;
    let path = with(|i| i.folder.join(file_of(key)))?;
    paint::read_picture(&std::fs::read(path).ok()?)
}

/// One of them, in the shape of the map's own.
pub(crate) fn read(photo: usize) -> Option<paint::Icon> {
    whole(place(photo)?).map(|p| p.covering(16.0 / 9.0))
}

/// How many there are of the profile in use, and how much room all have, in
/// MB.
pub(crate) fn used() -> (usize, u64) {
    with(|i| (i.have.len(), i.bytes.div_ceil(MB))).unwrap_or_default()
}

/// There is no room for more of them.
pub(crate) fn full() -> bool {
    // (Of less than one more it is not known whether it fits.)
    let room = u64::from(config().own_photos) * MB;
    room > 0 && with(|i| i.bytes + MB / 2 > room).unwrap_or(false)
}

/// What the gear says of them: what they are, or how much there is.
pub(crate) fn about(lang: Lang) -> String {
    let (n, mb) = used();
    let key = match (n, full()) {
        (_, true) => "@photos_full",
        (0, _) => return checklist::text(lang, "@own_photos").1.to_owned(),
        _ => "@photos_used",
    };
    let said = checklist::word(lang, key);
    if key == "@photos_used" {
        said.replacen("{}", &n.to_string(), 1)
            .replacen("{}", &mb.to_string(), 1)
    } else {
        said.replacen("{}", &mb.to_string(), 1)
    }
}

/// Whether they can be taken here at all: else nothing is said of them.
/// (The tests' pages have them.)
pub(crate) fn can() -> bool {
    cfg!(test) || host().photographs() && host().photos().is_some()
}

fn on() -> bool {
    config().own_photos > 0 && can()
}

// ---------------------------------------------------------- as one is taken

/// How far each place was as the game told it last; None: not since a save
/// was loaded.
static BEFORE: Mutex<Option<Arc<Vec<Had>>>> = Mutex::new(None);

/// Another save is loaded.
pub(crate) fn forget() {
    *BEFORE.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// The game told what is done: a photo is taken of the place that is done
/// only now, where the player is (`sure`: what is new since the last time was
/// done since, and is not of a save just loaded).
pub(crate) fn told(sure: bool) {
    let now = checklist::places_had();
    let before = (BEFORE.lock().unwrap_or_else(PoisonError::into_inner)).replace(now.clone());
    let Some(before) = before.filter(|_| sure && on()) else {
        return;
    };
    let new = (before.iter().zip(now.iter()).enumerate())
        .filter(|(_, (before, now))| **before != Had::Game && **now == Had::Game)
        .map(|(i, _)| i);
    if let Some(here) = host().here()
        && let Some(place) = nearest(new, (here.x, here.y))
    {
        ask(place);
    }
}

/// Of `places` the one nearest to `at`, if it is near.
fn nearest(places: impl Iterator<Item = usize>, at: (f32, f32)) -> Option<usize> {
    let far = |i: usize| {
        let p = &map::data().places[i];
        (p.x - at.0).hypot(p.y - at.1)
    };
    (places.map(|i| (i, far(i))))
        .filter(|(_, far)| *far < NEAR)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(i, _)| i)
}

/// The player has just emptied or found the thing of `place`.
pub(crate) fn got(place: usize) {
    if on() {
        ask(place);
    }
}

/// A place to take a photo of, when it was done, and in whose profile.
type Wanted = (usize, Instant, u32);
/// All of them, and whether somebody takes them.
static QUEUE: Mutex<(VecDeque<Wanted>, bool)> = Mutex::new((VecDeque::new(), false));

fn queue() -> MutexGuard<'static, (VecDeque<Wanted>, bool)> {
    QUEUE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One is to be taken now, on a thread of its own.
fn ask(place: usize) {
    if of(place).is_some() {
        return;
    }
    let of = profile::id();
    let mut q = queue();
    if q.0.len() >= WAIT || q.0.iter().any(|w| w.0 == place) {
        return;
    }
    q.0.push_back((place, Instant::now(), of));
    if std::mem::replace(&mut q.1, true) {
        return;
    }
    drop(q);
    let run = || {
        loop {
            let next = {
                let mut q = queue();
                let next = q.0.pop_front();
                q.1 = next.is_some();
                next
            };
            let Some(wanted) = next else {
                break;
            };
            take(wanted);
        }
    };
    if std::thread::Builder::new()
        .name("photos".into())
        .spawn(run)
        .is_err()
    {
        *queue() = (VecDeque::new(), false);
    }
}

fn take((place, since, profile): Wanted) {
    if of(place).is_some() {
        return;
    }
    if full() {
        tracing::info!("photos: no room for more");
        return;
    }
    let near = || {
        let here = host().here();
        here.is_none_or(|h| nearest([place].into_iter(), (h.x, h.y)).is_some())
    };
    // (Nor is it of another profile, chosen meanwhile.)
    while since.elapsed() < TRIES && near() && profile::id() == profile {
        if let Some(shot) = host().photograph(MOST).filter(|s| !dark(s)) {
            match keep(place, &shot) {
                Ok(()) => changed(),
                Err(e) => tracing::warn!("photos: not kept: {e}"),
            }
            return;
        }
        std::thread::sleep(TRY_EVERY);
    }
    tracing::info!("photos: nothing to take");
}

/// Nothing is on it: the screen was black.
fn dark(shot: &Shot) -> bool {
    let px = shot.bgra.chunks_exact(4 * 16);
    let n = px.len().max(1) as u64;
    let all: u64 = px.map(|p| u64::from(p[0].max(p[1]).max(p[2]))).sum();
    all / n < 5
}

/// Writes it down, if there is room for it.
fn keep(place: usize, shot: &Shot) -> Result<(), String> {
    let key = map::data().places[place].key;
    let of = with(|i| (i.folder.clone(), i.bytes)).ok_or("no folder")?;
    let room = u64::from(config().own_photos) * MB;
    write(
        &of.0,
        &file_of(key),
        (shot.width, shot.height),
        &shot.bgra,
        |size| of.1 + size <= room,
    )
    .map(|_| ())
}

/// A JPEG written whole: to a file beside it, then renamed, if its size is
/// all right.
fn write(
    folder: &Path,
    name: &str,
    size: (u32, u32),
    bgra: &[u8],
    fits: impl FnOnce(u64) -> bool,
) -> Result<PathBuf, String> {
    let said = |e: std::io::Error| e.to_string();
    std::fs::create_dir_all(folder).map_err(said)?;
    let (path, new) = (folder.join(name), folder.join("new.tmp"));
    let done = if paint::write_jpeg(&new, size, bgra) {
        std::fs::metadata(&new).map_err(said).and_then(|m| {
            if fits(m.len()) {
                std::fs::rename(&new, &path).map_err(said)
            } else {
                Err("no room".into())
            }
        })
    } else {
        Err("no JPEG".into())
    };
    if done.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    done.map(|()| path)
}

// -------------------------------------------------- what is done with one

/// A copy of the one of `place`, with what the place is called and its key
/// under it, is written to a folder of its own, which opens. The rest is the
/// player's.
pub(crate) fn share(place: usize, lang: Lang) {
    std::thread::spawn(move || match copy(place, lang) {
        Ok(path) => {
            let_go();
            tracing::info!("photos: a copy to share");
            if let Some(folder) = path.parent() {
                host().open_page(&folder.to_string_lossy());
            }
        }
        Err(e) => tracing::warn!("photos: no copy: {e}"),
    });
}

fn copy(place: usize, lang: Lang) -> Result<PathBuf, String> {
    let photo = whole(place).ok_or("no photo")?;
    let (key, name) = (map::data().places[place].key, map::place_name(lang, place));
    let mut c = signed(&photo, &name, key).ok_or("no picture")?;
    let size = (c.w, c.h);
    let bgra: Vec<u8> = c.words().iter().flat_map(|p| p.to_le_bytes()).collect();
    let folder = host().photos().ok_or("no folder")?.join(TO_SHARE);
    write(&folder, &shared_name(&name, key), size, &bgra, |_| true)
}

/// What a copy's file is called: the place's name and its key.
fn shared_name(name: &str, key: &str) -> String {
    let fine = |c: char| match c {
        c if c.is_control() || "<>:\"/\\|?*%".contains(c) => ' ',
        c => c,
    };
    let name: String = name.chars().take(60).map(fine).collect();
    let name = name.split_whitespace().collect::<Vec<_>>().join(" ");
    let name = name.trim_matches('.').trim();
    format!("{name} ({})", file_of(key).trim_end_matches(".jpg")) + ".jpg"
}

/// The photo with a line under it: what it is of.
fn signed(photo: &paint::Icon, name: &str, key: &str) -> Option<paint::Canvas> {
    let (w, h) = (photo.w, photo.h);
    let k = (w as f32 / MOST.0 as f32).clamp(0.5, 1.0);
    let foot = 64.0 * k;
    let mut c = paint::Canvas::new(w, h + foot as u32)?;
    c.fill([0x14, 0x14, 0x18]);
    let px = photo.bgra.chunks_exact(4);
    let px: Vec<u32> = px
        .map(|p| u32::from_le_bytes([p[0], p[1], p[2], 0]))
        .collect();
    c.lay(0.0, 0.0, (w, h), &px, 0.0);
    let (big, small) = (paint::font(23.0 * k, 600), paint::font(14.5 * k, 400));
    let (m, grey) = (18.0 * k, [0xa8, 0xa8, 0xb2]);
    let mark = "Local-Interactive";
    let room = w as f32 - 3.0 * m - c.width(mark, small);
    let name = c.fitted(name, big, room);
    let h = h as f32;
    c.text(
        m,
        super::small_top(h + 22.0 * k, big),
        &name,
        big,
        [0xff; 3],
    );
    let key = c.fitted(key, small, room);
    c.text(m, super::small_top(h + 47.0 * k, small), &key, small, grey);
    let right = w as f32 - m;
    c.text_right(
        right,
        super::small_top(h + 47.0 * k, small),
        mark,
        small,
        grey,
    );
    Some(c)
}

/// The one of `place` goes, to the Recycle Bin.
pub(crate) fn delete(place: usize) {
    let key = map::data().places[place].key;
    let Some(path) = with(|i| i.folder.join(file_of(key))) else {
        return;
    };
    std::thread::spawn(move || {
        if !recycle(&path) {
            tracing::warn!("photos: not deleted");
        }
        changed();
    });
}

/// (No photos are taken there, so there are none to delete.)
#[cfg(not(windows))]
fn recycle(_: &Path) -> bool {
    false
}

/// Whether the file at `path` is in the Recycle Bin now.
#[cfg(windows)]
fn recycle(path: &Path) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{
        FO_DELETE, FOF_ALLOWUNDO, FOF_NOCONFIRMATION, FOF_NOERRORUI, FOF_SILENT, SHFILEOPSTRUCTW,
        SHFileOperationW,
    };
    // (A list of one: it ends in two zeros.)
    let from: Vec<u16> = path.as_os_str().encode_wide().chain([0, 0]).collect();
    let mut of = SHFILEOPSTRUCTW {
        wFunc: FO_DELETE,
        pFrom: from.as_ptr(),
        fFlags: (FOF_ALLOWUNDO | FOF_NOCONFIRMATION | FOF_NOERRORUI | FOF_SILENT) as u16,
        ..Default::default()
    };
    // SAFETY: the record filled in, its text alive during the call.
    unsafe { SHFileOperationW(&mut of) == 0 && of.fAnyOperationsAborted == 0 }
}

/// The profile of this number is gone: its photos are put aside, so that the
/// next one of the same number does not begin with them.
pub(crate) fn profile_gone(id: u32) {
    if let Some(all) = host().photos() {
        let from = all.join(id.to_string());
        if from.is_dir() {
            let to = all.join(format!("removed-{id}-{}", super::now()));
            if let Err(e) = std::fs::rename(&from, &to) {
                tracing::warn!("photos: not put aside: {e}");
            }
        }
    }
    others();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("local-interactive-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        dir
    }

    fn grey(w: u32, h: u32, v: u8) -> Shot {
        Shot {
            width: w,
            height: h,
            bgra: [v, v, v, 0xff].repeat((w * h) as usize),
        }
    }

    /// Every place has a file of its own, and that file is of that place.
    #[test]
    fn each_place_has_a_file() {
        let mut names = HashSet::new();
        for (i, p) in map::data().places.iter().enumerate() {
            let name = file_of(p.key);
            assert!(name.len() < 160, "{name}");
            // (Windows takes both cases for one.)
            assert!(names.insert(name.to_lowercase()), "{name}");
            assert_eq!(place_in(&name), Some(i), "{name}");
        }
        assert_eq!(file_of("a/b c"), "a%2fb%20c.jpg");
        for odd in ["", ".jpg", "%.jpg", "%2.jpg", "%zz.jpg", "%ff.jpg", "x.png"] {
            assert_eq!(place_in(odd), None, "{odd}");
        }
    }

    #[test]
    fn the_nearest_of_those_done_is_taken_and_only_if_near() {
        let d = map::data();
        let p = &d.places[0];
        let all = || 0..d.places.len();
        let far = |i: usize| (d.places[i].x - p.x).hypot(d.places[i].y - p.y);
        let first = nearest(all(), (p.x, p.y)).unwrap();
        assert!(far(first) < 0.01);
        let away: Vec<usize> = all().filter(|&i| far(i) > NEAR).collect();
        assert_eq!(nearest(away.into_iter(), (p.x, p.y)), None);
        assert_eq!(nearest([].into_iter(), (p.x, p.y)), None);
    }

    #[test]
    fn a_black_screen_is_no_photo() {
        assert!(dark(&grey(64, 64, 0)) && dark(&grey(64, 64, 3)));
        assert!(!dark(&grey(64, 64, 20)));
        // A night with a few lights is one.
        let mut night = grey(256, 64, 1);
        for px in night.bgra.chunks_exact_mut(4 * 16).step_by(8) {
            px[..3].fill(200);
        }
        assert!(!dark(&night));
    }

    /// What is written is read as it was, what is there is counted, and what
    /// does not fit leaves nothing.
    #[test]
    fn they_are_written_and_counted() {
        let all = folder("photos-written");
        let shot = grey(320, 180, 90);
        let size = (shot.width, shot.height);
        let name = file_of(map::data().places[3].key);
        let path = write(&all.join("1"), &name, size, &shot.bgra, |_| true).unwrap();
        let icon = paint::read_picture(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((icon.w, icon.h), size);
        assert!(icon.bgra.chunks_exact(4).all(|p| p[0].abs_diff(90) < 4));
        std::fs::write(all.join("1").join("notes.jpg"), "x").unwrap();
        write(&all.join("2"), &name, size, &shot.bgra, |_| true).unwrap();
        let (one, none) = (Index::read(&all, 1), Index::read(&all, 5));
        assert_eq!(one.have, HashSet::from([3]));
        assert!(none.have.is_empty());
        let len = std::fs::metadata(&path).unwrap().len();
        assert_eq!((one.bytes, none.bytes), (2 * len + 1, 2 * len + 1));
        // No room: nothing is left of it.
        let other = write(&all.join("3"), &name, size, &shot.bgra, |n| n < 10);
        assert!(other.is_err());
        assert_eq!(std::fs::read_dir(all.join("3")).unwrap().count(), 0);
        std::fs::remove_dir_all(all).unwrap();
    }

    #[test]
    fn a_copy_s_name_is_one_windows_takes() {
        let name = shared_name("  A/B: \"C\"? <D>\n* ", "native_x_1");
        assert_eq!(name, "A B C D (native_x_1).jpg");
        for lang in Lang::ALL {
            for i in (0..map::data().places.len()).step_by(37) {
                let of = shared_name(&map::place_name(lang, i), map::data().places[i].key);
                assert!(!of.contains(['<', '>', ':', '"', '/', '\\', '|', '?', '*']));
                assert!(of.chars().count() < 240 && !of.starts_with(' '), "{of}");
            }
        }
    }

    /// The copy has the photo as it was, and a line under it.
    #[test]
    fn a_copy_is_signed() {
        let photo = paint::Icon::plain(640, 270);
        let mut c = signed(&photo, "Name of it", "native_x_1").unwrap();
        assert_eq!((c.w, c.h), (640, 270 + 32));
        let px = c.words();
        let first = u32::from_le_bytes([photo.bgra[0], photo.bgra[1], photo.bgra[2], 0]);
        assert_eq!(px[0] & 0xff_ffff, first);
        let foot = &px[640 * 270..];
        let light = foot.iter().filter(|p| *p & 0xff > 0xc0).count();
        assert!(light > 50, "{light}");
    }
}
