//! The map's pack: the photos of its places, in one file beside the program
//! (`local_achievements.pak`), so that the program itself stays small and an
//! update that changes only the code is small too. The map itself (its
//! ground, signs and pins) is in the program.
//!
//! The file: `LAPK`, its format, the number of the data it holds, how many
//! parts, then each part's start and length, then the parts themselves: the
//! photos (`photos-1.bin` and on), each a single AV1 frame (av1.rs). The
//! same data always makes the same file, byte for byte.
//!
//! Photos that came after the pack are few, and are in the program itself
//! (`photos-new.bin`), so that nobody needs the whole pack again for them.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

/// The file's name.
pub const PACK_FILE: &str = "local_achievements.pak";

/// The file's format.
const FORMAT: u32 = 1;
/// The number of the data in it: one more each time the photos change, so
/// that a pack of other data is not used.
pub(crate) const DATA: u32 = 7;
/// How many parts: so many files of photos.
const PARTS: usize = 5;
/// The data of 5.0.0 and its parts: the same photos in the same order, as
/// JPEGs. Who has that pack can keep it.
const BEFORE: (u32, usize) = (6, 8);
/// Where the parts start: a multiple of this.
#[cfg(test)]
const ALIGN: usize = 16;

/// The parts of the pack in use.
pub(crate) struct Pack {
    pub(crate) photos: Vec<&'static [u8]>,
}

impl Pack {
    /// The files of photos in turn: the pack's, then the program's own.
    pub(crate) fn files(&self) -> impl Iterator<Item = &'static [u8]> {
        self.photos.iter().copied().chain([NEWER])
    }
}

/// The photos newer than the pack, numbered on from its last.
pub(crate) static NEWER: &[u8] = include_bytes!("map/photos-new.bin");

static PACK: OnceLock<Option<Pack>> = OnceLock::new();
/// Where it was looked for, or why it was not used, for the page.
static WHY: OnceLock<String> = OnceLock::new();

/// Looks for the pack in each of `places` in turn and uses the first that is
/// whole. Returns where it was found, or why none was used.
pub fn open_pack(places: &[PathBuf]) -> Result<PathBuf, String> {
    let mut why = Vec::new();
    let mut found = None;
    for place in places {
        match map_file(place).and_then(|bytes| parts(bytes).map(|p| (place.clone(), p))) {
            Ok(p) => {
                found = Some(p);
                break;
            }
            Err(e) => why.push(format!("{}: {e}", place.display())),
        }
    }
    match found {
        Some((place, pack)) => {
            let _ = PACK.set(Some(pack));
            Ok(place)
        }
        None => {
            let why = why.join("; ");
            let _ = WHY.set(why.clone());
            let _ = PACK.set(None);
            Err(why)
        }
    }
}

/// The pack, if there is one in use.
pub(crate) fn pack() -> Option<&'static Pack> {
    #[cfg(test)]
    {
        PACK.get_or_init(|| Some(from_source())).as_ref()
    }
    #[cfg(not(test))]
    {
        PACK.get().and_then(Option::as_ref)
    }
}

/// Whether the map has its pack.
pub(crate) fn has_pack() -> bool {
    pack().is_some()
}

fn word(bytes: &[u8], at: usize) -> Option<usize> {
    bytes
        .get(at..at + 4)
        .and_then(|b| b.try_into().ok())
        .map(|b| u32::from_le_bytes(b) as usize)
}

