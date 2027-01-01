//! What is done, in a file of its own for other programs to read
//! (`progress.txt`, beside the one the mod keeps everything in). It is only
//! written, never read: the ticks and the progress are kept elsewhere.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};

use super::{Had, map, places_had};
use crate::{store, write_whole};

const FILE: &str = "progress.txt";

const ABOUT: &str = "\
# Local-Interactive: what is done in the save the mod read last, for other programs.
# <place>\\tgame: the game says so; <place>\\town: ticked by the player or the mod.
# The mod writes this file anew and never reads it.
";

/// The text last written: what has not changed is not written again.
static LAST: Mutex<String> = Mutex::new(String::new());
/// The save that is loaded was read whole.
static WHOLE: AtomicBool = AtomicBool::new(false);

/// The places that are done, by their keys, in order.
fn text(places: &[map::Place], had: &[Had]) -> String {
    let mut done: Vec<(&str, &str)> = (places.iter().zip(had))
        .filter_map(|(p, had)| match had {
            Had::Game => Some((p.key, "game")),
            Had::Own => Some((p.key, "own")),
            Had::No | Had::Tried => None,
        })
        .collect();
    done.sort_unstable();
    let mut out = ABOUT.to_owned();
    for (key, how) in done {
        out.extend([key, "\t", how, "\n"]);
    }
    out
}

/// Keeps `text` at `path`, unless it is there as `last`. Whether it was
/// written.
fn keep(path: &Path, text: String, last: &mut String) -> std::io::Result<bool> {
    if *last == text && path.exists() {
        return Ok(false);
    }
    write_whole(path, &text)?;
    *last = text;
    Ok(true)
}

/// The game's counts were read whole: it is written. (Right after a save is
/// loaded some of them may not be there yet, and another program would take
/// what is missing for not done.)
pub(super) fn read_whole() {
    WHOLE.store(true, Ordering::Release);
    write();
}

/// Something was ticked, or a tick taken back: written again, if the save was
/// read whole by then.
pub(super) fn again() {
    if WHOLE.load(Ordering::Acquire) {
        write();
    }
}

/// Another save is loaded: not before it is read whole.
pub(super) fn forget() {
    WHOLE.store(false, Ordering::Release);
}

fn write() {
    let Some(path) = store::beside(FILE) else {
        return;
    };
    let text = text(&map::data().places, &places_had());
    let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    if let Err(e) = keep(&path, text, &mut last) {
        tracing::warn!("checklist: {FILE} not written: {e}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_places_done_are_told_in_order() {
        let places = &map::data().places;
        let mut had = vec![Had::No; places.len()];
        (had[0], had[1], had[2], had[3]) = (Had::Own, Had::Game, Had::Tried, Had::Game);
        let text = text(places, &had);
        assert!(text.starts_with(ABOUT));
        assert!(ABOUT.lines().all(|l| l.starts_with('#')));
        let rows: Vec<&str> = text.lines().filter(|l| !l.starts_with('#')).collect();
        let mut wanted = vec![
            format!("{}\town", places[0].key),
            format!("{}\tgame", places[1].key),
            format!("{}\tgame", places[3].key),
        ];
        wanted.sort();
        assert_eq!(rows, wanted);
    }

    #[test]
    fn it_is_written_only_when_it_changes() {
        let dir = std::env::temp_dir().join(format!("told-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let path = dir.join(FILE);
        let mut last = String::new();
        let mut put = |text: &str| keep(&path, text.to_owned(), &mut last).unwrap();
        assert!(put("a\tgame\n"));
        assert!(!put("a\tgame\n"));
        assert!(put("a\tgame\nb\town\n"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "a\tgame\nb\town\n");
        // (Deleted meanwhile: it is made again.)
        std::fs::remove_file(&path).unwrap();
        assert!(put("a\tgame\nb\town\n"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
