//! What the user has, taken to another computer: written whole into one file
//! in the mod's folder, and read from such a file that was put there. Not
//! in it: how the mod looks and its buttons.

use super::*;

const PREFIX: &str = "local-interactive-export";
const ABOUT: &str = "\
; Local-Interactive export 1: progress, ticks, map filter, filter sets and notes.
; Put this file into the mod's folder on another PC and choose Import in the settings.
";
/// The first line's beginning, by which such a file is known.
const KNOWN: &str = "; Local-Interactive export ";
/// Larger than any of ours.
const MOST: u64 = 16 * 1024 * 1024;

/// The folder they are in: the one the mod's own file is in.
pub(crate) fn folder() -> Option<PathBuf> {
    let file = host().one_file().or_else(|| path_of(FILE))?;
    file.parent().map(Path::to_owned)
}

/// Such a file in the folder, and when it was written by its name (else by
/// the file's own time).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Found {
    pub(crate) path: PathBuf,
    /// As local time, read as UTC.
    pub(crate) at: u64,
}

/// Those there, the newest first.
pub(crate) fn found() -> Vec<Found> {
    let Some(dir) = folder().and_then(|d| std::fs::read_dir(d).ok()) else {
        return Vec::new();
    };
    let mut all: Vec<Found> = (dir.flatten())
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            let rest = name.strip_prefix(PREFIX)?.strip_suffix(".txt")?;
            // (Downloaded twice it is called "... (1).txt".)
            let stamp = rest.strip_prefix('-').and_then(|s| s.get(..15));
            let at = stamp.and_then(stamp_time).or_else(|| {
                let at = e.metadata().ok()?.modified().ok()?;
                let at = at.duration_since(UNIX_EPOCH).ok()?.as_secs();
                u64::try_from(at as i64 + local_offset()).ok()
            })?;
            Some(Found { path: e.path(), at })
        })
        .collect();
    all.sort_by(|a, b| (b.at, &a.path).cmp(&(a.at, &b.path)));
    all
}

/// Writes one; whether it is there.
pub(crate) fn write() -> bool {
    let Some(folder) = folder() else {
        return false;
    };
    // (Another of the same second is not written over: it may be all there is
    // of a profile that is gone.)
    let named = |on| folder.join(format!("{PREFIX}-{}.txt", stamp(on)));
    let Some(path) = (0..60).map(named).find(|path| !path.exists()) else {
        return false;
    };
    let mut parts = vec![(FILE.to_owned(), format_file(&progress()))];
    parts.extend(checklist::copy_text().map(|text| (checklist::FILE.to_owned(), text)));
    parts.push((own::COPY.to_owned(), own::copy_text()));
    match write_whole(&path, &store::whole(ABOUT, &parts)) {
        Ok(()) => {
            tracing::info!(to = %path.display(), "achievements: progress exported");
            true
        }
        Err(e) => {
            tracing::warn!(to = %path.display(), "achievements: not exported: {e}");
            false
        }
    }
}

/// What such a file has.
#[derive(Debug, Default, PartialEq)]
pub(crate) struct Carried {
    pub(crate) progress: Option<Progress>,
    pub(crate) ticks: Option<String>,
    pub(crate) mine: Option<String>,
}

/// The text of such a file; None: it is none, or damaged.
fn carried(text: &str) -> Option<Carried> {
    let first = text.trim_start_matches('\u{FEFF}').lines().next()?;
    if !first.starts_with(KNOWN) {
        return None;
    }
    in_parts(text)
}

/// The same of a text known to be one, or a copy (`copies`).
pub(crate) fn in_parts(text: &str) -> Option<Carried> {
    let mut out = Carried::default();
    for (name, text) in store::parts(text) {
        match name.as_str() {
            FILE => out.progress = Some(parse_file(&text)?.0),
            checklist::FILE => out.ticks = Some(text),
            own::COPY => out.mine = Some(text),
            _ => {}
        }
    }
    (out != Carried::default()).then_some(out)
}

/// All is as in the file at `path`, what was there before copied first;
/// whether it was.
pub(crate) fn read(path: &Path) -> bool {
    let fits = std::fs::metadata(path).is_ok_and(|m| m.is_file() && m.len() <= MOST);
    let text = (fits.then(|| std::fs::read(path).ok()).flatten()).map(|b| decode(&b));
    let Some(carried) = text.as_deref().and_then(carried) else {
        tracing::warn!(from = %path.display(), "achievements: not one of ours, or damaged; not imported");
        return false;
    };
    let done = copies::keep(copies::Kind::Before).is_some() && put_back(carried);
    if done {
        tracing::info!(from = %path.display(), "achievements: progress imported");
    }
    done
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_whole_file_of_ours_is_read() {
        let progress = format!("{HEADER}3\t100\t5\n");
        let parts = vec![
            (FILE.to_owned(), progress.clone()),
            (checklist::FILE.to_owned(), "waink\t3\n".to_owned()),
            (own::COPY.to_owned(), "# x\n".to_owned()),
        ];
        let text = store::whole(ABOUT, &parts);
        let back = carried(&text).unwrap();
        assert_eq!(back.progress, parse_file(&progress).map(|p| p.0));
        assert_eq!(back.ticks.as_deref(), Some("waink\t3\n"));
        assert_eq!(back.mine.as_deref(), Some("# x\n"));
        assert_eq!(carried(&text.replace('\n', "\r\n")), Some(back));
        // The mod's own file is none, and neither is another text, or one
        // whose progress is no progress.
        assert_eq!(carried(&store::whole("; x\n", &parts)), None);
        assert_eq!(carried("[[achievements.txt]]\n"), None);
        assert_eq!(carried(ABOUT), None);
        assert_eq!(carried(""), None);
        let odd = vec![(FILE.to_owned(), "what is this\n".to_owned())];
        assert_eq!(carried(&store::whole(ABOUT, &odd)), None);
    }
}