/// The parts of `bytes`, if it is a whole pack of this data.
fn parts(bytes: &'static [u8]) -> Result<Pack, String> {
    if bytes.get(..4) != Some(b"LAPK".as_slice()) {
        return Err("not a pack".into());
    }
    let (format, data, n) = (word(bytes, 4), word(bytes, 8), word(bytes, 12));
    if format != Some(FORMAT as usize) {
        return Err(format!("format {format:?}, not {FORMAT}"));
    }
    let many = [(DATA, PARTS), BEFORE]
        .into_iter()
        .find(|(of, _)| data == Some(*of as usize))
        .map(|(_, many)| many)
        .ok_or_else(|| format!("data {data:?}, not {DATA}: a pack of another version"))?;
    if n != Some(many) {
        return Err(format!("{n:?} parts, not {many}"));
    }
    let mut all = Vec::with_capacity(many);
    for i in 0..many {
        let (from, len) = (word(bytes, 16 + i * 8), word(bytes, 20 + i * 8));
        let part = from
            .zip(len)
            .and_then(|(from, len)| bytes.get(from..from.checked_add(len)?))
            .ok_or_else(|| format!("part {i} is cut short"))?;
        // Each part ends where its own index says it does.
        let whole = word(part, 4).is_some_and(|n| {
            n > 0
                && word(part, n * 8)
                    .zip(word(part, n * 8 + 4))
                    .is_some_and(|(at, len)| at + len == part.len())
        });
        if !whole {
            return Err(format!("part {i} is not whole"));
        }
        all.push(part);
    }
    Ok(Pack { photos: all })
}

/// The bytes of the file at `path`, mapped into memory to be read: the
/// pages are read from the disk as they are looked at. It stays mapped while
/// the program runs.
#[cfg(windows)]
fn map_file(path: &Path) -> Result<&'static [u8], String> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Memory::{
        CreateFileMappingW, FILE_MAP_READ, MapViewOfFile, PAGE_READONLY,
    };
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let len = file.metadata().map_err(|e| e.to_string())?.len();
    if len < 16 || len > usize::MAX as u64 {
        return Err(format!("{len} bytes"));
    }
    // SAFETY: an open file's handle; a mapping of all of it, read only.
    let mapping = unsafe {
        CreateFileMappingW(
            file.as_raw_handle(),
            std::ptr::null(),
            PAGE_READONLY,
            0,
            0,
            std::ptr::null(),
        )
    };
    if mapping.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: the mapping made above; a view of all of it, read only.
    let view = unsafe { MapViewOfFile(mapping, FILE_MAP_READ, 0, 0, 0) };
    // SAFETY: the view keeps the mapping, and the mapping the file.
    unsafe { CloseHandle(mapping) };
    if view.Value.is_null() {
        return Err(std::io::Error::last_os_error().to_string());
    }
    // SAFETY: a view of `len` bytes, never unmapped, never written.
    Ok(unsafe { std::slice::from_raw_parts(view.Value as *const u8, len as usize) })
}

#[cfg(not(windows))]
fn map_file(path: &Path) -> Result<&'static [u8], String> {
    std::fs::read(path)
        .map(|b| &*Box::leak(b.into_boxed_slice()))
        .map_err(|e| e.to_string())
}

/// The names of the parts' files, where the source keeps them.
#[cfg(test)]
const SOURCES: [&str; PARTS] = [
    "photos-1.bin",
    "photos-2.bin",
    "photos-3.bin",
    "photos-4.bin",
    "photos-5.bin",
];

/// The pack made from the parts in `dir`.
#[cfg(test)]
pub(crate) fn made_of(dir: &Path) -> std::io::Result<Vec<u8>> {
    let mut out = Vec::new();
    out.extend_from_slice(b"LAPK");
    for w in [FORMAT, DATA, PARTS as u32] {
        out.extend_from_slice(&w.to_le_bytes());
    }
    let index = out.len();
    out.resize(index + PARTS * 8, 0);
    for (i, name) in SOURCES.iter().enumerate() {
        out.resize(out.len().next_multiple_of(ALIGN), 0);
        let part = std::fs::read(dir.join(name))?;
        let at = index + i * 8;
        let here = out.len() as u32;
        out[at..at + 4].copy_from_slice(&here.to_le_bytes());
        out[at + 4..at + 8].copy_from_slice(&(part.len() as u32).to_le_bytes());
        out.extend_from_slice(&part);
    }
    Ok(out)
}

