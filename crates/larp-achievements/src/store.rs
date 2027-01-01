//! Where the progress, the settings and the ticks are kept: each a file of
//! its own beside the title's settings (`Host::file`), or all of them parts
//! of one file (`Host::one_file`), so that a mod puts no folder anywhere.
//!
//! A part begins with a line of its name in double brackets
//! (`[[achievements.txt]]`) and ends where the next one begins. The file is
//! read again before each write, and written whole.

use std::io::{Error, ErrorKind, Result};
use std::path::{Path, PathBuf};
use std::sync::{Mutex, PoisonError};

use super::{host, write_whole};

/// One at a time: a write of one part must not undo another's.
static BUSY: Mutex<()> = Mutex::new(());

const ABOUT: &str = "\
; Local-Interactive: your progress, settings and ticks, kept on this PC only.
; Delete this file to start anew.
";

fn name_in(line: &str) -> Option<&str> {
    line.trim()
        .strip_prefix("[[")?
        .strip_suffix("]]")
        .filter(|name| !name.is_empty())
}

/// The parts of a file: their names and texts, in order.
pub(crate) fn parts(text: &str) -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> = Vec::new();
    for line in text.lines() {
        if let Some(name) = name_in(line) {
            out.push((name.to_owned(), String::new()));
        } else if let Some((_, text)) = out.last_mut() {
            text.push_str(line);
            text.push('\n');
        }
    }
    // (The empty line before the next part is not this one's.)
    for (_, text) in &mut out {
        if text.ends_with("\n\n") {
            text.pop();
        }
    }
    out
}

/// A file of these parts, `about` before them.
pub(crate) fn whole(about: &str, parts: &[(String, String)]) -> String {
    let mut out = about.to_owned();
    for (name, text) in parts {
        out.push_str(&format!("\n[[{name}]]\n{text}"));
        if !text.ends_with('\n') {
            out.push('\n');
        }
    }
    out
}

/// The parts in the file at `path`; none when there is no such file.
fn parts_at(path: &Path) -> Result<Vec<(String, String)>> {
    match std::fs::read(path) {
        Ok(bytes) => Ok(parts(&super::decode(&bytes))),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(Vec::new()),
        Err(e) => Err(e),
    }
}

fn put_at(path: &Path, change: impl FnOnce(&mut Vec<(String, String)>)) -> Result<()> {
    let _one = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    let mut parts = parts_at(path)?;
    if parts.is_empty() && std::fs::metadata(path).is_ok_and(|m| m.len() > 0) {
        // (Damaged: what is there is kept beside it.)
        let mut aside = path.as_os_str().to_owned();
        aside.push(".damaged");
        tracing::warn!("achievements: the file has nothing of ours; kept as {aside:?}");
        std::fs::copy(path, aside)?;
    }
    change(&mut parts);
    write_whole(path, &whole(ABOUT, &parts))
}

fn set(parts: &mut Vec<(String, String)>, name: &str, text: &str) {
    match parts.iter_mut().find(|(n, _)| n == name) {
        Some(part) => part.1 = text.to_owned(),
        None => parts.push((name.to_owned(), text.to_owned())),
    }
}

/// What is kept as `name`: `NotFound` when there is none (yet).
pub(crate) fn read(name: &str) -> Result<Vec<u8>> {
    let none = || Error::from(ErrorKind::NotFound);
    let Some(one) = host().one_file() else {
        return std::fs::read(host().file(name).ok_or_else(none)?);
    };
    let _one = BUSY.lock().unwrap_or_else(PoisonError::into_inner);
    let part = parts_at(&one)?.into_iter().find(|(n, _)| n == name);
    part.map(|(_, text)| text.into_bytes()).ok_or_else(none)
}

/// Keeps `text` as `name`. Nothing is written while it is not known where.
pub(crate) fn write(name: &str, text: &str) -> Result<()> {
    match (host().one_file(), host().file(name)) {
        (Some(one), _) => put_at(&one, |parts| set(parts, name, text)),
        (None, Some(path)) => write_whole(&path, text),
        (None, None) => return Ok(()),
    }?;
    if [super::FILE, super::checklist::FILE].contains(&name) || super::own::copied(name) {
        super::copies::soon();
    }
    Ok(())
}

/// Where a file of its own goes that is not one of the parts: beside the one
/// file. None while it is not known where.
pub(crate) fn beside(name: &str) -> Option<PathBuf> {
    match host().one_file() {
        Some(one) => Some(one.with_file_name(name)),
        None => host().file(name),
    }
}

/// The names kept that begin with `start`, in order.
pub(crate) fn names(start: &str) -> Vec<String> {
    let mut out: Vec<String> = match (host().one_file(), host().file(start)) {
        (Some(one), _) => parts_at(&one)
            .unwrap_or_default()
            .into_iter()
            .map(|(name, _)| name)
            .collect(),
        (None, path) => path
            .and_then(|p| std::fs::read_dir(p.parent()?).ok())
            .into_iter()
            .flatten()
            .flatten()
            .filter_map(|e| e.file_name().into_string().ok())
            .collect(),
    };
    out.retain(|name| name.starts_with(start));
    out.sort();
    out
}