/// For the tests: the pack made from the source's own files.
#[cfg(test)]
fn from_source() -> Pack {
    let dir = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("src")
        .join("map");
    let bytes = made_of(&dir).expect("the map's files");
    parts(Box::leak(bytes.into_boxed_slice())).expect("a whole pack")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn source() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("src")
            .join("map")
    }

    #[test]
    fn a_pack_is_made_the_same_each_time_and_read_whole() {
        let one = made_of(&source()).unwrap();
        let two = made_of(&source()).unwrap();
        assert!(one == two, "the same data, the same file");
        let pack = parts(Box::leak(one.into_boxed_slice())).unwrap();
        assert_eq!(pack.photos.len(), PARTS);
    }

    #[test]
    fn a_broken_or_other_pack_is_not_used() {
        let good = made_of(&source()).unwrap();
        let leak = |b: Vec<u8>| &*Box::leak(b.into_boxed_slice());
        // Cut short.
        assert!(parts(leak(good[..good.len() - 1].to_vec())).is_err());
        // Of other data.
        let mut other = good.clone();
        other[8..12].copy_from_slice(&(DATA + 1).to_le_bytes());
        assert!(
            parts(leak(other))
                .err()
                .unwrap()
                .contains("another version")
        );
        // The pack of 5.0.0 has its own number of parts.
        let mut before = good.clone();
        before[8..12].copy_from_slice(&BEFORE.0.to_le_bytes());
        assert!(parts(leak(before)).err().unwrap().contains("not 8"));
        // Not a pack at all.
        assert!(parts(leak(b"PK\x03\x04 a zip, not a pack".to_vec())).is_err());
    }

    #[test]
    fn the_first_whole_pack_found_is_used() {
        let dir = std::env::temp_dir().join(format!("achievements-pack-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("Local-interactives")).unwrap();
        let beside = dir.join(PACK_FILE);
        let inside = dir.join("Local-interactives").join(PACK_FILE);
        std::fs::write(&beside, b"LAPK broken").unwrap();
        std::fs::write(&inside, made_of(&source()).unwrap()).unwrap();
        // (The test's own pack is already set; only what is found is asked.)
        let read = |p: &PathBuf| {
            std::fs::read(p)
                .ok()
                .map(|b| &*Box::leak(b.into_boxed_slice()))
        };
        let found = [beside.clone(), inside.clone()]
            .iter()
            .find_map(|p| read(p).and_then(|b| parts(b).ok()).map(|_| p.clone()));
        assert_eq!(found, Some(inside));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The pack of 5.0.0 at `LOCAL_ACHIEVEMENTS_OLD_PACK`: whole, and its
    /// photos the same ones in the same order.
    #[test]
    #[ignore = "needs the pack of 5.0.0"]
    fn the_pack_before_is_still_read() {
        let at = std::env::var_os("LOCAL_ACHIEVEMENTS_OLD_PACK").expect("a path");
        let old = parts(map_file(Path::new(&at)).unwrap()).unwrap();
        let new = from_source();
        assert_eq!((old.photos.len(), new.photos.len()), (BEFORE.1, PARTS));
        let all = |pack: &Pack| {
            let each = pack.photos.iter().copied().flat_map(|file| {
                (0..word(file, 4).unwrap()).map(move |i| {
                    let (from, len) = (word(file, 8 + i * 8), word(file, 12 + i * 8));
                    &file[from.unwrap()..][..len.unwrap()]
                })
            });
            each.collect::<Vec<_>>()
        };
        let (old, new) = (all(&old), all(&new));
        assert_eq!(old.len(), new.len());
        for i in (0..old.len()).step_by(41) {
            let was = crate::paint::read_picture(old[i]).unwrap();
            let (w, h, now) = crate::av1::read(new[i]).unwrap();
            assert_eq!((was.w, was.h), (w, h), "{i}");
            let far: u64 = (was.bgra.iter().zip(&now))
                .map(|(a, b)| u64::from(a.abs_diff(*b)))
                .sum();
            assert!(far / (now.len() as u64) < 6, "{i}: {far}");
        }
    }

    /// Writes the pack to `LOCAL_ACHIEVEMENTS_PACK`, for a release.
    #[test]
    #[ignore = "writes the pack for a release"]
    fn make_pack() {
        let out = std::env::var_os("LOCAL_ACHIEVEMENTS_PACK").expect("LOCAL_ACHIEVEMENTS_PACK");
        std::fs::write(&out, made_of(&source()).unwrap()).unwrap();
    }
}