pub(crate) fn remove(name: &str) {
    if let Some(one) = host().one_file() {
        let _ = put_at(&one, |parts| parts.retain(|(n, _)| n != name));
    } else if let Some(path) = host().file(name) {
        let _ = std::fs::remove_file(path);
    }
}

/// The same for all of `names`, at once.
pub(crate) fn remove_all(names: &[String]) {
    match host().one_file() {
        _ if names.is_empty() => {}
        Some(one) => {
            if let Err(e) = put_at(&one, |parts| parts.retain(|(n, _)| !names.contains(n))) {
                tracing::warn!("achievements: parts not removed: {e}");
            }
        }
        None => names.iter().for_each(|name| remove(name)),
    }
}

/// Brings what an earlier version kept in `folder` into the one file, when
/// there is none yet. The folder is only read. Whether it did.
pub fn move_in(folder: &Path) -> bool {
    host()
        .one_file()
        .is_some_and(|one| move_in_to(folder, &one))
}

fn move_in_to(folder: &Path, one: &Path) -> bool {
    if one.exists() {
        return false;
    }
    // (Another program may have them open as the game starts.)
    let mut old = old_parts(folder);
    for _ in 0..8 {
        if old.is_some() {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        old = old_parts(folder);
    }
    let Some(parts) = old.filter(|parts| !parts.is_empty()) else {
        return false;
    };
    match write_whole(one, &whole(ABOUT, &parts)) {
        Ok(()) => {
            tracing::info!(from = %folder.display(), to = %one.display(), "achievements: brought over");
            true
        }
        Err(e) => {
            tracing::warn!(to = %one.display(), "achievements: not brought over: {e}");
            false
        }
    }
}

/// Brings the one file an earlier version kept at `old` to `one`, where it
/// is kept now, when there is none there yet. Whether it did.
pub fn move_file_in(old: &Path, one: &Path) -> bool {
    move_file_to(old, one)
}

/// Which file is kept in: `one`, or the earlier one at `old` while that is
/// there and could not be brought over (taken by another program): then the
/// settings and ticks stay in it, and nothing older is brought over.
pub fn kept_file(old: &Path, one: PathBuf) -> PathBuf {
    if !one.exists() && old.is_file() {
        old.to_path_buf()
    } else {
        one
    }
}

fn move_file_to(old: &Path, one: &Path) -> bool {
    if one.exists() || !old.is_file() {
        return false;
    }
    let moved = one
        .parent()
        .map_or(Ok(()), std::fs::create_dir_all)
        .and_then(|()| std::fs::rename(old, one))
        // (Elsewhere, or not to be moved: a copy, and the old one stays.)
        .or_else(|_| std::fs::copy(old, one).map(|_| ()));
    match moved {
        Ok(()) => {
            tracing::info!(from = %old.display(), to = %one.display(), "achievements: brought over");
            true
        }
        Err(e) => {
            tracing::warn!(to = %one.display(), "achievements: not brought over: {e}");
            false
        }
    }
}

/// What an earlier version kept in `folder`, as parts; None when some of it
/// is there but could not be read (it is brought over another time).
fn old_parts(folder: &Path) -> Option<Vec<(String, String)>> {
    let mut failed = false;
    let mut read = |name: &str| match std::fs::read(folder.join(name)) {
        Ok(bytes) => Some(super::decode(&bytes)),
        Err(e) if e.kind() == ErrorKind::NotFound => None,
        Err(e) => {
            tracing::warn!(name, "achievements: not brought over yet: {e}");
            failed = true;
            None
        }
    };
    let mut parts = Vec::new();
    if let Some(text) = read(super::CONFIG_FILE) {
        parts.push((super::CONFIG_FILE.to_owned(), super::settings_of(&text)));
    }
    for name in [super::FILE, super::checklist::FILE] {
        parts.extend(read(name).map(|text| (name.to_owned(), text)));
    }
    (!failed).then_some(parts)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_cannot_be_read_is_not_brought_over() {
        let dir = std::env::temp_dir().join(format!("achievements-old-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(old_parts(&dir), Some(Vec::new()));
        std::fs::write(dir.join(super::super::checklist::FILE), "waink\t3\n").unwrap();
        let parts = old_parts(&dir).unwrap();
        assert_eq!(parts.len(), 1);
        // (A folder where the file is: it is there, and it cannot be read.)
        std::fs::create_dir_all(dir.join(super::super::FILE)).unwrap();
        assert_eq!(old_parts(&dir), None);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn earlier_files_come_into_the_folder() {
        let dir = std::env::temp_dir().join(format!("achievements-move-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mods = dir.join("mods");
        let one = mods
            .join("Local-interactives")
            .join("local_achievements.txt");
        std::fs::create_dir_all(&mods).unwrap();
        // Nothing there: nothing done.
        assert!(!move_file_to(&mods.join("local_achievements.txt"), &one));
        assert!(!move_in_to(&mods.join("local-achievements"), &one));
        assert!(!one.exists());
        // The one file of 3.0 (test14 to test21) beside the dll.
        let old = mods.join("local_achievements.txt");
        std::fs::write(&old, "; x\n\n[[checklist.txt]]\nwaink\t3\n").unwrap();
        assert!(move_file_to(&old, &one));
        assert!(!old.exists());
        assert_eq!(
            std::fs::read_to_string(&one).unwrap(),
            "; x\n\n[[checklist.txt]]\nwaink\t3\n"
        );
        // One that could not be moved is kept on in, and the folder of 2.x
        // is not brought over beside it.
        let (moved, two) = (dir.join("moved.txt"), mods.join("local-achievements"));
        std::fs::rename(&one, &moved).unwrap();
        std::fs::write(&old, "mine").unwrap();
        std::fs::create_dir_all(&two).unwrap();
        std::fs::write(two.join(super::super::checklist::FILE), "waink\t5\n").unwrap();
        let kept = kept_file(&old, one.clone());
        assert_eq!(kept, old);
        assert!(!move_in_to(&two, &kept));
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "mine");
        assert!(!one.exists());
        std::fs::remove_dir_all(&two).unwrap();
        std::fs::remove_file(&old).unwrap();
        std::fs::rename(&moved, &one).unwrap();
        assert_eq!(kept_file(&old, one.clone()), one);
        // What is there already is never overwritten.
        std::fs::write(&old, "older").unwrap();
        assert_eq!(kept_file(&old, one.clone()), one);
        assert!(!move_file_to(&old, &one));
        assert!(old.exists() && std::fs::read_to_string(&one).unwrap().contains("waink"));
        // The folder of 2.x, when there is no one file yet.
        std::fs::remove_file(&one).unwrap();
        std::fs::remove_file(&old).unwrap();
        let two = mods.join("local-achievements");
        std::fs::create_dir_all(&two).unwrap();
        std::fs::write(two.join(super::super::checklist::FILE), "waink\t5\n").unwrap();
        assert!(move_in_to(&two, &one));
        let parts = parts_at(&one).unwrap();
        assert_eq!(
            parts,
            vec![(
                super::super::checklist::FILE.to_owned(),
                "waink\t5\n".to_owned()
            )]
        );
        // Only read: the old folder stays as it was.
        assert!(two.join(super::super::checklist::FILE).exists());
        assert!(!move_in_to(&two, &one));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn parts_come_back_as_they_were() {
        let mut all = Vec::new();
        set(&mut all, "a.ini", "; x\nkey = [1]\n\n; y\nb = 2\n");
        set(&mut all, "b.txt", "# none\n1\t100\t5\n");
        set(&mut all, "c.txt", "no end");
        let text = whole(ABOUT, &all);
        all[2].1.push('\n');
        assert_eq!(parts(&text), all);
        assert_eq!(parts(&text.replace('\n', "\r\n")), all);
        assert_eq!(whole(ABOUT, &parts(&text)), text);
        // Another in its place; the others stay.
        set(&mut all, "b.txt", "# none\n");
        let again = parts(&whole(ABOUT, &all));
        assert_eq!(again[1].1, "# none\n");
        assert_eq!((again.len(), &again[0]), (3, &all[0]));
        assert!(parts("what\nis this\n").is_empty());
    }

    #[test]
    fn a_damaged_file_is_kept_beside() {
        let dir = std::env::temp_dir().join(format!("achievements-hurt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("one.txt");
        std::fs::write(&path, [0u8; 300]).unwrap();
        put_at(&path, |p| set(p, "a", "1\n")).unwrap();
        assert_eq!(parts_at(&path).unwrap().len(), 1);
        assert_eq!(
            std::fs::read(dir.join("one.txt.damaged")).unwrap(),
            [0u8; 300]
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn one_file_is_kept_whole() {
        let dir = std::env::temp_dir().join(format!("achievements-one-{}", std::process::id()));
        let path = dir.join("mods").join("one.txt");
        assert!(parts_at(&path).unwrap().is_empty());
        put_at(&path, |p| set(p, "a", "1\n")).unwrap();
        put_at(&path, |p| set(p, "b", "2\n")).unwrap();
        put_at(&path, |p| set(p, "a", "3\n")).unwrap();
        let has = |n: &str| {
            let all = parts_at(&path).unwrap();
            all.into_iter().find(|(name, _)| name == n).map(|p| p.1)
        };
        assert_eq!(
            (has("a"), has("b")),
            (Some("3\n".into()), Some("2\n".into()))
        );
        put_at(&path, |p| p.retain(|(n, _)| n != "a")).unwrap();
        assert_eq!((has("a"), has("b")), (None, Some("2\n".into())));
        // Nothing else is left beside it.
        assert_eq!(std::fs::read_dir(dir.join("mods")).unwrap().count(), 1);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
