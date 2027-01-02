//! Achievements, kept on this PC: a notice in the top right corner with a
//! short chime when the title unlocks one, and a page of them on a key (F4
//! by default) with the count and percentage.
//!
//! Offline there is no service to take them, but before each progress
//! update for `achievements.xboxlive.com` the title asks for that request's
//! token (`XUserGetTokenAndSignatureAsync`, `modules::xuser`), which hands
//! the layer the request's method, URL and body. When the request is that
//! update, the numeric id and percentage of each achievement in the body are
//! kept, the highest per id. Nothing is sent anywhere, no account is used,
//! the token request still fails exactly as before, and the title's saves
//! are never opened: a save loaded with achievements already earned is
//! credited when the title reports them again.
//!
//! Written by Kindeeer (github.com/Kindeeer) for VODKA and the
//! Local-Interactive mod. Copyright (C) 2026 Kindeeer, GPL-3.0-or-later.
//!
//! Reading the update body is from larpcity/larp #3313 (zorde23); the
//! notice, the page and the chime follow larpcity/larp #4686 (Lucy,
//! Amzi-01), drawn here with VODKA's own overlay panels.
//!
//! Files, all beside the title's `settings.ini` (`<data>/<TITLE ID>/`):
//! - `achievements.txt`: the progress, a line per achievement,
//!   `<id> <percent> <unlocked at>` (Unix seconds, 0 when not known), after
//!   a `#` comment. Rewritten whole (written beside, then renamed over) only
//!   when a percentage goes up. Files of #3313's two columns are read too.
//! - `achievements.ini`: the settings: how many achievements the title has
//!   (`total`, for the "12/55 (22%)" count; 0 shows the count alone), the
//!   language (`en`, `pl`, `de`, `fr`, ...), the notice, its sound, and the page's key.
//!   Written with its defaults when there is none.
//! - `achievements-names.txt`: names of the user's own, `<id>=<name>`, shown
//!   in place of the numbers. VODKA ships no names, descriptions or icons.
//! - `achievement.wav`: played in place of the built-in chime, if present.
//!
//! A host may keep them all in one file instead (`store`), as the mod does:
//! its pictures and sounds are its own, and nothing else is looked for.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use welcome::Welcome;

mod album;
mod av1;
mod binds;
mod binds_page;
mod carry;
mod checklist;
mod checklist_page;
mod copies;
mod corner;
mod entry;
mod gps;
mod gps_page;
mod gui;
mod guide;
mod host;
pub mod keys;
mod knows;
mod lang_file;
mod loot;
mod map;
mod map_page;
mod more;
mod own;
mod pack;
mod paint;
mod pattern;
mod photos;
mod players;
mod profile;
mod round_button;
mod saves_page;
mod sizes;
mod stats_page;
mod store;
mod trip;
#[cfg(not(windows))]
mod unix;
mod welcome;
mod went;

pub use binds::{actions_held, map_zoom};
pub use checklist::{
    Counts, Missions, Single, Wanted, counts_gone, counts_of_before, counts_read, counts_read_as,
};
/// Whether the checklist records this map point as complete.
pub fn place_done(place: usize) -> bool {
    checklist::places_had().get(place).is_some_and(|had| had.done())
}

pub use corner::{Corner, corner_now, corner_picture, corner_turning};
pub use gps::{ArrowColor, Gps, gps};
pub use guide::{Arrow, guide_now, guide_picture, guide_shown, guiding, on_game_map};
use host::host;
pub use host::{
    Here, Host, Image, LastInput, Painter, SLIDE_GONE, Screen, Shot, Teleport, set_host,
};
pub use knows::{Over, carried, encounters_over, knows, memberships};
pub use loot::{AROUND, Thing, loot_can, loot_near, loot_opened, loot_seen};
pub use map::theirs::{GamesSign, games_signs, games_signs_wanted, place_of_games_sign};
pub use map::{map_focused, map_moves};
pub use map_page::{
    Close, Compass, GameMap, MiniMap, OverMap, Shown, Sign, Signs, compass_place, minimap_place,
    over_buttons, over_filter_open, over_filter_pointer, over_filter_wheel, over_input, over_key,
    over_map_shown, over_open, over_place, over_shown, over_tick,
};
pub use pack::{PACK_FILE, open_pack};
pub use sizes::{Sizes, game_sizes};
pub use store::{kept_file, move_file_in, move_in};
pub use trip::keeps_goal;
pub use went::went;

/// A program with the achievements built in (VODKA) creates a named event
/// of this name and its process id (`Local\\LocalAchievementsHost-1234`),
/// so that the Local-Interactive mod, loaded beside it, stands aside: a
/// notice shows once.
pub const BUILT_IN_EVENT: &str = "Local\\LocalAchievementsHost-";

/// That event's name for this process.
pub fn built_in_event_name() -> Vec<u16> {
    format!("{BUILT_IN_EVENT}{}", std::process::id())
        .encode_utf16()
        .chain([0])
        .collect()
}

/// The progress file's name, beside `settings.ini`.
pub(crate) const FILE: &str = "achievements.txt";
/// The settings' file.
pub(crate) const CONFIG_FILE: &str = "achievements.ini";
/// The user's own names.
pub(crate) const NAMES_FILE: &str = "achievements-names.txt";
/// The user's own sound.
pub(crate) const SOUND_FILE: &str = "achievement.wav";
/// The user's own sound for the last achievement (all of them unlocked).
pub(crate) const PLATINUM_SOUND_FILE: &str = "achievement-platinum.wav";

/// The largest body read; the title's updates are under 200 bytes.
pub const MAX_BODY: usize = 64 << 10;

/// The most achievements kept; a title has tens of them.
const MAX_IDS: usize = 1024;

/// The deepest JSON nesting read; the update body has three levels.
const MAX_DEPTH: usize = 16;

const HEADER: &str = "# VODKA achievement progress, kept on this PC only: <id>\\t<percent>\\t<unlocked at, Unix seconds>\n";

// ------------------------------------------------------------ the request

/// Whether a URL is the achievements progress update,
/// `https://achievements.xboxlive.com/users/<user>/achievements/<scid>/update`:
/// the scheme and host in any case, an optional `:443`, the path exactly,
/// no query or fragment.
pub fn is_endpoint(url: &str) -> bool {
    let Some(rest) = url
        .get(..8)
        .filter(|s| s.eq_ignore_ascii_case("https://"))
        .and_then(|_| url.get(8..))
    else {
        return false;
    };
    let (authority, path) = rest.split_at(rest.find('/').unwrap_or(rest.len()));
    let host = authority.strip_suffix(":443").unwrap_or(authority);
    if !host.eq_ignore_ascii_case("achievements.xboxlive.com") || path.contains(['?', '#']) {
        return false;
    }
    let parts: Vec<&str> = path.split('/').collect();
    matches!(
        parts.as_slice(),
        ["", "users", user, "achievements", scid, "update"] if !user.is_empty() && !scid.is_empty()
    )
}

/// Whether a token request is the achievements progress update: `POST` to
/// [`is_endpoint`].
pub fn is_update(method: &str, url: &str) -> bool {
    method == "POST" && is_endpoint(url)
}

/// A JSON value, as much of it as the update body needs.
#[derive(Debug)]
enum Json {
    Null,
    Bool,
    /// The value, and whether it was written as a whole number.
    Num(f64, bool),
    Str(String),
    Arr(Vec<Json>),
    Obj(Vec<(String, Json)>),
}

impl Json {
    /// An object's first value for `key`.
    fn get(&self, key: &str) -> Option<&Json> {
        match self {
            Json::Obj(fields) => fields.iter().find(|(k, _)| k == key).map(|(_, v)| v),
            _ => None,
        }
    }
}

/// Strict JSON (RFC 8259) of a whole text; None for anything malformed,
/// trailing, or nested deeper than [`MAX_DEPTH`].
fn parse_json(text: &str) -> Option<Json> {
    let mut p = Parser {
        b: text.as_bytes(),
        i: 0,
    };
    let value = p.value(0)?;
    p.space();
    (p.i == p.b.len()).then_some(value)
}

struct Parser<'a> {
    b: &'a [u8],
    i: usize,
}

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.b.get(self.i).copied()
    }

    fn space(&mut self) {
        while matches!(self.peek(), Some(b' ' | b'\t' | b'\n' | b'\r')) {
            self.i += 1;
        }
    }

    fn eat(&mut self, word: &[u8]) -> Option<()> {
        let end = self.i.checked_add(word.len())?;
        (self.b.get(self.i..end)? == word).then(|| self.i = end)
    }

    fn value(&mut self, depth: usize) -> Option<Json> {
        if depth > MAX_DEPTH {
            return None;
        }
        self.space();
        match self.peek()? {
            b'{' => self.object(depth),
            b'[' => self.array(depth),
            b'"' => self.string().map(Json::Str),
            b't' => self.eat(b"true").map(|()| Json::Bool),
            b'f' => self.eat(b"false").map(|()| Json::Bool),
            b'n' => self.eat(b"null").map(|()| Json::Null),
            b'-' | b'0'..=b'9' => self.number(),
            _ => None,
        }
    }

    fn object(&mut self, depth: usize) -> Option<Json> {
        self.i += 1;
        let mut fields = Vec::new();
        self.space();
        if self.peek()? == b'}' {
            self.i += 1;
            return Some(Json::Obj(fields));
        }
        loop {
            self.space();
            let key = self.string()?;
            self.space();
            self.eat(b":")?;
            fields.push((key, self.value(depth + 1)?));
            self.space();
            match self.peek()? {
                b',' => self.i += 1,
                b'}' => {
                    self.i += 1;
                    return Some(Json::Obj(fields));
                }
                _ => return None,
            }
        }
    }

    fn array(&mut self, depth: usize) -> Option<Json> {
        self.i += 1;
        let mut items = Vec::new();
        self.space();
        if self.peek()? == b']' {
            self.i += 1;
            return Some(Json::Arr(items));
        }
        loop {
            items.push(self.value(depth + 1)?);
            self.space();
            match self.peek()? {
                b',' => self.i += 1,
                b']' => {
                    self.i += 1;
                    return Some(Json::Arr(items));
                }
                _ => return None,
            }
        }
    }

    fn string(&mut self) -> Option<String> {
        if self.peek()? != b'"' {
            return None;
        }
        self.i += 1;
        let mut out = String::new();
        loop {
            let start = self.i;
            while !matches!(self.peek()?, b'"' | b'\\' | 0..0x20) {
                self.i += 1;
            }
            // The input is a `str` and the stop bytes are ASCII.
            out.push_str(std::str::from_utf8(&self.b[start..self.i]).ok()?);
            match self.peek()? {
                b'"' => {
                    self.i += 1;
                    return Some(out);
                }
                b'\\' => {
                    self.i += 1;
                    let c = match self.peek()? {
                        b'"' => '"',
                        b'\\' => '\\',
                        b'/' => '/',
                        b'b' => '\u{8}',
                        b'f' => '\u{c}',
                        b'n' => '\n',
                        b'r' => '\r',
                        b't' => '\t',
                        b'u' => {
                            self.i += 1;
                            let unit = self.hex4()?;
                            self.i -= 1;
                            char::from_u32(u32::from(unit)).unwrap_or('\u{FFFD}')
                        }
                        _ => return None,
                    };
                    self.i += 1;
                    out.push(c);
                }
                _ => return None,
            }
        }
    }

    /// Four hex digits; a lone surrogate half is kept as U+FFFD by the caller.
    fn hex4(&mut self) -> Option<u16> {
        let digits = std::str::from_utf8(self.b.get(self.i..self.i.checked_add(4)?)?).ok()?;
        if !digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            return None;
        }
        self.i += 4;
        u16::from_str_radix(digits, 16).ok()
    }

    fn number(&mut self) -> Option<Json> {
        let start = self.i;
        let digits = |p: &mut Self| {
            let from = p.i;
            while matches!(p.peek(), Some(b'0'..=b'9')) {
                p.i += 1;
            }
            p.i > from
        };
        if self.peek() == Some(b'-') {
            self.i += 1;
        }
        if self.peek() == Some(b'0') {
            self.i += 1;
        } else if !digits(self) {
            return None;
        }
        let mut whole = true;
        if self.peek() == Some(b'.') {
            self.i += 1;
            whole = false;
            if !digits(self) {
                return None;
            }
        }
        if matches!(self.peek(), Some(b'e' | b'E')) {
            self.i += 1;
            whole = false;
            if matches!(self.peek(), Some(b'+' | b'-')) {
                self.i += 1;
            }
            if !digits(self) {
                return None;
            }
        }
        let text = std::str::from_utf8(&self.b[start..self.i]).ok()?;
        Some(Json::Num(text.parse().ok()?, whole))
    }
}

/// An achievement id: a whole number from 0 to `u32::MAX`, or a string of
/// only its digits (`"12"`).
fn id_of(value: &Json) -> Option<u32> {
    match value {
        Json::Str(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok(),
        Json::Num(n, true) if *n >= 0.0 && *n <= f64::from(u32::MAX) => Some(*n as u32),
        _ => None,
    }
}

/// A percentage, 0 to 100 (more is 100, a fraction is dropped): a number
/// that is not negative, or a string of only digits.
fn percent_of(value: &Json) -> Option<u8> {
    let n = match value {
        Json::Num(n, _) => *n,
        Json::Str(s) if !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) => s.parse().ok()?,
        _ => return None,
    };
    (n.is_finite() && n >= 0.0).then(|| n.min(100.0) as u8)
}

/// What one update reports: the percentage by id.
pub(crate) type Update = BTreeMap<u32, u8>;

/// The progress in an update body,
/// `{"action":"progressUpdate",...,"achievements":[{"id":"3","percentComplete":100}]}`.
/// None for a body that is too large, not UTF-8, not strict JSON, or has no
/// top-level `achievements` array. An item without a valid id and
/// percentage is skipped; the same id twice keeps the higher percentage.
pub(crate) fn parse_update(body: &[u8]) -> Option<Update> {
    if body.len() > MAX_BODY {
        return None;
    }
    // A C string's terminator, when the size counts it.
    let body = body.strip_suffix(b"\0").unwrap_or(body);
    let json = parse_json(std::str::from_utf8(body).ok()?)?;
    let Json::Arr(items) = json.get("achievements")? else {
        return None;
    };
    let mut out = Update::new();
    for item in items {
        let (Some(id), Some(percent)) = (
            item.get("id").and_then(id_of),
            item.get("percentComplete").and_then(percent_of),
        ) else {
            continue;
        };
        if out.len() >= MAX_IDS && !out.contains_key(&id) {
            continue;
        }
        let at = out.entry(id).or_insert(percent);
        *at = (*at).max(percent);
    }
    Some(out)
}

// ------------------------------------------------------------ the progress

/// One achievement's progress.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Got {
    /// 0 to 100; 100 is unlocked.
    pub(crate) percent: u8,
    /// When it was unlocked here (Unix seconds); 0 when not unlocked or not
    /// known.
    pub(crate) when: u64,
}

impl Got {
    fn unlocked(self) -> bool {
        self.percent >= 100
    }
}

/// Progress by id.
pub(crate) type Progress = BTreeMap<u32, Got>;

/// What a raise did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Raised {
    /// It went up, below 100.
    Progress(u32, u8),
    /// It reached 100.
    Unlocked(u32),
    /// Lines of the checklist went up, as the game told.
    Lines(Vec<checklist::Rose>),
}

/// Keeps the higher percentage for `id`, its unlock time `now` when it
/// reaches 100; what changed. A new id past [`MAX_IDS`] is not kept.
fn raise(kept: &mut Progress, id: u32, percent: u8, now: u64) -> Option<Raised> {
    let percent = percent.min(100);
    if percent <= kept.get(&id).map_or(0, |g| g.percent) {
        return None;
    }
    if !kept.contains_key(&id) && kept.len() >= MAX_IDS {
        return None;
    }
    let at = kept.entry(id).or_default();
    at.percent = percent;
    if percent >= 100 {
        at.when = now;
        Some(Raised::Unlocked(id))
    } else {
        Some(Raised::Progress(id, percent))
    }
}

/// Merges `update` into `kept`; what went up, in id order.
pub(crate) fn merge(kept: &mut Progress, update: &Update, now: u64) -> Vec<Raised> {
    update
        .iter()
        .filter_map(|(&id, &percent)| raise(kept, id, percent, now))
        .collect()
}

/// A progress file's text and how many lines were not understood: lines of
/// `<id> <percent> [<unlocked at>]` (any spaces or tabs), `#` comments and
/// blank lines skipped. None when it has lines and none of them is valid,
/// so that such a file is never written over.
pub(crate) fn parse_file(text: &str) -> Option<(Progress, usize)> {
    let mut out = Progress::new();
    let (mut lines, mut skipped) = (0, 0);
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        lines += 1;
        let mut f = line.split_whitespace();
        let (Some(id), Some(percent)) = (
            f.next().and_then(|t| t.parse::<u32>().ok()),
            f.next().and_then(|t| t.parse::<u32>().ok()),
        ) else {
            skipped += 1;
            continue;
        };
        let when = match f.next() {
            None => Some(0),
            Some(t) => t.parse::<u64>().ok(),
        };
        let (Some(when), None) = (when, f.next()) else {
            skipped += 1;
            continue;
        };
        if out.len() >= MAX_IDS && !out.contains_key(&id) {
            continue;
        }
        let percent = percent.min(100) as u8;
        let at = out.entry(id).or_default();
        if percent >= at.percent {
            *at = Got {
                percent,
                when: if percent >= 100 { when } else { 0 },
            };
        }
    }
    (lines == 0 || !out.is_empty()).then_some((out, skipped))
}

/// The file's text for `progress`.
pub(crate) fn format_file(progress: &Progress) -> String {
    let mut out = String::from(HEADER);
    for (id, got) in progress {
        out.push_str(&format!("{id}\t{}\t{}\n", got.percent, got.when));
    }
    out
}

/// A text file's text: UTF-16 by its byte order mark, else UTF-8 (a byte
/// order mark dropped, anything not UTF-8 replaced).
fn decode(bytes: &[u8]) -> String {
    let utf16 = |bytes: &[u8], le: bool| {
        let units: Vec<u16> = bytes
            .chunks_exact(2)
            .map(|p| {
                if le {
                    u16::from_le_bytes([p[0], p[1]])
                } else {
                    u16::from_be_bytes([p[0], p[1]])
                }
            })
            .collect();
        String::from_utf16_lossy(&units)
    };
    match bytes {
        [0xFF, 0xFE, rest @ ..] => utf16(rest, true),
        [0xFE, 0xFF, rest @ ..] => utf16(rest, false),
        [0xEF, 0xBB, 0xBF, rest @ ..] => String::from_utf8_lossy(rest).into_owned(),
        _ => String::from_utf8_lossy(bytes).into_owned(),
    }
}

/// The progress kept as `name`: missing is empty. An error for what cannot
/// be read or has no valid line.
pub(crate) fn read_kept(name: &str) -> std::io::Result<Progress> {
    progress_in(store::read(name), name)
}

fn progress_in(read: std::io::Result<Vec<u8>>, name: &str) -> std::io::Result<Progress> {
    let bytes = match read {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Progress::new()),
        Err(e) => return Err(e),
    };
    let (progress, skipped) = parse_file(&decode(&bytes))
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::InvalidData, "no valid line"))?;
    if skipped > 0 {
        tracing::warn!(
            name,
            skipped,
            "achievements: lines not understood, dropped at the next write"
        );
    }
    Ok(progress)
}

/// Writes `text` to `path` whole: to a file beside it, then renamed over
/// it, so that a crash while writing leaves the old file.
fn write_whole(path: &Path, text: &str) -> std::io::Result<()> {
    if let Some(dir) = path.parent()
        && !dir.as_os_str().is_empty()
    {
        std::fs::create_dir_all(dir)?;
    }
    let mut new = path.as_os_str().to_owned();
    new.push(".new");
    // (On the disk before it takes the old one's place: else a power cut may
    // leave neither.)
    let write = || {
        let mut file = std::fs::File::create(&new)?;
        std::io::Write::write_all(&mut file, text.as_bytes())?;
        file.sync_all()
    };
    // (Another program may have the old one open for a moment, to look for
    // viruses or to copy it.)
    let put = || {
        let mut tries = 0;
        loop {
            match std::fs::rename(&new, path) {
                Err(_) if tries < 4 => tries += 1,
                done => return done,
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
    };
    let written = write().and_then(|()| put());
    if written.is_err() {
        let _ = std::fs::remove_file(&new);
    }
    written
}

/// Keeps `progress` as `name`.
pub(crate) fn write_kept(name: &str, progress: &Progress) -> std::io::Result<()> {
    store::write(name, &format_file(progress))
}

/// The time in a name (`20261211-105100`, the local one) read as UTC.
fn stamp_time(stamp: &str) -> Option<u64> {
    let (date, time) = stamp.split_once('-')?;
    if date.len() != 8 || time.len() != 6 || !stamp.is_ascii() {
        return None;
    }
    let n = |s: &str| s.parse::<i64>().ok();
    let days = days_from_civil(n(&date[..4])?, n(&date[4..6])?, n(&date[6..])?);
    let secs = n(&time[..2])? * 3600 + n(&time[2..4])? * 60 + n(&time[4..])?;
    u64::try_from(days * 86_400 + secs).ok()
}

/// The local time now, `on` seconds on, as it is in a name.
fn stamp(on: i64) -> String {
    stamp_at(now() as i64 + local_offset() + on)
}

/// `local`, a local time read as UTC, as it is in a name.
fn stamp_at(local: i64) -> String {
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let t = local.rem_euclid(86_400);
    let (hour, minute, second) = (t / 3600, t / 60 % 60, t % 60);
    format!("{y:04}{m:02}{d:02}-{hour:02}{minute:02}{second:02}")
}

/// What was carried here, or copied, in place of what there is (what it has
/// none of stays); whether it is.
fn put_back(from: carry::Carried) -> bool {
    let _still = copies::still();
    if let Some(restored) = from.progress {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        if let Err(e) = write_kept(FILE, &restored) {
            tracing::warn!("achievements: the copy not restored: {e}");
            return false;
        }
        state.kept = Some(restored);
        state.frozen = false;
    }
    if let Some(text) = from.ticks {
        checklist::restore(&text);
    }
    if let Some(text) = from.mine {
        own::restore(&text);
    }
    checklist::progress_changed();
    true
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// The same as the clock on the wall has it.
fn now_local() -> u64 {
    now().saturating_add_signed(local_offset())
}

/// The folder the files live in, as a file there named `name`; None while
/// the title's data folder is not known (an empty path would put the file
/// in the current directory).
fn path_of(name: &str) -> Option<PathBuf> {
    host().file(name)
}

/// What this run knows.
struct State {
    /// The file's progress and what the title reported since; None until the
    /// file is read.
    kept: Option<Progress>,
    /// The file could not be read: it is never written this run.
    frozen: bool,
    /// A raise is not on disk yet (the last write failed).
    unsaved: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    kept: None,
    frozen: false,
    unsaved: false,
});

/// Reads the file into `state` the first time.
/// GTA VI reports the last of its achievements (all the others) as 1000:
/// the 55th of its list.
const LAST_AS_REPORTED: (u32, u32, u32) = (0x7952_987A, 1000, 55);

/// An id as the title's list has it.
fn as_listed(title: u32, id: u32) -> u32 {
    let (of, reported, listed) = LAST_AS_REPORTED;
    if title == of && id == reported {
        listed
    } else {
        id
    }
}

/// How many achievements are unlocked.
fn unlocked_so_far() -> usize {
    progress().values().filter(|g| g.unlocked()).count()
}

/// Progress kept under an id the list does not have, put under its own.
fn kept_as_listed(title: u32, mut kept: Progress) -> Progress {
    let (of, reported, listed) = LAST_AS_REPORTED;
    if title == of
        && let Some(got) = kept.remove(&reported)
    {
        let at = kept.entry(listed).or_default();
        if got.percent > at.percent || (got.percent == at.percent && at.when == 0) {
            *at = got;
        }
    }
    kept
}

fn loaded(state: &mut State) -> &mut Progress {
    if state.kept.is_none() {
        let read = read_kept(FILE).unwrap_or_else(|e| {
            state.frozen = true;
            tracing::warn!("achievements: could not read, progress kept for this run only: {e}");
            Progress::new()
        });
        let read = kept_as_listed(host().title_id(), read);
        // A copy as the run starts, if the progress changed since the last.
        #[cfg(not(test))]
        if !state.frozen {
            std::thread::spawn(copies::begin);
        }
        state.kept = Some(read);
    }
    state.kept.get_or_insert_with(Progress::new)
}

/// A copy of what is known.
fn progress() -> Progress {
    let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
    loaded(&mut state).clone()
}

/// An achievements progress update's body ([`is_update`] already checked):
/// its progress is merged and, when something went up, written; an unlock
/// shows a notice.
pub fn noted_update(body: &[u8]) {
    let Some(update) = parse_update(body) else {
        tracing::debug!(
            body_size = body.len(),
            "achievements: update body not understood"
        );
        return;
    };
    noted(update);
}

/// The title says how far some achievements are, by their number, in
/// percent: merged and shown as an update's.
pub fn noted(update: BTreeMap<u32, u8>) {
    checklist::follow(config(), &update);
    if update.is_empty() {
        return;
    }
    tracing::info!(?update, "achievements: the title reported progress");
    let title = host().title_id();
    let update: Update = update
        .into_iter()
        .map(|(id, percent)| (as_listed(title, id), percent))
        .collect();
    let raised = {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let state = &mut *state;
        let raised = merge(loaded(state), &update, now());
        if !state.frozen && (state.unsaved || !raised.is_empty()) {
            state.unsaved = false;
            if let Err(e) = write_kept(FILE, state.kept.as_ref().unwrap_or(&Progress::new())) {
                state.unsaved = true;
                tracing::warn!("achievements: could not write, will try again: {e}");
            }
        }
        raised
    };
    if !raised.is_empty() {
        // (What the checklist makes of the progress is made anew.)
        checklist::progress_changed();
    }
    for r in raised {
        match &r {
            Raised::Unlocked(id) => {
                tracing::info!(id, "achievement unlocked");
                checklist::unlocked();
            }
            Raised::Progress(id, percent) => tracing::info!(id, percent, "achievement progress"),
            Raised::Lines(_) => {}
        }
        send(r);
    }
}

/// The player ticks an achievement, or takes its tick back, on the page
/// (`Config::edit`): kept as one the title told of, with no notice.
fn tick_by_hand(id: u32, on: bool) {
    /// How far each was before its tick, for one taken back.
    static BEFORE: Mutex<Progress> = Mutex::new(Progress::new());
    // What there was before the first of them is copied.
    static COPIED: AtomicBool = AtomicBool::new(false);
    if !COPIED.swap(true, Ordering::Relaxed) {
        copies::keep(copies::Kind::Before);
    }
    {
        let mut state = STATE.lock().unwrap_or_else(|e| e.into_inner());
        let mut before = BEFORE.lock().unwrap_or_else(PoisonError::into_inner);
        set_by_hand(loaded(&mut state), &mut before, id, on, now());
        if !state.frozen {
            let written = write_kept(FILE, state.kept.as_ref().unwrap_or(&Progress::new()));
            state.unsaved = written.is_err();
            if let Err(e) = written {
                tracing::warn!("achievements: could not write, will try again: {e}");
            }
        }
    }
    tracing::info!(id, on, "achievement ticked by hand");
    checklist::progress_changed();
}

fn set_by_hand(kept: &mut Progress, before: &mut Progress, id: u32, on: bool, now: u64) {
    if on {
        let got = Got {
            percent: 100,
            when: now,
        };
        if let Some(was) = kept.insert(id, got).filter(|g| !g.unlocked()) {
            before.insert(id, was);
        }
    } else {
        match before.remove(&id) {
            Some(was) => kept.insert(id, was),
            None => kept.remove(&id),
        };
    }
}

/// Lines of the checklist went up: their notices.
fn lines_rose(rose: Vec<checklist::Rose>) {
    tracing::info!(lines = rose.len(), "checklist: lines went up");
    if sounds_as_found(config(), &rose) {
        found_sounds();
    }
    send(Raised::Lines(rose));
}

/// Something was found: its sound, if that is on.
pub(crate) fn found_sounds() {
    let c = config();
    if !c.sound || c.found_sound == FoundSound::Off {
        return;
    }
    let sound = c.found_sound;
    // (It is decoded the first time: not on the thread that tells.)
    let _ = std::thread::Builder::new()
        .name("found".into())
        .spawn(move || play(found_sound(sound)));
}

/// Whether something found is to be heard: not where a notice's own sound
/// comes for it (a line done), nor over one that still plays.
fn sounds_as_found(c: &Config, rose: &[checklist::Rose]) -> bool {
    const PLAYS: Duration = Duration::from_secs(3);
    let told = c.popup && c.line_popup && rose.iter().any(|r| r.whole);
    let plays = || {
        let last = TONED.lock().unwrap_or_else(PoisonError::into_inner);
        last.is_some_and(|at| at.elapsed() < PLAYS)
    };
    c.sound && c.found_sound != FoundSound::Off && !rose.is_empty() && !told && !plays()
}

// ------------------------------------------------------------ the settings

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Lang {
    En,
    Pl,
    De,
    Fr,
    It,
    Es,
    Pt,
    Ru,
    Ja,
    Ko,
    ZhHans,
    ZhHant,
    Tr,
    Uk,
    /// Of a file of the user's (`lang_file`), by its number.
    File(u8),
}

impl Lang {
    pub(crate) const ALL: [Lang; 14] = [
        Lang::En,
        Lang::Pl,
        Lang::De,
        Lang::Fr,
        Lang::It,
        Lang::Es,
        Lang::Pt,
        Lang::Ru,
        Lang::Ja,
        Lang::Ko,
        Lang::ZhHans,
        Lang::ZhHant,
        Lang::Tr,
        Lang::Uk,
    ];

    /// Its name in `achievements.ini` and in its names' file.
    pub(crate) fn code(self) -> &'static str {
        match self {
            Lang::En => "en",
            Lang::Pl => "pl",
            Lang::De => "de",
            Lang::Fr => "fr",
            Lang::It => "it",
            Lang::Es => "es",
            Lang::Pt => "pt",
            Lang::Ru => "ru",
            Lang::Ja => "ja",
            Lang::Ko => "ko",
            Lang::ZhHans => "zh-hans",
            Lang::ZhHant => "zh-hant",
            Lang::Tr => "tr",
            Lang::Uk => "uk",
            Lang::File(i) => lang_file::of(i).map_or("en", |l| l.code),
        }
    }
}

/// The game's language, as the game is told it: VODKA's language setting
/// (`LARP_GAME_LANGUAGE`) or else the Windows user's; English for one this
/// has no words for.
pub(crate) fn game_lang() -> Lang {
    host()
        .game_language()
        .map_or_else(windows_lang, |locale| lang_of(&locale))
}

/// The Windows user's language; English for one this has no words for.
#[cfg(windows)]
fn windows_lang() -> Lang {
    use windows_sys::Win32::Globalization::GetUserDefaultLocaleName;
    let mut buf = [0u16; 85];
    // SAFETY: a buffer of its stated length.
    let len = unsafe { GetUserDefaultLocaleName(buf.as_mut_ptr(), buf.len() as i32) };
    lang_of(&String::from_utf16_lossy(&buf[..(len.max(1) as usize - 1)]))
}

/// The user's language, where there is no Windows.
#[cfg(not(windows))]
fn windows_lang() -> Lang {
    lang_of(&unix::locale())
}

/// A language's own name for itself.
fn native_name(lang: Lang) -> &'static str {
    match lang {
        Lang::En => "English",
        Lang::Pl => "Polski",
        Lang::De => "Deutsch",
        Lang::Fr => "Français",
        Lang::It => "Italiano",
        Lang::Es => "Español",
        Lang::Pt => "Português",
        Lang::Ru => "Русский",
        Lang::Ja => "日本語",
        Lang::Ko => "한국어",
        Lang::ZhHans => "简体中文",
        Lang::ZhHant => "繁體中文",
        Lang::Tr => "Türkçe",
        Lang::Uk => "Українська",
        Lang::File(i) => lang_file::of(i).map_or("English", |l| l.name),
    }
}

/// The language for a locale name ("pl-PL"), else English.
fn lang_of(locale: &str) -> Lang {
    lang_named(locale).unwrap_or(Lang::En)
}

/// The language a code ("de", "zh-hant") or a locale name ("pt-BR",
/// "zh-TW", "zh-Hant-HK") names, if this has words for it.
fn lang_named(name: &str) -> Option<Lang> {
    let name = name.trim().to_ascii_lowercase().replace('_', "-");
    let mut parts = name.split('-');
    match parts.next()? {
        "zh" => Some(if parts.any(|p| matches!(p, "hant" | "tw" | "hk" | "mo")) {
            Lang::ZhHant
        } else {
            Lang::ZhHans
        }),
        first => Lang::ALL.into_iter().find(|l| l.code() == first),
    }
}

/// Where the language comes from.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum LangFrom {
    /// The game's, as VODKA tells it (else Windows').
    Game,
    Windows,
    /// The settings name one.
    Chosen,
}

/// Which sounds a notice plays: the built-in chime, or one console's or
/// store's kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SoundStyle {
    Chime,
    Xbox,
    Ps4,
    Ps5,
    Steam,
    SteamDeck,
}

impl SoundStyle {
    pub(crate) const ALL: [SoundStyle; 6] = [
        SoundStyle::Chime,
        SoundStyle::Xbox,
        SoundStyle::Ps4,
        SoundStyle::Ps5,
        SoundStyle::Steam,
        SoundStyle::SteamDeck,
    ];

    /// As the settings' file names it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            SoundStyle::Chime => "chime",
            SoundStyle::Xbox => "xbox",
            SoundStyle::Ps4 => "ps4",
            SoundStyle::Ps5 => "ps5",
            SoundStyle::Steam => "steam",
            SoundStyle::SteamDeck => "steam2",
        }
    }

    /// As the settings show it (the chime's in the page's language).
    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            SoundStyle::Chime => checklist::word(lang, "@sound_chime"),
            SoundStyle::Xbox => "Xbox style",
            SoundStyle::Ps4 => "PS4 style",
            SoundStyle::Ps5 => "PS5 style",
            SoundStyle::Steam => "Steam style",
            SoundStyle::SteamDeck => "Steam style 2",
        }
    }

    fn named(name: &str) -> Option<SoundStyle> {
        let name = name.trim().to_ascii_lowercase();
        SoundStyle::ALL.into_iter().find(|s| s.name() == name)
    }
}

/// The sound as something on the checklist is found or done, told by the
/// game itself (`found_sound`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FoundSound {
    Off,
    Cream,
    Sparkle,
    Bubble,
    Neon,
    Kalimba,
    Coins,
}

impl FoundSound {
    pub(crate) const ALL: [FoundSound; 7] = [
        FoundSound::Off,
        FoundSound::Cream,
        FoundSound::Sparkle,
        FoundSound::Bubble,
        FoundSound::Neon,
        FoundSound::Kalimba,
        FoundSound::Coins,
    ];

    /// As the settings' file names it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            FoundSound::Off => "off",
            FoundSound::Cream => "cream",
            FoundSound::Sparkle => "sparkle",
            FoundSound::Bubble => "bubble",
            FoundSound::Neon => "neon",
            FoundSound::Kalimba => "kalimba",
            FoundSound::Coins => "coins",
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        match self {
            FoundSound::Off => words(lang).off,
            FoundSound::Cream => checklist::word(lang, "@find_cream"),
            FoundSound::Sparkle => checklist::word(lang, "@find_sparkle"),
            FoundSound::Bubble => checklist::word(lang, "@find_bubble"),
            FoundSound::Neon => checklist::word(lang, "@find_neon"),
            FoundSound::Kalimba => checklist::word(lang, "@find_kalimba"),
            FoundSound::Coins => checklist::word(lang, "@find_coins"),
        }
    }

    fn named(name: &str) -> Option<FoundSound> {
        let name = name.trim().to_ascii_lowercase();
        FoundSound::ALL.into_iter().find(|s| s.name() == name)
    }

    /// The next one, or the one before: round.
    fn step(self, forward: bool) -> FoundSound {
        let all = FoundSound::ALL;
        let at = all.iter().position(|&s| s == self).unwrap_or(0);
        all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
    }
}

/// How the places' icons are drawn, on every map (`icon_theme`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum IconTheme {
    Usual,
    Cyberpunk,
    Pixelart,
    Brutalism,
    Sunset,
    Comic,
    Stamp,
    Glass,
    Minimal,
}

impl IconTheme {
    pub(crate) const ALL: [IconTheme; 9] = [
        IconTheme::Usual,
        IconTheme::Cyberpunk,
        IconTheme::Pixelart,
        IconTheme::Brutalism,
        IconTheme::Sunset,
        IconTheme::Comic,
        IconTheme::Stamp,
        IconTheme::Glass,
        IconTheme::Minimal,
    ];

    /// As the settings' file names it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            IconTheme::Usual => "usual",
            IconTheme::Cyberpunk => "cyberpunk",
            IconTheme::Pixelart => "pixelart",
            IconTheme::Brutalism => "brutalism",
            IconTheme::Sunset => "sunset",
            IconTheme::Comic => "comic",
            IconTheme::Stamp => "stamp",
            IconTheme::Glass => "glass",
            IconTheme::Minimal => "minimal",
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        let key = match self {
            IconTheme::Usual => "@icons_usual",
            IconTheme::Cyberpunk => "@icons_cyberpunk",
            IconTheme::Pixelart => "@icons_pixelart",
            IconTheme::Brutalism => "@icons_brutalism",
            IconTheme::Sunset => "@icons_sunset",
            IconTheme::Comic => "@icons_comic",
            IconTheme::Stamp => "@icons_stamp",
            IconTheme::Glass => "@icons_glass",
            IconTheme::Minimal => "@icons_minimal",
        };
        checklist::word(lang, key)
    }

    fn named(name: &str) -> Option<IconTheme> {
        let name = name.trim().to_ascii_lowercase();
        IconTheme::ALL.into_iter().find(|t| t.name() == name)
    }

    /// The next one, or the one before: round.
    fn step(self, forward: bool) -> IconTheme {
        let all = IconTheme::ALL;
        let at = all.iter().position(|&t| t == self).unwrap_or(0);
        all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
    }
}

/// Which of a style's sounds an unlock plays: by its points, as consoles
/// do (under 20, 20 to 39, 40 and more), and the last one's own.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Tone {
    Normal,
    Rare,
    Mythic,
    Platinum,
}

impl Tone {
    pub(crate) fn of(points: Option<u32>, platinum: bool) -> Tone {
        match points.unwrap_or(0) {
            _ if platinum => Tone::Platinum,
            40.. => Tone::Mythic,
            20.. => Tone::Rare,
            _ => Tone::Normal,
        }
    }
}

/// What on the pad shows the page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PadOpen {
    Off,
    /// The pad's own button (Xbox, PS).
    Guide,
    /// Buttons held together (`pad_buttons`' bits).
    Combo(u32),
}

/// A pad's buttons, as `pad_buttons` takes them: XInput's, with the
/// triggers held down as bits 16 and 17.
pub const PAD_UP: u32 = 0x1;
pub const PAD_DOWN: u32 = 0x2;
pub const PAD_LEFT: u32 = 0x4;
pub const PAD_RIGHT: u32 = 0x8;
pub const PAD_GUIDE: u32 = 0x400;
pub const PAD_LT: u32 = 1 << 16;
pub const PAD_RT: u32 = 1 << 17;

/// The pad's buttons by bit: their names in the settings' file (Xbox's,
/// then what else is understood, PlayStation's among them), and the names
/// PlayStation's pads give them.
/// (In the order they are written and shown: "LB+RB+Down".)
const PAD_NAMES: [(u32, &[&str], &str); 16] = [
    (0x100, &["LB", "L1"], "L1"),
    (0x200, &["RB", "R1"], "R1"),
    (PAD_LT, &["LT", "L2"], "L2"),
    (PAD_RT, &["RT", "R2"], "R2"),
    (0x1000, &["A", "Cross"], "Cross"),
    (0x2000, &["B", "Circle"], "Circle"),
    (0x4000, &["X", "Square"], "Square"),
    (0x8000, &["Y", "Triangle"], "Triangle"),
    (PAD_UP, &["Up", "DpadUp"], "Up"),
    (PAD_DOWN, &["Down", "DpadDown"], "Down"),
    (PAD_LEFT, &["Left", "DpadLeft"], "Left"),
    (PAD_RIGHT, &["Right", "DpadRight"], "Right"),
    (0x40, &["LS", "L3"], "L3"),
    (0x80, &["RS", "R3"], "R3"),
    (0x10, &["Start", "Menu", "Options"], "Options"),
    (0x20, &["Back", "View", "Share", "Create"], "Create"),
];

/// Buttons held together, as written: "LB+RB+Down"; two at least.
fn parse_combo(value: &str) -> Option<u32> {
    let mut bits = 0;
    for part in value.split('+') {
        let part = part.trim();
        let (bit, _, _) = PAD_NAMES
            .iter()
            .find(|(_, names, _)| names.iter().any(|n| n.eq_ignore_ascii_case(part)))?;
        bits |= bit;
    }
    (bits.count_ones() >= 2).then_some(bits)
}

/// Buttons held together, as the settings' file has them: "LB+RB+Down".
fn combo_text(bits: u32) -> String {
    PAD_NAMES
        .iter()
        .filter(|(bit, _, _)| bits & bit != 0)
        .map(|(_, names, _)| names[0])
        .collect::<Vec<_>>()
        .join("+")
}

/// The settings (`achievements.ini`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Config {
    /// How many achievements the title has; 0: not known, the count shows
    /// alone.
    pub(crate) total: u32,
    pub(crate) lang: Lang,
    /// Where `lang` comes from.
    pub(crate) lang_from: LangFrom,
    /// Whether an unlock shows a notice, and plays its sound.
    pub(crate) popup: bool,
    pub(crate) sound: bool,
    /// Which sounds.
    pub(crate) sound_style: SoundStyle,
    pub(crate) found_sound: FoundSound,
    /// The sound's volume, in percent (10 to 100).
    pub(crate) volume: u8,
    /// How long a notice stays.
    pub(crate) seconds: u32,
    /// Where notices show (`Host::set_toast_anchor`).
    pub(crate) position: u8,
    /// The notices' and the page's accent.
    pub(crate) accent: paint::Rgb,
    /// How a notice looks.
    pub(crate) theme: NoticeTheme,
    /// The theme file whose colours are used (its notices are `theme`'s).
    pub(crate) custom_theme: Option<String>,
    /// The style of one's own is chosen (`custom_*`); `theme` is then its
    /// layout.
    pub(crate) custom: bool,
    pub(crate) custom_layout: NoticeTheme,
    pub(crate) custom_accent: paint::Rgb,
    /// By `BACKGROUNDS`.
    pub(crate) custom_background: u8,
    /// On the page's ground.
    pub(crate) pattern: pattern::Pattern,
    /// 0 none, 1 see-through, 2 a glow around the notice.
    pub(crate) custom_effect: u8,
    /// The list in the style's colours too.
    pub(crate) custom_list: bool,
    /// The page's size, in percent of its own.
    pub(crate) list_scale: u8,
    /// Where the page shows: 0 in the middle, 1 at the left, 2 at the right.
    pub(crate) list_side: u8,
    /// The page's width and height, in percent of its own (as large as the
    /// screen lets it from [`SIZE_FULL`] on).
    pub(crate) list_w: u16,
    pub(crate) list_h: u16,
    /// How opaque the page is, in percent.
    pub(crate) list_opacity: u8,
    /// The page's key (a virtual key); None: no key.
    pub(crate) key: Option<u8>,
    /// Held with it: `MOD_CTRL`, `MOD_SHIFT`, `MOD_ALT`.
    pub(crate) key_mods: u8,
    /// What on the pad shows the page.
    pub(crate) pad_open: PadOpen,
    /// What the buttons and the keys do on the page and on the map.
    pub(crate) binds: binds::Binds,
    /// On the page, the key that shows the hidden achievements.
    pub(crate) reveal_key: Option<u8>,
    /// Where the checklist takes its counts from.
    pub(crate) checklist: checklist::Source,
    /// Whether the checklist keeps a mission's name back until the one
    /// before is ticked.
    pub(crate) veil: bool,
    /// Whether the album keeps back what the missing things are called.
    pub(crate) album_hides: bool,
    /// A place guided to is set on the game's own map too.
    pub(crate) mark: bool,
    /// The screen the page shows on, by its number (`Screen`), where the game
    /// is on another; 0: over the game.
    pub(crate) second: u8,
    /// Which map the places are on.
    pub(crate) maps: map::MapOn,
    /// The places on the game's minimap (`minimap_places`); None: as on its
    /// map ([`Config::on_minimap`]).
    pub(crate) minimap: Option<bool>,
    /// The places at the game's compass (`compass_places`); None: as on its
    /// map, too ([`Config::on_compass`]).
    pub(crate) compass: Option<bool>,
    /// How many icons are on it at the most (`ALL_ICONS`: all that fit).
    pub(crate) minimap_most: u8,
    /// How the places' icons are drawn, how large they are on every map, and
    /// how much of them shows, in percent.
    pub(crate) icon_theme: IconTheme,
    pub(crate) icon_size: u8,
    pub(crate) icon_opacity: u8,
    /// How large the circles are in which hidden things are to be looked
    /// for, in metres (`map::circles`); 0: each shows where it is.
    pub(crate) search_circle: u8,
    /// How many things a tour goes through.
    pub(crate) tour_length: u8,
    /// The mod's own map by day or by night (`map_colors`).
    pub(crate) map_colors: map_page::MapColors,
    /// The kinds nearest to their end in a corner of both maps
    /// (`progress_panel`).
    pub(crate) progress_panel: bool,
    /// Where the player went, on the mod's own map.
    pub(crate) trail: bool,
    /// The shops they stopped at are marked (`shop_visits`).
    pub(crate) shop_visits: bool,
    /// How much room the player's own photos may have, in MB (`photos`);
    /// 0: none are taken.
    pub(crate) own_photos: u16,
    /// The player was told once that there are such photos (`photos_told`).
    pub(crate) photos_told: bool,
    /// "Better GPS" (`gps_…`).
    pub(crate) gps: Gps,
    /// Both maps show the kinds chosen on either (`same_filter`).
    pub(crate) same_filter: bool,
    /// The game draws them itself, where it can (`places_drawn_by`).
    pub(crate) by_the_game: bool,
    /// The mod's achievements show: their tabs and notices. (Off, their
    /// progress is kept all the same.)
    pub(crate) achievements: bool,
    /// The achievements are ticked by hand on the page.
    pub(crate) edit: bool,
    /// The player can be taken to a place on the map at once (`teleport`).
    pub(crate) teleport: bool,
    /// The play recorder (`rejestrator`); None: on in a test version.
    pub(crate) recorder: Option<bool>,
    /// Whether the welcome window shows at the next start.
    pub(crate) tutorial: bool,
    /// The newest version whose "what's new" was shown (zeros: none).
    pub(crate) news_seen: [u16; 3],
    /// A notice when a line of the checklist goes up (`popup_lines`).
    pub(crate) line_popup: bool,
    /// How large it is, in percent (`popup_lines_size`).
    pub(crate) line_size: u8,
    /// What the last session did, as the game starts (`session_summary`).
    pub(crate) summary: bool,
    /// The small "nearby" mark in a corner, and how far it looks (metres);
    /// what kinds of places it shows, the map's tab's layers switched on.
    pub(crate) nearby: bool,
    pub(crate) nearby_range: u32,
    /// The checklist in a few groups (`checklist_view = simple`), or every
    /// line.
    pub(crate) simple: bool,
    /// The lines nearest to their end show over the checklist, unfolded
    /// (`checklist_closest`).
    pub(crate) aims: bool,
    /// The places nearby show over them, unfolded (`checklist_nearby`).
    pub(crate) near: bool,
    /// A line's places with the nearest first (`places_order = distance`),
    /// or by name.
    pub(crate) near_first: bool,
    /// Where the player put the notices, the "nearby" mark, the last
    /// session's summary, the arrow and the list (`Element`): their top left
    /// corner in thousandths of the game's width and height; None: where
    /// the settings above put them.
    pub(crate) notice_at: Option<(u16, u16)>,
    pub(crate) nearby_at: Option<(u16, u16)>,
    pub(crate) filter_at: Option<(u16, u16)>,
    pub(crate) panel_at: Option<(u16, u16)>,
    pub(crate) summary_at: Option<(u16, u16)>,
    pub(crate) guide_at: Option<(u16, u16)>,
    pub(crate) list_at: Option<(u16, u16)>,
    /// Where its window is on the screen chosen for it (`second`).
    pub(crate) second_at: Option<(u16, u16)>,
    /// That window takes the whole of that screen.
    pub(crate) second_full: bool,
}

/// The page's size from which it is as large as the screen lets it.
const SIZE_FULL: u16 = 400;
/// The page's sizes the gear steps through (both ways at once).
const SIZES: [u16; 8] = [80, 90, 100, 110, 120, 140, 160, SIZE_FULL];

/// How far the "nearby" mark may look, in metres.
const NEARBY_RANGES: [u32; 6] = [100, 200, 300, 500, 800, 1000];
/// As stepped through: how many icons on the minimap, how large and how
/// opaque they are, how long a tour is.
const MINIMAP_MOSTS: [u8; 4] = [5, 10, 20, ALL_ICONS];
/// And how large the notice of the checklist's lines is.
const LINE_SIZES: [u8; 10] = [60, 70, 80, 90, 100, 110, 120, 130, 140, 150];
const ICON_SIZES: [u8; 9] = [70, 80, 90, 100, 110, 120, 130, 140, 150];
const ICON_OPACITIES: [u8; 11] = [0, 10, 20, 30, 40, 50, 60, 70, 80, 90, 100];
const TOUR_LENGTHS: [u8; 4] = [5, 10, 15, 20];
/// Off, then each five metres.
const SEARCH_CIRCLES: [u8; 27] = {
    let mut all = [0; 27];
    let mut i = 1;
    while i < all.len() {
        all[i] = 20 + 5 * i as u8;
        i += 1;
    }
    all
};
/// All icons that fit on the minimap (`minimap_most = all`).
pub(crate) const ALL_ICONS: u8 = u8::MAX;

impl Config {
    /// Whether our places show on the game's own map.
    fn on_games_map(&self) -> bool {
        self.maps != map::MapOn::Page
    }

    /// Whether they show on its minimap: where they do on its map, unless
    /// set otherwise.
    fn on_minimap(&self) -> bool {
        self.minimap.unwrap_or(self.on_games_map())
    }

    /// Whether they show at its compass, the same way.
    pub(crate) fn on_compass(&self) -> bool {
        self.compass.unwrap_or(self.on_games_map())
    }

    /// How large the places' icons are, 1 as usual.
    pub(crate) fn icons(&self) -> f32 {
        f32::from(self.icon_size) / 100.0
    }

    /// What a setting of the icons, the tour or the find's sound is now, as
    /// the gear and the tutorial show it.
    fn own_word(&self, row: Row) -> String {
        match row {
            Row::MinimapMost if self.minimap_most == ALL_ICONS => {
                checklist::word(self.lang, "@most_all").to_owned()
            }
            Row::MinimapMost => self.minimap_most.to_string(),
            Row::IconTheme => self.icon_theme.label(self.lang).to_owned(),
            Row::IconSize => format!("{}%", self.icon_size),
            Row::LineSize => format!("{}%", self.line_size),
            Row::IconOpacity => format!("{}%", self.icon_opacity),
            Row::SearchCircle if self.search_circle == 0 => words(self.lang).off.to_owned(),
            Row::SearchCircle => format!("{} m", self.search_circle),
            Row::TourLength => self.tour_length.to_string(),
            Row::MapColors => self.map_colors.label(self.lang).to_owned(),
            Row::OwnPhotos => match self.own_photos {
                0 => words(self.lang).off.to_owned(),
                n if n % 1000 == 0 => format!("{} GB", n / 1000),
                n => format!("{n} MB"),
            },
            _ => self.found_sound.label(self.lang).to_owned(),
        }
    }

    /// Its switch the other way; back to what it is by itself: it goes with
    /// the map again.
    fn minimap_switched(&self) -> Option<bool> {
        let next = !self.on_minimap();
        (next != self.on_games_map()).then_some(next)
    }

    /// The compass's, the same way.
    fn compass_switched(&self) -> Option<bool> {
        let next = !self.on_compass();
        (next != self.on_games_map()).then_some(next)
    }
}

impl Default for Config {
    fn default() -> Self {
        Config {
            total: 0,
            lang: game_lang(),
            lang_from: LangFrom::Game,
            popup: true,
            sound: true,
            sound_style: SoundStyle::Chime,
            found_sound: FoundSound::Cream,
            volume: 100,
            seconds: 6,
            position: host().default_position(),
            accent: DEFAULT_ACCENT,
            theme: NoticeTheme::Own,
            custom_theme: None,
            custom: false,
            custom_layout: NoticeTheme::Own,
            custom_accent: VIOLET,
            custom_background: 0,
            pattern: pattern::Pattern::NONE,
            custom_effect: 0,
            custom_list: true,
            list_scale: 100,
            list_side: 0,
            list_w: 100,
            list_h: 100,
            list_opacity: 100,
            key: Some(host().default_key()),
            key_mods: 0,
            pad_open: PadOpen::Guide,
            binds: binds::OWN,
            reveal_key: None,
            checklist: checklist::Source::Auto,
            veil: true,
            album_hides: false,
            mark: true,
            second: 0,
            maps: map::MapOn::Both,
            minimap: None,
            compass: None,
            minimap_most: 10,
            icon_theme: IconTheme::Usual,
            icon_size: 100,
            icon_opacity: 100,
            search_circle: 0,
            tour_length: 10,
            map_colors: map_page::MapColors::Day,
            progress_panel: false,
            trail: false,
            shop_visits: false,
            own_photos: 0,
            photos_told: false,
            gps: Gps::OFF,
            same_filter: true,
            by_the_game: true,
            edit: false,
            achievements: true,
            teleport: false,
            recorder: None,
            tutorial: true,
            news_seen: [0; 3],
            line_popup: true,
            line_size: 100,
            summary: true,
            nearby: true,
            nearby_range: 300,
            simple: true,
            aims: true,
            near: true,
            near_first: false,
            notice_at: None,
            nearby_at: None,
            filter_at: None,
            panel_at: None,
            summary_at: None,
            guide_at: None,
            list_at: None,
            second_at: None,
            second_full: false,
        }
    }
}

/// The lines of the settings' text that name the user's own files.
const CONFIG_FILES: &str = "\
; Progress is in achievements.txt; your own names for them go in achievements-names.txt.
";
const CONFIG_SOUND: &str = "\
; A notice when one unlocks, with a sound
; (achievement.wav beside this file if there is one, else a short chime).
";

const CONFIG_TEXT: &str = "\
; VODKA achievements: kept on this PC only. Nothing is sent anywhere and no account is used.
; Progress is in achievements.txt; your own names for them go in achievements-names.txt.

; How many achievements the game has, for the \"12/55 (22%)\" count (0: as many as
; VODKA's built-in list for the game has, if it has one; else the count alone).
total = 0
; The notices' and the page's language: auto (the game's, as VODKA sets it),
; windows, or one of en, pl, de, fr, it, es, pt, ru, ja, ko, zh-hans, zh-hant
; tr and uk, or one from a file of yours: file:<its name>.
language = auto
; A notice when one unlocks, with a sound
; (achievement.wav beside this file if there is one, else a short chime).
popup = on
sound = on
; Which sounds: chime (the built-in one), xbox, ps4, ps5, steam or steam2.
; Xbox's go by the points (under 20, 20 to 39, 40 and more); PS5 has its
; own for the last one.
sound_style = chime
; The sound as something on the checklist is found or done (not as you tick it yourself, nor
; as a save is loaded): cream, sparkle, bubble, neon, kalimba, coins or off.
found_sound = cream
; The sound's volume in percent, 10 to 100.
volume = 100
; Seconds a notice stays.
popup_seconds = 6
; Where notices show: top-right, bottom-right, top-left, bottom-left, top
; or bottom.
popup_position = top-right
; The notices' and the page's accent colour.
accent = #9B6BFE
; How a notice looks: own, xbox (a round badge in a pill), playstation (a cup by
; the points' grade), minimal (two lines by a bar) or glass (a progress ring).
popup_theme = own
; The custom style (popup_theme = custom), as the gear's editor sets it: the
; notices' layout (own, xbox, playstation, minimal or glass), the accent, the
; background (graphite, black, navy, plum, forest or wine), the effect (none,
; see-through or glow) and whether the list takes its colours.
custom_layout = own
custom_accent = #9B6BFF
custom_background = graphite
custom_effect = none
custom_list = on
; The pattern on the list's ground, under its cards: none, pink-coast, dusk-leaves, bay-sunset,
; retro-neon, palm-avenue, green-blocks, steel-bridge, grey-towers, sunny-hills, contours,
; golden-fans, calm-waves, christmas (with snow that falls), new-year, valentines, easter
; or halloween.
pattern = none
; The list: its size in percent (70 to 130), where it shows (middle, left or
; right) and how opaque it is (50 to 100 percent).
list_scale = 100
list_side = middle
; The page's width and height in percent of its own (50 to 400; 400: as large as
; the screen lets it). Dragging its lower right corner with the mouse sets them.
list_width = 100
list_height = 100
list_opacity = 100
; The key that shows the page (F1-F12, a letter or digit, ...; off: none).
key = F4
; What on the pad shows the page too: on (its own button, Xbox or PS), off, or
; 2-3 buttons held together, such as LB+RB+Down (or L1+R1+Down). Windows opens the
; Game Bar on the Xbox button unless that is turned off in the Game Bar's settings.
; The page's gear changes this, the key, the notices' place and their sound.
pad_button = on
; On the page, a key that shows or hides the hidden achievements (off: none;
; a letter or digit types into the search instead).
reveal_key = off
; Where the 100% checklist takes its counts from: auto (the running game, each
; time the list is opened), button (only when asked) or manual (only your ticks).
checklist = auto
; Whether the checklist hides a mission's name until the one before is ticked (no
; spoilers): on or off.
hide_missions = on
; Whether a place you are guided to is set as the destination on the game's own
; map (done behind the list, for which the game is paused), in place of the arrow
; over the game: on or off.
game_map = on
; The monitor the page shows on: its number (1, 2, ...), or off (over the game). On another
; than the game's it is a window of its own that is always there while you play: the page's
; key (or a click on it) gives it the keys and the pad, and pressed again the game has them
; back. Its own cross shuts it, until the page's key is pressed.
second_monitor = off
; Where that window is, as you left it: two numbers (0 to 1000), or auto (in the middle).
second_place = auto
; Whether that window takes the whole of its screen (F11 while the page has the keys, or the
; button at its foot): on or off.
second_full = off
; Where the map's places show: on the mod's own map (mod), on the game's map while you have
; it open (game; those the game marks itself are left to it), or on both.
places_on = both
; The nearest of those places on the game's minimap too, while it shows (the kinds switched
; on in the map's filter, without the ones done): on, off, or auto (on where places_on is
; game or both).
minimap_places = auto
; How many of them at the most, the nearest first: a number (1 to 50), or all (all that fit
; without covering one another).
minimap_most = 10
; The nearest of those places over the game's compass, while it shows (the compass itself is
; switched on in the game's settings): on, off, or auto (as minimap_places).
compass_places = auto
; How the places' icons are drawn on every map, and the look of the mod's own windows with
; them: usual (the windows as list_look has them), cyberpunk, pixelart, brutalism, sunset,
; comic, stamp, glass or minimal.
icon_theme = usual
; How large the places' icons are on every map (70 to 150), and how much of them shows (0,
; not at all, to 100), in percent.
icon_size = 100
icon_opacity = 100
; Collectibles and secrets not found yet as circles to look for them in, not as exact
; places: how large, in metres (25 to 150), or off.
search_circle = off
; How many of the nearest things a tour goes through (5 to 20).
tour_length = 10
; The mod's own map by day, by night (dark), or by the computer's clock (night from 20 to
; 7): day, night or auto.
map_colors = day
; A small window with the kinds of the map's filter nearest to their end, in a corner of
; both maps: on or off.
progress_panel = off
; Where you went, as a line on the mod's own map, until you clear it (in the gear): on or
; off.
trail = off
; The shops you stop at for a few seconds get a dot and the date on their card: on or off.
shop_visits = off
; A photo of the game as you pick something up or finish it, shown on that place's card:
; how much room they may have on your disk, in MB (100 to 50000), or off. They are kept in
; the photos folder beside this file and are never sent anywhere (Windows 11 only).
own_photos = off
; Whether you were told of those photos already: a single notice, after the first thing
; you find. It turns itself on.
photos_told = off
; One filter for both maps: what you switch on or off on the mod's map shows on the game's
; too, and the other way (on), or each map has a filter of its own (off).
same_filter = on
; Whether the album keeps back the names of what you have not found yet: on or off.
album_hide_names = off
; Who draws them on the game's map as it is open: the game itself, as icons like its own
; (game: the map's cross goes to them; where it cannot, the mod does), or the mod (mod).
places_drawn_by = game
; The mod's own achievements, with their tabs, notices and sounds: on or off. Their
; progress is kept while they are off.
achievements = on
; Whether you can tick the achievements yourself on their list (only in the mod: nothing
; is sent anywhere): on or off.
edit_achievements = off
; Whether the list of what can be done with a place on the mod's map has \"Teleport here\"
; (and to the destination you set): on or off.
teleport = off
; A notice when a line of the checklist goes up, with today's count beside the
; best day's, and how large it is (60 to 150 percent); and as the game starts,
; what the last session did: on or off.
popup_lines = on
popup_lines_size = 100
session_summary = on
; The small \"nearby\" mark at a side: on or off, and how far it looks (100 to 1000
; metres). It shows the kinds of places switched on in the map's tab.
nearby = on
nearby_range = 300
; The checklist's view: simple (a few groups to choose from) or full (every line).
checklist_view = simple
; The checklist's \"closest to done\" unfolded over its lines: on or off.
checklist_closest = on
; The checklist's \"nearby\" (what the nearby mark shows) unfolded over it: on or off.
checklist_nearby = on
; The places of a checklist line: by name, or by distance (the nearest first).
places_order = name
; Whether the welcome window (the tutorial) shows at the next start; it turns itself
; off once closed, and the last row of the page's gear shows it again: on or off.
tutorial = on
; The newest version whose \"what's new\" you have seen (shown once after an update that has
; something to tell; not to new players, who have the tutorial): a version, or none.
news_seen = none
; Places of your own (the gear's \"Arrange on screen\" sets them by dragging): auto, or
; \"x, y\", the top left corner in thousandths of the game's width and height (0 to 1000).
; The notices (auto: popup_position):
notice_place = auto
; The \"nearby\" mark (auto: at the right, a third down):
nearby_place = auto
; The filter on the game's own map (auto: at the bottom, on the left):
filter_place = auto
; The progress panel on the game's own map (auto: at the top, on the left):
panel_place = auto
; The last session's summary (auto: in the middle of the screen):
summary_place = auto
; The arrow to a place chosen on the map (auto: at the top, in the middle):
guide_place = auto
; The list (auto: list_side, half way down):
list_place = auto
";

/// The settings' file as first written, for the program around them (its
/// name, its key).
fn config_text() -> String {
    let host = host();
    let text = if host.one_file().is_some() {
        // (Nothing of the user's beside it to speak of.)
        CONFIG_TEXT
            .replace(CONFIG_FILES, "")
            .replace(CONFIG_SOUND, "; A notice when one unlocks, with a sound.\n")
    } else {
        CONFIG_TEXT.to_owned()
    };
    text.replace(
        "; VODKA achievements:",
        &format!("; {} achievements:", host.name()),
    )
    .replace(
        "key = F4",
        &format!("key = {}", host.key_name(host.default_key())),
    )
    .replace(
        "popup_position = top-right",
        &format!(
            "popup_position = {}",
            POSITION_NAMES[usize::from(host.default_position().min(5))]
        ),
    ) + gps::IN_THE_FILE
}

/// A percentage from `low` to `high` ("80" or "80%").
fn percent(value: &str, low: u8, high: u8) -> Option<u8> {
    value
        .trim_end_matches('%')
        .trim()
        .parse::<u8>()
        .ok()
        .filter(|v| (low..=high).contains(v))
}

fn switch(value: &str) -> Option<bool> {
    match value.to_ascii_lowercase().as_str() {
        "on" | "1" | "true" | "yes" => Some(true),
        "off" | "0" | "false" | "no" => Some(false),
        _ => None,
    }
}

/// The modifiers a page's key can be held with.
pub const MOD_CTRL: u8 = 1;
pub const MOD_SHIFT: u8 = 2;
pub const MOD_ALT: u8 = 4;
const MOD_NAMES: [(u8, &str); 3] = [(MOD_CTRL, "Ctrl"), (MOD_SHIFT, "Shift"), (MOD_ALT, "Alt")];

/// A key setting: a key's name, with the modifiers held with it
/// ("Ctrl+Shift+A"), or `off`.
fn key_setting(value: &str) -> Option<(Option<u8>, u8)> {
    if value.eq_ignore_ascii_case("off") || value.eq_ignore_ascii_case("none") {
        return Some((None, 0));
    }
    let mut parts: Vec<&str> = value.split('+').map(str::trim).collect();
    let key = parts.pop()?;
    let mut mods = 0;
    for part in parts {
        mods |= match part.to_ascii_lowercase().as_str() {
            "ctrl" | "control" => MOD_CTRL,
            "shift" => MOD_SHIFT,
            "alt" => MOD_ALT,
            _ => return None,
        };
    }
    host().key(key).map(|k| (Some(k), mods))
}

/// A key with its modifiers, as written: "Ctrl+Shift+A".
fn key_text(key: u8, mods: u8) -> String {
    MOD_NAMES
        .iter()
        .filter(|(bit, _)| mods & bit != 0)
        .map(|(_, name)| (*name).to_owned())
        .chain([host().key_name(key)])
        .collect::<Vec<_>>()
        .join("+")
}

/// A number of the settings, a percent sign after it or not, set where it is
/// within `range`; whether it was.
fn number<T: Copy + PartialOrd + std::str::FromStr>(
    value: &str,
    range: std::ops::RangeInclusive<T>,
    to: &mut T,
) -> bool {
    let n = value.trim_end_matches('%').trim().parse().ok();
    let n = n.filter(|n| range.contains(n));
    *to = n.unwrap_or(*to);
    n.is_some()
}

/// The settings in `text`, defaults for what is missing; and the lines not
/// understood.
pub(crate) fn parse_config(text: &str) -> (Config, Vec<String>) {
    let mut c = Config::default();
    let mut binds = binds::Read::default();
    let mut bad = Vec::new();
    for line in text.trim_start_matches('\u{FEFF}').lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with([';', '#', '[']) {
            continue;
        }
        let Some((key, value)) = t.split_once('=') else {
            bad.push(t.to_owned());
            continue;
        };
        let key = key.trim().to_ascii_lowercase();
        // `#` starts a colour here, so only `;` starts a comment.
        let value = value.split(';').next().unwrap_or("").trim();
        let ok = match key.as_str() {
            "total" => value.parse().map(|v| c.total = v).is_ok(),
            "language" | "lang" => match value.to_ascii_lowercase().as_str() {
                "auto" | "game" => Some((game_lang(), LangFrom::Game)),
                "windows" => Some((windows_lang(), LangFrom::Windows)),
                named => (lang_file::named(value).or_else(|| lang_named(named)))
                    .map(|l| (l, LangFrom::Chosen)),
            }
            .map(|(l, from)| {
                c.lang = l;
                c.lang_from = from;
            })
            .is_some(),
            "popup" => switch(value).map(|v| c.popup = v).is_some(),
            "sound" => switch(value).map(|v| c.sound = v).is_some(),
            "sound_style" => SoundStyle::named(value)
                .map(|v| c.sound_style = v)
                .is_some(),
            "found_sound" => FoundSound::named(value)
                .map(|v| c.found_sound = v)
                .is_some(),
            "volume" => value
                .trim_end_matches('%')
                .trim()
                .parse::<u8>()
                .ok()
                .filter(|v| (1..=100).contains(v))
                .map(|v| c.volume = v)
                .is_some(),
            "popup_seconds" => value
                .parse::<u32>()
                .ok()
                .filter(|v| (1..=60).contains(v))
                .map(|v| c.seconds = v)
                .is_some(),
            "popup_position" => match value.to_ascii_lowercase().as_str() {
                "top-right" => Some(0),
                "top" | "top-center" | "center" => Some(1),
                "bottom" => Some(2),
                "bottom-right" => Some(3),
                "top-left" => Some(4),
                "bottom-left" => Some(5),
                _ => None,
            }
            .map(|p| c.position = p)
            .is_some(),
            "accent" => hex_colour(value)
                .map(|v| c.accent = if v == GREEN { DEFAULT_ACCENT } else { v })
                .is_some(),
            "popup_theme" | "theme" if value.eq_ignore_ascii_case("custom") => {
                c.custom = true;
                c.custom_theme = None;
                true
            }
            "custom_layout" => NoticeTheme::parse(value)
                .map(|t| c.custom_layout = t)
                .is_some(),
            "custom_accent" => hex_colour(value).map(|v| c.custom_accent = v).is_some(),
            "custom_background" => BACKGROUNDS
                .iter()
                .position(|(name, _)| name.eq_ignore_ascii_case(value))
                .map(|i| c.custom_background = i as u8)
                .is_some(),
            "pattern" => pattern::Pattern::parse(value)
                .map(|p| c.pattern = p)
                .is_some(),
            "custom_effect" => EFFECT_NAMES
                .iter()
                .position(|name| name.eq_ignore_ascii_case(value))
                .map(|i| c.custom_effect = i as u8)
                .is_some(),
            "custom_list" => switch(value).map(|v| c.custom_list = v).is_some(),
            "popup_theme" | "theme" => match NoticeTheme::parse(value) {
                Some(t) => {
                    c.theme = t;
                    c.custom = false;
                    c.custom_theme = None;
                    true
                }
                None => theme_file(value)
                    .map(|(base, _)| {
                        c.theme = base;
                        c.custom = false;
                        c.custom_theme = Some(value.to_owned());
                    })
                    .is_some(),
            },
            "list_scale" => percent(value, 70, 130).map(|v| c.list_scale = v).is_some(),
            "list_width" | "list_height" => value
                .trim_end_matches('%')
                .trim()
                .parse::<u16>()
                .ok()
                .filter(|v| (50..=SIZE_FULL).contains(v))
                .map(|v| {
                    if key.eq_ignore_ascii_case("list_width") {
                        c.list_w = v;
                    } else {
                        c.list_h = v;
                    }
                })
                .is_some(),
            "list_opacity" => percent(value, 50, 100)
                .map(|v| c.list_opacity = v)
                .is_some(),
            "checklist" => checklist::Source::parse(value)
                .map(|v| c.checklist = v)
                .is_some(),
            "hide_missions" => switch(value).map(|v| c.veil = v).is_some(),
            "album_hide_names" => switch(value).map(|v| c.album_hides = v).is_some(),
            // (Of before: the game always stands still behind the list now.)
            "pause_game" => true,
            "game_map" => switch(value).map(|v| c.mark = v).is_some(),
            "second_monitor" => (switch(value) == Some(false))
                .then_some(0)
                .or_else(|| value.parse::<u8>().ok())
                .map(|v| c.second = v)
                .is_some(),
            "places_on" => map::MapOn::parse(value).map(|v| c.maps = v).is_some(),
            "minimap_places" => {
                let v = switch(value);
                c.minimap = v;
                v.is_some() || value.eq_ignore_ascii_case("auto")
            }
            "compass_places" => {
                let v = switch(value);
                c.compass = v;
                v.is_some() || value.eq_ignore_ascii_case("auto")
            }
            "minimap_most" if value.eq_ignore_ascii_case("all") => {
                c.minimap_most = ALL_ICONS;
                true
            }
            "minimap_most" => number(value, 1..=50, &mut c.minimap_most),
            "icon_theme" => IconTheme::named(value).map(|v| c.icon_theme = v).is_some(),
            "icon_size" => number(value, 70..=150, &mut c.icon_size),
            "icon_opacity" => number(value, 0..=100, &mut c.icon_opacity),
            "search_circle" if switch(value) == Some(false) => {
                c.search_circle = 0;
                true
            }
            "search_circle" => number(value, map::circles::SIZES, &mut c.search_circle),
            "tour_length" => number(value, 5..=20, &mut c.tour_length),
            "map_colors" => map_page::MapColors::named(value)
                .map(|v| c.map_colors = v)
                .is_some(),
            "progress_panel" => switch(value).map(|v| c.progress_panel = v).is_some(),
            "trail" => switch(value).map(|v| c.trail = v).is_some(),
            "shop_visits" => switch(value).map(|v| c.shop_visits = v).is_some(),
            "own_photos" if switch(value) == Some(false) => {
                c.own_photos = 0;
                true
            }
            "own_photos" => number(value, 100..=50_000, &mut c.own_photos),
            "photos_told" => switch(value).map(|v| c.photos_told = v).is_some(),
            "same_filter" => switch(value).map(|v| c.same_filter = v).is_some(),
            "places_drawn_by" => {
                let game = value.eq_ignore_ascii_case("game");
                let ours = value.eq_ignore_ascii_case("mod");
                if game || ours {
                    c.by_the_game = game;
                }
                game || ours
            }
            "achievements" => switch(value).map(|v| c.achievements = v).is_some(),
            "edit_achievements" => switch(value).map(|v| c.edit = v).is_some(),
            "teleport" => switch(value).map(|v| c.teleport = v).is_some(),
            "tutorial" => switch(value).map(|v| c.tutorial = v).is_some(),
            "news_seen" => (welcome::news::parse(value))
                .map(|v| c.news_seen = v)
                .is_some(),
            "popup_lines" => switch(value).map(|v| c.line_popup = v).is_some(),
            "popup_lines_size" => number(value, 60..=150, &mut c.line_size),
            "session_summary" => switch(value).map(|v| c.summary = v).is_some(),
            "nearby" => switch(value).map(|v| c.nearby = v).is_some(),
            "nearby_range" => value
                .trim_end_matches('m')
                .trim()
                .parse::<u32>()
                .ok()
                .filter(|v| (50..=2000).contains(v))
                .map(|v| c.nearby_range = v)
                .is_some(),
            // (Of before: the map's tab chooses the kinds now.)
            "nearby_hidden" => true,
            "checklist_view" => match value.to_ascii_lowercase().as_str() {
                "simple" => Some(true),
                "full" => Some(false),
                _ => None,
            }
            .map(|v| c.simple = v)
            .is_some(),
            "checklist_closest" => switch(value).map(|v| c.aims = v).is_some(),
            "checklist_nearby" => switch(value).map(|v| c.near = v).is_some(),
            "places_order" => match value.to_ascii_lowercase().as_str() {
                "distance" => Some(true),
                "name" => Some(false),
                _ => None,
            }
            .map(|v| c.near_first = v)
            .is_some(),
            "filter_place" | "notice_place" | "nearby_place" | "summary_place" | "guide_place"
            | "list_place" | "panel_place" => {
                let element = Element::ALL.into_iter().find(|e| e.key() == key);
                match (place_setting(value), element) {
                    (Some(at), Some(e)) => {
                        e.set(&mut c, at);
                        true
                    }
                    _ => false,
                }
            }
            "second_place" => place_setting(value).map(|v| c.second_at = v).is_some(),
            "second_full" => switch(value).map(|v| c.second_full = v).is_some(),
            "rejestrator" => switch(value).map(|v| c.recorder = Some(v)).is_some(),
            "list_side" => match value.to_ascii_lowercase().as_str() {
                "middle" | "center" | "centre" => Some(0),
                "left" => Some(1),
                "right" => Some(2),
                _ => None,
            }
            .map(|v| c.list_side = v)
            .is_some(),
            "key" => key_setting(value)
                .map(|(k, mods)| {
                    c.key = k;
                    c.key_mods = mods;
                })
                .is_some(),
            "pad_button" => match switch(value) {
                Some(true) => Some(PadOpen::Guide),
                Some(false) => Some(PadOpen::Off),
                None => parse_combo(value).map(PadOpen::Combo),
            }
            .map(|v| c.pad_open = v)
            .is_some(),
            "reveal_key" => key_setting(value)
                .filter(|(_, mods)| *mods == 0)
                .map(|(k, _)| c.reveal_key = k)
                .is_some(),
            name => gps::read(&mut c.gps, name, value)
                .or_else(|| binds.line(name, value))
                .unwrap_or(false),
        };
        if !ok {
            bad.push(t.to_owned());
        }
    }
    if c.custom {
        c.theme = c.custom_layout;
    }
    c.binds = binds.done();
    if let Some(vk) = c.key {
        c.binds.without(vk, c.key_mods);
    }
    (c, bad)
}

const NAMES_TEXT: &str = "\
# Your own names for the achievements, shown in place of their numbers.
# One per line: <number>=<name> | <description> | <points> | /<goal> | secret
# Only the name is needed. \"secret\" keeps one folded among the hidden
# achievements on the page until it unlocks; \"/100\" shows its progress as a
# count (59/100) worked out from the percentage the game reports. For example:
# 12=My first one | Do the first thing. | 10
# 13=Collector | Find 100 things. | 20 | /100
# achievements-names-en.txt or achievements-names-pl.txt, if there, is read in
# its place for that language. Pictures: achievements-icons\\<number>.png.
# For some games VODKA has the names built in (no pictures); a number named
# here replaces its built-in name. This file is yours and is only read.
";

/// The settings as they are now: as read (`read_config`), or as the
/// page's gear changed them since.
static CHANGED: std::sync::atomic::AtomicPtr<Config> =
    std::sync::atomic::AtomicPtr::new(std::ptr::null_mut());

pub(crate) fn config() -> &'static Config {
    let changed = CHANGED.load(Ordering::Acquire);
    if changed.is_null() {
        return read_config();
    }
    // SAFETY: set only from a leaked box (`change_config`), never freed.
    unsafe { &*changed }
}

/// One change of the settings at a time: what is kept is read, changed and
/// kept again, and so is the file, with no other change in between.
static CHANGING: Mutex<()> = Mutex::new(());

/// The settings with `change` made, kept and written to the settings'
/// file (`name = value`). A few changes a session: each new one is kept
/// for good, as the read one is, so a reference to one stays good.
fn change_config(change: impl FnOnce(&mut Config), name: &str, value: &str) {
    change_settings(change, &[(name, value)]);
}

/// The same for several settings at once (`set`: each `name = value`):
/// kept as one, and the file read and written once. What changes nothing
/// keeps nothing new and writes nothing.
fn change_settings(change: impl FnOnce(&mut Config), set: &[(&str, &str)]) {
    let _one = CHANGING.lock().unwrap_or_else(PoisonError::into_inner);
    let now = config();
    let mut c = now.clone();
    change(&mut c);
    if c != *now {
        host().set_toast_anchor(c.position);
        CHANGED.store(Box::into_raw(Box::new(c)), Ordering::Release);
    }
    let text = match store::read(CONFIG_FILE) {
        Ok(bytes) => decode(&bytes),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => config_text(),
        // (Not read: written over, it would lose what the player set.)
        Err(e) => {
            tracing::warn!("achievements: settings not read ({e}), so not written");
            return;
        }
    };
    if let Some(new) = with_settings(&text, set)
        && let Err(e) = store::write(CONFIG_FILE, &new)
    {
        tracing::warn!("achievements: settings not written: {e}");
    }
}

/// `text` with each of `set` (`name`, `value`): None when it has them all
/// so already.
fn with_settings(text: &str, set: &[(&str, &str)]) -> Option<String> {
    let has = |name: &str, value: &str| {
        let mut named = text.lines().filter_map(|l| {
            let l = l.trim();
            let (k, v) = l.split_once('=')?;
            (!l.starts_with([';', '#']) && same_setting(k.trim(), name)).then(|| v.trim())
        });
        named.next() == Some(value) && named.next().is_none()
    };
    if set.iter().all(|(name, value)| has(name, value)) {
        return None;
    }
    let new = set.iter().fold(text.to_owned(), |text, (name, value)| {
        with_setting(&text, name, value)
    });
    Some(new)
}

/// The settings as first written, with the values `old` has.
fn settings_of(old: &str) -> String {
    let set = old.lines().filter_map(|l| {
        let l = l.trim();
        let (name, value) = l.split_once('=')?;
        (!l.starts_with([';', '#'])).then_some((name.trim(), value.trim()))
    });
    set.fold(config_text(), |text, (name, value)| {
        with_setting(&text, name, value)
    })
}

/// Whether two names are of one setting: some have an older one too.
fn same_setting(a: &str, b: &str) -> bool {
    let named = |name: &str| match name.to_ascii_lowercase().as_str() {
        "lang" => "language".to_owned(),
        "theme" => "popup_theme".to_owned(),
        other => other.to_owned(),
    };
    named(a) == named(b)
}

/// `text` with the setting `name` set to `value`: its line replaced,
/// comments and the rest kept; added at the end when missing. Any more lines
/// of it go: the last would be the one read.
fn with_setting(text: &str, name: &str, value: &str) -> String {
    let text = text.trim_start_matches('\u{FEFF}');
    let ends = if text.contains("\r\n") { "\r\n" } else { "\n" };
    let line = format!("{name} = {value}");
    let mut found = false;
    let mut out: Vec<String> = text
        .lines()
        .filter_map(|l| {
            let t = l.trim();
            let named = !t.starts_with([';', '#'])
                && t.split_once('=')
                    .is_some_and(|(k, _)| same_setting(k.trim(), name));
            if !named {
                Some(l.to_owned())
            } else if found {
                None
            } else {
                found = true;
                Some(line.clone())
            }
        })
        .collect();
    if !found {
        out.push(line);
    }
    out.join(ends) + ends
}

/// The themes' folder with its example, when there is no folder yet.
fn write_theme_example() {
    let Some(dir) = path_of(THEMES_DIR) else {
        return;
    };
    if dir.exists() || std::fs::create_dir_all(&dir).is_err() {
        return;
    }
    let _ = write_whole(&dir.join("example-dusk.ini"), THEME_EXAMPLE);
}

/// The settings, read once (the file and the names' file are written with
/// their defaults when missing).
fn read_config() -> &'static Config {
    static CONFIG: OnceLock<Config> = OnceLock::new();
    CONFIG.get_or_init(|| {
        if host().one_file().is_none() && path_of(CONFIG_FILE).is_none() {
            return Config::default();
        }
        let text = match store::read(CONFIG_FILE) {
            Ok(bytes) => decode(&bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                if let Err(e) = store::write(CONFIG_FILE, &config_text()) {
                    tracing::warn!(
                        "achievements: settings not written ({e}), the defaults are used"
                    );
                }
                if let Some(names) = path_of(NAMES_FILE)
                    && !names.exists()
                {
                    let _ = write_whole(&names, NAMES_TEXT);
                }
                write_theme_example();
                config_text()
            }
            Err(e) => {
                tracing::warn!("achievements: settings not read ({e}), the defaults are used");
                String::new()
            }
        };
        let (mut config, bad) = parse_config(&text);
        if config.total == 0 {
            config.total = built_in_names(host().title_id(), Lang::En)
                .map_or(0, |list| parse_names(list).len() as u32);
        }
        for line in bad {
            tracing::warn!(line, "achievements: setting not understood, ignored");
        }
        tracing::info!(?config, "achievements: settings");
        host().set_toast_anchor(config.position);
        config
    })
}

/// One achievement as the user named it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct Entry {
    pub(crate) name: String,
    pub(crate) detail: String,
    pub(crate) points: Option<u32>,
    /// Folded among the hidden achievements until it unlocks.
    pub(crate) secret: bool,
    /// How many it takes, to show its progress as a count.
    pub(crate) goal: Option<u32>,
}

/// The user's names: `<id>=<name> | <description> | <points> | secret`
/// lines (`#` and `;` comments); only the name is needed.
pub(crate) fn parse_names(text: &str) -> BTreeMap<u32, Entry> {
    text.trim_start_matches('\u{FEFF}')
        .lines()
        .filter_map(|line| {
            let t = line.trim();
            if t.starts_with(['#', ';']) {
                return None;
            }
            let (id, rest) = t.split_once('=')?;
            let id = id.trim().parse().ok()?;
            let mut fields = rest.split('|').map(str::trim);
            let mut e = Entry {
                name: fields.next().unwrap_or("").to_owned(),
                detail: fields.next().unwrap_or("").to_owned(),
                ..Entry::default()
            };
            for f in fields {
                if let Some(goal) = f.strip_prefix('/').and_then(|g| g.trim().parse().ok()) {
                    e.goal = Some(goal).filter(|&g| g > 0);
                } else if let Ok(points) = f.parse() {
                    e.points = Some(points);
                } else if matches!(
                    f.to_lowercase().as_str(),
                    "secret" | "hidden" | "ukryte" | "ukryty" | "tajne"
                ) {
                    e.secret = true;
                }
            }
            (!e.name.is_empty() || !e.detail.is_empty()).then_some((id, e))
        })
        .collect()
}

/// The names' file for a language: `achievements-names-en.txt`.
fn names_file_for(lang: Lang) -> String {
    NAMES_FILE.replace(".txt", &format!("-{}.txt", lang.code()))
}

/// VODKA's own lists of some titles' achievements (names, descriptions and
/// points as publicly listed; no pictures), by title id and language.
const BUILT_IN: &[(u32, Lang, &str)] = &[
    (
        0x7952_987A,
        Lang::En,
        include_str!("titles/7952987A-en.txt"),
    ),
    (
        0x7952_987A,
        Lang::Pl,
        include_str!("titles/7952987A-pl.txt"),
    ),
    (
        0x7952_987A,
        Lang::De,
        include_str!("titles/7952987A-de.txt"),
    ),
    (
        0x7952_987A,
        Lang::Fr,
        include_str!("titles/7952987A-fr.txt"),
    ),
    (
        0x7952_987A,
        Lang::It,
        include_str!("titles/7952987A-it.txt"),
    ),
    (
        0x7952_987A,
        Lang::Es,
        include_str!("titles/7952987A-es.txt"),
    ),
    (
        0x7952_987A,
        Lang::Pt,
        include_str!("titles/7952987A-pt.txt"),
    ),
    (
        0x7952_987A,
        Lang::Ru,
        include_str!("titles/7952987A-ru.txt"),
    ),
    (
        0x7952_987A,
        Lang::Ja,
        include_str!("titles/7952987A-ja.txt"),
    ),
    (
        0x7952_987A,
        Lang::Uk,
        include_str!("titles/7952987A-uk.txt"),
    ),
];

/// The built-in list of `title`'s achievements in `lang` (else in
/// English), if VODKA has one.
fn built_in_names(title: u32, lang: Lang) -> Option<&'static str> {
    if let Lang::File(i) = lang
        && title == host().title_id()
        && let Some(own) = lang_file::of(i)
    {
        return Some(own.achievements()).filter(|a| !a.is_empty());
    }
    let of = |l: Lang| {
        BUILT_IN
            .iter()
            .find(|(id, at, _)| *id == title && *at == l)
            .map(|(.., list)| *list)
    };
    of(lang).or_else(|| of(Lang::En))
}

/// The names, read each time (the file is small, and may be edited while
/// playing): the built-in list if there is one, each number the user named
/// in the language's own file (else `achievements-names.txt`) in place of
/// its built-in one.
fn names() -> BTreeMap<u32, Entry> {
    /// The user's file as it was read: which, when it was last written and
    /// how long it was.
    type Seen = Option<(PathBuf, Option<std::time::SystemTime>, u64)>;
    static KEPT: Mutex<Option<((Lang, u32, Seen), BTreeMap<u32, Entry>)>> = Mutex::new(None);
    let lang = config().lang;
    let title = host().title_id();
    let file = [names_file_for(lang), NAMES_FILE.to_owned()]
        .iter()
        .filter_map(|name| path_of(name))
        .find_map(|p| std::fs::metadata(&p).ok().map(|m| (p, m)));
    // (Read again only when it changed: this is asked at each move on the
    // page.)
    let seen: Seen = file.map(|(p, m)| (p, m.modified().ok(), m.len()));
    let key = (lang, title, seen);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((k, names)) = kept.as_ref()
        && *k == key
    {
        return names.clone();
    }
    let mut names = built_in_names(title, lang)
        .map(parse_names)
        .unwrap_or_default();
    let own = (key.2.as_ref())
        .and_then(|(p, _, _)| std::fs::read(p).ok())
        .map(|b| parse_names(&decode(&b)))
        .unwrap_or_default();
    names.extend(own);
    *kept = Some((key, names.clone()));
    names
}

// ------------------------------------------------------------ the words

#[derive(Clone, Copy)]
struct Words {
    unlocked: &'static str,
    page: &'static str,
    unlocked_on: &'static str,
    unlocked_section: &'static str,
    locked_section: &'static str,
    hidden_section: &'static str,
    hidden_count: &'static str,
    hidden_detail: &'static str,
    masked_name: &'static str,
    masked_detail: &'static str,
    expand: &'static str,
    show: &'static str,
    collapse: &'static str,
    conceal: &'static str,
    pad: &'static str,
    see_all: &'static str,
    choose: &'static str,
    page_jump: &'static str,
    /// The triggers' (a section up or down).
    section_jump: &'static str,
    close: &'static str,
    points: &'static str,
    kept: &'static str,
    nothing: &'static str,
    filters: [&'static str; 3],
    find: &'static str,
    type_key: &'static str,
    space: &'static str,
    done: &'static str,
    platinum: &'static str,
    /// A trophy's grades, by `Grade`.
    grades: [&'static str; 4],
    search_pad: &'static str,
    /// Beside the caret of a clicked, empty search box.
    type_hint: &'static str,
    cursor: &'static str,
    symbols: &'static str,
    accents: &'static str,
    caps: &'static str,
    backspace: &'static str,
    clear: &'static str,
    no_match: &'static str,
    /// Around the searched text after `no_match`.
    quote: [&'static str; 2],
    months: [&'static str; 12],
    /// The gear's page.
    settings: &'static str,
    set_key: &'static str,
    set_key_detail: &'static str,
    set_pad: &'static str,
    set_position: &'static str,
    set_position_detail: &'static str,
    set_sound: &'static str,
    set_sound_detail: &'static str,
    set_lang: &'static str,
    set_lang_detail: &'static str,
    /// The language as the game has it.
    lang_game: &'static str,
    /// The style of one's own, its editor's heading and the button to it.
    custom: &'static str,
    custom_title: &'static str,
    edit: &'static str,
    set_layout: &'static str,
    set_layout_detail: &'static str,
    set_accent: &'static str,
    set_accent_detail: &'static str,
    set_background: &'static str,
    set_background_detail: &'static str,
    set_effect: &'static str,
    set_effect_detail: &'static str,
    /// By `Config::custom_effect`.
    effects: [&'static str; 3],
    set_list_look: &'static str,
    set_list_look_detail: &'static str,
    yes: &'static str,
    no: &'static str,
    /// The Key and Pad rows' button that puts their default back.
    default: &'static str,
    set_backup: &'static str,
    set_backup_detail: &'static str,
    set_restore: &'static str,
    backup_none: &'static str,
    backed_up: &'static str,
    press_again: &'static str,
    restored: &'static str,
    set_seconds: &'static str,
    set_seconds_detail: &'static str,
    /// After a number of seconds: " s".
    secs: &'static str,
    set_theme: &'static str,
    set_theme_detail: &'static str,
    /// By `NoticeTheme::ALL`.
    themes: [&'static str; 5],
    off: &'static str,
    /// By `Config::position`.
    positions: [&'static str; 6],
    press_key: &'static str,
    hold_pad: &'static str,
    pad_cancel: &'static str,
    key_taken: &'static str,
    change: &'static str,
    back: &'static str,
    cancel: &'static str,
}

const EN: Words = Words {
    unlocked: "Achievement unlocked!",
    page: "Achievements",
    unlocked_on: "Unlocked",
    unlocked_section: "UNLOCKED ACHIEVEMENTS",
    locked_section: "LOCKED ACHIEVEMENTS",
    hidden_section: "HIDDEN ACHIEVEMENTS",
    hidden_count: "Hidden achievements:",
    hidden_detail: "Details for these achievements will be revealed once unlocked.",
    masked_name: "Hidden achievement",
    masked_detail: "Spoiler: choose it to reveal just this one.",
    expand: "expand",
    show: "reveal",
    collapse: "collapse",
    conceal: "hide",
    pad: "controller button",
    see_all: "see them all",
    choose: "select",
    section_jump: "section",
    page_jump: "scroll",
    close: "close",
    points: "pts",
    kept: "Kept on this PC only. No account, no network.",
    nothing: "Nothing unlocked yet.",
    filters: ["All", "Unlocked", "Locked"],
    find: "search",
    type_key: "type",
    space: "Space",
    done: "Done",
    platinum: "Platinum! Every achievement unlocked",
    grades: ["Bronze", "Silver", "Gold", "Platinum"],
    search_pad: "Search",
    type_hint: "type on your keyboard",
    cursor: "Cursor",
    symbols: "Symbols",
    accents: "Accents",
    caps: "Caps",
    backspace: "Backspace",
    clear: "clear",
    no_match: "Nothing matches",
    quote: ["“", "”"],
    months: [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ],
    settings: "Settings",
    set_key: "Open with a key",
    set_key_detail: "The key that opens and closes this window",
    set_pad: "Open with a controller",
    set_position: "Where notices show",
    set_position_detail: "Where on the screen the unlock notice pops up",
    set_sound: "Volume",
    set_sound_detail: "How loud the unlock sound is; all the way down turns it off",
    set_lang: "Language",
    set_lang_detail: "Of this window and the notices; “Game” means as set in the game",
    lang_game: "Game",
    custom: "Custom",
    custom_title: "Custom style",
    edit: "Edit",
    set_layout: "Notice layout",
    set_layout_detail: "Its shape and what goes where",
    set_accent: "Accent colour",
    set_accent_detail: "Bars, outlines and highlights",
    set_background: "Background",
    set_background_detail: "The colours under the notices and the list",
    set_effect: "Effect",
    set_effect_detail: "See-through, or a glow around the notice",
    effects: ["None", "See-through", "Glow"],
    set_list_look: "The list in these colours",
    set_list_look_detail: "The achievements list in this style too",
    yes: "Yes",
    no: "No",
    default: "Default",
    set_backup: "Back up now",
    set_backup_detail: "Also made by itself on each day you play; the last five days stay",
    set_restore: "Restore",
    backup_none: "No copy yet",
    backed_up: "Copy made",
    press_again: "Press again to restore",
    restored: "Restored",
    set_seconds: "How long notices stay",
    set_seconds_detail: "How many seconds a notice stays on the screen before it goes",
    secs: " s",
    set_theme: "Notice style",
    set_theme_detail: "How the notice of an unlocked achievement looks",
    themes: [
        "Original",
        "Xbox style",
        "PlayStation style",
        "Minimal",
        "Glass",
    ],
    off: "Off",
    positions: [
        "Top right",
        "Top, middle",
        "Bottom, middle",
        "Bottom right",
        "Top left",
        "Bottom left",
    ],
    press_key: "Press a key, or Ctrl / Shift / Alt with a key...",
    hold_pad: "Hold 2-3 buttons for a second...",
    pad_cancel: "One button alone cancels",
    key_taken: "Letters, digits and the list's own keys need Ctrl, Shift or Alt with them",
    change: "change",
    back: "back",
    cancel: "cancel",
};

const PL: Words = Words {
    unlocked: "Osiągnięcie odblokowane!",
    page: "Osiągnięcia",
    unlocked_on: "Odblokowano:",
    unlocked_section: "ODBLOKOWANE OSIĄGNIĘCIA",
    locked_section: "NIEODBLOKOWANE OSIĄGNIĘCIA",
    hidden_section: "UKRYTE OSIĄGNIĘCIA",
    hidden_count: "Ukryte osiągnięcia:",
    hidden_detail: "Szczegóły tych osiągnięć zostaną podane po ich odblokowaniu.",
    masked_name: "Ukryte osiągnięcie",
    masked_detail: "Spoiler: wybierz, aby odkryć tylko to jedno.",
    expand: "rozwiń",
    show: "odkryj",
    collapse: "zwiń",
    conceal: "ukryj",
    pad: "przycisk kontrolera",
    see_all: "lista osiągnięć",
    choose: "wybór",
    section_jump: "sekcja",
    page_jump: "przewiń",
    close: "zamknij",
    points: "pkt",
    kept: "Zapisane tylko na tym PC. Bez konta i sieci.",
    nothing: "Nic jeszcze nie odblokowano.",
    filters: ["Wszystkie", "Zdobyte", "Niezdobyte"],
    find: "szukaj",
    type_key: "wpisz",
    space: "Spacja",
    done: "Gotowe",
    platinum: "Platyna! Wszystkie osiągnięcia zdobyte",
    grades: ["Brąz", "Srebro", "Złoto", "Platyna"],
    search_pad: "Szukaj",
    type_hint: "pisz na klawiaturze",
    cursor: "Kursor",
    symbols: "Symbole",
    accents: "Akcenty",
    caps: "Caps",
    backspace: "Usuń",
    clear: "wyczyść",
    no_match: "Nic nie pasuje do",
    quote: ["„", "”"],
    months: [
        "sty", "lut", "mar", "kwi", "maj", "cze", "lip", "sie", "wrz", "paź", "lis", "gru",
    ],
    settings: "Ustawienia",
    set_key: "Otwieranie klawiszem",
    set_key_detail: "Klawisz, który otwiera i zamyka to okno",
    set_pad: "Otwieranie kontrolerem",
    set_position: "Miejsce powiadomień",
    set_position_detail: "W którym miejscu ekranu wyskakuje powiadomienie o osiągnięciu",
    set_sound: "Głośność",
    set_sound_detail: "Jak głośno gra dźwięk przy osiągnięciu; najniżej jest wyłączony",
    set_lang: "Język",
    set_lang_detail: "Język tego okna i powiadomień; „Gra” znaczy: taki jak w grze",
    lang_game: "Gra",
    custom: "Własny",
    custom_title: "Własny styl",
    edit: "Edytuj",
    set_layout: "Układ powiadomienia",
    set_layout_detail: "Kształt i ułożenie elementów",
    set_accent: "Kolor akcentu",
    set_accent_detail: "Paski, obwódki i wyróżnienia",
    set_background: "Tło",
    set_background_detail: "Kolory pod powiadomieniami i listą",
    set_effect: "Efekt",
    set_effect_detail: "Przezroczystość albo poświata wokół powiadomienia",
    effects: ["Brak", "Przezroczystość", "Poświata"],
    set_list_look: "Lista w tych kolorach",
    set_list_look_detail: "Lista osiągnięć też w tym stylu",
    yes: "Tak",
    no: "Nie",
    default: "Domyślny",
    set_backup: "Zrób kopię teraz",
    set_backup_detail: "Robi się też sama w każdym dniu gry; zostaje pięć ostatnich dni",
    set_restore: "Przywróć",
    backup_none: "Brak kopii",
    backed_up: "Kopia zrobiona",
    press_again: "Naciśnij jeszcze raz, aby przywrócić",
    restored: "Przywrócono",
    set_seconds: "Czas powiadomień",
    set_seconds_detail: "Ile sekund powiadomienie zostaje na ekranie, zanim zniknie",
    secs: " s",
    set_theme: "Wygląd powiadomień",
    set_theme_detail: "Jak wygląda powiadomienie o zdobytym osiągnięciu",
    themes: [
        "Oryginalny",
        "Styl Xbox",
        "Styl PlayStation",
        "Minimalny",
        "Szkło",
    ],
    off: "Wyłączone",
    positions: [
        "Prawy górny róg",
        "Góra, środek",
        "Dół, środek",
        "Prawy dolny róg",
        "Lewy górny róg",
        "Lewy dolny róg",
    ],
    press_key: "Naciśnij klawisz albo Ctrl / Shift / Alt z klawiszem...",
    hold_pad: "Przytrzymaj 2-3 przyciski przez sekundę...",
    pad_cancel: "Jeden przycisk anuluje",
    key_taken: "Litery, cyfry i klawisze listy tylko z Ctrl, Shift albo Alt",
    change: "zmień",
    back: "wróć",
    cancel: "anuluj",
};

const DE: Words = Words {
    unlocked: "Erfolg freigeschaltet!",
    page: "Erfolge",
    unlocked_on: "Freigeschaltet:",
    unlocked_section: "FREIGESCHALTETE ERFOLGE",
    locked_section: "GESPERRTE ERFOLGE",
    hidden_section: "VERSTECKTE ERFOLGE",
    hidden_count: "Versteckte Erfolge:",
    hidden_detail: "Details zu diesen Erfolgen werden nach dem Freischalten angezeigt.",
    masked_name: "Versteckter Erfolg",
    masked_detail: "Spoiler: auswählen, um nur diesen aufzudecken.",
    expand: "ausklappen",
    show: "aufdecken",
    collapse: "einklappen",
    conceal: "verbergen",
    pad: "Controller-Taste",
    see_all: "alle ansehen",
    choose: "auswählen",
    section_jump: "Abschnitt",
    page_jump: "blättern",
    close: "schließen",
    points: "Pkt.",
    kept: "Nur auf diesem PC gespeichert. Kein Konto, kein Netz.",
    nothing: "Noch nichts freigeschaltet.",
    filters: ["Alle", "Freigeschaltet", "Gesperrt"],
    find: "suchen",
    type_key: "tippen",
    space: "Leertaste",
    done: "Fertig",
    platinum: "Platin! Alle Erfolge freigeschaltet",
    search_pad: "Suche",
    type_hint: "auf der Tastatur tippen",
    cursor: "Cursor",
    symbols: "Symbole",
    accents: "Akzente",
    caps: "Groß",
    backspace: "Löschen",
    clear: "leeren",
    no_match: "Keine Treffer für",
    quote: ["„", "“"],
    months: [
        "Jan.", "Feb.", "März", "Apr.", "Mai", "Juni", "Juli", "Aug.", "Sep.", "Okt.", "Nov.",
        "Dez.",
    ],
    settings: "Einstellungen",
    set_key: "Mit einer Taste öffnen",
    set_key_detail: "Die Taste, die dieses Fenster öffnet und schließt",
    set_pad: "Mit dem Controller öffnen",
    set_position: "Ort der Meldungen",
    set_position_detail: "Wo auf dem Bildschirm die Erfolgsmeldung erscheint",
    set_sound: "Lautstärke",
    set_sound_detail: "Wie laut der Ton ist; ganz unten ist er aus",
    set_lang: "Sprache",
    set_lang_detail: "Dieses Fensters und der Meldungen; „Spiel“ heißt: wie im Spiel",
    lang_game: "Spiel",
    custom: "Eigener",
    custom_title: "Eigener Stil",
    edit: "Bearbeiten",
    set_layout: "Aufbau der Meldung",
    set_layout_detail: "Form und Anordnung",
    set_accent: "Akzentfarbe",
    set_accent_detail: "Balken, Rahmen und Hervorhebungen",
    set_background: "Hintergrund",
    set_background_detail: "Die Farben unter Meldungen und Liste",
    set_effect: "Effekt",
    set_effect_detail: "Durchscheinend oder ein Leuchten um die Meldung",
    effects: ["Keiner", "Durchscheinend", "Leuchten"],
    set_list_look: "Die Liste in diesen Farben",
    set_list_look_detail: "Auch die Erfolgsliste in diesem Stil",
    yes: "Ja",
    no: "Nein",
    default: "Standard",
    set_backup: "Jetzt sichern",
    set_backup_detail: "Entsteht auch von selbst an jedem Spieltag; die letzten fünf Tage bleiben",
    set_restore: "Wiederherstellen",
    backup_none: "Noch keine Kopie",
    backed_up: "Kopie erstellt",
    press_again: "Zum Wiederherstellen erneut drücken",
    restored: "Wiederhergestellt",
    set_seconds: "Anzeigedauer",
    set_seconds_detail: "Wie viele Sekunden eine Meldung bleibt, bevor sie verschwindet",
    secs: " s",
    set_theme: "Stil der Meldungen",
    set_theme_detail: "Wie die Meldung eines freigeschalteten Erfolgs aussieht",
    themes: [
        "Original",
        "Xbox-Stil",
        "PlayStation-Stil",
        "Minimal",
        "Glas",
    ],
    off: "Aus",
    positions: [
        "Oben rechts",
        "Oben, Mitte",
        "Unten, Mitte",
        "Unten rechts",
        "Oben links",
        "Unten links",
    ],
    press_key: "Taste drücken, auch mit Ctrl / Shift / Alt...",
    hold_pad: "2-3 Tasten eine Sekunde halten...",
    pad_cancel: "Eine einzelne Taste bricht ab",
    key_taken: "Buchstaben, Ziffern und die Tasten der Liste nur mit Ctrl, Shift oder Alt",
    change: "ändern",
    back: "zurück",
    cancel: "abbrechen",
    grades: ["Bronze", "Silber", "Gold", "Platin"],
};

const FR: Words = Words {
    unlocked: "Succès déverrouillé !",
    page: "Succès",
    unlocked_on: "Déverrouillé le",
    unlocked_section: "SUCCÈS DÉVERROUILLÉS",
    locked_section: "SUCCÈS VERROUILLÉS",
    hidden_section: "SUCCÈS SECRETS",
    hidden_count: "Succès secrets :",
    hidden_detail: "Les détails de ces succès seront révélés une fois déverrouillés.",
    masked_name: "Succès secret",
    masked_detail: "Spoiler : sélectionnez-le pour ne révéler que celui-ci.",
    expand: "déplier",
    show: "révéler",
    collapse: "replier",
    conceal: "masquer",
    pad: "bouton de la manette",
    see_all: "tout voir",
    choose: "choisir",
    section_jump: "section",
    page_jump: "défiler",
    close: "fermer",
    points: "pts",
    kept: "Gardé sur ce PC uniquement. Sans compte ni réseau.",
    nothing: "Rien de déverrouillé pour l'instant.",
    filters: ["Tous", "Déverrouillés", "Verrouillés"],
    find: "rechercher",
    type_key: "saisir",
    space: "Espace",
    done: "OK",
    platinum: "Platine ! Tous les succès déverrouillés",
    search_pad: "Rechercher",
    type_hint: "tapez au clavier",
    cursor: "Curseur",
    symbols: "Symboles",
    accents: "Accents",
    caps: "Maj",
    backspace: "Effacer",
    clear: "vider",
    no_match: "Aucun résultat pour",
    quote: ["« ", " »"],
    months: [
        "janv.", "févr.", "mars", "avr.", "mai", "juin", "juil.", "août", "sept.", "oct.", "nov.",
        "déc.",
    ],
    settings: "Paramètres",
    set_key: "Ouvrir avec une touche",
    set_key_detail: "La touche qui ouvre et ferme cette fenêtre",
    set_pad: "Ouvrir avec la manette",
    set_position: "Position des notifications",
    set_position_detail: "L'endroit de l'écran où s'affiche la notification de succès",
    set_sound: "Volume",
    set_sound_detail: "Le volume du son de succès ; tout en bas, il est coupé",
    set_lang: "Langue",
    set_lang_detail: "De cette fenêtre et des notifications ; « Jeu » : celle du jeu",
    lang_game: "Jeu",
    custom: "Personnalisé",
    custom_title: "Style personnalisé",
    edit: "Modifier",
    set_layout: "Disposition",
    set_layout_detail: "La forme et la place des éléments",
    set_accent: "Couleur d'accent",
    set_accent_detail: "Barres, contours et surlignages",
    set_background: "Fond",
    set_background_detail: "Les couleurs sous les notifications et la liste",
    set_effect: "Effet",
    set_effect_detail: "Transparence ou halo autour de la notification",
    effects: ["Aucun", "Transparent", "Halo"],
    set_list_look: "La liste dans ces couleurs",
    set_list_look_detail: "La liste des succès dans ce style aussi",
    yes: "Oui",
    no: "Non",
    default: "Par défaut",
    set_backup: "Sauvegarder maintenant",
    set_backup_detail: "Se fait aussi seule chaque jour de jeu ; les cinq derniers jours restent",
    set_restore: "Restaurer",
    backup_none: "Aucune copie",
    backed_up: "Copie faite",
    press_again: "Appuyez encore pour restaurer",
    restored: "Restauré",
    set_seconds: "Durée des notifications",
    set_seconds_detail: "Combien de secondes une notification reste avant de disparaître",
    secs: " s",
    set_theme: "Style des notifications",
    set_theme_detail: "L'apparence de la notification d'un succès débloqué",
    themes: [
        "Original",
        "Style Xbox",
        "Style PlayStation",
        "Minimal",
        "Verre",
    ],
    off: "Désactivé",
    positions: [
        "En haut à droite",
        "En haut, au centre",
        "En bas, au centre",
        "En bas à droite",
        "En haut à gauche",
        "En bas à gauche",
    ],
    press_key: "Appuyez sur une touche, seule ou avec Ctrl / Shift / Alt...",
    hold_pad: "Maintenez 2-3 boutons une seconde...",
    pad_cancel: "Un seul bouton annule",
    key_taken: "Lettres, chiffres et touches de la liste seulement avec Ctrl, Shift ou Alt",
    change: "modifier",
    back: "retour",
    cancel: "annuler",
    grades: ["Bronze", "Argent", "Or", "Platine"],
};

const IT: Words = Words {
    unlocked: "Obiettivo sbloccato!",
    page: "Obiettivi",
    unlocked_on: "Sbloccato il",
    unlocked_section: "OBIETTIVI SBLOCCATI",
    locked_section: "OBIETTIVI BLOCCATI",
    hidden_section: "OBIETTIVI NASCOSTI",
    hidden_count: "Obiettivi nascosti:",
    hidden_detail: "I dettagli di questi obiettivi saranno svelati una volta sbloccati.",
    masked_name: "Obiettivo nascosto",
    masked_detail: "Spoiler: selezionalo per svelare solo questo.",
    expand: "espandi",
    show: "svela",
    collapse: "comprimi",
    conceal: "nascondi",
    pad: "tasto del controller",
    see_all: "vedili tutti",
    choose: "seleziona",
    section_jump: "sezione",
    page_jump: "scorri",
    close: "chiudi",
    points: "pt",
    kept: "Salvato solo su questo PC. Nessun account, nessuna rete.",
    nothing: "Ancora nulla di sbloccato.",
    filters: ["Tutti", "Sbloccati", "Bloccati"],
    find: "cerca",
    type_key: "scrivi",
    space: "Spazio",
    done: "Fatto",
    platinum: "Platino! Tutti gli obiettivi sbloccati",
    search_pad: "Cerca",
    type_hint: "scrivi con la tastiera",
    cursor: "Cursore",
    symbols: "Simboli",
    accents: "Accenti",
    caps: "Maiusc",
    backspace: "Cancella",
    clear: "svuota",
    no_match: "Nessun risultato per",
    quote: ["«", "»"],
    months: [
        "gen", "feb", "mar", "apr", "mag", "giu", "lug", "ago", "set", "ott", "nov", "dic",
    ],
    settings: "Impostazioni",
    set_key: "Apri con un tasto",
    set_key_detail: "Il tasto che apre e chiude questa finestra",
    set_pad: "Apri con il controller",
    set_position: "Posizione delle notifiche",
    set_position_detail: "Dove compare sullo schermo la notifica di un obiettivo",
    set_sound: "Volume",
    set_sound_detail: "Il volume del suono di sblocco; al minimo è spento",
    set_lang: "Lingua",
    set_lang_detail: "Di questa finestra e delle notifiche; «Gioco»: come nel gioco",
    lang_game: "Gioco",
    custom: "Personalizzato",
    custom_title: "Stile personalizzato",
    edit: "Modifica",
    set_layout: "Disposizione",
    set_layout_detail: "Forma e posizione degli elementi",
    set_accent: "Colore di accento",
    set_accent_detail: "Barre, bordi ed evidenziazioni",
    set_background: "Sfondo",
    set_background_detail: "I colori sotto notifiche e lista",
    set_effect: "Effetto",
    set_effect_detail: "Trasparenza o alone attorno alla notifica",
    effects: ["Nessuno", "Trasparente", "Alone"],
    set_list_look: "La lista in questi colori",
    set_list_look_detail: "Anche la lista degli obiettivi in questo stile",
    yes: "Sì",
    no: "No",
    default: "Predefinito",
    set_backup: "Fai una copia ora",
    set_backup_detail: "Si crea anche da sola in ogni giorno di gioco; restano gli ultimi cinque giorni",
    set_restore: "Ripristina",
    backup_none: "Nessuna copia",
    backed_up: "Copia fatta",
    press_again: "Premi di nuovo per ripristinare",
    restored: "Ripristinato",
    set_seconds: "Durata delle notifiche",
    set_seconds_detail: "Quanti secondi resta una notifica prima di sparire",
    secs: " s",
    set_theme: "Stile delle notifiche",
    set_theme_detail: "L'aspetto della notifica di un obiettivo sbloccato",
    themes: [
        "Originale",
        "Stile Xbox",
        "Stile PlayStation",
        "Minimale",
        "Vetro",
    ],
    off: "Disattivato",
    positions: [
        "In alto a destra",
        "In alto, al centro",
        "In basso, al centro",
        "In basso a destra",
        "In alto a sinistra",
        "In basso a sinistra",
    ],
    press_key: "Premi un tasto, anche con Ctrl / Shift / Alt...",
    hold_pad: "Tieni premuti 2-3 tasti per un secondo...",
    pad_cancel: "Un solo tasto annulla",
    key_taken: "Lettere, cifre e i tasti della lista solo con Ctrl, Shift o Alt",
    change: "cambia",
    back: "indietro",
    cancel: "annulla",
    grades: ["Bronzo", "Argento", "Oro", "Platino"],
};

const ES: Words = Words {
    unlocked: "¡Logro desbloqueado!",
    page: "Logros",
    unlocked_on: "Desbloqueado el",
    unlocked_section: "LOGROS DESBLOQUEADOS",
    locked_section: "LOGROS BLOQUEADOS",
    hidden_section: "LOGROS OCULTOS",
    hidden_count: "Logros ocultos:",
    hidden_detail: "Los detalles de estos logros se mostrarán al desbloquearlos.",
    masked_name: "Logro oculto",
    masked_detail: "Spoiler: selecciónalo para revelar solo este.",
    expand: "desplegar",
    show: "revelar",
    collapse: "plegar",
    conceal: "ocultar",
    pad: "botón del mando",
    see_all: "verlos todos",
    choose: "elegir",
    section_jump: "sección",
    page_jump: "desplazar",
    close: "cerrar",
    points: "pts",
    kept: "Guardado solo en este PC. Sin cuenta ni red.",
    nothing: "Aún no hay nada desbloqueado.",
    filters: ["Todos", "Desbloqueados", "Bloqueados"],
    find: "buscar",
    type_key: "escribir",
    space: "Espacio",
    done: "Listo",
    platinum: "¡Platino! Todos los logros desbloqueados",
    search_pad: "Buscar",
    type_hint: "escribe con el teclado",
    cursor: "Cursor",
    symbols: "Símbolos",
    accents: "Acentos",
    caps: "Mayús",
    backspace: "Borrar",
    clear: "vaciar",
    no_match: "Nada coincide con",
    quote: ["«", "»"],
    months: [
        "ene", "feb", "mar", "abr", "may", "jun", "jul", "ago", "sept", "oct", "nov", "dic",
    ],
    settings: "Ajustes",
    set_key: "Abrir con una tecla",
    set_key_detail: "La tecla que abre y cierra esta ventana",
    set_pad: "Abrir con el mando",
    set_position: "Posición de los avisos",
    set_position_detail: "Dónde aparece en la pantalla el aviso de un logro",
    set_sound: "Volumen",
    set_sound_detail: "El volumen del sonido de logro; al mínimo está apagado",
    set_lang: "Idioma",
    set_lang_detail: "De esta ventana y los avisos; «Juego»: el mismo que el juego",
    lang_game: "Juego",
    custom: "Personalizado",
    custom_title: "Estilo personalizado",
    edit: "Editar",
    set_layout: "Diseño del aviso",
    set_layout_detail: "Su forma y el lugar de cada cosa",
    set_accent: "Color de acento",
    set_accent_detail: "Barras, bordes y resaltados",
    set_background: "Fondo",
    set_background_detail: "Los colores bajo los avisos y la lista",
    set_effect: "Efecto",
    set_effect_detail: "Transparencia o un brillo alrededor del aviso",
    effects: ["Ninguno", "Transparente", "Brillo"],
    set_list_look: "La lista en estos colores",
    set_list_look_detail: "La lista de logros también en este estilo",
    yes: "Sí",
    no: "No",
    default: "Predeterminado",
    set_backup: "Hacer una copia ahora",
    set_backup_detail: "También se hace sola cada día que juegas; quedan los últimos cinco días",
    set_restore: "Restaurar",
    backup_none: "Sin copias",
    backed_up: "Copia hecha",
    press_again: "Pulsa otra vez para restaurar",
    restored: "Restaurado",
    set_seconds: "Duración de los avisos",
    set_seconds_detail: "Cuántos segundos se queda un aviso antes de irse",
    secs: " s",
    set_theme: "Estilo de los avisos",
    set_theme_detail: "Cómo se ve el aviso de un logro desbloqueado",
    themes: [
        "Original",
        "Estilo Xbox",
        "Estilo PlayStation",
        "Mínimo",
        "Cristal",
    ],
    off: "Desactivado",
    positions: [
        "Arriba a la derecha",
        "Arriba, centro",
        "Abajo, centro",
        "Abajo a la derecha",
        "Arriba a la izquierda",
        "Abajo a la izquierda",
    ],
    press_key: "Pulsa una tecla, sola o con Ctrl / Shift / Alt...",
    hold_pad: "Mantén 2-3 botones un segundo...",
    pad_cancel: "Un solo botón cancela",
    key_taken: "Letras, números y las teclas de la lista solo con Ctrl, Shift o Alt",
    change: "cambiar",
    back: "volver",
    cancel: "cancelar",
    grades: ["Bronce", "Plata", "Oro", "Platino"],
};

const PT: Words = Words {
    unlocked: "Conquista desbloqueada!",
    page: "Conquistas",
    unlocked_on: "Desbloqueada em",
    unlocked_section: "CONQUISTAS DESBLOQUEADAS",
    locked_section: "CONQUISTAS BLOQUEADAS",
    hidden_section: "CONQUISTAS OCULTAS",
    hidden_count: "Conquistas ocultas:",
    hidden_detail: "Os detalhes destas conquistas serão revelados quando forem desbloqueadas.",
    masked_name: "Conquista oculta",
    masked_detail: "Spoiler: selecione para revelar só esta.",
    expand: "expandir",
    show: "revelar",
    collapse: "recolher",
    conceal: "ocultar",
    pad: "botão do controle",
    see_all: "ver todas",
    choose: "selecionar",
    section_jump: "seção",
    page_jump: "rolar",
    close: "fechar",
    points: "pts",
    kept: "Salvo só neste PC. Sem conta, sem rede.",
    nothing: "Nada desbloqueado ainda.",
    filters: ["Todas", "Desbloqueadas", "Bloqueadas"],
    find: "buscar",
    type_key: "digitar",
    space: "Espaço",
    done: "Pronto",
    platinum: "Platina! Todas as conquistas desbloqueadas",
    search_pad: "Buscar",
    type_hint: "digite no teclado",
    cursor: "Cursor",
    symbols: "Símbolos",
    accents: "Acentos",
    caps: "Maiúsc",
    backspace: "Apagar",
    clear: "limpar",
    no_match: "Nada corresponde a",
    quote: ["“", "”"],
    months: [
        "jan", "fev", "mar", "abr", "mai", "jun", "jul", "ago", "set", "out", "nov", "dez",
    ],
    settings: "Configurações",
    set_key: "Abrir com uma tecla",
    set_key_detail: "A tecla que abre e fecha esta janela",
    set_pad: "Abrir com o controle",
    set_position: "Posição dos avisos",
    set_position_detail: "Onde o aviso de conquista aparece na tela",
    set_sound: "Volume",
    set_sound_detail: "O volume do som de conquista; no mínimo fica desligado",
    set_lang: "Idioma",
    set_lang_detail: "Desta janela e dos avisos; “Jogo”: o mesmo do jogo",
    lang_game: "Jogo",
    custom: "Personalizado",
    custom_title: "Estilo personalizado",
    edit: "Editar",
    set_layout: "Layout do aviso",
    set_layout_detail: "A forma e o lugar de cada coisa",
    set_accent: "Cor de destaque",
    set_accent_detail: "Barras, contornos e realces",
    set_background: "Fundo",
    set_background_detail: "As cores sob os avisos e a lista",
    set_effect: "Efeito",
    set_effect_detail: "Transparência ou brilho ao redor do aviso",
    effects: ["Nenhum", "Transparente", "Brilho"],
    set_list_look: "A lista nestas cores",
    set_list_look_detail: "A lista de conquistas também neste estilo",
    yes: "Sim",
    no: "Não",
    default: "Padrão",
    set_backup: "Fazer backup agora",
    set_backup_detail: "Também é feita sozinha em cada dia de jogo; ficam os últimos cinco dias",
    set_restore: "Restaurar",
    backup_none: "Nenhuma cópia",
    backed_up: "Cópia feita",
    press_again: "Pressione de novo para restaurar",
    restored: "Restaurado",
    set_seconds: "Duração dos avisos",
    set_seconds_detail: "Quantos segundos um aviso fica antes de sumir",
    secs: " s",
    set_theme: "Estilo dos avisos",
    set_theme_detail: "Como fica o aviso de uma conquista desbloqueada",
    themes: [
        "Original",
        "Estilo Xbox",
        "Estilo PlayStation",
        "Mínimo",
        "Vidro",
    ],
    off: "Desligado",
    positions: [
        "Canto superior direito",
        "Topo, centro",
        "Base, centro",
        "Canto inferior direito",
        "Canto superior esquerdo",
        "Canto inferior esquerdo",
    ],
    press_key: "Pressione uma tecla, sozinha ou com Ctrl / Shift / Alt...",
    hold_pad: "Segure 2-3 botões por um segundo...",
    pad_cancel: "Um botão sozinho cancela",
    key_taken: "Letras, números e as teclas da lista só com Ctrl, Shift ou Alt",
    change: "mudar",
    back: "voltar",
    cancel: "cancelar",
    grades: ["Bronze", "Prata", "Ouro", "Platina"],
};

const RU: Words = Words {
    unlocked: "Достижение получено!",
    page: "Достижения",
    unlocked_on: "Получено:",
    unlocked_section: "ПОЛУЧЕННЫЕ ДОСТИЖЕНИЯ",
    locked_section: "НЕПОЛУЧЕННЫЕ ДОСТИЖЕНИЯ",
    hidden_section: "СКРЫТЫЕ ДОСТИЖЕНИЯ",
    hidden_count: "Скрытые достижения:",
    hidden_detail: "Подробности этих достижений откроются после их получения.",
    masked_name: "Скрытое достижение",
    masked_detail: "Спойлер: выберите, чтобы открыть только это.",
    expand: "развернуть",
    show: "открыть",
    collapse: "свернуть",
    conceal: "скрыть",
    pad: "кнопка контроллера",
    see_all: "все достижения",
    choose: "выбрать",
    section_jump: "раздел",
    page_jump: "листать",
    close: "закрыть",
    points: "очк.",
    kept: "Хранится только на этом ПК. Без аккаунта и сети.",
    nothing: "Пока ничего не получено.",
    filters: ["Все", "Полученные", "Неполученные"],
    find: "поиск",
    type_key: "ввод",
    space: "Пробел",
    done: "Готово",
    platinum: "Платина! Все достижения получены",
    search_pad: "Поиск",
    type_hint: "печатайте на клавиатуре",
    cursor: "Курсор",
    symbols: "Символы",
    accents: "Диакритика",
    caps: "Caps",
    backspace: "Стереть",
    clear: "очистить",
    no_match: "Ничего не найдено:",
    quote: ["«", "»"],
    months: [
        "янв", "фев", "мар", "апр", "мая", "июн", "июл", "авг", "сен", "окт", "ноя", "дек",
    ],
    settings: "Настройки",
    set_key: "Открывать клавишей",
    set_key_detail: "Клавиша, которая открывает и закрывает это окно",
    set_pad: "Открывать контроллером",
    set_position: "Место уведомлений",
    set_position_detail: "Где на экране появляется уведомление о достижении",
    set_sound: "Громкость",
    set_sound_detail: "Громкость звука достижения; в самом низу он выключен",
    set_lang: "Язык",
    set_lang_detail: "Этого окна и уведомлений; «Игра»: как в игре",
    lang_game: "Игра",
    custom: "Свой",
    custom_title: "Свой стиль",
    edit: "Изменить",
    set_layout: "Вид уведомления",
    set_layout_detail: "Форма и расположение элементов",
    set_accent: "Акцентный цвет",
    set_accent_detail: "Полосы, обводки и выделения",
    set_background: "Фон",
    set_background_detail: "Цвета под уведомлениями и списком",
    set_effect: "Эффект",
    set_effect_detail: "Прозрачность или свечение вокруг уведомления",
    effects: ["Нет", "Прозрачность", "Свечение"],
    set_list_look: "Список в этих цветах",
    set_list_look_detail: "Список достижений тоже в этом стиле",
    yes: "Да",
    no: "Нет",
    default: "По умолчанию",
    set_backup: "Сделать копию сейчас",
    set_backup_detail: "Делается и сама в каждый день игры; остаются последние пять дней",
    set_restore: "Восстановить",
    backup_none: "Копий нет",
    backed_up: "Копия сделана",
    press_again: "Нажмите ещё раз для восстановления",
    restored: "Восстановлено",
    set_seconds: "Длительность уведомлений",
    set_seconds_detail: "Сколько секунд уведомление видно, прежде чем исчезнуть",
    secs: " с",
    set_theme: "Вид уведомлений",
    set_theme_detail: "Как выглядит уведомление о полученном достижении",
    themes: [
        "Оригинальный",
        "В стиле Xbox",
        "В стиле PlayStation",
        "Минимальный",
        "Стекло",
    ],
    off: "Выкл.",
    positions: [
        "Справа сверху",
        "Сверху, по центру",
        "Снизу, по центру",
        "Справа снизу",
        "Слева сверху",
        "Слева снизу",
    ],
    press_key: "Нажмите клавишу, можно с Ctrl / Shift / Alt...",
    hold_pad: "Удерживайте 2-3 кнопки секунду...",
    pad_cancel: "Одна кнопка отменяет",
    key_taken: "Буквы, цифры и клавиши списка: только с Ctrl, Shift или Alt",
    change: "изменить",
    back: "назад",
    cancel: "отмена",
    grades: ["Бронза", "Серебро", "Золото", "Платина"],
};

const UK: Words = Words {
    unlocked: "Досягнення отримано!",
    page: "Досягнення",
    unlocked_on: "Отримано:",
    unlocked_section: "ОТРИМАНІ ДОСЯГНЕННЯ",
    locked_section: "НЕОТРИМАНІ ДОСЯГНЕННЯ",
    hidden_section: "ПРИХОВАНІ ДОСЯГНЕННЯ",
    hidden_count: "Приховані досягнення:",
    hidden_detail: "Подробиці цих досягнень відкриються, коли ви їх отримаєте.",
    masked_name: "Приховане досягнення",
    masked_detail: "Спойлер: виберіть, щоб відкрити лише це.",
    expand: "розгорнути",
    show: "відкрити",
    collapse: "згорнути",
    conceal: "приховати",
    pad: "кнопка контролера",
    see_all: "усі досягнення",
    choose: "вибрати",
    section_jump: "розділ",
    page_jump: "гортати",
    close: "закрити",
    points: "оч.",
    kept: "Зберігається лише на цьому ПК. Без акаунта й мережі.",
    nothing: "Поки нічого не отримано.",
    filters: ["Усі", "Отримані", "Неотримані"],
    find: "пошук",
    type_key: "введення",
    space: "Пробіл",
    done: "Готово",
    platinum: "Платина! Усі досягнення отримано",
    search_pad: "Пошук",
    type_hint: "друкуйте на клавіатурі",
    cursor: "Курсор",
    symbols: "Символи",
    accents: "Діакритика",
    caps: "Caps",
    backspace: "Стерти",
    clear: "очистити",
    no_match: "Нічого не знайдено:",
    quote: ["«", "»"],
    months: [
        "січ", "лют", "бер", "кві", "тра", "чер", "лип", "сер", "вер", "жов", "лис", "гру",
    ],
    settings: "Налаштування",
    set_key: "Відкривати клавішею",
    set_key_detail: "Клавіша, яка відкриває і закриває це вікно",
    set_pad: "Відкривати контролером",
    set_position: "Місце сповіщень",
    set_position_detail: "Де на екрані з’являється сповіщення про досягнення",
    set_sound: "Гучність",
    set_sound_detail: "Гучність звуку досягнення; у самому низу він вимкнений",
    set_lang: "Мова",
    set_lang_detail: "Цього вікна і сповіщень; «Гра»: як у грі",
    lang_game: "Гра",
    custom: "Свій",
    custom_title: "Свій стиль",
    edit: "Змінити",
    set_layout: "Вигляд сповіщення",
    set_layout_detail: "Форма й розташування елементів",
    set_accent: "Акцентний колір",
    set_accent_detail: "Смуги, обведення та виділення",
    set_background: "Тло",
    set_background_detail: "Кольори під сповіщеннями та списком",
    set_effect: "Ефект",
    set_effect_detail: "Прозорість або світіння навколо сповіщення",
    effects: ["Немає", "Прозорість", "Світіння"],
    set_list_look: "Список у цих кольорах",
    set_list_look_detail: "Список досягнень теж у цьому стилі",
    yes: "Так",
    no: "Ні",
    default: "За замовчуванням",
    set_backup: "Зробити копію зараз",
    set_backup_detail: "Робиться й сама кожного дня гри; лишаються останні п'ять днів",
    set_restore: "Відновити",
    backup_none: "Копій немає",
    backed_up: "Копію зроблено",
    press_again: "Натисніть ще раз, щоб відновити",
    restored: "Відновлено",
    set_seconds: "Тривалість сповіщень",
    set_seconds_detail: "Скільки секунд сповіщення видно, перш ніж зникне",
    secs: " с",
    set_theme: "Вигляд сповіщень",
    set_theme_detail: "Як виглядає сповіщення про отримане досягнення",
    themes: [
        "Оригінальний",
        "У стилі Xbox",
        "У стилі PlayStation",
        "Мінімальний",
        "Скло",
    ],
    off: "Вимк.",
    positions: [
        "Праворуч угорі",
        "Угорі, по центру",
        "Унизу, по центру",
        "Праворуч унизу",
        "Ліворуч угорі",
        "Ліворуч унизу",
    ],
    press_key: "Натисніть клавішу, можна з Ctrl / Shift / Alt...",
    hold_pad: "Утримуйте 2-3 кнопки секунду...",
    pad_cancel: "Одна кнопка скасовує",
    key_taken: "Літери, цифри та клавіші списку: лише з Ctrl, Shift або Alt",
    change: "змінити",
    back: "назад",
    cancel: "скасувати",
    grades: ["Бронза", "Срібло", "Золото", "Платина"],
};

/// Months in the CJK languages' dates, which `when_text` writes as numbers.
const MONTHS_CJK: [&str; 12] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12",
];

const JA: Words = Words {
    unlocked: "実績を解除しました！",
    page: "実績",
    unlocked_on: "解除日時:",
    unlocked_section: "解除済みの実績",
    locked_section: "未解除の実績",
    hidden_section: "隠し実績",
    hidden_count: "隠し実績:",
    hidden_detail: "これらの実績の詳細は解除後に表示されます。",
    masked_name: "隠し実績",
    masked_detail: "ネタバレ注意: 選ぶとこの実績だけ表示します。",
    expand: "展開",
    show: "表示",
    collapse: "折りたたむ",
    conceal: "隠す",
    pad: "コントローラーのボタン",
    see_all: "すべて見る",
    choose: "選択",
    section_jump: "セクション",
    page_jump: "スクロール",
    close: "閉じる",
    points: "pt",
    kept: "このPCにのみ保存。アカウントもネットワークも使いません。",
    nothing: "まだ何も解除されていません。",
    filters: ["すべて", "解除済み", "未解除"],
    find: "検索",
    type_key: "入力",
    space: "スペース",
    done: "完了",
    platinum: "プラチナ！すべての実績を解除",
    search_pad: "検索",
    type_hint: "キーボードで入力",
    cursor: "カーソル",
    symbols: "記号",
    accents: "アクセント",
    caps: "大文字",
    backspace: "削除",
    clear: "クリア",
    no_match: "一致なし:",
    quote: ["「", "」"],
    months: MONTHS_CJK,
    settings: "設定",
    set_key: "キーで開く",
    set_key_detail: "このウィンドウを開閉するキー",
    set_pad: "コントローラーで開く",
    set_position: "通知の位置",
    set_position_detail: "実績解除の通知が画面のどこに出るか",
    set_sound: "音量",
    set_sound_detail: "実績解除の音の大きさ。一番下でオフ",
    set_lang: "言語",
    set_lang_detail: "このウィンドウと通知の言語。「ゲーム」はゲームと同じ",
    lang_game: "ゲーム",
    custom: "カスタム",
    custom_title: "カスタムスタイル",
    edit: "編集",
    set_layout: "通知のレイアウト",
    set_layout_detail: "形と配置",
    set_accent: "アクセントカラー",
    set_accent_detail: "バー、縁取り、ハイライト",
    set_background: "背景",
    set_background_detail: "通知とリストの下の色",
    set_effect: "エフェクト",
    set_effect_detail: "半透明、または通知の周りの光",
    effects: ["なし", "半透明", "光彩"],
    set_list_look: "リストもこの色で",
    set_list_look_detail: "実績リストもこのスタイルに",
    yes: "はい",
    no: "いいえ",
    default: "デフォルト",
    set_backup: "今すぐバックアップ",
    set_backup_detail: "プレイした日ごとに自動でも作成。直近5日分が残ります",
    set_restore: "復元",
    backup_none: "コピーなし",
    backed_up: "コピーしました",
    press_again: "もう一度押すと復元します",
    restored: "復元しました",
    set_seconds: "通知の表示時間",
    set_seconds_detail: "通知が消えるまで画面に残る秒数",
    secs: "秒",
    set_theme: "通知のスタイル",
    set_theme_detail: "実績解除の通知の見た目",
    themes: [
        "オリジナル",
        "Xbox風",
        "PlayStation風",
        "ミニマル",
        "ガラス",
    ],
    off: "オフ",
    positions: ["右上", "上・中央", "下・中央", "右下", "左上", "左下"],
    press_key: "キーを押してください (Ctrl / Shift / Alt との組み合わせも可)...",
    hold_pad: "2〜3 個のボタンを1秒長押し...",
    pad_cancel: "ボタン1つだけでキャンセル",
    key_taken: "文字・数字・リストのキーは Ctrl / Shift / Alt と組み合わせてください",
    change: "変更",
    back: "戻る",
    cancel: "キャンセル",
    grades: ["ブロンズ", "シルバー", "ゴールド", "プラチナ"],
};

const KO: Words = Words {
    unlocked: "도전 과제 달성!",
    page: "도전 과제",
    unlocked_on: "달성:",
    unlocked_section: "달성한 도전 과제",
    locked_section: "잠긴 도전 과제",
    hidden_section: "숨겨진 도전 과제",
    hidden_count: "숨겨진 도전 과제:",
    hidden_detail: "이 도전 과제의 자세한 내용은 달성하면 공개됩니다.",
    masked_name: "숨겨진 도전 과제",
    masked_detail: "스포일러: 선택하면 이것만 공개합니다.",
    expand: "펼치기",
    show: "공개",
    collapse: "접기",
    conceal: "숨기기",
    pad: "컨트롤러 버튼",
    see_all: "모두 보기",
    choose: "선택",
    section_jump: "섹션",
    page_jump: "스크롤",
    close: "닫기",
    points: "점",
    kept: "이 PC에만 저장됨. 계정도 네트워크도 쓰지 않습니다.",
    nothing: "아직 달성한 도전 과제가 없습니다.",
    filters: ["전체", "달성", "잠김"],
    find: "검색",
    type_key: "입력",
    space: "스페이스",
    done: "완료",
    platinum: "플래티넘! 모든 도전 과제 달성",
    search_pad: "검색",
    type_hint: "키보드로 입력하세요",
    cursor: "커서",
    symbols: "기호",
    accents: "악센트",
    caps: "대문자",
    backspace: "지우기",
    clear: "비우기",
    no_match: "일치하는 항목 없음:",
    quote: ["“", "”"],
    months: MONTHS_CJK,
    settings: "설정",
    set_key: "키로 열기",
    set_key_detail: "이 창을 열고 닫는 키",
    set_pad: "컨트롤러로 열기",
    set_position: "알림 위치",
    set_position_detail: "달성 알림이 화면에 나타나는 곳",
    set_sound: "음량",
    set_sound_detail: "달성 소리의 크기. 맨 아래는 끔",
    set_lang: "언어",
    set_lang_detail: "이 창과 알림의 언어. '게임'은 게임과 같은 언어",
    lang_game: "게임",
    custom: "사용자 지정",
    custom_title: "사용자 지정 스타일",
    edit: "편집",
    set_layout: "알림 레이아웃",
    set_layout_detail: "모양과 배치",
    set_accent: "강조 색상",
    set_accent_detail: "막대, 테두리, 강조 표시",
    set_background: "배경",
    set_background_detail: "알림과 목록 아래의 색",
    set_effect: "효과",
    set_effect_detail: "반투명 또는 알림 주위의 빛",
    effects: ["없음", "반투명", "빛"],
    set_list_look: "목록도 이 색으로",
    set_list_look_detail: "도전 과제 목록도 이 스타일로",
    yes: "예",
    no: "아니요",
    default: "기본값",
    set_backup: "지금 백업",
    set_backup_detail: "플레이한 날마다 자동으로도 만들어지며 최근 5일분이 남습니다",
    set_restore: "복원",
    backup_none: "사본 없음",
    backed_up: "사본을 만들었습니다",
    press_again: "복원하려면 한 번 더 누르세요",
    restored: "복원됨",
    set_seconds: "알림 표시 시간",
    set_seconds_detail: "알림이 사라지기 전 화면에 머무는 시간(초)",
    secs: "초",
    set_theme: "알림 스타일",
    set_theme_detail: "도전 과제 달성 알림의 모양",
    themes: [
        "오리지널",
        "Xbox 스타일",
        "PlayStation 스타일",
        "미니멀",
        "유리",
    ],
    off: "끔",
    positions: [
        "오른쪽 위",
        "위, 가운데",
        "아래, 가운데",
        "오른쪽 아래",
        "왼쪽 위",
        "왼쪽 아래",
    ],
    press_key: "키를 누르세요 (Ctrl / Shift / Alt 조합 가능)...",
    hold_pad: "2~3개 버튼을 1초간 누르세요...",
    pad_cancel: "버튼 하나만 누르면 취소",
    key_taken: "문자, 숫자, 목록 키는 Ctrl, Shift, Alt와 함께 눌러야 합니다",
    change: "변경",
    back: "뒤로",
    cancel: "취소",
    grades: ["브론즈", "실버", "골드", "플래티넘"],
};

const ZH_HANS: Words = Words {
    unlocked: "成就已解锁！",
    page: "成就",
    unlocked_on: "解锁于",
    unlocked_section: "已解锁成就",
    locked_section: "未解锁成就",
    hidden_section: "隐藏成就",
    hidden_count: "隐藏成就：",
    hidden_detail: "这些成就的详情将在解锁后显示。",
    masked_name: "隐藏成就",
    masked_detail: "剧透：选择后只揭示这一项。",
    expand: "展开",
    show: "揭示",
    collapse: "收起",
    conceal: "隐藏",
    pad: "控制器按钮",
    see_all: "查看全部",
    choose: "选择",
    section_jump: "分区",
    page_jump: "滚动",
    close: "关闭",
    points: "分",
    kept: "仅保存在此电脑上。无账户，无网络。",
    nothing: "尚未解锁任何成就。",
    filters: ["全部", "已解锁", "未解锁"],
    find: "搜索",
    type_key: "输入",
    space: "空格",
    done: "完成",
    platinum: "白金！所有成就均已解锁",
    search_pad: "搜索",
    type_hint: "用键盘输入",
    cursor: "光标",
    symbols: "符号",
    accents: "重音",
    caps: "大写",
    backspace: "退格",
    clear: "清空",
    no_match: "没有匹配项：",
    quote: ["“", "”"],
    months: MONTHS_CJK,
    settings: "设置",
    set_key: "用按键打开",
    set_key_detail: "打开和关闭此窗口的按键",
    set_pad: "用控制器打开",
    set_position: "通知位置",
    set_position_detail: "成就通知在屏幕上出现的位置",
    set_sound: "音量",
    set_sound_detail: "成就音效的音量；调到最低即关闭",
    set_lang: "语言",
    set_lang_detail: "此窗口和通知的语言；“游戏”即与游戏相同",
    lang_game: "游戏",
    custom: "自定义",
    custom_title: "自定义样式",
    edit: "编辑",
    set_layout: "通知布局",
    set_layout_detail: "形状与排列",
    set_accent: "强调色",
    set_accent_detail: "进度条、描边和高亮",
    set_background: "背景",
    set_background_detail: "通知和列表下方的颜色",
    set_effect: "效果",
    set_effect_detail: "半透明，或通知周围的光晕",
    effects: ["无", "半透明", "光晕"],
    set_list_look: "列表也用这些颜色",
    set_list_look_detail: "成就列表也使用此样式",
    yes: "是",
    no: "否",
    default: "默认",
    set_backup: "立即备份",
    set_backup_detail: "每个游玩日也会自动创建；保留最近五天",
    set_restore: "恢复",
    backup_none: "暂无副本",
    backed_up: "已创建副本",
    press_again: "再按一次以恢复",
    restored: "已恢复",
    set_seconds: "通知显示时长",
    set_seconds_detail: "通知消失前在屏幕上停留的秒数",
    secs: " 秒",
    set_theme: "通知样式",
    set_theme_detail: "解锁成就时通知的外观",
    themes: ["原版", "Xbox 风格", "PlayStation 风格", "简约", "玻璃"],
    off: "关",
    positions: ["右上", "顶部居中", "底部居中", "右下", "左上", "左下"],
    press_key: "请按一个键（可配合 Ctrl / Shift / Alt）...",
    hold_pad: "按住 2-3 个按钮一秒...",
    pad_cancel: "只按一个按钮即取消",
    key_taken: "字母、数字和列表自身的按键须配合 Ctrl、Shift 或 Alt",
    change: "更改",
    back: "返回",
    cancel: "取消",
    grades: ["铜", "银", "金", "白金"],
};

const ZH_HANT: Words = Words {
    unlocked: "成就已解鎖！",
    page: "成就",
    unlocked_on: "解鎖於",
    unlocked_section: "已解鎖成就",
    locked_section: "未解鎖成就",
    hidden_section: "隱藏成就",
    hidden_count: "隱藏成就：",
    hidden_detail: "這些成就的詳細資訊將在解鎖後顯示。",
    masked_name: "隱藏成就",
    masked_detail: "劇透：選擇後只揭露這一項。",
    expand: "展開",
    show: "揭露",
    collapse: "收合",
    conceal: "隱藏",
    pad: "控制器按鈕",
    see_all: "查看全部",
    choose: "選擇",
    section_jump: "分區",
    page_jump: "捲動",
    close: "關閉",
    points: "分",
    kept: "僅儲存在這台電腦上。無帳號，無網路。",
    nothing: "尚未解鎖任何成就。",
    filters: ["全部", "已解鎖", "未解鎖"],
    find: "搜尋",
    type_key: "輸入",
    space: "空白鍵",
    done: "完成",
    platinum: "白金！所有成就皆已解鎖",
    search_pad: "搜尋",
    type_hint: "用鍵盤輸入",
    cursor: "游標",
    symbols: "符號",
    accents: "重音",
    caps: "大寫",
    backspace: "退格",
    clear: "清除",
    no_match: "沒有符合項目：",
    quote: ["「", "」"],
    months: MONTHS_CJK,
    settings: "設定",
    set_key: "用按鍵開啟",
    set_key_detail: "開啟和關閉此視窗的按鍵",
    set_pad: "用控制器開啟",
    set_position: "通知位置",
    set_position_detail: "成就通知在畫面上出現的位置",
    set_sound: "音量",
    set_sound_detail: "成就音效的音量；調到最低即關閉",
    set_lang: "語言",
    set_lang_detail: "此視窗和通知的語言；「遊戲」即與遊戲相同",
    lang_game: "遊戲",
    custom: "自訂",
    custom_title: "自訂樣式",
    edit: "編輯",
    set_layout: "通知版面",
    set_layout_detail: "形狀與排列",
    set_accent: "強調色",
    set_accent_detail: "進度條、描邊與醒目提示",
    set_background: "背景",
    set_background_detail: "通知與清單下方的顏色",
    set_effect: "效果",
    set_effect_detail: "半透明，或通知周圍的光暈",
    effects: ["無", "半透明", "光暈"],
    set_list_look: "清單也用這些顏色",
    set_list_look_detail: "成就清單也使用此樣式",
    yes: "是",
    no: "否",
    default: "預設",
    set_backup: "立即備份",
    set_backup_detail: "每個遊玩日也會自動建立；保留最近五天",
    set_restore: "還原",
    backup_none: "尚無副本",
    backed_up: "已建立副本",
    press_again: "再按一次以還原",
    restored: "已還原",
    set_seconds: "通知顯示時間",
    set_seconds_detail: "通知消失前在畫面上停留的秒數",
    secs: " 秒",
    set_theme: "通知樣式",
    set_theme_detail: "解鎖成就時通知的外觀",
    themes: ["原版", "Xbox 風格", "PlayStation 風格", "簡約", "玻璃"],
    off: "關",
    positions: ["右上", "頂部置中", "底部置中", "右下", "左上", "左下"],
    press_key: "請按一個鍵（可搭配 Ctrl / Shift / Alt）...",
    hold_pad: "按住 2-3 個按鈕一秒...",
    pad_cancel: "只按一個按鈕即取消",
    key_taken: "字母、數字與清單本身的按鍵須搭配 Ctrl、Shift 或 Alt",
    change: "變更",
    back: "返回",
    cancel: "取消",
    grades: ["銅", "銀", "金", "白金"],
};

const TR: Words = Words {
    unlocked: "Başarım açıldı!",
    page: "Başarımlar",
    unlocked_on: "Açıldı:",
    unlocked_section: "AÇILAN BAŞARIMLAR",
    locked_section: "KİLİTLİ BAŞARIMLAR",
    hidden_section: "GİZLİ BAŞARIMLAR",
    hidden_count: "Gizli başarımlar:",
    hidden_detail: "Bu başarımların ayrıntıları açıldıklarında gösterilecek.",
    masked_name: "Gizli başarım",
    masked_detail: "Spoiler: yalnızca bunu göstermek için seç.",
    expand: "genişlet",
    show: "göster",
    collapse: "daralt",
    conceal: "gizle",
    pad: "kumanda tuşu",
    see_all: "hepsini gör",
    choose: "seç",
    section_jump: "bölüm",
    page_jump: "kaydır",
    close: "kapat",
    points: "puan",
    kept: "Yalnızca bu bilgisayarda tutulur. Hesap yok, ağ yok.",
    nothing: "Henüz açılan bir başarım yok.",
    filters: ["Tümü", "Açılan", "Kilitli"],
    find: "ara",
    type_key: "yaz",
    space: "Boşluk",
    done: "Tamam",
    platinum: "Platin! Tüm başarımlar açıldı",
    search_pad: "Ara",
    type_hint: "klavyeden yaz",
    cursor: "İmleç",
    symbols: "Simgeler",
    accents: "Aksanlar",
    caps: "Büyük",
    backspace: "Sil",
    clear: "temizle",
    no_match: "Eşleşme yok:",
    quote: ["“", "”"],
    months: [
        "Oca", "Şub", "Mar", "Nis", "May", "Haz", "Tem", "Ağu", "Eyl", "Eki", "Kas", "Ara",
    ],
    settings: "Ayarlar",
    set_key: "Tuşla aç",
    set_key_detail: "Bu pencereyi açıp kapatan tuş",
    set_pad: "Kumandayla aç",
    set_position: "Bildirim konumu",
    set_position_detail: "Başarım bildiriminin ekranda çıktığı yer",
    set_sound: "Ses düzeyi",
    set_sound_detail: "Başarım sesinin seviyesi; en altta kapalı",
    set_lang: "Dil",
    set_lang_detail: "Bu pencerenin ve bildirimlerin dili; “Oyun”: oyundaki gibi",
    lang_game: "Oyun",
    custom: "Özel",
    custom_title: "Özel stil",
    edit: "Düzenle",
    set_layout: "Bildirim düzeni",
    set_layout_detail: "Biçimi ve öğelerin yeri",
    set_accent: "Vurgu rengi",
    set_accent_detail: "Çubuklar, kenarlar ve vurgular",
    set_background: "Arka plan",
    set_background_detail: "Bildirimlerin ve listenin altındaki renkler",
    set_effect: "Efekt",
    set_effect_detail: "Saydamlık ya da bildirimin çevresinde parıltı",
    effects: ["Yok", "Saydam", "Parıltı"],
    set_list_look: "Liste de bu renklerde",
    set_list_look_detail: "Başarım listesi de bu stilde",
    yes: "Evet",
    no: "Hayır",
    default: "Varsayılan",
    set_backup: "Şimdi yedekle",
    set_backup_detail: "Oynadığın her gün kendiliğinden de yapılır; son beş gün kalır",
    set_restore: "Geri yükle",
    backup_none: "Henüz kopya yok",
    backed_up: "Kopya alındı",
    press_again: "Geri yüklemek için tekrar bas",
    restored: "Geri yüklendi",
    set_seconds: "Bildirim süresi",
    set_seconds_detail: "Bir bildirimin kaybolmadan önce kaç saniye kaldığı",
    secs: " sn",
    set_theme: "Bildirim stili",
    set_theme_detail: "Açılan bir başarımın bildiriminin görünümü",
    themes: ["Orijinal", "Xbox tarzı", "PlayStation tarzı", "Sade", "Cam"],
    off: "Kapalı",
    positions: [
        "Sağ üst",
        "Üst, orta",
        "Alt, orta",
        "Sağ alt",
        "Sol üst",
        "Sol alt",
    ],
    press_key: "Bir tuşa bas, istersen Ctrl / Shift / Alt ile...",
    hold_pad: "2-3 tuşu bir saniye basılı tut...",
    pad_cancel: "Tek tuş iptal eder",
    key_taken: "Harfler, rakamlar ve listenin tuşları yalnızca Ctrl, Shift veya Alt ile",
    change: "değiştir",
    back: "geri",
    cancel: "iptal",
    grades: ["Bronz", "Gümüş", "Altın", "Platin"],
};

fn words(lang: Lang) -> &'static Words {
    match lang {
        Lang::En => &EN,
        Lang::Pl => &PL,
        Lang::De => &DE,
        Lang::Fr => &FR,
        Lang::It => &IT,
        Lang::Es => &ES,
        Lang::Pt => &PT,
        Lang::Ru => &RU,
        Lang::Ja => &JA,
        Lang::Ko => &KO,
        Lang::ZhHans => &ZH_HANS,
        Lang::ZhHant => &ZH_HANT,
        Lang::Tr => &TR,
        Lang::Uk => &UK,
        Lang::File(i) => lang_file::of(i).map_or(&EN, |l| &l.words),
    }
}

/// The Polish word for `n` achievements.
fn achievements_pl(n: usize) -> &'static str {
    if n == 1 {
        "osiągnięcie"
    } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
        "osiągnięcia"
    } else {
        "osiągnięć"
    }
}

/// The Russian word for `n` achievements.
fn achievements_ru(n: usize) -> &'static str {
    if n % 10 == 1 && n % 100 != 11 {
        "достижение"
    } else if (2..=4).contains(&(n % 10)) && !(12..=14).contains(&(n % 100)) {
        "достижения"
    } else {
        "достижений"
    }
}

/// The Ukrainian word for `n` achievements.
fn achievements_uk(n: usize) -> &'static str {
    if (1..=4).contains(&(n % 10)) && !(11..=14).contains(&(n % 100)) {
        "досягнення"
    } else {
        "досягнень"
    }
}

/// "N achievements credited!", a notice's heading.
fn credited(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En => format!("{n} achievements credited!"),
        Lang::Pl => format!("Zaliczono {n} {}!", achievements_pl(n)),
        Lang::De => format!("{n} Erfolge gutgeschrieben!"),
        Lang::Fr => format!("{n} succès validés !"),
        Lang::It => format!("{n} obiettivi accreditati!"),
        Lang::Es => format!("¡{n} logros acreditados!"),
        Lang::Pt => format!("{n} conquistas creditadas!"),
        Lang::Ru => format!("Засчитано {n} {}!", achievements_ru(n)),
        Lang::Ja => format!("{n}件の実績を獲得しました！"),
        Lang::Ko => format!("도전 과제 {n}개 달성!"),
        Lang::ZhHans => format!("已获得 {n} 项成就！"),
        Lang::ZhHant => format!("已獲得 {n} 項成就！"),
        Lang::Tr => format!("{n} başarım kazanıldı!"),
        Lang::Uk => format!("Зараховано {n} {}!", achievements_uk(n)),
        Lang::File(i) => match lang_file::of(i) {
            Some(own) => own.credited.replace("{}", &n.to_string()),
            None => credited(Lang::En, n),
        },
    }
}

/// "N more without a name", the card for those the user has not named.
fn unnamed_rest(lang: Lang, n: usize) -> String {
    match lang {
        Lang::En => format!("{n} more locked, not named"),
        Lang::Pl => format!("Pozostałe zablokowane bez nazwy: {n}"),
        Lang::De => format!("Weitere {n} gesperrt, ohne Namen"),
        Lang::Fr => format!("{n} autres verrouillés, sans nom"),
        Lang::It => format!("Altri {n} bloccati, senza nome"),
        Lang::Es => format!("{n} más bloqueados, sin nombre"),
        Lang::Pt => format!("Mais {n} bloqueadas, sem nome"),
        Lang::Ru => format!("Ещё заблокировано без названия: {n}"),
        Lang::Ja => format!("名前のない未解除の実績: あと{n}件"),
        Lang::Ko => format!("이름 없는 잠긴 도전 과제 {n}개 더"),
        Lang::ZhHans => format!("另有 {n} 项未解锁，无名称"),
        Lang::ZhHant => format!("另有 {n} 項未解鎖，無名稱"),
        Lang::Tr => format!("{n} kilitli başarım daha, adsız"),
        Lang::Uk => format!("Ще заблоковано без назви: {n}"),
        Lang::File(i) => match lang_file::of(i) {
            Some(own) => own.unnamed.replace("{}", &n.to_string()),
            None => unnamed_rest(Lang::En, n),
        },
    }
}

/// The count: "12/55 (22%)", or "12" with no total. The percentage is
/// rounded, but never 100 before all are unlocked.
pub(crate) fn count_text(done: usize, total: u32) -> String {
    if total == 0 {
        return format!("{done}");
    }
    format!("{done}/{total} ({}%)", percent_of_total(done, total))
}

fn percent_of_total(done: usize, total: u32) -> usize {
    let (done, total) = (done.min(total as usize), (total as usize).max(1));
    let percent = (done * 200 + total) / (2 * total);
    if done < total {
        percent.min(99)
    } else {
        percent
    }
}

/// The days since 1970-01-01 of a civil date (Howard Hinnant's
/// `days_from_civil`).
fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * (if m > 2 { m - 3 } else { m + 9 }) + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// The civil date of a day since 1970-01-01 (Hinnant's `civil_from_days`).
fn civil_from_days(days: i64) -> (i64, i64, i64) {
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

/// The local time's offset from UTC now, in seconds.
#[cfg(not(windows))]
fn local_offset() -> i64 {
    unix::local_now().1
}

/// The local time's offset from UTC now, in seconds.
#[cfg(windows)]
fn local_offset() -> i64 {
    use windows_sys::Win32::Foundation::SYSTEMTIME;
    use windows_sys::Win32::System::SystemInformation::{GetLocalTime, GetSystemTime};
    let secs = |t: &SYSTEMTIME| {
        days_from_civil(i64::from(t.wYear), i64::from(t.wMonth), i64::from(t.wDay)) * 86_400
            + i64::from(t.wHour) * 3600
            + i64::from(t.wMinute) * 60
            + i64::from(t.wSecond)
    };
    // SAFETY: plain out-parameters.
    let (local, utc) = unsafe {
        let mut local = std::mem::zeroed::<SYSTEMTIME>();
        let mut utc = std::mem::zeroed::<SYSTEMTIME>();
        GetLocalTime(&mut local);
        GetSystemTime(&mut utc);
        (local, utc)
    };
    // To the quarter hour, so that a second ticking between the calls is lost.
    ((secs(&local) - secs(&utc)) as f64 / 900.0).round() as i64 * 900
}

/// A Unix time as a date and time at `offset` seconds from UTC, as Steam
/// writes it: "11 gru 2026, 10:51".
fn when_text(secs: u64, offset: i64, lang: Lang) -> String {
    let local = secs as i64 + offset;
    let (y, m, d) = civil_from_days(local.div_euclid(86_400));
    let minutes = local.rem_euclid(86_400) / 60;
    let month = words(lang).months[(m - 1) as usize];
    let (hh, mm) = (minutes / 60, minutes % 60);
    match lang {
        Lang::Ja | Lang::ZhHans | Lang::ZhHant => format!("{y}年{m}月{d}日 {hh:02}:{mm:02}"),
        Lang::Ko => format!("{y}년 {m}월 {d}일 {hh:02}:{mm:02}"),
        Lang::De => format!("{d}. {month} {y}, {hh:02}:{mm:02}"),
        _ => format!("{d} {month} {y}, {hh:02}:{mm:02}"),
    }
}

/// Progress as a count of `goal` worked out from the percentage
/// ("59/100"; "~148/250" where a percent is more than one), or the
/// percentage.
fn progress_text(percent: u8, goal: Option<u32>) -> String {
    match goal {
        Some(goal) => {
            let count = (u32::from(percent) * goal + 50) / 100;
            if goal > 100 {
                format!("~{count}/{goal}")
            } else {
                format!("{count}/{goal}")
            }
        }
        None => format!("{percent}%"),
    }
}

/// What opens the page, for the hints: "F4 / pad button".
fn opener(config: &Config) -> String {
    let w = words(config.lang);
    let key = config.key.map(|k| key_text(k, config.key_mods));
    let pad = match config.pad_open {
        PadOpen::Off => None,
        PadOpen::Guide => Some(w.pad.to_owned()),
        PadOpen::Combo(bits) => Some(combo_text(bits)),
    };
    match (key, pad) {
        (Some(k), Some(p)) => format!("{k} / {p}"),
        (Some(k), None) => k,
        (None, Some(p)) => p,
        (None, None) => String::new(),
    }
}

// ------------------------------------------------------------ the look

/// A look's colours, for the page and the notices: the theme's
/// (`NoticeTheme::palette`), or a theme file's (`themes\\<name>.ini`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Palette {
    pill: paint::Rgb,
    pill_edge: paint::Rgb,
    badge: paint::Rgb,
    white: paint::Rgb,
    muted: paint::Rgb,
    subtle: paint::Rgb,
    page: paint::Rgb,
    card: paint::Rgb,
    card_done: paint::Rgb,
    tile: paint::Rgb,
    track: paint::Rgb,
    name_locked: paint::Rgb,
    /// In place of the default accent (an accent set in the settings
    /// stays).
    accent: Option<paint::Rgb>,
}

impl Palette {
    /// A colour by its name in a theme file.
    fn named(&mut self, name: &str) -> Option<&mut paint::Rgb> {
        Some(match name {
            "pill" => &mut self.pill,
            "pill_edge" => &mut self.pill_edge,
            "badge" => &mut self.badge,
            "text" => &mut self.white,
            "muted" => &mut self.muted,
            "subtle" => &mut self.subtle,
            "page" | "background" => &mut self.page,
            "card" => &mut self.card,
            "card_done" => &mut self.card_done,
            "tile" => &mut self.tile,
            "track" => &mut self.track,
            "name_locked" => &mut self.name_locked,
            _ => return None,
        })
    }
}

const OWN_LOOK: Palette = Palette {
    pill: [0x24, 0x24, 0x28],
    pill_edge: [0x3c, 0x3c, 0x42],
    badge: [0x32, 0x32, 0x37],
    white: [0xf4, 0xf4, 0xf6],
    muted: [0xa8, 0xa8, 0xb0],
    subtle: [0x72, 0x72, 0x7a],
    page: [0x15, 0x15, 0x18],
    card: [0x20, 0x20, 0x24],
    card_done: [0x27, 0x29, 0x2c],
    tile: [0x2e, 0x2e, 0x33],
    track: [0x38, 0x38, 0x3e],
    name_locked: [0xdc, 0xdc, 0xe0],
    accent: None,
};

/// Graphite, near black, a green accent.
const XBOX_LOOK: Palette = Palette {
    pill: [0x22, 0x22, 0x22],
    pill_edge: [0x3a, 0x3a, 0x3a],
    badge: [0x30, 0x30, 0x30],
    white: [0xf5, 0xf5, 0xf5],
    muted: [0xa6, 0xa6, 0xa6],
    subtle: [0x70, 0x70, 0x70],
    page: [0x10, 0x10, 0x10],
    card: [0x1d, 0x1d, 0x1d],
    card_done: [0x22, 0x26, 0x22],
    tile: [0x2a, 0x2a, 0x2a],
    track: [0x35, 0x35, 0x35],
    name_locked: [0xdc, 0xdc, 0xdc],
    accent: Some(GREEN),
};

/// Midnight blue, a blue accent.
const PLAYSTATION_LOOK: Palette = Palette {
    pill: [0x16, 0x22, 0x3c],
    pill_edge: [0x2c, 0x3d, 0x62],
    badge: [0x22, 0x31, 0x52],
    white: [0xf2, 0xf5, 0xfb],
    muted: [0xa6, 0xb3, 0xcd],
    subtle: [0x6a, 0x78, 0x96],
    page: [0x0b, 0x12, 0x24],
    card: [0x13, 0x1d, 0x35],
    card_done: [0x17, 0x25, 0x43],
    tile: [0x1d, 0x2a, 0x48],
    track: [0x27, 0x36, 0x59],
    name_locked: [0xd8, 0xdf, 0xec],
    accent: Some([0x3f, 0x8c, 0xff]),
};

/// Flat and dark, a white accent.
const MINIMAL_LOOK: Palette = Palette {
    pill: [0x1a, 0x1a, 0x1a],
    pill_edge: [0x30, 0x30, 0x30],
    badge: [0x26, 0x26, 0x26],
    white: [0xee, 0xee, 0xee],
    muted: [0x9c, 0x9c, 0x9c],
    subtle: [0x66, 0x66, 0x66],
    page: [0x0d, 0x0d, 0x0d],
    card: [0x15, 0x15, 0x15],
    card_done: [0x19, 0x19, 0x19],
    tile: [0x1f, 0x1f, 0x1f],
    track: [0x2b, 0x2b, 0x2b],
    name_locked: [0xd4, 0xd4, 0xd4],
    accent: Some([0xe6, 0xe6, 0xe6]),
};

/// Cool and blue-grey, as if under glass.
const GLASS_LOOK: Palette = Palette {
    pill: [0x20, 0x28, 0x2e],
    pill_edge: [0x3a, 0x46, 0x50],
    badge: [0x2c, 0x36, 0x3e],
    white: [0xf4, 0xf8, 0xfa],
    muted: [0xa6, 0xb4, 0xbe],
    subtle: [0x6e, 0x7c, 0x88],
    page: [0x12, 0x17, 0x1b],
    card: [0x1c, 0x23, 0x29],
    card_done: [0x20, 0x2b, 0x2e],
    tile: [0x27, 0x30, 0x37],
    track: [0x33, 0x3e, 0x47],
    name_locked: [0xdc, 0xe4, 0xea],
    accent: None,
};

/// The accent the settings start with: "the look's own", which is this one
/// where a look has none. (A shade off `VIOLET`, which is one that was chosen.)
const DEFAULT_ACCENT: paint::Rgb = [0x9b, 0x6b, 0xfe];
const VIOLET: paint::Rgb = [0x9b, 0x6b, 0xff];
/// What the settings started with up to 4.2.0: every file of those has it,
/// where nobody chose a colour.
const GREEN: paint::Rgb = [0x6b, 0xbf, 0x3a];

thread_local! {
    /// The look being painted (`use_look`).
    static LOOK: std::cell::Cell<Palette> = const { std::cell::Cell::new(OWN_LOOK) };
}

/// The colours of what is being painted.
fn pal() -> Palette {
    LOOK.with(std::cell::Cell::get)
}

/// Paints in `config`'s look from now on (on this thread).
fn use_look(config: &Config) {
    LOOK.with(|l| l.set(look_of(config)));
    gui::wear(IconTheme::Usual);
}

/// The same for the cards over the game that are not notices: in the icons'
/// theme, if one is on.
fn use_card_look(config: &Config) {
    if config.icon_theme == IconTheme::Usual {
        use_look(config);
    } else {
        use_list_look(config);
    }
}

/// `config`'s look: the custom style's, its theme file's, else its theme's.
fn look_of(config: &Config) -> Palette {
    if config.custom {
        let (_, base) =
            BACKGROUNDS[usize::from(config.custom_background).min(BACKGROUNDS.len() - 1)];
        return Palette {
            accent: Some(config.custom_accent),
            ..base
        };
    }
    config
        .custom_theme
        .as_deref()
        .and_then(theme_file)
        .map_or_else(|| config.theme.palette(), |(_, look)| look)
}

/// The list's look: the notices', unless the custom style keeps the list
/// as it is.
fn list_look_of(config: &Config) -> Palette {
    if config.custom && !config.custom_list {
        OWN_LOOK
    } else {
        look_of(config)
    }
}

/// Paints the list in `config`'s look from now on (on this thread).
fn use_list_look(config: &Config) {
    gui::wear(config.icon_theme);
    pattern::use_pattern(config.pattern);
    if let Some(look) = gui::palette(config.icon_theme) {
        LOOK.with(|l| l.set(look));
        return;
    }
    let mut look = list_look_of(config);
    if config.pattern != pattern::Pattern::NONE {
        // (The faintest words are read on a pattern too.)
        look.subtle = paint::mix(look.subtle, look.white, 0.3);
    }
    LOOK.with(|l| l.set(look));
}

/// The custom style's backgrounds, by name in `achievements.ini`.
const BACKGROUNDS: [(&str, Palette); 6] = [
    ("graphite", OWN_LOOK),
    ("black", MINIMAL_LOOK),
    ("navy", PLAYSTATION_LOOK),
    (
        "plum",
        Palette {
            pill: [0x2a, 0x1c, 0x30],
            pill_edge: [0x48, 0x34, 0x52],
            badge: [0x38, 0x27, 0x40],
            white: [0xf8, 0xf2, 0xfb],
            muted: [0xbc, 0xaa, 0xc6],
            subtle: [0x80, 0x6c, 0x8c],
            page: [0x17, 0x0f, 0x1b],
            card: [0x23, 0x18, 0x29],
            card_done: [0x2a, 0x1d, 0x31],
            tile: [0x31, 0x23, 0x39],
            track: [0x3d, 0x2d, 0x47],
            name_locked: [0xe6, 0xdc, 0xec],
            accent: None,
        },
    ),
    (
        "forest",
        Palette {
            pill: [0x1a, 0x28, 0x20],
            pill_edge: [0x30, 0x46, 0x38],
            badge: [0x24, 0x36, 0x2b],
            white: [0xf2, 0xf8, 0xf3],
            muted: [0xa8, 0xbe, 0xae],
            subtle: [0x6c, 0x84, 0x72],
            page: [0x0d, 0x16, 0x10],
            card: [0x16, 0x22, 0x1a],
            card_done: [0x1a, 0x2a, 0x1f],
            tile: [0x20, 0x30, 0x25],
            track: [0x2a, 0x3d, 0x30],
            name_locked: [0xdc, 0xe8, 0xdf],
            accent: None,
        },
    ),
    (
        "wine",
        Palette {
            pill: [0x30, 0x18, 0x1c],
            pill_edge: [0x52, 0x2e, 0x34],
            badge: [0x40, 0x22, 0x28],
            white: [0xfb, 0xf2, 0xf3],
            muted: [0xc8, 0xa8, 0xad],
            subtle: [0x8c, 0x6a, 0x70],
            page: [0x1b, 0x0c, 0x0f],
            card: [0x29, 0x15, 0x19],
            card_done: [0x31, 0x19, 0x1e],
            tile: [0x39, 0x1f, 0x24],
            track: [0x47, 0x29, 0x2f],
            name_locked: [0xec, 0xdc, 0xde],
            accent: None,
        },
    ),
];

/// The custom style's accents to step through (any `#rrggbb` in the
/// settings works too).
const ACCENT_CHOICES: [paint::Rgb; 10] = [
    VIOLET,
    [0x3f, 0x8c, 0xff],
    [0x2e, 0xc4, 0xc4],
    GREEN,
    [0xff, 0x5c, 0xa8],
    [0xf0, 0x4c, 0x3e],
    [0xff, 0x8a, 0x2a],
    [0xf5, 0xc5, 0x18],
    [0xc6, 0xd8, 0xee],
    [0xe6, 0xe6, 0xe6],
];

/// The custom style's effects, by `Config::custom_effect`.
const EFFECT_NAMES: [&str; 3] = ["none", "see-through", "glow"];

/// How opaque a notice is, 0 to 255 (the custom style's see-through).
pub fn notice_alpha() -> u8 {
    let c = config();
    if c.custom && c.custom_effect == 1 {
        210
    } else {
        255
    }
}

/// The accent of all that is not a notice: the icons' theme's, if one is on
/// (one set in the settings stays, as dark or light as it is read there).
fn accent_of(config: &Config) -> paint::Rgb {
    match gui::palette(config.icon_theme) {
        Some(look) if config.accent == DEFAULT_ACCENT => look.accent.unwrap_or(config.accent),
        Some(look) => gui::read_in(&look, config.accent),
        None => notice_accent(config),
    }
}

/// The accent: the look's, unless the settings set one.
fn notice_accent(config: &Config) -> paint::Rgb {
    if config.accent == DEFAULT_ACCENT {
        pal().accent.unwrap_or(config.accent)
    } else {
        config.accent
    }
}

/// The folder of the theme files, beside the settings.
const THEMES_DIR: &str = "themes";

/// A colour as a theme file or the settings write it: `#rrggbb`.
fn hex_colour(value: &str) -> Option<paint::Rgb> {
    let hex = value.trim().trim_start_matches('#');
    (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
        .map(paint::rgb)
}

/// A theme file's text: its notice's style (`base`, else Own) and its
/// look, the base's colours with the file's in their place.
fn parse_theme(text: &str) -> (NoticeTheme, Palette) {
    let lines: Vec<(String, &str)> = text
        .trim_start_matches('\u{FEFF}')
        .lines()
        .filter_map(|l| {
            let l = l.trim();
            if l.is_empty() || l.starts_with([';', '#', '[']) {
                return None;
            }
            let (k, v) = l.split_once('=')?;
            Some((
                k.trim().to_ascii_lowercase(),
                v.split(';').next().unwrap_or("").trim(),
            ))
        })
        .collect();
    let base = lines
        .iter()
        .find(|(k, _)| k == "base")
        .and_then(|(_, v)| NoticeTheme::parse(v))
        .unwrap_or(NoticeTheme::Own);
    let mut look = base.palette();
    for (key, value) in &lines {
        let Some(rgb) = hex_colour(value) else {
            continue;
        };
        if key == "accent" {
            look.accent = Some(rgb);
        } else if let Some(slot) = look.named(key) {
            *slot = rgb;
        }
    }
    (base, look)
}

/// The theme file `name` (`themes\\<name>.ini`), read, if there is one.
fn theme_file(name: &str) -> Option<(NoticeTheme, Palette)> {
    let path = path_of(&format!("{THEMES_DIR}\\{name}.ini"))?;
    let bytes = std::fs::read(path).ok()?;
    Some(parse_theme(&decode(&bytes)))
}

/// The theme files' names, in order.
fn theme_files() -> Vec<String> {
    let Some(dir) = path_of(THEMES_DIR) else {
        return Vec::new();
    };
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let ini = path
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("ini"));
            ini.then(|| path.file_stem()?.to_str().map(str::to_owned))
                .flatten()
        })
        .filter(|n| NoticeTheme::parse(n).is_none())
        .collect();
    names.sort_by_key(|n| n.to_lowercase());
    names
}

/// A theme file to start from, written once beside the settings.
const THEME_EXAMPLE: &str = "\
; A look of your own for Local-Interactive: copy this file to a new name
; in this folder, change the colours, and pick it in the game's settings
; (the gear, Notice style). Changes show the next time the list or a
; notice is painted. Colours are #rrggbb; a line left out keeps the base's.
; base: the notices' style and the colours to start from:
; own, xbox, playstation, minimal or glass.
base = playstation
accent = #ff7a45
page = #1a1020
card = #261a2e
card_done = #2e2036
tile = #33243c
track = #402e4a
text = #fbf4ff
muted = #c0aecb
subtle = #84718f
name_locked = #e8dcef
pill = #241a2c
pill_edge = #46345a
badge = #33243c
";

/// The scale of a picture for an output `h` high: 1 at 1080 rows.
fn scale(h: u32) -> f32 {
    (h as f32 / 1080.0).max(0.6)
}

/// The same of what shows over the game: as large as its own texts are.
fn over_scale(h: u32) -> f32 {
    scale(h) * sizes::sizes().over()
}

/// The same of the page, which the player has a size of its own for: no
/// larger than it has room for (a monitor on its side is narrow).
fn page_scale(w: u32, h: u32, own: u8) -> f32 {
    let k = scale(h) * sizes::of_the_page(own, sizes::sizes().over());
    k.min(w as f32 / ROOMY).min(h as f32 / LEAST.1)
}

/// So wide at least a screen is, in the page's units: on one on its side the
/// page would be too narrow for its words else.
const ROOMY: f32 = 800.0;
/// The least a page is wide and high, in its units.
const LEAST: (f32, f32) = (600.0, 400.0);

/// The mask of a rectangle with corners rounded by `r`, `w` x `h`.
fn rounded_mask(w: u32, h: u32, r: f32) -> Vec<bool> {
    let (fw, fh) = (w as f32, h as f32);
    let mut mask = vec![true; (w * h) as usize];
    // Only the corners have anything out of it.
    let bow = r.ceil().max(0.0) as u32;
    let near = |at: u32, end: u32| at < bow || at + bow >= end;
    for y in (0..h).filter(|&y| near(y, h)) {
        for x in (0..w).filter(|&x| near(x, w)) {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            mask[(y * w + x) as usize] =
                paint::rounded_distance(0.0, 0.0, fw, fh, r, px, py) <= 0.0;
        }
    }
    mask
}

// ------------------------------------------------------------ the notice

/// What a notice is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Notice {
    One(u32),
    Many(usize),
    /// A line of the checklist went up.
    Line(Box<checklist::Rose>),
    /// That the mod can take photos of what the player finds: told once.
    Photos,
}

/// What a notice shows, gathered when it is made.
#[derive(Clone)]
struct NoticeData {
    notice: Notice,
    config: Config,
    done: usize,
    entry: Option<Entry>,
    /// The achievement's picture, from the icons' folder.
    icon: Option<Arc<paint::Icon>>,
    /// The last one: every achievement is unlocked now.
    platinum: bool,
}

/// The platinum notice's colour.
const PLATINUM: paint::Rgb = [0xc6, 0xd8, 0xee];

/// The notice, as a console's: a dark card with the achievement's picture
/// (or a trophy), a caption with the count, the achievement's name, and
/// its points beside a bar of how many are unlocked.
/// How round the notice's corners are, at 1080 rows.
const NOTICE_RADIUS: f32 = 24.0;

/// How a notice looks (`popup_theme`). Each is the mod's own drawing; the
/// console-like ones only follow the general layout of such pop-ups.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum NoticeTheme {
    /// A tile, a caption with the count, the name, the points and a bar.
    Own,
    /// A dark pill with a round badge at its left, a small caption and
    /// "points – name" under it.
    Xbox,
    /// A compact dark banner with a cup coloured by the points' grade
    /// (bronze, silver, gold; platinum for the last one).
    PlayStation,
    /// Two lines of text beside a thin accent bar.
    Minimal,
    /// A tinted card with a sheen, and a ring of how many are unlocked
    /// around a round badge.
    Glass,
}

impl NoticeTheme {
    const ALL: [NoticeTheme; 5] = [
        NoticeTheme::Own,
        NoticeTheme::Xbox,
        NoticeTheme::PlayStation,
        NoticeTheme::Minimal,
        NoticeTheme::Glass,
    ];

    /// Its name in `achievements.ini`.
    fn name(self) -> &'static str {
        match self {
            NoticeTheme::Own => "own",
            NoticeTheme::Xbox => "xbox",
            NoticeTheme::PlayStation => "playstation",
            NoticeTheme::Minimal => "minimal",
            NoticeTheme::Glass => "glass",
        }
    }

    fn parse(value: &str) -> Option<NoticeTheme> {
        Some(match value.to_ascii_lowercase().as_str() {
            "own" | "default" => NoticeTheme::Own,
            "xbox" => NoticeTheme::Xbox,
            "playstation" | "ps" => NoticeTheme::PlayStation,
            "minimal" => NoticeTheme::Minimal,
            "glass" => NoticeTheme::Glass,
            _ => return None,
        })
    }

    /// A short name, for the previews' files.
    #[cfg(test)]
    fn short(self) -> &'static str {
        match self {
            NoticeTheme::Own => "own",
            NoticeTheme::Xbox => "xbox",
            NoticeTheme::PlayStation => "ps",
            NoticeTheme::Minimal => "minimal",
            NoticeTheme::Glass => "glass",
        }
    }

    /// The colours of its notices and of the page.
    fn palette(self) -> Palette {
        match self {
            NoticeTheme::Own => OWN_LOOK,
            NoticeTheme::Xbox => XBOX_LOOK,
            NoticeTheme::PlayStation => PLAYSTATION_LOOK,
            NoticeTheme::Minimal => MINIMAL_LOOK,
            NoticeTheme::Glass => GLASS_LOOK,
        }
    }

    /// A notice's height and how round its corners are, at scale `k`.
    fn shape(self, k: f32) -> (f32, f32) {
        let px = |v: f32| (v * k).round();
        match self {
            NoticeTheme::Own => (px(100.0), NOTICE_RADIUS * k),
            NoticeTheme::Xbox => (px(88.0), px(88.0) / 2.0),
            NoticeTheme::PlayStation => (px(90.0), 10.0 * k),
            NoticeTheme::Minimal => (px(72.0), 14.0 * k),
            NoticeTheme::Glass => (px(100.0), 28.0 * k),
        }
    }
}

/// A trophy's grade, by its points (the platinum: the last one).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Grade {
    Bronze,
    Silver,
    Gold,
    Platinum,
}

impl Grade {
    fn of(points: Option<u32>, platinum: bool) -> Grade {
        match points.unwrap_or(0) {
            _ if platinum => Grade::Platinum,
            75.. => Grade::Gold,
            25.. => Grade::Silver,
            _ => Grade::Bronze,
        }
    }

    fn colour(self) -> paint::Rgb {
        match self {
            Grade::Bronze => [0xcd, 0x8c, 0x5c],
            Grade::Silver => [0xbc, 0xc0, 0xc8],
            Grade::Gold => [0xe8, 0xc2, 0x52],
            Grade::Platinum => [0x9e, 0xc8, 0xf4],
        }
    }
}

/// What a notice says, whatever its look.
struct NoticeText {
    caption: String,
    name: String,
    points: Option<u32>,
    /// The points if there are some (not 0), for the looks that leave out
    /// "0 pts".
    some_points: Option<u32>,
    /// "12/55 (22%)".
    count: String,
}

fn notice_text(n: &NoticeData) -> NoticeText {
    let w = words(n.config.lang);
    let (caption, name, points) = match &n.notice {
        Notice::One(id) => {
            let entry = n.entry.clone().unwrap_or_default();
            let name = if entry.name.is_empty() {
                format!("#{id}")
            } else {
                entry.name
            };
            (w.unlocked.to_owned(), name, entry.points)
        }
        Notice::Many(count) => (
            credited(n.config.lang, *count),
            format!("{}: {}", opener(&n.config), w.see_all),
            None,
        ),
        Notice::Line(r) => (
            checklist::word(n.config.lang, "@n_done").to_owned(),
            checklist::word(n.config.lang, r.key).to_owned(),
            None,
        ),
        Notice::Photos => {
            let (name, about) = checklist::text(n.config.lang, "@photo_hint");
            (about.to_owned(), name.to_owned(), None)
        }
    };
    NoticeText {
        caption: if n.platinum {
            w.platinum.to_owned()
        } else {
            caption
        },
        name,
        points,
        some_points: points.filter(|&p| p > 0),
        count: count_text(n.done, n.config.total),
    }
}

/// The part of all achievements unlocked (0 with no total).
fn notice_part(n: &NoticeData) -> f32 {
    if n.config.total == 0 {
        return 0.0;
    }
    n.done.min(n.config.total as usize) as f32 / n.config.total as f32
}

/// A notice's card, `width` x `height`: `body` inside a thin `edge`.
fn notice_card(
    width: f32,
    height: f32,
    radius: f32,
    k: f32,
    edge: paint::Rgb,
    body: paint::Rgb,
) -> Option<paint::Canvas> {
    let mut c = paint::Canvas::new(width as u32, height as u32)?;
    c.fill(edge);
    c.rounded(
        1.5 * k,
        1.5 * k,
        width - 1.5 * k,
        height - 1.5 * k,
        radius - 1.5 * k,
        body,
    );
    Some(c)
}

/// Where text in `f` starts so that its capitals' middle is at `cy`.
fn caps_top(cy: f32, f: paint::Font) -> f32 {
    cy - 0.548 * f.1 as f32
}

/// Where text in `f` starts so that its small letters' middle is at `cy`.
pub(crate) fn small_top(cy: f32, f: paint::Font) -> f32 {
    cy - 0.623 * f.1 as f32
}

/// A round badge of radius `r` at `(cx, cy)`: the achievement's picture,
/// else on `fill` a count (several at once) or a trophy in `mark`.
#[allow(clippy::too_many_arguments)]
fn round_badge(
    c: &mut paint::Canvas,
    (cx, cy): (f32, f32),
    r: f32,
    icon: Option<&paint::Icon>,
    many: Option<usize>,
    fill: paint::Rgb,
    mark: paint::Rgb,
) {
    if let (Some(icon), None) = (icon, many) {
        c.icon(cx - r, cy - r, 2.0 * r, r, icon, false);
        return;
    }
    c.disc(cx, cy, r, fill);
    match many {
        Some(count) => {
            let t = format!("+{count}");
            let mut f = paint::font(r * 0.95, 700);
            while c.width(&t, f) > r * 1.5 && f.1 > 8 {
                f.1 -= 1;
            }
            let tw = c.width(&t, f);
            c.text(cx - tw / 2.0, caps_top(cy, f), &t, f, mark);
        }
        None => c.trophy(cx, cy, r * 1.05, mark, fill),
    }
}

/// An arc `t` thick of radius `r` round `(cx, cy)`, from the top clockwise
/// over `part` of the circle, with round ends.
fn arc(c: &mut paint::Canvas, (cx, cy): (f32, f32), r: f32, t: f32, part: f32, rgb: paint::Rgb) {
    use std::f32::consts::TAU;
    let part = part.clamp(0.0, 1.0);
    if part <= 0.0 {
        return;
    }
    let end = part * TAU;
    let ends = [0.0, end].map(|a: f32| (cx + r * a.sin(), cy - r * a.cos()));
    c.shape(
        (cx - r - t, cy - r - t, cx + r + t, cy + r + t),
        rgb,
        |x, y| {
            let (dx, dy) = (x - cx, y - cy);
            if part >= 1.0 || dx.atan2(-dy).rem_euclid(TAU) <= end {
                ((dx * dx + dy * dy).sqrt() - r).abs() - t / 2.0
            } else {
                ends.iter()
                    .map(|&(px, py)| ((x - px).powi(2) + (y - py).powi(2)).sqrt() - t / 2.0)
                    .fold(f32::MAX, f32::min)
            }
        },
    );
}

/// The scale of a notice in a game `w` by `h`: over the game's, but one of
/// the checklist as large as chosen is no larger than there is room for,
/// whole too.
fn notice_scale(n: &NoticeData, (w, h): (u32, u32)) -> f32 {
    let k = over_scale(h);
    match &n.notice {
        Notice::Line(_) | Notice::Photos => {
            let own = LINE_PART * f32::from(n.config.line_size) / 100.0;
            let wide = w as f32 * 0.94 / (LINE_WIDE * own);
            k.min(wide).min(h as f32 * 0.4 / (WHOLE_HIGH * own))
        }
        _ => k,
    }
}

fn paint_notice(n: &NoticeData, w: u32, h: u32) -> Option<Image> {
    let k = notice_scale(n, (w, h));
    let (mut c, radius) = notice_canvas(n, k)?;
    let (cw, ch) = (c.w, c.h);
    // (In the usual look, which an achievement's always is, only round.)
    let mask = gui::mask(&mut c, radius, k);
    Some(Image {
        width: cw,
        height: ch,
        pixels: c.finish(),
        mask: Some(mask),
        alpha: None,
    })
}

/// A notice at scale `k`, and how round its corners are.
fn notice_canvas(n: &NoticeData, k: f32) -> Option<(paint::Canvas, f32)> {
    use_look(&n.config);
    if let Notice::Line(_) | Notice::Photos = &n.notice {
        // (The checklist's: in the look of the windows, as the cards are.)
        use_card_look(&n.config);
        let k = k * f32::from(n.config.line_size) / 100.0;
        let (_, radius) = n.config.theme.shape(k);
        let c = match &n.notice {
            Notice::Line(r) => notice_line(n, r, k, radius),
            _ => notice_photos(n, k, radius),
        };
        return Some((c?, radius));
    }
    let (height, radius) = n.config.theme.shape(k);
    let c = match n.config.theme {
        NoticeTheme::Own => notice_own(n, k, height, radius),
        NoticeTheme::Xbox => notice_xbox(n, k, height, radius),
        NoticeTheme::PlayStation => notice_playstation(n, k, height, radius),
        NoticeTheme::Minimal => notice_minimal(n, k, height, radius),
        NoticeTheme::Glass => notice_glass(n, k, height, radius),
    }?;
    let mut c = c;
    if n.config.custom && n.config.custom_effect == 2 {
        c.outline(radius, 2.5 * k, notice_accent(&n.config));
    }
    Some((c, radius))
}

/// A checklist notice's scale beside an achievement's (it comes often:
/// smaller), and at that scale how wide it is, and how high: of one more, and
/// of a line that is whole.
const LINE_PART: f32 = 0.86;
const LINE_WIDE: f32 = 520.0;
const LINE_HIGH: f32 = 134.0;
const WHOLE_HIGH: f32 = 232.0;

/// A line of the checklist went up: its name, a bar of how far it is with
/// "N more", and today's count beside the best day's. When the line is
/// whole, a larger card with a golden edge and a cup.
fn notice_line(n: &NoticeData, r: &checklist::Rose, k: f32, radius: f32) -> Option<paint::Canvas> {
    const GOLD: paint::Rgb = [0xe6, 0xcb, 0x72];
    const GOLD_DARK: paint::Rgb = [0x3a, 0x35, 0x2a];
    let lang = n.config.lang;
    let word = |key| checklist::word(lang, key);
    let accent = accent_of(&n.config);
    // (On a theme's ground the gold is as dark or light as it is read there.)
    let gold = gui::word(GOLD);
    let on_gold = if gui::worn() {
        gui::on(GOLD)
    } else {
        pal().pill
    };
    let k = LINE_PART * k;
    let caption_f = paint::font(16.0 * k, 400);
    let name_f = paint::font(23.0 * k, 600);
    let small_f = paint::font(15.0 * k, 600);
    let chip_f = paint::font(13.5 * k, 700);
    let name = checklist::word(lang, r.key);
    let count = format!(
        "{} / {}",
        checklist::grouped(r.have, lang),
        checklist::grouped(r.of, lang)
    );
    let chip = if r.best_now {
        word("@n_best").replacen("{}", &r.today.to_string(), 1)
    } else {
        word("@n_today")
            .replacen("{}", &r.today.to_string(), 1)
            .replacen("{}", &r.best.to_string(), 1)
    };
    let (chip_fg, chip_bg) = if r.best_now {
        (on_gold, GOLD)
    } else {
        (accent, pal().badge)
    };
    let pad = 18.0 * k;
    let width = (LINE_WIDE * k).round();
    let right = width - pad;
    let bar_t = 10.0 * k;
    let mut m = paint::Canvas::new(8, 8)?;
    let chip_w = m.width(&chip, chip_f) + 20.0 * k;
    let chip_h = 24.0 * k;
    if r.whole {
        // KOMPLET: a cup, the word, the name and count, a full golden bar,
        // how many lines are whole, and today's chip.
        let height = (WHOLE_HIGH * k).round();
        let mut c = gui::card(width, height, radius, k, GOLD, pal().pill)?;
        let mid = width / 2.0;
        c.disc(mid, pad + 24.0 * k, 24.0 * k, GOLD_DARK);
        c.trophy(mid, pad + 24.0 * k, 30.0 * k, GOLD, GOLD_DARK);
        let y = pad + 54.0 * k;
        let head = word("@n_whole");
        let hw = c.width(head, small_f);
        c.text(mid - hw / 2.0, y, head, small_f, gold);
        let title = c.fitted(&format!("{name} {count}"), name_f, width - 2.0 * pad);
        let tw = c.width(&title, name_f);
        c.text(mid - tw / 2.0, y + 22.0 * k, &title, name_f, pal().white);
        let by = y + 60.0 * k;
        c.rounded(pad, by, right, by + bar_t, bar_t / 2.0, GOLD);
        let lines = word("@n_lines")
            .replacen("{}", &r.lines.0.to_string(), 1)
            .replacen("{}", &r.lines.1.to_string(), 1);
        let lw = c.width(&lines, caption_f);
        c.text(
            mid - lw / 2.0,
            by + 18.0 * k,
            &lines,
            caption_f,
            pal().muted,
        );
        let cy = by + 46.0 * k;
        c.rounded(
            mid - chip_w / 2.0,
            cy,
            mid + chip_w / 2.0,
            cy + chip_h,
            chip_h / 2.0,
            chip_bg,
        );
        c.text(
            mid - chip_w / 2.0 + 10.0 * k,
            cy + 4.0 * k,
            &chip,
            chip_f,
            chip_fg,
        );
        return Some(c);
    }
    // One more: the caption and today's chip, the name and its count, the
    // bar, and how many are left.
    let height = (LINE_HIGH * k).round();
    let pad_y = 14.0 * k;
    let mut c = gui::card(width, height, radius, k, pal().pill_edge, pal().pill)?;
    c.text(pad, pad_y, word("@n_done"), caption_f, pal().muted);
    c.rounded(
        right - chip_w,
        pad_y - 2.0 * k,
        right,
        pad_y - 2.0 * k + chip_h,
        chip_h / 2.0,
        chip_bg,
    );
    c.text(
        right - chip_w + 10.0 * k,
        pad_y + 2.0 * k,
        &chip,
        chip_f,
        chip_fg,
    );
    let y = pad_y + 28.0 * k;
    let count_w = c.width(&count, small_f);
    let name = c.fitted(name, name_f, right - pad - count_w - 16.0 * k);
    c.text(pad, y, &name, name_f, pal().white);
    c.text_right(right, y + 6.0 * k, &count, small_f, accent);
    let by = y + 38.0 * k;
    c.rounded(pad, by, right, by + bar_t, bar_t / 2.0, pal().track);
    let part = (r.have as f32 / r.of.max(1) as f32).clamp(0.0, 1.0);
    let fill = ((right - pad) * part).max(bar_t);
    c.rounded(pad, by, pad + fill, by + bar_t, bar_t / 2.0, accent);
    let left = word("@n_left").replacen("{}", &r.of.saturating_sub(r.have).to_string(), 1);
    c.text(pad, by + 16.0 * k, &left, small_f, accent);
    Some(c)
}

/// That there can be photos of the player's own: what they are, that they
/// stay here and a copy can be sent, and where they are turned on.
fn notice_photos(n: &NoticeData, k: f32, radius: f32) -> Option<paint::Canvas> {
    let lang = n.config.lang;
    let accent = accent_of(&n.config);
    let k = LINE_PART * k;
    let name_f = paint::font(21.0 * k, 600);
    let text_f = paint::font(16.0 * k, 400);
    let small_f = paint::font(15.0 * k, 600);
    let (pad, step) = (18.0 * k, 21.0 * k);
    let width = (LINE_WIDE * k).round();
    let (r, left) = (24.0 * k, pad + 64.0 * k);
    let room = width - pad - left;
    let (name, about) = checklist::text(lang, "@photo_hint");
    let on = checklist::text(lang, "@own_photos").0;
    let on = checklist::word(lang, "@photo_hint_on").replacen("{}", on, 1);
    let mut m = paint::Canvas::new(8, 8)?;
    let lines = map_page::wrapped(&mut m, about, text_f, room, 5);
    let height = (2.0 * pad + 56.0 * k + lines.len() as f32 * step).round();
    let mut c = gui::card(width, height, radius, k, pal().pill_edge, pal().pill)?;
    let (x, y) = (pad + r, pad + r);
    c.disc(x, y, r, accent);
    let s = 26.0 * k;
    let inks = (gui::on(accent), accent);
    map_page::camera_at(&mut c, n.config.icon_theme, (x - s / 2.0, y), s, inks);
    let name = c.fitted(name, name_f, room);
    c.text(left, pad - 3.0 * k, &name, name_f, pal().white);
    let mut y = pad + 29.0 * k;
    for line in &lines {
        c.text(left, y, line.trim_end(), text_f, pal().muted);
        y += step;
    }
    let on = c.fitted(&on, small_f, room);
    c.text(left, y + 6.0 * k, &on, small_f, accent);
    Some(c)
}

/// The mod's own notice.
fn notice_own(n: &NoticeData, k: f32, height: f32, radius: f32) -> Option<paint::Canvas> {
    let w = words(n.config.lang);
    let pad = 12.0 * k;
    let tile = height - 2.0 * pad;
    let caption_f = paint::font(16.0 * k, 400);
    let name_f = paint::font(23.0 * k, 600);
    let small_f = paint::font(15.0 * k, 600);
    let accent = if n.platinum {
        PLATINUM
    } else {
        notice_accent(&n.config)
    };
    let NoticeText {
        caption,
        name,
        points,
        count,
        ..
    } = notice_text(n);
    let points_text = points.map(|p| format!("{p} {}", w.points));
    // Measured on a scratch canvas: the card is as wide as its text.
    let text_x = pad + tile + 16.0 * k;
    let width = {
        let mut m = paint::Canvas::new(8, 8)?;
        let head = 24.0 * k + m.width(&caption, caption_f) + 30.0 * k + m.width(&count, small_f);
        let body = m.width(&name, name_f);
        (text_x + head.max(body) + 22.0 * k)
            .clamp(460.0 * k, 820.0 * k)
            .round()
    };
    let mut c = notice_card(width, height, radius, k, pal().pill_edge, pal().pill)?;
    match &n.icon {
        Some(icon) => c.icon(pad, pad, tile, 14.0 * k, icon, false),
        None => {
            c.rounded(pad, pad, pad + tile, pad + tile, 14.0 * k, pal().badge);
            c.trophy(
                pad + tile / 2.0,
                pad + tile / 2.0,
                tile * 0.6,
                accent,
                pal().badge,
            );
        }
    }
    let right = width - 20.0 * k;
    // The caption, after a small trophy in the accent colour.
    c.trophy(
        text_x + 9.0 * k,
        pad + 11.0 * k,
        19.0 * k,
        accent,
        pal().pill,
    );
    c.text(text_x + 24.0 * k, pad, &caption, caption_f, pal().muted);
    c.text_right(right, pad + 1.0 * k, &count, small_f, pal().muted);
    let name = c.fitted(&name, name_f, right - text_x);
    c.text(text_x, pad + 22.0 * k, &name, name_f, pal().white);
    // The points, then how many are unlocked as a bar.
    let line_y = pad + tile - 10.0 * k;
    let mut x = text_x;
    if let Some(t) = &points_text {
        c.disc(x + 8.0 * k, line_y, 8.0 * k, accent);
        c.star(x + 8.0 * k, line_y, 5.0 * k, pal().pill);
        x += 22.0 * k;
        c.text(x, line_y - 10.0 * k, t, small_f, pal().white);
        x += c.width(t, small_f) + 16.0 * k;
    }
    if n.config.total > 0 && right - x > 60.0 * k {
        let t = 5.0 * k;
        c.rounded(
            x,
            line_y - t / 2.0,
            right,
            line_y + t / 2.0,
            t / 2.0,
            pal().track,
        );
        let fill = ((right - x) * notice_part(n)).max(t);
        c.rounded(
            x,
            line_y - t / 2.0,
            x + fill,
            line_y + t / 2.0,
            t / 2.0,
            accent,
        );
    }
    Some(c)
}

/// Like a console's achievement pop-up: a dark pill, a round badge at its
/// left, a small caption and "points – name".
fn notice_xbox(n: &NoticeData, k: f32, height: f32, radius: f32) -> Option<paint::Canvas> {
    const BODY: paint::Rgb = [0x1a, 0x1a, 0x1d];
    const EDGE: paint::Rgb = [0x36, 0x36, 0x3c];
    let w = words(n.config.lang);
    let accent = if n.platinum {
        PLATINUM
    } else {
        notice_accent(&n.config)
    };
    let t = notice_text(n);
    let pad = 10.0 * k;
    let r = height / 2.0 - pad;
    let cy = height / 2.0;
    let text_x = pad + 2.0 * r + 16.0 * k;
    let caption_f = paint::font(15.0 * k, 400);
    let lead_f = paint::font(22.0 * k, 700);
    let name_f = paint::font(22.0 * k, 600);
    let lead = t.some_points.map(|p| format!("{p} {}", w.points));
    let dash = " – ";
    let mut m = paint::Canvas::new(8, 8)?;
    let lead_w = lead
        .as_ref()
        .map_or(0.0, |l| m.width(l, lead_f) + m.width(dash, name_f));
    let body = lead_w + m.width(&t.name, name_f);
    let width = (text_x + m.width(&t.caption, caption_f).max(body) + radius * 0.8)
        .clamp(400.0 * k, 780.0 * k)
        .round();
    let mut c = notice_card(width, height, radius, k, EDGE, BODY)?;
    let many = match n.notice {
        Notice::Many(count) => Some(count),
        Notice::One(_) | Notice::Line(_) | Notice::Photos => None,
    };
    round_badge(
        &mut c,
        (pad + r, cy),
        r,
        n.icon.as_deref(),
        many,
        accent,
        BODY,
    );
    // A picture gets a thin ring in the accent (platinum's for the last).
    if n.icon.is_some() && many.is_none() {
        c.ring(pad + r, cy, r - 1.5 * k, 3.0 * k, accent);
    }
    let right = width - radius * 0.8;
    c.text(
        text_x,
        small_top(cy - 13.0 * k, caption_f),
        &t.caption,
        caption_f,
        pal().muted,
    );
    let name_top = caps_top(cy + 11.0 * k, name_f);
    let mut x = text_x;
    if let Some(l) = &lead {
        c.text(x, name_top, l, lead_f, accent);
        x += c.width(l, lead_f);
        c.text(x, name_top, dash, name_f, pal().muted);
        x += c.width(dash, name_f);
    }
    let name = c.fitted(&t.name, name_f, right - x);
    c.text(x, name_top, &name, name_f, pal().white);
    Some(c)
}

/// Like a console's trophy pop-up: a compact dark banner, the picture (or
/// a cup coloured by the grade), the caption after a small cup, the name,
/// and the grade with the points and the count.
fn notice_playstation(n: &NoticeData, k: f32, height: f32, radius: f32) -> Option<paint::Canvas> {
    const BODY: paint::Rgb = [0x1c, 0x1e, 0x24];
    const EDGE: paint::Rgb = [0x31, 0x34, 0x3c];
    const TILE_BG: paint::Rgb = [0x28, 0x2b, 0x33];
    let w = words(n.config.lang);
    let t = notice_text(n);
    let grade = Grade::of(t.points, n.platinum);
    let many = matches!(n.notice, Notice::Many(_));
    let pad = 10.0 * k;
    let tile = height - 2.0 * pad;
    let text_x = pad + tile + 15.0 * k;
    let caption_f = paint::font(15.0 * k, 400);
    let name_f = paint::font(21.0 * k, 600);
    let small_f = paint::font(14.0 * k, 600);
    let detail = match (many, t.some_points) {
        (true, _) => None,
        (false, Some(p)) => Some(format!("{} · {p} {}", w.grades[grade as usize], w.points)),
        (false, None) => Some(w.grades[grade as usize].to_owned()),
    };
    let mut m = paint::Canvas::new(8, 8)?;
    let foot = detail
        .as_ref()
        .map_or(0.0, |d| m.width(d, small_f) + 24.0 * k)
        + m.width(&t.count, small_f);
    let head = 22.0 * k + m.width(&t.caption, caption_f);
    let width = (text_x + head.max(foot).max(m.width(&t.name, name_f)) + 18.0 * k)
        .clamp(420.0 * k, 780.0 * k)
        .round();
    let mut c = notice_card(width, height, radius, k, EDGE, BODY)?;
    let (tx, ty) = (pad + tile / 2.0, pad + tile / 2.0);
    match (&n.icon, many) {
        (Some(icon), false) => c.icon(pad, pad, tile, 6.0 * k, icon, false),
        _ => {
            let fill = paint::mix(TILE_BG, grade.colour(), 0.12);
            c.rounded(pad, pad, pad + tile, pad + tile, 6.0 * k, fill);
            if many {
                // Three cups: bronze, silver and, in front, gold.
                let s = tile * 0.34;
                for (dx, g) in [(-0.27, Grade::Bronze), (0.27, Grade::Silver)] {
                    c.trophy(tx + tile * dx, ty + tile * 0.08, s, g.colour(), fill);
                }
                c.trophy(
                    tx,
                    ty - tile * 0.04,
                    tile * 0.46,
                    Grade::Gold.colour(),
                    fill,
                );
            } else {
                c.trophy(tx, ty, tile * 0.58, grade.colour(), fill);
            }
        }
    }
    let right = width - 18.0 * k;
    // The caption, after a small cup in the grade's colour.
    let cap_y = pad + 11.0 * k;
    let cup = if many { Grade::Gold } else { grade };
    c.trophy(text_x + 7.0 * k, cap_y, 15.0 * k, cup.colour(), BODY);
    c.text(
        text_x + 20.0 * k,
        small_top(cap_y, caption_f),
        &t.caption,
        caption_f,
        pal().muted,
    );
    let name = c.fitted(&t.name, name_f, right - text_x);
    c.text(
        text_x,
        caps_top(height / 2.0 + 1.0 * k, name_f),
        &name,
        name_f,
        pal().white,
    );
    let foot_top = small_top(height - pad - 10.0 * k, small_f);
    match &detail {
        Some(d) => {
            c.text(text_x, foot_top, d, small_f, grade.colour());
            c.text_right(right, foot_top, &t.count, small_f, pal().subtle);
        }
        None => c.text(text_x, foot_top, &t.count, small_f, pal().subtle),
    }
    Some(c)
}

/// Two lines of text beside a thin accent bar: the caption with the count,
/// the name with the points.
fn notice_minimal(n: &NoticeData, k: f32, height: f32, radius: f32) -> Option<paint::Canvas> {
    const BODY: paint::Rgb = [0x17, 0x17, 0x1a];
    const EDGE: paint::Rgb = [0x2c, 0x2c, 0x31];
    let w = words(n.config.lang);
    let accent = if n.platinum {
        PLATINUM
    } else {
        notice_accent(&n.config)
    };
    let t = notice_text(n);
    let caption_f = paint::font(14.0 * k, 400);
    let name_f = paint::font(20.0 * k, 600);
    let points_f = paint::font(15.0 * k, 600);
    let points = t.some_points.map(|p| format!("{p} {}", w.points));
    let text_x = 30.0 * k;
    let gap = 24.0 * k;
    let mut m = paint::Canvas::new(8, 8)?;
    let head = m.width(&t.caption, caption_f) + gap + m.width(&t.count, caption_f);
    let body =
        m.width(&t.name, name_f) + points.as_ref().map_or(0.0, |p| gap + m.width(p, points_f));
    let width = (text_x + head.max(body) + 20.0 * k)
        .clamp(360.0 * k, 720.0 * k)
        .round();
    let mut c = notice_card(width, height, radius, k, EDGE, BODY)?;
    c.rounded(
        14.0 * k,
        16.0 * k,
        17.5 * k,
        height - 16.0 * k,
        1.75 * k,
        accent,
    );
    let right = width - 20.0 * k;
    let (top_y, name_y) = (height / 2.0 - 12.0 * k, height / 2.0 + 10.0 * k);
    c.text(
        text_x,
        small_top(top_y, caption_f),
        &t.caption,
        caption_f,
        pal().muted,
    );
    c.text_right(
        right,
        small_top(top_y, caption_f),
        &t.count,
        caption_f,
        pal().subtle,
    );
    let mut room = right - text_x;
    if let Some(p) = &points {
        c.text_right(right, caps_top(name_y, points_f), p, points_f, accent);
        room -= c.width(p, points_f) + gap;
    }
    let name = c.fitted(&t.name, name_f, room);
    c.text(text_x, caps_top(name_y, name_f), &name, name_f, pal().white);
    Some(c)
}

/// A card tinted by the accent from its left, with a sheen over its top
/// half and a light rim; a ring of how many are unlocked around a round
/// badge; the caption, the name, and the points with the count.
fn notice_glass(n: &NoticeData, k: f32, height: f32, radius: f32) -> Option<paint::Canvas> {
    const BASE: paint::Rgb = [0x14, 0x16, 0x1c];
    let w = words(n.config.lang);
    let accent = if n.platinum {
        PLATINUM
    } else {
        notice_accent(&n.config)
    };
    let t = notice_text(n);
    let pad = 14.0 * k;
    let r = height / 2.0 - pad;
    let cy = height / 2.0;
    let text_x = pad + 2.0 * r + 18.0 * k;
    let caption_f = paint::font(15.0 * k, 400);
    let name_f = paint::font(23.0 * k, 600);
    let small_f = paint::font(15.0 * k, 600);
    let foot = match t.some_points {
        Some(p) => format!("{p} {}  ·  {}", w.points, t.count),
        None => t.count.clone(),
    };
    let mut m = paint::Canvas::new(8, 8)?;
    let widest = m
        .width(&t.caption, caption_f)
        .max(m.width(&t.name, name_f))
        .max(18.0 * k + m.width(&foot, small_f));
    let width = (text_x + widest + 26.0 * k)
        .clamp(440.0 * k, 800.0 * k)
        .round();
    let mut c = paint::Canvas::new(width as u32, height as u32)?;
    // The tint, strongest at the left; a sheen fading down from the top.
    for y in 0..height as u32 {
        let sheen = 0.09 * (1.0 - y as f32 / (height * 0.6)).max(0.0).powi(2);
        for x in 0..width as u32 {
            let f = 1.0 - x as f32 / width;
            let col = paint::mix(paint::mix(BASE, accent, 0.26 * f * f), pal().white, sheen);
            c.rect(x as f32, y as f32, x as f32 + 1.0, y as f32 + 1.0, col);
        }
    }
    // The rim: a light band just inside the edge.
    let rim = paint::mix(paint::mix(BASE, accent, 0.2), pal().white, 0.32);
    let band = 1.5 * k;
    c.shape((0.0, 0.0, width, height), rim, |x, y| {
        let d = paint::rounded_distance(0.0, 0.0, width, height, radius, x, y);
        (d + band / 2.0).abs() - band / 2.0
    });
    // The badge, and around it the ring of how many are unlocked.
    let centre = (pad + r, cy);
    let ring_t = 4.0 * k;
    c.ring(
        centre.0,
        centre.1,
        r - ring_t / 2.0,
        ring_t,
        paint::mix(BASE, pal().white, 0.16),
    );
    arc(
        &mut c,
        centre,
        r - ring_t / 2.0,
        ring_t,
        notice_part(n),
        accent,
    );
    let many = match n.notice {
        Notice::Many(count) => Some(count),
        Notice::One(_) | Notice::Line(_) | Notice::Photos => None,
    };
    let inner = paint::mix(BASE, accent, 0.28);
    round_badge(
        &mut c,
        centre,
        r - ring_t - 4.0 * k,
        n.icon.as_deref(),
        many,
        inner,
        paint::mix(accent, pal().white, 0.25),
    );
    let right = width - 26.0 * k;
    c.text(
        text_x,
        small_top(cy - 25.0 * k, caption_f),
        &t.caption,
        caption_f,
        [0xc4, 0xc8, 0xd0],
    );
    let name = c.fitted(&t.name, name_f, right - text_x);
    c.text(
        text_x,
        caps_top(cy - 2.0 * k, name_f),
        &name,
        name_f,
        pal().white,
    );
    let foot_y = cy + 25.0 * k;
    c.disc(text_x + 7.0 * k, foot_y, 7.0 * k, accent);
    c.star(text_x + 7.0 * k, foot_y, 4.5 * k, BASE);
    let foot = c.fitted(&foot, small_f, right - text_x - 18.0 * k);
    c.text(
        text_x + 18.0 * k,
        small_top(foot_y, small_f),
        &foot,
        small_f,
        [0xd8, 0xdc, 0xe2],
    );
    Some(c)
}

/// The pixels near a card's edge (corners rounded by `r`), for a light to
/// run along: each one's index, its place along the edge (0 to 1,
/// clockwise from the top left corner's end) and how near the edge it is
/// (1 at it, 0 `glow` in).
fn edge_pixels(w: u32, h: u32, r: f32, glow: f32) -> Vec<(usize, f32, f32)> {
    use std::f32::consts::{FRAC_PI_2, PI};
    let (fw, fh) = (w as f32, h as f32);
    let (a, b, q) = (fw - 2.0 * r, fh - 2.0 * r, FRAC_PI_2 * r);
    let around = 2.0 * a + 2.0 * b + 4.0 * q;
    let mut out = Vec::new();
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let inside = -paint::rounded_distance(0.0, 0.0, fw, fh, r, px, py);
            if !(0.0..glow).contains(&inside) {
                continue;
            }
            let along = if px < r || px > fw - r {
                if py < r || py > fh - r {
                    // A corner: by its angle.
                    let (cx, cy) = (px.clamp(r, fw - r), py.clamp(r, fh - r));
                    let t = (py - cy).atan2(px - cx);
                    match (px > cx, py > cy) {
                        (true, false) => a + (t + FRAC_PI_2) * r,
                        (true, true) => a + q + b + t * r,
                        (false, true) => 2.0 * a + 2.0 * q + b + (t - FRAC_PI_2) * r,
                        (false, false) => 2.0 * a + 3.0 * q + 2.0 * b + (t + PI) * r,
                    }
                } else if px > fw - r {
                    a + q + (py - r)
                } else {
                    2.0 * a + 3.0 * q + b + (fh - r - py)
                }
            } else {
                // The long edges (or, in the middle, the nearest of them).
                let edges = [(py, 0), (fh - py, 1), (px, 2), (fw - px, 3)];
                match edges
                    .iter()
                    .min_by(|x, y| x.0.total_cmp(&y.0))
                    .map_or(0, |e| e.1)
                {
                    0 => px - r,
                    1 => a + 2.0 * q + b + (fw - r - px),
                    2 => 2.0 * a + 3.0 * q + b + (fh - r - py),
                    _ => a + q + (py - r),
                }
            };
            out.push((
                (y * w + x) as usize,
                (along / around).rem_euclid(1.0),
                1.0 - inside / glow,
            ));
        }
    }
    out
}

/// `pixels` with lights running along the edge (as an LED strip): `heads`
/// of them, evenly spaced, the first at `phase` (0 to 1), each with a
/// fading tail behind it.
fn with_light(pixels: &mut [paint::Rgb], edge: &[(usize, f32, f32)], phase: f32, heads: u32) {
    const TAIL: f32 = 0.3;
    for &(i, along, near) in edge {
        let mut light = 0f32;
        for n in 0..heads {
            let head = phase + n as f32 / heads as f32;
            let behind = (head - along).rem_euclid(1.0);
            if behind < TAIL {
                light = light.max((1.0 - behind / TAIL).powi(2));
            }
        }
        let a = light * near.powf(1.6) * 0.95;
        if a > 0.0 {
            let p = &mut pixels[i];
            for c in p.iter_mut() {
                *c = (f32::from(*c) + (255.0 - f32::from(*c)) * a).round() as u8;
            }
        }
    }
}

// ------------------------------------------------------------ the page

/// The page's parts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Section {
    Unlocked,
    Locked,
    Hidden,
}

/// How the hidden achievements show: folded into one card, or listed under
/// it, each masked until it is revealed on its own (its spoiler).
#[derive(Debug, Clone, PartialEq, Eq)]
enum Hidden {
    Folded,
    /// Listed, with the ids of those revealed.
    Listed(BTreeSet<u32>),
}

/// What choosing a card does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Action {
    /// The folded card lists the hidden ones, masked.
    Expand,
    /// The card over the listed ones folds them again.
    Collapse,
    /// A masked one shows its name and description.
    Reveal(u32),
    /// An achievement is ticked by hand, or its tick taken back.
    Mark(u32, bool),
    /// A revealed one is masked again.
    Conceal(u32),
    /// The checklist's counts are read from the running game.
    Read,
    /// The checklist's line is gone into: the right column.
    Enter,
    /// A mission's name is shown before its turn.
    Unveil,
    /// Something shows on the map, or no more.
    Show(bool),
    /// What shows on the map is locked, or no more.
    Lock(bool),
    /// A set of the user's is one no more.
    Drop,
    /// Something on the checklist is ticked, or its tick taken back.
    Tick(checklist::Tick),
    /// A place's timer starts (it was robbed now), or is taken back.
    Timer(bool),
    /// The arrow to a place, or no more.
    Guide,
    /// The checklist's view, simple or full.
    View,
    /// Puts a line's places in the other order.
    Order,
    /// A trip from place to place: it begins, ends, or leaves one out.
    Trip(trip::Act),
    /// It changes places with another.
    Move,
    /// An encounter is begun.
    Begin,
    /// A thing of the album shows its card.
    Look,
}

/// One line of the page.
#[derive(Debug, Clone, PartialEq)]
enum Item {
    /// A part's heading, with how many are in it.
    Heading(Section, usize),
    /// An achievement: its id, progress and the user's entry.
    One {
        id: u32,
        got: Got,
        entry: Option<Entry>,
    },
    /// The hidden ones' card: how many, and whether they are listed under it.
    Fold(usize, bool),
    /// A hidden one, masked (its progress kept for its bar).
    Masked { id: u32, got: Got },
    /// Those not named and not started.
    Unnamed(usize),
    /// Nothing unlocked yet.
    Nothing,
    /// Nothing matches the search.
    NoMatch,
    /// The checklist's row that reads the counts from the running game.
    Reading(checklist::Reading),
    /// The heading over the checklist's parts, which unfolds them all (when
    /// one is folded) or folds them.
    Unfold(bool),
    /// One of the checklist's parts, folded or with its lines under it: how
    /// many of them are done of how many, and how far it is in all.
    Part {
        part: checklist::Part,
        done: usize,
        n: usize,
        far: f32,
        open: bool,
    },
    /// A line of the checklist.
    Goal(checklist::Goal),
    /// Over the checklist's lines: one near its end, and the way to it.
    Aim(checklist::Aim),
    /// Over the checklist's lines: its view, simple (on) or full.
    View(bool),
    /// Over a line's places: the nearest first (on), or by name.
    Order(bool),
    /// Over a line's places, or the map's list: a trip through them.
    Trip(trip::Row),
    /// The heading of the lines near their end: unfolded or not.
    AimHead(bool),
    /// The heading of the places nearby: unfolded or not.
    NearHead(bool),
    /// A place nearby not done yet.
    Near(corner::Near),
    /// Nothing nearby, within so many metres.
    NearNone(u32),
    /// In the right column: the line's number, one more or one less.
    Count(checklist::Goal),
    /// A row about the map: a layer, a heat map, a place.
    Map(map::Row),
    /// A box for each of them, as many ticked as there are.
    Dots { have: u32, need: u32, all: u32 },
    /// A heading over steps, which folds them or ticks them all.
    Head(checklist::Head),
    /// Under one that folds: ticks them all.
    Every(checklist::Head),
    /// A single mission, place or task.
    Step(checklist::Shown),
    /// The statistics page: a group of them, in the left column.
    StatGroup(stats_page::GroupRow),
    /// One of them, in the right column.
    Stat(stats_page::Shown),
    /// The album: one of its parts, in the left column.
    AlbumSection(album::SectionRow),
    /// Its things, side by side, in the right one.
    Tiles(album::Tiles),
}

/// The gap under a card, at 1080 rows.
const GAP: f32 = 6.0;

impl Item {
    /// How tall its line is at 1080 rows, the gap under it included.
    fn height(&self) -> f32 {
        match self {
            Item::Heading(..) => 46.0,
            Item::Map(row) => row.height(),
            Item::Reading(_) | Item::Part { .. } => 64.0,
            Item::Unfold(_) => 40.0,
            Item::Goal(_) => 44.0,
            Item::Aim(a) if a.first => 112.0,
            Item::Aim(_) => 58.0,
            Item::View(_) | Item::Order(_) => 48.0,
            Item::AimHead(_) | Item::NearHead(_) => 40.0,
            Item::Near(_) | Item::Trip(_) => 54.0,
            Item::NearNone(_) => 34.0,
            Item::Count(_) => 70.0,
            Item::Dots { all, .. } => {
                all.div_ceil(checklist_page::DOTS) as f32 * checklist_page::DOT + 2.0 * GAP
            }
            Item::Head(_) | Item::Step(_) => 48.0,
            Item::Every(_) => 38.0,
            Item::StatGroup(_) | Item::AlbumSection(_) => 44.0,
            Item::Tiles(t) => t.high,
            Item::Stat(s) if s.level.is_some() => 60.0,
            Item::Stat(s) if s.score.is_some() => 84.0,
            Item::Stat(s) if s.who.is_empty() => 50.0,
            Item::Stat(_) => 66.0,
            _ => 90.0,
        }
    }

    fn selectable(&self) -> bool {
        !matches!(
            self,
            Item::Heading(..) | Item::Dots { .. } | Item::NearNone(_)
        )
    }

    /// Which card it is, whatever it shows: to find it again when the list
    /// is made anew.
    fn ident(&self) -> Option<String> {
        Some(match self {
            Item::One { id, .. } | Item::Masked { id, .. } => format!("one {id}"),
            Item::Reading(_) => "reading".into(),
            Item::Unfold(_) => "unfold".into(),
            Item::Aim(a) => format!("aim {}", a.goal.line.key),
            Item::View(_) => "view".into(),
            Item::Order(_) => "order".into(),
            Item::Trip(trip::Row::Go(kind) | trip::Row::Not(kind)) => format!("trip {kind:?}"),
            Item::Trip(trip::Row::Stop { .. }) => "trip stop".into(),
            Item::Trip(trip::Row::Skip { .. }) => "trip skip".into(),
            Item::Map(row) => row.ident(),
            Item::AimHead(_) => "aims".into(),
            Item::NearHead(_) => "nearby".into(),
            Item::Near(n) => format!("near {}", map::data().places[n.place].key),
            Item::Part { part, .. } => format!("part {part:?}"),
            Item::Goal(goal) => format!("line {}", goal.line.key),
            Item::Count(goal) => format!("count {}", goal.line.key),
            Item::Head(head) => format!("head {}", head.title),
            Item::Every(head) => format!("every {}", head.title),
            Item::Step(step) => format!("step {}", step.place_key()),
            Item::StatGroup(g) => format!("stats {}", g.key),
            Item::Stat(s) => format!("stat {}", s.key),
            Item::AlbumSection(s) => format!("album {}", s.key),
            Item::Tiles(t) => t.ident(),
            _ => return None,
        })
    }

    /// What choosing it does.
    fn action(&self) -> Option<Action> {
        match self {
            Item::Fold(_, false) => Some(Action::Expand),
            Item::Fold(_, true) => Some(Action::Collapse),
            Item::Masked { id, .. } => Some(Action::Reveal(*id)),
            Item::One { id, got, .. } if config().edit => Some(Action::Mark(*id, !got.unlocked())),
            Item::One { id, entry, got }
                if !got.unlocked() && entry.as_ref().is_some_and(|e| e.secret) =>
            {
                Some(Action::Conceal(*id))
            }
            Item::Reading(reading) if *reading != checklist::Reading::Busy => Some(Action::Read),
            Item::Part { open: true, .. } => Some(Action::Collapse),
            Item::Part { .. } => Some(Action::Expand),
            Item::Unfold(true) => Some(Action::Expand),
            Item::Unfold(false) => Some(Action::Collapse),
            Item::Aim(_) | Item::Near(_) => Some(Action::Guide),
            Item::View(_) => Some(Action::View),
            Item::Order(_) => Some(Action::Order),
            Item::Trip(row) => row.act().map(Action::Trip),
            Item::AimHead(true) | Item::NearHead(true) => Some(Action::Collapse),
            Item::AimHead(false) | Item::NearHead(false) => Some(Action::Expand),
            Item::Goal(_) | Item::StatGroup(_) | Item::AlbumSection(_) => Some(Action::Enter),
            Item::Tiles(_) => Some(Action::Look),
            Item::Map(row) if row.locked() => None,
            Item::Map(map::Row::Lock(on)) => Some(Action::Lock(!on)),
            Item::Map(row) => Some(match (row, row.unfolded()) {
                (_, Some(true)) => Action::Collapse,
                (_, Some(false)) => Action::Expand,
                (map::Row::Whole { on, .. } | map::Row::WholeKind { on, .. }, _) => {
                    Action::Show(*on)
                }
                (map::Row::Counted, _) => Action::Show(true),
                (map::Row::HideDone(on), _) => Action::Show(*on),
                (map::Row::Everywhere(_), _) => Action::Show(true),
                (map::Row::Region { on, .. }, _) => Action::Show(!on),
                (map::Row::OfSet { .. }, _) => Action::Show(true),
                (map::Row::DropSet(_), _) => Action::Drop,
                (map::Row::PlanHint, _) => return None,
                (map::Row::StopDo { what, .. }, _) => match what {
                    map::plan::Do::Show => Action::Show(true),
                    map::plan::Do::Drop => Action::Drop,
                    _ => Action::Move,
                },
                (map::Row::PlanClear { .. }, _) => Action::Drop,
                (map::Row::Place { place, .. }, _) if map::timer_of(*place).is_some() => {
                    return map::timer_of(*place).map(Action::Timer);
                }
                (map::Row::Place { place, .. }, _) if map::begins(*place) => Action::Begin,
                (map::Row::Place { .. } | map::Row::Species { switch: false, .. }, _) => {
                    let can = match row {
                        map::Row::Place { place, .. } => map::can_tick_now(*place),
                        map::Row::Species { species, .. } => map::can_tick_met(*species),
                        _ => None,
                    };
                    return can.map(|on| {
                        Action::Tick(if on {
                            checklist::Tick::Need
                        } else {
                            checklist::Tick::Off
                        })
                    });
                }
                (
                    map::Row::Layer { on, .. }
                    | map::Row::Species {
                        on, switch: true, ..
                    },
                    _,
                ) => Action::Show(!on),
                _ => Action::Enter,
            }),
            // (Its number is the user's own only where nothing is read.)
            Item::Count(goal) => goal
                .tick()
                .filter(|_| checklist::numbers_by_hand())
                .map(Action::Tick),
            Item::Head(checklist::Head { open: Some(o), .. }) => {
                Some(if *o { Action::Collapse } else { Action::Expand })
            }
            Item::Head(head) | Item::Every(head) => head.tick().map(Action::Tick),
            Item::Step(step) if step.veiled => Some(Action::Unveil),
            Item::Step(step) => match map::place_of_step(&step.place_key()).and_then(map::timer_of)
            {
                Some(on) => Some(Action::Timer(on)),
                None => step.tick().map(Action::Tick),
            },
            _ => None,
        }
    }
}

/// The page's lines, as on Steam: the unlocked ones (newest first), the
/// locked ones (those in progress first, the furthest first; then the
/// named ones; then how many more), and the hidden ones (`secret` in the
/// names' file), folded, masked or shown.
fn items(
    got: &Progress,
    config: &Config,
    names: &BTreeMap<u32, Entry>,
    hidden_as: &Hidden,
) -> Vec<Item> {
    let secret = |id: u32| names.get(&id).is_some_and(|e| e.secret);
    let one = |id: u32, got: Got| Item::One {
        id,
        got,
        entry: names.get(&id).cloned(),
    };
    let mut done: Vec<(u32, Got)> = got
        .iter()
        .filter(|(_, g)| g.unlocked())
        .map(|(&id, &g)| (id, g))
        .collect();
    done.sort_by_key(|&(id, g)| (std::cmp::Reverse(g.when), id));
    let mut going: Vec<(u32, Got)> = got
        .iter()
        .filter(|&(&id, g)| g.percent > 0 && !g.unlocked() && !secret(id))
        .map(|(&id, &g)| (id, g))
        .collect();
    going.sort_by_key(|&(id, g)| (std::cmp::Reverse(g.percent), id));
    let untouched: Vec<u32> = names
        .keys()
        .copied()
        .filter(|&id| !secret(id) && got.get(&id).is_none_or(|g| g.percent == 0))
        .collect();
    let hidden: Vec<u32> = names
        .keys()
        .copied()
        .filter(|&id| secret(id) && got.get(&id).is_none_or(|g| !g.unlocked()))
        .collect();
    let known = got
        .iter()
        .filter(|(_, g)| g.percent > 0)
        .map(|(id, _)| id)
        .chain(names.keys())
        .collect::<std::collections::BTreeSet<_>>()
        .len();
    let rest = (config.total as usize).saturating_sub(known);

    let mut out = vec![Item::Heading(Section::Unlocked, done.len())];
    if done.is_empty() {
        out.push(Item::Nothing);
    }
    out.extend(done.iter().map(|&(id, g)| one(id, g)));
    let locked = going.len() + untouched.len() + rest;
    if locked > 0 {
        out.push(Item::Heading(Section::Locked, locked));
        out.extend(going.iter().map(|&(id, g)| one(id, g)));
        out.extend(untouched.iter().map(|&id| one(id, Got::default())));
        if rest > 0 {
            out.push(Item::Unnamed(rest));
        }
    }
    if !hidden.is_empty() {
        out.push(Item::Heading(Section::Hidden, hidden.len()));
        let got_of = |id: &u32| got.get(id).copied().unwrap_or_default();
        match hidden_as {
            Hidden::Folded => out.push(Item::Fold(hidden.len(), false)),
            Hidden::Listed(shown) => {
                out.push(Item::Fold(hidden.len(), true));
                out.extend(hidden.iter().map(|&id| {
                    if shown.contains(&id) {
                        one(id, got_of(&id))
                    } else {
                        Item::Masked {
                            id,
                            got: got_of(&id),
                        }
                    }
                }));
            }
        }
    }
    out
}

/// Which achievements the page lists, or that it shows the checklist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Filter {
    All,
    Unlocked,
    Locked,
    Checklist,
    Album,
    Stats,
    Map,
}

impl Filter {
    const ALL: [Filter; 7] = [
        Filter::All,
        Filter::Unlocked,
        Filter::Locked,
        Filter::Checklist,
        Filter::Album,
        Filter::Stats,
        Filter::Map,
    ];

    /// The tabs there are: with the achievements off (`Config::achievements`)
    /// theirs are not.
    fn tabs(achievements: bool) -> &'static [Filter] {
        if achievements {
            &Filter::ALL
        } else {
            &Filter::ALL[3..]
        }
    }

    /// Itself, or the first tab there is in place of one that is not.
    fn or_first(self, achievements: bool) -> Filter {
        let tabs = Filter::tabs(achievements);
        if tabs.contains(&self) { self } else { tabs[0] }
    }

    /// The tab `by` further, round.
    fn turned(self, by: isize, achievements: bool) -> Filter {
        let tabs = Filter::tabs(achievements);
        let at = tabs.iter().position(|&t| t == self).unwrap_or(0) as isize;
        tabs[(at + by).rem_euclid(tabs.len() as isize) as usize]
    }

    /// It has two columns whatever is chosen: what is in the left one's
    /// shows in the right one.
    fn columns(self) -> bool {
        matches!(self, Filter::Album | Filter::Stats)
    }

    fn keeps(self, section: Section) -> bool {
        match self {
            Filter::All => true,
            Filter::Unlocked => section == Section::Unlocked,
            Filter::Locked => section != Section::Unlocked,
            Filter::Checklist | Filter::Album | Filter::Stats | Filter::Map => false,
        }
    }
}

/// Text as it is matched: lower case, letters without their marks.
fn folded(text: &str) -> String {
    text.chars()
        .flat_map(char::to_lowercase)
        .map(|c| match c {
            'ą' | 'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
            'ć' | 'ç' => 'c',
            'ę' | 'é' | 'è' | 'ê' | 'ë' => 'e',
            'í' | 'ì' | 'î' | 'ï' | 'ı' => 'i',
            'ł' => 'l',
            'ń' | 'ñ' => 'n',
            'ó' | 'ò' | 'ô' | 'ö' | 'õ' | 'ø' => 'o',
            'ś' | 'ş' => 's',
            'ú' | 'ù' | 'û' | 'ü' => 'u',
            'ý' | 'ÿ' => 'y',
            'ź' | 'ż' => 'z',
            'ğ' => 'g',
            'ё' => 'е',
            c => c,
        })
        .filter(|c| *c != '\u{307}')
        .collect()
}

/// The unfolded heading (a set of cards, a chapter, a part) that what is
/// chosen on the checklist lies under: where Back goes first, folding it.
fn heading_back(items: &[Item], selected: usize, filter: Filter) -> Option<usize> {
    if filter != Filter::Checklist {
        return None;
    }
    // Whether it is a heading, and whether it is unfolded.
    let heading = |item: &Item| match item {
        Item::Head(head) => Some(head.open == Some(true)),
        Item::Map(row) => row.unfolded(),
        Item::Part { open, .. } => Some(*open),
        _ => None,
    };
    if heading(items.get(selected)?).is_some() {
        return None;
    }
    let up = (0..selected)
        .rev()
        .find_map(|i| Some((i, heading(&items[i])?)));
    match up {
        Some((at, true)) => Some(at),
        _ => None,
    }
}

/// `items` narrowed to the parts `filter` keeps and, with a `query`, to the
/// achievements whose name or description has it (a hidden one not shown
/// has neither); each heading counts what is left under it.
fn narrowed(items: Vec<Item>, filter: Filter, query: &str) -> Vec<Item> {
    let query = folded(query.trim());
    if filter == Filter::All && query.is_empty() {
        return items;
    }
    let mut out: Vec<Item> = Vec::new();
    let mut keep = true;
    for item in items {
        match item {
            Item::Heading(section, n) => {
                keep = filter.keeps(section);
                if keep {
                    out.push(Item::Heading(section, if query.is_empty() { n } else { 0 }));
                }
            }
            _ if !keep => {}
            _ if query.is_empty() => out.push(item),
            Item::One { ref entry, .. } => {
                let hit = entry.as_ref().is_some_and(|e| {
                    folded(&e.name).contains(&query) || folded(&e.detail).contains(&query)
                });
                if hit {
                    if let Some(Item::Heading(_, n)) = out
                        .iter_mut()
                        .rev()
                        .find(|i| matches!(i, Item::Heading(..)))
                    {
                        *n += 1;
                    }
                    out.push(item);
                }
            }
            // Folds, masks and counts have no text to match.
            _ => {}
        }
    }
    // A heading with nothing under it goes.
    let mut kept: Vec<Item> = Vec::with_capacity(out.len());
    for (i, item) in out.iter().enumerate() {
        let empty = matches!(item, Item::Heading(..))
            && out
                .get(i + 1)
                .is_none_or(|next| matches!(next, Item::Heading(..)));
        if !empty {
            kept.push(item.clone());
        }
    }
    if kept.is_empty() {
        kept.push(Item::NoMatch);
    }
    kept
}

/// The page's room around its list.
const PAD: f32 = 32.0;

/// Where the page's parts are, at 1080 rows (see [`scale`]).
struct Layout {
    bw: f32,
    bh: f32,
    /// The list's top and height, and each line's top in the list.
    top: f32,
    view: f32,
    ys: Vec<f32>,
    total: f32,
}

/// Which list of the page: the achievements', or the checklist's lines or
/// what is in the one chosen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Place {
    List,
    Left,
    Right,
    /// The map's list.
    Layers,
}

/// Where what is in `line` of the checklist is listed: in the right column,
/// or, with a map there, in the left one's place once it is gone into.
fn inner_place(line: &str) -> Place {
    if map::has(line) {
        Place::Left
    } else {
        Place::Right
    }
}

/// Where the map is on a page `(bw, bh)` large, if what `filter` shows has
/// one.
fn map_rect(filter: Filter, line: &str, (bw, bh): (f32, f32)) -> Option<map_page::Rect> {
    match filter {
        Filter::Map => Some(map_page::tab_rect(bw, bh)),
        Filter::Checklist if map::has(line) => {
            let (_, (x0, x1)) = checklist_page::spans(bw);
            Some((x0, checklist_page::TOP, x1, bh - 62.0))
        }
        _ => None,
    }
}

/// Lines of the page, the one chosen and how far they are scrolled.
#[derive(Debug, Clone, Default)]
struct Column {
    items: Vec<Item>,
    selected: usize,
    scroll: f32,
}

/// The layout for an output `size` (at 1080 rows).
fn layout(items: &[Item], (wk, hk): (f32, f32), place: Place) -> Layout {
    let (bw, bh) = page_size((wk, hk));
    let top = match place {
        Place::List | Place::Layers => 196.0,
        _ => checklist_page::TOP,
    };
    let mut ys = Vec::with_capacity(items.len());
    let mut y = 0.0;
    for item in items {
        ys.push(y);
        y += item.height();
    }
    Layout {
        bw,
        bh,
        top,
        view: bh - 62.0 - top,
        ys,
        total: y,
    }
}

/// How far from its list a scroll bar is, and how wide.
const BAR_GAP: f32 = 8.0;
const BAR_WIDE: f32 = 7.0;

/// The scroll bar held with the mouse: whether it is the other column's, and
/// how far into its thumb.
static BAR: Mutex<Option<(bool, f32)>> = Mutex::new(None);

/// Paints the scroll bar of a list at `x` on the page (at 1080 rows).
fn scroll_bar(c: &mut paint::Canvas, l: &Layout, x: f32, scroll: f32, k: f32) {
    let Some((at, long)) = l.thumb(scroll) else {
        return;
    };
    let (x, x1, r) = (x * k, (x + BAR_WIDE) * k, BAR_WIDE / 2.0 * k);
    let (top, bottom) = (l.top * k, (l.top + l.view) * k);
    c.rounded(x, top, x1, bottom, r, pal().track);
    c.rounded(x, at * k, x1, (at + long) * k, r, pal().muted);
}

impl Layout {
    /// The scroll bar's thumb: its top on the page and how long it is; None
    /// when all of the list shows.
    fn thumb(&self, scroll: f32) -> Option<(f32, f32)> {
        let max = self.max_scroll();
        (max > 0.0).then(|| {
            let long = (self.view * self.view / (self.total - GAP)).max(34.0);
            let part = (scroll / max).clamp(0.0, 1.0);
            (self.top + (self.view - long) * part, long)
        })
    }

    /// How far the list is scrolled with the thumb's top at `top`.
    fn scrolled(&self, top: f32) -> f32 {
        let long = self.thumb(0.0).map_or(0.0, |t| t.1);
        let part = (top - self.top) / (self.view - long).max(1.0);
        part.clamp(0.0, 1.0) * self.max_scroll()
    }

    fn max_scroll(&self) -> f32 {
        (self.total - GAP - self.view).max(0.0)
    }

    /// The selectable line at `y` in the (scrolled) list.
    fn hit(&self, items: &[Item], y: f32) -> Option<usize> {
        self.ys
            .iter()
            .zip(items)
            .position(|(&top, item)| item.selectable() && y >= top && y < top + item.height() - GAP)
    }
}

/// The page's state: shown or not, its lines, the one chosen, how far it
/// is scrolled, how the hidden ones show, and what was last used.
struct Board {
    open: bool,
    items: Vec<Item>,
    selected: usize,
    scroll: f32,
    /// The checklist's other column, the one not gone into.
    other: Column,
    /// The right column is gone into: `items` are its, else the left's.
    deep: bool,
    /// The checklist's line the right column shows.
    line: &'static str,
    /// The statistics' group the right column shows.
    group: &'static str,
    hidden: Hidden,
    filter: Filter,
    /// What was typed to look for.
    search: String,
    /// The search box was clicked: it shows a caret and takes the keys.
    focus: bool,
    /// All of the search is selected (Ctrl+A): a backspace or a delete
    /// clears it, a character replaces it.
    all: bool,
    /// The on-screen keyboard, when it shows.
    keyboard: Option<Osk>,
    /// Where the on-screen keyboard types in the search, in characters
    /// (past the end: at the end).
    cursor: usize,
    /// What was pressed last, and when.
    pressed: Option<(Press, std::time::Instant)>,
    device: Device,
    /// The actions held at the last poll, and when a held move repeats.
    held: u32,
    repeat_at: Option<std::time::Instant>,
    /// Since when a move is held.
    held_since: Option<std::time::Instant>,
    /// The output's size at 1080 rows, as last painted.
    size: (f32, f32),
    /// The gear's page, when it shows in place of the list.
    settings: Option<Settings>,
    /// The welcome window, when it shows in place of the page (`settings`
    /// then waits for a key or the pad for it).
    welcome: Option<Welcome>,
    /// The editor of the places, when it shows over all of it.
    arrange: Option<Arrange>,
    /// What is typed in a window of its own over the page, while it is.
    entry: Option<entry::Entry>,
    /// The list of what else can be done with the place chosen on the map is
    /// open, on this row.
    more: Option<usize>,
    album: album::At,
}

static BOARD: Mutex<Board> = Mutex::new(Board {
    open: false,
    items: Vec::new(),
    selected: 0,
    scroll: 0.0,
    other: Column {
        items: Vec::new(),
        selected: 0,
        scroll: 0.0,
    },
    deep: false,
    line: "story",
    group: "general",
    hidden: Hidden::Folded,
    filter: Filter::All,
    search: String::new(),
    focus: false,
    all: false,
    keyboard: None,
    cursor: 0,
    pressed: None,
    device: Device::Keys,
    held: 0,
    repeat_at: None,
    held_since: None,
    size: (1920.0, 1080.0),
    settings: None,
    welcome: None,
    arrange: None,
    entry: None,
    more: None,
    album: album::At::NEW,
});

fn board() -> std::sync::MutexGuard<'static, Board> {
    BOARD.lock().unwrap_or_else(|e| e.into_inner())
}

impl Board {
    /// The lines again, from the progress and the names as they are now.
    fn refresh(&mut self) {
        if self.filter == Filter::Checklist {
            let left = checklist::items(config(), &self.search);
            let (_, right) = checklist::steps(config(), &self.search, self.line);
            (self.items, self.other.items) = if self.deep {
                (right, left)
            } else {
                (left, right)
            };
            map::relist(self.filter, self.line);
            return;
        }
        if self.filter == Filter::Stats {
            let lang = config().lang;
            let left = stats_page::items(lang, &self.search);
            let right = stats_page::rows(lang, &self.search, self.group);
            (self.items, self.other.items) = if self.deep {
                (right, left)
            } else {
                (left, right)
            };
            return;
        }
        if self.filter == Filter::Album {
            let lang = config().lang;
            let bw = layout(&[], self.size, Place::Right).bw;
            let left = album::items(lang, &self.search);
            let right = album::rows(lang, &self.search, self.album.section, bw);
            (self.items, self.other.items) = if self.deep {
                (right, left)
            } else {
                (left, right)
            };
            return;
        }
        if self.filter == Filter::Map {
            self.items = map::rows(&self.search, config().lang);
            map::relist(self.filter, "");
            return;
        }
        self.items = narrowed(
            items(&progress(), config(), &names(), &self.hidden),
            self.filter,
            &self.search,
        );
    }

    fn place(&self) -> Place {
        match (self.filter, self.deep) {
            // (The gear's page has all of the list's room.)
            _ if self.settings.is_some() => Place::List,
            (Filter::Checklist, false) => Place::Left,
            (Filter::Checklist, true) => inner_place(self.line),
            (f, false) if f.columns() => Place::Left,
            (f, true) if f.columns() => Place::Right,
            (Filter::Map, _) => Place::Layers,
            _ => Place::List,
        }
    }

    /// Where the map is on the page, if there is one.
    fn map_rect(&self) -> Option<map_page::Rect> {
        let l = layout(&[], self.size, Place::Right);
        map_rect(self.filter, self.line, (l.bw, l.bh))
    }

    /// The map knows how large it is.
    fn size_map(&self) {
        if let Some((x0, y0, x1, y1)) = self.map_rect() {
            map::sized((x1 - x0, y1 - y0));
        }
    }

    /// The map goes to what is chosen in the checklist's right column.
    fn follow(&mut self) {
        if self.filter == Filter::Checklist && self.deep && !map_focused() {
            self.size_map();
            if map::follow(self.items.get(self.selected), false) {
                self.refresh();
                map::show_met();
            }
        }
    }

    /// Into the map, if there is one.
    fn enter_map(&mut self) -> bool {
        let there = self.map_rect().is_some();
        if there {
            map::focus(true, true);
        }
        there
    }

    fn layout(&self) -> Layout {
        layout(&self.items, self.size, self.place())
    }

    /// The lists that show: whether it is the other column's, its layout, and
    /// where its scroll bar is.
    fn bars(&self) -> Vec<(bool, Layout, f32)> {
        let l = self.layout();
        let (left, right) = checklist_page::spans(l.bw);
        let place = self.place();
        let end = match place {
            Place::List => l.bw - PAD,
            Place::Left | Place::Layers => left.1,
            Place::Right => right.1,
        };
        let mut out = vec![(false, l, end + BAR_GAP)];
        let two = self.filter == Filter::Checklist && inner_place(self.line) == Place::Right;
        // (An open card has the right column's place.)
        if (two || self.filter.columns()) && self.album.open.is_none() {
            let (place, end) = if self.deep {
                (Place::Left, left.1)
            } else {
                (Place::Right, right.1)
            };
            let l = layout(&self.other.items, self.size, place);
            out.push((true, l, end + BAR_GAP));
        }
        out
    }

    /// Goes to the checklist's other column.
    fn cross(&mut self) {
        std::mem::swap(&mut self.items, &mut self.other.items);
        std::mem::swap(&mut self.selected, &mut self.other.selected);
        std::mem::swap(&mut self.scroll, &mut self.other.scroll);
        self.deep = !self.deep;
    }

    /// Into what is in the checklist's line chosen.
    fn go_in(&mut self) {
        self.cross();
        self.settle(true);
    }

    /// Back by one level on the checklist: from what is under an unfolded
    /// heading (a set of cards, a chapter, a part) to that heading, folded.
    /// False when it is not under one.
    fn back_one(&mut self) -> bool {
        let Some(at) = heading_back(&self.items, self.selected, self.filter) else {
            return false;
        };
        let was = self.selected;
        self.selected = at;
        if !self.choose() {
            self.selected = was;
            return false;
        }
        true
    }

    /// Back to the checklist's left column, if not on it.
    fn surface(&mut self) -> bool {
        let deep = self.deep;
        if deep {
            self.cross();
            if map::follow(None, true) {
                self.refresh();
            }
            map::show_line(false);
        }
        deep
    }

    /// The right column shows the checklist's line chosen on the left, from
    /// where it goes on.
    fn show_line(&mut self) {
        if let Some(Item::StatGroup(g)) = self.items.get(self.selected) {
            if !self.deep && g.key != self.group {
                self.group = g.key;
                self.other.items = stats_page::rows(config().lang, &self.search, self.group);
                self.other.selected = 0;
                self.other.scroll = 0.0;
            }
            return;
        }
        if let Some(Item::AlbumSection(s)) = self.items.get(self.selected) {
            let key = s.key;
            album::show_section(self, key);
            return;
        }
        // (A line near its end shows its line, its nearest place chosen.)
        let (line, place) = match self.items.get(self.selected) {
            Some(Item::Goal(goal)) => (goal.line.key, None),
            Some(Item::Aim(aim)) => (aim.goal.line.key, Some(aim.place)),
            Some(Item::Near(n)) => {
                let d = map::data();
                (d.layers[d.places[n.place].layer].line, Some(n.place))
            }
            _ => return,
        };
        if self.deep {
            return;
        }
        if line != self.line {
            self.line = line;
            map::follow(None, true);
            self.other.items = checklist::steps(config(), &self.search, self.line).1;
            self.go_on();
            map::relist(self.filter, self.line);
            self.size_map();
            map::show_line(true);
        }
        if let Some(place) = place {
            self.size_map();
            map::go_to(place, false);
        }
    }

    /// The right column (not gone into) from its first step not done.
    fn go_on(&mut self) {
        self.cross();
        let items = &self.items;
        let first = |of: fn(&checklist::Shown) -> bool| {
            items
                .iter()
                .position(|i| matches!(i, Item::Step(s) if of(s)))
        };
        let place = || {
            let to_do = |i: &Item| matches!(i, Item::Map(row) if row.to_do());
            items.iter().position(to_do)
        };
        let head = || {
            let to_do = |i: &Item| matches!(i, Item::Head(h) if h.done < h.n());
            items.iter().position(to_do)
        };
        self.selected = first(|s| s.next)
            .or_else(|| first(|s| !s.had.done()))
            .or_else(head)
            .filter(|_| !matches!(items.first(), Some(Item::Count(_))))
            .or_else(place)
            .unwrap_or(0);
        let l = self.layout();
        // With some of those before it in sight.
        let y = l.ys.get(self.selected).copied().unwrap_or(0.0);
        self.scroll = (y - l.view / 3.0).clamp(0.0, l.max_scroll());
        self.settle(true);
        self.cross();
    }

    /// Keeps the choice on a card and in the list, and, with `follow`,
    /// scrolls to it.
    fn settle(&mut self, follow: bool) {
        let items = &self.items;
        if !items.get(self.selected).is_some_and(Item::selectable) {
            let from = self.selected.min(items.len().saturating_sub(1));
            self.selected = (from..items.len())
                .find(|&i| items[i].selectable())
                .or_else(|| (0..items.len()).rev().find(|&i| items[i].selectable()))
                .unwrap_or(0);
        }
        let l = self.layout();
        if follow && let Some(&y) = l.ys.get(self.selected) {
            // A part's first card brings its heading along.
            let first = match self.selected.checked_sub(1) {
                Some(above) if !items[above].selectable() => l.ys[above],
                _ => y,
            };
            let bottom = y + items[self.selected].height() - GAP;
            if first < self.scroll {
                self.scroll = first;
            }
            if bottom > self.scroll + l.view {
                self.scroll = bottom - l.view;
            }
        }
        self.scroll = self.scroll.clamp(0.0, l.max_scroll());
        self.show_line();
        if self.filter == Filter::Checklist || self.filter.columns() {
            // The other column may be shorter than it was.
            let place = if self.deep {
                Place::Left
            } else if self.filter.columns() {
                Place::Right
            } else {
                inner_place(self.line)
            };
            let o = &mut self.other;
            let l = layout(&o.items, self.size, place);
            o.selected = o.selected.min(o.items.len().saturating_sub(1));
            o.scroll = o.scroll.clamp(0.0, l.max_scroll());
        }
    }

    /// Chooses the next card down or up; false at the end.
    fn step(&mut self, down: bool) -> bool {
        let items = &self.items;
        let next = if down {
            (self.selected + 1..items.len()).find(|&i| items[i].selectable())
        } else {
            (0..self.selected).rev().find(|&i| items[i].selectable())
        };
        next.map(|i| self.selected = i).is_some()
    }

    /// Chooses the first card of the next section, or of this one (of the
    /// one before, when on its first card already).
    fn section(&mut self, down: bool) {
        let items = &self.items;
        // The checklist's parts are chosen themselves.
        if matches!(self.filter, Filter::Checklist | Filter::Map) {
            let part = |&i: &usize| match &items[i] {
                Item::Part { .. } | Item::Head(_) => true,
                Item::Map(row) => row.unfolded().is_some(),
                _ => false,
            };
            let next = if down {
                (self.selected + 1..items.len())
                    .find(part)
                    .or_else(|| items.len().checked_sub(1))
            } else {
                (0..self.selected).rev().find(part).or(Some(0))
            };
            self.selected = next.unwrap_or(0);
            return;
        }
        let first_after = |h: usize| (h + 1..items.len()).find(|&i| items[i].selectable());
        let heads: Vec<usize> = (0..items.len())
            .filter(|&i| !items[i].selectable())
            .collect();
        let at = self.selected;
        let next = if down {
            heads
                .iter()
                .filter(|&&h| h > at)
                .find_map(|&h| first_after(h))
                .or_else(|| (0..items.len()).rev().find(|&i| items[i].selectable()))
        } else {
            let mine = heads.iter().rev().find(|&&h| h < at).copied();
            match mine {
                Some(h) if first_after(h) != Some(at) => first_after(h),
                Some(h) => heads
                    .iter()
                    .rev()
                    .filter(|&&e| e < h)
                    .find_map(|&e| first_after(e))
                    .or(Some(at)),
                None => (0..items.len()).find(|&i| items[i].selectable()),
            }
        };
        if let Some(i) = next {
            self.selected = i;
        }
    }

    /// Chooses the card about a list's height down or up.
    fn page(&mut self, down: bool) {
        let l = self.layout();
        let start = l.ys.get(self.selected).copied().unwrap_or(0.0);
        // A whole page: as far as the list shows, less one card.
        let card = self.items.get(self.selected).map_or(0.0, Item::height);
        while self.step(down) {
            if (l.ys[self.selected] - start).abs() >= l.view - card {
                break;
            }
        }
    }

    /// Shows the hidden ones as `hidden`; the choice goes to them.
    fn hide_as(&mut self, hidden: Hidden) {
        let listed = hidden != Hidden::Folded;
        self.hidden = hidden;
        self.refresh();
        if let Some(h) = self
            .items
            .iter()
            .position(|i| matches!(i, Item::Heading(Section::Hidden, _)))
        {
            self.selected = h + 1;
            // Listed: their heading goes to the top, so that they show.
            if listed {
                self.scroll = self.layout().ys[h];
            }
        }
        self.settle(true);
    }

    /// Shows what was unfolded under the chosen card, as much as fits with
    /// the card itself.
    fn show_unfolded(&mut self) {
        // (Others may fold over it as it unfolds: it stays the chosen one,
        // wherever it is now.)
        let was = self.items.get(self.selected).and_then(Item::ident);
        let before = self.items.len();
        self.refresh();
        self.selected = found_again(&self.items, was, self.selected);
        self.settle(true);
        let l = self.layout();
        // What is under it: a part's lines, as far as the next part.
        let under = match self.items.get(self.selected) {
            Some(Item::Part { open, .. }) => self.items[self.selected + 1..]
                .iter()
                .take_while(|i| *open && !matches!(i, Item::Part { .. }))
                .count(),
            _ => self.items.len().saturating_sub(before),
        };
        if under > 0
            && let Some(&top) = l.ys.get(self.selected)
        {
            let last = (self.selected + under).min(self.items.len() - 1);
            let bottom = l.ys[last] + self.items[last].height() - GAP;
            self.scroll = self.scroll.max((bottom - l.view).min(top));
            self.settle(true);
        }
    }

    /// Does what choosing the chosen card does, if anything.
    fn choose(&mut self) -> bool {
        if let Some(Item::Map(row)) = self.items.get(self.selected) {
            let row = row.clone();
            match map::choose(&row) {
                // (Stopped by the lock: to that, which says so.)
                map::Did::Nothing if row.locked() => {
                    let lock = |i: &Item| matches!(i, Item::Map(map::Row::Lock(_)));
                    let Some(at) = self.items.iter().position(lock) else {
                        return false;
                    };
                    self.selected = at;
                    self.settle(true);
                }
                map::Did::Nothing => return false,
                map::Did::Changed => {
                    self.refresh();
                    // (Moved among the others, its own row stays chosen; at
                    // an end of them the place's.)
                    if let map::Row::StopDo { place, .. } = row {
                        let find = |of: &dyn Fn(&map::Row) -> bool| {
                            let is = |i: &Item| matches!(i, Item::Map(r) if of(r));
                            self.items.iter().position(is)
                        };
                        let its = |r: &map::Row| matches!(r, map::Row::Stop { place: p, .. } if *p == place);
                        let at = find(&|r| *r == row).or_else(|| find(&its));
                        self.selected = at.unwrap_or(self.selected);
                    }
                    self.selected = self.selected.min(self.items.len().saturating_sub(1));
                }
                map::Did::Folded => self.show_unfolded(),
                map::Did::Entered => {
                    self.refresh();
                    self.enter_map();
                }
                map::Did::Named => entry::open(self, entry::About::Set),
            }
            return true;
        }
        match self.items.get(self.selected).and_then(Item::action) {
            Some(Action::Expand | Action::Collapse) if self.filter == Filter::Checklist => {
                match &self.items[self.selected] {
                    // (What a search finds stays shown.)
                    Item::Part { part, .. } if self.search.trim().is_empty() => {
                        if config().simple {
                            checklist::fold_only(*part);
                        } else {
                            checklist::fold(*part);
                        }
                        self.show_unfolded();
                    }
                    // (Under a search only those of a line found by its
                    // name fold.)
                    Item::Head(head) => {
                        checklist::head_folded(head);
                        self.show_unfolded();
                    }
                    Item::Unfold(open) => {
                        checklist::fold_all(*open);
                        self.refresh();
                        self.settle(true);
                    }
                    Item::AimHead(open) => {
                        let next = !*open;
                        change_config(|c| c.aims = next, "checklist_closest", on_off(next));
                        self.refresh();
                        self.settle(true);
                    }
                    Item::NearHead(open) => {
                        let next = !*open;
                        change_config(|c| c.near = next, "checklist_nearby", on_off(next));
                        self.refresh();
                        self.settle(true);
                    }
                    _ => return false,
                }
            }
            Some(Action::Enter) => self.go_in(),
            Some(Action::Look) => return album::open(self),
            Some(Action::Guide) => {
                let place = match self.items.get(self.selected) {
                    Some(Item::Aim(aim)) => Some(aim.place),
                    Some(Item::Near(n)) => Some(n.place),
                    _ => None,
                };
                if let Some(place) = place.filter(|&p| guide::can(p)) {
                    guide::toggle(place);
                }
                self.refresh();
            }
            Some(Action::View) => {
                let next = !config().simple;
                let value = if next { "simple" } else { "full" };
                change_config(|c| c.simple = next, "checklist_view", value);
                self.refresh();
                self.settle(true);
            }
            Some(Action::Order) => {
                let next = !config().near_first;
                let value = if next { "distance" } else { "name" };
                map::order_anew();
                change_config(|c| c.near_first = next, "places_order", value);
                self.refresh();
                self.settle(true);
            }
            Some(Action::Trip(act)) => {
                match act {
                    trip::Act::Go(kind) => {
                        let of = match self.filter {
                            Filter::Map => trip::Of::Page,
                            _ => trip::Of::Line(self.line),
                        };
                        trip::go(kind, of);
                    }
                    trip::Act::Stop => guide::stop("the trip was ended"),
                    trip::Act::Skip => trip::skip(),
                }
                self.refresh();
                // (It began or ended: its first row is chosen.)
                if act != trip::Act::Skip || !trip::on() {
                    let first = self.items.iter().position(|i| matches!(i, Item::Trip(_)));
                    self.selected = first.unwrap_or(self.selected);
                }
                self.selected = self.selected.min(self.items.len().saturating_sub(1));
                self.settle(true);
            }
            Some(
                Action::Show(_) | Action::Lock(_) | Action::Drop | Action::Move | Action::Begin,
            ) => {
                return false;
            }
            Some(Action::Unveil) => {
                if let Some(Item::Step(step)) = self.items.get(self.selected) {
                    checklist::unveil(step);
                }
                self.refresh();
            }
            Some(Action::Expand) => self.hide_as(Hidden::Listed(BTreeSet::new())),
            Some(Action::Collapse) => self.hide_as(Hidden::Folded),
            Some(Action::Reveal(id) | Action::Conceal(id)) => {
                if let Hidden::Listed(shown) = &mut self.hidden
                    && !shown.insert(id)
                {
                    shown.remove(&id);
                }
                // The card stays where it was, and chosen.
                self.refresh();
                self.settle(true);
            }
            Some(Action::Mark(id, on)) => {
                // It goes to the others like it now: the next one is chosen.
                let one = |i: &Item| matches!(i, Item::One { .. } | Item::Masked { .. });
                let next = (self.items[self.selected + 1..].iter().find(|&i| one(i)))
                    .or_else(|| self.items[..self.selected].iter().rfind(|&i| one(i)))
                    .and_then(Item::ident);
                tick_by_hand(id, on);
                self.refresh();
                self.selected = found_again(&self.items, next, self.selected);
                self.settle(true);
            }
            Some(Action::Read) => {
                checklist::read(config(), true);
                self.refresh();
            }
            Some(Action::Tick(tick)) => {
                match self.items.get(self.selected) {
                    Some(Item::Count(goal)) => checklist::ticked(goal, tick),
                    Some(Item::Head(head) | Item::Every(head)) => {
                        checklist::head_ticked(head, tick);
                    }
                    Some(Item::Step(step)) => checklist::step_ticked(step, tick),
                    _ => {}
                }
                self.refresh();
            }
            Some(Action::Timer(on)) => {
                if let Some(Item::Step(step)) = self.items.get(self.selected)
                    && let Some(place) = map::place_of_step(&step.place_key())
                {
                    map::cooldown::set(place, on);
                }
                self.refresh();
            }
            None => return false,
        }
        true
    }

    /// The chosen line of the checklist has one more, or one less; false
    /// when there is none or it cannot.
    fn count(&mut self, more: bool) -> bool {
        let done = match self.items.get(self.selected) {
            Some(Item::Count(goal)) if checklist::numbers_by_hand() => {
                checklist::stepped(goal, more)
            }
            _ => false,
        };
        if done {
            self.refresh();
        }
        done
    }

    /// Left or right on the checklist: between its columns, its parts folded
    /// or unfolded, and one less or one more of the number chosen; `again`
    /// when it repeats, held. False when it did nothing.
    fn sideways(&mut self, more: bool, again: bool) -> bool {
        if self.filter == Filter::Map {
            return match self.items.get(self.selected) {
                Some(Item::Map(row)) if row.unfolded() == Some(!more) => self.choose(),
                Some(Item::Map(_)) if !more => {
                    // To the heading it is under.
                    let head = |&i: &usize| matches!(&self.items[i], Item::Map(r) if r.unfolded().is_some());
                    let up = (0..self.selected).rev().find(head);
                    up.map(|i| self.selected = i).is_some()
                }
                _ => more && !again && self.enter_map(),
            };
        }
        if self.filter == Filter::Album {
            return album::sideways(self, more, again);
        }
        if self.filter == Filter::Stats {
            return match (self.deep, more) {
                (true, false) if !again => {
                    self.cross();
                    true
                }
                (false, true) if !again => {
                    matches!(self.items.get(self.selected), Some(Item::StatGroup(_))) && {
                        self.go_in();
                        true
                    }
                }
                _ => false,
            };
        }
        if self.filter != Filter::Checklist {
            return false;
        }
        if self.deep {
            // What folds does first.
            let open = match self.items.get(self.selected) {
                Some(Item::Head(head)) => head.open,
                Some(Item::Map(row)) => row.unfolded(),
                _ => None,
            };
            if open == Some(!more) {
                return self.choose();
            }
            return self.count(more)
                || !again
                    && if more {
                        self.enter_map()
                    } else {
                        self.surface()
                    };
        }
        match self.items.get(self.selected) {
            Some(Item::Goal(_)) if more => self.go_in(),
            Some(Item::Goal(_)) => {
                let part = |&i: &usize| matches!(self.items[i], Item::Part { .. });
                self.selected = (0..self.selected).rev().find(part).unwrap_or(0);
            }
            Some(Item::Part { open, .. }) if *open != more => return self.choose(),
            _ => return false,
        }
        true
    }

    /// Lists what `filter` keeps, or the search as it is now, from the top.
    fn narrow(&mut self, filter: Filter) {
        let filter = filter.or_first(config().achievements);
        if matches!(
            filter,
            Filter::Checklist | Filter::Album | Filter::Stats | Filter::Map
        ) && self.filter != filter
        {
            checklist::read(config(), false);
        }
        self.filter = filter;
        self.album.open = None;
        self.album.col = 0;
        GEAR_FOCUS.store(false, Ordering::Relaxed);
        map::leave();
        map::relist(filter, self.line);
        map::follow(None, true);
        self.deep = false;
        if filter == Filter::Map {
            // (Its rows go by where the player is.)
            map::me_now();
        }
        self.refresh();
        self.selected = 0;
        self.scroll = 0.0;
        if filter == Filter::Checklist {
            // The line shown last, or the first one the search found.
            let goals = |key: Option<&str>| {
                self.items.iter().position(
                    |i| matches!(i, Item::Goal(g) if key.is_none_or(|key| g.line.key == key)),
                )
            };
            let line = goals(Some(self.line));
            let searched = !self.search.trim().is_empty();
            self.selected = line
                .or_else(|| goals(None).filter(|_| searched))
                .unwrap_or(0);
            self.show_line();
            self.go_on();
            map::relist(filter, self.line);
            self.size_map();
            map::show_line(true);
        }
        if filter == Filter::Stats {
            let group = self.group;
            let at = |key: Option<&str>| {
                self.items.iter().position(
                    |i| matches!(i, Item::StatGroup(g) if key.is_none_or(|key| g.key == key)),
                )
            };
            self.selected = at(Some(group)).or_else(|| at(None)).unwrap_or(0);
            self.group = "";
            self.show_line();
            if self.group.is_empty() {
                self.group = group;
            }
        }
        if filter == Filter::Album {
            // The part shown last, or the first one the search found.
            let at = |key: Option<&str>| {
                self.items.iter().position(
                    |i| matches!(i, Item::AlbumSection(s) if key.is_none_or(|key| s.key == key)),
                )
            };
            self.selected = at(Some(self.album.section))
                .or_else(|| at(None))
                .unwrap_or(0);
            self.other.selected = 0;
            self.other.scroll = 0.0;
        }
        if filter == Filter::Map {
            // (The first under the trips and the own route: Right is into the map.)
            let lock = |i: &Item| matches!(i, Item::Map(map::Row::Lock(_)));
            self.selected = self.items.iter().position(lock).unwrap_or(0);
            map::arrive();
        }
        self.settle(true);
    }

    fn close(&mut self) {
        self.open = false;
        OPEN.store(false, Ordering::Release);
        leave_arrange(self);
        welcome::closed(self);
        self.settings = None;
        GEAR_FOCUS.store(false, Ordering::Relaxed);
        CAPTURING.store(false, Ordering::Relaxed);
        map::leave();
        *LAST.lock().unwrap_or_else(PoisonError::into_inner) = None;
        *PAGE.lock().unwrap_or_else(PoisonError::into_inner) = None;
        self.album.open = None;
        album::let_go();
        map_page::let_go();
        pattern::let_go();
        photos::let_go();
        host().hide_board();
    }
}

/// What the page shows, gathered when it changes.
#[derive(Clone)]
struct BoardData {
    /// On another screen than the game's: whether it only shows there.
    aside: Option<bool>,
    /// Our places are on the game's own map now, and its filter is what the
    /// page's key opens.
    games_map: bool,
    items: Vec<Item>,
    got: Progress,
    config: Config,
    names: BTreeMap<u32, Entry>,
    selected: usize,
    scroll: f32,
    filter: Filter,
    search: String,
    /// The search box was clicked (see `Board::focus`).
    focus: bool,
    /// All of the search is selected (see `Board::all`).
    all: bool,
    keyboard: Option<Osk>,
    cursor: usize,
    /// The gear's page, when it shows.
    settings: Option<Settings>,
    /// The welcome window, when it shows.
    welcome: Option<Welcome>,
    /// The editor of the places, when it shows.
    arrange: Option<Arrange>,
    /// What is typed over the page, and what else can be done with the
    /// place chosen (see `Board`).
    entry: Option<entry::Entry>,
    more: Option<usize>,
    /// The d-pad is on the gear: no card shows chosen.
    on_gear: bool,
    /// How far the checklist is, when it is what shows.
    whole: Option<checklist::Whole>,
    /// The map's places found, of how many, when its tab shows.
    found: Option<(u32, u32)>,
    /// The map's tab shows without the map's pack (told in the header).
    no_pack: bool,
    /// The map is gone into.
    on_map: bool,
    /// The search's button shows the photo of the place chosen in the list.
    photo: bool,
    /// A large photo of several shows: the sides turn it.
    turns: bool,
    /// Where the player is is known.
    here: bool,
    /// What shows pressed.
    pressed: Option<Press>,
    device: Device,
    /// The checklist's other column, whether the right one is gone into, and
    /// the line it is of (see `Board`).
    other: Column,
    deep: bool,
    line: Option<checklist::Goal>,
    /// The statistics' group the right column shows, when they do.
    group: Option<&'static str>,
    album: album::At,
    icons: BTreeMap<u32, std::sync::Arc<paint::Icon>>,
    offset: i64,
}

impl BoardData {
    fn place(&self) -> Place {
        match (self.whole.is_some(), self.deep) {
            _ if self.settings.is_some() => Place::List,
            (_, false) if self.filter.columns() => Place::Left,
            (_, true) if self.filter.columns() => Place::Right,
            (true, false) => Place::Left,
            (true, true) => inner_place(self.line.as_ref().map_or("", |l| l.line.key)),
            _ if self.found.is_some() => Place::Layers,
            _ => Place::List,
        }
    }

    /// Where the map is, on the page for an output of `size` units.
    fn map_rect(&self, size: (f32, f32)) -> Option<map_page::Rect> {
        if self.settings.is_some() || self.keyboard.is_some() || self.entry.is_some() {
            return None;
        }
        let l = layout(&[], size, Place::Right);
        let line = self.line.as_ref().map_or("", |l| l.line.key);
        map_rect(self.filter, line, (l.bw, l.bh))
    }
}

/// What was last used, for the button prompts.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Device {
    Keys,
    Xbox,
    PlayStation,
}

fn device_now() -> Device {
    match host().last_input() {
        Some(LastInput::Pad) => Device::Xbox,
        Some(LastInput::PlayStationPad) => Device::PlayStation,
        _ => Device::Keys,
    }
}

/// A button prompt (drawn here, in no pad maker's own artwork).
#[derive(Debug, Clone, PartialEq)]
enum Glyph {
    /// A face button with its letter in its colour (Xbox's A, B).
    Face(char, paint::Rgb),
    /// PlayStation's cross, circle, triangle and square.
    Cross,
    Circle,
    Triangle,
    Square,
    /// A shoulder button (LB, R1, ...).
    Shoulder(&'static str),
    /// The d-pad (PlayStation's with `true`).
    Dpad(bool),
    /// The round button in a pad's middle (PlayStation's with `true`).
    Guide(bool),
    /// A key.
    Key(String),
    /// The mouse.
    Mouse,
}

const GLYPH_DARK: paint::Rgb = [0x3a, 0x3a, 0x40];
const GLYPH_LIGHT: paint::Rgb = [0xf4, 0xf4, 0xf6];

/// The game's own pictures of its buttons, as read so far.
static PICTURES: Mutex<Vec<((bool, u32), Arc<larp_formats::gfx::Picture>)>> =
    Mutex::new(Vec::new());

/// The game's own picture for `g` (the one its prompts show, as VODKA draws
/// them for a PlayStation pad), once the game has loaded its button
/// pictures; `None` for keys and the mouse, which it has none of.
fn game_picture(g: &Glyph) -> Option<Arc<larp_formats::gfx::Picture>> {
    let (playstation, number) = match g {
        Glyph::Face('A', _) => (false, 30),
        Glyph::Face('B', _) => (false, 31),
        Glyph::Cross => (true, 30),
        Glyph::Circle => (true, 31),
        Glyph::Face('X', _) => (false, 32),
        Glyph::Face('Y', _) => (false, 33),
        Glyph::Square => (true, 32),
        Glyph::Triangle => (true, 33),
        Glyph::Shoulder("LT") => (false, 35),
        Glyph::Shoulder("RT") => (false, 37),
        Glyph::Shoulder("L2") => (true, 35),
        Glyph::Shoulder("R2") => (true, 37),
        Glyph::Shoulder("LB") => (false, 34),
        Glyph::Shoulder("RB") => (false, 36),
        Glyph::Shoulder("L1") => (true, 34),
        Glyph::Shoulder("R1") => (true, 36),
        Glyph::Dpad(playstation) => (*playstation, 10),
        Glyph::Shoulder("LS") => (false, 16),
        Glyph::Shoulder("L3") => (true, 16),
        Glyph::Shoulder("MENU") => (false, 38),
        // (PlayStation's Options is drawn here: the redrawn picture has the
        // button under its three lines.)
        _ => return None,
    };
    let mut known = PICTURES.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some((_, picture)) = known.iter().find(|(key, _)| *key == (playstation, number)) {
        return Some(picture.clone());
    }
    let picture = Arc::new(host().button_picture(playstation, number)?);
    known.push(((playstation, number), picture.clone()));
    Some(picture)
}

/// Draws `glyph` with its middle at height `cy` from `x`; its width.
fn glyph(c: &mut paint::Canvas, g: &Glyph, x: f32, cy: f32, k: f32) -> f32 {
    let r = 13.0 * k;
    if let Some(picture) = game_picture(g) {
        let w = c.picture(&picture, x, cy, 2.0 * r);
        if w > 0.0 {
            return w;
        }
    }
    match g {
        // PlayStation's Options: three lines, as its prompts show it.
        Glyph::Shoulder("OPTIONS") => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            let (half, t) = (6.5 * k, 2.2 * k);
            for dy in [-5.0, 0.0, 5.0] {
                let y = cy + dy * k;
                c.rounded(
                    x + r - half,
                    y - t / 2.0,
                    x + r + half,
                    y + t / 2.0,
                    t / 2.0,
                    GLYPH_LIGHT,
                );
            }
            2.0 * r
        }
        Glyph::Face(letter, rgb) => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            let f = paint::font(17.0 * k, 700);
            let s = letter.to_string();
            let w = c.width(&s, f);
            c.text(x + r - w / 2.0, cy - 12.5 * k, &s, f, *rgb);
            2.0 * r
        }
        Glyph::Cross => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            let (d, t) = (5.5 * k, 2.6 * k);
            let blue = [0x7c, 0xb2, 0xe8];
            c.line((x + r - d, cy - d), (x + r + d, cy + d), t, blue);
            c.line((x + r - d, cy + d), (x + r + d, cy - d), t, blue);
            2.0 * r
        }
        Glyph::Circle => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            c.ring(x + r, cy, 6.0 * k, 2.6 * k, [0xff, 0x6b, 0x6b]);
            2.0 * r
        }
        Glyph::Square => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            let pink = [0xe8, 0x8c, 0xd0];
            let d = 5.5 * k;
            let corners = [
                (x + r - d, cy - d),
                (x + r + d, cy - d),
                (x + r + d, cy + d),
                (x + r - d, cy + d),
            ];
            for i in 0..4 {
                c.line(corners[i], corners[(i + 1) % 4], 2.4 * k, pink);
            }
            2.0 * r
        }
        Glyph::Triangle => {
            c.disc(x + r, cy, r, GLYPH_DARK);
            let green = [0x4f, 0xd1, 0xa5];
            let (top, left, right) = (
                (x + r, cy - 6.5 * k),
                (x + r - 6.5 * k, cy + 5.0 * k),
                (x + r + 6.5 * k, cy + 5.0 * k),
            );
            c.line(top, left, 2.4 * k, green);
            c.line(left, right, 2.4 * k, green);
            c.line(right, top, 2.4 * k, green);
            2.0 * r
        }
        Glyph::Shoulder(name) => {
            let f = paint::font(13.0 * k, 700);
            let w = c.width(name, f) + 16.0 * k;
            c.rounded(x, cy - 11.0 * k, x + w, cy + 11.0 * k, 6.0 * k, GLYPH_DARK);
            c.text(x + 8.0 * k, cy - 9.5 * k, name, f, GLYPH_LIGHT);
            w
        }
        Glyph::Dpad(_) => {
            let (a, t) = (12.0 * k, 4.2 * k);
            c.disc(x + r, cy, r, GLYPH_DARK);
            let light = [0xd0, 0xd0, 0xd6];
            c.rounded(
                x + r - t,
                cy - a + 3.0 * k,
                x + r + t,
                cy + a - 3.0 * k,
                1.5 * k,
                light,
            );
            c.rounded(
                x + r - a + 3.0 * k,
                cy - t,
                x + r + a - 3.0 * k,
                cy + t,
                1.5 * k,
                light,
            );
            2.0 * r
        }
        Glyph::Guide(playstation) => {
            round_button::draw(c, *playstation, (x + r, cy), r, pal().white, gui::ink());
            2.0 * r
        }
        Glyph::Key(name) => {
            // As VODKA draws key caps into the game's prompts: a white cap,
            // black lettering.
            let f = paint::font(13.0 * k, 700);
            let w = (c.width(name, f) + 14.0 * k).max(26.0 * k);
            c.rounded(x, cy - 13.0 * k, x + w, cy + 13.0 * k, 4.5 * k, pal().white);
            let tw = c.width(name, f);
            c.text(x + (w - tw) / 2.0, cy - 9.5 * k, name, f, gui::ink());
            w
        }
        Glyph::Mouse => {
            let (w, h) = (17.0 * k, 25.0 * k);
            c.rounded(x, cy - h / 2.0, x + w, cy + h / 2.0, w / 2.0, pal().white);
            c.line(
                (x + w / 2.0, cy - h / 2.0 + 3.5 * k),
                (x + w / 2.0, cy - 3.0 * k),
                1.8 * k,
                gui::ink(),
            );
            c.line(
                (x + 1.0 * k, cy - 3.0 * k),
                (x + w - 1.0 * k, cy - 3.0 * k),
                1.4 * k,
                gui::ink(),
            );
            w
        }
    }
}

/// Glyphs, then `label`, from `x`; where the next starts.
fn prompt(
    c: &mut paint::Canvas,
    glyphs: &[Glyph],
    label: &str,
    x: f32,
    cy: f32,
    k: f32,
    rgb: paint::Rgb,
) -> f32 {
    pressed_prompt(c, glyphs, label, x, cy, k, rgb, &[])
}

/// A prompt whose glyphs at `pressed` (indices) are shown pressed: smaller,
/// on a light, with the label lit.
#[allow(clippy::too_many_arguments)]
fn pressed_prompt(
    c: &mut paint::Canvas,
    glyphs: &[Glyph],
    label: &str,
    x: f32,
    cy: f32,
    k: f32,
    rgb: paint::Rgb,
    pressed: &[usize],
) -> f32 {
    let mut x = x;
    for (i, g) in glyphs.iter().enumerate() {
        x += pressed_glyph(c, g, x, cy, k, pressed.contains(&i)) + 5.0 * k;
    }
    let f = paint::font(17.0 * k, 400);
    let rgb = if pressed.is_empty() { rgb } else { pal().white };
    // The small letters' middle at the glyphs' middle; Chinese, Japanese and
    // Korean fill the whole line, a little higher up.
    let tall = label.chars().any(|ch| ch >= '\u{2e80}');
    let up = if tall { 12.7 } else { 14.0 };
    c.text(x + 3.0 * k, cy - up * k, label, f, rgb);
    x + 3.0 * k + c.width(label, f)
}

/// One prompt of the page's foot: its glyphs, those of them pressed and its
/// word. Where there is no room for all, those of the lowest `keep` go.
struct Hint<'a> {
    glyphs: &'a [Glyph],
    word: &'a str,
    lit: Vec<usize>,
    keep: u8,
}

/// Paints `hints` from `x0` on, `gap` apart, none past `x1`: without some of
/// them where the page is narrow, then smaller. Where the last of them ends.
fn paint_hints(
    c: &mut paint::Canvas,
    mut hints: Vec<Hint>,
    (x0, x1): (f32, f32),
    cy: f32,
    k: f32,
    gap: f32,
) -> f32 {
    hints.retain(|h| !h.glyphs.is_empty());
    let long = |c: &mut paint::Canvas, hints: &[Hint]| {
        let all = hints.iter().map(|h| prompt_width(c, h.glyphs, h.word, k));
        all.sum::<f32>() + gap * k * hints.len().saturating_sub(1) as f32
    };
    let mut wide = long(c, &hints);
    while wide > x1 - x0 {
        let least = hints.iter().map(|h| h.keep).min();
        let Some(least) = least.filter(|&l| hints.iter().any(|h| h.keep > l)) else {
            break;
        };
        let at = hints.iter().rposition(|h| h.keep == least);
        hints.remove(at.unwrap_or_default());
        wide = long(c, &hints);
    }
    let k = k * ((x1 - x0) / wide.max(1.0)).min(1.0);
    let mut x = x0;
    for (i, h) in hints.iter().enumerate() {
        x += if i > 0 { gap * k } else { 0.0 };
        x = pressed_prompt(c, h.glyphs, h.word, x, cy, k, pal().muted, &h.lit);
    }
    x
}

/// The one prompt of a page that only shows on another screen, in the middle
/// of its foot: what gives it the keys and the pad, as it is on what the
/// player uses. Where it ends. (Over the game's own map that opens the filter
/// there, and says so.)
fn paint_taker(c: &mut paint::Canvas, d: &BoardData, (x0, x1): (f32, f32), cy: f32, k: f32) -> f32 {
    let on = [d.device, Device::Keys, Device::Xbox];
    let glyphs = on.map(|device| map_page::opener(&d.config, device));
    let Some(glyphs) = glyphs.iter().find(|g| !g.is_empty()) else {
        return x0;
    };
    let word = if d.games_map {
        "@el_filter"
    } else {
        "@second_take"
    };
    let word = checklist::word(d.config.lang, word);
    let side = 18.0 * k;
    let room = x1 - x0 - side * 2.0;
    let large = k * 1.25;
    let wide = prompt_width(c, glyphs, word, large);
    let large = large * (room / wide.max(1.0)).min(1.0);
    let wide = prompt_width(c, glyphs, word, large);
    let x = (x0 + x1 - wide) / 2.0;
    let (r, line) = (21.0 * k, 1.5 * k);
    let (left, right) = (x - side, x + wide + side);
    let accent = accent_of(&d.config);
    c.rounded(left, cy - r, right, cy + r, r, accent);
    c.rounded(
        left + line,
        cy - r + line,
        right - line,
        cy + r - line,
        r - line,
        pal().page,
    );
    pressed_prompt(c, glyphs, word, x, cy, large, pal().white, &[]);
    right
}

/// `glyph`, or pressed: the same room, a light behind it and the glyph
/// pushed in (smaller).
fn pressed_glyph(c: &mut paint::Canvas, g: &Glyph, x: f32, cy: f32, k: f32, pressed: bool) -> f32 {
    if !pressed {
        return glyph(c, g, x, cy, k);
    }
    let w = match paint::Canvas::new(1, 1) {
        Some(mut scratch) => glyph(&mut scratch, g, -1000.0, -1000.0, k),
        None => 26.0 * k,
    };
    let r = 13.0 * k;
    let halo = 4.0 * k;
    c.rounded(
        x - halo,
        cy - r - halo,
        x + w + halo,
        cy + r + halo,
        r + halo,
        PRESS_LIGHT,
    );
    let small = 0.82;
    let inner = match paint::Canvas::new(1, 1) {
        Some(mut scratch) => glyph(&mut scratch, g, -1000.0, -1000.0, k * small),
        None => w * small,
    };
    glyph(c, g, x + (w - inner) / 2.0, cy, k * small);
    w
}

/// The move mark, `r` from its middle at `(cx, cy)` to each arrow's tip:
/// a cross with an arrow at each end (the editor of the places).
pub(crate) fn move_mark(c: &mut paint::Canvas, (cx, cy): (f32, f32), r: f32, rgb: paint::Rgb) {
    let t = (r * 0.22).max(1.0);
    c.line((cx - r * 0.6, cy), (cx + r * 0.6, cy), t, rgb);
    c.line((cx, cy - r * 0.6), (cx, cy + r * 0.6), t, rgb);
    let (head, half) = (r * 0.45, r * 0.4);
    for (dx, dy) in [(1.0, 0.0), (-1.0, 0.0), (0.0, 1.0), (0.0, -1.0)] {
        let (bx, by) = (cx + dx * (r - head), cy + dy * (r - head));
        c.polygon(
            &[
                (cx + dx * r, cy + dy * r),
                (bx - dy * half, by + dx * half),
                (bx + dy * half, by - dx * half),
            ],
            rgb,
        );
    }
}

/// The button to the editor of the places, filled with the accent (lighter
/// when `pressed`): the move mark, then `label`; its right end and middle at
/// `(right, cy)`, `high` tall (in pixels). Where its left end is.
pub(crate) fn arrange_button(
    c: &mut paint::Canvas,
    (right, cy): (f32, f32),
    label: &str,
    (f, high): (paint::Font, f32),
    accent: paint::Rgb,
    pressed: bool,
) -> f32 {
    let r = high * 0.27;
    let (pad, gap) = (high * 0.42, high * 0.26);
    let x0 = right - (pad + 2.0 * r + gap + c.width(label, f) + high * 0.5);
    let back = if pressed {
        paint::mix(accent, pal().white, 0.3)
    } else {
        accent
    };
    c.rounded(
        x0,
        cy - high / 2.0,
        right,
        cy + high / 2.0,
        high / 2.0,
        back,
    );
    let dark = gui::on(accent);
    move_mark(c, (x0 + pad + r, cy), r, dark);
    c.text(x0 + pad + 2.0 * r + gap, small_top(cy, f), label, f, dark);
    x0
}

/// The accent's mark at a row's left, `[x0, y0, x1, y1]` (pixels), that
/// tells it apart: the editor of the places.
pub(crate) fn feature_stripe(
    c: &mut paint::Canvas,
    [x0, y0, x1, y1]: [f32; 4],
    accent: paint::Rgb,
) {
    c.rounded(x0, y0, x1, y1, (x1 - x0) / 2.0, accent);
}

/// How wide `prompt` would draw.
fn prompt_width(c: &mut paint::Canvas, glyphs: &[Glyph], label: &str, k: f32) -> f32 {
    let mut scratch = match paint::Canvas::new(1, 1) {
        Some(s) => s,
        None => return 0.0,
    };
    let mut x = 0.0;
    for g in glyphs {
        x += glyph(&mut scratch, g, -1000.0, -1000.0, k) + 5.0 * k;
    }
    x + 3.0 * k + c.width(label, paint::font(17.0 * k, 400))
}

/// The light behind a pressed prompt.
const PRESS_LIGHT: paint::Rgb = [0x5c, 0x5c, 0x66];

/// What was just pressed on the page, shown pressed for a moment (as the
/// game's own prompts do).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Press {
    Confirm,
    Back,
    Search,
    PageUp,
    PageDown,
    FilterBack,
    Filter,
    /// The gear's button (X, the square).
    Gear,
    /// The d-pad or the arrow keys, each way.
    Up,
    Down,
    Left,
    Right,
    /// A key of the on-screen keyboard: its first cell's row and column.
    Key(usize, usize),
}

/// How long a press shows.
const PRESS_SHOWN: Duration = Duration::from_millis(170);

/// Shows `press` pressed, and the page again once it is let go.
fn press(b: &mut Board, press: Press) {
    let at = std::time::Instant::now();
    b.pressed = Some((press, at));
    std::thread::spawn(move || {
        std::thread::sleep(PRESS_SHOWN + Duration::from_millis(15));
        let still = {
            let b = board();
            b.open && b.pressed.is_some_and(|(_, when)| when == at)
        };
        if still {
            show_board();
        }
    });
}

/// The glyphs of the page's prompts, for what was last used.
struct Prompts {
    /// The gear's page (a pad's; a mouse clicks the gear).
    menu: Vec<Glyph>,
    choose: Vec<Glyph>,
    confirm: Vec<Glyph>,
    page: Vec<Glyph>,
    back: Vec<Glyph>,
    /// The filters before and after (or the next one).
    filter: Vec<Glyph>,
    /// The search's on-screen keyboard (a pad's only), and its key.
    search: Vec<Glyph>,
    find: Vec<Glyph>,
    /// The arrow over the game to a place, and a place's code.
    guide: Vec<Glyph>,
    code: Vec<Glyph>,
    /// What else can be done with a place (the map's only).
    more: Vec<Glyph>,
    /// On the on-screen keyboard: the space, erasing, the cursor left and
    /// right, the symbols, the accents, capitals and done.
    space: Vec<Glyph>,
    erase: Vec<Glyph>,
    cursor: [Vec<Glyph>; 2],
    symbols: Vec<Glyph>,
    accents: Vec<Glyph>,
    caps: Vec<Glyph>,
    done: Vec<Glyph>,
}

/// Those of the menu, and of its on-screen keyboard.
fn glyphs(device: Device, config: &Config) -> Prompts {
    glyphs_of(device, config, &config.binds)
}

/// Those that are always the same: of the welcome window, the editor of the
/// places and the filter over the game's map.
fn glyphs_own(device: Device, config: &Config) -> Prompts {
    glyphs_of(device, config, &binds::OWN)
}

/// Those of the menu's map, while it has the pad.
fn glyphs_map(device: Device, config: &Config) -> Prompts {
    use binds::{
        MAP_CODE, MAP_GUIDE, MAP_MARK, MAP_ME, MAP_MORE, MAP_PHOTO, MAP_TAB_BACK, MAP_TAB_NEXT,
        ZOOM_IN, ZOOM_OUT,
    };
    let on = |i: usize| bound(device, &config.binds, i);
    let (own, pad) = (glyphs(device, config), device != Device::Keys);
    let menu = own.menu.clone().into_iter();
    let mut page = on(ZOOM_OUT);
    page.extend(on(ZOOM_IN));
    Prompts {
        confirm: on(MAP_MARK),
        page,
        search: on(MAP_PHOTO),
        guide: on(MAP_GUIDE),
        code: on(MAP_CODE),
        more: on(MAP_MORE),
        caps: on(MAP_ME),
        filter: {
            let mut tabs = on(MAP_TAB_BACK);
            if device == Device::Keys {
                tabs.clear();
            }
            tabs.extend(on(MAP_TAB_NEXT));
            tabs
        },
        // (The settings' button may be another thing's here.)
        menu: menu.filter(|_| config.binds.opens_settings(pad)).collect(),
        ..own
    }
}

/// Those of the page as it is now.
fn glyphs_now(d: &BoardData) -> Prompts {
    if d.on_map {
        glyphs_map(d.device, &d.config)
    } else {
        glyphs(d.device, &d.config)
    }
}

/// What the action `i` (of `binds::ACTS`) is on; nothing where on none.
fn bound(device: Device, binds: &binds::Binds, i: usize) -> Vec<Glyph> {
    (binds.of(i, device != Device::Keys))
        .glyph(device == Device::PlayStation)
        .into_iter()
        .collect()
}

fn glyphs_of(device: Device, config: &Config, binds: &binds::Binds) -> Prompts {
    use binds::{CODE, ERASE, GUIDE, PAGE_DOWN, PAGE_UP, SEARCH, SETTINGS, TAB_BACK, TAB_NEXT};
    let on = |i: usize| bound(device, binds, i);
    let mut page = on(PAGE_UP);
    page.extend(on(PAGE_DOWN));
    let keys = device == Device::Keys;
    if keys {
        let mut back = vec![Glyph::Key("Esc".into())];
        if let Some(key) = config.key {
            back.push(Glyph::Key(key_text(key, config.key_mods)));
        }
        return Prompts {
            menu: on(SETTINGS),
            choose: vec![Glyph::Key("↑".into()), Glyph::Key("↓".into()), Glyph::Mouse],
            confirm: vec![Glyph::Key("Enter".into()), Glyph::Mouse],
            page,
            back,
            filter: on(TAB_NEXT),
            search: Vec::new(),
            find: on(SEARCH),
            guide: on(GUIDE),
            code: on(CODE),
            more: Vec::new(),
            space: Vec::new(),
            erase: vec![Glyph::Key("⌫".into())],
            cursor: [vec![Glyph::Key("←".into())], vec![Glyph::Key("→".into())]],
            symbols: Vec::new(),
            accents: Vec::new(),
            caps: Vec::new(),
            done: vec![Glyph::Key("Enter".into())],
        };
    }
    let playstation = device == Device::PlayStation;
    let mut filter = on(TAB_BACK);
    filter.extend(on(TAB_NEXT));
    Prompts {
        menu: on(SETTINGS),
        choose: vec![Glyph::Dpad(playstation)],
        confirm: vec![pad_glyph(0x1000, playstation)],
        page,
        back: vec![pad_glyph(0x2000, playstation)],
        filter,
        search: on(SEARCH),
        find: Vec::new(),
        guide: on(GUIDE),
        // (The settings' button, as long as there is one to tell.)
        code: on(SETTINGS),
        more: Vec::new(),
        space: on(ERASE + 1),
        erase: on(ERASE),
        cursor: [on(ERASE + 2), on(ERASE + 3)],
        symbols: on(ERASE + 4),
        accents: on(ERASE + 5),
        caps: on(ERASE + 6),
        done: on(ERASE + 7),
    }
}

/// What an action is called in the prompts.
fn action_word(lang: Lang, action: Action) -> &'static str {
    let words = words(lang);
    match action {
        Action::Expand => words.expand,
        Action::Collapse => words.collapse,
        Action::Reveal(_) => words.show,
        Action::Conceal(_) => words.conceal,
        Action::Mark(_, true) => checklist::word(lang, "@tick"),
        Action::Mark(_, false) => checklist::word(lang, "@untick"),
        Action::Read => checklist::word(lang, "@load"),
        Action::Enter => checklist::word(lang, "@enter"),
        Action::Show(true) => checklist::word(lang, "@show"),
        Action::Show(false) => words.conceal,
        Action::Lock(true) => checklist::word(lang, "@lock"),
        Action::Lock(false) => checklist::word(lang, "@unlock"),
        Action::Unveil => words.show,
        Action::Drop => checklist::word(lang, "@drop"),
        Action::Move => checklist::word(lang, "@move"),
        Action::Begin => checklist::word(lang, "@enc_start"),
        Action::Look => checklist::word(lang, "@details"),
        Action::Tick(checklist::Tick::Need) => checklist::word(lang, "@tick"),
        Action::Tick(checklist::Tick::All) => checklist::word(lang, "@tick_all"),
        Action::Tick(checklist::Tick::Off) => checklist::word(lang, "@untick"),
        Action::Timer(on) => checklist::word(lang, map::timer_word(on)),
        Action::Guide => checklist::word(lang, "@guide"),
        Action::View => checklist::word(lang, "@view"),
        Action::Order => checklist::word(lang, "@order"),
        Action::Trip(trip::Act::Go(_)) => checklist::word(lang, "@trip_go"),
        Action::Trip(trip::Act::Stop) => checklist::word(lang, "@trip_stop"),
        Action::Trip(trip::Act::Skip) => checklist::word(lang, "@trip_skip"),
    }
}

/// A magnifying glass `size` across, its middle at `(cx, cy)`.
fn magnifier(c: &mut paint::Canvas, cx: f32, cy: f32, size: f32, rgb: paint::Rgb) {
    let r = size * 0.32;
    let (gx, gy) = (cx - size * 0.1, cy - size * 0.1);
    c.ring(gx, gy, r, size * 0.11, rgb);
    let d = r * 0.72;
    c.line(
        (gx + d, gy + d),
        (cx + size * 0.42, cy + size * 0.42),
        size * 0.13,
        rgb,
    );
}

/// Where the filters' tabs were last painted, left and right on the page
/// at 1080 rows, for a click.
/// Where the search shows, left to right in 1080 units.
static SEARCH_SPOT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

static TAB_SPOTS: Mutex<Vec<(f32, f32, Filter)>> = Mutex::new(Vec::new());
static GPS_SPOT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));

/// A "?" in a tile, for what is not to be seen yet.
fn question(c: &mut paint::Canvas, cx: f32, cy: f32, k: f32) {
    let q_f = paint::font(38.0 * k, 600);
    let qw = c.width("?", q_f);
    c.text(cx - qw / 2.0, cy - 26.0 * k, "?", q_f, pal().muted);
}

/// A fold's arrow, `r` from its middle to its tips: down when unfolded, else
/// to the right.
fn chevron(c: &mut paint::Canvas, (cx, cy): (f32, f32), r: f32, down: bool, rgb: paint::Rgb) {
    let h = r * 0.55;
    let at = |along: f32, out: f32| {
        if down {
            (cx + along, cy + out)
        } else {
            (cx + out, cy + along)
        }
    };
    let t = r * 0.42;
    c.line(at(-r, -h), at(0.0, h), t, rgb);
    c.line(at(0.0, h), at(r, -h), t, rgb);
}

/// A bar from `x0` to `x1` at `y`, `part` of it filled.
fn progress_bar(
    c: &mut paint::Canvas,
    (x0, x1): (f32, f32),
    y: f32,
    k: f32,
    part: f32,
    rgb: paint::Rgb,
) {
    let t = 5.0 * k;
    c.rounded(x0, y, x1, y + t, t / 2.0, pal().track);
    if part > 0.0 {
        let fill = ((x1 - x0) * part.min(1.0)).max(t);
        c.rounded(x0, y, x0 + fill, y + t, t / 2.0, rgb);
    }
}

/// One card (or heading) of the list, its top at `y` on `c`, `w` wide.
#[allow(clippy::too_many_arguments)]
fn paint_item(
    c: &mut paint::Canvas,
    item: &Item,
    y: f32,
    w: f32,
    k: f32,
    d: &BoardData,
    chosen: bool,
) {
    let words = words(d.config.lang);
    let accent = accent_of(&d.config);
    if let Item::Heading(section, n) = item {
        let title = match section {
            Section::Unlocked => words.unlocked_section,
            Section::Locked => words.locked_section,
            Section::Hidden => words.hidden_section,
        };
        c.text(
            4.0 * k,
            y + 16.0 * k,
            &format!("{title} ({n})"),
            paint::font(15.0 * k, 600),
            pal().muted,
        );
        return;
    }
    let open = match item {
        Item::One { got, .. } => got.unlocked(),
        _ => false,
    };
    let left = 0.0;
    let ch = (item.height() - GAP) * k;
    let mut bg = if open { pal().card_done } else { pal().card };
    if chosen {
        bg = paint::mix(bg, pal().white, 0.07);
        c.rounded(left, y, w, y + ch, 9.0 * k, accent);
        c.rounded(
            left + 3.0 * k,
            y + 3.0 * k,
            w - 3.0 * k,
            y + ch - 3.0 * k,
            7.0 * k,
            bg,
        );
    } else {
        c.rounded(left, y, w, y + ch, 9.0 * k, bg);
    }
    let tile = 64.0 * k;
    let (tx, ty) = (left + 12.0 * k, y + (ch - tile) / 2.0);
    let (cx, cy) = (tx + tile / 2.0, ty + tile / 2.0);
    let text_x = tx + tile + 18.0 * k;
    let mut right = w - 18.0 * k;
    let name_f = paint::font(20.0 * k, 600);
    let detail_f = paint::font(16.0 * k, 400);
    let status_f = paint::font(15.0 * k, 400);
    let tile_rgb = if open {
        paint::mix(pal().tile, accent, 0.35)
    } else {
        pal().tile
    };
    // The chosen card's own action, at its right.
    // (Not on another screen while the game is played: nothing presses it.)
    if chosen
        && d.aside != Some(true)
        && let Some(action) = item.action()
    {
        let confirm = glyphs(d.device, &d.config).confirm;
        let label = action_word(d.config.lang, action);
        let pw = prompt_width(c, &confirm, label, k);
        prompt(c, &confirm, label, right - pw, y + ch / 2.0, k, pal().white);
        right -= pw + 24.0 * k;
    }
    match item {
        Item::One { id, got, entry } => {
            match d.icons.get(id) {
                Some(icon) => {
                    c.icon(tx, ty, tile, 8.0 * k, icon, !open);
                    if !open {
                        let (bx, by) = (tx + tile - 12.0 * k, ty + tile - 12.0 * k);
                        c.disc(bx, by, 11.0 * k, GLYPH_DARK);
                        c.lock(bx, by, 13.0 * k, GLYPH_LIGHT, GLYPH_DARK);
                    }
                }
                None => {
                    c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
                    if open {
                        c.trophy(cx, cy, tile * 0.62, pal().white, tile_rgb);
                    } else {
                        c.lock(cx, cy, tile * 0.62, pal().subtle, tile_rgb);
                    }
                }
            }
            let e = entry.clone().unwrap_or_default();
            let name = if e.name.is_empty() {
                format!("#{id}")
            } else {
                e.name
            };
            let bar = !open && got.percent > 0;
            let (name_y, detail_y) = if bar {
                (y + 9.0 * k, y + 36.0 * k)
            } else {
                (y + 16.0 * k, y + 45.0 * k)
            };
            let mut name_room = right - text_x;
            if let Some(p) = e.points {
                let t = format!("{p} {}", words.points);
                c.text_right(
                    right,
                    name_y + 3.0 * k,
                    &t,
                    detail_f,
                    if open { pal().white } else { pal().muted },
                );
                name_room -= c.width(&t, detail_f) + 16.0 * k;
            }
            // (The name comes first: this has what the name leaves.)
            let left = name_room - c.width(&name, name_f) - 16.0 * k;
            name_room -= players::paint(
                c,
                (host().title_id(), *id),
                d.config.lang,
                (text_x + name_room, name_y + 3.0 * k),
                left,
                k,
                accent,
                bg,
            );
            let name = c.fitted(&name, name_f, name_room);
            c.text(
                text_x,
                name_y,
                &name,
                name_f,
                if open { pal().white } else { pal().name_locked },
            );
            let mut detail_room = right - text_x;
            if open {
                let when = if got.when > 0 {
                    format!(
                        "{} {}",
                        words.unlocked_on,
                        when_text(got.when, d.offset, d.config.lang)
                    )
                } else {
                    words.unlocked_on.trim_end_matches(':').to_owned()
                };
                c.text_right(right, detail_y + 1.0 * k, &when, status_f, pal().muted);
                detail_room -= c.width(&when, status_f) + 24.0 * k;
            }
            let detail = c.fitted(&e.detail, detail_f, detail_room);
            c.text(text_x, detail_y, &detail, detail_f, pal().muted);
            if bar {
                let pct = progress_text(got.percent, e.goal);
                let pct_w = c.width("100%", status_f).max(c.width(&pct, status_f));
                let bar_w = (right - text_x - pct_w - 14.0 * k).max(40.0 * k);
                let (by, bt) = (y + 67.0 * k, 6.0 * k);
                c.rounded(text_x, by, text_x + bar_w, by + bt, bt / 2.0, pal().track);
                let fill = (bar_w * f32::from(got.percent) / 100.0).max(bt);
                c.rounded(text_x, by, text_x + fill, by + bt, bt / 2.0, accent);
                c.text_right(right, by - 10.0 * k, &pct, status_f, pal().white);
            }
        }
        Item::Fold(n, _) => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            question(c, cx, cy, k);
            c.text(
                text_x,
                y + 16.0 * k,
                &format!("{} {n}", words.hidden_count),
                name_f,
                pal().white,
            );
            let detail = c.fitted(words.hidden_detail, detail_f, right - text_x);
            c.text(text_x, y + 45.0 * k, &detail, detail_f, pal().muted);
        }
        Item::Masked { got, .. } => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            question(c, cx, cy, k);
            let bar = got.percent > 0;
            let (name_y, detail_y) = if bar {
                (y + 9.0 * k, y + 36.0 * k)
            } else {
                (y + 16.0 * k, y + 45.0 * k)
            };
            c.text(text_x, name_y, words.masked_name, name_f, pal().name_locked);
            let detail = c.fitted(words.masked_detail, detail_f, right - text_x);
            c.text(text_x, detail_y, &detail, detail_f, pal().muted);
            if bar {
                let pct = format!("{}%", got.percent);
                let pct_w = c.width("100%", status_f);
                let bar_w = (right - text_x - pct_w - 14.0 * k).max(40.0 * k);
                let (by, bt) = (y + 67.0 * k, 6.0 * k);
                c.rounded(text_x, by, text_x + bar_w, by + bt, bt / 2.0, pal().track);
                let fill = (bar_w * f32::from(got.percent) / 100.0).max(bt);
                c.rounded(text_x, by, text_x + fill, by + bt, bt / 2.0, accent);
                c.text_right(right, by - 10.0 * k, &pct, status_f, pal().white);
            }
        }
        Item::Unnamed(n) => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            c.lock(cx, cy, tile * 0.62, pal().subtle, tile_rgb);
            c.text(
                text_x,
                y + 16.0 * k,
                &unnamed_rest(d.config.lang, *n),
                name_f,
                pal().name_locked,
            );
        }
        Item::Nothing => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            c.trophy(cx, cy, tile * 0.62, pal().subtle, tile_rgb);
            c.text(text_x, y + 30.0 * k, words.nothing, name_f, pal().muted);
        }
        // A tab left empty with nothing searched: all are unlocked (the
        // locked ones' tab), not a search that found nothing.
        Item::NoMatch if d.search.trim().is_empty() => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            c.trophy(cx, cy, tile * 0.62, pal().subtle, tile_rgb);
            c.text(text_x, y + 30.0 * k, words.platinum, name_f, pal().muted);
        }
        Item::NoMatch => {
            c.rounded(tx, ty, tx + tile, ty + tile, 8.0 * k, tile_rgb);
            magnifier(c, cx, cy, tile * 0.42, pal().subtle);
            let [open, close] = words.quote;
            let text = format!("{} {open}{}{close}", words.no_match, d.search.trim());
            c.text(text_x, y + 30.0 * k, &text, name_f, pal().muted);
        }
        // (The checklist's are `checklist_page`'s.)
        _ => {}
    }
}

/// Where the filters' tabs are on the page, and how high, at 1080 rows.
const TABS_Y: f32 = 136.0;
const TAB_H: f32 = 40.0;

/// The room the search needs beside the tabs, its button included.
const SEARCH_LEAST: f32 = 200.0;

/// The filters' tabs as they fit their room.
struct Tabs {
    /// The labels' size, at 1080 rows.
    size: f32,
    /// The room at each side of a label, and between two tabs.
    side: f32,
    gap: f32,
    labels: Vec<String>,
}

/// The tabs' labels (`label`: one of the `n`, with its count or without)
/// set to fit `room` at the scale `k`: as they are; then smaller and closer;
/// then without the counts; and at last the longest of them cut.
fn fit_tabs(
    c: &mut paint::Canvas,
    label: &dyn Fn(usize, bool) -> String,
    n: usize,
    room: f32,
    k: f32,
) -> Tabs {
    /// The size, the room at a side and between two, and whether counted.
    const TRIES: [(f32, f32, f32, bool); 6] = [
        (16.0, 16.0, 10.0, true),
        (15.0, 14.0, 8.0, true),
        (14.0, 12.0, 7.0, true),
        (14.0, 12.0, 7.0, false),
        (13.0, 10.0, 6.0, false),
        (12.0, 8.0, 5.0, false),
    ];
    let mut tried = TRIES.into_iter().map(|(size, side, gap, counted)| {
        let font = paint::font(size * k, 600);
        let labels: Vec<String> = (0..n).map(|i| label(i, counted)).collect();
        let wide: Vec<f32> = labels.iter().map(|l| c.width(l, font)).collect();
        let around = (n as f32 * 2.0 * side + n.saturating_sub(1) as f32 * gap) * k;
        let tabs = Tabs {
            size,
            side,
            gap,
            labels,
        };
        (tabs, wide, around)
    });
    let mut last = None;
    for (tabs, wide, around) in tried.by_ref() {
        if wide.iter().sum::<f32>() + around <= room {
            return tabs;
        }
        last = Some((tabs, wide, around));
    }
    drop(tried);
    let Some((mut tabs, wide, around)) = last else {
        unreachable!("the tabs are tried at least once")
    };
    // The short ones whole, the others as wide as each other.
    let mut left = (room - around).max(0.0);
    let mut sorted = wide.clone();
    sorted.sort_by(f32::total_cmp);
    let mut most = f32::INFINITY;
    for (i, w) in sorted.into_iter().enumerate() {
        let share = left / (n - i) as f32;
        if w > share {
            most = share;
            break;
        }
        left -= w;
    }
    let font = paint::font(tabs.size * k, 600);
    for (label, wide) in tabs.labels.iter_mut().zip(wide) {
        if wide > most {
            *label = c.fitted(label, font, most);
        }
    }
    tabs
}

/// What `paint_tabs` painted where: the tabs (left and right on the page
/// at 1080 rows), the gear (the same), and in pixels where the tabs end
/// and where the search may.
struct Head {
    spots: Vec<(f32, f32, Filter)>,
    /// The tab of "Better GPS", the last.
    gps: (f32, f32),
    gear: (f32, f32),
    end: f32,
    search_end: f32,
    /// The labels' size, at 1080 rows.
    #[cfg_attr(not(test), allow(dead_code))]
    size: f32,
}

/// The filters' tabs with a pad's buttons for them before, and the gear at
/// the right end with its button, on a page `bw` wide (`done` of the
/// achievements are unlocked): the tabs keep clear of the gear, however
/// narrow the page and long the words.
fn paint_tabs(c: &mut paint::Canvas, d: &BoardData, done: usize, bw: f32, k: f32) -> Option<Head> {
    let words = words(d.config.lang);
    let accent = accent_of(&d.config);
    let lang = d.config.lang;
    let pad = PAD * k;
    let (tabs_y, tab_h) = (TABS_Y * k, TAB_H * k);
    let prompts = glyphs_now(d);
    let filter_glyphs = prompts.filter;
    let mut x = pad;
    for (i, g) in filter_glyphs.iter().enumerate() {
        // The one before is first when there are two.
        let on = match d.pressed {
            Some(Press::FilterBack) => i == 0 && filter_glyphs.len() > 1,
            Some(Press::Filter) => i + 1 == filter_glyphs.len(),
            _ => false,
        };
        x += pressed_glyph(c, g, x, tabs_y + tab_h / 2.0, k, on) + 5.0 * k;
    }
    x += 6.0 * k;
    // The gear, at the right end.
    let gear_r = tab_h / 2.0;
    let gear_cx = bw - pad - gear_r;
    let gear_on = d.settings.is_some_and(|s| s.gps.is_none());
    if d.on_gear && !gear_on {
        // The d-pad on it: a ring, as a chosen card has.
        c.disc(gear_cx, tabs_y + tab_h / 2.0, gear_r + 3.0 * k, accent);
    }
    c.disc(
        gear_cx,
        tabs_y + tab_h / 2.0,
        gear_r,
        if gear_on { accent } else { pal().track },
    );
    gear(
        c,
        gear_cx,
        tabs_y + tab_h / 2.0,
        10.0 * k,
        if gear_on { pal().page } else { pal().muted },
        if gear_on { accent } else { pal().track },
    );
    // A pad's button for the gear (X, the square), before it.
    let gear_glyph = prompts.menu.into_iter().next();
    let gear_glyph_w = match &gear_glyph {
        Some(g) => {
            let mut scratch = paint::Canvas::new(1, 1)?;
            glyph(&mut scratch, g, -1000.0, -1000.0, k) + 12.0 * k
        }
        None => 0.0,
    };
    if let Some(g) = &gear_glyph {
        pressed_glyph(
            c,
            g,
            gear_cx - gear_r - gear_glyph_w,
            tabs_y + tab_h / 2.0,
            k,
            d.pressed == Some(Press::Gear),
        );
    }
    let search_end = bw - pad - 2.0 * gear_r - 10.0 * k - gear_glyph_w;
    // The tabs, in the room that leaves.
    let total = (d.config.total as usize).max(done);
    let counts = [total, done, total - done];
    let shown = Filter::tabs(d.config.achievements);
    let without = Filter::ALL.len() - shown.len();
    let label = |i: usize, counted: bool| match (words.filters.get(i + without), shown.get(i)) {
        (_, None) => checklist::text(lang, "@gps").0.to_owned(),
        (name, Some(&tab)) => match (name, tab) {
            (Some(name), _) if total > 0 && counted => format!("{name} ({})", counts[i]),
            (Some(name), _) => (*name).to_owned(),
            (None, Filter::Map) => checklist::word(lang, "@map_tab").to_owned(),
            (None, Filter::Stats) => checklist::word(lang, "@stats_tab").to_owned(),
            (None, Filter::Album) => checklist::word(lang, "@album_tab").to_owned(),
            (None, _) => checklist::word(lang, "@tab").to_owned(),
        },
    };
    // Smaller where that leaves the search its room, but not to be hard to
    // read, nor cut.
    let (n, room) = (shown.len() + 1, search_end - x);
    let beside = fit_tabs(c, &label, n, room - SEARCH_LEAST * k, k);
    let tabs = if beside.size >= 14.0 {
        beside
    } else {
        fit_tabs(c, &label, n, room, k)
    };
    let tab_f = paint::font(tabs.size * k, 600);
    // (A smaller label stands as much lower as it is shorter.)
    let text_y = tabs_y + (7.0 + (16.0 - tabs.size) * 0.65) * k;
    let mut spots = Vec::new();
    let mut gps = (0.0, 0.0);
    let own = shown.iter().copied().map(Some).chain([None]);
    for (label, filter) in tabs.labels.iter().zip(own) {
        let tw = c.width(label, tab_f) + 2.0 * tabs.side * k;
        // On the gear's page the gear is the one lit.
        let on = match filter {
            Some(filter) => filter == d.filter && d.settings.is_none(),
            None => d.settings.is_some_and(|s| s.gps.is_some()),
        };
        let (back, front) = if on {
            (accent, gui::on(accent))
        } else {
            (pal().track, pal().muted)
        };
        c.rounded(x, tabs_y, x + tw, tabs_y + tab_h, tab_h / 2.0, back);
        c.text(x + tabs.side * k, text_y, label, tab_f, front);
        let spot = (x / k, (x + tw) / k);
        match filter {
            Some(filter) => spots.push((spot.0, spot.1, filter)),
            None => gps = spot,
        }
        x += tw + tabs.gap * k;
    }
    Some(Head {
        spots,
        gps,
        gear: ((gear_cx - gear_r) / k, (gear_cx + gear_r) / k),
        // (As far from the last tab as the tabs were apart at their own size.)
        end: x + (10.0 - tabs.gap) * k,
        search_end,
        size: tabs.size,
    })
}

/// The page: a header with the count, the percentage, the points and a bar;
/// the list of cards, scrolled to the chosen one; and a footer of button
/// prompts for what was last used.
fn paint_board(d: &BoardData, w: u32, h: u32) -> Option<Image> {
    if let Some(a) = &d.arrange {
        return paint_arrange(d, a, w, h);
    }
    if let Some(shown) = &d.welcome {
        return welcome::paint(d, shown, w, h);
    }
    use_list_look(&d.config);
    let k = page_scale(w, h, d.config.list_scale);
    let size = (w as f32 / k, h as f32 / k);
    board().size = size;
    let l = layout(&d.items, size, d.place());
    let words = words(d.config.lang);
    let accent = accent_of(&d.config);
    let (bw, bh) = ((l.bw * k).round(), (l.bh * k).round());
    if bw as u32 > w || bh as u32 > h {
        return None;
    }
    let mut c = paint::Canvas::new(bw as u32, bh as u32)?;
    pattern::ground(&mut c, (0.0, 0.0), (bw, bh), k);
    let pad = PAD * k;

    // The header.
    let done = d.got.values().filter(|g| g.unlocked()).count();
    let title_f = paint::font(38.0 * k, 600);
    let small_f = paint::font(17.0 * k, 400);
    let lang = d.config.lang;
    let (title, about) = if d.found.is_some() {
        checklist::text(lang, "@map_title")
    } else if d.whole.is_some() {
        (
            checklist::word(lang, "@title"),
            checklist::word(lang, "@kept"),
        )
    } else {
        (words.page, words.kept)
    };
    c.text(pad, 24.0 * k, title, title_f, pal().white);
    let mut words_end = pad + c.width(title, title_f);
    // (The checklist has its own in its left column.)
    let count = if let Some(found) = d.found {
        checklist::of(lang, found)
    } else if d.whole.is_some() {
        String::new()
    } else if d.config.total > 0 {
        format!("{done}/{}", d.config.total)
    } else {
        format!("{done}")
    };
    c.text_right(bw - pad, 24.0 * k, &count, title_f, pal().white);
    let mut sub = Vec::new();
    if d.found.is_some() {
        sub.push(checklist::word(lang, "@map_found").to_owned());
    } else if let Some(whole) = d.whole {
        sub.push(format!("True 100%: {}/{}", whole.all.0, whole.all.1));
    } else if d.config.total > 0 {
        sub.push(format!("{}%", percent_of_total(done, d.config.total)));
    }
    let (have, all): (u32, u32) = d.names.iter().fold((0, 0), |(have, all), (id, e)| {
        let p = e.points.unwrap_or(0);
        let open = d.got.get(id).is_some_and(|g| g.unlocked());
        (have + if open { p } else { 0 }, all + p)
    });
    // The points with the notice's star coin, then what is left of them.
    let mut right = bw - pad;
    if all > 0 && d.whole.is_none() && d.found.is_none() {
        let t = format!("{have}/{all} {}", words.points);
        c.text_right(right, 76.0 * k, &t, small_f, pal().muted);
        right -= c.width(&t, small_f) + 6.0 * k;
        // On the middle of the digits beside it.
        let cy = 89.0 * k;
        c.disc(right - 8.0 * k, cy, 8.0 * k, accent);
        c.star(right - 8.0 * k, cy, 5.0 * k, pal().pill);
        right -= 16.0 * k;
        if !sub.is_empty() {
            sub.push(String::new());
        }
    }
    let sub = sub.join("  ·  ");
    c.text_right(right, 76.0 * k, &sub, small_f, pal().muted);
    // (On a narrow page as much of it as there is room for.)
    let about_x = pad + 2.0 * k;
    let room = right - c.width(&sub, small_f) - 20.0 * k - about_x;
    let about = checklist_page::cut(&mut c, about, small_f, room);
    c.text(about_x, 76.0 * k, &about, small_f, pal().subtle);
    words_end = words_end.max(about_x + c.width(&about, small_f));
    // Without the map's pack: where it goes, between the title and the
    // count (not over the map).
    if d.no_pack {
        let end = (bw - pad - c.width(&count, title_f)).min(right - c.width(&sub, small_f));
        map_page::no_pack(&mut c, d, (words_end + 28.0 * k, end - 28.0 * k), k);
    }
    let (bar_y, bar_t) = (112.0 * k, 8.0 * k);
    c.rounded(
        pad,
        bar_y,
        bw - pad,
        bar_y + bar_t,
        bar_t / 2.0,
        pal().track,
    );
    let part = match d.whole {
        _ if d.found.is_some() => d.found.map_or(0.0, |(a, b)| a as f32 / b.max(1) as f32),
        Some(whole) => whole.percent / 100.0,
        None if d.config.total > 0 => {
            done.min(d.config.total as usize) as f32 / d.config.total as f32
        }
        None => 0.0,
    };
    if part > 0.0 {
        let fill = ((bw - 2.0 * pad) * part).max(bar_t);
        c.rounded(pad, bar_y, pad + fill, bar_y + bar_t, bar_t / 2.0, accent);
    }

    // The filters, then the search, over the list.
    let (tabs_y, tab_h) = (TABS_Y * k, TAB_H * k);
    let tab_f = paint::font(16.0 * k, 600);
    let head = paint_tabs(&mut c, d, done, bw, k)?;
    *TAB_SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = head.spots;
    *GPS_SPOT.lock().unwrap_or_else(PoisonError::into_inner) = head.gps;
    *GEAR_SPOT.lock().unwrap_or_else(PoisonError::into_inner) = head.gear;
    let (x, search_end) = (head.end, head.search_end);
    // A pad's button for the keyboard, beside the search.
    let mut opener = glyphs(d.device, &d.config).search;
    if d.photo || d.on_map {
        // (It is the photo's now.)
        opener.clear();
    }
    if d.device == Device::Keys {
        // The keyboard's: Ctrl+F chooses the box to type into.
        opener = glyphs(d.device, &d.config).find;
    }
    let opener_w = match opener.first() {
        None => 0.0,
        Some(g) => {
            let mut scratch = paint::Canvas::new(1, 1)?;
            (glyph(&mut scratch, g, -1000.0, -1000.0, k) + 12.0 * k).max(40.0 * k)
        }
    };
    let search_w = (search_end - x - 10.0 * k - opener_w).min(420.0 * k);
    // (No room for it: no click finds it where it last was.)
    *SEARCH_SPOT.lock().unwrap_or_else(PoisonError::into_inner) = (0.0, 0.0);
    if search_w > 120.0 * k {
        let sx = search_end - search_w;
        *SEARCH_SPOT.lock().unwrap_or_else(PoisonError::into_inner) = (sx / k, search_end / k);
        if let Some(g) = opener.first() {
            let mut scratch = paint::Canvas::new(1, 1)?;
            let gw = glyph(&mut scratch, g, -1000.0, -1000.0, k);
            pressed_glyph(
                &mut c,
                g,
                sx - 12.0 * k - gw,
                tabs_y + tab_h / 2.0,
                k,
                d.pressed == Some(Press::Search) && d.keyboard.is_none(),
            );
        }
        let searching =
            !d.search.is_empty() || d.keyboard.is_some() && d.entry.is_none() || d.focus;
        // (The caret only in a box that takes the keys.)
        let typing = d.keyboard.is_some() && d.entry.is_none() || d.focus;
        c.rounded(
            sx,
            tabs_y,
            search_end,
            tabs_y + tab_h,
            tab_h / 2.0,
            pal().card,
        );
        if searching {
            c.rounded(sx, tabs_y, search_end, tabs_y + tab_h, tab_h / 2.0, accent);
            c.rounded(
                sx + 2.0 * k,
                tabs_y + 2.0 * k,
                search_end - 2.0 * k,
                tabs_y + tab_h - 2.0 * k,
                tab_h / 2.0 - 2.0 * k,
                pal().card,
            );
        }
        magnifier(
            &mut c,
            sx + 22.0 * k,
            tabs_y + tab_h / 2.0,
            16.0 * k,
            pal().muted,
        );
        let room = search_w - 56.0 * k;
        if searching {
            // The caret where the keyboard types (else at the end).
            let at = if d.keyboard.is_some() && d.entry.is_none() {
                d.cursor.min(d.search.chars().count())
            } else {
                d.search.chars().count()
            };
            let (before, after): (String, String) = (
                d.search.chars().take(at).collect(),
                d.search.chars().skip(at).collect(),
            );
            if d.all && !d.search.is_empty() {
                // Selected (Ctrl+A): the text on the accent, no caret.
                let shown = c.fitted(&d.search, tab_f, room);
                let tw = c.width(&shown, tab_f);
                c.rounded(
                    sx + 38.0 * k,
                    tabs_y + 7.0 * k,
                    sx + 46.0 * k + tw,
                    tabs_y + tab_h - 7.0 * k,
                    4.0 * k,
                    accent,
                );
                c.text(sx + 42.0 * k, tabs_y + 7.0 * k, &shown, tab_f, pal().page);
            } else {
                let caret = if typing { "|" } else { "" };
                let shown = c.fitted(&format!("{before}{caret}{after}"), tab_f, room);
                c.text(sx + 42.0 * k, tabs_y + 7.0 * k, &shown, tab_f, pal().white);
            }
            if d.search.is_empty() && d.keyboard.is_none() {
                // Clicked, nothing typed yet: where to type.
                let left = sx + 42.0 * k + c.width("|", tab_f) + 6.0 * k;
                let hint = c.fitted(words.type_hint, small_f, room - (left - sx - 42.0 * k));
                c.text(left, tabs_y + 7.5 * k, &hint, small_f, pal().subtle);
            }
        } else {
            // (Typing searches only once it is chosen: no "start typing".)
            let shown = c.fitted(words.search_pad, small_f, room);
            c.text(
                sx + 42.0 * k,
                tabs_y + 7.5 * k,
                &shown,
                small_f,
                pal().subtle,
            );
        }
    }

    // The list, on its own picture so that cards cut at its edges (or the
    // gear's page in its place).
    let (lw, lh) = ((bw - 2.0 * pad).round(), (l.view * k).round());
    let mut list = paint::Canvas::new(lw as u32, lh as u32)?;
    let list_at = (pad.round(), (l.top * k).round());
    pattern::ground(&mut list, list_at, (bw, bh), k);
    let scroll = d.scroll.clamp(0.0, l.max_scroll());
    if let Some(s) = &d.settings {
        let list_top = (l.top * k).round();
        paint_settings(&mut list, d, s, list_top, k)?;
        // (Under what is typed over it, that has the prompts.)
        if d.entry.is_none() {
            c.paste(pad, list_top, &mut list);
            drop(list);
            return settings_footer(c, d, s, bw, bh, pad, k);
        }
    }
    let items = if d.settings.is_some() {
        &[]
    } else if d.filter == Filter::Stats {
        stats_page::paint(&mut c, d, size, k)?;
        &[]
    } else if d.filter == Filter::Album {
        album::paint(&mut c, d, size, k)?;
        &[]
    } else if d.whole.is_some() {
        checklist_page::paint(&mut c, d, size, k)?;
        &[]
    } else if d.found.is_some() {
        checklist_page::paint_layers(&mut c, d, size, k)?;
        &[]
    } else {
        &d.items[..]
    };
    for (i, item) in items.iter().enumerate() {
        let y = (l.ys[i] - scroll) * k;
        if y + item.height() * k < 0.0 || y > lh {
            continue;
        }
        let chosen = i == d.selected && !d.on_gear;
        paint_item(&mut list, item, y, lw, k, d, chosen);
    }
    let list_top = (l.top * k).round();
    let own_list =
        d.settings.is_some() || d.whole.is_none() && d.found.is_none() && !d.filter.columns();
    if own_list {
        c.paste(pad, list_top, &mut list);
    }
    drop(list);
    // The scroll bar, in the room at the right.
    if own_list && d.settings.is_none() {
        scroll_bar(&mut c, &l, bw / k - PAD + BAR_GAP, scroll, k);
    }

    // The footer: the prompts.
    let foot_y = bh - 31.0 * k;
    let Prompts {
        menu,
        choose,
        confirm,
        page,
        back,
        search,
        find,
        guide,
        caps,
        ..
    } = glyphs_now(d);
    // The glyphs to show pressed, of a prompt for `what`.
    let on = |what: Press, glyphs: &[Glyph]| -> Vec<usize> {
        if d.pressed == Some(what) {
            (0..glyphs.len()).collect()
        } else {
            Vec::new()
        }
    };
    let foot = (pad, paint_full(&mut c, d, (pad, bw - pad), foot_y, k));
    if d.aside == Some(true) {
        // The game is played: what gives the page the keys and the pad (in
        // the middle of the page).
        let foot = (bw - foot.1, foot.1);
        let end = paint_taker(&mut c, d, foot, foot_y, k);
        paint_credit(&mut c, (end, foot.1), foot_y, k);
        paint_grip(&mut c, d, bw, bh, k);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    if d.turns && d.keyboard.is_none() {
        // A large photo of several: how to turn it and to put it away.
        let keys = d.device == Device::Keys;
        let sides = if keys {
            vec![Glyph::Key("←".into()), Glyph::Key("→".into()), Glyph::Mouse]
        } else {
            choose.clone()
        };
        let lit = match d.pressed {
            Some(Press::Left) => vec![0],
            Some(Press::Right) => vec![usize::from(keys)],
            _ => Vec::new(),
        };
        let word = d.on_map.then(map::tick_word).flatten();
        let tick = confirm.get(..1).filter(|_| word.is_some());
        let tick = tick.unwrap_or_default();
        let hints = [
            (&sides[..], "@turn_photo", lit, 1),
            (tick, word.unwrap_or_default(), on(Press::Confirm, tick), 2),
            (&back[..1], "@shrink", on(Press::Back, &back[..1]), 3),
        ];
        let hints = hints.map(|(glyphs, word, lit, keep)| Hint {
            glyphs,
            word: checklist::word(lang, word),
            lit,
            keep,
        });
        let end = paint_hints(&mut c, hints.into(), foot, foot_y, k, 30.0);
        paint_credit(&mut c, (end, foot.1), foot_y, k);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    if let Some(e) = &d.entry {
        // Typed in a window over the list, and over the pad's keyboard.
        let keys = if d.keyboard.is_some() {
            OSK_SIZE.1 * k * (lw / (OSK_SIZE.0 * k)).min(1.0)
        } else {
            0.0
        };
        entry::paint(&mut c, d, e, (pad, list_top, lw, lh - keys), k);
        paint_keyboard(&mut c, d, pad, list_top, lw, lh, k);
        let hints = if d.keyboard.is_some() {
            vec![
                (&choose[..], words.choose),
                (&confirm[..], words.type_key),
                (&back[..1], words.cancel),
            ]
        } else {
            let keep = confirm.get(..1).unwrap_or_default();
            vec![
                (keep, checklist::word(lang, e.about.keeps())),
                (&back[..1], words.cancel),
            ]
        };
        let hints = hints.into_iter().map(|(glyphs, word)| Hint {
            glyphs,
            word,
            lit: Vec::new(),
            keep: 1,
        });
        paint_hints(&mut c, hints.collect(), foot, foot_y, k, 34.0);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    if d.on_map && d.keyboard.is_none() {
        // The map has its own.
        let stick = match d.device {
            Device::Xbox => Glyph::Shoulder("LS"),
            Device::PlayStation => Glyph::Shoulder("L"),
            Device::Keys => Glyph::Mouse,
        };
        let jump = match d.device {
            Device::Keys => &choose[..2],
            _ => &choose[..],
        };
        // To where the player is, when that is known.
        let me = if d.here { &caps[..] } else { &[] };
        // The arrow over the game to the chosen place.
        let chosen = map::scene().chosen;
        let can = chosen.is_some_and(guide::can);
        let arrow = if can { &guide[..] } else { &[] };
        let word = map::tick_word();
        let tick = confirm.get(..1).filter(|_| word.is_some());
        let tick = tick.unwrap_or_default();
        let hints = [
            (jump, "@jump", choose_pressed(d.pressed, jump), 2),
            (&[stick][..], "@move", Vec::new(), 1),
            (&page[..], "@zoom", Vec::new(), 3),
            (tick, word.unwrap_or_default(), on(Press::Confirm, tick), 5),
            (arrow, "@navigate", Vec::new(), 4),
            (me, "@me", Vec::new(), 1),
            (&back[..1], "@leave", on(Press::Back, &back[..1]), 6),
        ];
        let hints = hints.map(|(glyphs, word, lit, keep)| Hint {
            glyphs,
            word: checklist::word(lang, word),
            lit,
            keep,
        });
        let end = paint_hints(&mut c, hints.into(), foot, foot_y, k, 30.0);
        paint_credit(&mut c, (end, foot.1), foot_y, k);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    if d.keyboard.is_some() {
        let mut x = pressed_prompt(
            &mut c,
            &choose,
            words.choose,
            pad,
            foot_y,
            k,
            pal().muted,
            &choose_pressed(d.pressed, &choose),
        ) + 34.0 * k;
        // The on-screen keyboard's own (the rest are on its keys).
        let typed = if matches!(d.pressed, Some(Press::Key(..))) {
            (0..confirm.len()).collect()
        } else {
            Vec::new()
        };
        x = pressed_prompt(
            &mut c,
            &confirm,
            words.type_key,
            x,
            foot_y,
            k,
            pal().muted,
            &typed,
        ) + 34.0 * k;
        prompt(&mut c, &back[..1], words.close, x, foot_y, k, pal().muted);
        paint_keyboard(&mut c, d, pad, list_top, bw - 2.0 * pad, lh, k);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    if let Some((thing, _)) = d.album.open {
        // The card of a thing of the album has its own.
        let keys = d.device == Device::Keys;
        let sides = if keys {
            vec![Glyph::Key("←".into()), Glyph::Key("→".into())]
        } else {
            choose.clone()
        };
        let ways = if keys {
            vec![Glyph::Key("↑".into()), Glyph::Key("↓".into())]
        } else {
            Vec::new()
        };
        let (sides, ways) = match (thing.turns(), keys) {
            (true, _) => (sides, ways),
            // (The pad's cross does both: it says what is left of it.)
            (false, true) => (Vec::new(), ways),
            (false, false) => (Vec::new(), sides),
        };
        let map = confirm.get(..1).filter(|_| thing.on_map());
        let map = map.unwrap_or_default();
        let hints = [
            (&ways[..], words.choose, Vec::new(), 1),
            (
                &sides[..],
                checklist::word(lang, "@turn_photo"),
                Vec::new(),
                2,
            ),
            (
                map,
                checklist::word(lang, "@album_map"),
                on(Press::Confirm, map),
                3,
            ),
            (
                &back[..1],
                checklist::word(lang, "@leave"),
                on(Press::Back, &back[..1]),
                4,
            ),
        ];
        let hints = hints.map(|(glyphs, word, lit, keep)| Hint {
            glyphs,
            word,
            lit,
            keep,
        });
        let end = paint_hints(&mut c, hints.into(), foot, foot_y, k, 34.0);
        paint_credit(&mut c, (end, foot.1), foot_y, k);
        paint_grip(&mut c, d, bw, bh, k);
        let (iw, ih) = (bw as u32, bh as u32);
        let mask = gui::mask(&mut c, 18.0 * k, k);
        return Some(Image {
            width: iw,
            height: ih,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        });
    }
    let hint = |glyphs, word, lit, keep| Hint {
        glyphs,
        word,
        lit,
        keep,
    };
    let lit = choose_pressed(d.pressed, &choose);
    let mut hints = vec![hint(&choose[..], words.choose, lit, 2)];
    if l.max_scroll() > 0.0 {
        let word = if d.device == Device::Keys {
            words.page_jump
        } else {
            words.section_jump
        };
        let lit = match d.pressed {
            // The one pressed (of the two).
            Some(Press::PageUp) => vec![0],
            Some(Press::PageDown) => vec![page.len().saturating_sub(1)],
            _ => Vec::new(),
        };
        hints.push(hint(&page, word, lit, 1));
    }
    let chosen = d.items.get(d.selected).filter(|_| !d.on_gear);
    if let Some(action) = chosen.and_then(Item::action) {
        let word = action_word(d.config.lang, action);
        hints.push(hint(&confirm, word, on(Press::Confirm, &confirm), 5));
    }
    // The keyboard's: Ctrl+F into the search box (unless in it already).
    let search = if d.device == Device::Keys && !d.focus {
        find
    } else {
        search
    };
    if !d.photo || d.device == Device::Keys {
        let lit = on(Press::Search, &search);
        hints.push(hint(&search, words.find, lit, 4));
    }
    let settings = words.settings.to_lowercase();
    hints.push(hint(&menu, &settings, Vec::new(), 3));
    // While something is typed, going back clears it (F4 still closes); in
    // the empty search box it leaves that.
    // (Under an unfolded heading of the checklist, it folds that first.)
    let folds = !(d.deep && d.photo && map::large_open())
        && d.search.is_empty()
        && heading_back(&d.items, d.selected, d.filter).is_some();
    let (back, back_word) = if folds {
        (&back[..1], words.collapse)
    } else if d.deep || d.search.is_empty() && d.focus {
        (&back[..1], checklist::word(lang, "@leave"))
    } else if d.search.is_empty() && d.aside.is_some() {
        (&back[..], checklist::word(lang, "@second_play"))
    } else if d.search.is_empty() {
        (&back[..], words.close)
    } else {
        (&back[..1], words.clear)
    };
    hints.push(hint(back, back_word, on(Press::Back, back), 6));
    let key = [Glyph::Key(self::opener(&d.config))];
    let play = checklist::word(lang, "@second_play");
    if d.aside.is_some() && back_word != play {
        hints.push(hint(&key, play, Vec::new(), 6));
    }
    let end = paint_hints(&mut c, hints, foot, foot_y, k, 34.0);
    paint_credit(&mut c, (end, foot.1), foot_y, k);
    paint_grip(&mut c, d, bw, bh, k);
    let (iw, ih) = (bw as u32, bh as u32);
    let mask = gui::mask(&mut c, 18.0 * k, k);
    Some(Image {
        width: iw,
        height: ih,
        pixels: c.finish(),
        mask: Some(mask),
        alpha: None,
    })
}

/// The mod's name, its version and who made it, small, ending at `x1`:
/// as much of it as there is room for after `x0`.
fn paint_credit(c: &mut paint::Canvas, (x0, x1): (f32, f32), cy: f32, k: f32) {
    let Some(credit) = host().credit() else {
        return;
    };
    let f = paint::font(15.0 * k, 400);
    let named = credit.split(" · ").next().unwrap_or_default();
    let version = named.rsplit(' ').next().unwrap_or_default();
    for t in [&credit[..], named, version] {
        if x1 - c.width(t, f) > x0 + 24.0 * k {
            c.text_right(x1, cy - 11.8 * k, t, f, pal().subtle);
            return;
        }
    }
}

/// The corner that sizes the page with the mouse (at the left when the
/// page stands at the right), on a page `(bw, bh)` big: wherever
/// `on_grip` takes the mouse, the gear's page too.
fn paint_grip(c: &mut paint::Canvas, d: &BoardData, bw: f32, bh: f32, k: f32) {
    if d.aside.is_some() && d.config.second_full {
        return;
    }
    let left = grip_left();
    let lit = board_sizing_cursor();
    let rgb = if lit {
        accent_of(&d.config)
    } else {
        pal().subtle
    };
    let r = 1.8 * k;
    for (i, j) in [(0, 0), (1, 0), (0, 1), (2, 0), (1, 1), (0, 2)] {
        let (dx, dy) = ((10.0 + 6.0 * i as f32) * k, (10.0 + 6.0 * j as f32) * k);
        let x = if left { dx } else { bw - dx };
        c.disc(x, bh - dy, r, rgb);
    }
}

/// The mouse is over the corner that sizes the page.
static GRIP_HOVER: AtomicBool = AtomicBool::new(false);
/// The page is being sized with the mouse: its size so far, in percent.
static RESIZING: Mutex<Option<(u16, u16)>> = Mutex::new(None);

/// Where the page's top left was when its corner was taken, 0 to 1 of the
/// output each way: for a page at the player's own place, which may be kept
/// in at an edge (not where the settings say). It stays there while sized.
static GRIPPED: Mutex<Option<(f32, f32)>> = Mutex::new(None);

/// Where the page being sized was taken, if it is at the player's own place.
fn gripped() -> Option<(f32, f32)> {
    let sizing = RESIZING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .is_some();
    let at = *GRIPPED.lock().unwrap_or_else(PoisonError::into_inner);
    at.filter(|_| sizing && config().list_at.is_some())
}

/// Whether `(x, y)` on the page (at 1080 rows) is on its sizing corner.
fn on_grip(l: &Layout, (x, y): (f32, f32)) -> bool {
    if aside_full() {
        return false;
    }
    const ROOM: f32 = 30.0;
    let gx = if grip_left() { 0.0 } else { l.bw };
    (x - gx).abs() < ROOM && (l.bh - ROOM..l.bh + 6.0).contains(&y)
}

/// The size the pointer at `(px, py)` of an output `(wk, hk)` gives the
/// page while its corner is dragged, in percent of its own: from the middle
/// it grows both ways, from a side from that side. At the player's own
/// place its top left stays where it was taken (`own`, as `(wk, hk)` is).
fn dragged_size(
    (px, py): (f32, f32),
    (wk, hk): (f32, f32),
    bw: f32,
    own: Option<(f32, f32)>,
) -> (u16, u16) {
    let side = config().list_side;
    let x0 = side_offset(wk, bw, side);
    let (w, h) = match own {
        // From its own place it grows right and down: from where it is,
        // not from where the settings have it (kept in at an edge, that is
        // further right or down, and the page would shrink to nothing).
        Some((x, y)) => (px - x, py - y),
        None => (
            match side {
                1 => px - x0,
                2 => x0 + bw - px,
                _ => 2.0 * (px - wk / 2.0),
            },
            2.0 * (py - hk / 2.0),
        ),
    };
    let pct = |v: f32, of: f32| (v / of * 100.0).round().clamp(50.0, f32::from(SIZE_FULL)) as u16;
    (pct(w, 1240.0), pct(h, 1010.0))
}

/// Whether the cursor over the page sizes it (a corner arrow shows).
pub fn board_sizing_cursor() -> bool {
    GRIP_HOVER.load(Ordering::Relaxed)
        || RESIZING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
}

/// The on-screen keyboard's keys in the middle, by layout: four rows of
/// ten.
const LETTERS: [&str; 4] = ["1234567890", "qwertyuiop", "asdfghjkl-", "zxcvbnm_@."];
const SYMBOLS: [&str; 4] = ["!?\"'#%&*()", ",.:;/\\+=<>", "[]{}|~^$€£", "§°«»¿¡…_@-"];
const ACCENTS: [&str; 4] = ["ąćęłńóśźżé", "áàâäãåæçèê", "ëíìîïñòôöõ", "øœúùûüýÿß-"];

/// The on-screen keyboard's cells: five rows of twelve (the sides' keys and
/// the bottom's span several).
const OSK_ROWS: usize = 5;
const OSK_COLS: usize = 12;
/// How wide and high it is, with its edge, in the page's units.
const OSK_SIZE: (f32, f32) = (979.0, 317.0);

/// The on-screen keyboard (as a console's): its chosen cell, its layout and
/// whether it types capitals.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
struct Osk {
    row: usize,
    col: usize,
    layout: OskLayout,
    caps: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum OskLayout {
    #[default]
    Letters,
    Symbols,
    Accents,
}

/// A key of the on-screen keyboard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum OskKey {
    Char(char),
    CursorLeft,
    CursorRight,
    Symbols,
    Accents,
    Caps,
    Backspace,
    Space,
    Done,
}

impl Osk {
    /// The keyboard as it opens: on Q.
    fn new() -> Osk {
        Osk {
            row: 1,
            col: 1,
            ..Osk::default()
        }
    }

    /// The key at a cell, and its first cell (the same for every cell it
    /// spans).
    fn key_at(&self, row: usize, col: usize) -> (OskKey, (usize, usize)) {
        // The sides: two rows, two rows, and the bottom one.
        let side = |row: usize| match row {
            0 | 1 => 0,
            2 | 3 => 1,
            _ => 2,
        };
        let first = [0, 2, 4];
        match col {
            0 => {
                let g = side(row);
                let key = [OskKey::CursorLeft, OskKey::Symbols, OskKey::Caps][g];
                (key, (first[g], 0))
            }
            c if c == OSK_COLS - 1 => {
                let g = side(row);
                let key = [OskKey::CursorRight, OskKey::Accents, OskKey::Done][g];
                (key, (first[g], c))
            }
            1..=5 if row == OSK_ROWS - 1 => (OskKey::Backspace, (row, 1)),
            _ if row == OSK_ROWS - 1 => (OskKey::Space, (row, 6)),
            c => {
                let rows = match self.layout {
                    OskLayout::Letters => LETTERS,
                    OskLayout::Symbols => SYMBOLS,
                    OskLayout::Accents => ACCENTS,
                };
                let ch = rows[row].chars().nth(c - 1).unwrap_or(' ');
                let ch = if self.caps {
                    ch.to_uppercase().next().unwrap_or(ch)
                } else {
                    ch
                };
                (OskKey::Char(ch), (row, c))
            }
        }
    }

    fn key(&self) -> (OskKey, (usize, usize)) {
        self.key_at(self.row, self.col)
    }

    /// Moves to the next key `dr` rows and `dc` columns over (round at the
    /// edges), past the cells of the key it is on.
    fn step(&mut self, dr: isize, dc: isize) {
        let (_, from) = self.key();
        for _ in 0..OSK_COLS {
            self.row = (self.row as isize + dr).rem_euclid(OSK_ROWS as isize) as usize;
            self.col = (self.col as isize + dc).rem_euclid(OSK_COLS as isize) as usize;
            if self.key().1 != from {
                return;
            }
        }
    }

    /// The layout `to`, or back to the letters if it is the one shown.
    fn switch(&mut self, to: OskLayout) {
        self.layout = if self.layout == to {
            OskLayout::Letters
        } else {
            to
        };
    }

    /// The first cell of `key` (the chosen one for a letter).
    fn first_of(&self, key: OskKey) -> (usize, usize) {
        if matches!(key, OskKey::Char(_)) {
            return self.key().1;
        }
        (0..OSK_ROWS)
            .flat_map(|r| (0..OSK_COLS).map(move |c| (r, c)))
            .map(|(r, c)| self.key_at(r, c))
            .find(|(k, _)| *k == key)
            .map_or((self.row, self.col), |(_, first)| first)
    }
}

/// The on-screen keyboard (a pad's search), over the bottom of the list,
/// laid out as a console's: the cursor, the symbols and capitals at the
/// left, the cursor, the accents and done at the right, erasing and the
/// space at the bottom, each with its button.
fn paint_keyboard(
    c: &mut paint::Canvas,
    d: &BoardData,
    x0: f32,
    list_top: f32,
    list_w: f32,
    list_h: f32,
    k: f32,
) {
    let Some(osk) = d.keyboard else {
        return;
    };
    let Some(mut scratch) = paint::Canvas::new(1, 1) else {
        return;
    };
    let words = words(d.config.lang);
    let prompts = glyphs(d.device, &d.config);
    // (Smaller on a page it would not fit.)
    let k = k
        * (list_w / (OSK_SIZE.0 * k))
            .min(list_h / (OSK_SIZE.1 * k))
            .min(1.0);
    let (key_w, side_w, key_h, gap) = (58.0 * k, 136.0 * k, 50.0 * k, 8.0 * k);
    let inner = 2.0 * side_w + 10.0 * key_w + 11.0 * gap;
    let (pad_x, pad_y) = (18.0 * k, 16.0 * k);
    let (pw, ph) = (
        inner + 2.0 * pad_x,
        OSK_ROWS as f32 * key_h + (OSK_ROWS - 1) as f32 * gap + 2.0 * pad_y,
    );
    let px = x0 + (list_w - pw) / 2.0;
    let py = list_top + list_h - ph;
    c.rounded(
        px - 1.5 * k,
        py - 1.5 * k,
        px + pw + 1.5 * k,
        py + ph + 1.5 * k,
        16.0 * k,
        pal().track,
    );
    c.rounded(px, py, px + pw, py + ph, 15.0 * k, pal().page);
    let key_f = paint::font(21.0 * k, 600);
    let label_f = paint::font(16.0 * k, 500);
    let accent = accent_of(&d.config);
    // A cell's left edge and right edge, and a row's top.
    let col_x = |col: usize| -> f32 {
        let x = px + pad_x;
        if col == 0 {
            x
        } else {
            x + side_w + gap + (col - 1) as f32 * (key_w + gap)
        }
    };
    let col_right = |col: usize| -> f32 {
        if col == 0 || col == OSK_COLS - 1 {
            col_x(col) + side_w
        } else {
            col_x(col) + key_w
        }
    };
    let row_y = |row: usize| py + pad_y + row as f32 * (key_h + gap);
    let (_, chosen) = osk.key();
    let mut drawn = BTreeSet::new();
    for row in 0..OSK_ROWS {
        for col in 0..OSK_COLS {
            let (key, first) = osk.key_at(row, col);
            if !drawn.insert(first) {
                continue;
            }
            // How many cells it spans each way.
            let (mut rows, mut cols) = (1, 1);
            while first.0 + rows < OSK_ROWS && osk.key_at(first.0 + rows, first.1).1 == first {
                rows += 1;
            }
            while first.1 + cols < OSK_COLS && osk.key_at(first.0, first.1 + cols).1 == first {
                cols += 1;
            }
            let (x, right) = (col_x(first.1), col_right(first.1 + cols - 1));
            let (y, bottom) = (row_y(first.0), row_y(first.0 + rows - 1) + key_h);
            let on = first == chosen;
            let lit = match key {
                OskKey::Symbols => osk.layout == OskLayout::Symbols,
                OskKey::Accents => osk.layout == OskLayout::Accents,
                OskKey::Caps => osk.caps,
                _ => false,
            };
            let dark = gui::on(accent);
            let (back, front) = if on {
                (accent, dark)
            } else if lit {
                (PRESS_LIGHT, GLYPH_LIGHT)
            } else {
                (pal().card, pal().white)
            };
            // Pressed: pushed in, and lit.
            let pushed = d.pressed == Some(Press::Key(first.0, first.1));
            let (inset, back, front) = if pushed {
                (3.0 * k, pal().white, gui::on(pal().white))
            } else {
                (0.0, back, front)
            };
            c.rounded(
                x + inset,
                y + inset,
                right - inset,
                bottom - inset,
                8.0 * k,
                back,
            );
            let (w, h) = (right - x, bottom - y);
            let (label, button): (String, &[Glyph]) = match key {
                OskKey::Char(ch) => {
                    let s = ch.to_string();
                    let tw = c.width(&s, key_f);
                    // Digits and capitals by their height, small letters
                    // by theirs.
                    let up = if ch.is_ascii_digit() || ch.is_uppercase() {
                        15.3
                    } else {
                        16.5
                    };
                    c.text(x + (w - tw) / 2.0, y + h / 2.0 - up * k, &s, key_f, front);
                    continue;
                }
                OskKey::CursorLeft => (format!("← {}", words.cursor), &prompts.cursor[0]),
                OskKey::CursorRight => (format!("{} →", words.cursor), &prompts.cursor[1]),
                OskKey::Symbols => (words.symbols.into(), &prompts.symbols),
                OskKey::Accents => (words.accents.into(), &prompts.accents),
                OskKey::Caps => (words.caps.into(), &prompts.caps),
                OskKey::Backspace => (words.backspace.into(), &prompts.erase),
                OskKey::Space => (words.space.into(), &prompts.space),
                OskKey::Done => (words.done.into(), &prompts.done),
            };
            let lw = c.width(&label, label_f);
            let mut gk = k * 0.9;
            let mut width_at = |gk: f32| -> f32 {
                button
                    .iter()
                    .map(|g| glyph(&mut scratch, g, -1000.0, -1000.0, gk) + 4.0 * k)
                    .sum()
            };
            let mut gw = width_at(gk);
            // Beside the name, it keeps within the key (a long button, such
            // as OPTIONS, smaller).
            let room = w - 20.0 * k - if rows > 1 { 0.0 } else { lw + 6.0 * k };
            if gw > room && gw > 0.0 {
                gk *= (room / gw).max(0.5);
                gw = width_at(gk);
            }
            if rows > 1 {
                // Tall: the button over the name.
                // Centred without the gap after the last one.
                let mut gx = x + (w - gw + 4.0 * k) / 2.0;
                for g in button {
                    gx += glyph(c, g, gx, y + h * 0.34, gk) + 4.0 * k;
                }
                c.text(x + (w - lw) / 2.0, y + h * 0.56, &label, label_f, front);
            } else {
                // Wide: the button beside the name.
                let mut gx = x + (w - gw - lw - 6.0 * k) / 2.0;
                for g in button {
                    gx += glyph(c, g, gx, y + h / 2.0, gk) + 4.0 * k;
                }
                c.text(gx + 6.0 * k, y + h / 2.0 - 12.6 * k, &label, label_f, front);
            }
        }
    }
}

/// The folder of the user's pictures for the achievements: `<id>.png` (or
/// .jpg, .bmp, .gif).
pub(crate) const ICONS_DIR: &str = "achievements-icons";

/// The pictures read so far, by folder and id (emptied as the page opens,
/// so that new ones are seen).
type IconCache = BTreeMap<(PathBuf, u32), Option<std::sync::Arc<paint::Icon>>>;
static ICON_CACHE: Mutex<IconCache> = Mutex::new(BTreeMap::new());

/// The pictures for `ids` in `dir`, as read; each file is read once.
fn icons_in(
    dir: &Path,
    ids: impl Iterator<Item = u32>,
) -> BTreeMap<u32, std::sync::Arc<paint::Icon>> {
    let mut cache = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    ids.filter_map(|id| {
        cache
            .entry((dir.to_owned(), id))
            .or_insert_with(|| {
                ["png", "jpg", "jpeg", "bmp", "gif"]
                    .iter()
                    .map(|ext| dir.join(format!("{id}.{ext}")))
                    .find(|p| p.is_file())
                    .and_then(|p| paint::load_icon(&p))
                    .map(std::sync::Arc::new)
            })
            .clone()
            .map(|icon| (id, icon))
    })
    .collect()
}

/// The pictures for `ids`: the user's own, or those the program carries.
fn icons_of(ids: impl Iterator<Item = u32>) -> BTreeMap<u32, std::sync::Arc<paint::Icon>> {
    if let Some(dir) = path_of(ICONS_DIR) {
        return icons_in(&dir, ids);
    }
    let mut cache = ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner());
    ids.filter_map(|id| {
        cache
            .entry((PathBuf::new(), id))
            .or_insert_with(|| {
                let bytes = host().carried(&format!("{ICONS_DIR}/{id}.png"))?;
                paint::read_picture(bytes).map(std::sync::Arc::new)
            })
            .clone()
            .map(|icon| (id, icon))
    })
    .collect()
}

fn ids_of(items: &[Item]) -> impl Iterator<Item = u32> + '_ {
    items.iter().filter_map(|i| match i {
        Item::One { id, .. } => Some(*id),
        _ => None,
    })
}

fn show_board() {
    let (
        items,
        selected,
        scroll,
        filter,
        search,
        focus,
        all,
        keyboard,
        cursor,
        settings,
        welcome,
        arrange,
        entry,
        more,
        pressed,
        device,
        other,
        deep,
        line,
        group,
        album,
    ) = {
        let b = board();
        // (Late, from another thread: the page was closed meanwhile.)
        if !b.open {
            return;
        }
        (
            b.items.clone(),
            b.selected,
            b.scroll,
            b.filter,
            b.search.clone(),
            b.focus,
            b.all,
            b.keyboard,
            b.cursor,
            b.settings,
            b.welcome,
            b.arrange,
            b.entry.clone(),
            b.more,
            b.pressed
                .filter(|(_, at)| at.elapsed() < PRESS_SHOWN)
                .map(|(p, _)| p),
            b.device,
            b.other.clone(),
            b.deep,
            b.line,
            b.group,
            b.album,
        )
    };
    let icons = icons_of(ids_of(&items));
    let checklist = filter == Filter::Checklist;
    let on_aim = matches!(items.get(selected), Some(Item::Aim(_) | Item::Near(_)));
    let data = BoardData {
        items,
        other,
        deep: (checklist || filter.columns()) && deep,
        line: checklist.then(|| checklist::goal(line)).flatten(),
        group: (filter == Filter::Stats).then_some(group),
        album,
        got: progress(),
        config: config().clone(),
        names: names(),
        selected,
        scroll,
        filter,
        search,
        focus,
        all,
        keyboard,
        cursor,
        settings,
        welcome,
        arrange,
        entry,
        more,
        on_gear: GEAR_FOCUS.load(Ordering::Relaxed),
        aside: board_aside().then(only_shows),
        games_map: map_page::over_map_is_shown(),
        // (With the achievements off it heads the other tabs too.)
        whole: (checklist || filter != Filter::Map && !config().achievements)
            .then(checklist::whole),
        found: (filter == Filter::Map).then(map::found),
        // (The checklist shows the same photos as the map.)
        no_pack: matches!(filter, Filter::Map | Filter::Album | Filter::Checklist)
            && !pack::has_pack(),
        on_map: map_focused(),
        // (On the left, a line near its end shows its place's photo too; on
        // the map's tab, its button is the photo's while the map has it.)
        photo: checklist && (deep || on_aim) && map::has_photo()
            || filter == Filter::Map && map_focused() && map::tab_has_photo(),
        turns: matches!(filter, Filter::Map | Filter::Checklist) && map::turns(),
        here: map::me().is_some(),
        pressed,
        device,
        icons,
        offset: local_offset(),
    };
    let data = Arc::new(data);
    *LAST.lock().unwrap_or_else(PoisonError::into_inner) = Some(data.clone());
    show(data);
}

/// What the page showed last, for the map to move on it.
static LAST: Mutex<Option<Arc<BoardData>>> = Mutex::new(None);

/// Whether our places show on the game's own map too.
pub fn over_games_map() -> bool {
    config().on_games_map()
}

/// Positions of the visible places of one kind, for a host's native markers.
pub fn native_map_points(kind: &str) -> Vec<(usize, [f32; 3])> {
    if !over_games_map() || map::over_hidden() {
        return Vec::new();
    }
    let (layers, hide_done, _, regions) = map::over_for();
    let data = map::data();
    let Some(layer) = layers.into_iter().find(|&layer| data.layers[layer].key == kind) else {
        return Vec::new();
    };
    let circles = map::circles::circles();
    map::over(&[layer], hide_done, &regions)
        .pins
        .into_iter()
        .map(|(id, _)| {
            let (x, y, height) = circles.spot(id);
            let z = height.or_else(|| map::ground_at(id)).unwrap_or_default();
            (id, [x, y, z])
        })
        .collect()
}

/// How large the player has the places' icons, 1 as usual.
pub fn icons_size() -> f32 {
    config().icons()
}

/// Whether they show on its minimap.
pub fn on_the_minimap() -> bool {
    config().on_minimap()
}

/// Whether they show at its compass.
pub fn at_the_compass() -> bool {
    config().on_compass()
}

/// The game's compass, by its settings, as the host tells: 0 it is off, 1 it
/// shows, 2 it shows with a destination only; anything else: not known.
static HAS_COMPASS: std::sync::atomic::AtomicU8 =
    std::sync::atomic::AtomicU8::new(if cfg!(test) { 1 } else { u8::MAX });

/// Tells how the game's settings have its compass (`HAS_COMPASS`).
pub fn compass_is(now: u8) {
    HAS_COMPASS.store(now, Ordering::Relaxed);
}

/// Whether there is a compass at all: without, nothing of ours is said of it.
fn compass_there() -> bool {
    matches!(HAS_COMPASS.load(Ordering::Relaxed), 1 | 2)
}

/// Whether the game is to draw them itself, where it can.
pub fn signs_by_the_game() -> bool {
    config().by_the_game
}

/// What shows there is to be put there anew when this is another.
pub fn over_map_for() -> impl PartialEq + use<> {
    (
        map::over_for(),
        map_page::over_filter_for(),
        map::theirs::now(),
        guide::to(),
    )
}

/// The page without its map, as last painted: what it shows, the output's
/// size, and the picture.
type Painted = (Arc<BoardData>, (u32, u32), Image);
static PAGE: Mutex<Option<Painted>> = Mutex::new(None);

/// Whether the page shows a map now.
fn on_a_map() -> bool {
    if !board_open_now() {
        return false;
    }
    let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    last.as_ref().is_some_and(|d| {
        matches!(d.filter, Filter::Checklist | Filter::Map) && d.settings.is_none()
    })
}

/// Only the map changed on the page.
fn show_map() {
    let last = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone();
    if let Some(data) = last {
        show(data);
    }
}

fn show(data: Arc<BoardData>) {
    let scene = matches!(data.filter, Filter::Checklist | Filter::Map).then(map::scene);
    let still = pattern::Still::default();
    host().show_board(Arc::new(move |w, h| {
        let paint = || paint_page(&data, scene.as_ref(), w, h);
        if snows_on(&data) {
            pattern::snowed(&still, (w, h), welcome::ground_at, paint)
        } else {
            paint()
        }
    }));
}

/// Whether snow falls on the page.
fn snows_on(d: &BoardData) -> bool {
    // (In the tutorial on the list's window it shows.)
    let there = d.welcome.is_none_or(|w| w.shows_list());
    d.config.pattern.snows() && d.arrange.is_none() && there
}

/// How often the page is to be painted again for the snow that falls on it;
/// None while none does. (Not where the page only shows beside a game that is
/// played: that has the computer to itself.)
pub fn snowing() -> Option<std::time::Duration> {
    if !board_open_now() || !game_held() || !config().pattern.snows() {
        return None;
    }
    let last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
    last.as_ref()
        .is_some_and(|d| snows_on(d))
        .then_some(pattern::SNOWS_EVERY)
}

/// The page, with its map if it has one: the page itself is painted once
/// for all the moves of the map.
fn paint_page(d: &Arc<BoardData>, scene: Option<&map::Scene>, w: u32, h: u32) -> Option<Image> {
    let k = page_scale(w, h, d.config.list_scale);
    let rect = d.map_rect((w as f32 / k, h as f32 / k));
    let rect = rect.filter(|_| d.arrange.is_none());
    let (Some(rect), Some(scene)) = (rect, scene) else {
        return paint_board(d, w, h);
    };
    let mut page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
    if !page
        .as_ref()
        .is_some_and(|(of, size, _)| Arc::ptr_eq(of, d) && *size == (w, h))
    {
        *page = Some((d.clone(), (w, h), paint_board(d, w, h)?));
    }
    let (_, _, under) = page.as_ref()?;
    let mut image = Image {
        width: under.width,
        height: under.height,
        pixels: under.pixels.clone(),
        mask: under.mask.clone(),
        alpha: under.alpha.clone(),
    };
    drop(page);
    use_list_look(&d.config);
    let mut map = map_page::picture(d, scene, rect, k)?;
    let (x0, y0) = ((rect.0 * k).round() as usize, (rect.1 * k).round() as usize);
    let (mw, mh, width) = (map.w as usize, map.h as usize, image.width as usize);
    // (Its corners are rounded into the page's colour: on a pattern, what is
    // under them stays.)
    let [r, g, b] = pal().page.map(u32::from);
    let page = r << 16 | g << 8 | b;
    let corner = |i: usize, n: usize| i.min(n - 1 - i) < (map_page::ROUND * k) as usize;
    let patterned = d.config.pattern != pattern::Pattern::NONE || gui::worn();
    for (y, row) in map.words().chunks_exact(mw).enumerate() {
        let Some(line) = image.pixels.get_mut((y0 + y) * width..(y0 + y + 1) * width) else {
            break;
        };
        let cut = patterned && corner(y, mh);
        for (x, (to, from)) in line[x0.min(width)..].iter_mut().zip(row).enumerate() {
            if cut && from & 0x00ff_ffff == page && corner(x, mw) {
                continue;
            }
            let [b, g, r, _] = from.to_le_bytes();
            *to = [r, g, b];
        }
    }
    Some(image)
}

/// Something the page shows was found later than the page was made (the
/// criminal profiles, looked for in the background): it is shown again.
pub fn found_later() {
    refresh_board();
}

/// Shows the page again with the progress as it is now (the worker, after
/// the title reported some).
fn refresh_board() {
    {
        let mut b = board();
        if !b.open {
            return;
        }
        // The chosen card stays chosen, wherever it is now.
        let was = b.items.get(b.selected).and_then(Item::ident);
        let other = b.other.items.get(b.other.selected).and_then(Item::ident);
        let at = b.selected;
        b.refresh();
        b.selected = found_again(&b.items, was, b.selected);
        b.other.selected = found_again(&b.other.items, other, b.other.selected);
        let moved = b.selected != at;
        b.settle(moved);
    }
    show_board();
}

/// The player moved while the page shows: the checklist's places nearby and
/// a line's places by distance anew, when they show and are not as they were
/// (now and then).
fn near_moved() {
    static LAST: Mutex<Option<std::time::Instant>> = Mutex::new(None);
    {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if last.is_some_and(|t| t.elapsed() < Duration::from_secs(1)) {
            return;
        }
        *last = Some(std::time::Instant::now());
    }
    let c = config();
    let Some(me) = map::me() else {
        return;
    };
    let shown: Vec<corner::Near> = {
        let b = board();
        // (How far a trip's next place is.)
        let skip = |i: &Item| match i {
            Item::Trip(trip::Row::Skip { place, far }) => {
                let (x, y) = map::circles::shown_at(*place);
                let now = guide::shown_metres((x - me.x).hypot(y - me.y));
                Some(guide::to() != Some(*place) || *far != Some(now))
            }
            _ => None,
        };
        let rows = b.items.iter().chain(&b.other.items);
        // (The trips over the map's rows, as what shows and is done now.)
        let trips = |i: &&Item| matches!(i, Item::Trip(_));
        let anew = b.open && b.filter == Filter::Map && {
            let shown: Vec<&Item> = b.items.iter().filter(trips).collect();
            let (over, own) = map::plan::trips();
            let now = over.into_iter().chain(own).map(Item::Trip);
            !shown.is_empty() && !now.eq(shown.into_iter().cloned())
        };
        if anew || b.open && rows.filter_map(skip).any(|anew| anew) {
            drop(b);
            refresh_board();
            return;
        }
        if !b.open || b.filter != Filter::Checklist || !b.search.trim().is_empty() {
            return;
        }
        let ordered = |items: &[Item]| items.iter().any(|i| matches!(i, Item::Order(true)));
        if (ordered(&b.items) || ordered(&b.other.items)) && map::order_old(&me) {
            drop(b);
            refresh_board();
            return;
        }
        near_shown(&b)
    };
    if !c.nearby || !c.near {
        return;
    }
    // (Which way they are does not show in the list.)
    let now = corner::near(&me, c, checklist::NEAR_ROWS);
    let same =
        |a: &corner::Near, b: &corner::Near| (a.place, a.far, a.rise) == (b.place, b.far, b.rise);
    if now.len() != shown.len() || !now.iter().zip(&shown).all(|(a, b)| same(a, b)) {
        refresh_board();
    }
}

/// The places nearby as the checklist's parts' column shows them: the
/// other column, once gone into a line.
fn near_shown(b: &Board) -> Vec<corner::Near> {
    let left = if b.deep { &b.other.items } else { &b.items };
    (left.iter())
        .filter_map(|i| match i {
            Item::Near(n) => Some(*n),
            _ => None,
        })
        .collect()
}

/// Where the card known as `was` is in `items` now (or `at` still).
fn found_again(items: &[Item], was: Option<String>, at: usize) -> usize {
    let Some(was) = was else {
        return at;
    };
    if items.get(at).and_then(Item::ident).as_ref() == Some(&was) {
        return at;
    }
    (items.iter())
        .position(|i| i.ident().as_ref() == Some(&was))
        .unwrap_or(at)
}

/// Whether the player can be taken to the places at once (`teleport`).
pub fn teleports_on() -> bool {
    config().teleport
}

/// The ground of the page, opaque, blue lowest.
pub fn page_ground() -> u32 {
    use_list_look(config());
    let [r, g, b] = pal().page;
    u32::from_le_bytes([b, g, r, 0xFF])
}

/// Whether it is worth knowing if there is a destination: one can be taken
/// there, or the game's compass has how far it is, above our notices.
pub fn goal_asked() -> bool {
    teleports_on() || compass_there()
}

/// Whether the page shows (and takes the input).
pub fn board_open() -> bool {
    board().open
}

/// Whether the page is open, as last opened or closed: without waiting on
/// the page (for the game's input, read many times a frame).
static OPEN: AtomicBool = AtomicBool::new(false);

pub fn board_open_now() -> bool {
    OPEN.load(Ordering::Acquire)
}

/// The page was opened for another screen than the game's (`Config::second`).
static ASIDE: AtomicBool = AtomicBool::new(false);
/// There, it only shows: the game goes on, and the keys and the pad are its.
static ONLY_SHOWS: AtomicBool = AtomicBool::new(false);

/// Whether the page (and the editor of the places) is on another screen than
/// the game's.
pub fn board_aside() -> bool {
    board_open_now() && ASIDE.load(Ordering::Acquire)
}

/// Whether it only shows there, the game played meanwhile.
fn only_shows() -> bool {
    board_aside() && ONLY_SHOWS.load(Ordering::Acquire)
}

/// The page is put on the screen chosen, where that is there and not the
/// game's; it has the keys and the pad.
fn put_aside() {
    ONLY_SHOWS.store(false, Ordering::Release);
    ASIDE.store(elsewhere(config()), Ordering::Release);
}

/// Whether the screen chosen for the page is there and not the game's.
fn elsewhere(c: &Config) -> bool {
    // (A test's host has no screens: there, number 99 is another one.)
    if cfg!(test) && c.second == 99 {
        return true;
    }
    (host().screens().iter()).any(|s| s.number == c.second && !s.game)
}

/// The number of the screen chosen for the page; 0: none.
pub fn board_screen() -> u8 {
    config().second
}

/// A screen as the gear names it: its number, its name and its size, and
/// that it is the main one.
fn screen_text(lang: Lang, s: &Screen, short: bool) -> String {
    let (n, w, h) = (s.number, s.width, s.height);
    let mut text = match s.name.as_str() {
        "" => format!("{n} · {w}×{h}"),
        name if short => format!("{n} · {name}"),
        name => format!("{n} · {name} · {w}×{h}"),
    };
    if s.main {
        text += &format!(" ({})", checklist::word(lang, "@second_main"));
    }
    text
}

/// The screen chosen for the list, as the gear names it (`short`: with no
/// size, as the welcome window does).
fn chosen_screen(c: &Config, short: bool) -> String {
    let n = c.second;
    let screen =
        (host().screens().into_iter()).find(|s| if n == 0 { s.game } else { s.number == n });
    match (screen, n) {
        (Some(s), _) => screen_text(c.lang, &s, short),
        (None, 0) => checklist::word(c.lang, "@second_off").to_owned(),
        (None, n) => n.to_string(),
    }
}

/// The screen after `now` (or before it) as the gear goes through them, by
/// their numbers; the game's is 0: the list is over the game, wherever that
/// goes.
fn next_screen(now: u8, screens: &[Screen], forward: bool) -> u8 {
    let all: Vec<u8> = (screens.iter())
        .map(|s| if s.game { 0 } else { s.number })
        .collect();
    // (The one chosen may be gone, or the game's now: over the game it is.)
    let place = |n| all.iter().position(|&a| a == n);
    let Some(at) = place(now).or_else(|| place(0)) else {
        return 0;
    };
    all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
}

/// The user shut the window the page is on another screen: it does not come
/// by itself again, until the page is asked for.
static SHUT: AtomicBool = AtomicBool::new(false);

/// That window was shut, by its own cross or from the taskbar.
pub fn aside_shut() {
    if board_aside() {
        SHUT.store(true, Ordering::Release);
        board().close();
    }
}

/// Where the page's window goes on the screen chosen for it, `size` big in
/// that screen's `area`: where the user left it, else in the middle.
pub fn aside_place(size: (u32, u32), area: (u32, u32)) -> (u32, u32) {
    let middle = |n: u32, i: u32| n.saturating_sub(i) / 2;
    match config().second_at {
        Some(at) => spot_place(at, size, area),
        None => (middle(area.0, size.0), middle(area.1, size.1)),
    }
}

/// Whether the page has the whole of the other screen it is on.
pub fn aside_full() -> bool {
    config().second_full && board_aside()
}

/// It has the whole screen now, or is a window again (F11, its button at the
/// foot, or the one of its frame).
pub fn aside_full_switch() {
    if !board_aside() {
        return;
    }
    let on = !config().second_full;
    let value = if on { "on" } else { "off" };
    change_config(|c| c.second_full = on, "second_full", value);
    show_board();
}

/// The mouse was pressed at `(x, y)` of the room `area` the page on another
/// screen is in: on its button that gives it the whole screen, or not.
pub fn aside_pressed((x, y): (f32, f32), area: (u32, u32), page: (u32, u32)) -> bool {
    let spot = *FULL_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
    let Some([x0, y0, x1, y1]) = spot.filter(|_| board_aside() && !arranging()) else {
        return false;
    };
    let (x, y) = (
        x - board_left(area.0, page.0) as f32,
        y - board_top(area.1, page.1) as f32,
    );
    let on = (x0..x1).contains(&x) && (y0..y1).contains(&y);
    if on {
        aside_full_switch();
    }
    on
}

/// Where that button is on the page as last painted, in pixels.
static FULL_SPOT: Mutex<Option<[f32; 4]>> = Mutex::new(None);

/// The button at the foot of a page on another screen that gives it the whole
/// of it, or makes it a window again, ending at `x1`: its picture, its key and
/// what it does (that where there is room, `room` in all). Where what is left
/// of the foot ends.
fn paint_full(c: &mut paint::Canvas, d: &BoardData, (x0, x1): (f32, f32), cy: f32, k: f32) -> f32 {
    let mut spot = FULL_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
    *spot = None;
    if d.aside.is_none() {
        return x1;
    }
    let full = d.config.second_full;
    let word = if full {
        "@second_window"
    } else {
        "@second_full"
    };
    let word = checklist::word(d.config.lang, word);
    // (Where F11 is the page's own key, it does that.)
    let key = [Glyph::Key("F11".into())];
    let key = &key[usize::from(d.config.key == Some(0x7A))..];
    let (side, icon, gap) = (12.0 * k, 16.0 * k, 9.0 * k);
    // (Clear of the corner that sizes it.)
    let right = x1 - if full { 0.0 } else { 6.0 * k };
    let long = |c: &mut paint::Canvas, word: &str| {
        let rest = if key.is_empty() && word.is_empty() {
            0.0
        } else {
            gap + prompt_width(c, key, word, k)
        };
        side * 2.0 + icon + rest
    };
    let mut word = word;
    let mut wide = long(c, word);
    if wide > (x1 - x0) * 0.24 {
        word = "";
        wide = long(c, word);
    }
    let (left, r) = (right - wide, 18.0 * k);
    c.rounded(left, cy - r, right, cy + r, r, pal().tile);
    let (cx, s) = (left + side + icon / 2.0, icon / 2.0);
    // Its four corners, turned out, or in where it is a window again.
    let arm = s * 0.72;
    for (dx, dy) in [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)] {
        let far = if full { s - arm } else { s };
        let to = if full { s } else { s - arm };
        let at = (cx + dx * far, cy + dy * far);
        c.line(at, (cx + dx * to, at.1), 2.2 * k, pal().white);
        c.line(at, (at.0, cy + dy * to), 2.2 * k, pal().white);
    }
    prompt(c, key, word, cx + s + gap, cy, k, pal().white);
    *spot = Some([left, cy - r, right, cy + r]);
    left - 14.0 * k
}

/// The user moved it to `at` there.
pub fn aside_moved(at: (f32, f32), size: (u32, u32), area: (u32, u32)) {
    let spot = spot_at(at, size, area);
    if config().second_at != Some(spot) {
        let value = place_text(Some(spot));
        change_config(|c| c.second_at = Some(spot), "second_place", &value);
    }
}

/// Whether the page is being sized with the mouse.
pub fn board_sized() -> bool {
    gripped().is_some()
}

/// The picture of that window in the taskbar, `side` pixels each way: blue,
/// green, red and how much is there.
pub fn window_picture(side: u32) -> Vec<u32> {
    let Some(mut c) = paint::Canvas::new(side, side) else {
        return Vec::new();
    };
    let (n, accent) = (side as f32, accent_of(&Config::default()));
    c.fill(accent);
    c.trophy(n / 2.0, n / 2.0, n * 0.66, [255; 3], accent);
    let px = c.finish();
    (px.iter().enumerate())
        .map(|(i, &[r, g, b])| {
            let (x, y) = (i as u32 % side, i as u32 / side);
            let out =
                paint::rounded_distance(0.0, 0.0, n, n, n * 0.2, x as f32 + 0.5, y as f32 + 0.5);
            let much = (0.5 - out).clamp(0.0, 1.0);
            let part = |v: u8| (f32::from(v) * much) as u8;
            u32::from_le_bytes([part(b), part(g), part(r), (much * 255.0) as u8])
        })
        .collect()
}

/// Now and then while there is the game: the page is always there on another
/// screen chosen for it, by itself, to be looked at; the game goes on. (Not
/// before the welcome window was seen, which is over the game.)
pub fn aside_by_itself() {
    let c = config();
    if c.second == 0 || c.tutorial || board_open_now() || SHUT.load(Ordering::Acquire) {
        return;
    }
    if welcome::news::due(c) || !elsewhere(c) {
        return;
    }
    {
        let mut b = board();
        if b.open {
            return;
        }
        open_page(&mut b, true);
    }
    show_board();
}

/// The keys and the pad go to the page on the other screen (again).
fn take_over(b: &mut Board) {
    ONLY_SHOWS.store(false, Ordering::Release);
    b.device = device_now();
    // (What is held now does nothing until let go.)
    b.held = u32::MAX;
    b.repeat_at = None;
}

/// The game goes on and has them, the page staying on the other screen;
/// false where it is over the game.
fn hand_back(b: &mut Board) -> bool {
    if !board_aside() {
        return false;
    }
    // (What waits for a key, or is typed, is let go: they are the game's.)
    if b.settings.is_some_and(|s| s.capture.is_some()) {
        end_capture(b);
    }
    b.keyboard = None;
    leave_arrange(b);
    ONLY_SHOWS.store(true, Ordering::Release);
    b.focus = false;
    b.all = false;
    map::touched();
    true
}

/// While the page only shows on another screen, as often as the pad is looked
/// at: its prompt is told for what the player uses now, and for what it does
/// now.
pub fn aside_tick() {
    static WAS: Mutex<Option<(Device, bool)>> = Mutex::new(None);
    let now = only_shows().then(|| (device_now(), map_page::over_map_is_shown()));
    let was = std::mem::replace(
        &mut *WAS.lock().unwrap_or_else(PoisonError::into_inner),
        now,
    );
    if let Some((device, _)) = now.filter(|_| was != now) {
        board().device = device;
        show_board();
    }
}

/// A page that only shows was clicked: the page takes the keys and the pad.
/// (One is steered at a time: the page with the mouse and the game with the
/// pad, both at once, is what nobody wants.) Whether it did.
pub fn clicked_on_aside() -> bool {
    if !only_shows() {
        return false;
    }
    take_over(&mut board());
    show_board();
    true
}

/// The other screen is gone: the page is over the game again, or shut where
/// the game is played.
pub fn other_screen_gone() {
    if only_shows() {
        board().close();
    } else {
        ASIDE.store(false, Ordering::Release);
        show_board();
    }
}

/// Whether a place guided to is to be set on the game's own map.
pub fn sets_on_game_map() -> bool {
    config().mark
}

/// The exact place of one chosen on the page's map that is only a circle:
/// the map goes there. False: it is none.
fn reveal(b: &mut Board, place: usize) -> bool {
    let told = map::circles::reveal(place);
    if told {
        b.refresh();
        map::go_to(place, false);
    }
    told
}

/// The place chosen on the page's map, where the page shows one.
///
/// Where it is, if it can be set on the game's map; with none chosen on the
/// map's own tab the middle of the map, where one may be chosen next.
fn aimed_on_page() -> Option<(f32, f32)> {
    if !game_stopped() || !config().mark {
        return None;
    }
    let filter = board().filter;
    if !matches!(filter, Filter::Map | Filter::Checklist) {
        return None;
    }
    match map::looked_at() {
        (Some(place), _) => guide::marks(place).then(|| map::circles::shown_at(place)),
        (None, middle) if filter == Filter::Map => map::me().map(|me| {
            // (Not where the player stands: the game's map puts its cursor
            // there as it opens, which could not be told then.)
            let by = (middle.0 - me.x).hypot(middle.1 - me.y) < 40.0;
            (middle.0 + if by { 80.0 } else { 0.0 }, middle.1)
        }),
        _ => None,
    }
}

/// Now and then, the page shut or not: the places' timers go on, and what
/// shows of them is made anew (at most every 30 s; a countdown on the
/// page shown is painted anew each second).
pub fn timers_tick() {
    map::cooldown::tick();
    guide::tick();
}

/// Whether the keys and the pad are the page's now: it is open, and not only
/// shown on another screen.
pub fn game_held() -> bool {
    board_open_now() && !only_shows()
}

/// Whether the game is to stand now, what it showed blurred: the page is open
/// over it. One on another screen never stops it, used or only shown.
pub fn game_stopped() -> bool {
    board_open_now() && !ASIDE.load(Ordering::Acquire)
}

/// The page's key, as a virtual key; None when it is off.
pub fn page_key() -> Option<u8> {
    config().key
}

/// The modifiers held with the page's key (`MOD_*`).
pub fn page_key_mods() -> u8 {
    config().key_mods
}

/// The key that shows the hidden achievements while the page shows.
pub fn reveal_key() -> Option<u8> {
    config().reveal_key.filter(|_| board_open())
}

/// The same, without waiting on the page (for the keyboard's hook).
pub fn reveal_key_now() -> Option<u8> {
    config().reveal_key.filter(|_| game_held())
}

/// The page's key (or the pad's own button) went down: shows the page, or
/// hides it. On another screen it stays: there it is given the keys and the
/// pad, and pressed again the game has them back.
pub fn page_key_pressed() {
    {
        let mut b = board();
        // (Over the game's map it is the filter's, beside a list that only
        // shows too.)
        if (!b.open || only_shows()) && map_page::filter_key() {
            return;
        }
        if b.open && only_shows() {
            take_over(&mut b);
            drop(b);
            show_board();
            return;
        }
        if b.open {
            if hand_back(&mut b) {
                drop(b);
                show_board();
            } else {
                b.close();
            }
            return;
        }
        // (Shut there by hand, it comes again to be used.)
        let shows = !SHUT.load(Ordering::Acquire);
        open_page(&mut b, shows);
    }
    ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    show_board();
}

/// The page opens on the map's tab, from the filter over the game's map.
pub(crate) fn page_in_place() {
    {
        let mut b = board();
        if b.open {
            if !only_shows() {
                return;
            }
            // (It is there already, and is given the keys.)
            b.close();
        }
        b.filter = Filter::Map;
        open_page(&mut b, false);
    }
    ICON_CACHE.lock().unwrap_or_else(|e| e.into_inner()).clear();
    show_board();
}

/// The welcome window, if it has not been closed yet, or after an update
/// what is new, once: the host asks for it
/// once the game shows something to be pressed. Whether it shows now.
pub fn greet() -> bool {
    {
        let mut b = board();
        let news = welcome::news::due(config());
        if b.open || !config().tutorial && !news {
            return false;
        }
        open_page(&mut b, false);
        // (Over the game, where the player looks.)
        ASIDE.store(false, Ordering::Release);
        if news {
            welcome::news::open(&mut b);
        } else {
            welcome::open(&mut b, false);
        }
    }
    show_board();
    true
}

/// Opens the page; on another screen it `shows` only, or has the keys.
fn open_page(b: &mut Board, shows: bool) {
    {
        b.open = true;
        SHUT.store(false, Ordering::Release);
        put_aside();
        went::keep(true);
        // (Known before it is open: the game would have its input held for a
        // moment, and what is held then stays so till it is let go.)
        ONLY_SHOWS.store(shows && ASIDE.load(Ordering::Acquire), Ordering::Release);
        OPEN.store(true, Ordering::Release);
        b.settings = None;
        if b.arrange.take().is_some() {
            ARRANGING.store(false, Ordering::Release);
        }
        b.hidden = Hidden::Folded;
        b.search.clear();
        b.focus = false;
        b.all = false;
        b.keyboard = None;
        b.entry = None;
        b.more = None;
        b.cursor = 0;
        b.device = device_now();
        b.selected = 0;
        b.scroll = 0.0;
        // What is held as it opens does nothing until let go.
        b.held = u32::MAX;
        b.repeat_at = None;
        let filter = b.filter;
        map::order_anew();
        if matches!(
            filter,
            Filter::Checklist | Filter::Album | Filter::Stats | Filter::Map
        ) {
            checklist::read(config(), false);
        }
        b.narrow(filter);
    }
}

/// The reveal key went down while the page shows: the hidden ones are
/// listed masked, then all revealed, then folded again.
pub fn reveal_key_pressed() {
    {
        let mut b = board();
        if !b.open
            || b.welcome.is_some()
            || b.arrange.is_some()
            || matches!(
                b.filter,
                Filter::Checklist | Filter::Album | Filter::Stats | Filter::Map
            )
        {
            return;
        }
        // Listed masked, then all revealed, then folded again.
        let masked: BTreeSet<u32> = b
            .items
            .iter()
            .filter_map(|i| match i {
                Item::Masked { id, .. } => Some(*id),
                _ => None,
            })
            .collect();
        let next = match &b.hidden {
            Hidden::Folded => Hidden::Listed(BTreeSet::new()),
            Hidden::Listed(shown) if !masked.is_empty() => {
                Hidden::Listed(shown.union(&masked).copied().collect())
            }
            Hidden::Listed(_) => Hidden::Folded,
        };
        b.hide_as(next);
    }
    show_board();
}

/// The page's actions, as `board_input` takes them.
pub const NAV_UP: u32 = 1;
pub const NAV_DOWN: u32 = 2;
pub const NAV_PAGE_UP: u32 = 4;
pub const NAV_PAGE_DOWN: u32 = 8;
pub const NAV_CONFIRM: u32 = 16;
pub const NAV_BACK: u32 = 32;
/// The next filter, and the one before.
pub const NAV_FILTER: u32 = 64;
pub const NAV_FILTER_BACK: u32 = 128;
pub const NAV_LEFT: u32 = 256;
pub const NAV_RIGHT: u32 = 512;
/// The search's on-screen keyboard, and its erasing.
pub const NAV_SEARCH: u32 = 1024;
pub const NAV_ERASE: u32 = 2048;
/// The on-screen keyboard's capitals, and done.
pub const NAV_CAPS: u32 = 4096;
pub const NAV_MENU: u32 = 8192;
/// The gear's page (X, or the square): outside the on-screen keyboard.
pub const NAV_GEAR: u32 = 16384;
/// The arrow over the game to the chosen place, or none (R3, G).
pub const NAV_GUIDE: u32 = 32768;
/// The chosen place's code, kept back until then (C; the gear's button).
pub const NAV_CODE: u32 = 65536;
/// Into the search box, to type there (Ctrl+F).
pub const NAV_FIND: u32 = 131072;
/// What else can be done with the place chosen on the map (N).
pub const NAV_MORE: u32 = 262144;

/// The d-pad is on the gear (up from the first card).
static GEAR_FOCUS: AtomicBool = AtomicBool::new(false);

/// How soon a move held for so `long` is made again, and how many rows it
/// goes then: the longer, the faster.
fn pace(long: Duration) -> (Duration, usize) {
    let (every, rows) = match long.as_millis() {
        0..1000 => (85, 1),
        1000..1800 => (55, 1),
        1800..3000 => (50, 2),
        3000..4500 => (50, 4),
        _ => (50, 7),
    };
    (Duration::from_millis(every), rows)
}

/// Whether a large photo shows that the sides turn.
pub fn photo_turns() -> bool {
    map::turns()
}

/// The left stick as it turns a large photo, from how far it is to the side:
/// [`NAV_LEFT`], [`NAV_RIGHT`] or neither.
pub fn photo_stick(x: f32) -> u32 {
    static WAS: AtomicU32 = AtomicU32::new(0);
    let now = stick_side(x, WAS.load(Ordering::Relaxed));
    WAS.store(now, Ordering::Relaxed);
    now
}

/// Once over to a side the stick stays there until nearly back, so a hand
/// that shakes turns one photo and not two.
fn stick_side(x: f32, was: u32) -> u32 {
    let past = |nav| if was == nav { 0.3 } else { 0.5 };
    if x < -past(NAV_LEFT) {
        NAV_LEFT
    } else if x > past(NAV_RIGHT) {
        NAV_RIGHT
    } else {
        0
    }
}

/// The actions held now (a poll's, from the pads and the keyboard), while
/// the page shows: up and down choose a card (repeating while held), the
/// shoulders a list's height, confirm shows or folds the hidden ones, back
/// hides the page.
pub fn board_input(held: u32) {
    use std::time::Instant;
    // What repeats while held (a page up or down does not: one press, one
    // page).
    const MOVES: u32 = NAV_UP | NAV_DOWN | NAV_LEFT | NAV_RIGHT;
    {
        let mut b = board();
        if !b.open {
            return;
        }
        let now = Instant::now();
        let pressed = held & !b.held;
        let mut acts = pressed;
        // How many rows a held move goes.
        let mut rows = 1;
        if pressed & MOVES != 0 {
            b.repeat_at = Some(now + Duration::from_millis(380));
            b.held_since = Some(now);
        } else if held & MOVES == 0 {
            b.repeat_at = None;
            b.held_since = None;
        } else if b.repeat_at.is_some_and(|at| now >= at) {
            acts |= held & MOVES;
            let long = b.held_since.map_or(Duration::ZERO, |since| now - since);
            let every;
            (every, rows) = pace(long);
            b.repeat_at = Some(now + every);
        }
        b.held = held;
        let device = device_now();
        if acts == 0 && device == b.device {
            return;
        }
        b.device = device;
        if b.arrange.is_some() {
            arrange_input(&mut b, acts, pressed, rows);
            drop(b);
            show_board();
            return;
        }
        if b.welcome.is_some() {
            welcome::input(&mut b, acts, pressed);
            drop(b);
            show_board();
            return;
        }
        if b.entry.is_some() {
            entry::input(&mut b, acts, pressed);
            drop(b);
            show_board();
            return;
        }
        if b.more.is_some() {
            more::input(&mut b, acts, pressed);
            drop(b);
            show_board();
            return;
        }
        if let Some(osk) = b.keyboard {
            keyboard_input(&mut b, osk, acts, pressed);
            drop(b);
            show_board();
            return;
        }
        // (An open card of the album has the keys, but for those that leave it.)
        if b.album.open.is_some() && b.settings.is_none() && album::input(&mut b, acts, pressed) {
            drop(b);
            show_board();
            return;
        }
        if pressed & NAV_FIND != 0 && b.settings.is_none() {
            into_search(&mut b);
            drop(b);
            show_board();
            return;
        }
        // The chosen place's code, before the gear has its button (on the
        // map the code has its own).
        let tells = if map_focused() {
            NAV_CODE
        } else {
            NAV_CODE | NAV_GEAR
        };
        if pressed & tells != 0
            && b.settings.is_none()
            && b.keyboard.is_none()
            && !map::large_open()
            && matches!(b.filter, Filter::Map | Filter::Checklist)
            && let Some(place) = map::scene().chosen
            && (map_focused() && reveal(&mut b, place) || map::tell_code(place))
        {
            drop(b);
            show_board();
            return;
        }
        // The gear: its button, or confirm while the d-pad is on it.
        let on_gear = GEAR_FOCUS.load(Ordering::Relaxed);
        // The gear sits after the tabs: R1 from the last one, L1 from the
        // first one.
        let past_tabs = b.filter == Filter::Map && pressed & NAV_FILTER != 0
            || b.filter == Filter::tabs(config().achievements)[0] && pressed & NAV_FILTER_BACK != 0;
        let opens = pressed & (NAV_MENU | NAV_GEAR) != 0
            || on_gear && pressed & NAV_CONFIRM != 0
            || past_tabs;
        if b.settings.is_some() || opens {
            // The buttons into or out of the gear show pressed too.
            for (bit, what) in [
                (NAV_FILTER_BACK, Press::FilterBack),
                (NAV_FILTER, Press::Filter),
                (NAV_GEAR | NAV_MENU, Press::Gear),
                (NAV_CONFIRM, Press::Confirm),
                (NAV_BACK, Press::Back),
                (NAV_SEARCH, Press::Search),
            ] {
                if pressed & bit != 0 {
                    press(&mut b, what);
                }
            }
            if b.settings.is_some() {
                for (bit, what) in [
                    (NAV_UP, Press::Up),
                    (NAV_DOWN, Press::Down),
                    (NAV_LEFT, Press::Left),
                    (NAV_RIGHT, Press::Right),
                ] {
                    if acts & bit != 0 {
                        press(&mut b, what);
                    }
                }
            }
            if b.settings.is_none() {
                map::focus(false, false);
                GEAR_FOCUS.store(false, Ordering::Relaxed);
                // (Past the map's tab there is one more.)
                if b.filter == Filter::Map && pressed & NAV_FILTER != 0 {
                    b.settings = Some(Settings::gps_tab());
                } else {
                    b.settings = Some(Settings::default());
                }
            } else {
                settings_input(&mut b, acts, pressed);
            }
            drop(b);
            show_board();
            return;
        }
        // The arrow over the game to the chosen place, or none.
        if pressed & NAV_GUIDE != 0
            && matches!(b.filter, Filter::Map | Filter::Checklist)
            && let Some(place) = map::scene().chosen.filter(|&p| guide::can(p))
        {
            guide::toggle(place);
            drop(b);
            show_board();
            return;
        }
        // A large photo of several: the sides turn it, once a push.
        const SIDES: u32 = NAV_LEFT | NAV_RIGHT;
        if acts & SIDES != 0 && matches!(b.filter, Filter::Map | Filter::Checklist) && map::turns()
        {
            for (bit, what, on) in [
                (NAV_LEFT, Press::Left, false),
                (NAV_RIGHT, Press::Right, true),
            ] {
                if pressed & bit != 0 {
                    map::turn(on);
                    press(&mut b, what);
                }
            }
            acts &= !SIDES;
            if acts == 0 {
                drop(b);
                show_board();
                return;
            }
        }
        if map_focused() && acts & (NAV_FILTER | NAV_FILTER_BACK) == 0 {
            map_input(&mut b, acts, pressed);
            drop(b);
            show_board();
            return;
        }
        if on_gear {
            // Down, back or a filter leaves the gear; up and the sides stay.
            if acts & (NAV_DOWN | NAV_BACK | NAV_PAGE_DOWN | NAV_FILTER | NAV_FILTER_BACK) != 0 {
                GEAR_FOCUS.store(false, Ordering::Relaxed);
            }
            if acts & (NAV_DOWN | NAV_PAGE_DOWN | NAV_BACK) != 0 {
                drop(b);
                show_board();
                return;
            }
        } else if acts & NAV_UP != 0
            && !b.deep
            && !b.items[..b.selected.min(b.items.len())]
                .iter()
                .any(Item::selectable)
        {
            // Up from the first card: the gear.
            GEAR_FOCUS.store(true, Ordering::Relaxed);
            drop(b);
            show_board();
            return;
        }
        for (bit, what) in [
            (NAV_CONFIRM, Press::Confirm),
            (NAV_BACK, Press::Back),
            (NAV_SEARCH, Press::Search),
            (NAV_PAGE_UP, Press::PageUp),
            (NAV_PAGE_DOWN, Press::PageDown),
            (NAV_FILTER_BACK, Press::FilterBack),
            (NAV_FILTER, Press::Filter),
        ] {
            if pressed & bit != 0 {
                press(&mut b, what);
            }
        }
        for (bit, what) in [(NAV_UP, Press::Up), (NAV_DOWN, Press::Down)] {
            if acts & bit != 0 {
                press(&mut b, what);
            }
        }
        // To the sides: the checklist's columns, parts and numbers.
        for (bit, what) in [(NAV_LEFT, Press::Left), (NAV_RIGHT, Press::Right)] {
            let again = pressed & bit == 0;
            if acts & bit != 0 && !on_gear && b.sideways(bit == NAV_RIGHT, again) {
                press(&mut b, what);
            }
        }
        // A photo is looked at from the list too (and from a line near its
        // end, on the left).
        let aim = matches!(b.items.get(b.selected), Some(Item::Aim(_) | Item::Near(_)));
        let photo_open = aim && map::large_open();
        if acts & (NAV_SEARCH | NAV_BACK) != 0
            && (b.deep || (aim && (acts & NAV_SEARCH != 0 || photo_open)))
            && b.filter == Filter::Checklist
        {
            let done = if acts & NAV_BACK != 0 {
                map::shrink()
            } else {
                map::has_photo() && map::enlarge()
            };
            if done {
                drop(b);
                show_board();
                return;
            }
        }
        if acts & NAV_SEARCH != 0 {
            b.all = false;
            b.keyboard = Some(Osk::new());
            b.cursor = b.search.chars().count();
        }
        // Out of the checklist's right column first.
        // (With something typed nothing is folded: that is cleared.)
        let folded = acts & NAV_BACK != 0 && b.search.is_empty() && b.back_one();
        if acts & NAV_BACK != 0 && !folded && !b.surface() {
            b.all = false;
            if b.search.is_empty() {
                // A clicked search box lets go first.
                if !b.focus {
                    // (On another screen it stays, and the game goes on.)
                    if !hand_back(&mut b) {
                        b.close();
                        return;
                    }
                    drop(b);
                    show_board();
                    return;
                }
                b.focus = false;
            }
            b.search.clear();
            let filter = b.filter;
            b.narrow(filter);
        }
        if acts & NAV_FILTER != 0 {
            let next = b.filter.turned(1, config().achievements);
            b.narrow(next);
        }
        if acts & NAV_FILTER_BACK != 0 {
            let before = b.filter.turned(-1, config().achievements);
            b.narrow(before);
        }
        // Moving in the list lets go of a chosen search box (what it
        // found stays): the letters are the page's keys again.
        if acts & (NAV_UP | NAV_DOWN | NAV_PAGE_UP | NAV_PAGE_DOWN) != 0 {
            b.focus = false;
            b.all = false;
        }
        for (bit, down) in [(NAV_UP, false), (NAV_DOWN, true)] {
            if acts & bit != 0 {
                for _ in 0..rows {
                    b.step(down);
                }
            }
        }
        // On a pad the triggers go a section up or down; PgUp and PgDn
        // a list's height.
        let pad = b.device != Device::Keys;
        let pad = pad && !(b.filter == Filter::Album && b.deep);
        if acts & NAV_PAGE_UP != 0 {
            if pad {
                b.section(false);
            } else {
                b.page(false);
            }
        }
        if acts & NAV_PAGE_DOWN != 0 {
            if pad {
                b.section(true);
            } else {
                b.page(true);
            }
        }
        if acts & NAV_CONFIRM == 0 || !b.choose() {
            b.settle(true);
        }
        b.follow();
    }
    show_board();
}

/// The page's actions while the map has them (its sticks and triggers are
/// [`map_moves`]'s).
fn map_input(b: &mut Board, acts: u32, pressed: u32) {
    for (bit, what) in [
        (NAV_CONFIRM, Press::Confirm),
        (NAV_BACK, Press::Back),
        (NAV_SEARCH, Press::Search),
        (NAV_UP, Press::Up),
        (NAV_DOWN, Press::Down),
        (NAV_LEFT, Press::Left),
        (NAV_RIGHT, Press::Right),
    ] {
        if acts & bit != 0 {
            press(b, what);
        }
    }
    if pressed & NAV_BACK != 0 && !map::shrink() {
        map::focus(false, false);
    }
    if pressed & NAV_SEARCH != 0 {
        map::enlarge();
    }
    if pressed & NAV_CAPS != 0 {
        map::to_me(false);
    }
    for (bit, dx, dy) in [
        (NAV_UP, 0.0, 1.0),
        (NAV_DOWN, 0.0, -1.0),
        (NAV_LEFT, -1.0, 0.0),
        (NAV_RIGHT, 1.0, 0.0),
    ] {
        if acts & bit != 0 {
            map::jump(dx, dy);
        }
    }
    for (bit, by) in [(NAV_PAGE_UP, 1.0 / 1.5), (NAV_PAGE_DOWN, 1.5)] {
        if pressed & bit != 0 {
            map::zoom(by, (0.0, 0.0), false);
        }
    }
    if pressed & NAV_CONFIRM != 0 && map::tick() {
        b.refresh();
    }
    if pressed & NAV_MORE != 0 {
        more::toggle(b);
    }
}

/// The mouse at `(x, y)` on the page moved or was pressed: whether that was
/// a scroll bar's, and whether the page is to be shown again.
fn bar_pointer(b: &mut Board, x: f32, y: f32, click: bool) -> (bool, bool) {
    let mut held = BAR.lock().unwrap_or_else(PoisonError::into_inner);
    if click {
        *held = b.bars().into_iter().find_map(|(other, l, left)| {
            let over = (left - 5.0..left + BAR_WIDE + 7.0).contains(&x)
                && (l.top..l.top + l.view).contains(&y);
            let scroll = if other { b.other.scroll } else { b.scroll };
            let (top, long) = l.thumb(scroll).filter(|_| over)?;
            // Beside its thumb: that comes to the mouse.
            let into = y - top;
            let on = (0.0..long).contains(&into);
            Some((other, if on { into } else { long / 2.0 }))
        });
    }
    let Some((other, into)) = *held else {
        return (false, false);
    };
    let Some((_, l, _)) = b.bars().into_iter().find(|bar| bar.0 == other) else {
        *held = None;
        return (false, false);
    };
    let to = l.scrolled(y - into);
    let scroll = if other {
        &mut b.other.scroll
    } else {
        &mut b.scroll
    };
    let moved = (*scroll - to).abs() > 0.1;
    *scroll = to;
    (true, moved || click)
}

/// Where the mouse is over the map, in units from its middle.
static OVER_MAP: Mutex<Option<(f32, f32)>> = Mutex::new(None);
/// The map is dragged: where the mouse was last on the page, and whether it
/// moved since it went down.
static DRAG: Mutex<Option<(f32, f32, bool)>> = Mutex::new(None);

/// The mouse at `(x, y)` on the page moved or was pressed: whether that was
/// the map's, and whether the page is to be shown again.
fn map_pointer(b: &mut Board, x: f32, y: f32, click: bool) -> (bool, bool) {
    let Some((x0, y0, x1, y1)) = b.map_rect() else {
        return (false, false);
    };
    let mut drag = DRAG.lock().unwrap_or_else(PoisonError::into_inner);
    if click || drag.is_some() {
        map::touched();
    }
    if let Some((px, py, moved)) = drag.filter(|_| !click) {
        let (dx, dy) = (x - px, y - py);
        // (A hand that shakes drags nothing.)
        if moved || dx.hypot(dy) > 4.0 {
            map::drag(dx, dy);
            *drag = Some((x, y, true));
        }
        return (true, false);
    }
    let inside = (x0..x1).contains(&x) && (y0..y1).contains(&y);
    // A large photo takes its own clicks, and the list keeps its focus if
    // it had it (the map taking it would put the photo away).
    if click && inside && map::large_open() {
        GEAR_FOCUS.store(false, Ordering::Relaxed);
        b.focus = false;
        match map_page::spot(x - x0, y - y0) {
            map_page::Spot::Prev => map::turn(false),
            map_page::Spot::Next => map::turn(true),
            _ => map::enlarge(),
        };
        return (true, true);
    }
    let at = (x - (x0 + x1) / 2.0, y - (y0 + y1) / 2.0);
    *OVER_MAP.lock().unwrap_or_else(PoisonError::into_inner) = inside.then_some(at);
    if !click {
        return (inside, false);
    }
    if !inside {
        map::focus(false, false);
        return (false, false);
    }
    GEAR_FOCUS.store(false, Ordering::Relaxed);
    map::focus(true, false);
    b.focus = false;
    let spot = map_page::spot(x - x0, y - y0);
    // (Any other click puts the list of what else can be done away.)
    if !matches!(spot, map_page::Spot::More | map_page::Spot::Act(_)) {
        b.more = None;
    }
    match spot {
        map_page::Spot::More => more::toggle(b),
        map_page::Spot::Act(i) => more::choose(b, i),
        map_page::Spot::Take(i) => {
            let place = map::scene().chosen;
            if let Some(&thing) = place.and_then(|p| map::gangs::things(p).get(i)) {
                map::show(thing);
                b.refresh();
            }
        }
        map_page::Spot::Button => {
            if map::tick() {
                b.refresh();
            }
        }
        map_page::Spot::Photo => {
            map::enlarge();
        }
        map_page::Spot::Guide => {
            if let Some(place) = map::scene().chosen {
                guide::toggle(place);
            }
        }
        map_page::Spot::Code => {
            if let Some(place) = map::scene().chosen
                && !reveal(b, place)
            {
                map::tell_code(place);
            }
        }
        // (A large photo's clicks are taken above.)
        map_page::Spot::Card | map_page::Spot::Prev | map_page::Spot::Next => {}
        map_page::Spot::Map => {
            *drag = Some((x, y, false));
        }
    }
    (true, true)
}

/// The mouse's button was let go: what is there is chosen, unless the map
/// was dragged.
fn map_let_go() {
    // The page's corner let go: its size is kept.
    let sized = RESIZING
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .take();
    if let Some((w, h)) = sized {
        // (Not wider than it shows, or it would jump once it is higher.)
        set_page_size(w.min(widest_of(h)), h);
        {
            let mut b = board();
            b.refresh();
            b.settle(true);
        }
        show_board();
    }
    *BAR.lock().unwrap_or_else(PoisonError::into_inner) = None;
    let drag = DRAG.lock().unwrap_or_else(PoisonError::into_inner).take();
    let at = *OVER_MAP.lock().unwrap_or_else(PoisonError::into_inner);
    if let (Some((_, _, false)), Some(at)) = (drag, at) {
        map::click(at);
        show_board();
    }
}

/// The on-screen keyboard's input, as a console's: the d-pad or stick
/// chooses a key and confirming presses it; the buttons on its keys press
/// them too; going back puts it away.
fn keyboard_input(b: &mut Board, mut osk: Osk, acts: u32, pressed: u32) {
    if acts & NAV_BACK != 0 {
        if b.entry.is_some() {
            entry::leave(b);
        }
        b.keyboard = None;
        return;
    }
    for (bit, dr, dc) in [
        (NAV_UP, -1, 0),
        (NAV_DOWN, 1, 0),
        (NAV_LEFT, 0, -1),
        (NAV_RIGHT, 0, 1),
    ] {
        if acts & bit != 0 {
            osk.step(dr, dc);
        }
    }
    b.keyboard = Some(osk);
    // The keys pressed: the chosen one, and those with their own button.
    let mut keys = Vec::new();
    if pressed & NAV_CONFIRM != 0 {
        keys.push(osk.key().0);
    }
    for (bit, key) in [
        (NAV_ERASE, OskKey::Backspace),
        (NAV_SEARCH, OskKey::Space),
        (NAV_FILTER_BACK, OskKey::CursorLeft),
        (NAV_FILTER, OskKey::CursorRight),
        (NAV_PAGE_UP, OskKey::Symbols),
        (NAV_PAGE_DOWN, OskKey::Accents),
        (NAV_CAPS, OskKey::Caps),
        (NAV_MENU, OskKey::Done),
    ] {
        // (Held on, it erases on: a note is long.)
        let erases = key == OskKey::Backspace && b.entry.is_some();
        if (if erases { acts } else { pressed }) & bit != 0 {
            keys.push(key);
        }
    }
    for key in keys {
        // Shown pressed where it is (as the keyboard was then).
        let first = b.keyboard.unwrap_or(osk).first_of(key);
        press(b, Press::Key(first.0, first.1));
        osk_press(b, key);
    }
}

/// What a key of the on-screen keyboard does.
fn osk_press(b: &mut Board, key: OskKey) {
    let typed = b.entry.as_ref().map_or(&b.search, |e| &e.text);
    let len = typed.chars().count();
    match key {
        OskKey::Char(ch) => {
            type_into(b, Some(ch));
        }
        OskKey::Space => {
            type_into(b, Some(' '));
        }
        OskKey::Backspace => {
            type_into(b, None);
        }
        OskKey::CursorLeft => b.cursor = b.cursor.min(len).saturating_sub(1),
        OskKey::CursorRight => b.cursor = (b.cursor + 1).min(len),
        OskKey::Symbols | OskKey::Accents | OskKey::Caps => {
            if let Some(osk) = b.keyboard.as_mut() {
                match key {
                    OskKey::Symbols => osk.switch(OskLayout::Symbols),
                    OskKey::Accents => osk.switch(OskLayout::Accents),
                    _ => osk.caps = !osk.caps,
                }
            }
        }
        OskKey::Done if b.entry.is_some() => entry::done(b),
        OskKey::Done => b.keyboard = None,
    }
}

/// Puts `ch` into the search where the cursor is (`None`: takes the one
/// before it out), and lists what matches; false when nothing changed.
fn type_into(b: &mut Board, ch: Option<char>) -> bool {
    if b.entry.is_some() {
        return entry::type_in(b, ch);
    }
    let mut chars: Vec<char> = b.search.chars().collect();
    let at = b.cursor.min(chars.len());
    match ch {
        None => {
            if at == 0 {
                return false;
            }
            chars.remove(at - 1);
            b.cursor = at - 1;
        }
        // A space starts nothing.
        Some(' ') if chars.is_empty() => return false,
        Some(ch) if !ch.is_control() && chars.len() < SEARCH_CHARS => {
            chars.insert(at, ch);
            b.cursor = at + 1;
        }
        Some(_) => return false,
    }
    b.search = chars.into_iter().collect();
    let filter = b.filter;
    b.narrow(filter);
    true
}

/// Where the page's left edge is, `page` wide in `total` (pixels or the
/// page's units): in the middle, or a fortieth of the width in from the
/// left or the right.
fn side_offset(total: f32, page: f32, side: u8) -> f32 {
    let room = (total - page).max(0.0);
    match side {
        1 => (total / 40.0).min(room),
        2 => (room - total / 40.0).max(0.0),
        _ => room / 2.0,
    }
}

/// Where the page's left edge goes in an output `w` wide, the page being
/// `page` wide.
pub fn board_left(w: u32, page: u32) -> u32 {
    if arranging() {
        return 0;
    }
    if aside_full() {
        return w.saturating_sub(page) / 2;
    }
    match config().list_at.filter(|_| !welcome::shows()) {
        Some(_) if gripped().is_some() => {
            page_origin((w as f32, 0.0), (page as f32, 0.0)).0.round() as u32
        }
        Some((x, _)) => along(x, page, w),
        None => page_origin((w as f32, 0.0), (page as f32, 0.0)).0.round() as u32,
    }
}

/// Where the page's top edge goes in an output `h` high, the page being
/// `page` high.
pub fn board_top(h: u32, page: u32) -> u32 {
    if arranging() {
        return 0;
    }
    if aside_full() {
        return h.saturating_sub(page) / 2;
    }
    match config().list_at.filter(|_| !welcome::shows()) {
        Some(_) if gripped().is_some() => {
            page_origin((0.0, h as f32), (0.0, page as f32)).1.round() as u32
        }
        Some((_, y)) => along(y, page, h),
        None => h.saturating_sub(page) / 2,
    }
}

/// How opaque the page is, 0 to 255.
pub fn board_alpha() -> u8 {
    if welcome::shows() || arranging() || board_aside() {
        return 255;
    }
    (u32::from(config().list_opacity.min(100)) * 255 / 100) as u8
}

/// The cursor over the client area (0..1 each way) moved or clicked while
/// the page shows: the card under it is chosen; a click on the hidden ones
/// shows or folds them.
fn board_pointer(nx: f32, ny: f32, click: bool) {
    {
        let mut b = board();
        if !b.open {
            return;
        }
        if b.arrange.is_some() {
            let changed = arrange_pointer(&mut b, nx, ny, click);
            drop(b);
            if changed {
                show_board();
            }
            return;
        }
        if b.welcome.is_some() {
            let changed = welcome::pointer(&mut b, nx, ny, click);
            drop(b);
            if changed {
                show_board();
            }
            return;
        }
        if b.entry.is_some() {
            let l = b.layout();
            let (wk, hk) = b.size;
            let (x0, y0) = page_origin((wk, hk), (l.bw, l.bh));
            if click && entry::click(&mut b, (nx * wk - x0, ny * hk - y0)) {
                drop(b);
                show_board();
            }
            return;
        }
        // The on-screen keyboard is a pad's: a click puts it away.
        if b.keyboard.is_some() {
            if click {
                b.keyboard = None;
                drop(b);
                show_board();
            }
            return;
        }
        let l = b.layout();
        let (wk, hk) = b.size;
        let (x0, y0) = page_origin((wk, hk), (l.bw, l.bh));
        let (x, y) = (nx * wk - x0, ny * hk - y0);
        // The corner that sizes it: dragged, the page follows.
        let sizing = RESIZING
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some();
        if sizing {
            let own = gripped().map(|(fx, fy)| (fx * wk, fy * hk));
            let size = dragged_size((nx * wk, ny * hk), (wk, hk), l.bw, own);
            *RESIZING.lock().unwrap_or_else(PoisonError::into_inner) = Some(size);
            drop(b);
            show_board();
            return;
        }
        let grip = on_grip(&l, (x, y));
        if GRIP_HOVER.swap(grip, Ordering::Relaxed) != grip {
            drop(b);
            show_board();
            b = board();
        }
        // A click anywhere but on the search box leaves the box.
        if click && b.focus {
            let (left, right) = *SEARCH_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
            if !((136.0..176.0).contains(&y) && (left..right).contains(&x)) {
                b.focus = false;
                drop(b);
                show_board();
                b = board();
            }
        }
        if click && grip {
            let c = config();
            *GRIPPED.lock().unwrap_or_else(PoisonError::into_inner) =
                Some((x0 / wk.max(1.0), y0 / hk.max(1.0)));
            *RESIZING.lock().unwrap_or_else(PoisonError::into_inner) = Some((c.list_w, c.list_h));
            drop(b);
            show_board();
            return;
        }
        if click && (136.0..176.0).contains(&y) {
            let (left, right) = *GEAR_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
            if (left..right).contains(&x) {
                if b.settings.is_some_and(|s| s.gps.is_none()) {
                    b.settings = None;
                    end_capture(&mut b);
                } else {
                    map::focus(false, false);
                    GEAR_FOCUS.store(false, Ordering::Relaxed);
                    b.settings = Some(Settings::default());
                    b.keyboard = None;
                }
                drop(b);
                show_board();
                return;
            }
        }
        if click && (136.0..176.0).contains(&y) {
            let (left, right) = *GPS_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
            if (left..right).contains(&x) {
                end_capture(&mut b);
                open_gps_tab(&mut b);
                drop(b);
                show_board();
                return;
            }
        }
        let was_in = b.settings.is_some();
        if was_in {
            let tabs = click && (136.0..176.0).contains(&y);
            if !tabs {
                let right = l.bw - PAD;
                if settings_pointer(&mut b, x, y, click, right) {
                    drop(b);
                    show_board();
                }
                return;
            }
            // The filters and the search are the list's: back to it.
            b.settings = None;
            end_capture(&mut b);
        }
        if click && (136.0..176.0).contains(&y) {
            let (left, right) = *SEARCH_SPOT.lock().unwrap_or_else(PoisonError::into_inner);
            if (left..right).contains(&x) {
                // A mouse's: typing searches; no on-screen keyboard. It
                // shows a caret, to say so.
                b.device = Device::Keys;
                b.focus = true;
                b.all = false;
                drop(b);
                host().note_input(LastInput::KeyboardMouse);
                show_board();
                return;
            }
            b.focus = false;
            b.all = false;
            let tab = TAB_SPOTS
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find(|(left, right, _)| (*left..*right).contains(&x))
                .map(|&(_, _, filter)| filter);
            let to = tab.filter(|&f| f != b.filter);
            if let Some(filter) = to {
                b.narrow(filter);
            }
            // (From the settings, to the tab they were over, too.)
            if to.is_some() || was_in {
                drop(b);
                show_board();
            }
            return;
        }
        let (on_bar, changed) = bar_pointer(&mut b, x, y, click);
        if on_bar {
            drop(b);
            if changed {
                show_board();
            }
            return;
        }
        let (on_map, changed) = map_pointer(&mut b, x, y, click);
        if on_map {
            drop(b);
            if changed {
                show_board();
            }
            return;
        }
        if b.filter == Filter::Checklist || b.filter.columns() {
            // (A click there lets go of the search box.)
            let let_go = click && std::mem::take(&mut b.focus);
            if checklist_page::pointer(&mut b, x, y, click) {
                b.follow();
                drop(b);
                show_board();
            } else if let_go {
                drop(b);
                show_board();
            }
            return;
        }
        let right = if b.filter == Filter::Map {
            checklist_page::spans(l.bw).0.1
        } else {
            l.bw - PAD
        };
        let inside = x >= PAD && x <= right && y >= l.top && y < l.top + l.view;
        let Some(i) = inside
            .then(|| l.hit(&b.items, y - l.top + b.scroll))
            .flatten()
        else {
            return;
        };
        // (Off the gear too, if the d-pad was on it.)
        let moved = GEAR_FOCUS.swap(false, Ordering::Relaxed) || b.selected != i;
        b.selected = i;
        // (A card clicked lets go of the search box.)
        let let_go = click && std::mem::take(&mut b.focus);
        if click {
            b.all = false;
        }
        let chosen = click && b.choose();
        if !chosen && !moved && !let_go {
            return;
        }
    }
    show_board();
}

/// The longest search.
const SEARCH_CHARS: usize = 40;

/// Into the search box (out of the map), to type there.
fn into_search(b: &mut Board) {
    map::focus(false, false);
    GEAR_FOCUS.store(false, Ordering::Relaxed);
    b.focus = true;
    b.all = false;
    b.cursor = usize::MAX;
    host().note_input(LastInput::KeyboardMouse);
    b.device = Device::Keys;
}

/// A character typed while the page shows: in a chosen search box it goes
/// into the search (a backspace takes the last one out), which lists what
/// matches.
fn board_char(code: u32) {
    let Some(ch) = char::from_u32(code) else {
        return;
    };
    {
        let mut b = board();
        if b.open && b.arrange.is_some() {
            if arrange_char(&mut b, ch) {
                drop(b);
                show_board();
            }
            return;
        }
        if b.open && b.entry.is_some() {
            if entry::char(&mut b, ch) {
                drop(b);
                host().note_input(LastInput::KeyboardMouse);
                board().device = Device::Keys;
                show_board();
            }
            return;
        }
        if !b.open || b.settings.is_some() {
            return;
        }
        // (The key that chose the search box, still held, types nothing.)
        if binds::finds() {
            return;
        }
        // The map is brought nearer and further.
        if map_focused() {
            let by = match ch {
                '+' | '=' => Some(1.0 / 1.5),
                '-' | '_' => Some(1.5),
                _ => None,
            };
            if let Some(by) = by {
                map::zoom(by, (0.0, 0.0), false);
            }
            return;
        }
        // Only a chosen search box (clicked, Ctrl+F, or the pad's
        // keyboard) is typed into: else the letters are the page's keys
        // (G guides, ...), and type nothing.
        if !b.focus && b.keyboard.is_none() {
            return;
        }
        // (Escape, Enter and Tab come as characters too: none of them is
        // typing, and going back must not find the search box in the way.)
        if ch.is_control() && !matches!(ch, '\u{1}' | '\u{8}' | '\u{7f}') {
            return;
        }
        // Ctrl+A: all of it selected.
        if ch == '\u{1}' {
            if b.search.is_empty() || b.all {
                return;
            }
            b.all = true;
            b.focus = true;
            drop(b);
            show_board();
            return;
        }
        // Typed on a keyboard: at the end.
        b.cursor = usize::MAX;
        b.focus = true;
        // A backspace, a delete (or Ctrl+Backspace) on all of it clears
        // it; a character replaces it.
        let replaced = std::mem::take(&mut b.all);
        if replaced {
            b.search.clear();
            if matches!(ch, '\u{8}' | '\u{7f}') {
                let filter = b.filter;
                b.narrow(filter);
                drop(b);
                show_board();
                return;
            }
        }
        if ch == '\u{7f}' && !replaced {
            return;
        }
        let ch = if ch == '\u{8}' { None } else { Some(ch) };
        // (A space starts nothing: it chooses, as Enter does.)
        if !type_into(&mut b, ch) {
            if !replaced {
                return;
            }
            // Replaced by nothing typeable: what was there is gone.
            let filter = b.filter;
            b.narrow(filter);
            drop(b);
            show_board();
            return;
        }
    }
    host().note_input(LastInput::KeyboardMouse);
    board().device = Device::Keys;
    show_board();
}

/// Whether the page's search box is chosen, to type into (a space, G and
/// C type then, rather than being the page's keys).
pub fn board_searching() -> bool {
    let b = board();
    b.open && !map_focused() && (b.focus || b.entry.is_some())
}

/// The wheel turned by `delta` (120 a notch) while the page shows.
fn board_wheel(delta: i16) {
    {
        let mut b = board();
        if !b.open || b.welcome.is_some() || b.arrange.is_some() {
            return;
        }
        if let Some(mut s) = b.settings {
            let by = -f32::from(delta) / 120.0 * ROW_STEP;
            let view = b.layout().view;
            let turned = if let Some(p) = &mut s.binds {
                p.wheel(by, view);
                true
            } else if let Some(p) = &mut s.saves {
                p.wheel(by, view);
                true
            } else if let Some(p) = &mut s.gps {
                p.wheel(by, view);
                true
            } else {
                false
            };
            if turned {
                b.settings = Some(s);
                drop(b);
                show_board();
                return;
            }
            let far = s.furthest(b.layout().view);
            s.scroll = (f32::from(s.scroll) + by).clamp(0.0, far).ceil() as u16;
            b.settings = Some(s);
            drop(b);
            show_board();
            return;
        }
        let over = *OVER_MAP.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(at) = over.filter(|_| b.map_rect().is_some()) {
            map::touched();
            map::zoom(0.8f32.powf(f32::from(delta) / 120.0), at, false);
            return;
        }
        let by = f32::from(delta) / 120.0 * 90.0;
        if b.filter == Filter::Checklist || b.filter.columns() {
            checklist_page::wheel(&mut b, by);
        } else {
            b.scroll -= by;
            b.settle(false);
        }
    }
    show_board();
}

/// Which part of a larger area a window shows: from its left and top, and
/// how large that area is.
pub type PagePart = ((u32, u32), (u32, u32));

/// The game window's messages while the page shows: the cursor shows as an
/// arrow, and the mouse is the page's (the title gets none of it).
// The window is the caller's own (its window procedure passes it on).
#[cfg(windows)]
#[allow(clippy::not_unsafe_ptr_arg_deref)]
pub fn window_message(
    hwnd: *mut std::ffi::c_void,
    message: u32,
    wparam: usize,
    lparam: isize,
    part: Option<PagePart>,
) -> Option<isize> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging as wm;
    if !board_open() {
        return None;
    }
    match message {
        wm::WM_SETCURSOR if (lparam & 0xFFFF) as u32 == wm::HTCLIENT => {
            let cursor = if arranging() {
                if ARRANGE_HOVER.load(Ordering::Relaxed) {
                    wm::IDC_SIZEALL
                } else {
                    wm::IDC_ARROW
                }
            } else if !board_sizing_cursor() {
                wm::IDC_ARROW
            } else if grip_left() {
                wm::IDC_SIZENESW
            } else {
                wm::IDC_SIZENWSE
            };
            // SAFETY: plain Win32 calls on the window's thread; a system cursor.
            unsafe { wm::SetCursor(wm::LoadCursorW(std::ptr::null_mut(), cursor)) };
            Some(1)
        }
        wm::WM_MOUSEMOVE | wm::WM_LBUTTONDOWN => {
            let mut r = RECT {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            };
            // SAFETY: the window this message is for.
            unsafe { wm::GetClientRect(hwnd, &mut r) };
            let (x, y) = (lparam as u16 as i16, (lparam >> 16) as u16 as i16);
            let ((left, top), (w, h)) = part.unwrap_or((
                (0, 0),
                (
                    (r.right - r.left).max(1) as u32,
                    (r.bottom - r.top).max(1) as u32,
                ),
            ));
            let nx = (f32::from(x) + left as f32) / w as f32;
            let ny = (f32::from(y) + top as f32) / h as f32;
            page_mouse(if message == wm::WM_LBUTTONDOWN {
                Mouse::Press(nx, ny)
            } else {
                // (MK_LBUTTON.)
                Mouse::Move(nx, ny, wparam & 1 != 0)
            });
            Some(0)
        }
        wm::WM_CHAR => {
            board_char(wparam as u32);
            Some(0)
        }
        wm::WM_MOUSEWHEEL => {
            page_mouse(Mouse::Wheel((wparam >> 16) as u16 as i16));
            Some(0)
        }
        wm::WM_RBUTTONDOWN => {
            page_mouse(Mouse::Right);
            Some(0)
        }
        wm::WM_LBUTTONUP => {
            page_mouse(Mouse::Release);
            Some(0)
        }
        wm::WM_LBUTTONDBLCLK
        | wm::WM_RBUTTONUP
        | wm::WM_MBUTTONDOWN
        | wm::WM_MBUTTONUP
        | wm::WM_XBUTTONDOWN
        | wm::WM_XBUTTONUP => Some(0),
        _ => None,
    }
}

/// What the mouse did over the page; where it is in parts of the game's
/// width and height.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Mouse {
    /// It moved, its left button held or not.
    Move(f32, f32, bool),
    Press(f32, f32),
    Release,
    Right,
    /// Its wheel turned: 120 a notch, up is more.
    Wheel(i16),
}

/// The mouse was used while the page shows.
pub fn page_mouse(what: Mouse) {
    match what {
        Mouse::Move(x, y, held) => {
            if !held {
                // (Let go where the page did not see it.)
                map_let_go();
                arrange_let_go();
            }
            board_pointer(x, y, false);
        }
        Mouse::Press(x, y) => {
            note_mouse();
            board_pointer(x, y, true);
        }
        Mouse::Release => {
            map_let_go();
            arrange_let_go();
        }
        Mouse::Right => {
            // (Out of the editor of the places, back to what opened it.)
            let mut b = board();
            if b.arrange.is_some() {
                leave_arrange(&mut b);
                drop(b);
                show_board();
            } else if hand_back(&mut b) {
                drop(b);
                show_board();
            } else {
                b.close();
            }
        }
        Mouse::Wheel(by) => {
            note_mouse();
            board_wheel(by);
        }
    }
}

/// A character was typed while the page shows.
pub fn page_char(code: u32) {
    board_char(code);
}

/// The mouse was used on the page: its prompts become the keyboard's.
fn note_mouse() {
    host().note_input(LastInput::KeyboardMouse);
    let changed = {
        let mut b = board();
        let changed = b.device != Device::Keys;
        b.device = Device::Keys;
        changed
    };
    if changed {
        show_board();
    }
}

/// When the pad's own button (Xbox, PS) was last seen held, in
/// milliseconds since [`clock`]'s start; 0: never.
static PAD_BUTTON_AT: AtomicU64 = AtomicU64::new(0);

fn clock() -> u64 {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START
        .get_or_init(std::time::Instant::now)
        .elapsed()
        .as_millis() as u64
        + 1
}

/// A pad reader saw the pad's own button held (any pad, any reader).
pub fn pad_button_held() {
    PAD_BUTTON_AT.store(clock(), Ordering::Relaxed);
}

/// Whether the pad's own button is held now (seen within the last few
/// reads), when it is to show the page.
pub fn pad_button_down() -> bool {
    let at = PAD_BUTTON_AT.load(Ordering::Relaxed);
    if CAPTURING.load(Ordering::Relaxed) || QUIET_PAD.load(Ordering::Relaxed) {
        return false;
    }
    match config().pad_open {
        PadOpen::Off => false,
        PadOpen::Guide => at != 0 && clock().saturating_sub(at) < 60,
        PadOpen::Combo(_) => COMBO_DOWN.load(Ordering::Relaxed),
    }
}

// ------------------------------------------------------------ the places

/// What shows over the game, that the player can put anywhere on the screen
/// (`Config::notice_at` and the others; the editor, `Arrange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Element {
    Notice,
    Nearby,
    Summary,
    Guide,
    /// What is chosen to show on the game's own map.
    Filter,
    /// How far the kinds on the maps are, on the game's own.
    Panel,
    List,
}

impl Element {
    /// In the order LB and RB go through them.
    pub const ALL: [Element; 7] = [
        Element::Notice,
        Element::Nearby,
        Element::Summary,
        Element::Guide,
        Element::Filter,
        Element::Panel,
        Element::List,
    ];

    /// Its name in the settings' file.
    fn key(self) -> &'static str {
        match self {
            Element::Notice => "notice_place",
            Element::Nearby => "nearby_place",
            Element::Summary => "summary_place",
            Element::Guide => "guide_place",
            Element::Filter => "filter_place",
            Element::Panel => "panel_place",
            Element::List => "list_place",
        }
    }

    /// Its name on the screen.
    fn label(self, lang: Lang) -> &'static str {
        checklist::word(
            lang,
            match self {
                Element::Notice => "@el_notice",
                Element::Nearby => "@el_nearby",
                Element::Summary => "@el_summary",
                Element::Guide => "@el_guide",
                Element::Filter => "@el_filter",
                Element::Panel => "@el_panel",
                Element::List => "@el_list",
            },
        )
    }

    /// Where the player put it (None: where the settings put it).
    fn spot(self, c: &Config) -> Option<(u16, u16)> {
        match self {
            Element::Notice => c.notice_at,
            Element::Nearby => c.nearby_at,
            Element::Summary => c.summary_at,
            Element::Guide => c.guide_at,
            Element::Filter => c.filter_at,
            Element::Panel => c.panel_at,
            Element::List => c.list_at,
        }
    }

    fn set(self, c: &mut Config, at: Option<(u16, u16)>) {
        *match self {
            Element::Notice => &mut c.notice_at,
            Element::Nearby => &mut c.nearby_at,
            Element::Summary => &mut c.summary_at,
            Element::Guide => &mut c.guide_at,
            Element::Filter => &mut c.filter_at,
            Element::Panel => &mut c.panel_at,
            Element::List => &mut c.list_at,
        } = at;
    }

    /// Whether the settings have it show at all.
    fn shown(self, c: &Config) -> bool {
        match self {
            // (Without the notices none of a line shows either.)
            Element::Notice => c.popup,
            Element::Nearby => c.nearby,
            Element::Summary => c.summary,
            Element::Filter => c.maps != map::MapOn::Page,
            Element::Panel => c.progress_panel && c.maps != map::MapOn::Page,
            Element::Guide | Element::List => true,
        }
    }
}

/// A place as the settings' file has it: `auto` (None), or "x, y" in
/// thousandths of the game's width and height.
fn place_setting(value: &str) -> Option<Option<(u16, u16)>> {
    if value.eq_ignore_ascii_case("auto") {
        return Some(None);
    }
    let (x, y) = value.split_once(',')?;
    let n = |v: &str| v.trim().parse::<u16>().ok().filter(|v| *v <= 1000);
    Some(Some((n(x)?, n(y)?)))
}

/// A place as the settings' file is written.
fn place_text(at: Option<(u16, u16)>) -> String {
    at.map_or_else(|| "auto".to_owned(), |(x, y)| format!("{x}, {y}"))
}

/// Where a thing `i` long goes along a side `n` long at `at` thousandths of
/// it, kept wholly in.
fn along(at: u16, i: u32, n: u32) -> u32 {
    let p = (u64::from(at.min(1000)) * u64::from(n) + 500) / 1000;
    (p as u32).min(n.saturating_sub(i))
}

/// Where a thing `size` big goes (its top left) at the player's spot `at`
/// in a game `area` big: wholly on the screen.
pub fn spot_place(at: (u16, u16), (iw, ih): (u32, u32), (w, h): (u32, u32)) -> (u32, u32) {
    (along(at.0, iw, w), along(at.1, ih, h))
}

/// The spot of a thing `size` big at `(x, y)` of a game `area` big; one at
/// the right or the bottom edge keeps to it whatever its size.
fn spot_at((x, y): (f32, f32), (iw, ih): (u32, u32), (w, h): (u32, u32)) -> (u16, u16) {
    let of = |v: f32, i: u32, n: u32| {
        let v = v.round().max(0.0) as u32;
        if n == 0 {
            0
        } else if v + i >= n {
            1000
        } else {
            ((u64::from(v) * 1000 + u64::from(n) / 2) / u64::from(n)).min(1000) as u16
        }
    };
    (of(x, iw, w), of(y, ih, h))
}

/// What the game itself has over it, at 1080 rows and its usual texts, which
/// nothing of ours is to cover: how far down its compass goes at the top in
/// the middle, with how far away the marked place is under it (its map's bar
/// goes no further); how far the money at the top right and the bars at the
/// top left; how far up what it says at the bottom; and how far its minimap,
/// the larger one.
const COMPASS: f32 = 84.0;
const COMPASS_TEXT: f32 = 24.0;
const CORNERS: f32 = 140.0;
const SAID: f32 = 190.0;
const MINIMAP: f32 = 274.0;

/// Where the arrow's top goes by itself in a game `h` high: just under the
/// game's compass, so that it does not cover the way marked on it.
pub fn guide_top_inset(h: u32) -> u32 {
    let sizes = sizes::sizes();
    let down = COMPASS + COMPASS_TEXT * sizes.text;
    (down * h as f32 * sizes.interface / 1080.0).ceil() as u32
}

/// Where a notice `size` big goes in a game `area` big at the corner or side
/// `anchor` (as `Host::default_position`): clear of what the game has there.
/// `on_map`: over the game's open map, whose sides are full: in the middle.
fn notice_at((iw, ih): (u32, u32), (w, h): (u32, u32), anchor: u8, on_map: bool) -> (u32, u32) {
    let sizes = sizes::sizes();
    let of = |v: f32| (v * h as f32 * sizes.interface / 1080.0).ceil() as u32;
    // (Its words there grow by nearly as much as its texts.)
    let grown = 1.0 + (sizes.text - 1.0) * 0.85;
    let inset = (28 * h).div_ceil(1080);
    let low = h.saturating_sub(ih);
    let (middle, right) = (w.saturating_sub(iw) / 2, w.saturating_sub(iw + inset));
    let above = |v: f32| low.saturating_sub(of(v));
    let top = of(CORNERS * grown).min(low);
    let under = guide_top_inset(h).min(low);
    match anchor {
        1 => (middle, under),
        0 | 4 if on_map => (middle, under),
        2 => (middle, above(SAID * grown)),
        3 | 5 if on_map => (middle, above(SAID * grown)),
        3 => (right, above(SAID * grown)),
        4 => (inset, top),
        5 => (inset, above(MINIMAP)),
        _ => (right, top),
    }
}

/// The same as things are now (for the host): with nothing of the game's
/// there, one at the top is higher.
pub fn notice_place(size: (u32, u32), area: (u32, u32), anchor: u8) -> (u32, u32) {
    let on_map = map_page::over_map_is_shown();
    let (x, y) = notice_at(size, area, anchor, on_map);
    if anchor != 1 || on_map {
        return (x, y);
    }
    let compass = HAS_COMPASS.load(Ordering::Relaxed);
    let free = free_from(compass, host().destination().is_some());
    let k = area.1 as f32 * sizes::sizes().interface / 1080.0;
    (x, free.map_or(y, |free| y.min((free * k).ceil() as u32)))
}

/// From where down the game's top is free in the middle, at 1080 rows, with
/// its compass so (`HAS_COMPASS`) and a destination or none, whose distance is
/// written under it. None: as `guide_top_inset` has it.
fn free_from(compass: u8, goal: bool) -> Option<f32> {
    match compass {
        0 => Some(40.0),
        2 if !goal => Some(40.0),
        1 if !goal => Some(80.0),
        _ => None,
    }
}

/// So high the tallest notice is, at 1080 rows.
const NOTICE_HIGH: f32 = 130.0;

/// Where what is ours at the left of the game's map begins: beside the
/// game's strip there, as wide as that is (opened to its lists or not).
fn beside_the_strip(area: (u32, u32), strip: Option<f32>) -> u32 {
    (strip.map_or(122.0, |wide| wide + 14.0) * sizes::unit(area)).ceil() as u32
}

/// Where the filter goes over the game's map: beside the strip once open,
/// shut under it; above the street's name, which the game has in the corner.
pub(crate) fn filter_spot(
    (iw, ih): (u32, u32),
    area: (u32, u32),
    open: bool,
    strip: Option<f32>,
) -> (u32, u32) {
    let k = sizes::unit(area);
    let left = if open || strip.is_some() {
        beside_the_strip(area, strip)
    } else {
        (24.0 * k).ceil() as u32
    };
    let up = (filter_up() * k).ceil() as u32;
    (
        left.min(area.0.saturating_sub(iw)),
        area.1.saturating_sub(ih + up),
    )
}

/// How far up the filter ends, over the street's name.
pub(crate) fn filter_up() -> f32 {
    80.0 * sizes::sizes().text + 8.0
}

/// Where `e` shows by the settings, without the player's own spot: `size`
/// big in a game `area` big (as the host has always put them).
fn auto_place(e: Element, c: &Config, (iw, ih): (u32, u32), (w, h): (u32, u32)) -> (u32, u32) {
    let side = (36 * h).div_ceil(1080);
    match e {
        Element::Notice => notice_at((iw, ih), (w, h), c.position, false),
        Element::Summary => (w.saturating_sub(iw) / 2, h.saturating_sub(ih) / 2),
        // (Under a notice at the top right, however large those are.)
        Element::Nearby => {
            let under = notice_at((0, 0), (w, h), 0, false).1;
            let line = LINE_HIGH * LINE_PART * f32::from(c.line_size) / 100.0;
            let notice = ((NOTICE_HIGH.max(line) + 14.0) * over_scale(h)).ceil() as u32;
            (
                w.saturating_sub(iw + side),
                (h * 30 / 100).max(under + notice).min(h.saturating_sub(ih)),
            )
        }
        Element::Guide => (
            w.saturating_sub(iw) / 2,
            guide_top_inset(h).min(h.saturating_sub(ih)),
        ),
        Element::Filter => filter_spot((iw, ih), (w, h), true, None),
        // (Beside the game's strip at the left, under what it says at the top.)
        Element::Panel => {
            let at = |v: f32| (v * sizes::unit((w, h))).ceil() as u32;
            (
                beside_the_strip((w, h), None).min(w.saturating_sub(iw)),
                at(120.0).min(h.saturating_sub(ih)),
            )
        }
        Element::List => (
            side_offset(w as f32, iw as f32, c.list_side).round() as u32,
            h.saturating_sub(ih) / 2,
        ),
    }
}

/// Where `e` goes (its top left), `size` big in a game `area` big: at the
/// player's spot, else where the settings put it.
fn place_of(e: Element, c: &Config, size: (u32, u32), area: (u32, u32)) -> (u32, u32) {
    match e.spot(c) {
        Some(at) => spot_place(at, size, area),
        None => auto_place(e, c, size, area),
    }
}

/// The player's own spot for `e`, if there is one (for the host).
pub fn custom_spot(e: Element) -> Option<(u16, u16)> {
    e.spot(config())
}

/// Where `e` goes (its top left), `size` big in a game `area` big.
pub fn element_place(e: Element, size: (u32, u32), area: (u32, u32)) -> (u32, u32) {
    place_of(e, config(), size, area)
}

/// Where the page's top left is in an output `(wk, hk)` (pixels or the
/// page's units) for a page `(bw, bh)`: where the player put it, else at its
/// side, half way down. The welcome window is in the middle.
fn page_origin((wk, hk): (f32, f32), (bw, bh): (f32, f32)) -> (f32, f32) {
    if aside_full() {
        return ((wk - bw).max(0.0) / 2.0, (hk - bh).max(0.0) / 2.0);
    }
    let c = config();
    // (Sized with the mouse it stays where its corner was taken.)
    if let Some((fx, fy)) = gripped().filter(|_| !welcome::shows()) {
        let at = |f: f32, i: f32, n: f32| (f * n).min(n - i).max(0.0);
        return (at(fx, bw, wk), at(fy, bh, hk));
    }
    match c.list_at.filter(|_| !welcome::shows()) {
        Some((x, y)) => {
            let at = |p: u16, i: f32, n: f32| (f32::from(p) / 1000.0 * n).min(n - i).max(0.0);
            (at(x, bw, wk), at(y, bh, hk))
        }
        None => {
            let side = if welcome::shows() { 0 } else { c.list_side };
            (side_offset(wk, bw, side), (hk - bh).max(0.0) / 2.0)
        }
    }
}

/// The page's sizing corner is at its left (it stands at the right).
fn grip_left() -> bool {
    let c = config();
    c.list_side == 2 && c.list_at.is_none() && !welcome::shows()
}

// ------------------------------------------------------------ the editor of the places

/// Where the editor of the places was opened from, to go back there.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrangeFrom {
    /// The gear's page.
    Settings,
    /// The welcome window, at its spot.
    Welcome(Welcome),
}

/// The editor of the places (the gear's "Arrange on screen"): the whole
/// game dimmed, each element where it shows, framed, to be dragged with the
/// mouse or moved with the pad.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Arrange {
    /// The one chosen (LB and RB, a click on it).
    chosen: Element,
    /// Moved and not kept yet: where the chosen one's top left is now, in
    /// pixels of the output.
    moved: Option<(f32, f32)>,
    /// Dragged with the mouse: where it was taken, from its top left.
    grab: Option<(f32, f32)>,
    /// The mouse went far enough with it to move it: a click alone leaves
    /// it where it is (and with no place of its own).
    dragged: bool,
    /// The lines it keeps to while dragged (across, down), in pixels.
    snap: (Option<f32>, Option<f32>),
    /// One was chosen (Tab, the shoulders, a click or a move): it shows
    /// framed, the others faded. Before, all show alike.
    picked: bool,
    from: ArrangeFrom,
}

/// The help bar's buttons, for the mouse.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArrangeButton {
    ResetAll,
    Done,
}

/// What the editor last painted, in pixels: the output's size, where each
/// element is, the help bar and its buttons.
struct ArrangeSpots {
    area: (u32, u32),
    at: Vec<(Element, [f32; 4])>,
    bar: Option<[f32; 4]>,
    buttons: Vec<(ArrangeButton, [f32; 4])>,
}

static ARRANGE_SPOTS: Mutex<ArrangeSpots> = Mutex::new(ArrangeSpots {
    area: (0, 0),
    at: Vec::new(),
    bar: None,
    buttons: Vec::new(),
});
/// The editor shows (the host dims the game around and holds the notices).
static ARRANGING: AtomicBool = AtomicBool::new(false);
/// The mouse is over something the editor moves (the cursor shows so).
static ARRANGE_HOVER: AtomicBool = AtomicBool::new(false);
/// What is painted where nothing is: the host shows the game there, dimmed.
const SEE_THROUGH: paint::Rgb = [1, 2, 3];

/// Whether the editor of the places shows (for the host: the game dimmed
/// around what it paints, no notices over it, the left stick its own).
pub fn arranging() -> bool {
    ARRANGING.load(Ordering::Acquire)
}

fn inside([x0, y0, x1, y1]: [f32; 4], (x, y): (f32, f32)) -> bool {
    (x0..x1).contains(&x) && (y0..y1).contains(&y)
}

/// The editor, over what the page shows (the gear, or the welcome window).
fn open_arrange(b: &mut Board) {
    let from = match b.welcome {
        Some(w) => ArrangeFrom::Welcome(w),
        None => ArrangeFrom::Settings,
    };
    b.arrange = Some(Arrange {
        chosen: Element::Notice,
        moved: None,
        grab: None,
        dragged: false,
        snap: (None, None),
        picked: false,
        from,
    });
    b.keyboard = None;
    forget_arranged();
    ARRANGING.store(true, Ordering::Release);
}

/// The editor is left: what was moved is kept, and what it was opened from
/// shows again.
fn leave_arrange(b: &mut Board) {
    if let Some(mut a) = b.arrange.take() {
        keep_moved(&mut a);
        if let ArrangeFrom::Welcome(w) = a.from {
            b.welcome = Some(w);
        }
    }
    ARRANGING.store(false, Ordering::Release);
    ARRANGE_HOVER.store(false, Ordering::Relaxed);
    forget_arranged();
}

/// `e`'s spot kept and written (None: where the settings put it).
fn set_place(e: Element, at: Option<(u16, u16)>) {
    if e.spot(config()) != at {
        change_config(|c| e.set(c, at), e.key(), &place_text(at));
    }
}

/// The chosen one's move kept, as the spot it is at now.
fn keep_moved(a: &mut Arrange) {
    let Some(at) = a.moved.take() else {
        return;
    };
    let spot = {
        let spots = ARRANGE_SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
        let rect = spots.at.iter().find(|(e, _)| *e == a.chosen).map(|r| r.1);
        rect.map(|[x0, y0, x1, y1]| {
            let size = ((x1 - x0) as u32, (y1 - y0) as u32);
            spot_at(at, size, spots.area)
        })
    };
    if let Some(spot) = spot {
        set_place(a.chosen, Some(spot));
    }
}

/// The chosen one moved by `(dx, dy)` pixels from where it is, kept on the
/// screen.
fn nudge(a: &mut Arrange, (dx, dy): (f32, f32)) {
    let spots = ARRANGE_SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let Some(&(_, [x0, y0, x1, y1])) = spots.at.iter().find(|(e, _)| *e == a.chosen) else {
        return;
    };
    let (w, h) = (spots.area.0 as f32, spots.area.1 as f32);
    let (x, y) = a.moved.unwrap_or((x0, y0));
    a.moved = Some((
        (x + dx).clamp(0.0, (w - (x1 - x0)).max(0.0)),
        (y + dy).clamp(0.0, (h - (y1 - y0)).max(0.0)),
    ));
}

/// `at` along a side `n` long for a thing `i` long, kept to an edge, the
/// middle or `home` (where the settings put it) when within `near`; and the
/// line it keeps to.
fn snap_along(at: f32, i: f32, n: f32, home: f32, near: f32) -> (f32, Option<f32>) {
    let at = at.clamp(0.0, (n - i).max(0.0));
    let marks = [
        (0.0, 0.0),
        (n - i, n),
        ((n - i) / 2.0, n / 2.0),
        (home, home),
    ];
    marks
        .into_iter()
        .filter(|(p, _)| (p - at).abs() <= near)
        .min_by(|a, b| (a.0 - at).abs().total_cmp(&(b.0 - at).abs()))
        .map_or((at, None), |(p, line)| (p, Some(line)))
}

/// Every element back where the settings put it.
fn reset_all(a: &mut Arrange) {
    a.moved = None;
    a.grab = None;
    let c = config();
    let own: Vec<(&str, &str)> = Element::ALL
        .into_iter()
        .filter(|e| e.spot(c).is_some())
        .map(|e| (e.key(), "auto"))
        .collect();
    if !own.is_empty() {
        change_settings(
            |c| {
                for e in Element::ALL {
                    e.set(c, None);
                }
            },
            &own,
        );
    }
}

/// The page's actions while the editor shows: the shoulders choose, the
/// d-pad and the arrows move (held, the faster), Y (the triangle) puts the
/// chosen one back, X (the square) all of them, and A, B, Start, Enter
/// or Escape leave.
fn arrange_input(b: &mut Board, acts: u32, pressed: u32, rows: usize) {
    let Some(mut a) = b.arrange else {
        return;
    };
    if pressed & (NAV_BACK | NAV_CONFIRM | NAV_MENU) != 0 {
        press(
            b,
            if pressed & NAV_BACK != 0 {
                Press::Back
            } else {
                Press::Confirm
            },
        );
        return leave_arrange(b);
    }
    for (bits, forward) in [(NAV_FILTER, true), (NAV_FILTER_BACK, false)] {
        if pressed & bits != 0 {
            keep_moved(&mut a);
            // (None chosen yet: the first is.)
            if std::mem::replace(&mut a.picked, true) {
                let n = Element::ALL.len();
                let at = Element::ALL
                    .iter()
                    .position(|&e| e == a.chosen)
                    .unwrap_or(0);
                a.chosen = Element::ALL[(at + if forward { 1 } else { n - 1 }) % n];
            }
            a.grab = None;
        }
    }
    if pressed & NAV_SEARCH != 0 {
        a.moved = None;
        a.picked = true;
        set_place(a.chosen, None);
    }
    if pressed & NAV_GEAR != 0 {
        reset_all(&mut a);
    }
    let h = ARRANGE_SPOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .area
        .1;
    let step = 10.0 * h as f32 / 1080.0 * rows as f32;
    let mut by = (0.0, 0.0);
    for (nav, (x, y)) in [
        (NAV_LEFT, (-1.0, 0.0)),
        (NAV_RIGHT, (1.0, 0.0)),
        (NAV_UP, (0.0, -1.0)),
        (NAV_DOWN, (0.0, 1.0)),
    ] {
        if acts & nav != 0 {
            by = (by.0 + x * step, by.1 + y * step);
        }
    }
    if by != (0.0, 0.0) {
        a.grab = None;
        a.picked = true;
        nudge(&mut a, by);
    }
    b.arrange = Some(a);
}

/// The pad's left stick while the editor shows (each tick, -1 to 1 each
/// way, up positive): the chosen one glides, the further the faster.
pub fn arrange_stick((x, y): (f32, f32)) {
    use std::time::Instant;
    static LAST: Mutex<Option<Instant>> = Mutex::new(None);
    const DEAD: f32 = 0.22;
    let far = x.hypot(y);
    let now = Instant::now();
    let since = {
        let mut last = LAST.lock().unwrap_or_else(PoisonError::into_inner);
        if far < DEAD || !arranging() {
            *last = None;
            return;
        }
        let since = last.map_or(Duration::from_millis(16), |at| now - at);
        *last = Some(now);
        since.min(Duration::from_millis(50)).as_secs_f32()
    };
    {
        let mut b = board();
        let Some(mut a) = b.arrange.filter(|a| a.grab.is_none()) else {
            return;
        };
        let h = ARRANGE_SPOTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .area
            .1;
        // Up to some 1100 rows of 1080 a second.
        let speed = ((far - DEAD) / (1.0 - DEAD)).powi(2) * 1100.0 * h as f32 / 1080.0;
        let go = speed * since / far;
        let was = (a.moved, a.picked);
        a.picked = true;
        nudge(&mut a, (x * go, -y * go));
        // (Held against an edge, it stays: nothing to paint again.)
        if (a.moved, a.picked) == was {
            return;
        }
        b.arrange = Some(a);
    }
    show_board();
}

/// How far the mouse goes with an element held before it moves it, in rows
/// of 1080.
const DRAG_FROM: f32 = 4.0;

/// The mouse over the output (0 to 1 each way) moved or pressed while the
/// editor shows; whether it is to be painted again.
fn arrange_pointer(b: &mut Board, nx: f32, ny: f32, click: bool) -> bool {
    let Some(mut a) = b.arrange else {
        return false;
    };
    let spots = ARRANGE_SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let (w, h) = (spots.area.0 as f32, spots.area.1 as f32);
    let at = (nx * w, ny * h);
    if let Some((gx, gy)) = a.grab {
        let Some(&(_, [x0, y0, x1, y1])) = spots.at.iter().find(|(e, _)| *e == a.chosen) else {
            return false;
        };
        let size = ((x1 - x0) as u32, (y1 - y0) as u32);
        let area = spots.area;
        drop(spots);
        if !a.dragged {
            // (Still where it was taken, a hand's tremble apart.)
            let (x, y) = a.moved.unwrap_or((x0, y0));
            let far = (at.0 - gx - x).hypot(at.1 - gy - y);
            if far < DRAG_FROM * h / 1080.0 {
                return false;
            }
            a.dragged = true;
        }
        let home = auto_place(a.chosen, config(), size, area);
        let near = 12.0 * h / 1080.0;
        let (x, sx) = snap_along(at.0 - gx, size.0 as f32, w, home.0 as f32, near);
        let (y, sy) = snap_along(at.1 - gy, size.1 as f32, h, home.1 as f32, near);
        a.moved = Some((x, y));
        a.snap = (sx, sy);
        b.arrange = Some(a);
        return true;
    }
    let over_button = spots
        .buttons
        .iter()
        .find(|(_, r)| inside(*r, at))
        .map(|b| b.0);
    let on_bar = spots.bar.is_some_and(|r| inside(r, at));
    // The one on top, as painted (the chosen one last).
    let under = (!on_bar)
        .then(|| spots.at.iter().rev().find(|(_, r)| inside(*r, at)).copied())
        .flatten();
    drop(spots);
    let hover = over_button.is_some() || under.is_some();
    let was = ARRANGE_HOVER.swap(hover, Ordering::Relaxed);
    if !click {
        return was != hover;
    }
    match over_button {
        Some(ArrangeButton::Done) => {
            leave_arrange(b);
            return true;
        }
        Some(ArrangeButton::ResetAll) => {
            reset_all(&mut a);
            b.arrange = Some(a);
            return true;
        }
        None => {}
    }
    let Some((e, [x0, y0, ..])) = under else {
        return false;
    };
    if e != a.chosen {
        keep_moved(&mut a);
        a.chosen = e;
    }
    a.picked = true;
    // (Taken, not moved yet: only a drag gives it a place of its own.)
    let (x, y) = a.moved.unwrap_or((x0, y0));
    a.grab = Some((at.0 - x, at.1 - y));
    a.dragged = false;
    b.arrange = Some(a);
    true
}

/// The mouse let go while the editor shows: what was dragged stays there.
fn arrange_let_go() {
    {
        let mut b = board();
        let Some(mut a) = b.arrange.filter(|a| a.grab.is_some()) else {
            return;
        };
        a.grab = None;
        a.snap = (None, None);
        keep_moved(&mut a);
        b.arrange = Some(a);
    }
    show_board();
}

/// A key typed while the editor shows: Delete and Backspace put the chosen
/// one back where the settings put it.
fn arrange_char(b: &mut Board, ch: char) -> bool {
    let Some(mut a) = b.arrange else {
        return false;
    };
    if !matches!(ch, '\u{8}' | '\u{7f}') {
        return false;
    }
    a.moved = None;
    a.grab = None;
    a.picked = true;
    set_place(a.chosen, None);
    b.arrange = Some(a);
    true
}

/// `e`'s picture as it shows over the game (made up), for an output `area`
/// big, and how round its corners are.
fn sample_of(e: Element, c: &Config, (w, h): (u32, u32)) -> Option<(paint::Canvas, f32)> {
    let k = over_scale(h);
    match e {
        Element::Notice => notice_canvas(&sample_data(c.clone()), k),
        Element::Summary | Element::Nearby => {
            Some((corner::sample_card(c, e == Element::Summary, k)?, 16.0 * k))
        }
        Element::Guide => guide::sample(c, h),
        Element::Filter => map_page::filter_sample(c, k),
        Element::Panel => map_page::panel_sample(c, k),
        Element::List => {
            let kl = page_scale(w, h, c.list_scale);
            let (bw, bh) = page_size((w as f32 / kl, h as f32 / kl));
            let (pw, ph) = ((bw * kl).round() as u32, (bh * kl).round() as u32);
            Some((welcome::list_sketch(c, (pw, ph), kl)?, 18.0 * kl))
        }
    }
}

/// A soft white glow outside `[x0, y0, x1, y1]` (corners round by `r`),
/// `spread` far and fading out, as of a white LED along its edge. Over what
/// is `SEE_THROUGH` (the game, dimmed by the host) it lies on a dark ground
/// and stops where it grows too faint to see, so that it ends in the dimmed
/// game rather than in a dark frame.
fn glow_around(cv: &mut paint::Canvas, [x0, y0, x1, y1]: [f32; 4], r: f32, spread: f32) {
    const PEAK: f32 = 0.55;
    const FAINT: f32 = 0.06;
    let ground = [0x0a, 0x0a, 0x0c];
    let white = [0xff, 0xff, 0xff];
    let (w, h) = (cv.w, cv.h);
    let see_through = u32::from_be_bytes([0, SEE_THROUGH[0], SEE_THROUGH[1], SEE_THROUGH[2]]);
    let words = cv.words();
    let span = |from: f32, to: f32, n: u32| {
        ((from - spread).floor().max(0.0) as u32).min(n)
            ..((to + spread).ceil().max(0.0) as u32).min(n)
    };
    for y in span(y0, y1, h) {
        for x in span(x0, x1, w) {
            let d = paint::rounded_distance(x0, y0, x1, y1, r, x as f32 + 0.5, y as f32 + 0.5);
            if d <= 0.0 || d >= spread {
                continue;
            }
            let a = PEAK * (1.0 - d / spread).powi(2);
            let word = &mut words[(y * w + x) as usize];
            let [top, rr, gg, bb] = word.to_be_bytes();
            let under = if *word & 0x00ff_ffff == see_through {
                if a < FAINT {
                    continue;
                }
                ground
            } else {
                [rr, gg, bb]
            };
            let [nr, ng, nb] = paint::mix(under, white, a);
            *word = u32::from_be_bytes([top, nr, ng, nb]);
        }
    }
}

/// A frame `t` thick around `[x0, y0, x1, y1]`, its corners round by `r`.
fn ring_around(
    cv: &mut paint::Canvas,
    [x0, y0, x1, y1]: [f32; 4],
    r: f32,
    t: f32,
    rgb: paint::Rgb,
) {
    cv.shape((x0 - t, y0 - t, x1 + t, y1 + t), rgb, |x, y| {
        paint::rounded_distance(x0, y0, x1, y1, r, x, y).abs() - t / 2.0
    });
}

/// `e`'s sample (`sample_of`) as the editor lays it: its pixels, its size,
/// how round. Painted once for the settings and the output's size, kept
/// while the editor shows.
fn arrange_sample(e: Element, c: &Config, area: (u32, u32)) -> Option<ArrangeSample> {
    let key = (e, c.clone(), area);
    let mut kept = ARRANGE_SAMPLES
        .lock()
        .unwrap_or_else(PoisonError::into_inner);
    if let Some(s) = kept.get(&key) {
        return Some(s.clone());
    }
    let (mut pic, mut r) = sample_of(e, c, area)?;
    r = gui::edged_as(&mut pic, r, over_scale(area.1));
    let sample: ArrangeSample = (pic.words().to_vec().into(), (pic.w, pic.h), r);
    kept.put(key, sample.clone());
    Some(sample)
}

type ArrangeSample = (Arc<[u32]>, (u32, u32), f32);
static ARRANGE_SAMPLES: Mutex<paint::Kept<(Element, Config, (u32, u32)), ArrangeSample>> =
    Mutex::new(paint::Kept::new(Element::ALL.len()));
/// The editor's picture with all but the chosen one on it (as it is
/// before the chosen one is), for the settings, the output's size and the
/// chosen one; where those are, and what each painted (to fade). Only the
/// chosen one moves.
type ArrangeBack = (Arc<[u32]>, Vec<(Element, [f32; 4])>, Vec<Shape>);

/// A rectangle `[x0, y0, x1, y1]` and how round its corners are: what the
/// editor painted, in its own shape (a pill's corners by half its height).
type Shape = ([f32; 4], f32);
static ARRANGE_BACK: Mutex<paint::Kept<(Config, (u32, u32), Element), ArrangeBack>> =
    Mutex::new(paint::Kept::new(1));

/// What the editor keeps while it shows, let go.
fn forget_arranged() {
    ARRANGE_SAMPLES
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
    ARRANGE_BACK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clear();
}

/// The editor of the places, over the whole output: what is not painted is
/// left `SEE_THROUGH` (the host dims the game there).
fn paint_arrange(d: &BoardData, a: &Arrange, w: u32, h: u32) -> Option<Image> {
    let c = &d.config;
    let k = scale(h).min(w as f32 / 1920.0 * 1.25);
    let mut cv = paint::Canvas::new(w, h)?;
    use_list_look(c);
    let accent = accent_of(c);
    // The list at the back, the chosen one in front: all but the chosen one
    // as they were painted for it last, if they were.
    let back_key = (c.clone(), (w, h), a.chosen);
    let kept = ARRANGE_BACK
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .get(&back_key)
        .cloned();
    let (mut placed, faded) = match kept {
        Some((words, placed, faded)) => {
            cv.words().copy_from_slice(&words);
            (placed, faded)
        }
        None => {
            cv.fill(SEE_THROUGH);
            let (mut placed, mut faded) = (Vec::new(), Vec::new());
            for e in [
                Element::List,
                Element::Filter,
                Element::Panel,
                Element::Summary,
                Element::Nearby,
                Element::Guide,
                Element::Notice,
            ] {
                if e != a.chosen
                    && let Some((rect, painted)) = arrange_one(&mut cv, e, c, a, (w, h), k)
                {
                    placed.push((e, rect));
                    faded.extend(painted);
                }
            }
            let back = (cv.words().to_vec().into(), placed.clone(), faded.clone());
            (ARRANGE_BACK.lock().unwrap_or_else(PoisonError::into_inner)).put(back_key, back);
            (placed, faded)
        }
    };
    // What shows wholly over the faded ones.
    let mut whole = Vec::new();
    if let Some((rect, painted)) = arrange_one(&mut cv, a.chosen, c, a, (w, h), k) {
        placed.push((a.chosen, rect));
        whole.extend(painted);
    }
    // The lines the dragged one keeps to.
    let line = 2.0 * k;
    if let (Some(x), true) = (a.snap.0, a.grab.is_some()) {
        let x = x.clamp(line / 2.0, w as f32 - line / 2.0);
        cv.rect(x - line / 2.0, 0.0, x + line / 2.0, h as f32, accent);
        whole.push(([x - line, 0.0, x + line, h as f32], 0.0));
    }
    if let (Some(y), true) = (a.snap.1, a.grab.is_some()) {
        let y = y.clamp(line / 2.0, h as f32 - line / 2.0);
        cv.rect(0.0, y - line / 2.0, w as f32, y + line / 2.0, accent);
        whole.push(([0.0, y - line, w as f32, y + line], 0.0));
    }
    // The bar stays put while one is dragged, unless that one comes under it.
    let dragged = placed.iter().find(|(e, _)| *e == a.chosen).map(|p| p.1);
    let kept_bar = ARRANGE_SPOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .bar
        .filter(|bar| {
            a.grab.is_some()
                && dragged.is_none_or(|[x0, y0, x1, y1]| {
                    x1 <= bar[0] || x0 >= bar[2] || y1 <= bar[1] || y0 >= bar[3]
                })
        });
    let (bar, buttons) = arrange_bar(&mut cv, d, &placed, kept_bar, k)?;
    // (Its glow over a faded one is as faded.)
    whole.push((bar, ARRANGE_BAR_ROUND * k));
    *ARRANGE_SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = ArrangeSpots {
        area: (w, h),
        at: placed,
        bar: Some(bar),
        buttons,
    };
    let pixels = cv.finish();
    let mask = pixels.iter().map(|p| *p != SEE_THROUGH).collect();
    // Once one is chosen, the others show faded where they are, each in its
    // own shape (where the chosen one is over one, the faded one does not
    // show whole around it).
    let alpha = a.picked.then(|| {
        let mut alpha = vec![255u8; (w * h) as usize];
        for &shape in &faded {
            fill_shape(&mut alpha, (w, h), shape, ARRANGE_FADED);
        }
        for &shape in &whole {
            fill_shape(&mut alpha, (w, h), shape, 255);
        }
        alpha
    });
    Some(Image {
        width: w,
        height: h,
        pixels,
        mask: Some(mask),
        alpha,
    })
}

/// How opaque the elements not chosen show in the editor, of 255 (some
/// 45%: seen where they are, the chosen one standing out).
const ARRANGE_FADED: u8 = 115;

/// How round the editor's help bar is, at scale 1.
const ARRANGE_BAR_ROUND: f32 = 16.0;

/// `alpha` (`w` x `h`) set to `to` inside `shape`: each pixel whose middle
/// is in it, or within half a pixel of its edge.
fn fill_shape(alpha: &mut [u8], (w, h): (u32, u32), ([x0, y0, x1, y1], r): Shape, to: u8) {
    let clamp = |v: f32, n: u32| (v.max(0.0) as usize).min(n as usize);
    let r = r.clamp(0.0, ((x1 - x0).min(y1 - y0) / 2.0).max(0.0));
    let (left, right) = (clamp(x0.floor(), w), clamp(x1.ceil(), w));
    for y in clamp(y0.floor(), h)..clamp(y1.ceil(), h) {
        let row = y * w as usize;
        let fy = y as f32 + 0.5;
        for x in left..right {
            let d = paint::rounded_distance(x0, y0, x1, y1, r, x as f32 + 0.5, fy);
            if d <= 0.5 {
                alpha[row + x] = to;
            }
        }
    }
}

/// `e` painted by the editor on `cv` (`w` x `h`): its sample where it is,
/// framed, its name over it; where it is, and what was painted (the frame
/// and the name).
fn arrange_one(
    cv: &mut paint::Canvas,
    e: Element,
    c: &Config,
    a: &Arrange,
    (w, h): (u32, u32),
    k: f32,
) -> Option<([f32; 4], [Shape; 2])> {
    let (pixels, size, r) = arrange_sample(e, c, (w, h))?;
    use_list_look(c);
    let (accent, lang) = (accent_of(c), c.lang);
    let (x, y) = match a.moved.filter(|_| e == a.chosen) {
        Some((x, y)) => (
            x.clamp(0.0, w.saturating_sub(size.0) as f32),
            y.clamp(0.0, h.saturating_sub(size.1) as f32),
        ),
        None => {
            let (x, y) = place_of(e, c, size, (w, h));
            (x as f32, y as f32)
        }
    };
    let rect = [x, y, x + size.0 as f32, y + size.1 as f32];
    cv.lay(x, y, size, &pixels, r);
    // A thin frame, the chosen one's brighter and thicker, in its own shape
    // (as round as it is, a little further out).
    let chosen = e == a.chosen && a.picked;
    let (t, rgb) = if chosen {
        (3.0 * k, accent)
    } else {
        (1.5 * k, paint::mix(accent, [0x10, 0x10, 0x12], 0.45))
    };
    let (ring, ring_r) = grown_shape((rect, r), 4.0 * k);
    ring_around(cv, ring, ring_r, t, rgb);
    // Its name over it (under it, where there is no room above; in it,
    // where there is none at all).
    let mut name = e.label(lang).to_owned();
    if !e.shown(c) {
        name = format!("{name} · {}", words(lang).off);
    }
    if e.spot(c).is_some() {
        name = format!("{name} · {}", checklist::word(lang, "@custom_place"));
    }
    let f = paint::font(15.0 * k, 700);
    let room = (size.0 as f32).max(160.0 * k);
    let name = cv.fitted(&name, f, room);
    let (lw, lh) = (cv.width(&name, f) + 20.0 * k, 26.0 * k);
    let ly = if y - lh - 10.0 * k >= 0.0 {
        y - lh - 10.0 * k
    } else if rect[3] + 10.0 * k + lh <= h as f32 {
        rect[3] + 10.0 * k
    } else {
        y + 10.0 * k
    };
    let lx = x.min(w as f32 - lw).max(0.0);
    let (back, front) = if chosen {
        (accent, gui::on(accent))
    } else {
        ([0x1a, 0x1a, 0x1e], GLYPH_LIGHT)
    };
    cv.rounded(lx, ly, lx + lw, ly + lh, lh / 2.0, back);
    cv.text(lx + 10.0 * k, small_top(ly + lh / 2.0, f), &name, f, front);
    let framed = grown_shape((rect, r), 4.0 * k + t + 1.0);
    Some((rect, [framed, ([lx, ly, lx + lw, ly + lh], lh / 2.0)]))
}

/// `shape` grown by `by` each way, its corners as round as they were and
/// `by` more (an outline along it).
fn grown_shape((rect, r): Shape, by: f32) -> Shape {
    let [x0, y0, x1, y1] = rect;
    let r = r.clamp(0.0, (x1 - x0).min(y1 - y0) / 2.0);
    (grown_by(rect, by), r + by)
}

fn grown_by([x0, y0, x1, y1]: [f32; 4], by: f32) -> [f32; 4] {
    [x0 - by, y0 - by, x1 + by, y1 + by]
}

/// The editor's help bar, at the bottom in the middle (higher up, or at the
/// top, where an element is there; `kept` while one is dragged): its title,
/// what to do, the prompts and the buttons. Where it is, and its buttons.
#[allow(clippy::type_complexity)]
fn arrange_bar(
    cv: &mut paint::Canvas,
    d: &BoardData,
    placed: &[(Element, [f32; 4])],
    kept: Option<[f32; 4]>,
    k: f32,
) -> Option<([f32; 4], Vec<(ArrangeButton, [f32; 4])>)> {
    let c = &d.config;
    use_list_look(c);
    let (lang, words) = (c.lang, words(c.lang));
    let accent = accent_of(c);
    let (w, h) = (cv.w as f32, cv.h as f32);
    let (bw, bh) = ((980.0 * k).min(w - 24.0 * k), 132.0 * k);
    let x0 = (w - bw) / 2.0;
    let free = |y: f32| {
        let bar = [x0, y, x0 + bw, y + bh];
        !placed.iter().any(|&(e, [a, b, r, e2])| {
            e != Element::List && a < bar[2] && r > bar[0] && b < bar[3] && e2 > bar[1]
        })
    };
    let low = h - 24.0 * k - bh;
    let tops = [
        low,
        low - 86.0 * k,
        low - 166.0 * k,
        24.0 * k,
        110.0 * k,
        190.0 * k,
        (h - bh) / 2.0,
    ];
    let y0 = match kept {
        Some(bar) => bar[1],
        None => tops.into_iter().find(|&y| free(y)).unwrap_or(tops[0]),
    };
    let bar = [x0, y0, x0 + bw, y0 + bh];
    // A white LED along its edge, to stand out: a soft glow outside and a
    // thin bright line.
    let round = ARRANGE_BAR_ROUND * k;
    glow_around(cv, bar, round, 9.0 * k);
    let back = if gui::worn() {
        pal().page
    } else {
        [0x14, 0x14, 0x18]
    };
    cv.rounded(x0, y0, x0 + bw, y0 + bh, round, back);
    // (On a light one the line is the accent's: white would not show.)
    let line = if gui::thickened(pal().white) {
        accent
    } else {
        [0xff; 3]
    };
    ring_around(cv, grown_by(bar, -k), round - k, 2.0 * k, line);
    let pad = 22.0 * k;
    // The buttons at the right: all back, and done.
    let Prompts {
        confirm,
        menu,
        filter,
        search,
        choose,
        ..
    } = glyphs_own(d.device, c);
    let keys = d.device == Device::Keys;
    let button_f = paint::font(16.0 * k, 600);
    let mut buttons = Vec::new();
    let mut right = x0 + bw - pad;
    let cy = y0 + 36.0 * k;
    for (what, label, glyph_of, lit) in [
        (ArrangeButton::Done, words.done, confirm.first(), true),
        (
            ArrangeButton::ResetAll,
            checklist::word(lang, "@arrange_reset"),
            menu.first(),
            false,
        ),
    ] {
        let g = glyph_of.filter(|_| !keys);
        let gw = match g {
            Some(g) => {
                let mut scratch = paint::Canvas::new(1, 1)?;
                glyph(&mut scratch, g, -1000.0, -1000.0, 0.8 * k) + 8.0 * k
            }
            None => 0.0,
        };
        let tw = cv.width(label, button_f);
        let at = [
            right - tw - gw - 32.0 * k,
            cy - 17.0 * k,
            right,
            cy + 17.0 * k,
        ];
        let (back, front) = if lit {
            (accent, gui::on(accent))
        } else if gui::worn() {
            (pal().tile, pal().white)
        } else {
            ([0x2a, 0x2a, 0x30], GLYPH_LIGHT)
        };
        cv.rounded(at[0], at[1], at[2], at[3], 17.0 * k, back);
        if let Some(g) = g {
            glyph(cv, g, at[0] + 12.0 * k, cy, 0.8 * k);
        }
        cv.text(
            at[0] + 16.0 * k + gw,
            small_top(cy, button_f),
            label,
            button_f,
            front,
        );
        buttons.push((what, at));
        right = at[0] - 10.0 * k;
    }
    // The title and what to do.
    let title_f = paint::font(22.0 * k, 700);
    let room = right - x0 - pad - 12.0 * k;
    let title = cv.fitted(checklist::word(lang, "@arrange"), title_f, room);
    cv.text(
        x0 + pad,
        small_top(cy, title_f),
        &title,
        title_f,
        pal().white,
    );
    let help_f = paint::font(16.0 * k, 400);
    // With the mouse and keys their own; on a pad the pad's only, its
    // shoulder buttons named as that pad has them.
    let help = if keys {
        checklist::word(lang, "@arrange_help").to_owned()
    } else {
        let shoulders = if d.device == Device::PlayStation {
            "L1 / R1"
        } else {
            "LB / RB"
        };
        checklist::word(lang, "@arrange_pad").replace("{}", shoulders)
    };
    let help = cv.fitted(&help, help_f, bw - 2.0 * pad);
    if cfg!(test) {
        assert!(!help.ends_with('…'), "{lang:?}: {help}");
    }
    cv.text(x0 + pad, y0 + 60.0 * k, &help, help_f, pal().muted);
    // The prompts.
    let moves = checklist::word(lang, "@move");
    // (Putting all back has its button, with the pad's own in it.)
    let one = words.default;
    let prompts: Vec<(Vec<Glyph>, &str)> = if keys {
        vec![
            (vec![Glyph::Mouse], moves),
            (filter.clone(), words.choose),
            (
                ["←", "↑", "↓", "→"].map(|a| Glyph::Key(a.into())).to_vec(),
                moves,
            ),
            (vec![Glyph::Key("Del".into())], one),
            (vec![Glyph::Key("Esc".into())], words.done),
        ]
    } else {
        vec![
            (filter.clone(), words.choose),
            (
                vec![
                    choose[0].clone(),
                    Glyph::Shoulder(if d.device == Device::PlayStation {
                        "L3"
                    } else {
                        "LS"
                    }),
                ],
                moves,
            ),
            (search.clone(), one),
        ]
    };
    let py = y0 + bh - 24.0 * k;
    let mut x = x0 + pad;
    for (gs, label) in prompts {
        x = pressed_prompt(cv, &gs, label, x, py, k, pal().muted, &[]) + 26.0 * k;
    }
    Some((bar, buttons))
}

// ------------------------------------------------------------ the gear

/// The gear's rows, in order.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Row {
    // The groups' headings: bold words over their rows, never chosen.
    HeadControls,
    HeadLook,
    HeadSound,
    HeadGeneral,
    HeadData,
    HeadPlay,
    HeadWindow,
    HeadCheats,
    HeadMap,
    HeadList,
    /// The page where the buttons are changed (`binds_page`).
    Binds,
    /// What "Better GPS" has (on its own tab, `gps_page`, and in the
    /// tutorial).
    OfGps(gps::Part),
    /// What opens the page: a key, the pad's buttons (on that page, and in
    /// the tutorial).
    Key,
    Pad,
    Position,
    Theme,
    /// What is on the page's ground.
    Pattern,
    Seconds,
    SoundStyle,
    /// The sound of something found.
    FoundSound,
    Sound,
    Language,
    /// A template for a translation is written.
    LangFile,
    Checklist,
    Veil,
    Mark,
    /// The page on another screen.
    Second,
    /// Which map the places are on.
    Maps,
    /// One filter for both maps.
    SameFilter,
    /// The places on the game's minimap too.
    Minimap,
    /// And at its compass, while there is one.
    Compass,
    /// How the icons are drawn, how many are on the minimap; how large and
    /// how opaque they are on every map.
    IconTheme,
    MinimapMost,
    IconSize,
    IconOpacity,
    /// How large the circles are in which hidden things are looked for.
    SearchCircle,
    /// How many things a tour goes through.
    TourLength,
    /// The mod's own map by day or by night.
    MapColors,
    /// How far the kinds on the maps are, in a corner.
    Panel,
    /// Where the player went, on the mod's own map; and none of it any more.
    Trail,
    ClearTrail,
    /// The shops stopped at are marked.
    Visits,
    /// The player's own photos of the places (`photos`).
    OwnPhotos,
    /// The mod's achievements show, or not at all.
    Achievements,
    /// The achievements ticked by hand.
    Edit,
    /// To the places on the map at once.
    Teleport,
    /// The page of the profiles and the copies of them (`saves_page`).
    Saves,
    /// What the user has written to a file, to take it elsewhere, and read
    /// from one.
    Export,
    Import,
    /// The ticks that are not of the save loaded go: those the game tells of,
    /// and all.
    Fit,
    FitAll,
    Tutorial,
    LinePopup,
    LineSize,
    Summary,
    SimpleView,
    /// Whether the album keeps back the names of what is missing.
    AlbumHides,
    Nearby,
    NearbyRange,
    WindowSize,
    WindowSide,
    /// The editor of the places (`Arrange`).
    Arrange,
    // The custom style's editor.
    Layout,
    Accent,
    Background,
    Effect,
    ListLook,
}

const EDIT_ROWS: [Row; 5] = [
    Row::Layout,
    Row::Accent,
    Row::Background,
    Row::Effect,
    Row::ListLook,
];

/// The rows the gear shows: its own, or the custom style's editor's.
fn rows_of(s: &Settings) -> &'static [Row] {
    match s.editor {
        true => &EDIT_ROWS,
        false => match (config().achievements, s.photos) {
            (true, true) => &ROWS,
            (false, true) => &WITHOUT,
            (true, false) => &NO_PHOTOS,
            (false, false) => &WITHOUT_PHOTOS,
        },
    }
}

/// Where the Theme row is among the gear's.
fn theme_row() -> usize {
    ROWS.iter().position(|&r| r == Row::Theme).unwrap_or(0)
}

const ROWS: [Row; 59] = [
    Row::HeadControls,
    Row::Binds,
    Row::HeadGeneral,
    Row::Language,
    Row::Achievements,
    Row::LangFile,
    Row::HeadWindow,
    Row::WindowSize,
    Row::WindowSide,
    Row::Second,
    Row::Arrange,
    Row::HeadLook,
    Row::IconTheme,
    Row::Pattern,
    Row::IconSize,
    Row::IconOpacity,
    Row::MapColors,
    Row::HeadMap,
    Row::Maps,
    Row::SameFilter,
    Row::Mark,
    Row::Minimap,
    Row::MinimapMost,
    Row::Compass,
    Row::Panel,
    Row::SearchCircle,
    Row::TourLength,
    Row::Trail,
    Row::ClearTrail,
    Row::Visits,
    Row::OwnPhotos,
    Row::HeadPlay,
    Row::Theme,
    Row::Position,
    Row::Seconds,
    Row::LinePopup,
    Row::LineSize,
    Row::Summary,
    Row::Nearby,
    Row::NearbyRange,
    Row::HeadSound,
    Row::SoundStyle,
    Row::FoundSound,
    Row::Sound,
    Row::HeadList,
    Row::Checklist,
    Row::SimpleView,
    Row::Veil,
    Row::AlbumHides,
    Row::HeadCheats,
    Row::Edit,
    Row::Teleport,
    Row::HeadData,
    Row::Saves,
    Row::Export,
    Row::Import,
    Row::Fit,
    Row::FitAll,
    Row::Tutorial,
];

/// The gear's rows with the achievements off: there are none to tick.
const WITHOUT: [Row; ROWS.len() - 1] = but(false, true);
/// The same two where no picture can be taken of the game.
const NO_PHOTOS: [Row; ROWS.len() - 1] = but(true, false);
const WITHOUT_PHOTOS: [Row; ROWS.len() - 2] = but(false, false);

const fn but<const N: usize>(edit: bool, photos: bool) -> [Row; N] {
    let mut rows = [Row::HeadControls; N];
    let (mut from, mut to) = (0, 0);
    while from < ROWS.len() {
        let stays = match ROWS[from] {
            Row::Edit => edit,
            Row::OwnPhotos => photos,
            _ => true,
        };
        if stays {
            rows[to] = ROWS[from];
            to += 1;
        }
        from += 1;
    }
    rows
}

impl Row {
    /// A group's heading, not a setting.
    fn is_head(self) -> bool {
        matches!(
            self,
            Row::HeadControls
                | Row::HeadLook
                | Row::HeadSound
                | Row::HeadGeneral
                | Row::HeadData
                | Row::HeadPlay
                | Row::HeadWindow
                | Row::HeadCheats
                | Row::HeadMap
                | Row::HeadList
        )
    }
}

/// `row` moved off a heading, on the way it went (`down`), or back the
/// other way at the end.
fn off_heads(rows: &[Row], row: usize, down: bool) -> usize {
    let row = row.min(rows.len() - 1);
    let on = |i: usize| !rows[i].is_head();
    let ahead = if down {
        (row..rows.len()).find(|&i| on(i))
    } else {
        (0..=row).rev().find(|&i| on(i))
    };
    ahead
        .or_else(|| {
            if down {
                (0..=row).rev().find(|&i| on(i))
            } else {
                (row..rows.len()).find(|&i| on(i))
            }
        })
        .unwrap_or(row)
}

/// How high a row is, how far the next one starts below it, and where the
/// first one is.
const ROW_TALL: f32 = 50.0;
const ROW_STEP: f32 = 54.0;
/// A group's heading takes less.
const HEAD_STEP: f32 = 40.0;

fn step_of(row: Row) -> f32 {
    if row.is_head() { HEAD_STEP } else { ROW_STEP }
}

/// How far down `rows`' row `i` starts, from the first.
fn row_top(rows: &[Row], i: usize) -> f32 {
    rows.iter().take(i).map(|&r| step_of(r)).sum()
}
const ROWS_TOP: f32 = 48.0;

/// The notices' times, as stepped through.
const SECONDS: [u32; 8] = [3, 4, 5, 6, 8, 10, 12, 15];

/// What the gear waits for, to set it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Capture {
    /// A key, for the page's.
    Key,
    /// Buttons held together: `armed` once all are let go (what started
    /// it among them); `held` since `since`; waiting since `started`.
    Pad {
        armed: bool,
        held: u32,
        since: std::time::Instant,
        started: std::time::Instant,
    },
    /// A button of the pad, or a key, for an action (of `binds::ACTS`):
    /// `armed` once the pad's are let go; waiting since `started`.
    Act {
        act: usize,
        pad: bool,
        armed: bool,
        started: std::time::Instant,
    },
}

/// The gear's page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Settings {
    row: usize,
    capture: Option<Capture>,
    /// The last key pressed for the page's was taken (a letter, the
    /// page's own).
    refused: bool,
    /// Restoring waits for a second press, until then.
    confirm: Option<std::time::Instant>,
    /// The row whose action was just done.
    done: Option<Row>,
    /// The one whose action could not be done.
    failed: Option<Row>,
    /// Which of the files to import is chosen.
    pick: u8,
    /// The custom style's editor shows (its rows, `EDIT_ROWS`).
    editor: bool,
    /// Pictures of the game could be taken as they were opened: the rows
    /// stay as they are until they are again.
    photos: bool,
    /// The page of the buttons shows.
    binds: Option<binds_page::Page>,
    /// The page of the profiles and their copies shows.
    saves: Option<saves_page::Page>,
    /// The page of "Better GPS" shows, a tab of its own past the map's.
    gps: Option<gps_page::Page>,
    /// How far the rows are scrolled, where there is no room for them all.
    scroll: u16,
}

impl Default for Settings {
    /// On its first setting (past the first heading).
    fn default() -> Self {
        Settings {
            row: off_heads(&ROWS, 0, true),
            capture: None,
            refused: false,
            confirm: None,
            done: None,
            failed: None,
            pick: 0,
            editor: false,
            photos: photos::can(),
            binds: None,
            saves: None,
            gps: None,
            scroll: 0,
        }
    }
}

impl Settings {
    /// The tab of "Better GPS".
    fn gps_tab() -> Self {
        Settings {
            gps: Some(gps_page::Page::default()),
            ..Settings::default()
        }
    }

    /// The furthest they scroll, `view` of them seen.
    fn furthest(&self, view: f32) -> f32 {
        let rows = rows_of(self);
        let all = ROWS_TOP + row_top(rows, rows.len());
        (all - view).max(0.0)
    }

    /// The chosen row is in sight.
    fn follow(&mut self, view: f32) {
        let rows = rows_of(self);
        let low = ROWS_TOP + row_top(rows, self.row) + ROW_STEP - view;
        // (Its group's heading with it, when it is the group's first.)
        let first = self.row.checked_sub(1).filter(|&i| rows[i].is_head());
        let top = row_top(rows, first.unwrap_or(self.row));
        let scroll = f32::from(self.scroll).clamp(low.min(top), top);
        self.scroll = scroll.clamp(0.0, self.furthest(view)).ceil() as u16;
    }
}

/// The gear waits for a key or the pad: the keys are the gear's
/// (`key_captured`), and nothing shows or hides the page.
static CAPTURING: AtomicBool = AtomicBool::new(false);
/// The pad's buttons that show the page are held (`PadOpen::Combo`).
static COMBO_DOWN: AtomicBool = AtomicBool::new(false);
/// What was just set on the pad is still held: nothing on the pad shows
/// or hides the page until all is let go.
static QUIET_PAD: AtomicBool = AtomicBool::new(false);
/// When the pad's wait was last painted (`clock`).
static PAD_PAINTED: AtomicU64 = AtomicU64::new(0);
/// How long buttons are held to be taken.
const HOLD: Duration = Duration::from_millis(1000);
/// How long the gear waits for the pad with nothing held.
const WAIT: Duration = Duration::from_secs(10);

/// Whether the keys are the gear's now (the host gives them to
/// `key_captured`, and not to the title).
pub fn capturing_key() -> bool {
    CAPTURING.load(Ordering::Relaxed)
}

/// Whether a key may show the page: not the page's own keys, not a letter
/// or digit (they type into the search), not a modifier; and one the
/// settings' file can name.
fn key_free(vk: u8, mods: u8) -> bool {
    if mods != 0 {
        // Held with Ctrl, Shift or Alt any key will do, but a modifier, the
        // Windows keys, and what Windows keeps (Alt+Tab, Alt+F4, Ctrl+Esc).
        let windows = (mods & MOD_ALT != 0 && matches!(vk, 0x09 | 0x73 | 0x1B | 0x20))
            || (mods & MOD_CTRL != 0 && vk == 0x1B);
        return !is_modifier(vk)
            && !windows
            && !matches!(vk, 0x5B..=0x5D)
            && host().key(&host().key_name(vk)) == Some(vk);
    }
    let taken = matches!(
        vk,
        0x08 | 0x09 | 0x0D | 0x10..=0x12 | 0x14 | 0x1B | 0x20..=0x22 | 0x25..=0x28 | 0x2E
            | 0x30..=0x39 | 0x41..=0x5A | 0x5B..=0x5D | 0xA0..=0xA5
    );
    !taken && host().key(&host().key_name(vk)) == Some(vk)
}

/// Shift, Ctrl, Alt, Windows, Caps Lock: passed over while a key is
/// waited for.
fn is_modifier(vk: u8) -> bool {
    matches!(vk, 0x10..=0x12 | 0x14 | 0x5B | 0x5C | 0xA0..=0xA5)
}

/// The gear's wait is over: what is held stays quiet until let go.
fn end_capture(b: &mut Board) {
    if let Some(s) = b.settings.as_mut() {
        s.capture = None;
    }
    CAPTURING.store(false, Ordering::Relaxed);
    b.held = u32::MAX;
}

/// A key went down while the gear waits (`capturing_key`): Escape stops
/// waiting; for the page's key, a free one is set.
pub fn key_captured(vk: u8, mods: u8) {
    {
        let mut b = board();
        let Some(mut s) = b.settings else {
            return;
        };
        let Some(capture) = s.capture else {
            return;
        };
        if vk == 0x1B && mods == 0 {
            s.refused = false;
            b.settings = Some(s);
            end_capture(&mut b);
        } else if capture == Capture::Key {
            if is_modifier(vk) {
                return;
            }
            if !key_free(vk, mods) {
                s.refused = true;
                b.settings = Some(s);
            } else {
                s.refused = false;
                b.settings = Some(s);
                end_capture(&mut b);
                set_page_key(vk, mods);
            }
        } else if let Capture::Act {
            act, pad: false, ..
        } = capture
        {
            if is_modifier(vk) {
                return;
            }
            let button = binds::Button::Key(vk, mods);
            s.refused = !binds_page::can(act, button);
            b.settings = Some(s);
            if !s.refused {
                end_capture(&mut b);
                binds_page::put(&mut b, act, button);
            }
        } else {
            return;
        }
    }
    show_board();
}

/// The pad's buttons now (`PAD_*`, XInput's with the triggers), from the
/// host at each read of the pad: for buttons held together that show the
/// page, and for the gear waiting for them.
pub fn pad_buttons(buttons: u32) {
    if buttons == 0 {
        QUIET_PAD.store(false, Ordering::Relaxed);
    }
    let combo = match config().pad_open {
        PadOpen::Combo(bits) => bits,
        _ => 0,
    };
    COMBO_DOWN.store(combo != 0 && buttons & combo == combo, Ordering::Relaxed);
    if !CAPTURING.load(Ordering::Relaxed) {
        return;
    }
    let now = std::time::Instant::now();
    {
        let mut b = board();
        let Some(mut s) = b.settings else {
            return;
        };
        if let Some(Capture::Act {
            act,
            pad: true,
            armed,
            started,
        }) = s.capture
        {
            if act_captured(&mut b, s, (act, armed, started), buttons) {
                drop(b);
                show_board();
            }
            return;
        }
        let Some(Capture::Pad {
            mut armed,
            mut held,
            mut since,
            started,
        }) = s.capture
        else {
            return;
        };
        let mut set = None;
        let mut paint = false;
        if !armed {
            armed = buttons == 0;
        } else if buttons & PAD_GUIDE != 0 {
            set = Some(PadOpen::Guide);
        } else if buttons != held {
            // One button pressed and let go: no, thanks.
            if buttons == 0 && held.count_ones() == 1 {
                s.capture = None;
            }
            held = buttons;
            since = now;
            paint = true;
        } else if held.count_ones() >= 2 && now >= since + HOLD {
            set = Some(PadOpen::Combo(held));
        } else if held.count_ones() >= 2 {
            // The hold's bar fills.
            let at = clock();
            paint = at.saturating_sub(PAD_PAINTED.load(Ordering::Relaxed)) >= 100;
        } else if held == 0 && now >= started + WAIT {
            s.capture = None;
        }
        if s.capture.is_some() && set.is_none() {
            s.capture = Some(Capture::Pad {
                armed,
                held,
                since,
                started,
            });
            b.settings = Some(s);
            if !paint {
                return;
            }
        } else {
            b.settings = Some(s);
            end_capture(&mut b);
            if let Some(open) = set {
                QUIET_PAD.store(true, Ordering::Relaxed);
                let value = match open {
                    PadOpen::Combo(bits) => combo_text(bits),
                    PadOpen::Guide => "on".to_owned(),
                    PadOpen::Off => "off".to_owned(),
                };
                change_config(|c| c.pad_open = open, "pad_button", &value);
            }
        }
    }
    PAD_PAINTED.store(clock(), Ordering::Relaxed);
    show_board();
}

/// The pad's `buttons` while one is waited for, for the action `act`: the
/// first one pressed is its, where it can be; going back stops the wait.
/// Whether the page is to be shown again.
fn act_captured(
    b: &mut Board,
    mut s: Settings,
    (act, armed, started): (usize, bool, std::time::Instant),
    buttons: u32,
) -> bool {
    if !armed {
        if buttons == 0 {
            s.capture = Some(Capture::Act {
                act,
                pad: true,
                armed: true,
                started,
            });
            b.settings = Some(s);
        }
        return false;
    }
    let button = binds::Button::Pad(buttons);
    if buttons == 0 {
        if started.elapsed() < WAIT {
            return false;
        }
    } else if buttons & 0x2000 == 0 {
        if !binds_page::can(act, button) {
            // (Told once, and what is pressed next is looked at.)
            s.refused = true;
            s.capture = Some(Capture::Act {
                act,
                pad: true,
                armed: false,
                started: std::time::Instant::now(),
            });
            b.settings = Some(s);
            return true;
        }
        end_capture(b);
        QUIET_PAD.store(true, Ordering::Relaxed);
        binds_page::put(b, act, button);
        return true;
    }
    end_capture(b);
    QUIET_PAD.store(true, Ordering::Relaxed);
    true
}

/// The gear's page's input (moves, confirming, going back).
fn settings_input(b: &mut Board, acts: u32, pressed: u32) {
    let Some(mut s) = b.settings else {
        return;
    };
    match s.capture {
        // The pad's buttons are what is waited for (`pad_buttons`).
        Some(Capture::Pad { .. } | Capture::Act { pad: true, .. }) => return,
        Some(Capture::Key | Capture::Act { .. }) => {
            if pressed & NAV_BACK != 0 {
                s.refused = false;
                b.settings = Some(s);
                end_capture(b);
            }
            return;
        }
        None => {}
    }
    const LEAVES: u32 = NAV_MENU | NAV_GEAR | NAV_FILTER | NAV_FILTER_BACK;
    // Back from the editor: to the gear's Theme row.
    if s.editor && pressed & NAV_BACK != 0 {
        s.editor = false;
        s.row = theme_row();
        s.follow(b.layout().view);
        b.settings = Some(s);
        return;
    }
    if let Some(p) = s.binds.filter(|_| pressed & LEAVES == 0) {
        if !binds_page::input(b, p, acts, pressed) {
            s.binds = None;
            b.settings = Some(s);
        }
        return;
    }
    if let Some(p) = s.saves.filter(|_| pressed & LEAVES == 0) {
        if !saves_page::input(b, p, acts, pressed) {
            s.saves = None;
            b.settings = Some(s);
        }
        return;
    }
    if let Some(p) = s.gps.filter(|_| pressed & LEAVES == 0) {
        if !gps_page::input(b, p, acts, pressed) {
            // (Its tab is left for the map's.)
            b.settings = None;
        }
        return;
    }
    if s.gps.is_some() && pressed & (NAV_MENU | NAV_GEAR | NAV_FILTER) != 0 {
        b.settings = Some(Settings::default());
        return;
    }
    if pressed & (NAV_BACK | NAV_MENU | NAV_GEAR) != 0 {
        b.settings = None;
        return;
    }
    if s.gps.is_none() && pressed & NAV_FILTER_BACK != 0 {
        open_gps_tab(b);
        return;
    }
    // The tabs around the gear: R1 the first, L1 (from "Better GPS") the
    // last.
    if pressed & (NAV_FILTER | NAV_FILTER_BACK) != 0 {
        b.settings = None;
        let to = if pressed & NAV_FILTER != 0 {
            Filter::tabs(config().achievements)[0]
        } else {
            Filter::Map
        };
        b.narrow(to);
        return;
    }
    if acts & (NAV_UP | NAV_DOWN) != 0 {
        s.confirm = None;
        s.done = None;
        s.failed = None;
    }
    let rows = rows_of(&s);
    if acts & NAV_UP != 0 {
        s.row = off_heads(rows, s.row.saturating_sub(1), false);
    }
    if acts & NAV_DOWN != 0 {
        s.row = off_heads(rows, (s.row + 1).min(rows.len() - 1), true);
    }
    s.row = off_heads(rows, s.row, true);
    s.follow(b.layout().view);
    let row = rows[s.row.min(rows.len() - 1)];
    b.settings = Some(s);
    if pressed & NAV_SEARCH != 0 {
        if row == Row::Theme && config().custom {
            open_editor(b);
        } else {
            settings_default(row);
        }
    } else if pressed & NAV_CONFIRM != 0 {
        settings_choose(b);
    } else if acts & (NAV_LEFT | NAV_RIGHT) != 0 && row == Row::Import {
        // (Chosen first, and only pressing it does something with it.)
        pick_import(b, acts & NAV_RIGHT != 0);
    } else if acts & (NAV_LEFT | NAV_RIGHT) != 0 {
        settings_step(row, acts & NAV_RIGHT != 0);
        row_changed(b, row);
    }
}

/// To the tab of "Better GPS": past the map's, which back from it is.
fn open_gps_tab(b: &mut Board) {
    b.settings = None;
    if b.filter != Filter::Map {
        b.narrow(Filter::Map);
    }
    map::focus(false, false);
    GEAR_FOCUS.store(false, Ordering::Relaxed);
    b.keyboard = None;
    b.settings = Some(Settings::gps_tab());
}

/// The list again after a row's setting it is made from.
fn row_changed(b: &mut Board, row: Row) {
    if row == Row::Checklist && b.filter == Filter::Checklist {
        checklist::read(config(), false);
    }
    if row == Row::Achievements && b.filter != b.filter.or_first(config().achievements) {
        // (The tab it was opened from is there no more.)
        b.search.clear();
        b.narrow(b.filter);
    }
    if matches!(
        row,
        Row::Language
            | Row::Checklist
            | Row::Veil
            | Row::AlbumHides
            | Row::SimpleView
            | Row::WindowSize
            | Row::Nearby
            | Row::NearbyRange
            | Row::SearchCircle
            | Row::TourLength
            | Row::Visits
            | Row::OwnPhotos
    ) {
        b.refresh();
        b.settle(true);
    }
}

/// The chosen row: waits for a key or the pad, or steps on.
fn settings_choose(b: &mut Board) {
    let Some(mut s) = b.settings else {
        return;
    };
    let now = std::time::Instant::now();
    s.refused = false;
    s.capture = match rows_of(&s)[s.row.min(rows_of(&s).len() - 1)] {
        Row::Binds => {
            s.binds = Some(binds_page::Page::new(b.device));
            None
        }
        Row::Tutorial => {
            welcome::open(b, true);
            return;
        }
        Row::Arrange => {
            open_arrange(b);
            return;
        }
        Row::Saves => {
            s.saves = Some(saves_page::Page::new());
            None
        }
        Row::Export => {
            let done = carry::write();
            s.done = done.then_some(Row::Export);
            s.failed = (!done).then_some(Row::Export);
            None
        }
        Row::LangFile => {
            let done = lang_file::write();
            s.done = done.then_some(Row::LangFile);
            s.failed = (!done).then_some(Row::LangFile);
            None
        }
        // Those that take something away wait for a second press.
        row @ (Row::Import | Row::Fit | Row::FitAll | Row::ClearTrail) => {
            let armed = s
                .confirm
                .is_some_and(|at| at.elapsed() < Duration::from_secs(5));
            let files = || carry::found().into_iter().nth(s.pick.into());
            if armed {
                s.confirm = None;
                let done = match row {
                    Row::Import => files().is_some_and(|f| carry::read(&f.path)),
                    Row::ClearTrail => went::clear(),
                    _ => {
                        copies::keep(copies::Kind::Before).is_some()
                            && checklist::fit(row == Row::FitAll) > 0
                    }
                };
                s.done = done.then_some(row);
                s.failed = (!done).then_some(row);
                b.refresh();
            } else {
                let can = match row {
                    Row::Import => files().is_some(),
                    Row::ClearTrail => went::long() > 0.0,
                    _ => checklist::fits_not(row == Row::FitAll).is_some_and(|n| n > 0),
                };
                (s.done, s.failed) = (None, None);
                s.confirm = can.then_some(now);
            }
            None
        }
        row => {
            settings_step(row, true);
            row_changed(b, row);
            None
        }
    };
    b.settings = Some(s);
}

/// Another of the files to import is chosen.
fn pick_import(b: &mut Board, forward: bool) {
    let n = carry::found().len();
    if let Some(s) = b.settings.as_mut().filter(|_| n > 0) {
        let at = usize::from(s.pick).min(n - 1);
        let next = (at + if forward { 1 } else { n - 1 }) % n;
        s.pick = u8::try_from(next).unwrap_or(0);
        (s.confirm, s.done, s.failed) = (None, None, None);
    }
}

/// Waits for a key or the pad.
fn wait_for(b: &mut Board, capture: Capture) {
    let Some(mut s) = b.settings else {
        return;
    };
    (s.refused, s.capture) = (false, Some(capture));
    if only_shows() {
        // (Clicked while the game is played: what is pressed next is ours.)
        take_over(b);
    }
    CAPTURING.store(true, Ordering::Relaxed);
    b.settings = Some(s);
}

/// The places of the notices, as stepped through: clockwise from the top.
/// The places in the order the gear steps through them, by
/// `Config::position`: the corners, then the middles.
const POSITIONS: [u8; 6] = [0, 3, 4, 5, 1, 2];
const POSITION_NAMES: [&str; 6] = [
    "top-right",
    "top",
    "bottom",
    "bottom-right",
    "top-left",
    "bottom-left",
];

/// `rgb` as the settings' file has it.
fn hex_text([r, g, b]: paint::Rgb) -> String {
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// The custom style's accent is `rgb`, and the look has its own accent
/// again, none of the settings' over it.
fn set_custom_accent(rgb: paint::Rgb) {
    let (custom, own) = (hex_text(rgb), hex_text(DEFAULT_ACCENT));
    let mut set = vec![("custom_accent", custom.as_str())];
    if config().accent != DEFAULT_ACCENT {
        set.push(("accent", own.as_str()));
    }
    change_settings(
        |c| (c.custom_accent, c.accent) = (rgb, DEFAULT_ACCENT),
        &set,
    );
}

/// The value a step from `now` gives among `all` (ascending): the one
/// after it or before it; from one that is not among them the next greater
/// or the next smaller. `round`: past an end it goes on from the other.
fn stepped<T: Copy + PartialOrd>(all: &[T], now: T, forward: bool, round: bool) -> T {
    let (first, last) = (all[0], all[all.len() - 1]);
    if forward {
        let next = all.iter().copied().find(|&v| v > now);
        next.unwrap_or(if round { first } else { last })
    } else {
        let next = all.iter().rev().copied().find(|&v| v < now);
        next.unwrap_or(if round { last } else { first })
    }
}

/// The style `name` chosen: one of the five, "custom" or a theme file's.
fn choose_theme(name: &str) {
    if name == "custom" {
        change_config(
            |c| {
                c.custom = true;
                c.custom_theme = None;
                c.theme = c.custom_layout;
            },
            "popup_theme",
            "custom",
        );
        return;
    }
    let chosen = match NoticeTheme::parse(name) {
        Some(t) => Some((t, None)),
        None => theme_file(name).map(|(base, _)| (base, Some(name.to_owned()))),
    };
    if let Some((theme, custom)) = chosen {
        change_config(
            |c| {
                c.theme = theme;
                c.custom = false;
                c.custom_theme = custom;
            },
            "popup_theme",
            name,
        );
    }
}
/// A row's setting, the next one (or the one before).
fn settings_step(row: Row, forward: bool) {
    let c = config();
    match row {
        Row::Key => {}
        Row::Pad => {
            let next = match c.pad_open {
                PadOpen::Off => PadOpen::Guide,
                _ => PadOpen::Off,
            };
            let value = if next == PadOpen::Off { "off" } else { "on" };
            change_config(|c| c.pad_open = next, "pad_button", value);
        }
        // From the player's own place, back to the one the settings have.
        Row::Position if c.notice_at.is_some() => {
            set_place(Element::Notice, None);
            sample_notice(false);
        }
        Row::WindowSide if c.list_at.is_some() => set_place(Element::List, None),
        Row::Position => {
            let at = POSITIONS.iter().position(|&p| p == c.position).unwrap_or(0);
            let n = POSITIONS.len();
            let next = POSITIONS[(at + if forward { 1 } else { n - 1 }) % n];
            change_config(
                |c| c.position = next,
                "popup_position",
                POSITION_NAMES[usize::from(next)],
            );
            sample_notice(false);
        }
        Row::Theme => {
            // The five, the custom one, then the theme files.
            let mut all: Vec<String> = NoticeTheme::ALL
                .iter()
                .map(|t| t.name().to_owned())
                .collect();
            all.push("custom".to_owned());
            all.extend(theme_files());
            let now = if c.custom {
                "custom".to_owned()
            } else {
                c.custom_theme
                    .clone()
                    .unwrap_or_else(|| c.theme.name().to_owned())
            };
            let at = all.iter().position(|n| *n == now).unwrap_or(0);
            let next = all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()].clone();
            choose_theme(&next);
        }
        Row::Saves | Row::Tutorial | Row::Arrange | Row::Binds => {}
        Row::OfGps(part) => gps::step(part, forward),
        Row::LangFile | Row::Export | Row::Import | Row::Fit | Row::FitAll | Row::ClearTrail => {}
        Row::Checklist => {
            let all = checklist::Source::ALL;
            let at = all.iter().position(|&s| s == c.checklist).unwrap_or(0);
            let next = all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()];
            change_config(|c| c.checklist = next, "checklist", next.name());
            // (Its counts are another source's: not things done.)
            checklist::tally_forget();
        }
        Row::Veil => {
            let next = !c.veil;
            let value = if next { "on" } else { "off" };
            change_config(|c| c.veil = next, "hide_missions", value);
        }
        Row::AlbumHides => {
            let next = !c.album_hides;
            change_config(|c| c.album_hides = next, "album_hide_names", on_off(next));
        }
        Row::Mark => {
            let next = !c.mark;
            change_config(|c| c.mark = next, "game_map", on_off(next));
        }
        Row::Second => {
            let next = next_screen(c.second, &host().screens(), forward);
            let value = match next {
                0 => "off".to_owned(),
                n => n.to_string(),
            };
            change_config(|c| c.second = next, "second_monitor", &value);
            // (It goes there, or back, at once.)
            put_aside();
        }
        Row::Maps => {
            let next = c.maps.step(forward);
            change_config(|c| c.maps = next, "places_on", next.name());
        }
        Row::Pattern => {
            let next = c.pattern.step(forward);
            change_config(|c| c.pattern = next, "pattern", next.name());
        }
        Row::Minimap => {
            let next = c.minimap_switched();
            let value = next.map_or("auto", on_off);
            change_config(|c| c.minimap = next, "minimap_places", value);
        }
        Row::Compass => {
            let next = c.compass_switched();
            let value = next.map_or("auto", on_off);
            change_config(|c| c.compass = next, "compass_places", value);
        }
        Row::MinimapMost => {
            let next = stepped(&MINIMAP_MOSTS, c.minimap_most, forward, true);
            let value = if next == ALL_ICONS {
                "all".to_owned()
            } else {
                next.to_string()
            };
            change_config(|c| c.minimap_most = next, "minimap_most", &value);
        }
        Row::IconTheme => {
            let next = c.icon_theme.step(forward);
            change_config(|c| c.icon_theme = next, "icon_theme", next.name());
            // (What was painted with the other ones is painted anew.)
            map_page::let_go();
        }
        Row::IconSize => {
            let next = stepped(&ICON_SIZES, c.icon_size, forward, true);
            change_config(|c| c.icon_size = next, "icon_size", &next.to_string());
        }
        Row::IconOpacity => {
            let next = stepped(&ICON_OPACITIES, c.icon_opacity, forward, true);
            change_config(|c| c.icon_opacity = next, "icon_opacity", &next.to_string());
        }
        Row::SearchCircle => {
            let next = stepped(&SEARCH_CIRCLES, c.search_circle, forward, true);
            let value = match next {
                0 => "off".to_owned(),
                n => n.to_string(),
            };
            change_config(|c| c.search_circle = next, "search_circle", &value);
            map::circles::changed();
        }
        Row::TourLength => {
            let next = stepped(&TOUR_LENGTHS, c.tour_length, forward, true);
            change_config(|c| c.tour_length = next, "tour_length", &next.to_string());
        }
        Row::MapColors => {
            let next = c.map_colors.step(forward);
            change_config(|c| c.map_colors = next, "map_colors", next.name());
        }
        Row::Panel => {
            let next = !c.progress_panel;
            change_config(|c| c.progress_panel = next, "progress_panel", on_off(next));
        }
        Row::Trail => {
            let next = !c.trail;
            change_config(|c| c.trail = next, "trail", on_off(next));
        }
        Row::Visits => {
            let next = !c.shop_visits;
            change_config(|c| c.shop_visits = next, "shop_visits", on_off(next));
            checklist::progress_changed();
        }
        Row::OwnPhotos => {
            let next = stepped(&photos::ROOMS, c.own_photos, forward, true);
            let value = match next {
                0 => "off".to_owned(),
                n => n.to_string(),
            };
            change_config(|c| c.own_photos = next, "own_photos", &value);
        }
        Row::FoundSound => {
            let next = c.found_sound.step(forward);
            change_config(|c| c.found_sound = next, "found_sound", next.name());
            // Heard as it is chosen.
            if c.sound {
                play(found_sound(next));
            }
        }
        Row::SameFilter => {
            let next = !c.same_filter;
            change_config(|c| c.same_filter = next, "same_filter", on_off(next));
            map::same_filter_switched();
        }
        Row::Achievements => {
            let next = !c.achievements;
            change_config(|c| c.achievements = next, "achievements", on_off(next));
        }
        Row::Edit => {
            let next = !c.edit;
            change_config(|c| c.edit = next, "edit_achievements", on_off(next));
        }
        Row::Teleport => {
            let next = !c.teleport;
            change_config(|c| c.teleport = next, "teleport", on_off(next));
        }
        Row::LinePopup => {
            let next = !c.line_popup;
            change_config(|c| c.line_popup = next, "popup_lines", on_off(next));
        }
        Row::LineSize => {
            let next = stepped(&LINE_SIZES, c.line_size, forward, true);
            change_config(
                |c| c.line_size = next,
                "popup_lines_size",
                &next.to_string(),
            );
            sample_notice(true);
        }
        Row::Summary => {
            let next = !c.summary;
            change_config(|c| c.summary = next, "session_summary", on_off(next));
        }
        Row::SimpleView => {
            let next = !c.simple;
            let value = if next { "simple" } else { "full" };
            change_config(|c| c.simple = next, "checklist_view", value);
        }
        Row::Nearby => {
            let next = !c.nearby;
            change_config(|c| c.nearby = next, "nearby", on_off(next));
        }
        Row::NearbyRange => {
            let next = stepped(&NEARBY_RANGES, c.nearby_range, forward, true);
            change_config(|c| c.nearby_range = next, "nearby_range", &next.to_string());
        }
        Row::WindowSize => {
            let next = stepped(&SIZES, c.list_w.max(c.list_h), forward, true);
            set_page_size(next, next);
        }
        Row::WindowSide => {
            let next = (c.list_side + if forward { 1 } else { 2 }) % 3;
            let value = ["middle", "left", "right"][usize::from(next)];
            change_config(|c| c.list_side = next, "list_side", value);
        }
        Row::Layout => {
            let all = NoticeTheme::ALL;
            let at = all.iter().position(|&t| t == c.custom_layout).unwrap_or(0);
            let next = all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()];
            change_config(
                |c| {
                    c.custom_layout = next;
                    if c.custom {
                        c.theme = next;
                    }
                },
                "custom_layout",
                next.name(),
            );
        }
        Row::Accent => {
            let all = ACCENT_CHOICES;
            let next = match all.iter().position(|&a| a == c.custom_accent) {
                Some(at) => all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()],
                None => all[0],
            };
            set_custom_accent(next);
        }
        Row::Background => {
            let n = BACKGROUNDS.len();
            let at = usize::from(c.custom_background).min(n - 1);
            let next = (at + if forward { 1 } else { n - 1 }) % n;
            change_config(
                |c| c.custom_background = next as u8,
                "custom_background",
                BACKGROUNDS[next].0,
            );
        }
        Row::Effect => {
            let n = EFFECT_NAMES.len();
            let at = usize::from(c.custom_effect).min(n - 1);
            let next = (at + if forward { 1 } else { n - 1 }) % n;
            change_config(
                |c| c.custom_effect = next as u8,
                "custom_effect",
                EFFECT_NAMES[next],
            );
        }
        Row::ListLook => {
            let next = !c.custom_list;
            change_config(
                |c| c.custom_list = next,
                "custom_list",
                if next { "on" } else { "off" },
            );
        }
        Row::Language => {
            // The game's, Windows', then each one.
            let mut all = vec![
                (LangFrom::Game, game_lang()),
                (LangFrom::Windows, windows_lang()),
            ];
            let every = Lang::ALL.into_iter().chain(lang_file::langs());
            all.extend(every.map(|l| (LangFrom::Chosen, l)));
            let at = all
                .iter()
                .position(|&(from, l)| {
                    from == c.lang_from && (from != LangFrom::Chosen || l == c.lang)
                })
                .unwrap_or(0);
            let n = all.len();
            let (from, lang) = all[(at + if forward { 1 } else { n - 1 }) % n];
            let value = match from {
                LangFrom::Game => "auto".to_owned(),
                LangFrom::Windows => "windows".to_owned(),
                LangFrom::Chosen if matches!(lang, Lang::File(_)) => {
                    lang_file::setting(lang.code())
                }
                LangFrom::Chosen => lang.code().to_owned(),
            };
            change_config(
                |c| {
                    c.lang = lang;
                    c.lang_from = from;
                },
                "language",
                &value,
            );
        }
        Row::Seconds => {
            let n = stepped(&SECONDS, c.seconds, forward, false);
            change_config(|c| c.seconds = n, "popup_seconds", &n.to_string());
        }
        Row::Sound => {
            // Off, then 10% to 100%.
            // (From one between two of them: the next one that way.)
            let now = if c.sound { c.volume.min(100) } else { 0 };
            let next = if forward {
                (now / 10 * 10 + 10).min(100)
            } else {
                (now.div_ceil(10) * 10).saturating_sub(10)
            };
            if next == 0 {
                change_config(|c| c.sound = false, "sound", "off");
            } else {
                let volume = next.to_string();
                let mut set = vec![("volume", volume.as_str())];
                if !c.sound {
                    set.push(("sound", "on"));
                }
                change_settings(|c| (c.sound, c.volume) = (true, next), &set);
                play_sound(Tone::Normal);
            }
        }
        Row::SoundStyle => {
            let all = SoundStyle::ALL;
            let at = all.iter().position(|&s| s == c.sound_style).unwrap_or(0);
            let next = all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()];
            change_config(|c| c.sound_style = next, "sound_style", next.name());
            // Heard as it is chosen, whatever the volume row says.
            if c.sound {
                play_sound(Tone::Normal);
            }
        }
        Row::HeadControls
        | Row::HeadLook
        | Row::HeadSound
        | Row::HeadGeneral
        | Row::HeadData
        | Row::HeadPlay
        | Row::HeadWindow
        | Row::HeadCheats
        | Row::HeadMap
        | Row::HeadList => {}
    }
}

fn on_off(on: bool) -> &'static str {
    if on { "on" } else { "off" }
}

/// The page's size, `w` and `h` in percent of its own: kept, and the page
/// at it now.
fn set_page_size(w: u16, h: u16) {
    let (w, h) = (w.clamp(50, SIZE_FULL), h.clamp(50, SIZE_FULL));
    change_settings(
        |c| (c.list_w, c.list_h) = (w, h),
        &[
            ("list_width", &w.to_string()),
            ("list_height", &h.to_string()),
        ],
    );
}

/// The page's width and height for an output of `(wk, hk)` (at 1080 rows):
/// its own times the size chosen, as large as the screen lets it, and on a
/// very wide screen not wider than about twice its height.
fn page_size(out: (f32, f32)) -> (f32, f32) {
    page_size_of(config(), out)
}

/// The same as `c` has it.
fn page_size_of(c: &Config, (wk, hk): (f32, f32)) -> (f32, f32) {
    let dragged = *RESIZING.lock().unwrap_or_else(PoisonError::into_inner);
    let (w, h) = dragged.unwrap_or((c.list_w, c.list_h));
    let part = |p: u16| f32::from(p) / 100.0;
    if aside_full() {
        // (The whole screen, but for the sides of a very wide one.)
        let bh = hk.max(LEAST.1);
        return (wk.min(1240f32.max(bh * 2.1)).max(LEAST.0), bh);
    }
    let bh = (1010.0 * part(h)).min(hk - 70.0).max(LEAST.1);
    let widest = (wk - 40.0).min(1240f32.max(bh * 2.1));
    let bw = (1240.0 * part(w)).min(widest).max(LEAST.0);
    (bw, bh)
}

/// How wide a page `h` percent high shows at most, in percent of its own:
/// as `page_size_of` has it, but for the screen.
fn widest_of(h: u16) -> u16 {
    let bh = (1010.0 * f32::from(h) / 100.0).max(400.0);
    (1240f32.max(bh * 2.1) / 12.4).ceil() as u16
}

/// Whether a sample notice is showing, and how many were asked for.
static SAMPLING: AtomicBool = AtomicBool::new(false);
static SAMPLES: AtomicU64 = AtomicU64::new(0);
/// The one asked for is the checklist's, not an achievement's.
static SAMPLE_LINE: AtomicBool = AtomicBool::new(false);

/// A short notice as the settings now show one (the first achievement, or a
/// `line` of the checklist, no sound), so a style or a place can be seen as it is chosen. One at a
/// time: the next takes the place of the one showing, and none stays when
/// the settings are left.
fn sample_notice(line: bool) {
    SAMPLE_LINE.store(line, Ordering::Release);
    SAMPLES.fetch_add(1, Ordering::AcqRel);
    if SAMPLING.swap(true, Ordering::AcqRel) {
        return;
    }
    std::thread::spawn(move || {
        let mut was = None;
        loop {
            let mut config = config().clone();
            config.seconds = 2;
            let asked = SAMPLES.load(Ordering::Acquire);
            let place = Some(config.position);
            let until = || {
                if SAMPLES.load(Ordering::Acquire) != asked {
                    Stay::Gone
                } else if !board_open() || board().settings.is_none() {
                    Stay::Leave
                } else {
                    Stay::On
                }
            };
            // (Another style in the same place is there at once.)
            let slide = was != place;
            let mut data = sample_data(config);
            if SAMPLE_LINE.load(Ordering::Acquire) {
                data.notice = Notice::Line(Box::new(welcome::rose()));
            }
            notice(data, false, slide, &until);
            was = place;
            if SAMPLES.load(Ordering::Acquire) != asked {
                continue;
            }
            SAMPLING.store(false, Ordering::Release);
            // (One asked for right before that is this thread's still,
            // unless another has taken it.)
            if SAMPLES.load(Ordering::Acquire) == asked || SAMPLING.swap(true, Ordering::AcqRel) {
                return;
            }
        }
    });
}

/// The sample notice's, in `config`'s look.
fn sample_data(config: Config) -> NoticeData {
    let entry = names().get(&1).cloned().or_else(|| {
        Some(Entry {
            name: words(config.lang).unlocked.into(),
            ..Entry::default()
        })
    });
    NoticeData {
        notice: Notice::One(1),
        config,
        done: 1,
        entry,
        icon: None,
        platinum: false,
    }
}

/// Where the gear's button and rows are, in the page's units at 1080 rows
/// (as last painted): the button's left and right, the rows' tops and
/// bottoms.
static GEAR_SPOT: Mutex<(f32, f32)> = Mutex::new((0.0, 0.0));
static ROW_SPOTS: Mutex<Vec<(f32, f32)>> = Mutex::new(Vec::new());
/// Across the page, by row: its back arrow and its Default button, if it
/// has them.
type Span = Option<(f32, f32)>;
static ROW_PARTS: Mutex<Vec<(Span, Span)>> = Mutex::new(Vec::new());

/// How far in from a row's right end its forward arrow is.
const PICK_ARROW: f32 = 50.0;

/// Whether a row's setting is stepped through (it has arrows).
fn stepped_row(row: Row) -> bool {
    matches!(
        row,
        Row::Pad
            | Row::Position
            | Row::Theme
            | Row::Seconds
            | Row::SoundStyle
            | Row::FoundSound
            | Row::Sound
            | Row::Language
            | Row::Checklist
            | Row::Veil
            | Row::AlbumHides
            | Row::Mark
            | Row::Second
            | Row::Maps
            | Row::Pattern
            | Row::SameFilter
            | Row::Minimap
            | Row::Compass
            | Row::IconTheme
            | Row::MinimapMost
            | Row::IconSize
            | Row::IconOpacity
            | Row::SearchCircle
            | Row::TourLength
            | Row::MapColors
            | Row::Panel
            | Row::Trail
            | Row::Visits
            | Row::OwnPhotos
            | Row::Achievements
            | Row::Edit
            | Row::Teleport
            | Row::LinePopup
            | Row::LineSize
            | Row::Summary
            | Row::SimpleView
            | Row::Nearby
            | Row::NearbyRange
            | Row::WindowSize
            | Row::WindowSide
            | Row::Layout
            | Row::Accent
            | Row::Background
            | Row::Effect
            | Row::ListLook
    )
}

/// Whether a row of the gear is a switch, on or off (a pill; the confirm
/// button switches it).
fn is_switch(row: Row) -> bool {
    matches!(
        row,
        Row::LinePopup
            | Row::Summary
            | Row::Nearby
            | Row::Veil
            | Row::AlbumHides
            | Row::Mark
            | Row::SameFilter
            | Row::Minimap
            | Row::Compass
            | Row::Panel
            | Row::Trail
            | Row::Visits
            | Row::Achievements
            | Row::Edit
            | Row::Teleport
            | Row::ListLook
    )
}

/// A switch of the gear: whether it is on, its word, and the word it has
/// the other way (for the pill's width).
fn gear_switch(c: &Config, row: Row) -> (bool, &'static str, &'static str) {
    let words = words(c.lang);
    let on = match row {
        Row::LinePopup => c.line_popup,
        Row::Summary => c.summary,
        Row::Nearby => c.nearby,
        Row::Veil => c.veil,
        Row::AlbumHides => c.album_hides,
        Row::Mark => c.mark,
        Row::SameFilter => c.same_filter,
        Row::Minimap => c.on_minimap(),
        Row::Compass => c.on_compass(),
        Row::Panel => c.progress_panel,
        Row::Trail => c.trail,
        Row::Visits => c.shop_visits,
        Row::Achievements => c.achievements,
        Row::Edit => c.edit,
        Row::Teleport => c.teleport,
        _ => c.custom_list,
    };
    let (yes, no) = if row == Row::ListLook {
        (words.yes, words.no)
    } else {
        (checklist::word(c.lang, "@on"), words.off)
    };
    if on {
        (true, yes, no)
    } else {
        (false, no, yes)
    }
}

/// What the checklist's progress does, set as `source`: a line for each
/// (the button's, its name in it).
pub(crate) fn source_about(lang: Lang, source: checklist::Source) -> String {
    let key = match source {
        checklist::Source::Auto => "@src_auto",
        checklist::Source::Button => "@src_button",
        checklist::Source::Hand => "@src_hand",
    };
    checklist::word(lang, key).replace("{}", checklist::word(lang, "@read"))
}

/// What is told on a chosen row once what it does took the place of the
/// progress: where that is now.
fn copy_about(lang: Lang, s: &Settings) -> Option<(Row, String)> {
    let row = (s.done).filter(|row| matches!(row, Row::Import | Row::Fit | Row::FitAll))?;
    let word = |key| checklist::word(lang, key);
    Some((row, word("@copy_undo").replace("{}", word("@saves"))))
}

/// The gear's texts that did not fit, even smaller (for the tests).
#[cfg(test)]
static GEAR_CUT: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// `t` as it fits in `room` on the gear's page: in smaller letters, at last
/// cut.
fn gear_fit(c: &mut paint::Canvas, t: &str, f: paint::Font, room: f32) -> (String, paint::Font) {
    let (face, px, weight) = f;
    let least = (px as f32 * 0.8).round() as u32;
    let mut f = f;
    while c.width(t, f) > room && f.1 > least {
        f = (face, f.1 - 1, weight);
    }
    let shown = c.fitted(t, f, room);
    #[cfg(test)]
    if shown != t {
        GEAR_CUT
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .push(t.to_owned());
    }
    (shown, f)
}

/// The indices of the choose prompt's glyphs that `pressed` shows pressed:
/// the arrow keys' each, the d-pad's one.
fn choose_pressed(pressed: Option<Press>, choose: &[Glyph]) -> Vec<usize> {
    let keys = choose.len() > 1;
    match pressed {
        Some(Press::Up) => vec![0],
        Some(Press::Down) => vec![usize::from(keys)],
        Some(Press::Left | Press::Right) if !keys => vec![0],
        _ => Vec::new(),
    }
}

/// The custom style's editor, in place of the gear's rows.
fn open_editor(b: &mut Board) {
    if let Some(mut s) = b.settings {
        s.editor = true;
        s.row = 0;
        s.scroll = 0;
        s.confirm = None;
        s.done = None;
        b.settings = Some(s);
    }
}

/// A row's default back: the Key row's key, the Pad row's button.
/// The page's key is this one now, and nothing else's.
fn set_page_key(vk: u8, mods: u8) {
    let was = config().binds;
    let mut binds = was;
    binds.without(vk, mods);
    let mut set = binds.lines(&was);
    set.push(("key".into(), key_text(vk, mods)));
    let set: Vec<(&str, &str)> = set.iter().map(|(n, v)| (&n[..], &v[..])).collect();
    change_settings(
        |c| {
            (c.key, c.key_mods) = (Some(vk), mods);
            c.binds = binds;
        },
        &set,
    );
}

fn settings_default(row: Row) {
    match row {
        Row::Key => {
            set_page_key(host().default_key(), 0);
        }
        Row::Pad => change_config(|c| c.pad_open = PadOpen::Guide, "pad_button", "on"),
        _ => {}
    }
}

/// A click or a move of the mouse on the gear's page (`x`, `y` in the
/// page's units): a row is chosen, a click starts what a confirm does; a
/// click stops a wait. Whether it is to be shown again.
fn settings_pointer(b: &mut Board, x: f32, y: f32, click: bool, right: f32) -> bool {
    let Some(mut s) = b.settings else {
        return false;
    };
    if s.capture.is_some() {
        if click {
            s.refused = false;
            b.settings = Some(s);
            end_capture(b);
        }
        return click;
    }
    if let Some(p) = s.binds {
        return binds_page::pointer(b, p, x, y, click);
    }
    if let Some(p) = s.saves {
        return saves_page::pointer(b, p, x, y, click);
    }
    if let Some(p) = s.gps {
        return gps_page::pointer(b, p, x, y, click);
    }
    let rows = rows_of(&s);
    let hit = ROW_SPOTS
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .iter()
        .position(|&(top, bottom)| (top..bottom).contains(&y) && (PAD..right).contains(&x));
    let Some(i) = hit else {
        return false;
    };
    if rows.get(i).is_some_and(|r| r.is_head()) {
        return false;
    }
    let moved = s.row != i;
    if moved {
        s.confirm = None;
        s.done = None;
        s.failed = None;
    }
    s.row = i;
    b.settings = Some(s);
    if click {
        let (back, default) = ROW_PARTS
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(i)
            .copied()
            .unwrap_or_default();
        let row = rows.get(i).copied().unwrap_or(Row::Binds);
        if default.is_some_and(|(x0, x1)| (x0..x1).contains(&x)) {
            press(b, Press::Search);
            if row == Row::Theme {
                open_editor(b);
            } else {
                settings_default(row);
            }
        } else if back.is_some_and(|(x0, x1)| (x0..x1).contains(&x)) {
            // The back arrow: a step back.
            press(b, Press::Left);
            if row == Row::Import {
                pick_import(b, false);
                return true;
            }
            settings_step(row, false);
            row_changed(b, row);
        } else if row == Row::Import && x >= right - PICK_ARROW {
            // (On the forward arrow: elsewhere it does what it is for.)
            press(b, Press::Right);
            pick_import(b, true);
        } else {
            press(
                b,
                if stepped_row(row) {
                    Press::Right
                } else {
                    Press::Confirm
                },
            );
            settings_choose(b);
        }
    }
    moved || click
}

/// A pad's button, as drawn: `playstation`'s names on PlayStation's pads.
fn pad_glyph(bit: u32, playstation: bool) -> Glyph {
    let face = |letter, rgb| Glyph::Face(letter, rgb);
    match (bit, playstation) {
        (0x1000, false) => face('A', [0x6c, 0xc2, 0x3a]),
        (0x2000, false) => face('B', [0xf0, 0x4c, 0x3e]),
        (0x4000, false) => face('X', [0x3c, 0x8c, 0xf0]),
        (0x8000, false) => face('Y', [0xf5, 0xc5, 0x18]),
        (0x1000, true) => Glyph::Cross,
        (0x2000, true) => Glyph::Circle,
        (0x4000, true) => Glyph::Square,
        (0x8000, true) => Glyph::Triangle,
        (PAD_UP, _) => Glyph::Shoulder("↑"),
        (PAD_DOWN, _) => Glyph::Shoulder("↓"),
        (PAD_LEFT, _) => Glyph::Shoulder("←"),
        (PAD_RIGHT, _) => Glyph::Shoulder("→"),
        (0x10, false) => Glyph::Shoulder("MENU"),
        (0x10, true) => Glyph::Shoulder("OPTIONS"),
        (0x20, false) => Glyph::Shoulder("VIEW"),
        (0x20, true) => Glyph::Shoulder("CREATE"),
        _ => {
            let (_, names, ps) = PAD_NAMES
                .iter()
                .find(|(b, _, _)| *b == bit)
                .copied()
                .unwrap_or((0, &["?"], "?"));
            Glyph::Shoulder(if playstation { ps } else { names[0] })
        }
    }
}

/// Draws the gear: teeth round a ring.
fn gear(c: &mut paint::Canvas, cx: f32, cy: f32, r: f32, rgb: paint::Rgb, under: paint::Rgb) {
    for i in 0..8 {
        let a = i as f32 * std::f32::consts::FRAC_PI_4;
        let (dx, dy) = (a.cos(), a.sin());
        c.line(
            (cx + dx * r * 0.55, cy + dy * r * 0.55),
            (cx + dx * r, cy + dy * r),
            r * 0.38,
            rgb,
        );
    }
    c.disc(cx, cy, r * 0.74, rgb);
    c.disc(cx, cy, r * 0.32, under);
}

/// Draws `glyphs` with `between` (" + ") between them, ending at `right`.
fn glyphs_right(
    c: &mut paint::Canvas,
    glyphs: &[Glyph],
    between: &str,
    right: f32,
    cy: f32,
    k: f32,
) -> Option<f32> {
    let f = paint::font(17.0 * k, 600);
    let mut scratch = paint::Canvas::new(1, 1)?;
    let gap = c.width(between, f);
    let widths: Vec<f32> = glyphs
        .iter()
        .map(|g| glyph(&mut scratch, g, -1000.0, -1000.0, k))
        .collect();
    let all = widths.iter().sum::<f32>() + gap * widths.len().saturating_sub(1) as f32;
    let mut x = right - all;
    let left = x;
    for (i, (g, w)) in glyphs.iter().zip(&widths).enumerate() {
        if i > 0 {
            c.text(x, cy - 14.0 * k, between, f, pal().muted);
            x += gap;
        }
        glyph(c, g, x, cy, k);
        x += w;
    }
    Some(left)
}

/// The gear's page's prompts, and the page finished.
fn settings_footer(
    mut c: paint::Canvas,
    d: &BoardData,
    s: &Settings,
    bw: f32,
    bh: f32,
    pad: f32,
    k: f32,
) -> Option<Image> {
    let words = words(d.config.lang);
    let foot_y = bh - 31.0 * k;
    let foot = (pad, paint_full(&mut c, d, (pad, bw - pad), foot_y, k));
    let Prompts {
        choose,
        confirm,
        back,
        search,
        page: sides,
        ..
    } = glyphs(d.device, &d.config);
    let end = match s.capture {
        _ if d.aside == Some(true) => {
            // The game is played: what gives the page the keys and the pad.
            paint_taker(&mut c, d, (bw - foot.1, foot.1), foot_y, k)
        }
        Some(_) => {
            // Escape stops a wait (and on the pad: one button alone).
            let esc = if d.device == Device::Keys || matches!(s.capture, Some(Capture::Pad { .. }))
            {
                vec![Glyph::Key("Esc".into())]
            } else {
                back[..1].to_vec()
            };
            prompt(&mut c, &esc, words.cancel, pad, foot_y, k, pal().muted)
        }
        None => {
            let all = |what: Press, glyphs: &[Glyph]| -> Vec<usize> {
                if d.pressed == Some(what) {
                    (0..glyphs.len()).collect()
                } else {
                    Vec::new()
                }
            };
            let row = d.settings.map_or(Row::Binds, |s| {
                rows_of(&s)[s.row.min(rows_of(&s).len() - 1)]
            });
            let page = d.settings.and_then(|s| s.binds);
            let (changes, puts_back) = page.as_ref().map_or((true, false), binds_page::does);
            let on_gps = d.settings.and_then(|s| s.gps);
            let y_does = match row {
                _ if let Some(p) = &on_gps => {
                    gps_page::puts_back(&d.config, p).then_some(words.default)
                }
                Row::Binds if puts_back => Some(words.default),
                Row::Theme if d.config.custom => Some(words.edit),
                _ => None,
            };
            let y_does = y_does.filter(|_| !search.is_empty());
            let y_does = y_does.map(str::to_lowercase);
            let hint = |glyphs, word, lit, keep| Hint {
                glyphs,
                word,
                lit,
                keep,
            };
            let on_saves = d.settings.is_some_and(|s| s.saves.is_some());
            let mut chosen = choose_pressed(d.pressed, &choose);
            let mut choose = choose;
            if on_saves && d.device == Device::Keys {
                // (To the sides too: a line has several buttons.)
                let to_sides = ["←", "→"].map(|t| Glyph::Key(t.into()));
                choose.splice(2..2, to_sides);
                match d.pressed {
                    Some(Press::Left) => chosen = vec![2],
                    Some(Press::Right) => chosen = vec![3],
                    _ => {}
                }
            }
            let selects = checklist::word(d.config.lang, "@b_confirm").to_lowercase();
            let mut hints = vec![hint(&choose[..], words.choose, chosen, 1)];
            if changes {
                let lit = all(Press::Confirm, &confirm);
                let word = if on_saves { &selects } else { words.change };
                hints.push(hint(&confirm, word, lit, 3));
            }
            if page.is_some() {
                let word = checklist::word(d.config.lang, "@b_sides");
                hints.push(hint(&sides, word, Vec::new(), 1));
            }
            if let Some(word) = &y_does {
                hints.push(hint(&search, word, all(Press::Search, &search), 2));
            }
            let lit = all(Press::Back, &back[..1]);
            hints.push(hint(&back[..1], words.back, lit, 4));
            paint_hints(&mut c, hints, foot, foot_y, k, 34.0)
        }
    };
    paint_credit(&mut c, (end, foot.1), foot_y, k);
    paint_grip(&mut c, d, bw, bh, k);
    let (iw, ih) = (bw as u32, bh as u32);
    let mask = gui::mask(&mut c, 18.0 * k, k);
    Some(Image {
        width: iw,
        height: ih,
        pixels: c.finish(),
        mask: Some(mask),
        alpha: None,
    })
}

/// The value of the Key or the Pad row, ending at `right` on the height `cy`:
/// what opens the page, or (it `waits`) what is pressed for it. Where it
/// starts; `under` is what it is drawn on.
#[allow(clippy::too_many_arguments)]
fn key_or_pad(
    c: &mut paint::Canvas,
    d: &BoardData,
    s: &Settings,
    row: Row,
    waits: bool,
    under: paint::Rgb,
    (right, cy): (f32, f32),
    k: f32,
) -> Option<f32> {
    let words = words(d.config.lang);
    let accent = accent_of(&d.config);
    let playstation = host().pad_kind().unwrap_or(d.device == Device::PlayStation);
    let named = |bits: u32| -> Vec<Glyph> {
        (PAD_NAMES.iter())
            .filter(|(bit, _, _)| bits & bit != 0)
            .map(|(bit, _, _)| pad_glyph(*bit, playstation))
            .collect()
    };
    let mut text = |t: &str, rgb| {
        // (The row's name is to have its room.)
        let mut px = 18.0;
        while px > 13.0 && c.width(t, paint::font(px * k, 600)) > right * 0.62 {
            px -= 0.5;
        }
        let f = paint::font(px * k, 600);
        c.text_right(right, cy - 13.5 * k, t, f, rgb);
        Some(right - c.width(t, f))
    };
    match (row, s.capture.filter(|_| waits)) {
        (_, Some(Capture::Key)) if s.refused => text(words.key_taken, [0xff, 0x8a, 0x80]),
        (_, Some(Capture::Key)) => text(words.press_key, accent),
        (_, Some(Capture::Pad { held: 0, .. })) => text(words.hold_pad, accent),
        (_, Some(Capture::Pad { held, since, .. })) => {
            let left = glyphs_right(c, &named(held), " + ", right, cy - 8.0 * k, k)?;
            // The hold, filling.
            let part = if held.count_ones() >= 2 {
                (since.elapsed().as_secs_f32() / HOLD.as_secs_f32()).min(1.0)
            } else {
                0.0
            };
            let (x0, y, t) = (left.min(right - 120.0 * k), cy + 16.0 * k, 5.0 * k);
            c.rounded(x0, y, right, y + t, t / 2.0, pal().track);
            if part > 0.0 {
                let end = x0 + (right - x0) * part;
                c.rounded(x0, y, end, y + t, t / 2.0, accent);
            }
            Some(x0)
        }
        (Row::Key, None) => match d.config.key {
            Some(key) => {
                let glyphs: Vec<Glyph> = MOD_NAMES
                    .iter()
                    .filter(|(bit, _)| d.config.key_mods & bit != 0)
                    .map(|(_, name)| Glyph::Key((*name).into()))
                    .chain([Glyph::Key(host().key_name(key))])
                    .collect();
                glyphs_right(c, &glyphs, " + ", right, cy, k)
            }
            None => text(words.off, pal().white),
        },
        _ => match d.config.pad_open {
            PadOpen::Combo(bits) => glyphs_right(c, &named(bits), " + ", right, cy, k),
            PadOpen::Off => text(words.off, pal().white),
            PadOpen::Guide => Some(welcome::pads(c, right, cy, k, accent, under)),
        },
    }
}

/// The gear's page, in place of the list: its rows on `c` (the list's
/// room, `w` by `h`, at `top` of the page).
fn paint_settings(
    c: &mut paint::Canvas,
    d: &BoardData,
    s: &Settings,
    top: f32,
    k: f32,
) -> Option<()> {
    if let Some(p) = &s.binds {
        return binds_page::paint(c, d, s, p, top, k);
    }
    if let Some(p) = &s.saves {
        return saves_page::paint(c, d, p, top, k);
    }
    if let Some(p) = &s.gps {
        return gps_page::paint(c, d, p, top, k);
    }
    let words = words(d.config.lang);
    let accent = accent_of(&d.config);
    let w = c.w as f32;
    let view = c.h as f32 / k;
    let scroll = f32::from(s.scroll).min(s.furthest(view)) * k;
    c.text(
        4.0 * k,
        16.0 * k - scroll,
        &if s.editor {
            words.custom_title.to_uppercase()
        } else {
            words.settings.to_uppercase()
        },
        paint::font(15.0 * k, 600),
        pal().muted,
    );
    let (row_h, gap) = (ROW_TALL * k, (ROW_STEP - ROW_TALL) * k);
    let name_f = paint::font(20.0 * k, 600);
    let detail_f = paint::font(16.0 * k, 400);
    let value_f = paint::font(18.0 * k, 600);
    let mut y = ROWS_TOP * k - scroll;
    let mut spots = Vec::new();
    let mut parts = Vec::new();
    let imports = carry::found();
    let copy_told = copy_about(d.config.lang, s);
    let (profiles, used) = profile::names(d.config.lang);
    let saves_line = checklist::word(d.config.lang, "@saves_row").replace("{}", &profiles[used]);
    for (i, row) in rows_of(s).iter().enumerate() {
        if row.is_head() {
            // A group's heading: its word in bold, low in its room, so it
            // sits over the rows it heads.
            let key = match row {
                Row::HeadControls => "@head_controls",
                Row::HeadLook => "@head_look",
                Row::HeadSound => "@head_sound",
                Row::HeadGeneral => "@head_general",
                Row::HeadPlay => "@head_play",
                Row::HeadWindow => "@head_window",
                Row::HeadCheats => "@head_cheats",
                // (As their tabs are called.)
                Row::HeadMap => "@map_tab",
                Row::HeadList => "@tab",
                _ => "@head_data",
            };
            let t = checklist::word(d.config.lang, key).to_uppercase();
            let head_h = HEAD_STEP * k - gap;
            let font = paint::font(17.0 * k, 700);
            c.text(4.0 * k, y + head_h - 28.0 * k, &t, font, accent);
            parts.push((None, None));
            let seen = |y: f32| (top + y.clamp(0.0, c.h as f32)) / k;
            spots.push((seen(y), seen(y + head_h)));
            y += HEAD_STEP * k;
            continue;
        }
        let chosen = i == s.row;
        let waiting = chosen && s.capture.is_some();
        let bg = if chosen {
            paint::mix(pal().card, pal().white, 0.07)
        } else {
            pal().card
        };
        // The editor of the places stands out: tinted with the accent (not
        // when chosen, the confirm button's disc to be seen on it).
        let bg = if *row == Row::Arrange && !chosen {
            paint::mix(bg, accent, 0.1)
        } else {
            bg
        };
        if chosen {
            c.rounded(0.0, y, w, y + row_h, 9.0 * k, accent);
            c.rounded(
                3.0 * k,
                y + 3.0 * k,
                w - 3.0 * k,
                y + row_h - 3.0 * k,
                7.0 * k,
                bg,
            );
        } else {
            c.rounded(0.0, y, w, y + row_h, 9.0 * k, bg);
        }
        let source_line = source_about(d.config.lang, d.config.checklist);
        let photos_line = photos::about(d.config.lang);
        let (name, detail) = match row {
            Row::Binds => checklist::text(d.config.lang, "@binds"),
            // (On those pages.)
            Row::Key | Row::Pad | Row::OfGps(_) => ("", ""),
            Row::Position => (words.set_position, words.set_position_detail),
            Row::Theme => (words.set_theme, words.set_theme_detail),
            Row::Seconds => (words.set_seconds, words.set_seconds_detail),
            Row::SoundStyle => checklist::text(d.config.lang, "@sound_style"),
            Row::Sound => (words.set_sound, words.set_sound_detail),
            Row::HeadControls
            | Row::HeadLook
            | Row::HeadSound
            | Row::HeadGeneral
            | Row::HeadData
            | Row::HeadPlay
            | Row::HeadWindow
            | Row::HeadCheats
            | Row::HeadMap
            | Row::HeadList => ("", ""),
            Row::LinePopup => checklist::text(d.config.lang, "@line_popup"),
            Row::LineSize => checklist::text(d.config.lang, "@line_size"),
            Row::Summary => checklist::text(d.config.lang, "@summary"),
            Row::SimpleView => checklist::text(d.config.lang, "@simple_view"),
            Row::Nearby => checklist::text(d.config.lang, "@nearby"),
            Row::NearbyRange => checklist::text(d.config.lang, "@nearby_range"),
            Row::WindowSize => checklist::text(d.config.lang, "@window_size"),
            Row::WindowSide => checklist::text(d.config.lang, "@window_side"),
            Row::Language => (words.set_lang, words.set_lang_detail),
            Row::LangFile => checklist::text(d.config.lang, "@lang_file"),
            // (What the value chosen does.)
            Row::Checklist => (checklist::word(d.config.lang, "@set"), source_line.as_str()),
            Row::Veil => checklist::text(d.config.lang, "@veil"),
            Row::AlbumHides => checklist::text(d.config.lang, "@album_hides"),
            Row::Mark => checklist::text(d.config.lang, "@game_map"),
            Row::Second => {
                let (name, about) = checklist::text(d.config.lang, "@second");
                let screens = host().screens();
                let (to, others) = (d.config.second, screens.iter().filter(|s| !s.game));
                let other = others.clone().any(|s| s.number == to);
                if others.count() == 0 {
                    (name, checklist::word(d.config.lang, "@second_none"))
                } else if to != 0 && !other {
                    (name, checklist::word(d.config.lang, "@second_game"))
                } else {
                    (name, about)
                }
            }
            Row::Maps => checklist::text(d.config.lang, "@maps"),
            Row::Pattern => checklist::text(d.config.lang, "@pattern"),
            Row::SameFilter => checklist::text(d.config.lang, "@same_filter"),
            Row::Minimap => checklist::text(d.config.lang, "@minimap"),
            Row::Compass => checklist::text(d.config.lang, "@compass"),
            Row::IconTheme => checklist::text(d.config.lang, "@icon_theme"),
            Row::MinimapMost => checklist::text(d.config.lang, "@minimap_most"),
            Row::IconSize => checklist::text(d.config.lang, "@icon_size"),
            Row::IconOpacity => checklist::text(d.config.lang, "@icon_opacity"),
            Row::SearchCircle => checklist::text(d.config.lang, "@search_circle"),
            Row::TourLength => checklist::text(d.config.lang, "@tour_length"),
            Row::MapColors => checklist::text(d.config.lang, "@map_colors"),
            Row::Panel => checklist::text(d.config.lang, "@panel"),
            Row::Trail => checklist::text(d.config.lang, "@trail"),
            Row::ClearTrail => checklist::text(d.config.lang, "@trail_clear"),
            Row::Visits => checklist::text(d.config.lang, "@visits"),
            Row::OwnPhotos => (
                checklist::word(d.config.lang, "@own_photos"),
                photos_line.as_str(),
            ),
            Row::FoundSound => checklist::text(d.config.lang, "@found_sound"),
            Row::Achievements => checklist::text(d.config.lang, "@achievements"),
            Row::Edit => checklist::text(d.config.lang, "@edit"),
            Row::Teleport => checklist::text(d.config.lang, "@teleport"),
            Row::Saves => (
                checklist::word(d.config.lang, "@saves"),
                saves_line.as_str(),
            ),
            Row::Export => checklist::text(d.config.lang, "@export"),
            Row::Import => checklist::text(d.config.lang, "@import"),
            Row::Fit => checklist::text(d.config.lang, "@fit"),
            Row::FitAll => checklist::text(d.config.lang, "@fit_all"),
            Row::Tutorial => checklist::text(d.config.lang, "@tutorial"),
            Row::Arrange => (
                checklist::word(d.config.lang, "@arrange"),
                checklist::word(d.config.lang, "@arrange_about"),
            ),
            Row::Layout => (words.set_layout, words.set_layout_detail),
            Row::Accent => (words.set_accent, words.set_accent_detail),
            Row::Background => (words.set_background, words.set_background_detail),
            Row::Effect => (words.set_effect, words.set_effect_detail),
            Row::ListLook => (words.set_list_look, words.set_list_look_detail),
        };
        let detail = match &copy_told {
            Some((of, told)) if of == row && chosen => told,
            _ => detail,
        };
        let right = w - 24.0 * k;
        let cy = y + row_h / 2.0;
        // What can be stepped through shows its arrows.
        let picked = match row {
            Row::Import => imports.len() > 1,
            _ => false,
        };
        let stepped = (stepped_row(*row) || picked) && !waiting;
        // What shows pressed on this row (it being the chosen one).
        let pressed_here = if chosen { d.pressed } else { None };
        let arrow_f = paint::font(22.0 * k, 600);
        let inner = if stepped { right - 22.0 * k } else { right };
        let left = match (row, s.capture) {
            (
                Row::HeadControls
                | Row::HeadLook
                | Row::HeadSound
                | Row::HeadGeneral
                | Row::HeadData
                | Row::HeadPlay
                | Row::HeadWindow
                | Row::HeadCheats
                | Row::HeadMap
                | Row::HeadList
                // (Only on that page and in the tutorial.)
                | Row::OfGps(_),
                _,
            ) => inner,
            // A switch: its pill, lit when on (as in the tutorial).
            (
                Row::LinePopup
                | Row::Summary
                | Row::Nearby
                | Row::Veil
                | Row::AlbumHides
                | Row::Mark
                | Row::SameFilter
                | Row::Minimap
                | Row::Compass
                | Row::Panel
                | Row::Trail
                | Row::Visits
                | Row::Achievements
                | Row::Edit
                | Row::Teleport
                | Row::ListLook,
                _,
            ) => {
                let (on, label, other) = gear_switch(&d.config, *row);
                let f = paint::font(15.0 * k, 600);
                let pill = c.width(label, f).max(c.width(other, f)) + 28.0 * k;
                let ph = 28.0 * k;
                let (back, front) = if on {
                    (accent, gui::on(accent))
                } else {
                    (pal().track, pal().muted)
                };
                let x0 = inner - pill;
                c.rounded(x0, cy - ph / 2.0, inner, cy + ph / 2.0, ph / 2.0, back);
                let tw = c.width(label, f);
                c.text(x0 + (pill - tw) / 2.0, small_top(cy, f), label, f, front);
                x0
            }
            (
                Row::SimpleView
                | Row::NearbyRange
                | Row::WindowSize
                | Row::WindowSide
                | Row::Second
                | Row::Maps
                | Row::Pattern,
                _,
            ) => {
                let lang = d.config.lang;
                let t = match row {
                    Row::Second => chosen_screen(&d.config, false),
                    Row::Maps => d.config.maps.label(lang).to_owned(),
                    Row::Pattern => checklist::word(lang, d.config.pattern.word()).to_owned(),
                    Row::SimpleView => checklist::word(
                        lang,
                        if d.config.simple {
                            "@view_simple"
                        } else {
                            "@view_full"
                        },
                    )
                    .to_owned(),
                    Row::NearbyRange => format!("{} m", d.config.nearby_range),
                    Row::WindowSize => {
                        let (w, h) = (d.config.list_w, d.config.list_h);
                        if w >= SIZE_FULL && h >= SIZE_FULL {
                            checklist::word(lang, "@size_full").to_owned()
                        } else if w == h {
                            format!("{w}%")
                        } else {
                            format!("{w}% × {h}%")
                        }
                    }
                    _ if d.config.list_at.is_some() => {
                        checklist::word(lang, "@custom_place").to_owned()
                    }
                    _ => checklist::word(
                        lang,
                        ["@side_middle", "@side_left", "@side_right"]
                            [usize::from(d.config.list_side.min(2))],
                    )
                    .to_owned(),
                };
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::Key | Row::Pad, _) => key_or_pad(c, d, s, *row, waiting, bg, (inner, cy), k)?,
            (Row::Position, _) => {
                let t = if d.config.notice_at.is_some() {
                    checklist::word(d.config.lang, "@custom_place")
                } else {
                    words.positions[usize::from(d.config.position.min(5))]
                };
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (Row::Theme, _) => {
                let at = NoticeTheme::ALL.iter().position(|&t| t == d.config.theme);
                let t = if d.config.custom {
                    words.custom
                } else {
                    d.config
                        .custom_theme
                        .as_deref()
                        .unwrap_or(words.themes[at.unwrap_or(0)])
                };
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (
                Row::IconTheme
                | Row::MinimapMost
                | Row::IconSize
                | Row::LineSize
                | Row::IconOpacity
                | Row::SearchCircle
                | Row::TourLength
                | Row::MapColors
                | Row::OwnPhotos
                | Row::FoundSound,
                _,
            ) => {
                let t = d.config.own_word(*row);
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::Seconds, _) => {
                let t = format!("{}{}", d.config.seconds, words.secs);
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::SoundStyle, _) => {
                let t = d.config.sound_style.label(d.config.lang);
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (Row::Sound, _) => {
                let t = if d.config.sound {
                    format!("{}%", d.config.volume)
                } else {
                    words.off.to_owned()
                };
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::Layout, _) => {
                let at = NoticeTheme::ALL
                    .iter()
                    .position(|&t| t == d.config.custom_layout);
                let t = words.themes[at.unwrap_or(0)];
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (Row::Accent, _) => {
                let t = hex_text(d.config.custom_accent);
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                let left = inner - c.width(&t, value_f);
                let dr = 10.0 * k;
                c.disc(left - 10.0 * k - dr, cy, dr, d.config.custom_accent);
                left - 10.0 * k - 2.0 * dr
            }
            (Row::Background, _) => {
                let (_, look) =
                    BACKGROUNDS[usize::from(d.config.custom_background).min(BACKGROUNDS.len() - 1)];
                // Its page, card and tile, side by side.
                let (sw, sh) = (22.0 * k, 22.0 * k);
                let mut x = inner;
                for rgb in [look.tile, look.card, look.page] {
                    c.rounded(
                        x - sw,
                        cy - sh / 2.0,
                        x,
                        cy + sh / 2.0,
                        5.0 * k,
                        pal().pill_edge,
                    );
                    c.rounded(
                        x - sw + 1.5 * k,
                        cy - sh / 2.0 + 1.5 * k,
                        x - 1.5 * k,
                        cy + sh / 2.0 - 1.5 * k,
                        4.0 * k,
                        rgb,
                    );
                    x -= sw + 6.0 * k;
                }
                x + 6.0 * k
            }
            (Row::Effect, _) => {
                let t = words.effects[usize::from(d.config.custom_effect).min(2)];
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (Row::Language, _) => {
                let lang = native_name(d.config.lang);
                let t = match d.config.lang_from {
                    LangFrom::Game => format!("{} ({lang})", words.lang_game),
                    LangFrom::Windows => format!("Windows ({lang})"),
                    LangFrom::Chosen => lang.to_owned(),
                };
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::Checklist, _) => {
                let t = d.config.checklist.label(d.config.lang);
                c.text_right(inner, cy - 13.5 * k, t, value_f, pal().white);
                inner - c.width(t, value_f)
            }
            (Row::Arrange, _) => {
                feature_stripe(
                    c,
                    [8.0 * k, y + 14.0 * k, 13.0 * k, y + row_h - 14.0 * k],
                    accent,
                );
                let t = welcome::large(checklist::word(d.config.lang, "@enter"));
                let pressed = pressed_here == Some(Press::Confirm);
                let f = paint::font(16.0 * k, 700);
                arrange_button(c, (inner, cy), &t, (f, 34.0 * k), accent, pressed)
            }
            (Row::Tutorial | Row::Binds | Row::Saves, _) => {
                let t = welcome::large(if *row == Row::Binds {
                    words.change
                } else {
                    checklist::word(d.config.lang, "@enter")
                });
                c.text_right(inner, cy - 13.5 * k, &t, value_f, pal().white);
                inner - c.width(&t, value_f)
            }
            (Row::LangFile | Row::Export | Row::Import | Row::Fit | Row::FitAll, _) => {
                let armed =
                    (s.confirm).is_some_and(|at| chosen && at.elapsed() < Duration::from_secs(5));
                let word = |key: &str| checklist::word(d.config.lang, key);
                let (key, rgb) = if armed {
                    ("@b_sure", accent)
                } else if s.failed == Some(*row) {
                    ("@not_done", accent)
                } else if s.done == Some(*row) {
                    let done = match row {
                        Row::Export | Row::LangFile => "@exported",
                        Row::Import => "@imported",
                        _ => "@fitted",
                    };
                    (done, accent)
                } else {
                    ("", pal().white)
                };
                let (t, rgb) = if !key.is_empty() {
                    (word(key).to_owned(), rgb)
                } else if matches!(row, Row::Fit | Row::FitAll) {
                    match checklist::fits_not(*row == Row::FitAll) {
                        None => (word("@fit_no_save").to_owned(), pal().muted),
                        Some(0) => (word("@fit_none").to_owned(), pal().muted),
                        Some(n) => (format!("{} {n}", word("@fit_some")), pal().white),
                    }
                } else if *row == Row::LangFile {
                    match lang_file::written() {
                        Some(at) => (when_text(at, 0, d.config.lang), pal().white),
                        None => (word("@export_none").to_owned(), pal().muted),
                    }
                } else {
                    let at = if *row == Row::Import {
                        usize::from(s.pick).min(imports.len().saturating_sub(1))
                    } else {
                        0
                    };
                    match imports.get(at) {
                        Some(file) => (when_text(file.at, 0, d.config.lang), pal().white),
                        None => (word("@export_none").to_owned(), pal().muted),
                    }
                };
                c.text_right(inner, cy - 13.5 * k, &t, value_f, rgb);
                inner - c.width(&t, value_f)
            }
            (Row::ClearTrail, _) => {
                let armed =
                    (s.confirm).is_some_and(|at| chosen && at.elapsed() < Duration::from_secs(5));
                let word = |key: &str| checklist::word(d.config.lang, key).to_owned();
                let long = went::long();
                let (t, rgb) = if armed {
                    (word("@b_sure"), accent)
                } else if long <= 0.0 {
                    (word("@trail_none"), pal().muted)
                } else {
                    let km = stats_page::decimal(d.config.lang, long / 1000.0);
                    (format!("{km} km"), pal().white)
                };
                c.text_right(inner, cy - 13.5 * k, &t, value_f, rgb);
                inner - c.width(&t, value_f)
            }
        };
        let mut back = None;
        let mut default = None;
        let mut left = left;
        if stepped {
            let lit = |on: bool| if on { accent } else { pal().muted };
            c.text_right(
                right,
                cy - 18.5 * k,
                "›",
                arrow_f,
                lit(pressed_here == Some(Press::Right)),
            );
            c.text_right(
                left - 10.0 * k,
                cy - 18.5 * k,
                "‹",
                arrow_f,
                lit(pressed_here == Some(Press::Left)),
            );
            let arrow_x0 = left - 10.0 * k - c.width("‹", arrow_f);
            // (A click from the back arrow to the value's middle steps back,
            // right of it forward.)
            let middle = (left + inner) / 2.0;
            back = Some(((arrow_x0 - 14.0 * k) / k + PAD, middle / k + PAD));
            left = arrow_x0;
        }
        // A switch chosen: the button that switches it, beside it (and the
        // one that opens the editor of the places).
        if chosen && !waiting && (is_switch(*row) || *row == Row::Arrange) {
            let confirm = glyphs(d.device, &d.config).confirm;
            if let Some(g) = confirm.first() {
                let mut scratch = paint::Canvas::new(1, 1)?;
                let gw = glyph(&mut scratch, g, -1000.0, -1000.0, k);
                let x = left - 10.0 * k - gw;
                pressed_glyph(c, g, x, cy, k, pressed_here == Some(Press::Confirm));
                left = x;
            }
        }
        let pill = match row {
            Row::Key | Row::Pad => Some(words.default),
            Row::Theme if d.config.custom => Some(words.edit),
            _ => None,
        };
        if let Some(label) = pill.filter(|_| !waiting) {
            let f = paint::font(15.0 * k, 600);
            // On a pad, its button for it (Y, the triangle) in the button.
            let pad_glyph = (d.device != Device::Keys)
                .then(|| glyphs(d.device, &d.config).search.into_iter().next())
                .flatten();
            let gk = k * 0.8;
            let bh = 30.0 * k;
            // The glyph's disc as round as the pill's end, the label after
            // it, as far from the pill's end as from the glyph.
            let (inset, gw) = match &pad_glyph {
                Some(g) => {
                    let mut scratch = paint::Canvas::new(1, 1)?;
                    let d = glyph(&mut scratch, g, -1000.0, -1000.0, gk);
                    ((bh - d) / 2.0, d + 7.0 * k)
                }
                None => (12.0 * k, 0.0),
            };
            let bw = inset
                + gw
                + c.width(label, f)
                + if pad_glyph.is_some() {
                    8.0 * k
                } else {
                    12.0 * k
                };
            let x1 = left - 18.0 * k;
            let x0 = x1 - bw;
            let pill_on = pressed_here == Some(Press::Search);
            let pill_rgb = if pill_on {
                paint::mix(pal().pill, accent, 0.35)
            } else {
                pal().pill
            };
            c.rounded(x0, cy - bh / 2.0, x1, cy + bh / 2.0, bh / 2.0, pill_rgb);
            if let Some(g) = &pad_glyph {
                pressed_glyph(c, g, x0 + inset, cy, gk, pill_on);
            }
            c.text(x0 + inset + gw, cy - 12.5 * k, label, f, pal().muted);
            default = Some((x0 / k + PAD, x1 / k + PAD));
            left = x0;
        }
        // The name and what it does, in what room the value leaves them.
        let room = left - 22.0 * k - 18.0 * k;
        let (name, name_f) = gear_fit(c, name, name_f, room);
        c.text(22.0 * k, y, &name, name_f, pal().white);
        let (detail, detail_f) = gear_fit(c, detail, detail_f, room);
        c.text(22.0 * k, y + 25.5 * k, &detail, detail_f, pal().muted);
        parts.push((back, default));
        // (Only where it is seen.)
        let seen = |y: f32| (top + y.clamp(0.0, c.h as f32)) / k;
        spots.push((seen(y), seen(y + row_h)));
        y += row_h + gap;
    }
    *ROW_SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    *ROW_PARTS.lock().unwrap_or_else(PoisonError::into_inner) = parts;
    // The style chosen: a notice in it, under the rows (as it shows, a
    // little smaller).
    let chosen = rows_of(s)[s.row.min(rows_of(s).len() - 1)];
    if (s.editor || chosen == Row::Theme) && s.capture.is_none() {
        let data = sample_data(d.config.clone());
        let pk = k * 0.8;
        let (height, _) = d.config.theme.shape(pk);
        let room = c.h as f32 - y;
        if room >= height + 8.0 * k
            && let Some((mut n, radius)) = notice_canvas(&data, pk)
        {
            let mask = rounded_mask(n.w, n.h, radius);
            let x = (w - n.w as f32) / 2.0;
            let ny = y + (room - n.h as f32) / 2.0;
            c.paste_masked(x, ny, &mut n, &mask);
        }
        use_list_look(&d.config);
    }
    // The place chosen: a screen with the notice where it shows.
    if chosen == Row::Position && s.capture.is_none() {
        let (sh, room) = (84.0 * k, c.h as f32 - y);
        if room >= sh + 8.0 * k {
            let sw = sh * 16.0 / 9.0;
            let (x0, y0) = ((w - sw) / 2.0, y + (room - sh) / 2.0);
            c.rounded(x0, y0, x0 + sw, y0 + sh, 6.0 * k, pal().card);
            let (nw, nh, inset) = (sw * 0.3, sh * 0.14, 6.0 * k);
            let (left, middle, right) = (x0 + inset, x0 + (sw - nw) / 2.0, x0 + sw - inset - nw);
            let (top, bottom) = (y0 + inset, y0 + sh - inset - nh);
            let (nx, ny) = match (d.config.notice_at, d.config.position) {
                (Some((px, py)), _) => (
                    x0 + (f32::from(px) / 1000.0 * sw).min(sw - nw),
                    y0 + (f32::from(py) / 1000.0 * sh).min(sh - nh),
                ),
                (_, 1) => (middle, top),
                (_, 2) => (middle, bottom),
                (_, 3) => (right, bottom),
                (_, 4) => (left, top),
                (_, 5) => (left, bottom),
                _ => (right, top),
            };
            c.rounded(nx, ny, nx + nw, ny + nh, nh / 2.0, accent);
        }
    }
    Some(())
}

// ------------------------------------------------------------ the worker

/// Hands a raise to the worker, which shows the notices (started at the
/// first).
fn send(r: Raised) {
    static EVENTS: OnceLock<Option<Mutex<Sender<Raised>>>> = OnceLock::new();
    let events = EVENTS.get_or_init(|| {
        let (send, receive) = channel();
        std::thread::Builder::new()
            .name("vodka-achievements".into())
            .spawn(move || worker(receive))
            .map_err(|e| tracing::warn!("achievements: no notices, the worker did not start: {e}"))
            .ok()
            .map(|_| Mutex::new(send))
    });
    if let Some(events) = events {
        let _ = events.lock().unwrap_or_else(|e| e.into_inner()).send(r);
    }
}

/// How many unlocks at once still show one notice each, one after
/// another; past it the rest share one more.
const ONE_BY_ONE: usize = 8;

fn worker(events: Receiver<Raised>) {
    while let Ok(first) = events.recv() {
        // A raise, and any that follow it closely (a loaded save's at once).
        let mut batch = vec![first];
        while let Ok(more) = events.recv_timeout(Duration::from_millis(800)) {
            batch.push(more);
        }
        refresh_board();
        let held = wait_till_shut();
        batch.extend(events.try_iter());
        let unlocked: Vec<u32> = batch
            .iter()
            .filter_map(|r| match r {
                Raised::Unlocked(id) => Some(*id),
                _ => None,
            })
            .collect();
        let mut rose: Vec<checklist::Rose> = Vec::new();
        for r in batch {
            if let Raised::Lines(lines) = r {
                for line in lines {
                    // (The last of a line, with all it went up by.)
                    match rose.iter_mut().find(|l| l.key == line.key) {
                        Some(l) => {
                            let by = l.by + line.by;
                            let whole = l.whole || line.whole;
                            let best_now = l.best_now || line.best_now;
                            *l = line;
                            (l.by, l.whole, l.best_now) = (by, whole, best_now);
                        }
                        None => rose.push(line),
                    }
                }
            }
        }
        if held {
            // (What went up on the page was seen there.)
            rose.retain(|r| r.whole);
        }
        let config = config();
        if !unlocked.is_empty() && config.popup && config.achievements {
            show_unlocked(&unlocked, config);
        }
        if !rose.is_empty() && config.popup && config.line_popup {
            show_lines(rose, config);
            tell_of_photos();
        }
    }
}

/// Whether a window of ours is open that a notice would lie on: the page, or
/// a place's details over the game's map.
fn window_open() -> bool {
    board_open_now() || map_page::details_open()
}

/// Waits till it is shut; whether it was open. (The page shows meanwhile
/// what comes.)
fn wait_till_shut() -> bool {
    let mut ticks = 0u32;
    while window_open() {
        std::thread::sleep(Duration::from_millis(100));
        ticks += 1;
        if ticks.is_multiple_of(20) {
            refresh_board();
        }
    }
    ticks > 0
}

/// A notice goes as a window of ours opens.
fn till_a_window() -> Stay {
    if window_open() { Stay::Leave } else { Stay::On }
}

/// How many lines that went up at once show a notice each.
const LINES_AT_ONCE: usize = 3;

/// The notices of lines that went up: the whole ones first, a few at most;
/// a sound only for a whole one.
fn show_lines(mut rose: Vec<checklist::Rose>, config: &Config) {
    rose.sort_by_key(|r| !r.whole);
    let best_now = rose.iter().any(|r| r.best_now);
    for (i, mut r) in rose.into_iter().take(LINES_AT_ONCE).enumerate() {
        r.best_now = best_now && i == 0;
        let sound = r.whole;
        let data = NoticeData {
            notice: Notice::Line(Box::new(r)),
            config: config.clone(),
            done: 0,
            entry: None,
            icon: None,
            platinum: false,
        };
        wait_till_shut();
        notice(data, sound, true, &till_a_window);
    }
}

/// After something is found, once: that there can be photos of it, if none
/// are taken. It stays long enough to be read, without a sound.
fn tell_of_photos() {
    const READ: u32 = 12;
    let c = config();
    if c.photos_told || !photos::can() {
        return;
    }
    wait_till_shut();
    // (Who has them on knows of them.)
    let known = config().own_photos > 0;
    change_config(|c| c.photos_told = true, "photos_told", "on");
    if known {
        return;
    }
    let mut config = config().clone();
    config.seconds = config.seconds.max(READ);
    let data = NoticeData {
        notice: Notice::Photos,
        config,
        done: 0,
        entry: None,
        icon: None,
        platinum: false,
    };
    notice(data, false, true, &till_a_window);
}

/// The notices of achievements unlocked.
fn show_unlocked(unlocked: &[u32], config: &Config) {
    {
        let names = names();
        let all_done = progress().values().filter(|g| g.unlocked()).count();
        let total = config.total as usize;
        // Counted as each came, so the count goes up notice by notice.
        let before = all_done.saturating_sub(unlocked.len());
        let one_by_one = if unlocked.len() > ONE_BY_ONE {
            ONE_BY_ONE - 1
        } else {
            unlocked.len()
        };
        let mut shown = Vec::new();
        for (n, &id) in unlocked[..one_by_one].iter().enumerate() {
            shown.push(NoticeData {
                notice: Notice::One(id),
                config: config.clone(),
                done: before + n + 1,
                entry: names.get(&id).cloned(),
                icon: icons_of(std::iter::once(id)).remove(&id),
                platinum: total > 0 && before + n + 1 == total,
            });
        }
        if one_by_one < unlocked.len() {
            shown.push(NoticeData {
                notice: Notice::Many(unlocked.len() - one_by_one),
                config: config.clone(),
                done: all_done,
                entry: None,
                icon: None,
                platinum: total > 0 && all_done >= total,
            });
        }
        // The sound once, as the first shows (and the platinum one's own).
        for (n, data) in shown.into_iter().enumerate() {
            let sound = n == 0 || data.platinum;
            wait_till_shut();
            notice(data, sound, true, &till_a_window);
        }
    }
}

/// How long a notice takes to slide in, and out.
const NOTICE_IN: Duration = Duration::from_millis(420);
const NOTICE_OUT: Duration = Duration::from_millis(320);

/// Whether a notice stays for its time.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Stay {
    On,
    /// It slides out now.
    Leave,
    /// Another takes its place.
    Gone,
}

/// Shows a notice for its time, with its sound if `sound`: it slides in
/// from its side (if `slide`), holds while `stay` says so, and slides out.
fn notice(data: NoticeData, sound: bool, slide: bool, stay: &dyn Fn() -> Stay) {
    let points = data.entry.as_ref().and_then(|e| e.points);
    let sound = (sound && data.config.sound).then(|| Tone::of(points, data.platinum));
    let seconds = data.config.seconds;
    let heads = if data.platinum { 2 } else { 1 };
    let start = std::time::Instant::now();
    // The card is painted once for the output's height; each frame only
    // puts the light where it is then.
    type Card = (u32, Image, Vec<(usize, f32, f32)>);
    let card: Arc<Mutex<Option<Card>>> = Arc::new(Mutex::new(None));
    let phase = Arc::new(AtomicU64::new(0));
    let painted = Arc::new(AtomicBool::new(false));
    let painter: Painter = {
        let (phase, painted) = (phase.clone(), painted.clone());
        std::sync::Arc::new(move |w, h| {
            let mut card = card.lock().unwrap_or_else(PoisonError::into_inner);
            if card.as_ref().is_none_or(|(at, ..)| *at != h) {
                let image = paint_notice(&data, w, h)?;
                let k = scale(h);
                let own = match &data.notice {
                    Notice::Line(_) | Notice::Photos => f32::from(data.config.line_size) / 100.0,
                    _ => 1.0,
                };
                let (_, radius) = data.config.theme.shape(notice_scale(&data, (w, h)) * own);
                let edge = edge_pixels(image.width, image.height, radius, 7.0 * k);
                *card = Some((h, image, edge));
                painted.store(true, Ordering::Relaxed);
            }
            let (_, image, edge) = card.as_ref()?;
            let mut pixels = image.pixels.clone();
            let at = f32::from_bits(phase.load(Ordering::Relaxed) as u32);
            with_light(&mut pixels, edge, at, heads);
            Some(Image {
                width: image.width,
                height: image.height,
                pixels,
                mask: image.mask.clone(),
                alpha: image.alpha.clone(),
            })
        })
    };
    // A loop of the light takes this long.
    const LOOP: f32 = 1.8;
    let frame = |painter: &Painter| {
        let t = start.elapsed().as_secs_f32() / LOOP;
        phase.store(u64::from(t.rem_euclid(1.0).to_bits()), Ordering::Relaxed);
        host().show_toast(painter.clone());
    };
    // Painting the card takes longer than a frame: it is done out of sight,
    // before the clock starts.
    if slide {
        host().slide_toast(SLIDE_GONE);
    }
    frame(&painter);
    let asked = std::time::Instant::now();
    while !painted.load(Ordering::Relaxed) && asked.elapsed() < Duration::from_millis(500) {
        std::thread::sleep(Duration::from_millis(2));
    }
    if let Some(tone) = sound {
        play_sound(tone);
    }
    // By the clock, not by the count of frames: as fast on a slow frame as
    // on a quick one. A long pause (the game loading) does not skip the move.
    let run = |length: Duration, off: &dyn Fn(f32) -> f32| {
        let (mut at, mut last) = (Duration::ZERO, std::time::Instant::now());
        while at < length {
            let t = at.as_secs_f32() / length.as_secs_f32();
            host().slide_toast((off(t).clamp(0.0, 1.0) * SLIDE_GONE as f32) as u32);
            frame(&painter);
            host().wait_frame();
            at += last.elapsed().min(Duration::from_millis(50));
            last = std::time::Instant::now();
        }
    };
    // In, slowing down; out, speeding up.
    if slide {
        run(NOTICE_IN, &|t| (1.0 - t).powi(3));
    }
    let held = std::time::Instant::now();
    host().slide_toast(0);
    while stay() == Stay::On && held.elapsed() < Duration::from_secs(u64::from(seconds)) {
        frame(&painter);
        host().wait_frame();
    }
    if stay() == Stay::Gone {
        return;
    }
    run(NOTICE_OUT, &|t| t.powi(3));
    host().hide_toast();
    host().slide_toast(0);
}

// ------------------------------------------------------------ the sound

/// The packets of an Ogg stream (of one logical stream), in order.
fn ogg_packets(bytes: &[u8]) -> Option<Vec<Vec<u8>>> {
    let mut packets = Vec::new();
    let mut packet = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let head = bytes.get(at..at + 27)?;
        if &head[..4] != b"OggS" {
            return None;
        }
        let count = usize::from(head[26]);
        let lacing = bytes.get(at + 27..at + 27 + count)?;
        let mut body = at + 27 + count;
        for &len in lacing {
            let len = usize::from(len);
            packet.extend_from_slice(bytes.get(body..body + len)?);
            body += len;
            // A packet ends with a segment shorter than 255 bytes.
            if len < 255 {
                packets.push(std::mem::take(&mut packet));
            }
        }
        at = body;
    }
    Some(packets)
}

/// A 16-bit WAV of `samples` (interleaved, -1 to 1).
fn wav(rate: u32, channels: u16, samples: &[f32]) -> Vec<u8> {
    let data: Vec<u8> = samples
        .iter()
        .flat_map(|v| ((v.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes())
        .collect();
    let mut wav = Vec::with_capacity(44 + data.len());
    wav.extend(b"RIFF");
    wav.extend((36 + data.len() as u32).to_le_bytes());
    wav.extend(b"WAVEfmt ");
    wav.extend(16u32.to_le_bytes());
    wav.extend(1u16.to_le_bytes());
    wav.extend(channels.to_le_bytes());
    wav.extend(rate.to_le_bytes());
    wav.extend((rate * u32::from(channels) * 2).to_le_bytes());
    wav.extend((channels * 2).to_le_bytes());
    wav.extend(16u16.to_le_bytes());
    wav.extend(b"data");
    wav.extend((data.len() as u32).to_le_bytes());
    wav.extend(data);
    wav
}

/// An Ogg Opus file decoded into a 48 kHz WAV, for `PlaySoundW`; empty
/// when it cannot be read.
fn opus_wav(ogg: &[u8]) -> Vec<u8> {
    let decoded = || -> Option<Vec<u8>> {
        let packets = ogg_packets(ogg)?;
        let head = packets.first().filter(|p| p.starts_with(b"OpusHead"))?;
        let channels = usize::from(*head.get(9)?);
        let skip = usize::from(u16::from_le_bytes([*head.get(10)?, *head.get(11)?]));
        if !(1..=2).contains(&channels) {
            return None;
        }
        let mut decoder = larp_opus::Decoder::new(48_000, channels).ok()?;
        let mut pcm = Vec::new();
        let mut frame = vec![0f32; 5760 * channels];
        // After the head and the tags.
        for packet in packets.iter().skip(2) {
            let n = decoder.decode(packet, 5760, &mut frame).ok()?;
            pcm.extend_from_slice(&frame[..n * channels]);
        }
        Some(wav(48_000, channels as u16, pcm.get(skip * channels..)?))
    };
    decoded().unwrap_or_default()
}

/// The notice's sound: a short chime of two bell notes, synthesised from
/// sine partials for VODKA (Ogg Opus, 1.3 s).
fn chime() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| opus_wav(include_bytes!("chime.opus")))
}

/// The last achievement's sound (every one unlocked): a rising arpeggio
/// that rings into a chord, made the same way (Ogg Opus, 3.2 s, as loud as
/// the chime).
fn platinum_chime() -> &'static [u8] {
    static WAV: OnceLock<Vec<u8>> = OnceLock::new();
    WAV.get_or_init(|| opus_wav(include_bytes!("platinum.opus")))
}

// SAFETY (declaration): `PlaySoundW`'s signature as in Windows' `mmsystem.h`.
#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn PlaySoundW(sound: *const u16, module: isize, flags: u32) -> i32;
}

/// Whether `bytes` look like a WAV file small enough to keep in memory.
fn is_wav(bytes: &[u8]) -> bool {
    bytes.len() > 44 && bytes.len() <= 8 << 20 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WAVE"
}

/// A style's sound for `tone` (the chime's: `sound`).
fn style_sound(style: SoundStyle, tone: Tone) -> &'static [u8] {
    macro_rules! kept {
        ($file:literal) => {{
            static WAV: OnceLock<Vec<u8>> = OnceLock::new();
            WAV.get_or_init(|| opus_wav(include_bytes!($file)))
                .as_slice()
        }};
    }
    match (style, tone) {
        (SoundStyle::Chime, tone) => sound(tone == Tone::Platinum),
        (SoundStyle::Xbox, Tone::Normal) => kept!("sounds/xbox-normal.opus"),
        (SoundStyle::Xbox, Tone::Rare) => kept!("sounds/xbox-rare.opus"),
        (SoundStyle::Xbox, Tone::Mythic | Tone::Platinum) => kept!("sounds/xbox-mythic.opus"),
        (SoundStyle::Ps4, _) => kept!("sounds/ps4.opus"),
        (SoundStyle::Ps5, Tone::Platinum) => kept!("sounds/ps5-platinum.opus"),
        (SoundStyle::Ps5, _) => kept!("sounds/ps5.opus"),
        (SoundStyle::Steam, _) => kept!("sounds/steam.opus"),
        (SoundStyle::SteamDeck, _) => kept!("sounds/steam-deck.opus"),
    }
}

/// The notice's sound: the user's own `achievement.wav` (for the last one
/// `achievement-platinum.wav`) if there is one, else the built-in one.
fn sound(platinum: bool) -> &'static [u8] {
    static SOUNDS: [OnceLock<Option<std::borrow::Cow<'static, [u8]>>>; 2] =
        [OnceLock::new(), OnceLock::new()];
    let (file, built_in): (_, fn() -> &'static [u8]) = if platinum {
        (PLATINUM_SOUND_FILE, platinum_chime)
    } else {
        (SOUND_FILE, chime)
    };
    SOUNDS[usize::from(platinum)]
        .get_or_init(|| {
            let Some(path) = path_of(file) else {
                return host().carried(file).map(Into::into);
            };
            let bytes = std::fs::read(&path).ok()?;
            if is_wav(&bytes) {
                tracing::info!(path = %path.display(), "achievements: the user's sound is used");
                Some(bytes.into())
            } else {
                tracing::warn!(path = %path.display(), "achievements: not a WAV file; the chime is used");
                None
            }
        })
        .as_deref()
        .unwrap_or_else(built_in)
}

/// The sound of something found; empty: none.
fn found_sound(of: FoundSound) -> &'static [u8] {
    macro_rules! kept {
        ($file:literal) => {{
            static WAV: OnceLock<Vec<u8>> = OnceLock::new();
            WAV.get_or_init(|| opus_wav(include_bytes!($file)))
                .as_slice()
        }};
    }
    match of {
        FoundSound::Off => &[],
        FoundSound::Cream => kept!("sounds/find-cream.opus"),
        FoundSound::Sparkle => kept!("sounds/find-sparkle.opus"),
        FoundSound::Bubble => kept!("sounds/find-bubble.opus"),
        FoundSound::Neon => kept!("sounds/find-neon.opus"),
        FoundSound::Kalimba => kept!("sounds/find-kalimba.opus"),
        FoundSound::Coins => kept!("sounds/find-coins.opus"),
    }
}

/// When a notice's sound was played last.
static TONED: Mutex<Option<std::time::Instant>> = Mutex::new(None);

fn play_sound(tone: Tone) {
    *TONED.lock().unwrap_or_else(PoisonError::into_inner) = Some(std::time::Instant::now());
    play(style_sound(config().sound_style, tone));
}

/// Plays a WAV as loud as the settings have it, in place of what plays.
fn play(sound: &'static [u8]) {
    #[cfg(windows)]
    const SND_ASYNC: u32 = 0x0001;
    #[cfg(windows)]
    const SND_NODEFAULT: u32 = 0x0002;
    #[cfg(windows)]
    const SND_MEMORY: u32 = 0x0004;
    // (The tests are not to be heard.)
    if !is_wav(sound) || cfg!(test) {
        return;
    }
    // Each sound's copy at each volume is kept (by where the sound is):
    // `PlaySoundW` plays from memory that must stay while it plays.
    static QUIETER: Mutex<Vec<(usize, u8, &'static [u8])>> = Mutex::new(Vec::new());
    let volume = config().volume.clamp(1, 100);
    let whose = sound.as_ptr() as usize;
    let sound = if volume == 100 {
        sound
    } else {
        let mut kept = QUIETER.lock().unwrap_or_else(PoisonError::into_inner);
        match kept.iter().find(|(p, v, _)| *p == whose && *v == volume) {
            Some((.., s)) => s,
            None => {
                let s: &'static [u8] = Vec::leak(at_volume(sound, volume));
                kept.push((whose, volume, s));
                s
            }
        }
    };
    if host().play(sound) {
        return;
    }
    // SAFETY: a WAV in memory that lives as long as the process.
    #[cfg(windows)]
    unsafe {
        PlaySoundW(
            sound.as_ptr().cast(),
            0,
            SND_ASYNC | SND_NODEFAULT | SND_MEMORY,
        )
    };
}

/// A WAV at `volume` percent: its 16-bit PCM samples scaled (others are
/// kept as they are).
fn at_volume(wav: &[u8], volume: u8) -> Vec<u8> {
    let mut out = wav.to_vec();
    let u16_at = |o: usize| u16::from_le_bytes([wav[o], wav[o + 1]]);
    let u32_at = |o: usize| u32::from_le_bytes(wav[o..o + 4].try_into().unwrap_or_default());
    let (mut at, mut pcm16) = (12, false);
    while at + 8 <= wav.len() {
        let (id, size) = (&wav[at..at + 4], u32_at(at + 4) as usize);
        let body = at + 8;
        let end = (body + size).min(wav.len());
        if id == b"fmt " && size >= 16 && body + 16 <= wav.len() {
            pcm16 = u16_at(body) == 1 && u16_at(body + 14) == 16;
        } else if id == b"data" && pcm16 {
            let k = f32::from(volume) / 100.0;
            for sample in out[body..end].chunks_exact_mut(2) {
                let v = i16::from_le_bytes([sample[0], sample[1]]);
                sample.copy_from_slice(&((f32::from(v) * k) as i16).to_le_bytes());
            }
        }
        at = body + size + (size & 1);
    }
    out
}

#[cfg(test)]
pub(crate) mod tests {
    mod own_page;
    mod photos_page;

    use super::*;

    /// As the title sends it (the user and service ids changed).
    const URL: &str = "https://achievements.xboxlive.com/users/xuid(1234)/achievements/00000000-0000-0000-0000-000000000000/update";

    fn u(pairs: &[(u32, u8)]) -> Update {
        pairs.iter().copied().collect()
    }

    #[test]
    fn only_post_to_the_update_endpoint() {
        assert!(is_update("POST", URL));
        assert!(is_update(
            "POST",
            &URL.replace(
                "https://achievements.xboxlive.com",
                "HTTPS://Achievements.XboxLive.com"
            )
        ));
        assert!(is_update("POST", &URL.replace(".com/", ".com:443/")));
        assert!(!is_update("GET", URL));
        assert!(!is_update("post", URL));
        assert!(!is_update("POST", &format!("{URL}?x=1")));
        assert!(!is_update("POST", &URL.replace("/update", "/UPDATE")));
        assert!(!is_update("POST", &URL.replace("https", "http")));
        assert!(!is_update("POST", &URL.replace(".com/", ".com:8443/")));
        assert!(!is_update(
            "POST",
            &URL.replace(
                "achievements.xboxlive.com",
                "achievements.xboxlive.com.evil.example"
            )
        ));
        assert!(!is_update(
            "POST",
            "https://evil.example/achievements.xboxlive.com/users/x/achievements/y/update"
        ));
        assert!(!is_update(
            "POST",
            "https://achievements.xboxlive.com/users//achievements/y/update"
        ));
        assert!(!is_update("POST", ""));
        assert!(!is_update("POST", "https://é"));
    }

    #[test]
    fn the_title_body() {
        let body = br#"{"action":"progressUpdate","serviceConfigId":"00000000-0000-0000-0000-000000000000","titleId":1,"userId":"1234","achievements":[{"id":"3","percentComplete":100}]}"#;
        assert_eq!(parse_update(body), Some(u(&[(3, 100)])));
        assert_eq!(
            parse_update(b"{\"achievements\":[{\"id\":\"3\",\"percentComplete\":100}]}\0"),
            Some(u(&[(3, 100)]))
        );
    }

    #[test]
    fn bad_items_are_skipped_and_percent_clamped() {
        let body = br#"{"achievements":[
            {"id":"x","percentComplete":100},{"id":"-1","percentComplete":100},{"id":"4"},
            {"id":"10","percentComplete":-5},{"id":"5","percentComplete":250},{"id":"6","percentComplete":99.9},
            {"id": 9 ,"percentComplete":1e2},{"id":"8","percentComplete":100},{"id":"8","percentComplete":30},[1],null
        ]}"#;
        assert_eq!(
            parse_update(body),
            Some(u(&[(5, 100), (6, 99), (8, 100), (9, 100)]))
        );
    }

    #[test]
    fn malformed_bodies_are_refused() {
        for body in [
            &br#"{"achievements":[{"id":"1","percentComplete":100}"#[..],
            br#"{"achievements":[{"id":"1","percentComplete":100}]} x"#,
            br#"{"achievements":[{"id":"1","percentComplete":01}]}"#,
            br#"{"other":[{"id":"1","percentComplete":100}]}"#,
            b"{\"achievements\":[\xff]}",
            b"",
        ] {
            assert_eq!(
                parse_update(body),
                None,
                "{}",
                String::from_utf8_lossy(body)
            );
        }
        let deep = format!(
            r#"{{"achievements":[],"x":{}{}}}"#,
            "[".repeat(100),
            "]".repeat(100)
        );
        assert_eq!(parse_update(deep.as_bytes()), None);
    }

    #[test]
    fn the_last_of_gta_vi_is_its_55th() {
        let gta = LAST_AS_REPORTED.0;
        assert_eq!(as_listed(gta, 1000), 55);
        assert_eq!(as_listed(gta, 54), 54);
        assert_eq!(as_listed(1, 1000), 1000);
        let mut kept = Progress::new();
        kept.insert(
            1000,
            Got {
                percent: 100,
                when: 7,
            },
        );
        kept.insert(
            55,
            Got {
                percent: 0,
                when: 0,
            },
        );
        let kept = kept_as_listed(gta, kept);
        assert_eq!(kept.keys().copied().collect::<Vec<_>>(), [55]);
        assert_eq!(kept[&55].when, 7);
    }

    #[test]
    fn merge_keeps_the_maximum_and_the_first_unlock_time() {
        let mut kept = Progress::new();
        assert_eq!(
            merge(&mut kept, &u(&[(1, 40), (2, 100)]), 1000),
            vec![Raised::Progress(1, 40), Raised::Unlocked(2)]
        );
        // A loaded save reports them again: nothing changes, nothing unlocks twice.
        assert_eq!(merge(&mut kept, &u(&[(1, 30), (2, 100)]), 2000), vec![]);
        assert_eq!(
            kept[&2],
            Got {
                percent: 100,
                when: 1000
            }
        );
        assert_eq!(
            merge(&mut kept, &u(&[(1, 100)]), 3000),
            vec![Raised::Unlocked(1)]
        );
        assert_eq!(
            kept[&1],
            Got {
                percent: 100,
                when: 3000
            }
        );
        // 0% is not worth a line.
        assert_eq!(merge(&mut kept, &u(&[(7, 0)]), 4000), vec![]);
    }

    #[test]
    fn file_round_trip_and_hand_edits() {
        let mut kept = Progress::new();
        kept.insert(
            3,
            Got {
                percent: 100,
                when: 1_796_774_400,
            },
        );
        kept.insert(
            12,
            Got {
                percent: 40,
                when: 0,
            },
        );
        let text = format_file(&kept);
        assert!(text.starts_with('#'));
        assert!(text.ends_with("3\t100\t1796774400\n12\t40\t0\n"));
        assert_eq!(parse_file(&text), Some((kept, 0)));
        // #3313's two columns, hand edits, junk.
        let edited = "\u{FEFF}# x\r\n3 50\r\n\njunk\n3\t100\n4\n5  300 7\n6\t-1\n7 1 2 3\n";
        let (got, skipped) = parse_file(edited).unwrap();
        assert_eq!(skipped, 4);
        assert_eq!(
            got[&3],
            Got {
                percent: 100,
                when: 0
            }
        );
        assert_eq!(
            got[&5],
            Got {
                percent: 100,
                when: 7
            }
        );
        assert_eq!(parse_file("junk\nmore junk\n"), None);
        assert_eq!(parse_file(""), Some((Progress::new(), 0)));
    }

    #[test]
    fn file_write_and_read() {
        let dir = std::env::temp_dir().join(format!("vodka-achievements-{}", std::process::id()));
        let path = dir.join("sub").join(FILE);
        let read_file = |path: &Path| progress_in(std::fs::read(path), FILE);
        assert_eq!(read_file(&path).unwrap(), Progress::new());
        let mut kept = Progress::new();
        kept.insert(
            1,
            Got {
                percent: 100,
                when: 5,
            },
        );
        write_whole(&path, &format_file(&kept)).unwrap();
        assert_eq!(read_file(&path).unwrap(), kept);
        assert_eq!(
            std::fs::read_dir(path.parent().unwrap()).unwrap().count(),
            1
        );
        let mut bytes = vec![0xFF, 0xFE];
        bytes.extend("3\t100\r\n".encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(&path, &bytes).unwrap();
        assert_eq!(read_file(&path).unwrap()[&3].percent, 100);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn settings_brought_over_keep_their_values() {
        let old = "; old words\r\ntotal = 55\r\npopup_position=bottom\r\nkey = F9 \r\nlist_scale = 120\r\n";
        let new = settings_of(old);
        let (c, bad) = parse_config(&new);
        assert!(bad.is_empty() && !new.contains("old words"), "{new}");
        assert_eq!((c.total, c.list_scale, c.key), (55, 120, Some(0x78)));
        assert_eq!(new.lines().count(), config_text().lines().count());
        assert!(CONFIG_TEXT.contains(CONFIG_FILES) && CONFIG_TEXT.contains(CONFIG_SOUND));
    }

    #[test]
    fn the_minimap_goes_with_the_map_unless_set() {
        let of = |text: &str| {
            let (c, bad) = parse_config(text);
            assert!(bad.is_empty(), "{bad:?}");
            c
        };
        // By itself, of a file without it too: with the game's map.
        for (maps, on) in [("both", true), ("game", true), ("mod", false)] {
            let set = format!("places_on = {maps}\n");
            assert_eq!(of(&set).on_minimap(), on, "{maps}");
            assert_eq!(
                of(&format!("{set}minimap_places = auto\n")).on_minimap(),
                on
            );
            // As the player set it: whatever the map.
            for (word, on) in [("on", true), ("off", false)] {
                let c = of(&format!("{set}minimap_places = {word}\n"));
                assert_eq!(c.on_minimap(), on, "{maps} {word}");
            }
            // The switch: the other way, then with the map again.
            let mut c = of(&set);
            c.minimap = c.minimap_switched();
            assert_eq!((c.minimap, c.on_minimap()), (Some(!on), !on));
            c.minimap = c.minimap_switched();
            assert_eq!((c.minimap, c.on_minimap()), (None, on));
        }
        assert!(of("").on_minimap() && of(&config_text()).on_minimap());
        assert_eq!(parse_config("minimap_places = x").1.len(), 1);
        // The compass's goes the same way, on its own.
        let mut c = of("minimap_places = off\n");
        assert!(c.on_compass() && of(&config_text()).on_compass());
        assert!(!of("places_on = mod").on_compass());
        c.compass = c.compass_switched();
        assert_eq!((c.compass, c.on_compass()), (Some(false), false));
        c.compass = c.compass_switched();
        assert_eq!(c.compass, None);
        assert!(!of("compass_places = off").on_compass());
        assert_eq!(parse_config("compass_places = x").1.len(), 1);
    }

    #[test]
    fn the_places_are_kept_in_the_settings() {
        let (c, bad) = parse_config(
            "notice_place = 812, 40\nlist_place = 0,1000\nguide_place = auto\n\
             summary_place = 1001, 5\nnearby_place = x\n",
        );
        assert_eq!(c.notice_at, Some((812, 40)));
        assert_eq!(c.list_at, Some((0, 1000)));
        assert_eq!((c.guide_at, c.summary_at, c.nearby_at), (None, None, None));
        assert_eq!(bad, vec!["summary_place = 1001, 5", "nearby_place = x"]);
        // Written and read again.
        let mut text = config_text();
        for (e, at) in [
            (Element::Notice, Some((812, 40))),
            (Element::Nearby, Some((1000, 333))),
            (Element::Summary, None),
            (Element::Guide, Some((500, 0))),
            (Element::List, Some((25, 1000))),
        ] {
            text = with_setting(&text, e.key(), &place_text(at));
            let (c, bad) = parse_config(&text);
            assert!(bad.is_empty(), "{bad:?}");
            assert_eq!(e.spot(&c), at, "{e:?}");
        }
        assert_eq!(place_text(None), "auto");
        assert_eq!(place_setting("Auto"), Some(None));
        assert_eq!(place_setting("1000,0"), Some(Some((1000, 0))));
        assert_eq!(place_setting("12"), None);
        // Every element has its own key and name.
        for e in Element::ALL {
            assert_eq!(
                Element::ALL.iter().filter(|o| o.key() == e.key()).count(),
                1
            );
            for lang in Lang::ALL {
                assert!(!e.label(lang).is_empty());
            }
        }
    }

    #[test]
    fn the_places_stay_on_the_screen() {
        let (game, notice) = ((1920, 1080), (620, 130));
        assert_eq!(spot_place((0, 0), notice, game), (0, 0));
        assert_eq!(spot_place((500, 500), notice, game), (960, 540));
        assert_eq!(spot_place((1000, 1000), notice, game), (1300, 950));
        assert_eq!(spot_place((900, 990), notice, game), (1300, 950));
        // Larger than the game: at its top left.
        assert_eq!(spot_place((700, 700), (3000, 2000), game), (0, 0));
        // A spot and back; at the right or bottom edge it keeps to it.
        assert_eq!(spot_at((960.0, 540.0), notice, game), (500, 500));
        assert_eq!(spot_at((1300.0, 950.0), notice, game), (1000, 1000));
        assert_eq!(spot_at((-4.0, 0.0), notice, game), (0, 0));
        assert_eq!(
            spot_place(spot_at((1300.0, 0.0), notice, game), (300, 80), game),
            (1620, 0)
        );
        for x in [0.0, 1.0, 333.0, 959.0, 1299.0] {
            let (sx, _) = spot_at((x, 10.0), notice, game);
            let back = spot_place((sx, 0), notice, game).0 as f32;
            assert!((back - x).abs() <= 1.0, "{x} {back}");
        }
        // Where the host has always put them, without a spot of the player's.
        let c = Config::default();
        let inset = 28;
        assert_eq!(
            auto_place(Element::Notice, &c, notice, game),
            (1920 - 620 - inset, 140)
        );
        let bottom_left = Config {
            position: 5,
            ..Config::default()
        };
        assert_eq!(
            auto_place(Element::Notice, &bottom_left, notice, game),
            (inset, 1080 - 130 - 274)
        );
        // The arrow under the game's compass (its top 7% or so), not on it.
        assert_eq!(auto_place(Element::Guide, &c, (100, 40), game), (910, 108));
        assert!(guide_top_inset(1080) as f32 / 1080.0 > 0.07);
        assert_eq!(guide_top_inset(2160), 216);
        assert_eq!(guide_top_inset(720), 72);
        assert_eq!(
            auto_place(Element::Summary, &c, (560, 360), game),
            (680, 360)
        );
        assert_eq!(
            auto_place(Element::Nearby, &c, (380, 200), game),
            (1504, 324)
        );
        assert_eq!(auto_place(Element::List, &c, (1240, 1010), game), (340, 35));
    }

    /// Where the settings put them they are on nothing the game has there
    /// (as read of it on 30 December 2026), nor on each other.
    #[test]
    fn nothing_is_over_the_games_own_or_each_other() {
        let (w, h) = (1920u32, 1080u32);
        let on = |a: [u32; 4], b: [u32; 4]| {
            a[0].max(b[0]) < a[2].min(b[2]) && a[1].max(b[1]) < a[3].min(b[3])
        };
        let games = [
            ("compass", [560, 0, 1360, 104]),
            ("bars", [30, 20, 285, 132]),
            ("money", [1640, 20, 1900, 132]),
            ("minimap", [32, 820, 450, 1052]),
            ("subtitles", [400, 905, 1520, 1060]),
            ("buttons", [1660, 905, 1920, 1060]),
        ];
        for theme in NoticeTheme::ALL {
            for position in 0..6 {
                let c = Config {
                    theme,
                    position,
                    ..Config::default()
                };
                let mut all = Vec::new();
                for e in [Element::Notice, Element::Nearby, Element::Guide] {
                    let (cv, _) = sample_of(e, &c, (w, h)).unwrap();
                    let (mut x, mut y) = auto_place(e, &c, (cv.w, cv.h), (w, h));
                    if e == Element::Guide && position == 1 {
                        // (The host has it under the notice.)
                        (x, y) = (
                            x,
                            y + 14 + all.first().map_or(0, |n: &(_, [u32; 4])| n.1[3] - n.1[1]),
                        );
                    }
                    all.push((e, [x, y, x + cv.w, y + cv.h]));
                }
                for (i, a) in all.iter().enumerate() {
                    for g in &games {
                        assert!(!on(a.1, g.1), "{theme:?} {position} {a:?} {g:?}");
                    }
                    for b in &all[i + 1..] {
                        assert!(!on(a.1, b.1), "{theme:?} {position} {a:?} {b:?}");
                    }
                }
            }
        }
        // At the top it is close under what the game has there: the signs of
        // its compass go down to 74, the distance under them to 104.
        for compass in [0, 1, 2, u8::MAX] {
            for goal in [false, true] {
                let top = free_from(compass, goal).unwrap_or(108.0);
                let shows = compass == 1 || compass == 2 && goal || compass > 2;
                let low = match (shows, goal || compass > 2) {
                    (false, _) => 0.0,
                    (true, false) => 74.0,
                    (true, true) => 104.0,
                };
                assert!(top > low && top < low + 41.0, "{compass} {goal}");
            }
        }
        // On the game's map a notice is in the middle, under its bar.
        for anchor in 0..6 {
            let (x, y) = notice_at((560, 100), (w, h), anchor, true);
            assert!(x == 680 && (y == 108 || y + 100 == h - 190));
        }
    }

    #[test]
    fn the_places_keep_to_the_edges_and_the_middle() {
        // Within 12 of an edge, the middle or where the settings put it.
        assert_eq!(
            snap_along(7.0, 100.0, 1920.0, 500.0, 12.0),
            (0.0, Some(0.0))
        );
        assert_eq!(
            snap_along(1811.0, 100.0, 1920.0, 500.0, 12.0),
            (1820.0, Some(1920.0))
        );
        assert_eq!(
            snap_along(915.0, 100.0, 1920.0, 500.0, 12.0),
            (910.0, Some(960.0))
        );
        assert_eq!(
            snap_along(489.0, 100.0, 1920.0, 500.0, 12.0),
            (500.0, Some(500.0))
        );
        assert_eq!(snap_along(700.0, 100.0, 1920.0, 500.0, 12.0), (700.0, None));
        // Off the screen it is kept on it, at the edge.
        assert_eq!(
            snap_along(-300.0, 100.0, 1920.0, 500.0, 0.0),
            (0.0, Some(0.0))
        );
        assert_eq!(
            snap_along(5000.0, 100.0, 1920.0, 500.0, 0.0),
            (1820.0, Some(1920.0))
        );
        // The nearest of two.
        assert_eq!(
            snap_along(903.0, 100.0, 1920.0, 900.0, 12.0),
            (900.0, Some(900.0))
        );
    }

    /// The editor frames each element in its own shape, and shows it (and
    /// fades the others) in that shape, not in the rectangle around it.
    #[test]
    fn the_places_editor_keeps_to_each_shape() {
        let c = Config::default();
        let k = scale(1080);
        // The arrow is a pill: its frame too, a little further out.
        let (pill, r) = guide::sample(&c, 1080).unwrap();
        assert_eq!(r, pill.h as f32 / 2.0);
        let rect = [100.0, 100.0, 100.0 + pill.w as f32, 100.0 + pill.h as f32];
        let (ring, ring_r) = grown_shape((rect, r), 4.0 * k);
        assert_eq!(ring_r, (ring[3] - ring[1]) / 2.0);
        // The cards keep their own corners (and none rounder than a pill).
        for (e, want) in [
            (Element::Summary, 16.0 * k),
            (Element::Nearby, 16.0 * k),
            (Element::Notice, c.theme.shape(k).1),
        ] {
            let (pic, r) = sample_of(e, &c, (1920, 1080)).unwrap();
            assert_eq!(r, want, "{e:?}");
            let rect = [0.0, 0.0, pic.w as f32, pic.h as f32];
            assert_eq!(grown_shape((rect, r), 5.0).1, r + 5.0, "{e:?}");
        }
        assert_eq!(grown_shape(([0.0, 0.0, 100.0, 20.0], 50.0), 2.0).1, 12.0);
        // Shown in its shape: the middle and the edges, not the corners.
        let (w, h) = (200, 60);
        let mut alpha = vec![0u8; w * h];
        fill_shape(
            &mut alpha,
            (200, 60),
            ([10.0, 10.0, 190.0, 50.0], 20.0),
            255,
        );
        let at = |alpha: &[u8], x: usize, y: usize| alpha[y * w + x];
        assert_eq!(at(&alpha, 100, 30), 255);
        assert_eq!(at(&alpha, 100, 10), 255);
        assert_eq!(at(&alpha, 10, 30), 255);
        assert_eq!(at(&alpha, 11, 11), 0);
        assert_eq!(at(&alpha, 188, 48), 0);
        assert_eq!(at(&alpha, 5, 30), 0);
        // Square corners where it has none.
        fill_shape(&mut alpha, (200, 60), ([0.0, 0.0, 4.0, 4.0], 0.0), 7);
        assert_eq!(at(&alpha, 0, 0), 7);
        assert_eq!(at(&alpha, 3, 3), 7);
        assert_eq!(at(&alpha, 4, 4), 0);
    }

    /// The editor of the places, painted at 1920x1080 and used with the pad
    /// and the mouse (one test: they share what was painted last).
    #[test]
    fn the_places_editor_is_painted_and_used() {
        // (Its samples have what the map has chosen.)
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        use crate::welcome::Spot;
        let (got, names, mut config) = sample();
        config.lang = Lang::Pl;
        let welcome = Welcome {
            spot: Spot::Arrange,
            again: false,
        };
        let fresh = Arrange {
            chosen: Element::Notice,
            moved: None,
            grab: None,
            dragged: false,
            snap: (None, None),
            picked: false,
            from: ArrangeFrom::Welcome(welcome),
        };
        let mut d = data_for(
            &got,
            &config,
            &names,
            Hidden::Folded,
            0,
            Device::Xbox,
            BTreeMap::new(),
        );
        d.arrange = Some(fresh);
        // Painted from what is kept (the samples, all but the chosen one)
        // as painted anew: with one moved, too.
        let moved = |at: (f32, f32)| Arrange {
            chosen: Element::Guide,
            moved: Some(at),
            ..fresh
        };
        let paint = |a: &Arrange| paint_arrange(&d, a, 1920, 1080).unwrap();
        forget_arranged();
        let anew = paint(&moved((310.0, 260.0)));
        forget_arranged();
        paint(&moved((300.0, 200.0)));
        let kept = paint(&moved((310.0, 260.0)));
        assert!(kept.pixels == anew.pixels && kept.mask == anew.mask);
        forget_arranged();
        let anew = paint(&fresh);
        let image = paint(&fresh);
        assert!(image.pixels == anew.pixels && image.mask == anew.mask);
        assert_eq!((image.width, image.height), (1920, 1080));
        let mask = image.mask.as_ref().unwrap();
        let (at, bar, buttons) = {
            let spots = ARRANGE_SPOTS.lock().unwrap();
            (spots.at.clone(), spots.bar.unwrap(), spots.buttons.clone())
        };
        // All of them, wholly on the screen, the chosen one painted last.
        assert_eq!(at.len(), Element::ALL.len());
        assert_eq!(at.last().unwrap().0, Element::Notice);
        for &(e, [x0, y0, x1, y1]) in &at {
            assert!(
                x0 >= 0.0 && y0 >= 0.0 && x1 <= 1920.0 && y1 <= 1080.0,
                "{e:?}"
            );
            // Painted where it is.
            let (cx, cy) = (((x0 + x1) / 2.0) as usize, ((y0 + y1) / 2.0) as usize);
            assert!(mask[cy * 1920 + cx], "{e:?}");
        }
        // The game shows (dimmed) where nothing is; the bar is clear of all
        // but the list, and has its two buttons.
        assert!(!mask[1079 * 1920 + 5]);
        for &(e, [x0, y0, x1, y1]) in at.iter().filter(|(e, _)| *e != Element::List) {
            let apart = x1 <= bar[0] || x0 >= bar[2] || y1 <= bar[1] || y0 >= bar[3];
            assert!(apart, "{e:?} under the bar");
        }
        assert_eq!(buttons.len(), 2);
        // The bar at the bottom, and none chosen yet: none faded.
        assert!(bar[1] > 540.0, "{bar:?}");
        assert!(image.alpha.is_none());
        // One chosen: it shows wholly, the others faded, the bar wholly.
        let picked = Arrange {
            chosen: Element::Nearby,
            picked: true,
            ..fresh
        };
        let image = paint(&picked);
        let alpha = image.alpha.as_ref().unwrap();
        let middle = |[x0, y0, x1, y1]: [f32; 4]| {
            ((y0 + y1) / 2.0) as usize * 1920 + ((x0 + x1) / 2.0) as usize
        };
        for &(e, rect) in &at {
            let want = if e == Element::Nearby {
                255
            } else {
                ARRANGE_FADED
            };
            // (The list's middle is under the bar.)
            let rect = if e == Element::List {
                [rect[0], rect[1], rect[2], rect[1] + 200.0]
            } else {
                rect
            };
            assert_eq!(alpha[middle(rect)], want, "{e:?}");
        }
        assert_eq!(alpha[middle(bar)], 255);
        // One put at the bottom in the middle: the bar goes over it, clear of
        // it.
        let summary = at.iter().find(|(e, _)| *e == Element::Summary).unwrap().1;
        let (sw, sh) = (summary[2] - summary[0], summary[3] - summary[1]);
        let low: Vec<(Element, [f32; 4])> = (at.iter())
            .map(|&(e, r)| match e {
                Element::Summary => (
                    e,
                    [
                        (1920.0 - sw) / 2.0,
                        1080.0 - sh,
                        (1920.0 + sw) / 2.0,
                        1080.0,
                    ],
                ),
                _ => (e, r),
            })
            .collect();
        let mut cv = paint::Canvas::new(1920, 1080).unwrap();
        let k = scale(1080).min(1.25);
        let (up, _) = arrange_bar(&mut cv, &d, &low, None, k).unwrap();
        assert!(up[3] < 1080.0 - sh, "{up:?}");
        for &(e, [x0, y0, x1, y1]) in low.iter().filter(|(e, _)| *e != Element::List) {
            let apart = x1 <= up[0] || x0 >= up[2] || y1 <= up[1] || y0 >= up[3];
            assert!(apart, "{e:?} under the bar");
        }

        // The pad: the shoulders choose (the first, then round), the d-pad
        // moves (held, the faster), kept on the screen.
        let mut b = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        b.arrange = Some(fresh);
        arrange_input(&mut b, NAV_FILTER, NAV_FILTER, 1);
        let a = b.arrange.unwrap();
        assert_eq!((a.chosen, a.picked), (Element::Notice, true));
        arrange_input(&mut b, NAV_FILTER, NAV_FILTER, 1);
        assert_eq!(b.arrange.unwrap().chosen, Element::Nearby);
        arrange_input(&mut b, NAV_FILTER_BACK, NAV_FILTER_BACK, 1);
        arrange_input(&mut b, NAV_FILTER_BACK, NAV_FILTER_BACK, 1);
        assert_eq!(b.arrange.unwrap().chosen, Element::List);
        arrange_input(&mut b, NAV_FILTER, NAV_FILTER, 1);
        let notice = at.iter().find(|(e, _)| *e == Element::Notice).unwrap().1;
        arrange_input(&mut b, NAV_LEFT, NAV_LEFT, 1);
        assert_eq!(
            b.arrange.unwrap().moved,
            Some((notice[0] - 10.0, notice[1]))
        );
        arrange_input(&mut b, NAV_DOWN, 0, 4);
        assert_eq!(
            b.arrange.unwrap().moved,
            Some((notice[0] - 10.0, notice[1] + 40.0))
        );
        arrange_input(&mut b, NAV_UP, 0, 25);
        assert_eq!(b.arrange.unwrap().moved, Some((notice[0] - 10.0, 0.0)));
        // (Not kept: the test's settings are everyone's.)
        b.arrange.as_mut().unwrap().moved = None;
        // B leaves, back to the welcome window.
        b.welcome = None;
        arrange_input(&mut b, NAV_BACK, NAV_BACK, 1);
        assert!(b.arrange.is_none() && !arranging());
        assert_eq!(b.welcome, Some(welcome));
        // A and Start too.
        for button in [NAV_CONFIRM, NAV_MENU] {
            b.arrange = Some(fresh);
            arrange_input(&mut b, button, button, 1);
            assert!(b.arrange.is_none());
        }

        // The mouse: pressed on one, it is taken and follows, keeping to the
        // middle near it.
        b.arrange = Some(fresh);
        let nearby = at.iter().find(|(e, _)| *e == Element::Nearby).unwrap().1;
        let (px, py) = (nearby[0] + 20.0, nearby[1] + 20.0);
        assert!(arrange_pointer(&mut b, px / 1920.0, py / 1080.0, true));
        let a = b.arrange.unwrap();
        assert_eq!((a.chosen, a.grab), (Element::Nearby, Some((20.0, 20.0))));
        assert!(a.picked);
        // Only pressed, or with a hand's tremble: not moved, so letting go
        // gives it no place of its own.
        assert_eq!(a.moved, None);
        assert!(!arrange_pointer(
            &mut b,
            (px + 2.0) / 1920.0,
            (py - 2.0) / 1080.0,
            false
        ));
        let mut a = b.arrange.unwrap();
        assert_eq!((a.moved, a.dragged), (None, false));
        keep_moved(&mut a);
        assert_eq!(a.moved, None);
        let wide = nearby[2] - nearby[0];
        let middle = (1920.0 - wide) / 2.0;
        let (mx, my) = (middle + 20.0 + 5.0, 600.0);
        assert!(arrange_pointer(&mut b, mx / 1920.0, my / 1080.0, false));
        let a = b.arrange.unwrap();
        assert_eq!(a.moved, Some((middle, 580.0)));
        assert_eq!(a.snap, (Some(960.0), None));
        // Done, on the bar.
        let mut a = a;
        (a.grab, a.moved) = (None, None);
        b.arrange = Some(a);
        let done = buttons
            .iter()
            .find(|(w, _)| *w == ArrangeButton::Done)
            .unwrap()
            .1;
        let (dx, dy) = ((done[0] + done[2]) / 2.0, (done[1] + done[3]) / 2.0);
        assert!(arrange_pointer(&mut b, dx / 1920.0, dy / 1080.0, true));
        assert!(b.arrange.is_none());
    }

    #[test]
    fn settings_and_names() {
        let (c, bad) = parse_config(&config_text());
        assert_eq!(c, Config::default());
        assert!(bad.is_empty(), "{bad:?}");
        let (c, bad) = parse_config(
            "total = 55\nlanguage = PL\npopup = off\nsound=0 ; quiet\npopup_seconds = 99\nkey = F3\n\
             popup_position = bottom\naccent = #ff8800\npad_button = off\nreveal_key = off\nwhat = 1\n\
             popup_theme = PlayStation\n",
        );
        assert_eq!(c.total, 55);
        assert_eq!(c.lang, Lang::Pl);
        assert!(!c.popup && !c.sound && c.pad_open == PadOpen::Off);
        assert_eq!(c.seconds, 6);
        assert_eq!(parse_config("volume = 40%").0.volume, 40);
        assert_eq!(parse_config("volume = 0").1, vec!["volume = 0"]);
        assert_eq!(c.key, Some(0x72));
        assert_eq!(c.position, 2);
        assert_eq!(c.accent, [0xff, 0x88, 0x00]);
        assert_eq!(c.theme, NoticeTheme::PlayStation);
        assert_eq!(
            parse_config("popup_theme = ps").0.theme,
            NoticeTheme::PlayStation
        );
        assert_eq!(
            parse_config("popup_theme = what").1,
            vec!["popup_theme = what"]
        );
        assert_eq!(c.reveal_key, None);
        assert_eq!(bad, vec!["popup_seconds = 99", "what = 1"]);
        assert_eq!(parse_config("key = off").0.key, None);
        assert_eq!(parse_config("language = auto").0.lang, game_lang());
        assert_eq!(lang_of("pl-PL"), Lang::Pl);
        assert_eq!(lang_of("en-US"), Lang::En);
        assert_eq!(lang_of("de-DE"), Lang::De);
        assert_eq!(lang_of("pt-BR"), Lang::Pt);
        assert_eq!(lang_of("es-MX"), Lang::Es);
        assert_eq!(lang_of("zh-CN"), Lang::ZhHans);
        assert_eq!(lang_of("zh-TW"), Lang::ZhHant);
        assert_eq!(lang_of("zh-Hant-HK"), Lang::ZhHant);
        assert_eq!(lang_of("nl-NL"), Lang::En);
        assert_eq!(parse_config("language = zh-Hant").0.lang, Lang::ZhHant);
        assert_eq!(parse_config("language = ko").0.lang, Lang::Ko);
        assert_eq!(
            parse_config("language = windows").0.lang_from,
            LangFrom::Windows
        );
        assert_eq!(parse_config("language = ko").0.lang_from, LangFrom::Chosen);
        assert_eq!(parse_config("popup_position = top-left").0.position, 4);
        assert_eq!(parse_config("popup_position = bottom-left").0.position, 5);
        assert_eq!(parse_config("list_side = right").0.list_side, 2);
        assert_eq!(parse_config("list_scale = 200").0.list_scale, 100);
        let (base, look) = parse_theme("base = minimal\naccent = #ff0000 ; red\npage = #010203\n");
        assert_eq!(base, NoticeTheme::Minimal);
        assert_eq!(look.accent, Some([0xff, 0, 0]));
        assert_eq!(look.page, [1, 2, 3]);
        assert_eq!(look.card, MINIMAL_LOOK.card);
        let (c, bad) = parse_config(
            "custom_layout = xbox\npopup_theme = custom\ncustom_accent = #FF5CA8\n\
             custom_background = plum\ncustom_effect = glow\ncustom_list = off\n",
        );
        assert!(bad.is_empty(), "{bad:?}");
        assert!(c.custom && c.theme == NoticeTheme::Xbox);
        assert_eq!((c.custom_background, c.custom_effect), (3, 2));
        assert!(!c.custom_list);
        assert_eq!(look_of(&c).accent, Some([0xff, 0x5c, 0xa8]));
        assert_eq!(list_look_of(&c), OWN_LOOK);
        assert!(!parse_config("popup_theme = own").0.custom);
        for lang in Lang::ALL {
            assert_eq!(lang_named(lang.code()), Some(lang));
        }

        let names = parse_names(
            "# x\n12=Pierwsza\n 3 = Trzecia | Zrób trzecią rzecz. | 20 \n7=Tajna|Opis|ukryte|5|/100\nbad\n5=\n9= | Sam opis\n",
        );
        assert_eq!(names.len(), 4);
        assert_eq!(
            names[&12],
            Entry {
                name: "Pierwsza".into(),
                ..Entry::default()
            }
        );
        assert_eq!(
            names[&3],
            Entry {
                name: "Trzecia".into(),
                detail: "Zrób trzecią rzecz.".into(),
                points: Some(20),
                secret: false,
                goal: None,
            }
        );
        assert_eq!(
            names[&7],
            Entry {
                name: "Tajna".into(),
                detail: "Opis".into(),
                points: Some(5),
                secret: true,
                goal: Some(100),
            }
        );
        assert_eq!(names[&9].detail, "Sam opis");
        assert_eq!(progress_text(59, Some(100)), "59/100");
        assert_eq!(progress_text(12, Some(8)), "1/8");
        assert_eq!(progress_text(59, Some(250)), "~148/250");
        assert_eq!(progress_text(59, None), "59%");
    }

    #[test]
    fn counts_dates_and_words() {
        assert_eq!(count_text(12, 55), "12/55 (22%)");
        assert_eq!(count_text(199, 200), "199/200 (99%)");
        assert_eq!(count_text(55, 55), "55/55 (100%)");
        assert_eq!(count_text(0, 55), "0/55 (0%)");
        assert_eq!(count_text(3, 0), "3");
        assert_eq!(when_text(1_796_774_400, 0, Lang::Pl), "9 gru 2026, 00:00");
        assert_eq!(
            when_text(1_796_774_400 + 3 * 3600 + 7 * 60, 3600, Lang::Pl),
            "9 gru 2026, 04:07"
        );
        assert_eq!(
            when_text(1_796_774_400, -3600, Lang::En),
            "8 Dec 2026, 23:00"
        );
        assert_eq!(civil_from_days(days_from_civil(2024, 2, 29)), (2024, 2, 29));
        assert_eq!(stamp_time("20261209-000107"), Some(1_796_774_400 + 67));
        assert_eq!(stamp_at(1_796_774_400 + 67), "20261209-000107");
        assert_eq!(stamp_time("2026"), None);
        assert_eq!(credited(Lang::Pl, 1), "Zaliczono 1 osiągnięcie!");
        assert_eq!(credited(Lang::Pl, 3), "Zaliczono 3 osiągnięcia!");
        assert_eq!(credited(Lang::Pl, 12), "Zaliczono 12 osiągnięć!");
        assert_eq!(credited(Lang::Pl, 22), "Zaliczono 22 osiągnięcia!");
        assert_eq!(credited(Lang::Ru, 21), "Засчитано 21 достижение!");
        assert_eq!(credited(Lang::Ru, 12), "Засчитано 12 достижений!");
        assert_eq!(when_text(1_796_774_400, 0, Lang::Ja), "2026年12月9日 00:00");
        assert_eq!(when_text(1_796_774_400, 0, Lang::De), "9. Dez. 2026, 00:00");
        assert_eq!(folded("Pánico São Ñandú"), "panico sao nandu");
    }

    fn sample() -> (Progress, BTreeMap<u32, Entry>, Config) {
        let mut got = Progress::new();
        got.insert(
            1,
            Got {
                percent: 100,
                when: 100,
            },
        );
        got.insert(
            19,
            Got {
                percent: 100,
                when: 200,
            },
        );
        got.insert(
            34,
            Got {
                percent: 59,
                when: 0,
            },
        );
        got.insert(
            8,
            Got {
                percent: 20,
                when: 0,
            },
        );
        let names = parse_names(
            "1=Raj | Opis | 5\n8=Tajne w toku | x | secret\n40=Zwykła\n41=Tajna | y | secret\n42=Druga tajna | z | secret\n",
        );
        let config = Config {
            total: 55,
            lang: Lang::Pl,
            ..Config::default()
        };
        (got, names, config)
    }

    fn names_of(items: &[Item]) -> Vec<String> {
        items
            .iter()
            .map(|i| match i {
                Item::Heading(s, n) => format!("{s:?} {n}"),
                Item::One { id, .. } => format!("{id}"),
                Item::Fold(n, false) => format!("fold {n}"),
                Item::Fold(n, true) => format!("unfold {n}"),
                Item::Masked { .. } => "?".into(),
                Item::Unnamed(n) => format!("rest {n}"),
                Item::Nothing => "nothing".into(),
                Item::NoMatch => "no match".into(),
                Item::Reading(r) => format!("{r:?}"),
                Item::Unfold(open) => format!("all {open}"),
                Item::Aim(a) => format!("aim {}", a.goal.line.key),
                Item::View(simple) => format!("view {simple}"),
                Item::Order(near) => format!("order {near}"),
                Item::Trip(row) => format!("trip {row:?}"),
                Item::AimHead(open) => format!("aims {open}"),
                Item::NearHead(open) => format!("nearby {open}"),
                Item::Near(n) => format!("near {}", n.place),
                Item::NearNone(m) => format!("near none {m}"),
                Item::Part { done, n, .. } => format!("{done}/{n}"),
                Item::Goal(g) => g.line.key.into(),
                Item::Count(g) => format!("{} {}", g.line.key, g.have),
                Item::Map(row) => format!("map {row:?}"),
                Item::Dots { have, all, .. } => format!("dots {have}/{all}"),
                Item::StatGroup(g) => format!("stats {}", g.key),
                Item::AlbumSection(s) => format!("album {}", s.key),
                Item::Tiles(t) => t.ident(),
                Item::Stat(st) => format!("stat {} {}", st.key, st.value),
                Item::Head(h) => format!("# {}/{}", h.done, h.n()),
                Item::Every(h) => format!("* {}/{}", h.done, h.n()),
                Item::Step(s) if s.veiled => format!("{} ?", s.n),
                Item::Step(s) => format!("{} {} {:?}", s.n, s.step.name(Lang::En), s.had),
            })
            .collect()
    }

    #[test]
    fn items_are_in_order_and_hidden_ones_folded() {
        let (got, names, config) = sample();
        let start = [
            "Unlocked 2",
            "19",
            "1",
            "Locked 50",
            "34",
            "40",
            "rest 48",
            "Hidden 3",
        ];
        let with = |more: &[&str]| -> Vec<String> {
            start.iter().chain(more).map(|s| s.to_string()).collect()
        };
        // Newest unlock first; locked: in progress, then named, then the rest;
        // the secret ones (8 in progress too) folded, masked or shown.
        assert_eq!(
            names_of(&items(&got, &config, &names, &Hidden::Folded)),
            with(&["fold 3"])
        );
        assert_eq!(
            names_of(&items(&got, &config, &names, &masked())),
            with(&["unfold 3", "?", "?", "?"])
        );
        assert_eq!(
            names_of(&items(&got, &config, &names, &all_shown(&names))),
            with(&["unfold 3", "8", "41", "42"])
        );
        assert_eq!(
            names_of(&items(
                &Progress::new(),
                &Config::default(),
                &BTreeMap::new(),
                &Hidden::Folded
            )),
            ["Unlocked 0", "nothing"]
        );
    }

    #[test]
    fn filters_and_the_search_narrow_the_list() {
        let (got, names, config) = sample();
        let all = |hidden: Hidden| items(&got, &config, &names, &hidden);
        let unlocked = narrowed(all(Hidden::Folded), Filter::Unlocked, "");
        assert_eq!(names_of(&unlocked), ["Unlocked 2", "19", "1"]);
        let locked = names_of(&narrowed(all(Hidden::Folded), Filter::Locked, ""));
        assert_eq!(locked[0], "Locked 50");
        assert!(locked.iter().any(|l| l.starts_with("Hidden")));
        assert!(!locked.iter().any(|l| l.starts_with("Unlocked")));
        // Without the marks, in any case; the headings count what is left.
        assert_eq!(
            names_of(&narrowed(all(Hidden::Folded), Filter::All, " ZWYKLA ")),
            ["Locked 1", "40"]
        );
        assert_eq!(
            names_of(&narrowed(all(Hidden::Folded), Filter::All, "opis")),
            ["Unlocked 1", "1"]
        );
        assert_eq!(
            names_of(&narrowed(all(Hidden::Folded), Filter::Unlocked, "zwykła")),
            ["no match"]
        );
        // Hidden ones match only once shown.
        assert_eq!(
            names_of(&narrowed(all(masked()), Filter::All, "tajn")),
            ["no match"]
        );
        let shown = names_of(&narrowed(all(all_shown(&names)), Filter::All, "tajn"));
        assert_eq!(shown, ["Hidden 3", "8", "41", "42"]);
        for on in [true, false] {
            let tabs = Filter::tabs(on);
            for (i, tab) in tabs.iter().enumerate() {
                let next = tabs[(i + 1) % tabs.len()];
                assert_eq!((tab.turned(1, on), next.turned(-1, on)), (next, *tab));
                assert_eq!(tab.or_first(on), *tab);
            }
        }
        // With the achievements off their three tabs are gone.
        assert_eq!(Filter::tabs(false).len(), 4);
        assert_eq!(Filter::Unlocked.or_first(false), Filter::Checklist);
    }

    fn board_of(items: Vec<Item>, hidden: Hidden, selected: usize, size: (f32, f32)) -> Board {
        Board {
            open: true,
            items,
            selected,
            scroll: 0.0,
            other: Column::default(),
            deep: false,
            line: "story",
            group: "general",
            hidden,
            filter: Filter::All,
            search: String::new(),
            focus: false,
            all: false,
            keyboard: None,
            cursor: 0,
            pressed: None,
            device: Device::Keys,
            held: 0,
            repeat_at: None,
            held_since: None,
            size,
            settings: None,
            welcome: None,
            arrange: None,
            entry: None,
            more: None,
            album: album::At::NEW,
        }
    }

    #[test]
    fn the_choice_moves_and_the_list_follows() {
        let (got, names, config) = sample();
        let mut many = names.clone();
        for id in 100..130 {
            many.insert(
                id,
                Entry {
                    name: format!("A{id}"),
                    ..Entry::default()
                },
            );
        }
        let mut b = board_of(
            items(&got, &config, &many, &Hidden::Folded),
            Hidden::Folded,
            0,
            (1920.0, 1080.0),
        );
        b.settle(true);
        // Headings are passed over.
        assert_eq!(b.selected, 1);
        assert!(!b.step(false));
        assert!(b.step(true) && b.step(true));
        assert_eq!(b.selected, 4);
        b.page(true);
        b.settle(true);
        let l = b.layout();
        let y = l.ys[b.selected];
        assert!(b.scroll > 0.0 && y >= b.scroll && y + 84.0 <= b.scroll + l.view);
        // The card under a point.
        assert_eq!(l.hit(&b.items, l.ys[1] + 10.0), Some(1));
        assert_eq!(l.hit(&b.items, 10.0), None);
    }

    #[test]
    fn hidden_ones_unfold_then_show() {
        let (got, names, config) = sample();
        // (`hide_as` reads the files, which tests have not: the steps by hand.)
        let mut b = board_of(
            items(&got, &config, &names, &Hidden::Folded),
            Hidden::Folded,
            0,
            (1920.0, 1080.0),
        );
        while b.step(true) {}
        assert_eq!(b.items[b.selected].action(), Some(Action::Expand));
        // Listed: the card over them folds them again; each masked one
        // reveals itself alone.
        b.items = items(&got, &config, &names, &masked());
        b.selected = b
            .items
            .iter()
            .position(|i| matches!(i, Item::Fold(_, true)))
            .unwrap();
        assert_eq!(b.items[b.selected].action(), Some(Action::Collapse));
        assert!(b.step(true));
        assert_eq!(b.items[b.selected].action(), Some(Action::Reveal(8)));
        let one = Hidden::Listed([41].into());
        let listed = names_of(&items(&got, &config, &names, &one));
        assert_eq!(listed[listed.len() - 4..], ["unfold 3", "?", "41", "?"]);
        let i = items(&got, &config, &names, &one)
            .iter()
            .position(|i| matches!(i, Item::One { id: 41, .. }))
            .unwrap();
        assert_eq!(
            items(&got, &config, &names, &one)[i].action(),
            Some(Action::Conceal(41))
        );
        // An unlocked secret one is not among them, and folds nothing.
        let unlocked_secret = Item::One {
            id: 1,
            got: Got {
                percent: 100,
                when: 1,
            },
            entry: Some(Entry {
                secret: true,
                ..Entry::default()
            }),
        };
        assert_eq!(unlocked_secret.action(), None);
    }

    fn masked() -> Hidden {
        Hidden::Listed(BTreeSet::new())
    }

    fn all_shown(names: &BTreeMap<u32, Entry>) -> Hidden {
        Hidden::Listed(
            names
                .iter()
                .filter(|(_, e)| e.secret)
                .map(|(id, _)| *id)
                .collect(),
        )
    }

    fn data_for(
        got: &Progress,
        config: &Config,
        names: &BTreeMap<u32, Entry>,
        hidden: Hidden,
        selected: usize,
        device: Device,
        icons: BTreeMap<u32, std::sync::Arc<paint::Icon>>,
    ) -> BoardData {
        let mut b = board_of(
            items(got, config, names, &hidden),
            hidden,
            selected,
            (2560.0 * 1080.0 / 1440.0, 1080.0),
        );
        b.settle(true);
        BoardData {
            aside: None,
            games_map: false,
            items: b.items,
            got: got.clone(),
            config: config.clone(),
            names: names.clone(),
            selected: b.selected,
            scroll: b.scroll,
            filter: Filter::All,
            search: String::new(),
            focus: false,
            all: false,
            keyboard: None,
            cursor: 0,
            settings: None,
            welcome: None,
            arrange: None,
            entry: None,
            more: None,
            on_gear: false,
            whole: None,
            found: None,
            no_pack: false,
            on_map: false,
            photo: false,
            turns: false,
            here: false,
            pressed: None,
            device,
            other: Column::default(),
            deep: false,
            line: None,
            group: None,
            album: album::At::NEW,
            icons,
            offset: 3600,
        }
    }

    /// `d` with the checklist, its `line` chosen, and gone into when `deep`.
    fn show_checklist(d: &mut BoardData, line: &'static str, deep: bool) {
        let mut b = board_of(
            Vec::new(),
            Hidden::Folded,
            0,
            (2560.0 * 1080.0 / 1440.0, 1080.0),
        );
        b.filter = Filter::Checklist;
        b.items = checklist::items(&d.config, "");
        b.line = line;
        b.selected = b
            .items
            .iter()
            .position(|i| matches!(i, Item::Goal(g) if g.line.key == line))
            .unwrap_or(0);
        b.other.items = checklist::steps(&d.config, "", line).1;
        b.go_on();
        b.settle(true);
        if deep {
            b.cross();
        }
        d.filter = Filter::Checklist;
        d.whole = Some(checklist::whole());
        d.line = checklist::goal(line);
        (d.items, d.selected, d.scroll) = (b.items, b.selected, b.scroll);
        (d.other, d.deep) = (b.other, b.deep);
    }

    #[test]
    fn vector_pictures_are_filled_and_lined() {
        use larp_formats::gfx::{Layer, Paint, Picture, Piece};
        let square = |a: f64, b: f64| {
            vec![
                Piece::Line([a, a], [b, a]),
                Piece::Curve([b, a], [b, (a + b) / 2.0], [b, b]),
                Piece::Line([b, b], [a, b]),
                Piece::Line([a, b], [a, a]),
            ]
        };
        let picture = Picture {
            layers: vec![
                Layer {
                    paint: Paint::Solid([255, 0, 0, 255]),
                    width: None,
                    pieces: square(0.0, 1000.0),
                },
                Layer {
                    paint: Paint::Solid([0, 0, 255, 255]),
                    width: Some(100.0),
                    pieces: vec![Piece::Line([0.0, 500.0], [1000.0, 500.0])],
                },
            ],
        };
        let mut c = paint::Canvas::new(40, 40).unwrap();
        c.fill([0, 0, 0]);
        // The line's ends reach 50 twips past the square: 22 pixels wide.
        let w = c.picture(&picture, 10.0, 20.0, 20.0);
        assert!((w - 22.0).abs() < 0.01, "{w}");
        let px = c.finish();
        let at = |x: usize, y: usize| px[y * 40 + x];
        assert_eq!(at(14, 13), [255, 0, 0]);
        assert_eq!(at(25, 27), [255, 0, 0]);
        assert_eq!(at(20, 20), [0, 0, 255]);
        assert_eq!(at(5, 20), [0, 0, 0]);
        assert_eq!(at(35, 13), [0, 0, 0]);
        assert_eq!(at(20, 5), [0, 0, 0]);
    }

    #[test]
    fn pictures_are_painted() {
        let (got, names, config) = sample();
        for h in [720, 1080, 1440, 2160] {
            let w = h * 16 / 9;
            for data in [
                NoticeData {
                    notice: Notice::One(1),
                    config: config.clone(),
                    done: 2,
                    entry: names.get(&1).cloned(),
                    icon: None,
                    platinum: false,
                },
                NoticeData {
                    notice: Notice::One(19),
                    config: config.clone(),
                    done: 2,
                    entry: None,
                    icon: None,
                    platinum: false,
                },
                NoticeData {
                    notice: Notice::Many(12),
                    config: config.clone(),
                    done: 12,
                    entry: None,
                    icon: None,
                    platinum: false,
                },
            ] {
                let image = paint_notice(&data, w, h).expect("a notice");
                assert_eq!(image.pixels.len(), (image.width * image.height) as usize);
                let mask = image.mask.as_ref().unwrap();
                // Round ends: the corners are not drawn, the middle is.
                assert!(
                    !mask[0] && mask[(image.height / 2 * image.width + image.width / 2) as usize]
                );
                assert!(image.width < w / 2);
            }
            for (hidden, device) in [
                (Hidden::Folded, Device::Keys),
                (masked(), Device::Xbox),
                (all_shown(&names), Device::PlayStation),
            ] {
                let icon = std::sync::Arc::new(paint::Icon {
                    w: 2,
                    h: 2,
                    bgra: vec![200; 16],
                    kept: Default::default(),
                });
                let icons = [(1, icon.clone()), (40, icon)].into_iter().collect();
                let data = data_for(&got, &config, &names, hidden, 3, device, icons);
                let image = paint_board(&data, w, h).expect("a page");
                assert!(image.width <= w && image.height <= h);
            }
        }
    }

    /// The header of a map without its pack, in every language (written
    /// out when `VODKA_ACHIEVEMENTS_PREVIEW` is set).
    #[test]
    fn the_header_without_a_pack_is_painted() {
        let (got, _, config) = sample();
        let preview = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW").map(PathBuf::from);
        for lang in Lang::ALL {
            let config = Config {
                lang,
                ..config.clone()
            };
            let names = BTreeMap::new();
            let mut d = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                0,
                Device::Xbox,
                BTreeMap::new(),
            );
            d.found = Some((62, 3449));
            d.no_pack = true;
            let (name, detail) = checklist::text(lang, "@map_pack");
            assert!(!name.is_empty() && !detail.is_empty(), "{lang:?}");
            let image = paint_board(&d, 1920, 1080).expect("the page");
            if let Some(dir) = &preview {
                let head = format!("P6 {} {} 255\n", image.width, image.height);
                let bytes = [head.as_bytes(), image.pixels.as_flattened()].concat();
                std::fs::write(dir.join(format!("no-pack-{}.ppm", lang.code())), bytes).unwrap();
            }
        }
    }

    /// The welcome window, in every language and style: no text is cut
    /// (`welcome::paint` sees to that), and all of it can be chosen.
    #[test]
    fn the_welcome_window_is_painted() {
        let (got, _, config) = sample();
        let preview = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW").map(PathBuf::from);
        let shown = |name: &str, d: &BoardData, w: u32, h: u32| {
            let image = paint_board(d, w, h).expect("the window");
            assert!(image.width <= w && image.height <= h);
            if let Some(dir) = &preview {
                let head = format!("P6 {} {} 255\n", image.width, image.height);
                let bytes = [head.as_bytes(), image.pixels.as_flattened()].concat();
                std::fs::write(dir.join(format!("{name}.ppm")), bytes).unwrap();
            }
        };
        for lang in Lang::ALL {
            let names = parse_names(built_in_names(0x7952_987A, lang).unwrap_or_default());
            let config = Config {
                lang,
                ..config.clone()
            };
            let mut d = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                0,
                Device::Xbox,
                BTreeMap::new(),
            );
            let spot = welcome::Spot::Theme(0);
            d.welcome = Some(Welcome { spot, again: false });
            d.settings = Some(Settings::default());
            shown(&format!("welcome-{}", lang.code()), &d, 1920, 1080);
            // A PlayStation pad's prompts are the longest (Options).
            d.device = Device::PlayStation;
            shown(&format!("welcome-{}-ps", lang.code()), &d, 1920, 1080);
            // Waiting for a key, then told that it is taken.
            d.device = Device::Keys;
            for refused in [false, true] {
                d.settings = Some(Settings {
                    capture: Some(Capture::Key),
                    refused,
                    ..Settings::default()
                });
                d.welcome = Some(Welcome {
                    spot: welcome::Spot::Key,
                    again: false,
                });
                let name = format!("welcome-{}-key{}", lang.code(), u8::from(refused));
                shown(&name, &d, 2560, 1440);
            }
            if lang != Lang::Pl {
                continue;
            }
            d.settings = Some(Settings::default());
            for (i, theme) in NoticeTheme::ALL.into_iter().enumerate() {
                d.config.theme = theme;
                d.device = Device::PlayStation;
                let spot = [
                    welcome::Spot::Go,
                    welcome::Spot::Accent(0),
                    welcome::Spot::Accent(5),
                    welcome::Spot::Pad,
                    welcome::Spot::Theme(5),
                ][i];
                d.welcome = Some(Welcome { spot, again: true });
                shown(&format!("welcome-{}", theme.name()), &d, 1920, 1080);
            }
            for (w, h) in [(1280, 720), (1440, 1080), (3440, 1440), (3840, 2160)] {
                shown(&format!("welcome-{w}"), &d, w, h);
            }
        }
    }

    /// Each sound style has a sound for each unlock, chosen as consoles do.
    #[test]
    fn every_sound_style_has_its_sounds() {
        for style in SoundStyle::ALL {
            for tone in [Tone::Normal, Tone::Rare, Tone::Mythic, Tone::Platinum] {
                assert!(is_wav(style_sound(style, tone)), "{style:?} {tone:?}");
            }
            assert_eq!(
                parse_config(&format!("sound_style = {}", style.name()))
                    .0
                    .sound_style,
                style
            );
        }
        assert_eq!(Tone::of(Some(10), false), Tone::Normal);
        assert_eq!(Tone::of(Some(20), false), Tone::Rare);
        assert_eq!(Tone::of(Some(40), false), Tone::Mythic);
        assert_eq!(Tone::of(None, true), Tone::Platinum);
        let xbox = |t| style_sound(SoundStyle::Xbox, t).as_ptr();
        assert_ne!(xbox(Tone::Normal), xbox(Tone::Rare));
        assert_ne!(xbox(Tone::Rare), xbox(Tone::Mythic));
        let ps5 = |t| style_sound(SoundStyle::Ps5, t).as_ptr();
        assert_ne!(ps5(Tone::Mythic), ps5(Tone::Platinum));
        let ps4 = |t| style_sound(SoundStyle::Ps4, t).as_ptr();
        assert_eq!(ps4(Tone::Normal), ps4(Tone::Platinum));
        assert_eq!(
            parse_config("sound_style = nothing").0.sound_style,
            SoundStyle::Chime
        );
    }

    /// The sound of a find: each has one, and it is not heard where a
    /// notice's own comes, nor with the sounds off.
    #[test]
    fn a_find_has_its_sound() {
        for sound in FoundSound::ALL {
            assert_eq!(is_wav(found_sound(sound)), sound != FoundSound::Off);
            let c = parse_config(&format!("found_sound = {}", sound.name())).0;
            assert_eq!(c.found_sound, sound);
            assert_eq!(sound.step(true).step(false), sound);
        }
        assert_eq!(parse_config("found_sound = x").1.len(), 1);
        let rose = |whole| checklist::Rose {
            whole,
            ..welcome::rose()
        };
        let on = Config::default();
        let of = |change: fn(&mut Config)| {
            let mut c = Config::default();
            change(&mut c);
            c
        };
        assert!(!sounds_as_found(&on, &[]));
        assert!(!sounds_as_found(&on, &[rose(false), rose(true)]));
        assert!(!sounds_as_found(&of(|c| c.sound = false), &[rose(false)]));
        let off = of(|c| c.found_sound = FoundSound::Off);
        assert!(!sounds_as_found(&off, &[rose(false)]));
        // (Another test may have had a notice's sound just now.)
        *TONED.lock().unwrap_or_else(PoisonError::into_inner) = None;
        let quiet = of(|c| c.line_popup = false);
        let heard = |c: &Config, whole| {
            (0..50).any(|_| {
                *TONED.lock().unwrap_or_else(PoisonError::into_inner) = None;
                sounds_as_found(c, &[rose(whole)])
            })
        };
        assert!(heard(&on, false) && heard(&quiet, true));
    }

    /// The icons' size and opacity, how many are on the minimap and how long
    /// a tour is: as the file has them, within their bounds.
    #[test]
    fn the_icons_are_as_set() {
        let of = |text: &str| parse_config(text).0;
        let c = of("icon_size = 130%\nicon_opacity = 40\nminimap_most = all\ntour_length = 15");
        assert_eq!((c.icon_size, c.icon_opacity), (130, 40));
        assert_eq!(c.own_word(Row::IconOpacity), "40%");
        assert_eq!(of("icon_opacity = 0").icon_opacity, 0);
        assert_eq!((c.minimap_most, c.tour_length), (ALL_ICONS, 15));
        assert!((c.icons() - 1.3).abs() < 1e-6);
        for bad in [
            "icon_size = 60",
            "icon_size = 151",
            "icon_opacity = 101",
            "minimap_most = 0",
            "minimap_most = 255",
            "tour_length = 21",
        ] {
            let (c, lines) = parse_config(bad);
            assert!(c == Config::default() && lines.len() == 1, "{bad}");
        }
        assert!(of(&config_text()) == Config::default());
        for (row, word) in [
            (Row::MinimapMost, "10"),
            (Row::IconSize, "100%"),
            (Row::IconOpacity, "100%"),
            (Row::TourLength, "10"),
        ] {
            assert_eq!(Config::default().own_word(row), word);
        }
        let all = checklist::word(c.lang, "@most_all");
        assert_eq!(c.own_word(Row::MinimapMost), all);
    }

    /// What tells of the player's own photos is whole in every language, as
    /// large as the checklist's notice may be at most. (Pictures of it go to
    /// `HINT_PNG`.)
    #[test]
    fn the_word_of_own_photos_is_whole() {
        let dir = std::env::var_os("HINT_PNG").map(std::path::PathBuf::from);
        let paint = |config: Config, name: String| {
            let notice = Notice::Photos;
            let data = NoticeData {
                notice,
                ..sample_data(config)
            };
            for (w, h) in [(1920, 1080), (1280, 720), (1024, 768), (1080, 1920)] {
                let image = paint_notice(&data, w, h).unwrap();
                assert!(image.width <= w && image.height * 2 <= h, "{name} {w}");
                if let Some(dir) = dir.as_ref().filter(|_| h == 1080) {
                    let to = dir.join(format!("{name}.png"));
                    png(&to, image.width, image.height, &shown(&image));
                }
            }
        };
        let f = paint::font(16.0, 400);
        for lang in Lang::ALL {
            let mut c = paint::Canvas::new(8, 8).unwrap();
            let about = checklist::text(lang, "@photo_hint").1;
            let lines = |c: &mut _, most| map_page::wrapped(c, about, f, 420.0, most).len();
            assert!(lines(&mut c, 9) <= 5, "{lang:?}");
            for line_size in [100, 150] {
                let config = Config {
                    lang,
                    line_size,
                    ..Config::default()
                };
                paint(config, format!("{lang:?}-{line_size}"));
            }
        }
        for icon_theme in IconTheme::ALL {
            let config = Config {
                lang: Lang::Pl,
                icon_theme,
                ..Config::default()
            };
            paint(config, format!("motyw-{}", icon_theme.name()));
        }
    }

    /// The checklist's notice: as large as chosen, within its bounds, and in
    /// any game no larger than there is room for, clear of the compass.
    #[test]
    fn the_checklists_notice_is_as_large_as_chosen() {
        let c = parse_config("popup_lines_size = 130%").0;
        assert_eq!(
            (c.line_size, c.own_word(Row::LineSize)),
            (130, "130%".into())
        );
        for bad in ["popup_lines_size = 59", "popup_lines_size = 151"] {
            let (c, lines) = parse_config(bad);
            assert!(c == Config::default() && lines.len() == 1, "{bad}");
        }
        let size = |line_size, whole, (w, h)| {
            let mut rose = welcome::rose();
            rose.whole = whole;
            let config = Config {
                line_size,
                ..Config::default()
            };
            let data = NoticeData {
                notice: Notice::Line(Box::new(rose)),
                ..sample_data(config)
            };
            let image = paint_notice(&data, w, h).unwrap();
            (image.width, image.height)
        };
        // As it was, unless chosen otherwise.
        assert_eq!(size(100, false, (1920, 1080)), (447, 115));
        let mut last = 0;
        for step in LINE_SIZES {
            let (wide, _) = size(step, false, (1920, 1080));
            assert!(wide > last, "{step}");
            last = wide;
            for area in [(1920, 1080), (1280, 720), (1024, 768), (1080, 1920)] {
                for (whole, anchor) in [false, true]
                    .into_iter()
                    .flat_map(|w| (0..6).map(move |a| (w, a)))
                {
                    let (iw, ih) = size(step, whole, area);
                    let (x, y) = notice_at((iw, ih), area, anchor, false);
                    assert!(
                        x + iw <= area.0 && y + ih <= area.1,
                        "{step} {area:?} {anchor}"
                    );
                    if anchor < 2 {
                        assert!(y >= guide_top_inset(area.1), "{step} {area:?} {anchor}");
                    }
                }
            }
        }
    }

    /// The icons' theme: each is in the file and has a name, and what is not
    /// one leaves them as usual.
    #[test]
    fn the_icons_have_themes() {
        for theme in IconTheme::ALL {
            let c = parse_config(&format!("icon_theme = {}", theme.name())).0;
            assert_eq!(c.icon_theme, theme);
            assert_eq!(theme.step(true).step(false), theme);
            assert_eq!(c.own_word(Row::IconTheme), theme.label(c.lang));
            for lang in Lang::ALL {
                assert!(!theme.label(lang).starts_with('@'), "{lang:?} {theme:?}");
            }
        }
        let (c, lines) = parse_config("icon_theme = x");
        assert!(c == Config::default() && lines.len() == 1);
    }

    /// The groups' headings are passed over: up and down go from setting
    /// to setting, and the page opens on the first one.
    #[test]
    fn the_settings_headings_are_passed_over() {
        let first = Settings::default().row;
        assert_eq!(ROWS[first], Row::Binds);
        assert_eq!(off_heads(&ROWS, 0, false), first);
        assert_eq!(ROWS[off_heads(&ROWS, first + 1, true)], Row::Language);
        let theme = ROWS.iter().position(|&r| r == Row::IconTheme).unwrap();
        assert_eq!(ROWS[theme - 1], Row::HeadLook);
        assert_eq!(ROWS[off_heads(&ROWS, theme - 1, false)], Row::Arrange);
        for (i, row) in ROWS.iter().enumerate() {
            assert!(!ROWS[off_heads(&ROWS, i, true)].is_head(), "{row:?}");
            assert!(!ROWS[off_heads(&ROWS, i, false)].is_head(), "{row:?}");
        }
        assert_eq!(ROWS.last(), Some(&Row::Tutorial));
    }

    /// The gear's rows all have room; with the page larger they scroll.
    #[test]
    fn the_settings_rows_scroll_when_they_must() {
        let view = layout(&[], (1920.0, 1080.0), Place::List).view;
        let mut s = Settings::default();
        // At 1080p the first three groups are in sight.
        let look = ROWS.iter().position(|&r| r == Row::HeadLook).unwrap();
        assert!(ROWS_TOP + row_top(&ROWS, look) <= view);
        let small = layout(&[], (1920.0 / 1.3, 1080.0 / 1.3), Place::List).view;
        for row in (0..ROWS.len()).chain((0..ROWS.len()).rev()) {
            if ROWS[row].is_head() {
                continue;
            }
            s.row = row;
            s.follow(small);
            let top = ROWS_TOP + row_top(&ROWS, row) - f32::from(s.scroll);
            assert!(top >= 0.0 && top + ROW_TALL <= small, "{row}: {top}");
        }
        assert_eq!(s.scroll, 0);
    }

    /// The gear's page in every language, on a pad and on the keys, each
    /// switch chosen (its button beside it) and each checklist's progress:
    /// no name or what it does is cut. And the editor of the places' help,
    /// on the keys and on a pad.
    #[test]
    fn the_gear_page_fits_in_every_language() {
        let (got, names, config) = sample();
        let chosen: Vec<usize> = (0..ROWS.len())
            .filter(|&i| is_switch(ROWS[i]) || ROWS[i] == Row::Arrange)
            .collect();
        for lang in Lang::ALL {
            for device in [Device::PlayStation, Device::Keys] {
                let mut d = data_for(
                    &got,
                    &Config {
                        lang,
                        ..config.clone()
                    },
                    &names,
                    Hidden::Folded,
                    0,
                    device,
                    BTreeMap::new(),
                );
                // Each progress's line, then each switch chosen.
                let key = ROWS.iter().position(|&r| r == Row::Binds).unwrap();
                for source in checklist::Source::ALL {
                    d.config.checklist = source;
                    d.settings = Some(Settings {
                        row: key,
                        ..Settings::default()
                    });
                    paint_board(&d, 1920, 1080).expect("the gear");
                }
                for &row in &chosen {
                    d.settings = Some(Settings {
                        row,
                        ..Settings::default()
                    });
                    paint_board(&d, 1920, 1080).expect("the gear");
                }
                // The page of the buttons (its own part only, once).
                if device == Device::Keys {
                    let mut c = paint::Canvas::new(1_016, 652).unwrap();
                    for (_, device, set) in binds_page::tests::looks() {
                        (d.device, d.settings) = (device, Some(set));
                        paint_settings(&mut c, &d, &set, 170.0, 1.0).expect("the buttons");
                    }
                    for (_, set) in gps_page::tests::looks() {
                        d.settings = Some(set);
                        paint_settings(&mut c, &d, &set, 170.0, 1.0).expect("the GPS");
                    }
                    d.device = device;
                }
                // The custom style's editor, its switch chosen.
                d.config.custom = true;
                d.settings = Some(Settings {
                    row: EDIT_ROWS.len() - 1,
                    editor: true,
                    ..Settings::default()
                });
                paint_board(&d, 1920, 1080).expect("the editor");
                // The editor of the places' help.
                d.settings = None;
                let a = Arrange {
                    chosen: Element::Notice,
                    moved: None,
                    grab: None,
                    dragged: false,
                    snap: (None, None),
                    picked: false,
                    from: ArrangeFrom::Settings,
                };
                d.arrange = Some(a);
                paint_arrange(&d, &a, 1920, 1080).expect("the editor of the places");
            }
            let cut = std::mem::take(&mut *GEAR_CUT.lock().unwrap());
            assert!(cut.is_empty(), "{lang:?}: {cut:?}");
        }
    }

    /// The gear's page in Polish at 1920x1080 on an Xbox pad, the
    /// checklist's progress chosen, as a PNG file (with `cargo test --
    /// --ignored`), in `GEAR_PNG` or the scratch folder.
    #[test]
    #[ignore = "writes a picture to look at"]
    fn the_gear_page_as_a_picture() {
        let dir = std::env::var_os("GEAR_PNG")
            .map_or_else(|| std::env::temp_dir().join("gear"), PathBuf::from);
        std::fs::create_dir_all(&dir).unwrap();
        let (got, names, config) = sample();
        let config = Config {
            lang: Lang::Pl,
            ..config
        };
        let mut d = data_for(
            &got,
            &config,
            &names,
            Hidden::Folded,
            0,
            Device::Xbox,
            BTreeMap::new(),
        );
        let view = layout(&[], (1920.0, 1080.0), Place::List).view;
        for (name, row) in [
            ("gear", Row::Checklist),
            ("gear-switch", Row::Veil),
            ("gear-view", Row::SimpleView),
            ("gear-arrange", Row::Arrange),
            ("gear-look", Row::MapColors),
            ("gear-map", Row::OwnPhotos),
            ("gear-notices", Row::NearbyRange),
            ("gear-end", Row::Tutorial),
        ] {
            let mut s = Settings {
                row: ROWS.iter().position(|&r| r == row).unwrap(),
                ..Settings::default()
            };
            s.follow(view);
            d.settings = Some(s);
            let image = paint_board(&d, 1920, 1080).expect("the gear");
            // On a grey ground where it is not drawn.
            let mask = image.mask.as_ref().unwrap();
            let rgb: Vec<[u8; 3]> = (image.pixels.iter().zip(mask))
                .map(|(&p, &on)| if on { p } else { [0x40, 0x40, 0x46] })
                .collect();
            welcome::tests_png(
                &dir.join(format!("{name}.png")),
                image.width,
                image.height,
                &rgb,
            );
        }
    }

    /// The page of the buttons in `GEAR_LANG` (else English), as PNG files.
    #[test]
    #[ignore = "writes a picture to look at"]
    fn the_buttons_page_as_pictures() {
        let dir = std::env::var_os("GEAR_PNG")
            .map_or_else(|| std::env::temp_dir().join("gear"), PathBuf::from);
        std::fs::create_dir_all(&dir).unwrap();
        let (got, names, config) = sample();
        let tag = std::env::var("GEAR_LANG").unwrap_or_default();
        let lang = Lang::ALL.into_iter().find(|l| l.code() == tag);
        let mut config = Config {
            lang: lang.unwrap_or(Lang::En),
            ..config
        };
        config
            .binds
            .swap(binds::MAP_GUIDE, binds::Button::Pad(0x1000));
        let mut d = data_for(
            &got,
            &config,
            &names,
            Hidden::Folded,
            0,
            Device::Xbox,
            BTreeMap::new(),
        );
        for (name, device, set) in binds_page::tests::looks() {
            (d.device, d.settings) = (device, Some(set));
            let image = paint_board(&d, 1920, 1080).expect("the buttons");
            let rgb = &image.pixels;
            let path = dir.join(format!("binds-{name}.png"));
            welcome::tests_png(&path, image.width, image.height, rgb);
        }
        d.device = Device::Xbox;
        for (i, (name, set)) in gps_page::tests::looks().into_iter().enumerate() {
            d.settings = Some(set);
            d.config.gps = if i % 2 == 0 {
                Gps::OFF
            } else {
                Gps {
                    in_vehicle: 60,
                    arrows: true,
                    arrow_color: ArrowColor::Yellow,
                    keep_goal: true,
                    signals: true,
                    no_motorways: true,
                    ..Gps::OFF
                }
            };
            let image = paint_board(&d, 1920, 1080).expect("the GPS");
            let path = dir.join(format!("{name}.png"));
            welcome::tests_png(&path, image.width, image.height, &image.pixels);
        }
    }

    #[test]
    fn the_built_in_lists_are_whole() {
        for lang in Lang::ALL {
            let list = parse_names(built_in_names(0x7952_987A, lang).unwrap());
            assert_eq!(list.len(), 55, "{lang:?}");
            assert!(list.keys().copied().eq(1..=55));
            assert!(
                list.values()
                    .all(|e| !e.name.is_empty() && e.points.is_some())
            );
            let points: u32 = list.values().filter_map(|e| e.points).sum();
            assert_eq!(points, 1000, "{lang:?}");
        }
        assert_eq!(built_in_names(1, Lang::En), None);
    }

    #[test]
    fn the_chime_is_a_wav() {
        // 48 kHz stereo, 16 bits: 192 000 bytes a second.
        let seconds = |wav: &[u8]| (wav.len() - 44) as f32 / 192_000.0;
        assert!(is_wav(chime()));
        assert!(
            (1.1..1.4).contains(&seconds(chime())),
            "{}",
            seconds(chime())
        );
        assert!(is_wav(platinum_chime()));
        assert!((3.0..3.4).contains(&seconds(platinum_chime())));
        assert!(!is_wav(b"RIFF"));
        let loud = |wav: &[u8]| -> i64 {
            wav[44..]
                .chunks_exact(2)
                .map(|b| i64::from(i16::from_le_bytes([b[0], b[1]])).abs())
                .sum()
        };
        let half = at_volume(chime(), 50);
        assert_eq!(half.len(), chime().len());
        let ratio = loud(&half) as f64 / loud(chime()) as f64;
        assert!((0.48..0.52).contains(&ratio), "{ratio}");
        assert!(opus_wav(b"OggS").is_empty());
    }

    #[test]
    fn pad_buttons_held_together_are_written_and_read() {
        let combo = parse_combo("LB+RB+Down").unwrap();
        assert_eq!(combo, 0x100 | 0x200 | PAD_DOWN);
        assert_eq!(combo_text(combo), "LB+RB+Down");
        assert_eq!(parse_combo(" l1 + R1 + down "), Some(combo));
        assert_eq!(parse_combo("LT+Cross"), Some(PAD_LT | 0x1000));
        // One button is not enough; an unknown one spoils it.
        assert_eq!(parse_combo("A"), None);
        assert_eq!(parse_combo("LB+Foo"), None);
        let (c, bad) = parse_config("pad_button = L1+R1+Down\n");
        assert!(bad.is_empty());
        assert_eq!(c.pad_open, PadOpen::Combo(combo));
        let (c, _) = parse_config("pad_button = on\n");
        assert_eq!(c.pad_open, PadOpen::Guide);
    }

    /// A setting written twice by hand, or by its older name: the last is
    /// read, so none of the old ones is left once it is changed.
    #[test]
    fn a_setting_written_twice_is_one_once_changed() {
        let old = "; mine\nvolume = 80\nlanguage = pl\nVolume = 30\nlang = de\n";
        assert_eq!(parse_config(old).0.volume, 30);
        let new = with_settings(old, &[("volume", "80"), ("language", "fr")]).unwrap();
        assert_eq!(new, "; mine\nvolume = 80\nlanguage = fr\n");
        assert_eq!(with_settings(&new, &[("volume", "80")]), None);
        // One not understood changes nothing.
        let (c, bad) = parse_config("places_drawn_by = gmae\n");
        assert_eq!(
            (c.by_the_game, bad.len()),
            (Config::default().by_the_game, 1)
        );
    }

    #[test]
    fn a_setting_is_written_in_its_line() {
        let text = "; key = F2 is a comment\r\nkey = F7\r\nsound = on\r\n";
        assert_eq!(
            with_setting(text, "key", "F9"),
            "; key = F2 is a comment\r\nkey = F9\r\nsound = on\r\n"
        );
        assert_eq!(
            with_setting("sound = on\n", "pad_button", "LB+RB+Down"),
            "sound = on\npad_button = LB+RB+Down\n"
        );
        let (c, _) = parse_config(&with_setting(&config_text(), "popup_position", "bottom"));
        assert_eq!(c.position, 2);
    }

    #[test]
    fn only_free_keys_open_the_page() {
        assert!(key_free(0x76, 0)); // F7
        assert!(key_free(0x7A, 0)); // F11
        for taken in [0x41, 0x31, 0x0D, 0x1B, 0x20, 0x09, 0x26, 0x10] {
            assert!(!key_free(taken, 0), "{taken:#x}");
        }
        // Held with Ctrl, Shift or Alt, a letter will do; Alt+F4 will not.
        assert!(key_free(0x41, MOD_CTRL | MOD_SHIFT));
        assert!(!key_free(0x73, MOD_ALT));
        assert!(!key_free(0x10, MOD_CTRL));
        assert_eq!(
            key_setting("Ctrl+Shift+A"),
            Some((Some(0x41), MOD_CTRL | MOD_SHIFT))
        );
        assert_eq!(key_text(0x41, MOD_CTRL | MOD_SHIFT), "Ctrl+Shift+A");
        assert_eq!(key_setting("Hyper+A"), None);
    }

    /// The tests that use the page's own state, one at a time.
    pub(crate) static PAGE: Mutex<()> = Mutex::new(());

    /// A place there again a while after it is had is pressed for its timer
    /// (not ticked): it starts, its sign is grey, and it is taken back; what
    /// is had once is ticked as ever.
    #[test]
    fn a_place_there_again_is_pressed_for_its_timer() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        map::cooldown::forget_for_tests();
        let d = map::data();
        let first = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        let (store, atm, flamingo) = (first("stickups"), first("atms"), first("flamingos"));
        assert_eq!(map::timer_of(store), Some(true));
        assert_eq!(map::timer_of(atm), Some(true));
        assert_eq!(map::timer_of(flamingo), None);
        let had = checklist::place_had(store);
        let row = map::Row::Place {
            place: store,
            done: false,
            far: None,
        };
        map::choose(&row);
        assert_eq!(checklist::place_had(store), had);
        assert_eq!(map::timer_of(store), Some(false));
        assert!(map::cooldown::grey().contains(&store));
        let status = map::cooldown::status(store).unwrap();
        assert!(status.grey && status.back.is_some() && status.full.is_some());
        assert_eq!(Item::Map(row.clone()).action(), Some(Action::Timer(false)));
        assert_eq!(
            action_word(Lang::Pl, Action::Timer(false)),
            "usuń odliczanie"
        );
        assert_eq!(
            action_word(Lang::Pl, Action::Timer(true)),
            "obrabowane teraz"
        );
        map::choose(&row);
        assert_eq!(map::timer_of(store), Some(true));
        assert!(map::cooldown::status(store).is_none());
        assert!(!map::cooldown::grey().contains(&store));
        // A cash machine: no time known, how long ago.
        map::cooldown::set(atm, true);
        let status = map::cooldown::status(atm).unwrap();
        assert!(status.grey && status.back.is_none() && status.ago.is_some());
        map::cooldown::set(atm, false);
        assert!(map::cooldown::status(atm).is_none());
        // What is not there again has no timer.
        map::cooldown::set(flamingo, true);
        assert!(map::cooldown::status(flamingo).is_none());
        map::cooldown::forget_for_tests();
    }

    /// The card's button is pressed while the page is held (for its input):
    /// the timer starts there and then, without waiting on the page, the
    /// card tells so, and pressing again takes it back.
    #[test]
    fn a_timer_is_pressed_for_on_the_page_held() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        map::cooldown::forget_for_tests();
        // The cash machine of the test in the game.
        let atm = map::place_of("native_world_entity_064a2966102e598c").unwrap();
        let was = map::chosen_for_tests(Some(atm));
        assert_eq!(map::tick_word(), Some("@cd_mark"));
        let press = || {
            let (tx, rx) = channel();
            std::thread::spawn(move || {
                let b = board();
                let done = map::tick();
                drop(b);
                tx.send(done).ok();
            });
            rx.recv_timeout(Duration::from_secs(20))
                .expect("pressed for a timer, the page waited on itself")
        };
        assert!(press());
        let status = map::cooldown::status(atm).expect("its timer runs");
        assert!(status.grey && status.ago.is_some());
        assert!(map::cooldown::grey().contains(&atm));
        // (Said to the second: a slow run may be a second on.)
        let told = map::cooldown::told(Lang::Pl, &status);
        assert!(
            told == ["Obrabowane przed chwilą"] || told == ["Obrabowane 1 s temu"],
            "{told:?}"
        );
        assert_eq!(map::scene().cooling.map(|s| s.grey), Some(status.grey));
        assert_eq!(map::tick_word(), Some("@cd_clear"));
        assert!(press());
        assert!(map::cooldown::status(atm).is_none());
        assert!(!map::cooldown::grey().contains(&atm));
        assert_eq!(map::tick_word(), Some("@cd_mark"));
        map::chosen_for_tests(was);
        map::cooldown::forget_for_tests();
    }

    /// A store's card on the map while its timer runs, the store grey with
    /// its clock, another store and a cash machine near it grey too, as `timer.png` in
    /// `TIMER_PNG` (a folder; by default the builds' folder of pictures; with
    /// `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn timer_as_a_picture() {
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        struct Shots(PathBuf);
        impl Host for Shots {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn played_ms(&self) -> Option<u64> {
                Some(10_000_000)
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        let dir = std::env::var_os("TIMER_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let data = std::env::temp_dir().join("local-achievements-timer-picture");
        std::fs::create_dir_all(&data).unwrap();
        set_host(Box::leak(Box::new(Shots(data))));
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        map::cooldown::forget_for_tests();
        let store = map::place_of("native_shop_region_f881c000_2594336290").unwrap();
        let atm = map::place_of("native_catalog_cf4137d9").unwrap();
        // Robbed 25 minutes of play ago (a little more in real time), and
        // the cash machine 40 real minutes ago.
        map::cooldown::began_for_tests(store, 30 * 60, 25 * 60_000);
        map::cooldown::began_for_tests(atm, 40 * 60, 35 * 60_000);
        // Another store nearby, robbed just now: grey on the map.
        let other = map::place_of("native_shop_region_f8877000_2869629154").unwrap();
        map::cooldown::began_for_tests(other, 60, 60_000);
        page_key_pressed();
        board_input(0);
        map::set_for_tests(&[], &["stickups", "atms"], &[]);
        board().narrow(Filter::Map);
        let p = &map::data().places[store];
        map::look_for_tests(p.x, p.y, 1.0);
        map::choose_for_tests(store);
        map::focus(true, false);
        show_board();
        let (w, h) = (1920, 1080);
        let mut image = None;
        for _ in 0..2 {
            map::settle_for_tests();
            show_map();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            image = painter(w, h);
            show_board();
        }
        let image = image.unwrap();
        png(
            &dir.join("timer.png"),
            image.width,
            image.height,
            &shown(&image),
        );
        map::cooldown::forget_for_tests();
    }

    /// A card that lies at one of two places, ticked by hand at one: it is
    /// ticked at both, and taken back at either.
    #[test]
    fn a_thing_ticked_at_one_place_is_ticked_at_all() {
        use checklist::{Had, Reading};
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let a = map::place_of("card_top_hooker_chastity_standard").unwrap();
        let b = map::place_of("card_top_hooker_chastity_standard_02").unwrap();
        let had = || (checklist::place_had(a), checklist::place_had(b));
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::place_ticked(b, true);
        assert_eq!(had(), (Had::Own, Had::Own));
        checklist::place_ticked(a, false);
        assert_eq!(had(), (Had::No, Had::No));
        checklist::set_for_tests(None, &[], Reading::Never);
    }

    /// R1 goes round the tabs and the gear, and L1 back; up from the first
    /// card puts the choice on the gear alone.
    #[test]
    fn the_shoulders_go_round_the_tabs_and_the_gear() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        #[derive(Debug, Clone, Copy, PartialEq)]
        enum At {
            Tab(Filter),
            Gps,
            Gear,
        }
        let at = || {
            let b = board();
            match b.settings {
                Some(s) if s.gps.is_some() => {
                    // (Over the map's: back is there.)
                    assert!(b.filter == Filter::Map);
                    At::Gps
                }
                Some(_) => At::Gear,
                None => At::Tab(b.filter),
            }
        };
        let tap = |bit| {
            board_input(bit);
            board_input(0);
        };
        board().open = true;
        board().narrow(Filter::All);
        board_input(0);
        let mut tabs = Filter::ALL.map(At::Tab).to_vec();
        tabs.extend([At::Gps, At::Gear]);
        let n = tabs.len();
        for i in 0..3 * n {
            assert_eq!(at(), tabs[i % n], "R1, {i}");
            tap(NAV_FILTER);
        }
        for i in (1..=3 * n).rev() {
            assert_eq!(at(), tabs[i % n], "L1, {i}");
            tap(NAV_FILTER_BACK);
        }
        assert_eq!(at(), At::Tab(Filter::All));
        // From "Better GPS" back is to the map, its button to the gear.
        let gps = Settings::gps_tab();
        for (bit, to) in [(NAV_BACK, At::Tab(Filter::Map)), (NAV_GEAR, At::Gear)] {
            board().narrow(Filter::Map);
            board().settings = Some(gps);
            tap(NAV_DOWN);
            assert_eq!(at(), At::Gps);
            tap(bit);
            assert_eq!(at(), to);
            board().settings = None;
        }
        board().narrow(Filter::All);
        // The gear chosen, then left by R1.
        board().selected = 0;
        tap(NAV_UP);
        assert!(GEAR_FOCUS.load(Ordering::Relaxed));
        tap(NAV_FILTER);
        assert!(!GEAR_FOCUS.load(Ordering::Relaxed));
        assert_eq!(at(), At::Tab(Filter::Unlocked));
        board().close();
    }

    /// The checklist's tab: its parts and lines on the left, what is in the
    /// one chosen on the right, ticked and unticked, and the search in both.
    #[test]
    fn the_checklist_is_ticked() {
        use checklist::Reading;
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let tap = |bit| {
            board_input(bit);
            board_input(0);
        };
        let here = || {
            let b = board();
            (
                b.deep,
                names_of(&b.items[b.selected..=b.selected]).remove(0),
            )
        };
        let there = |n: usize| {
            let b = board();
            let items = if b.deep { &b.items } else { &b.other.items };
            names_of(items)[..n].to_vec()
        };
        let left = || {
            let b = board();
            names_of(if b.deep { &b.other.items } else { &b.items })
        };
        let choose = |key: &str| {
            let mut b = board();
            b.surface();
            let is = |i: &Item| matches!(i, Item::Goal(g) if g.line.key == key);
            b.selected = b.items.iter().position(is).unwrap();
            b.settle(true);
        };
        checklist::set_for_tests(None, &[("jewelry", 3)], Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
        // (The list as it was: no view nor lines near their end over it.)
        checklist::plain_for_tests();
        board().open = true;
        board().line = "story";
        board().narrow(Filter::All);
        board().narrow(Filter::Checklist);
        board_input(0);
        // (Nothing here can read the game.) The story shows first, the names
        // after its first mission kept back.
        let names = left();
        // (The thread that tries may not have come to it yet.)
        assert!(["Failed", "Never"].contains(&&*names[0]), "{}", names[0]);
        assert_eq!(names[1..4], ["all true", "0/13", "story"]);
        assert_eq!(names.len(), 2 + 4 + 13);
        assert_eq!(here(), (false, "story".into()));
        // Only the chapter where it goes on is unfolded.
        let first = ["# 0/1", "1 Prologue No", "# 0/22", "# 0/14"];
        assert_eq!(there(4), first);
        // Into it: where the story goes on. Ticked, the next name shows.
        tap(NAV_RIGHT);
        assert_eq!(here(), (true, "1 Prologue No".into()));
        tap(NAV_CONFIRM);
        assert_eq!(here(), (true, "1 Prologue Own".into()));
        assert_eq!(there(5)[3..], ["2 Gone Fishing No", "3 ?"]);
        // A name asked for before its turn, and only then its tick.
        for _ in 0..3 {
            tap(NAV_DOWN);
        }
        assert_eq!(here().1, "3 ?");
        tap(NAV_CONFIRM);
        assert_eq!(here().1, "3 Gear Up No");
        tap(NAV_CONFIRM);
        assert_eq!(here().1, "3 Gear Up Own");
        tap(NAV_CONFIRM);
        assert_eq!(here().1, "3 Gear Up No");
        // Back from in a chapter: one level, to its heading, folded (as
        // the hint at the foot says: fold, not close).
        let folds = || {
            let b = board();
            heading_back(&b.items, b.selected, b.filter).is_some()
        };
        assert!(folds());
        tap(NAV_BACK);
        assert_eq!(here(), (true, "# 0/22".into()));
        assert!(!folds());
        assert_eq!(there(4)[2..], ["# 0/22", "# 0/14"]);
        tap(NAV_CONFIRM);
        tap(NAV_DOWN);
        tap(NAV_DOWN);
        assert_eq!(here(), (true, "3 Gear Up No".into()));
        // A whole chapter by its heading, and back.
        tap(NAV_PAGE_UP);
        board().section(false);
        board().section(true);
        assert_eq!(here().1, "# 0/22");
        // (It folds by itself, and by the sides.)
        tap(NAV_CONFIRM);
        assert_eq!(there(4)[2..], ["# 0/22", "# 0/14"]);
        tap(NAV_RIGHT);
        assert_eq!(there(4)[2..], ["# 0/22", "2 Gone Fishing No"]);
        tap(NAV_LEFT);
        assert_eq!(here(), (true, "# 0/22".into()));
        assert_eq!(there(4)[2..], ["# 0/22", "# 0/14"]);
        tap(NAV_CONFIRM);
        let whole = || {
            let mut b = board();
            let Some(Item::Head(head)) = b.items.get(b.selected).cloned() else {
                panic!("no heading");
            };
            checklist::head_ticked(&head, head.tick().unwrap());
            b.refresh();
        };
        whole();
        assert_eq!(here().1, "# 22/22");
        whole();
        assert_eq!(here().1, "# 0/22");
        whole();
        // Back goes to the left first; the page stays.
        tap(NAV_BACK);
        assert_eq!(here(), (false, "story".into()));
        assert!(board().open);
        // The next line: the right column is its, and so on.
        tap(NAV_DOWN);
        assert_eq!(here().1, "tasks");
        assert_eq!(there(2), ["tasks 0", "# 0/10"]);
        tap(NAV_DOWN);
        assert_eq!(there(1), ["# 0/2"]);
        // Back in a part: to the part, folded; the page stays.
        tap(NAV_BACK);
        assert_eq!(here(), (false, "0/13".into()));
        assert_eq!(left()[2..4], ["0/13", "0/20"]);
        assert!(board().open);
        tap(NAV_CONFIRM);
        for _ in 0..3 {
            tap(NAV_DOWN);
        }
        assert_eq!(there(1), ["# 0/2"]);
        // Left: its part, folded and unfolded.
        tap(NAV_LEFT);
        assert_eq!(here().1, "0/13");
        tap(NAV_LEFT);
        assert_eq!(left()[2..], ["0/13", "0/20", "0/3", "0/6"]);
        // Gone into once more, the story goes on after the first chapter.
        tap(NAV_UP);
        tap(NAV_CONFIRM);
        assert_eq!(left().len(), 2 + 4 + 42);
        choose("story");
        tap(NAV_CONFIRM);
        assert_eq!(here().1, "24 What's in the Bag? No");
        // Places to rob have no names to keep back.
        choose("banks");
        assert_eq!(there(2), ["# 0/8", "1 Fleeca - Downtown No"]);
        // Numbers: one more, one less, all, all there are, none.
        choose("waink");
        assert_eq!(there(1), ["waink 0"]);
        // With a map: its places, the first one to find chosen, then the
        // map itself; back, and up to the count.
        assert_eq!(inner_place("waink"), Place::Left);
        tap(NAV_RIGHT);
        assert!(board().deep && !map_focused());
        // Its kinds, folded: only the one chosen shows on the map.
        let rows = board().items.len();
        assert_eq!(rows, 1 + 5);
        assert!(map::scene().chosen.is_none());
        let pins = || map::scene().lists.pins.len();
        let of_kind = pins();
        assert!(of_kind < 108);
        tap(NAV_CONFIRM);
        assert_eq!(board().items.len(), rows + of_kind);
        tap(NAV_DOWN);
        assert!(map::scene().chosen.is_some());
        assert_eq!(pins(), of_kind);
        tap(NAV_RIGHT);
        assert!(map_focused());
        tap(NAV_BACK);
        assert!(board().deep && !map_focused());
        // Back in a set: to its heading, folded, then to the left.
        tap(NAV_BACK);
        assert!(board().deep && board().items.len() == rows);
        assert!(matches!(here().1.as_str(), s if s.starts_with("map ")));
        tap(NAV_BACK);
        assert_eq!(here(), (false, "waink".into()));
        tap(NAV_RIGHT);
        assert!(board().deep && board().items.len() == rows);
        tap(NAV_CONFIRM);
        tap(NAV_DOWN);
        assert_eq!(board().items.len(), rows + of_kind);
        assert!(map::scene().chosen.is_some());
        // (The gear's page has all of the page, whatever it is opened from.)
        {
            let mut b = board();
            b.settings = Some(Settings::default());
            assert_eq!(b.place(), Place::List);
            b.settings = None;
        }
        tap(NAV_UP);
        tap(NAV_LEFT);
        tap(NAV_UP);
        assert_eq!(pins(), 108);
        // Where the game is read, the number is not the pad's to change.
        tap(NAV_CONFIRM);
        assert_eq!(here(), (true, "waink 0".into()));
        tap(NAV_LEFT);
        assert_eq!(here(), (false, "waink".into()));
        choose("drugs");
        tap(NAV_RIGHT);
        tap(NAV_RIGHT);
        assert_eq!(here().1, "drugs 0");
        // The game's own counts; a number kept by hand is not counted then.
        choose("jewelry");
        tap(NAV_RIGHT);
        board().selected = 0;
        assert_eq!(here().1, "jewelry 0");
        let mut counts = Counts::default();
        counts.shares.insert(0x830d_57d1, 80.0);
        counts_read(Some(counts.clone()));
        assert_eq!(here().1, "jewelry 80000");
        // Another save: what the one before had is not shown as its.
        // (Till it is read that one's is, not nothing.)
        counts_of_before();
        assert_eq!(here().1, "jewelry 80000");
        counts_read(None);
        assert_eq!(here().1, "jewelry 80000");
        counts_gone();
        assert_eq!(here().1, "jewelry 0");
        counts_read(Some(counts));
        assert_eq!(here().1, "jewelry 80000");
        tap(NAV_CONFIRM);
        assert_eq!(here().1, "jewelry 80000");
        // A line by its name, then one by what is in it.
        let search = |text: &str| {
            let mut b = board();
            b.search = text.into();
            b.narrow(Filter::Checklist);
        };
        search(checklist::word(config().lang, "jewelry"));
        assert_eq!(left(), ["0/1", "jewelry"]);
        assert_eq!(there(1), ["jewelry 80000"]);
        let name = {
            let fishing = checklist::steps(config(), "", "story").1.remove(3);
            match fishing {
                Item::Step(s) => s.step.name(config().lang),
                other => panic!("{other:?}"),
            }
        };
        search(name);
        assert_eq!(left(), ["0/1", "story"]);
        assert_eq!(there(2), ["# 22/22", "2 Gone Fishing Own"]);
        // (A name kept back is not found.)
        for name in ["cartel heist", "napad na kartel"] {
            search(name);
            assert_eq!(left(), ["no match"]);
        }
        search("");
        {
            let mut b = board();
            b.narrow(Filter::All);
            b.close();
        }
        // (Shown late, from another thread: it stays closed.)
        show_board();
        assert!(LAST.lock().unwrap().is_none() && !on_a_map());
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
    }

    /// The scroll bars are dragged with the mouse, and a move held goes on
    /// faster and faster.
    #[test]
    fn the_lists_are_scrolled() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        board().open = true;
        board().line = "flamingos";
        for (filter, deep) in [
            (Filter::All, false),
            (Filter::Checklist, false),
            (Filter::Checklist, true),
            (Filter::Map, false),
        ] {
            checklist::unfold_for_tests([true; 4]);
            map::set_for_tests(&["@tests"], &[], &[]);
            board().narrow(filter);
            if deep {
                board().go_in();
            }
            if filter == Filter::All {
                let one = Item::Unnamed(3);
                board().items = vec![one; 60];
            }
            if filter == Filter::Map {
                let row = Item::Map(map::Row::Counted);
                board().items = vec![row; 60];
            }
            let mut b = board();
            b.scroll = 0.0;
            let bars = b.bars();
            assert_eq!(bars.len(), 1, "{filter:?}");
            let (_, l, x) = &bars[0];
            let x = x + 3.0;
            let max = l.max_scroll();
            assert!(max > 200.0, "{filter:?}");
            // Caught at its thumb it stays, goes along, and not past the end.
            assert_eq!(bar_pointer(&mut b, x, l.top + 5.0, true), (true, true));
            assert_eq!(b.scroll, 0.0);
            bar_pointer(&mut b, x + 300.0, l.top + 5.0 + l.view / 4.0, false);
            assert!(b.scroll > 0.2 * max && b.scroll < 0.5 * max);
            bar_pointer(&mut b, x, 5_000.0, false);
            assert_eq!(b.scroll, max);
            drop(b);
            map_let_go();
            let mut b = board();
            assert_eq!(bar_pointer(&mut b, x, l.top, false), (false, false));
            // Pressed in the middle it comes there; beside it is none.
            bar_pointer(&mut b, x, l.top + l.view / 2.0, true);
            assert!((b.scroll - max / 2.0).abs() < 2.0);
            assert!(!bar_pointer(&mut b, x - 30.0, l.top + 5.0, true).0);
        }
        map_let_go();
        // (Two columns have a bar each.)
        board().line = "challenges";
        board().narrow(Filter::Checklist);
        assert_eq!(board().bars().len(), 2);
        let speed = |ms| {
            let (every, rows) = pace(Duration::from_millis(ms));
            rows as f32 / every.as_secs_f32()
        };
        let speeds: Vec<f32> = (0..60).map(|i| speed(i * 100)).collect();
        assert!(speeds.is_sorted() && speeds[0] < 12.0 && speeds[59] > 100.0);
        {
            let mut b = board();
            b.narrow(Filter::All);
            b.close();
        }
        checklist::unfold_for_tests([true, false, false, false]);
    }

    /// The map's tab, open, with a place chosen that has several photos.
    fn choose_two_photos() -> usize {
        let data = map::data();
        map::set_for_tests(&[], &[], &[]);
        // (From the last: those are not the story's.)
        for place in (0..data.places.len()).rev() {
            if map::photos_of(place).len() < 2 {
                continue;
            }
            let p = &data.places[place];
            map::set_for_tests(&[], &[data.layers[p.layer].key], &[]);
            board().open = true;
            board().narrow(Filter::Map);
            board_input(0);
            map::look_for_tests(p.x, p.y, 1.0);
            let rect = board().map_rect().unwrap();
            let middle = ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0);
            // (Painted, for no spot of an earlier picture to be left; by
            // itself, as no press need paint it: no test before may have
            // changed the device.)
            show_board();
            let d = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone();
            assert!(map_page::picture(&d.unwrap(), &map::scene(), rect, 1.0).is_some());
            {
                let mut b = board();
                map_pointer(&mut b, middle.0, middle.1, true);
            }
            map_let_go();
            map::settle_for_tests();
            // (Asked again: a secret's photos are kept back once the page
            // knows it for one.)
            if map::scene().chosen == Some(place) && map::photos_of(place).len() > 1 {
                return place;
            }
        }
        panic!("no place with two photos");
    }

    /// A large photo of several turns round its ends, by the pad, the keys
    /// and the mouse, once a push.
    #[test]
    fn large_photos_are_turned() {
        assert_eq!(map::turned(0, 2, true), 1);
        assert_eq!(map::turned(1, 2, true), 0);
        assert_eq!(map::turned(0, 3, false), 2);
        assert_eq!(map::turned(2, 3, true), 0);
        // The stick goes over at half way and comes back near the middle.
        assert_eq!(stick_side(0.4, 0), 0);
        assert_eq!(stick_side(0.6, 0), NAV_RIGHT);
        assert_eq!(stick_side(0.4, NAV_RIGHT), NAV_RIGHT);
        assert_eq!(stick_side(0.2, NAV_RIGHT), 0);
        assert_eq!(stick_side(-0.6, NAV_RIGHT), NAV_LEFT);
        assert_eq!(stick_side(-0.4, NAV_LEFT), NAV_LEFT);

        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let first = choose_two_photos();
        // The map has the pad: its button (Y, triangle) is the photo's, so
        // the search does not show it too.
        assert!(map_focused());
        show_board();
        let d = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert!(d.unwrap().photo);
        let shown = || map::scene().large;
        let n = map::photos_of(first).len();
        board_input(NAV_SEARCH);
        board_input(0);
        assert_eq!(shown(), Some(0));
        assert!(photo_turns());
        // Held, it turns once; back from the first is the last.
        for _ in 0..3 {
            board_input(NAV_LEFT);
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
        board_input(0);
        assert_eq!(shown(), Some(n - 1));
        board_input(NAV_RIGHT);
        board_input(0);
        assert_eq!(shown(), Some(0));
        assert_eq!(map::scene().chosen, Some(first));
        // The arrows, once painted; a click on them leaves it large.
        let d = LAST
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone()
            .unwrap();
        let rect = board().map_rect().unwrap();
        assert!(map_page::picture(&d, &map::scene(), rect, 1.0).is_some());
        let (w, h) = (rect.2 - rect.0, rect.3 - rect.1);
        let click = |x: f32| {
            let mut b = board();
            map_pointer(&mut b, rect.0 + x, rect.1 + h / 2.0, true)
        };
        assert_eq!(click(w - 36.0), (true, true));
        assert_eq!(shown(), Some(1));
        click(36.0);
        click(36.0);
        assert_eq!(shown(), Some(n - 1));
        // Back puts it away; then the sides are the map's again.
        board_input(NAV_BACK);
        board_input(0);
        assert_eq!(shown(), None);
        assert!(!photo_turns() && map_focused());
        // (Painted again, as shown: the clicks are the map's once more.)
        let d = LAST.lock().unwrap_or_else(PoisonError::into_inner).clone();
        assert!(map_page::picture(&d.unwrap(), &map::scene(), rect, 1.0).is_some());
        board().close();
    }

    /// The map's tab: its pins by the mouse, the pad and the keyboard.
    #[test]
    fn the_map_is_moved_and_ticked() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let tap = |bit| {
            board_input(bit);
            board_input(0);
            map::settle_for_tests();
        };
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        map::set_for_tests(&[], &["flamingos"], &[]);
        board().open = true;
        board().narrow(Filter::Map);
        board_input(0);
        assert_eq!(map::scene().lists.pins.len(), 125);
        let rect = board().map_rect().unwrap();
        let middle = ((rect.0 + rect.2) / 2.0, (rect.1 + rect.3) / 2.0);
        let mouse = |x: f32, y: f32, click: bool| {
            let mut b = board();
            map_pointer(&mut b, x, y, click)
        };
        // A pin in the middle is clicked, and ticked by a key.
        let first = map::scene().lists.pins[0].0;
        let p = &map::data().places[first];
        map::look_for_tests(p.x, p.y, 1.0);
        assert_eq!(mouse(middle.0, middle.1, true), (true, true));
        map_let_go();
        assert!(map_focused());
        assert_eq!(map::scene().chosen, Some(first));
        let (found, _) = map::found();
        tap(NAV_CONFIRM);
        assert_eq!(map::found().0, found + 1);
        assert!(map::scene().had.done());
        // From far one pin stands for many: a click on it comes nearer.
        let whole = map::View {
            x: 0.0,
            y: 0.0,
            m: 40.0,
        };
        let lists = map::scene().lists;
        let bunches = map::bunches(&lists, whole.m);
        assert_eq!(bunches.iter().map(|b| b.count).sum::<u32>(), 125);
        let many = bunches.iter().find(|b| b.count > 1).unwrap().place;
        let p = &map::data().places[many];
        map::look_for_tests(p.x, p.y, whole.m);
        mouse(middle.0, middle.1, true);
        map_let_go();
        map::settle_for_tests();
        assert_eq!(map::scene().chosen, Some(many));
        assert!(map::scene().view.m < 20.0);
        // Beside the pins none is chosen.
        map::look_for_tests(-12_000.0, 12_000.0, 1.0);
        mouse(middle.0, middle.1, true);
        map_let_go();
        assert_eq!(map::scene().chosen, None);
        // Back to the first.
        let p = &map::data().places[first];
        map::look_for_tests(p.x, p.y, 1.0);
        mouse(middle.0, middle.1, true);
        map_let_go();
        assert_eq!(map::scene().chosen, Some(first));
        // Dragged: the ground goes with the hand; the pin stays chosen.
        let before = map::scene().view;
        mouse(middle.0 + 200.0, middle.1, true);
        mouse(middle.0 + 150.0, middle.1 + 30.0, false);
        map_let_go();
        let after = map::scene().view;
        assert!((after.x - before.x - 50.0).abs() < 1.0, "{after:?}");
        assert!((after.y - before.y - 30.0).abs() < 1.0, "{after:?}");
        assert_eq!(map::scene().chosen, Some(first));
        // Keys bring it nearer, the wheel further.
        board_char('+' as u32);
        map::settle_for_tests();
        assert!(map::scene().view.m < 0.8);
        board_wheel(-120);
        map::settle_for_tests();
        assert!(map::scene().view.m > 0.8);
        board_char('\r' as u32);
        assert!(map_focused());
        // The d-pad goes to the next one, Back out of the map.
        tap(NAV_RIGHT);
        assert!(map::scene().chosen.is_some_and(|c| c != first));
        tap(NAV_BACK);
        assert!(!map_focused() && board().open);
        // In again by the pad; its stick moves once it was let go.
        tap(NAV_RIGHT);
        assert!(map_focused());
        let still = (0.0, 0.0);
        let at = map::scene().view.x;
        map_moves((1.0, 0.0), still, still);
        assert_eq!(map::scene().view.x, at);
        map_moves(still, still, still);
        std::thread::sleep(Duration::from_millis(5));
        map_moves((1.0, 0.0), still, still);
        assert!(map::scene().view.x > at);
        // What the stick lets go is no longer in the hints, once it rests.
        let shown = || LAST.lock().unwrap().clone().unwrap();
        map_moves(still, still, still);
        assert!(map::scene().chosen.is_some());
        // (A photo read beside it may paint it once more, also while the stick
        // is held: then it is tried again.)
        let mut calm = false;
        for _ in 0..8 {
            let mut before = shown();
            let mut quiet = 0;
            for _ in 0..400 {
                std::thread::sleep(Duration::from_millis(5));
                map_moves(still, still, still);
                let now = shown();
                quiet = if Arc::ptr_eq(&before, &now) {
                    quiet + 1
                } else {
                    0
                };
                before = now;
                if quiet == 20 {
                    break;
                }
            }
            assert_eq!(quiet, 20);
            for _ in 0..400 {
                std::thread::sleep(Duration::from_millis(2));
                map_moves((1.0, 0.0), still, still);
                if map::scene().chosen.is_none() {
                    break;
                }
            }
            assert!(map::scene().chosen.is_none());
            calm = Arc::ptr_eq(&before, &shown());
            map_moves(still, still, still);
            assert!(!Arc::ptr_eq(&before, &shown()));
            if calm {
                break;
            }
            tap(NAV_LEFT);
            assert!(map::scene().chosen.is_some());
        }
        assert!(calm);
        // R1 leaves it for the next tab.
        tap(NAV_FILTER);
        assert!(!map_focused() && board().settings.is_some());
        {
            let mut b = board();
            b.settings = None;
            b.narrow(Filter::All);
            b.close();
        }
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        map::set_for_tests(&[], &[], &[]);
    }

    /// The page on each pattern as PNG files (`-- --ignored`, in
    /// `PATTERNS_PNG` or the scratch folder), and how long the ground and the
    /// snow take.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn the_patterns_as_pictures() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::var_os("PATTERNS_PNG").map_or_else(
            || std::env::temp_dir().join("patterns"),
            std::path::PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let names = parse_names(built_in_names(0x7952_987A, Lang::Pl).unwrap());
        let got: Progress = (1..=12)
            .map(|id| {
                let percent = 100;
                (id, Got { percent, when: 1 })
            })
            .collect();
        for pattern in pattern::Pattern::all() {
            let config = Config {
                total: 55,
                lang: Lang::Pl,
                pattern,
                ..Config::default()
            };
            for what in ["list", "checklist", "gear", "map"] {
                let device = Device::PlayStation;
                let hidden = Hidden::Folded;
                let icons = BTreeMap::new();
                let mut d = data_for(&got, &config, &names, hidden, 1, device, icons);
                match what {
                    "checklist" => show_checklist(&mut d, "story", false),
                    "gear" => {
                        let row = ROWS.iter().position(|&r| r == Row::Pattern).unwrap();
                        d.settings = Some(Settings {
                            row,
                            ..Settings::default()
                        });
                    }
                    "map" => {
                        map::set_for_tests(&[], &["flamingos"], &[]);
                        map::look_for_tests(-3_600.0, 1_100.0, 8.0);
                        d.filter = Filter::Map;
                        d.found = Some((0, 1));
                        map::relist(Filter::Map, "");
                        d.items = map::rows("", Lang::Pl);
                    }
                    _ => {}
                }
                let d = Arc::new(d);
                let scene = (what == "map").then(map::scene);
                let still = pattern::Still::default();
                let paint = || {
                    pattern::snowed(
                        &still,
                        (2560, 1440),
                        || None,
                        || paint_page(&d, scene.as_ref(), 2560, 1440),
                    )
                };
                let since = std::time::Instant::now();
                let image = paint().unwrap();
                let first = since.elapsed().as_secs_f32() * 1000.0;
                let since = std::time::Instant::now();
                for _ in 0..20 {
                    paint().unwrap();
                }
                let next = since.elapsed().as_secs_f32() * 50.0;
                println!("{} {what}: {first:.1} ms, then {next:.1}", pattern.name());
                let file = dir.join(format!("{}-{what}.png", pattern.name()));
                png(&file, image.width, image.height, &image.pixels);
            }
        }
        map::set_for_tests(&[], &[], &[]);
        map_page::let_go();
        pattern::let_go();
    }

    /// What lies over the game's map in each theme, plain and with a pattern
    /// (`-- --ignored`, PNG files in `OVER_PNG`), and how long it takes.
    #[test]
    #[ignore = "writes pictures to look at"]
    fn what_lies_over_the_games_map_as_pictures() {
        let Some(dir) = std::env::var_os("OVER_PNG").map(PathBuf::from) else {
            return;
        };
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        std::fs::create_dir_all(&dir).unwrap();
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let flamingos = map::data().layers.iter().find(|l| l.key == "flamingos");
        let place = (flamingos.unwrap().places.clone())
            .find(|&p| !map::photos_of(p).is_empty())
            .unwrap();
        for theme in IconTheme::ALL {
            for pattern in pattern::Pattern::all() {
                let c = Config {
                    lang: Lang::Pl,
                    icon_theme: theme,
                    pattern,
                    ..Config::default()
                };
                let since = std::time::Instant::now();
                let all = map_page::cards_for_tests(&c, place);
                let first = since.elapsed().as_secs_f32() * 1000.0;
                let since = std::time::Instant::now();
                map_page::cards_for_tests(&c, place);
                let next = since.elapsed().as_secs_f32() * 1000.0;
                println!(
                    "{theme:?} {}: {first:.1} ms, then {next:.1}",
                    pattern.name()
                );
                for (what, w, h, px) in all {
                    let file = format!("{}-{}-{what}.png", theme.name(), pattern.name());
                    png(&dir.join(file), w, h, &px);
                }
                let mut cv = corner::sample_card(&c, false, 1.5).unwrap();
                let mask = gui::mask(&mut cv, 24.0, 1.5);
                let (w, h) = (cv.w, cv.h);
                let px: Vec<_> = (cv.finish().into_iter().zip(mask))
                    .map(|(p, inside)| if inside { p } else { [0x40, 0x40, 0x46] })
                    .collect();
                let file = format!("{}-{}-poblizu.png", theme.name(), pattern.name());
                png(&dir.join(file), w, h, &px);
            }
        }
    }

    /// The animals' points and the heat maps on the map's tab, near and far,
    /// in each theme: written as PNG files into `POINTS_PREVIEW` (a folder),
    /// and how long each takes.
    #[test]
    #[ignore = "writes pictures"]
    fn preview_animal_points() {
        let Some(dir) = std::env::var_os("POINTS_PREVIEW").map(PathBuf::from) else {
            return;
        };
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let lang = Lang::Pl;
        let names = parse_names(built_in_names(0x7952_987A, lang).unwrap());
        let got = Progress::new();
        let deer = ["points/a.deer_whitetailed", "points/a.duck_mottled"];
        let all: Vec<String> = (map::data().species.iter())
            .map(|s| format!("points/{}", s.key))
            .collect();
        let all: Vec<&str> = all.iter().map(String::as_str).collect();
        let points = "@animal_points";
        let shots: [(&str, &[&'static str], &[&str], f32, usize); 6] = [
            ("list", &[], &["a.deer_whitetailed"], 28.0, 0),
            (
                "heat",
                &["@heatmaps", "@heat_animals", "w.hunting"],
                &["a.deer_whitetailed"],
                28.0,
                0,
            ),
            ("far", &[points, "points/w.hunting"], &deer, 28.0, 1),
            ("near", &[points, "points/w.hunting"], &deer, 1.2, 1),
            ("both", &[points], &["a.deer_whitetailed", deer[0]], 5.0, 1),
            ("all", &[points], &all, 5.0, 1),
        ];
        for theme in IconTheme::ALL {
            for (what, open, species, m, at) in shots {
                let config = Config {
                    lang,
                    icon_theme: theme,
                    ..Config::default()
                };
                change_config(|c| c.icon_theme = theme, "icon_theme", theme.name());
                map::set_for_tests(open, &[], species);
                map::look_for_tests(-4_700.0, 5_900.0, m);
                if m > 20.0 {
                    map::look_for_tests(-3_600.0, 1_100.0, m);
                }
                map::relist(Filter::Map, "");
                let mut d = data_for(
                    &got,
                    &config,
                    &names,
                    Hidden::Folded,
                    1,
                    Device::Xbox,
                    BTreeMap::new(),
                );
                d.filter = Filter::Map;
                d.found = Some((0, 1));
                d.items = map::rows("", lang);
                let head = |i: &Item| match i {
                    Item::Map(map::Row::Herds { .. }) => at == 1,
                    Item::Map(map::Row::Heatmaps { .. }) => at == 0,
                    _ => false,
                };
                d.selected = d.items.iter().position(head).unwrap();
                d.scroll = d.items[..d.selected].iter().map(Item::height).sum();
                let d = Arc::new(d);
                let scene = map::scene();
                let paint = || paint_page(&d, Some(&scene), 1920, 1080).unwrap();
                let image = paint();
                map_page::let_go();
                paint();
                let since = std::time::Instant::now();
                (0..10).for_each(|_| drop(paint()));
                let ms = since.elapsed().as_secs_f32() * 100.0;
                println!("{theme:?} {what}: {ms:.1} ms");
                let file = dir.join(format!("{theme:?}-{what}.png"));
                png(&file, image.width, image.height, &shown(&image));
            }
        }
        change_config(|c| c.icon_theme = IconTheme::Usual, "icon_theme", "usual");
        map::set_for_tests(&[], &[], &[]);
        map_page::let_go();
    }

    /// The animals' own signs in each theme, large and as they are on the map:
    /// PNG files in `ANIMALS_PREVIEW` (a folder).
    #[test]
    #[ignore = "writes a picture"]
    fn preview_animals_signs() {
        let Some(dir) = std::env::var_os("ANIMALS_PREVIEW").map(PathBuf::from) else {
            return;
        };
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        for theme in IconTheme::ALL {
            let (w, px) = map_page::animals_signs_for_tests(theme, 13);
            let rgb: Vec<[u8; 3]> = (px.iter())
                .map(|p| [(p >> 16) as u8, (p >> 8) as u8, *p as u8])
                .collect();
            let file = dir.join(format!("signs-{}.png", theme.name()));
            png(&file, w, px.len() as u32 / w, &rgb);
        }
        map_page::let_go();
    }

    /// How long the map takes with every animal's points on it, in each
    /// theme: at first, while it is moved, and while it is brought nearer
    /// (run with `--release --ignored --nocapture`).
    #[test]
    #[ignore = "measures"]
    fn how_long_the_animals_take() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let names = parse_names(built_in_names(0x7952_987A, Lang::En).unwrap());
        let points = map::data().species.iter();
        let points: Vec<String> = points.map(|s| format!("points/{}", s.key)).collect();
        let points: Vec<&str> = points.iter().map(String::as_str).collect();
        for theme in IconTheme::ALL {
            change_config(|c| c.icon_theme = theme, "icon_theme", theme.name());
            map_page::let_go();
            let config = Config {
                icon_theme: theme,
                ..Config::default()
            };
            let mut d = data_for(
                &Progress::new(),
                &config,
                &names,
                Hidden::Folded,
                1,
                Device::Xbox,
                BTreeMap::new(),
            );
            d.filter = Filter::Map;
            d.found = Some((0, 1));
            let d = Arc::new(d);
            map::set_for_tests(&[], &[], &points);
            map::relist(Filter::Map, "");
            let took = |x: f32, m: f32| {
                map::look_for_tests(x, 1_100.0, m);
                let scene = map::scene();
                let since = std::time::Instant::now();
                paint_page(&d, Some(&scene), 2560, 1440).unwrap();
                since.elapsed().as_secs_f32() * 1000.0
            };
            let told = |mut times: Vec<f32>| {
                times.sort_by(f32::total_cmp);
                let (half, most) = (times[times.len() / 2], times[times.len() - 1]);
                format!("half under {half:.1}, most {most:.1}")
            };
            let first = took(-3_600.0, 14.0);
            let moved = (1..30).map(|i| took(-3_600.0 + i as f32 * 112.0, 14.0));
            let moved = told(moved.collect());
            let nearer = (1..60).map(|i| took(-3_600.0, 14.0 * 0.96f32.powi(i)));
            let nearer = told(nearer.collect());
            println!("{theme:?}: first {first:.1}; moved {moved}; nearer {nearer} ms");
        }
        change_config(|c| c.icon_theme = IconTheme::Usual, "icon_theme", "usual");
        map::set_for_tests(&[], &[], &[]);
        map_page::let_go();
    }

    /// How long a repaint of the page takes, for the list, the checklist
    /// and the gear (run with `--release --ignored --nocapture`).
    #[test]
    #[ignore = "measures"]
    fn how_long_the_page_takes() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let names = parse_names(built_in_names(0x7952_987A, Lang::En).unwrap());
        let mut got = Progress::new();
        for id in 1..=12 {
            got.insert(
                id,
                Got {
                    percent: 100,
                    when: 1,
                },
            );
        }
        let icon = std::sync::Arc::new(paint::Icon::plain(256, 256));
        let icons: BTreeMap<_, _> = (1..=55).map(|id| (id, icon.clone())).collect();
        let config = Config {
            total: 55,
            ..Config::default()
        };
        for what in ["list", "checklist", "gear"] {
            let mut d = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                1,
                Device::Xbox,
                icons.clone(),
            );
            if what == "checklist" {
                checklist::unfold_for_tests([true; 4]);
                show_checklist(&mut d, "story", false);
            }
            if what == "gear" {
                d.settings = Some(Settings::default());
            }
            paint_board(&d, 2560, 1440).unwrap();
            let since = std::time::Instant::now();
            for _ in 0..20 {
                paint_board(&d, 2560, 1440).unwrap();
            }
            println!("{what}: {:.1} ms", since.elapsed().as_secs_f32() * 50.0);
        }
        // The map's tab while it moves: many pins, heat, near and far.
        let mut d = data_for(
            &got,
            &config,
            &names,
            Hidden::Folded,
            1,
            Device::Xbox,
            icons.clone(),
        );
        d.filter = Filter::Map;
        d.found = Some((0, 1));
        let d = Arc::new(d);
        let heat = map::data().species.iter().max_by_key(|s| s.n).unwrap().key;
        let all: Vec<&str> = map::data().layers.iter().map(|l| l.key).collect();
        let points = map::data().species.iter();
        let points: Vec<String> = points.map(|s| format!("points/{}", s.key)).collect();
        let points: Vec<&str> = points.iter().map(String::as_str).collect();
        for (what, layers, species, m) in [
            ("map, far", &all[..], &[][..], 22.0),
            ("map, middle", &all[..], &[], 5.0),
            ("map, near", &all[..], &[], 0.8),
            ("map, heat", &[], &[heat], 22.0),
            ("map, points far", &[], &points[..], 22.0),
            ("map, points middle", &[], &points[..], 5.0),
            ("map, points near", &[], &points[..], 0.8),
        ] {
            map::set_for_tests(&[], layers, species);
            map::relist(Filter::Map, "");
            let mut times = Vec::new();
            for i in 0..60 {
                map::look_for_tests(-3_600.0 + i as f32 * 8.0 * m, 1_100.0, m);
                let scene = map::scene();
                let since = std::time::Instant::now();
                paint_page(&d, Some(&scene), 2560, 1440).unwrap();
                times.push(since.elapsed().as_secs_f32() * 1000.0);
            }
            let first = times.remove(0);
            times.sort_by(f32::total_cmp);
            let (half, most) = (times[times.len() / 2], times[times.len() - 1]);
            println!("{what}: first {first:.1}, half under {half:.1}, most {most:.1} ms");
        }
        map::set_for_tests(&[], &[], &[]);
        map_page::let_go();
    }

    /// Escape's own character leaves the search box alone, so that the same
    /// press closes the list.
    #[test]
    fn escape_is_not_typed() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        board().open = true;
        board().search.clear();
        board().focus = false;
        for ch in [0x1B, 0x0D, 0x09] {
            board_char(ch);
            assert!(!board().focus && board().search.is_empty());
        }
        board().open = false;
    }

    /// Ctrl+A selects the whole search; a backspace clears it, a
    /// character replaces it.
    #[test]
    fn ctrl_a_selects_the_search() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let typed = |text: &str| text.chars().for_each(|c| board_char(c as u32));
        board().open = true;
        board().search.clear();
        board().focus = true;
        typed("napad");
        assert_eq!(board().search, "napad");
        board_char(1);
        assert!(board().all);
        board_char(8);
        assert_eq!(board().search, "");
        assert!(!board().all);
        typed("raj");
        board_char(1);
        typed("x");
        assert_eq!(board().search, "x");
        board_char(1);
        board_char(0x7F);
        assert_eq!(board().search, "");
        // Nothing to select in an empty search.
        board_char(1);
        assert!(!board().all);
        board().focus = false;
        board().open = false;
    }

    /// Letters (G guides, C tells a code) type into the search only once
    /// its box is chosen: clicked, or by Ctrl+F; moving in the list lets
    /// go of it, and what it found stays.
    #[test]
    fn only_a_chosen_search_box_is_typed_into() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let typed = |text: &str| text.chars().for_each(|c| board_char(c as u32));
        {
            let mut b = board();
            b.open = true;
            b.search.clear();
            b.focus = false;
            b.keyboard = None;
            b.settings = None;
            b.welcome = None;
            b.arrange = None;
        }
        typed("g");
        board_char(8);
        assert!(board().search.is_empty() && !board().focus);
        assert!(!board_searching());
        into_search(&mut board());
        assert!(board().focus && board_searching());
        typed("bank");
        assert_eq!(board().search, "bank");
        // A click elsewhere on the page (here its title) leaves the box.
        board_pointer(0.3, 0.04, true);
        assert!(!board().focus && board().open);
        typed("g");
        assert_eq!(board().search, "bank");
        into_search(&mut board());
        assert!(board().focus);
        GEAR_FOCUS.store(false, Ordering::Relaxed);
        board_input(0);
        board_input(NAV_DOWN);
        board_input(0);
        assert!(!board().focus && !board_searching());
        typed("g");
        assert_eq!(board().search, "bank");
        {
            let mut b = board();
            b.search.clear();
            let filter = b.filter;
            b.narrow(filter);
            b.open = false;
        }
    }

    #[test]
    fn the_on_screen_keyboard_types() {
        // (Typing lists anew, and that takes the map's choice with it.)
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let mut b = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        let osk = |b: &Board| b.keyboard.unwrap();
        // A button (`bit`) pressed on the keyboard as it is.
        let on = |b: &mut Board, bit: u32| {
            let o = b.keyboard.unwrap();
            keyboard_input(b, o, bit, bit);
        };
        b.keyboard = Some(Osk::new());
        assert_eq!(osk(&b).key().0, OskKey::Char('q'));
        // Q, then right to W, and down to the row under it (S).
        on(&mut b, NAV_CONFIRM);
        on(&mut b, NAV_RIGHT);
        on(&mut b, NAV_DOWN);
        on(&mut b, NAV_CONFIRM);
        assert_eq!(b.search, "qs");
        // The cursor back one, capitals, and A typed before the S.
        on(&mut b, NAV_FILTER_BACK);
        on(&mut b, NAV_CAPS);
        on(&mut b, NAV_LEFT);
        assert_eq!(osk(&b).key().0, OskKey::Char('A'));
        on(&mut b, NAV_CONFIRM);
        assert_eq!((b.search.as_str(), b.cursor), ("qAs", 2));
        // Erasing takes out the one before the cursor; the space types.
        on(&mut b, NAV_ERASE);
        on(&mut b, NAV_SEARCH);
        assert_eq!(b.search, "q s");
        // Left from the first letter is the side's tall key (the
        // symbols), and the accents type Polish letters.
        on(&mut b, NAV_LEFT);
        assert_eq!(osk(&b).key().0, OskKey::Symbols);
        on(&mut b, NAV_PAGE_DOWN);
        on(&mut b, NAV_CAPS);
        assert_eq!(osk(&b).key_at(0, 1).0, OskKey::Char('ą'));
        // Down from the letters to the wide bottom keys, across them.
        let mut o = osk(&b);
        o.row = 3;
        o.col = 2;
        o.step(1, 0);
        assert_eq!(o.key().0, OskKey::Backspace);
        o.step(0, 1);
        assert_eq!(o.key().0, OskKey::Space);
        o.step(0, 1);
        assert_eq!(o.key().0, OskKey::Done);
        // Done, and going back, put it away.
        on(&mut b, NAV_MENU);
        assert_eq!(b.keyboard, None);
        b.keyboard = Some(Osk::new());
        on(&mut b, NAV_BACK);
        assert_eq!((b.keyboard, b.search.as_str()), (None, "q s"));
    }

    #[test]
    fn the_light_runs_around_the_edge() {
        let (w, h) = (300u32, 60u32);
        let edge = edge_pixels(w, h, 12.0, 4.0);
        // Only near the edge, and once around: the top's middle comes
        // before the right side's, and the left side's last.
        let at = |x: u32, y: u32| {
            edge.iter()
                .find(|e| e.0 == (y * w + x) as usize)
                .map(|e| e.1)
        };
        assert!(at(150, 30).is_none());
        let (top, right, bottom, left) = (
            at(150, 0).unwrap(),
            at(299, 30).unwrap(),
            at(150, 59).unwrap(),
            at(0, 30).unwrap(),
        );
        assert!(
            top < right && right < bottom && bottom < left,
            "{top} {right} {bottom} {left}"
        );
        let mut pixels = vec![[0u8; 3]; (w * h) as usize];
        with_light(&mut pixels, &edge, top, 1);
        assert!(pixels[150][0] > 150);
        assert_eq!(pixels[(30 * w + 299) as usize], [0, 0, 0]);
    }

    /// A picture as a PNG file.
    fn png(path: &std::path::Path, w: u32, h: u32, rgb: &[[u8; 3]]) {
        fn crc(data: &[u8]) -> u32 {
            let mut c = 0xFFFF_FFFFu32;
            for &b in data {
                c ^= u32::from(b);
                for _ in 0..8 {
                    c = if c & 1 != 0 {
                        0xEDB8_8320 ^ (c >> 1)
                    } else {
                        c >> 1
                    };
                }
            }
            !c
        }
        let mut raw = Vec::new();
        for y in 0..h as usize {
            raw.push(0u8);
            for p in &rgb[y * w as usize..(y + 1) * w as usize] {
                raw.extend_from_slice(p);
            }
        }
        let mut z = vec![0x78, 0x01];
        for (i, block) in raw.chunks(65_535).enumerate() {
            let last = (i + 1) * 65_535 >= raw.len();
            z.push(u8::from(last));
            z.extend((block.len() as u16).to_le_bytes());
            z.extend((!(block.len() as u16)).to_le_bytes());
            z.extend_from_slice(block);
        }
        let (mut a, mut b) = (1u32, 0u32);
        for &x in &raw {
            a = (a + u32::from(x)) % 65_521;
            b = (b + a) % 65_521;
        }
        z.extend(((b << 16) | a).to_be_bytes());
        let mut out = b"\x89PNG\r\n\x1a\n".to_vec();
        let mut chunk = |kind: &[u8], data: &[u8]| {
            out.extend((data.len() as u32).to_be_bytes());
            let mut c = kind.to_vec();
            c.extend_from_slice(data);
            out.extend_from_slice(&c);
            out.extend(crc(&c).to_be_bytes());
        };
        let mut ihdr = Vec::new();
        ihdr.extend(w.to_be_bytes());
        ihdr.extend(h.to_be_bytes());
        ihdr.extend([8, 2, 0, 0, 0]);
        chunk(b"IHDR", &ihdr);
        chunk(b"IDAT", &z);
        chunk(b"IEND", &[]);
        std::fs::write(path, out).unwrap();
    }

    /// A picture's pixels, over a plain ground where it has none.
    fn shown(image: &Image) -> Vec<[u8; 3]> {
        image
            .pixels
            .iter()
            .enumerate()
            .map(|(i, &p)| {
                if image.mask.as_ref().is_none_or(|m| m[i]) {
                    p
                } else {
                    [96, 120, 140]
                }
            })
            .collect()
    }

    /// A line's places with the nearest first: those done last; one ticked
    /// stays where it is, until the player goes elsewhere.
    #[test]
    fn a_lines_places_are_put_by_how_far_they_are() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let d = map::data();
        let layer = d.layers.iter().find(|l| l.key == "flamingos").unwrap();
        let at = |i: usize, off: f32| Here {
            x: d.places[i].x + off,
            y: d.places[i].y,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        let mut c = config().clone();
        c.lang = Lang::En;
        let list = |c: &Config| checklist::steps(c, "", "flamingos").1;
        let places = |items: &[Item]| -> Vec<(usize, Option<u32>)> {
            (items.iter())
                .filter_map(|i| match i {
                    Item::Map(map::Row::Place { place, far, .. }) => Some((*place, *far)),
                    _ => None,
                })
                .collect()
        };
        // Nobody knows where the player is: by name, and nothing to choose.
        map::order_anew();
        map::me_for_tests(None);
        c.near_first = true;
        let named = list(&c);
        assert!(!named.iter().any(|i| matches!(i, Item::Order(_))));
        assert!(places(&named).iter().all(|p| p.1.is_none()));
        // By name with them known: the same, and the choice over it.
        let (first, second) = (layer.places.start + 40, layer.places.start + 3);
        map::me_for_tests(Some(at(first, 5.0)));
        c.near_first = false;
        let by_name = list(&c);
        assert!(by_name.contains(&Item::Order(false)));
        assert_eq!(places(&by_name), places(&named));
        // The nearest first, each no nearer than the one before.
        c.near_first = true;
        let near = places(&list(&c));
        assert_eq!(near[0], (first, Some(5)));
        assert_eq!(near.len(), named.len() - 1);
        assert!(near.windows(2).all(|w| w[0].1 <= w[1].1));
        // Ticked, it stays; put anew, it goes to the end.
        let row = |place| map::Row::Place {
            place,
            done: false,
            far: None,
        };
        map::choose(&row(first));
        assert!(checklist::place_had(first).done());
        assert_eq!(places(&list(&c))[0].0, first);
        map::order_anew();
        let anew = places(&list(&c));
        assert_eq!(anew[0].0, near[1].0);
        assert_eq!(anew.last().unwrap().0, first);
        // Some steps do not change the order, further off does.
        assert!(!map::order_old(&at(first, 20.0)));
        assert!(map::order_old(&at(second, 0.0)));
        map::me_for_tests(Some(at(second, 0.0)));
        assert_eq!(places(&list(&c))[0].0, second);
        map::choose(&row(first));
        map::me_for_tests(None);
        map::order_anew();
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        // It is kept in the settings' file.
        let read = |text: &str| parse_config(text).0.near_first;
        assert!(read("places_order = distance") && !read("places_order = name"));
        assert!(!read(""));
    }

    /// A trip goes on by itself: to the nearest thing not had, then the next
    /// one, past one skipped; a tour has ten and ends; another place guided
    /// to, or the guide stopped, ends it.
    #[test]
    fn a_trip_goes_from_one_place_to_the_next() {
        use trip::{Act, Kind, Of, Row};
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        guide::stop("another test");
        let d = map::data();
        let layer = d.layers.iter().find(|l| l.key == "flamingos").unwrap();
        let of = Of::Line("flamingos");
        let there = |place: usize, off: f32| Here {
            x: d.places[place].x + off,
            y: d.places[place].y,
            z: d.places[place].z.unwrap_or(0) as f32,
            ahead: (0.0, 1.0),
        };
        let far = |a: usize, b: usize| {
            (d.places[a].x - d.places[b].x).hypot(d.places[a].y - d.places[b].y)
        };
        let near = |from: usize, not: &[usize]| {
            (layer.places.clone())
                .filter(|p| !not.contains(p))
                .min_by(|&a, &b| far(from, a).total_cmp(&far(from, b)))
        };
        // Nobody knows where the player is: none can begin.
        map::me_for_tests(None);
        let not = [Row::Not(Kind::Route), Row::Not(Kind::Tour)];
        assert!(trip::rows(of) == not && !trip::go(Kind::Route, of));
        assert_eq!(Item::Trip(not[0].clone()).action(), None);
        let first = layer.places.start + 9;
        let at = there(first, 3.0);
        map::me_for_tests(Some(at));
        let go = [Row::Go(Kind::Route), Row::Go(Kind::Tour)];
        assert_eq!(trip::rows(of), go);
        assert!(trip::go(Kind::Route, of) && guide::to() == Some(first));
        let all = layer.places.len();
        let rows = trip::rows(of);
        let stop = |kind, at, of| Row::Stop { kind, at, of };
        assert_eq!(rows[0], stop(Kind::Route, all, all));
        let skip = Row::Skip {
            place: first,
            far: Some(3),
        };
        assert_eq!(rows[1..], [skip]);
        // (Another line's list can begin its own.)
        assert_eq!(trip::rows(Of::Line("murals"))[0], Row::Go(Kind::Route));
        // There, and not had: it waits, and goes on once it is had.
        assert!(guide_now(Some(there(first, 0.2))).is_some());
        checklist::place_ticked(first, true);
        // (Not while nobody knows where the player is.)
        assert!(guide_now(None).is_none() && guide::to() == Some(first));
        guide::ticked();
        assert!(guide_now(Some(at)).is_none());
        let second = near(first, &[first]).unwrap();
        assert_eq!(guide::to(), Some(second));
        assert_eq!(trip::rows(of)[0], stop(Kind::Route, all - 1, all));
        // Been to, and not had: the game would tell, it stays. (Not where it
        // was never read.)
        assert!(!map::by_hand(second));
        let begun = std::time::Instant::now();
        let pass = |place: usize, way: &[(f32, f32)]| {
            for &(off, secs) in way {
                let now = begun + Duration::from_secs_f32(secs);
                trip::passed(there(place, off), place, now);
            }
        };
        let been = [(9.0, 0.0), (5.0, 1.9), (5.0, 3.8), (30.0, 5.0), (65.0, 6.5)];
        let counts = || Some(checklist::Counts::default());
        checklist::set_for_tests(counts(), &[], checklist::Reading::Done);
        checklist::place_ticked(first, true);
        pass(second, &been);
        assert_eq!(guide::to(), Some(second));
        // An earlier save: the first is to be had again.
        checklist::place_ticked(first, false);
        assert_eq!(trip::rows(of)[0], stop(Kind::Route, all, all));
        checklist::place_ticked(first, true);
        assert_eq!(trip::rows(of)[0], stop(Kind::Route, all - 1, all));
        // Skipped, it is not come back to.
        trip::skip();
        let third = near(first, &[first, second]).unwrap();
        assert_eq!(guide::to(), Some(third));
        trip::skip();
        assert!(![Some(first), Some(second), Some(third)].contains(&guide::to()));
        // Another place guided to by hand ends it.
        guide::toggle(second);
        assert!(!trip::on() && guide::to() == Some(second));
        guide::toggle(second);
        assert!(!guiding());

        // The tour: ten, each once, then it is over.
        assert!(trip::go(Kind::Tour, of));
        for n in 1..=10 {
            assert_eq!(trip::rows(of)[0], stop(Kind::Tour, n, 10));
            let place = guide::to().unwrap();
            checklist::place_ticked(place, true);
            guide::ticked();
            guide_now(Some(there(place, 1.0)));
        }
        assert!(!guiding() && !trip::on());
        let done = |p: &usize| checklist::place_had(*p).done();
        assert_eq!(layer.places.clone().filter(done).count(), 11);

        // What nobody tells of: there, then gone, and it goes on; flown over
        // it does not.
        // (One whose tick counts for something: to the others none goes.)
        let open = checklist::places_open();
        let known = |&p: &usize| {
            open[p] && map::by_hand(p) && d.places[p].z.is_some() && !d.places[p].about
        };
        let quiet: Vec<usize> = (0..d.places.len()).filter(known).collect();
        println!("{} places nobody tells of", quiet.len());
        let start = quiet[0];
        map::set_for_tests(&[], &[d.layers[d.places[start].layer].key], &[]);
        map::me_for_tests(Some(there(start, 0.0)));
        assert!(trip::go(Kind::Route, Of::Page));
        assert_eq!(guide::to(), Some(start));
        // Flown over, driven by, or gone at once (a save loaded): it stays.
        let high = Here {
            z: there(start, 0.0).z + 80.0,
            ..there(start, 0.0)
        };
        for (me, secs) in [
            (high, 0.0),
            (high, 1.9),
            (high, 3.8),
            (there(start, 70.0), 5.0),
        ] {
            trip::passed(me, start, begun + Duration::from_secs_f32(secs));
        }
        pass(start, &[(20.0, 6.0), (0.0, 7.0), (20.0, 8.0), (65.0, 9.0)]);
        pass(
            start,
            &[(9.0, 20.0), (5.0, 21.9), (5.0, 23.8), (900.0, 24.0)],
        );
        pass(
            start,
            &[(9.0, 30.0), (5.0, 31.9), (5.0, 33.8), (65.0, 60.0)],
        );
        assert_eq!(guide::to(), Some(start));
        let later = been.map(|(off, secs)| (off, secs + 100.0));
        pass(start, &later);
        assert!(trip::on() && guide::to() != Some(start));
        assert!(!checklist::place_had(start).done());
        guide::stop("the test is over");
        assert!(!trip::on());

        // On the page: chosen, it begins, and its first row stays chosen.
        {
            let mut b = board();
            let was = (b.filter, b.line, b.deep, b.open);
            b.open = true;
            b.filter = Filter::Checklist;
            b.line = "flamingos";
            b.deep = true;
            map::me_for_tests(Some(at));
            b.refresh();
            let row = |b: &Board| b.items[b.selected].clone();
            let go = |i: &Item| *i == Item::Trip(Row::Go(Kind::Tour));
            b.selected = b.items.iter().position(go).unwrap();
            assert_eq!(
                b.items[b.selected].action(),
                Some(Action::Trip(Act::Go(Kind::Tour)))
            );
            assert!(b.choose() && trip::on());
            assert_eq!(row(&b), Item::Trip(stop(Kind::Tour, 1, 10)));
            b.selected += 1;
            let to = guide::to();
            assert!(b.choose() && guide::to() != to);
            assert!(matches!(row(&b), Item::Trip(Row::Skip { .. })));
            b.selected -= 1;
            assert!(b.choose() && !trip::on() && !guiding());
            assert_eq!(row(&b), Item::Trip(Row::Go(Kind::Route)));
            // On the map's tab both always stand, over the own route and the
            // first row chosen; a row stays chosen as its layers go on and off.
            map::set_for_tests(&[], &[], &[]);
            b.narrow(Filter::Map);
            let not = [Row::Not(Kind::Route), Row::Not(Kind::Tour)].map(Item::Trip);
            assert_eq!((&b.items[..2], b.selected), (&not[..], 3));
            assert!(matches!(row(&b), Item::Map(map::Row::Lock(_))));
            let whole = |i: &Item| matches!(i, Item::Map(map::Row::Whole { on: true, .. }));
            b.selected = b.items.iter().position(whole).unwrap();
            let chosen = row(&b);
            assert!(b.choose() && row(&b) == chosen);
            assert_eq!(b.items[0], Item::Trip(Row::Go(Kind::Route)));
            (b.filter, b.line, b.deep, b.open) = was;
            b.refresh();
        }
        // A store just robbed, which does not count yet: another one first,
        // and it is come back to once nothing else is left.
        map::cooldown::forget_for_tests();
        let stores = d.layers.iter().find(|l| l.key == "stickups").unwrap();
        let store = stores.places.start;
        map::me_for_tests(Some(there(store, 1.0)));
        assert!(trip::go(Kind::Route, Of::Line("stickups")));
        let robbed = guide::to().unwrap();
        map::me_for_tests(Some(there(robbed, 1.0)));
        assert!(!trip::later(there(robbed, 1.0), robbed));
        map::cooldown::set(robbed, true);
        guide::ticked();
        assert!(guide_now(Some(there(robbed, 1.0))).is_none());
        let other = guide::to().unwrap();
        assert!(trip::on() && other != robbed);
        for p in stores.places.clone() {
            map::cooldown::set(p, true);
        }
        assert!(!trip::later(there(other, 1.0), other));
        guide::stop("the test is over");
        map::cooldown::forget_for_tests();
        // Nothing tells of most arcade machines, whose ticks count for
        // nothing: none is gone to.
        assert!(trip::go(Kind::Route, Of::Line("arcade")));
        let machine = &d.places[guide::to().unwrap()];
        assert!(!machine.step.is_empty() || !machine.game.is_empty());
        guide::stop("the test is over");
        // The story and its people have none.
        for line in ["story", "tasks", "strangers"] {
            assert!(trip::rows(Of::Line(line)).is_empty(), "{line}");
        }
        map::me_for_tests(None);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
    }

    /// All of a line driven through, 20 m at a time as the game tells where
    /// the player is: each thing is gone to once, the nearest one next, and
    /// the trip ends with the last.
    #[test]
    fn a_route_is_driven_to_its_end() {
        use trip::{Kind, Of};
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = Some(checklist::Counts::default());
        checklist::set_for_tests(counts, &[], checklist::Reading::Done);
        guide::stop("another test");
        let d = map::data();
        let layer = d.layers.iter().find(|l| l.key == "flamingos").unwrap();
        let start = &d.places[layer.places.start];
        let mut me = Here {
            x: start.x + 500.0,
            y: start.y - 800.0,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        map::me_for_tests(Some(me));
        assert!(trip::go(Kind::Route, Of::Line("flamingos")));
        let (mut been, mut steps) = (Vec::new(), 0);
        while let Some(to) = guide::to() {
            let p = &d.places[to];
            assert!(!been.contains(&to), "{} again", p.key);
            let far = |q: &map::Place| (q.x - me.x).hypot(q.y - me.y);
            let left = layer.places.clone().filter(|i| !been.contains(i));
            let nearest = left.map(|i| far(&d.places[i])).fold(f32::MAX, f32::min);
            assert!(far(p) <= nearest + 0.5, "{}: not the nearest", p.key);
            while (p.x - me.x).hypot(p.y - me.y) > 1.0 {
                let (dx, dy) = (p.x - me.x, p.y - me.y);
                let part = (20.0 / dx.hypot(dy)).min(1.0);
                (me.x, me.y) = (me.x + dx * part, me.y + dy * part);
                me.z = p.z.unwrap_or(0) as f32;
                map::me_for_tests(Some(me));
                guide_now(Some(me));
                steps += 1;
                assert_eq!(guide::to(), Some(to), "it stays the one gone to");
            }
            been.push(to);
            checklist::place_ticked(to, true);
            guide::ticked();
            guide_now(Some(me));
        }
        println!("{} things in {steps} steps", been.len());
        assert_eq!(been.len(), layer.places.len());
        assert!(!trip::on() && !guiding());
        map::me_for_tests(None);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
    }

    /// The lines of named things too: by name under their headings, by how
    /// far they are one after the other, those without a place last. The
    /// story and its people stay as they go.
    #[test]
    fn a_lines_named_things_are_put_by_how_far_they_are() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let d = map::data();
        let mut c = config().clone();
        c.lang = Lang::En;
        let steps = |items: &[Item]| -> Vec<(usize, String, Option<u32>)> {
            (items.iter())
                .filter_map(|i| match i {
                    Item::Step(s) => Some((s.n, s.place_key(), s.far)),
                    _ => None,
                })
                .collect()
        };
        for line in [
            "standout", "variants", "drones", "stickups", "banks", "golf",
        ] {
            let list = |c: &Config, query: &str| checklist::steps(c, query, line).1;
            let ordered = |items: &[Item]| items.iter().any(|i| matches!(i, Item::Order(_)));
            map::order_anew();
            map::me_for_tests(None);
            c.near_first = true;
            let named = list(&c, "");
            assert!(!ordered(&named), "{line}");
            assert!(steps(&named).iter().all(|s| s.2.is_none()));
            // Beside the last thing of the line that has a place.
            let has = |s: &&checklist::Step| map::place_of_step(&s.key_for_tests()).is_some();
            let last = checklist::steps_for_tests(line).iter().rfind(has).unwrap();
            let place = &d.places[map::place_of_step(&last.key_for_tests()).unwrap()];
            map::me_for_tests(Some(Here {
                x: place.x + 5.0,
                y: place.y,
                z: 0.0,
                ahead: (0.0, 1.0),
            }));
            c.near_first = false;
            let by_name = list(&c, "");
            assert!(by_name.contains(&Item::Order(false)), "{line}");
            assert_eq!(steps(&by_name), steps(&named), "{line}");
            c.near_first = true;
            let items = list(&c, "");
            assert!(items.contains(&Item::Order(true)), "{line}");
            assert!(!items.iter().any(|i| matches!(i, Item::Head(_))), "{line}");
            let near = steps(&items);
            assert_eq!(near.len(), checklist::steps_for_tests(line).len(), "{line}");
            assert!(near[0].2.is_some_and(|m| m <= 5), "{line}");
            let far = |s: &(usize, String, Option<u32>)| s.2.unwrap_or(u32::MAX);
            assert!(near.windows(2).all(|w| far(&w[0]) <= far(&w[1])), "{line}");
            // Searched, the nearest is first still.
            let word = last.name(Lang::En).to_lowercase();
            assert!((steps(&list(&c, &word)).iter()).any(|s| s.1 == last.key_for_tests()));
        }
        for line in ["story", "tasks", "strangers"] {
            let items = checklist::steps(&c, "", line).1;
            assert!(!items.iter().any(|i| matches!(i, Item::Order(_))), "{line}");
            assert!(steps(&items).iter().all(|s| s.2.is_none()), "{line}");
        }
        map::me_for_tests(None);
        map::order_anew();
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
    }

    /// Writes the map's pages as PNG files into
    /// `VODKA_ACHIEVEMENTS_PREVIEW_MAP` (a folder), as its buttons show them.
    /// The statistics' page in English on a PlayStation pad, with made-up
    /// figures, two of its groups, as `stats-<group>.png` in `STATS_PNG` (a
    /// folder; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn the_statistics_as_a_picture() {
        let Some(dir) = std::env::var_os("STATS_PNG").map(PathBuf::from) else {
            return;
        };
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        struct Shots(PathBuf);
        impl Host for Shots {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn profile(&self) -> [Option<f32>; 2] {
                [Some(-52.5), Some(-24.0)]
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        let data = std::env::temp_dir().join("stats-picture-data");
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        let got: String = (1..=24)
            .map(|id| format!("{id} 100 1766000000\n"))
            .collect();
        std::fs::write(data.join(FILE), got).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        set_host(Box::leak(Box::new(Shots(data))));
        change_config(|c| c.lang = Lang::En, "language", "en");
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let counts = checklist::Counts {
            stats: stats_page::sample_for_tests(),
            ..checklist::Counts::default()
        };
        checklist::set_for_tests(Some(counts), &[], checklist::Reading::Done);
        page_key_pressed();
        board_input(0);
        for group in ["people", "travel"] {
            {
                let mut b = board();
                b.device = Device::PlayStation;
                b.narrow(Filter::Stats);
                let at = |i: &Item| matches!(i, Item::StatGroup(g) if g.key == group);
                b.selected = b.items.iter().position(at).unwrap();
                b.group = group;
                b.refresh();
                b.settle(true);
            }
            show_board();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            let image = painter(1920, 1080).unwrap();
            png(
                &dir.join(format!("stats-{group}.png")),
                image.width,
                image.height,
                &shown(&image),
            );
        }
        board().close();
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
    }

    /// The list with how many players have each achievement, in every
    /// language, on a screen on its side too, as PNG files in `PLAYERS_PNG`
    /// (a folder; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes pictures to look at"]
    fn how_many_players_have_them_as_pictures() {
        let Some(dir) = std::env::var_os("PLAYERS_PNG").map(PathBuf::from) else {
            return;
        };
        struct Game;
        impl Host for Game {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, _: &str) -> Option<PathBuf> {
                None
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::Pad)
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, _: Painter) {}
            fn hide_board(&self) {}
        }
        std::fs::create_dir_all(&dir).unwrap();
        set_host(&Game);
        let got: Progress = [(1, 100), (2, 100), (19, 100), (34, 71), (13, 20), (30, 4)]
            .into_iter()
            .map(|(id, percent)| {
                let when = u64::from(percent == 100) * 1_798_000_000;
                (id, Got { percent, when })
            })
            .collect();
        for lang in Lang::ALL {
            let config = Config {
                lang,
                total: 55,
                ..Config::default()
            };
            let names = parse_names(built_in_names(0x7952_987A, lang).unwrap());
            for (w, h) in [(1920, 1080), (1080, 1920)] {
                let icons = BTreeMap::new();
                let d = data_for(
                    &got,
                    &config,
                    &names,
                    Hidden::Folded,
                    1,
                    Device::Xbox,
                    icons,
                );
                let image = paint_board(&d, w, h).expect("the list");
                welcome::tests_png(
                    &dir.join(format!("{}-{w}.png", lang.code())),
                    image.width,
                    image.height,
                    &image.pixels,
                );
                // In Polish in each theme too.
                for theme in IconTheme::ALL {
                    if lang != Lang::Pl || w < h {
                        break;
                    }
                    let mut config = config.clone();
                    config.icon_theme = theme;
                    let none = BTreeMap::new();
                    let hidden = Hidden::Folded;
                    let d = data_for(&got, &config, &names, hidden, 1, Device::Xbox, none);
                    let image = paint_board(&d, w, h).expect("the list");
                    let to = dir.join(format!("motyw-{}.png", theme.name()));
                    welcome::tests_png(&to, image.width, image.height, &image.pixels);
                }
            }
        }
    }

    /// The checklist's page in Polish at 1920x1080 on a PlayStation pad,
    /// with what is nearby over the lines near their end, a place of it
    /// chosen (its photo on the map), as `poblizu.png` in `NEARBY_PNG` (a
    /// folder; `NEARBY_LANG=en`: in English; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn nearby_in_the_checklist_as_a_picture() {
        let Some(dir) = std::env::var_os("NEARBY_PNG").map(PathBuf::from) else {
            return;
        };
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        static AT: Mutex<Option<Here>> = Mutex::new(None);
        struct Shots(PathBuf);
        impl Host for Shots {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn here(&self) -> Option<Here> {
                *AT.lock().unwrap()
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        let data = std::env::temp_dir().join("nearby-picture-data");
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        set_host(Box::leak(Box::new(Shots(data))));
        match std::env::var("NEARBY_LANG").as_deref() {
            Ok("en") => change_config(|c| c.lang = Lang::En, "language", "en"),
            _ => change_config(|c| c.lang = Lang::Pl, "language", "pl"),
        }
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        // Where the most is nearby, of the places with a photo.
        let d = map::data();
        let c = config();
        let at = |p: &map::Place, rise: f32| Here {
            x: p.x + 12.0,
            y: p.y - 30.0,
            z: p.z.unwrap_or(0) as f32 - rise,
            ahead: (0.0, 1.0),
        };
        let many = |i: usize| corner::near(&at(&d.places[i], 0.0), c, 50).len();
        let best = (0..d.places.len())
            .filter(|&i| !map::photos_of(i).is_empty() && d.places[i].z.is_some())
            .step_by(7)
            .max_by_key(|&i| many(i))
            .unwrap();
        *AT.lock().unwrap() = Some(at(&d.places[best], 28.0));
        let settle = || {
            map::settle_for_tests();
            show_map();
        };
        page_key_pressed();
        board_input(0);
        {
            let mut b = board();
            b.device = Device::PlayStation;
            b.narrow(Filter::Checklist);
            let photo =
                |i: &Item| matches!(i, Item::Near(n) if !map::photos_of(n.place).is_empty());
            let near = |i: &Item| matches!(i, Item::Near(_));
            let at = b.items.iter().position(photo);
            b.selected = at.or_else(|| b.items.iter().position(near)).unwrap();
            b.settle(true);
            // (From the top, the heading over them showing.)
            b.scroll = 0.0;
        }
        show_board();
        let (w, h) = (1920, 1080);
        settle();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        painter(w, h);
        show_board();
        settle();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        let image = painter(w, h).unwrap();
        png(
            &dir.join("poblizu.png"),
            image.width,
            image.height,
            &shown(&image),
        );
        // A line's places by name, then with the nearest first.
        for (near, name) in [
            (false, "nazwa.png"),
            (true, "odleglosc.png"),
            (true, "trasa.png"),
            (true, "objazd.png"),
        ] {
            {
                let mut b = board();
                if name == "trasa.png" {
                    trip::go(trip::Kind::Route, trip::Of::Line("flamingos"));
                }
                if name == "objazd.png" {
                    trip::go(trip::Kind::Tour, trip::Of::Line("flamingos"));
                    trip::skip();
                }
                b.line = "flamingos";
                b.deep = false;
                b.refresh();
                b.go_in();
                let at = |b: &Board| b.items.iter().position(|i| matches!(i, Item::Order(_)));
                b.selected = at(&b).unwrap();
                if near && !trip::on() {
                    assert!(b.choose());
                }
                assert_eq!(b.items[b.selected], Item::Order(near));
                if trip::on() {
                    b.selected += if name == "trasa.png" { 1 } else { 2 };
                }
                b.settle(true);
            }
            show_board();
            settle();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            painter(w, h);
            show_board();
            settle();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            let image = painter(w, h).unwrap();
            png(&dir.join(name), image.width, image.height, &shown(&image));
        }
        board().close();
        // The arrow over the game, three times as large: level, to a place
        // 30 m up 10 m ahead, and to one 20 m down 15 m ahead.
        let images: Vec<Image> = [(40, 0), (10, 30), (20, -20)]
            .into_iter()
            .map(|(metres, rise)| {
                let turn = guide::STEPS / 12;
                let arrow = guide::Arrow {
                    turn,
                    metres,
                    rise,
                    spot: None,
                };
                guide::guide_picture(arrow, 3240).unwrap()
            })
            .collect();
        let gap = 40;
        let w: u32 = images.iter().map(|i| i.width + gap).sum::<u32>() + gap;
        let h = images.iter().map(|i| i.height).max().unwrap() + 2 * gap;
        let mut rgb = vec![[0x40, 0x40, 0x46]; (w * h) as usize];
        let mut x0 = gap;
        for image in &images {
            let px = shown(image);
            for y in 0..image.height {
                for x in 0..image.width {
                    let to = ((y + gap) * w + x0 + x) as usize;
                    rgb[to] = px[(y * image.width + x) as usize];
                }
            }
            x0 += image.width + gap;
        }
        png(&dir.join("strzalka-3d.png"), w, h, &rgb);
    }

    /// The notice of a line that went up, in each theme and each language, and
    /// of one that is whole, as pictures in `LINE_PNG` (a folder; by default
    /// the builds' folder of pictures; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes pictures to look at"]
    fn a_line_that_went_up_as_pictures() {
        let dir = std::env::var_os("LINE_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let rose = |whole, best_now| checklist::Rose {
            key: "standout",
            have: if whole { 281 } else { 3 },
            of: 281,
            by: 1,
            whole,
            lines: (12, 42),
            today: 3,
            best: 3,
            best_now,
        };
        let write = |name: &str, config: Config, rose| {
            let data = NoticeData {
                notice: Notice::Line(Box::new(rose)),
                config,
                ..sample_data(Config::default())
            };
            let image = paint_notice(&data, 1920, 1080).unwrap();
            let name = dir.join(format!("line-{name}.png"));
            png(&name, image.width, image.height, &shown(&image));
        };
        for theme in NoticeTheme::ALL {
            let config = Config {
                theme,
                lang: Lang::Pl,
                ..Config::default()
            };
            write(
                &format!("theme-{}", theme.short()),
                config.clone(),
                rose(false, false),
            );
            write(
                &format!("theme-{}-whole", theme.short()),
                config,
                rose(true, true),
            );
        }
        for icon_theme in IconTheme::ALL {
            let config = Config {
                icon_theme,
                lang: Lang::Pl,
                ..Config::default()
            };
            let of = icon_theme.name();
            write(&format!("look-{of}"), config.clone(), rose(false, false));
            write(&format!("look-{of}-whole"), config, rose(true, true));
        }
        for lang in Lang::ALL {
            let config = Config {
                lang,
                ..Config::default()
            };
            write(
                &format!("lang-{}", lang.code()),
                config.clone(),
                rose(false, false),
            );
            write(
                &format!("lang-{}-whole", lang.code()),
                config,
                rose(true, true),
            );
        }
    }

    /// The checklist's page in Polish with what is nearby where many places
    /// say where they are (on a roof, in a garage...), one of them chosen
    /// (its card on the map), and the corner's card of them beside it, as
    /// `tagi.png` in `TAGS_PNG` (a folder; by default the builds' folder of
    /// pictures; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn where_places_are_as_a_picture() {
        let dir = std::env::var_os("TAGS_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        static AT: Mutex<Option<Here>> = Mutex::new(None);
        struct Shots(PathBuf);
        impl Host for Shots {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn here(&self) -> Option<Here> {
                *AT.lock().unwrap()
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        let data = std::env::temp_dir().join("tags-picture-data");
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        set_host(Box::leak(Box::new(Shots(data))));
        change_config(|c| c.lang = Lang::Pl, "language", "pl");
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        // Where the most nearby say where they are, by a place that does.
        let d = map::data();
        let c = config();
        let at = |p: &map::Place| Here {
            x: p.x + 12.0,
            y: p.y - 30.0,
            z: p.z.unwrap_or(0) as f32,
            ahead: (0.0, 1.0),
        };
        // (Kinds of them, then how many, by a place on a roof.)
        let told = |n: &[corner::Near]| {
            let spots: Vec<_> = n.iter().filter_map(|n| map::spot(n.place)).collect();
            let roofs = spots.iter().filter(|&&s| s == map::Spot::Roof).count();
            let mut kinds = spots.clone();
            kinds.dedup();
            (roofs.min(1), kinds.len(), spots.len())
        };
        let best = (0..d.places.len())
            .filter(|&i| map::spot(i) == Some(map::Spot::Roof))
            .max_by_key(|&i| told(&corner::near(&at(&d.places[i]), c, checklist::NEAR_ROWS)))
            .unwrap();
        let here = at(&d.places[best]);
        *AT.lock().unwrap() = Some(here);
        let settle = || {
            map::settle_for_tests();
            show_map();
        };
        page_key_pressed();
        board_input(0);
        {
            let mut b = board();
            b.device = Device::PlayStation;
            b.narrow(Filter::Checklist);
            let roof = |i: &Item| matches!(i, Item::Near(n) if map::spot(n.place) == Some(map::Spot::Roof));
            let tagged = |i: &Item| matches!(i, Item::Near(n) if map::spot(n.place).is_some());
            let roof = b.items.iter().position(roof);
            b.selected = roof.or_else(|| b.items.iter().position(tagged)).unwrap();
            b.settle(true);
            b.scroll = 0.0;
        }
        show_board();
        let (w, h) = (1920, 1080);
        settle();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        painter(w, h);
        show_board();
        settle();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        let page = painter(w, h).unwrap();
        board().close();
        // The corner's card, twice as large, at the right.
        let near = corner::near(&here, c, 5);
        let card = corner::nearby_for_tests(near, 2160).unwrap();
        let gap = 40;
        let (cw, ch) = (
            page.width + card.width + 3 * gap,
            page.height.max(card.height) + 2 * gap,
        );
        let mut rgb = vec![[0x2a, 0x2e, 0x36]; (cw * ch) as usize];
        for (image, x0) in [(&page, gap), (&card, page.width + 2 * gap)] {
            let px = shown(image);
            for y in 0..image.height {
                for x in 0..image.width {
                    rgb[((y + gap) * cw + x0 + x) as usize] = px[(y * image.width + x) as usize];
                }
            }
        }
        png(&dir.join("tagi.png"), cw, ch, &rgb);
    }

    /// The map's list locked: what changes the layers does nothing, a place
    /// a search finds shows by itself, and a copy of the progress brings the
    /// lock, the layers and the ticks back. The locked list is drawn as
    /// `blokada.png` in `TAGS_PNG` (a folder; by default the builds' folder
    /// of pictures; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes files of its own, and a picture to look at"]
    fn the_lock_and_the_copy_of_it() {
        let dir = std::env::var_os("TAGS_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        struct Files(PathBuf);
        impl Host for Files {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        let data = std::env::temp_dir().join("lock-test-data");
        let _ = std::fs::remove_dir_all(&data);
        std::fs::create_dir_all(&data).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        set_host(Box::leak(Box::new(Files(data))));
        change_config(|c| c.lang = Lang::Pl, "language", "pl");
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let d = map::data();
        let rows = |query: &str| -> Vec<map::Row> {
            let of = |i| match i {
                Item::Map(row) => Some(row),
                _ => None,
            };
            let all = map::rows(query, Lang::Pl);
            all.into_iter().filter_map(of).collect()
        };
        let kept = || String::from_utf8(store::read(checklist::FILE).unwrap()).unwrap();

        // One choice for both maps: changed on either, it is on both; what the
        // game marks itself is the tab's alone.
        let of = |key: &str| d.layers.iter().position(|l| l.key == key).unwrap();
        let (styles, food) = (of("styles"), of("food"));
        assert!(config().same_filter && map::games_own(food) && !map::games_own(styles));
        map::set_for_tests(&[], &["flamingos", "food"], &[]);
        map::over_layer(styles);
        map::over_hide();
        assert!(map::layers_on(false).contains(&styles) && map::layers_on(false).contains(&food));
        assert!(!map::layers_on(true).contains(&food));
        assert_eq!(map::choose(&map::Row::HideDone(true)), map::Did::Changed);
        assert!(!map::over_for().1 && kept().contains("@layer/styles"));
        assert_eq!(
            map::choose(&map::Row::Whole {
                group: None,
                on: false
            }),
            map::Did::Changed
        );
        assert!(map::layers_on(false).is_empty() && map::layers_on(true).is_empty());
        map::over_lock();
        assert_eq!(map::choose(&map::Row::Lock(true)), map::Did::Changed);
        assert!(!map::over_locked());
        // What lies about was among the stashes up to 6.0: who had them on
        // has its own layers too; chosen since, only what was.
        for (gear, on) in [(None, 5), (Some("@map/gear"), 1)] {
            let kept = ["@map/chosen", "@layer/stashes"].into_iter().chain(gear);
            checklist::set_flags(&kept.map(str::to_owned).collect::<Vec<_>>());
            map::choices_restored();
            assert_eq!(map::layers_on(false).len(), on);
        }
        // Of two different ones, as kept up to 5.2.0: what either showed.
        checklist::set_flags(
            &[
                "@map/chosen",
                "@layer/styles",
                "@layer/food",
                "@map/hide-done",
                "@game/chosen",
                "@game/waink",
            ]
            .map(str::to_owned),
        );
        map::choices_restored();
        assert_eq!(map::over_for().0.len(), 2);
        assert_eq!((map::layers_on(false).len(), map::over_for().1), (3, false));
        // With a filter for each.
        change_config(|c| c.same_filter = false, "same_filter", "off");
        map::set_for_tests(&[d.groups[0].key], &["flamingos"], &[]);
        assert_eq!(rows("")[1], map::Row::Lock(false));
        assert_eq!(map::choose(&map::Row::Lock(false)), map::Did::Changed);
        assert!(kept().contains("@map/locked") && kept().contains("@layer/flamingos"));
        // The game's map has a choice of its own, begun with the tab's.
        let waink = d.layers.iter().position(|l| l.key == "waink").unwrap();
        let flamingos = d.layers.iter().position(|l| l.key == "flamingos").unwrap();
        assert!(kept().contains("@game/flamingos") && !kept().contains("@game/locked"));
        let tab = map::layers_on(false);
        map::over_layer(waink);
        map::over_layer(flamingos);
        map::over_hide();
        map::over_lock();
        map::over_layer(flamingos);
        assert_eq!((map::over_for().0, map::over_for().1), (vec![waink], true));
        assert!(kept().contains("@game/waink") && !kept().contains("@game/flamingos"));
        assert!(!kept().contains("@layer/waink") && !kept().contains("@map/hide-done"));
        assert_eq!(
            (map::layers_on(false), map::layers_on(true)),
            (tab, vec![waink])
        );
        // It is read again as it was kept.
        map::choices_restored();
        assert_eq!((map::over_for().0, map::over_for().1), (vec![waink], true));
        assert!(map::over_locked());
        // Kept by 5.0.0, for both maps at once: both begin with that.
        let flags: Vec<String> = (checklist::flags().into_iter())
            .filter(|k| !k.starts_with("@game/"))
            .collect();
        checklist::set_flags(&flags);
        map::choices_restored();
        // (The tab changed first: the game's map begins with what was.)
        assert_eq!(map::choose(&map::Row::Lock(true)), map::Did::Changed);
        assert!(map::over_locked() && kept().contains("@game/locked"));
        // All of ours go from the open map, though it is locked, and are there
        // again as they were; what is chosen, and the minimap, stay.
        let chosen = map::over_for();
        assert!(!map::over_hidden() && !kept().contains("@game/hidden"));
        map::over_hidden_switch();
        assert!(map::over_hidden() && kept().contains("@game/hidden"));
        map::choices_restored();
        assert!(map::over_hidden() && map::over_locked());
        assert_eq!(map::over_for().0, chosen.0);
        assert!(!map_page::found_for_tests(false) && map_page::found_for_tests(true));
        map::over_hidden_switch();
        assert!(!map::over_hidden() && !kept().contains("@game/hidden"));
        assert!(map_page::found_for_tests(false));
        assert_eq!(map::choose(&map::Row::Lock(false)), map::Did::Changed);
        assert_eq!(map::over_for().0, vec![flamingos]);
        assert!(map::over_locked());
        map::over_lock();
        assert!(kept().contains("@map/locked") && !kept().contains("@game/locked"));
        // Each of the list that changes what shows does nothing.
        let before = rows("");
        let mut stopped = 0;
        for row in before.iter().filter(|r| r.locked()) {
            assert_eq!(map::choose(row), map::Did::Nothing);
            assert_eq!(Item::Map(row.clone()).action(), None);
            stopped += 1;
        }
        assert!(stopped > 5, "{stopped}");
        assert_eq!(rows(""), before);
        // A heading folds as ever.
        let head = before.iter().find(|r| r.unfolded().is_some()).unwrap();
        assert_eq!(map::choose(head), map::Did::Folded);
        assert_eq!(map::choose(head), map::Did::Folded);
        // A place found shows, and its layer is as it was.
        let place = d
            .layers
            .iter()
            .find(|l| l.key == "waink")
            .unwrap()
            .places
            .start;
        let (own, was) = (d.layers[d.places[place].layer].key, kept());
        map::relist(Filter::Map, "");
        assert_eq!(map::choose(&map::Row::Spot(place)), map::Did::Entered);
        map::relist(Filter::Map, "");
        assert_eq!(map::scene().chosen, Some(place));
        assert!(map::scene().lists.pins.iter().any(|p| p.0 == place));
        assert_eq!(
            map::scene()
                .lists
                .pins
                .iter()
                .filter(|p| d.layers[d.places[p.0].layer].key == own)
                .count(),
            1
        );
        assert_eq!(kept(), was);

        // A copy, everything changed, and the copy put back.
        checklist::place_ticked(place, true);
        let was = kept();
        assert!(copies::keep(copies::Kind::Hand).is_some());
        assert_eq!(copies::count(1), 1);
        checklist::place_ticked(place, false);
        map::choose(&map::Row::Lock(true));
        map::choose(&map::Row::Whole {
            group: None,
            on: false,
        });
        assert!(!kept().contains("@map/locked") && !kept().contains("@layer/flamingos"));
        let changed = kept();
        assert!(copies::restore_first());
        assert_eq!(kept(), was);
        assert!(checklist::place_had(place).done());
        assert_eq!(rows("")[1], map::Row::Lock(true));
        // What was there before is in a copy of its own, and comes back.
        assert_eq!(copies::count(1), 2);
        assert!(copies::restore_first());
        assert_eq!(kept(), changed);
        assert!(copies::restore_first());
        assert_eq!(kept(), was);

        page_key_pressed();
        board_input(0);
        board().narrow(Filter::Map);
        board().selected = 0;
        show_board();
        map::settle_for_tests();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        painter(1920, 1080);
        show_board();
        map::settle_for_tests();
        let painter = SHOWN.lock().unwrap().clone().unwrap();
        let page = painter(1920, 1080).unwrap();
        board().close();
        png(
            &dir.join("blokada.png"),
            page.width,
            page.height,
            &shown(&page),
        );
    }

    /// The corner's card in Polish with a knife flight called by its own
    /// name (its kind's tag at the right), a safe (called by what it is:
    /// no tag) and a place on a roof, twice as large, as `poblizu-tagi.png`
    /// in `TAGS_PNG` (a folder; by default the builds' folder of pictures;
    /// with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn nearby_tags_as_a_picture() {
        let dir = std::env::var_os("TAGS_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        change_config(|c| c.lang = Lang::Pl, "language", "pl");
        let d = map::data();
        let of = |key: &str| {
            d.layers
                .iter()
                .find(|l| l.key == key)
                .unwrap()
                .places
                .clone()
        };
        let tagged = |i: &usize| corner::kind_tag(Lang::Pl, *i, &map::place_name(Lang::Pl, *i));
        let knife = of("knife").find(|i| tagged(i).is_some()).unwrap();
        let roof = (0..d.places.len())
            .filter(|&i| map::spot(i) == Some(map::Spot::Roof))
            .find(|i| tagged(i).is_some())
            .unwrap();
        let near = [
            (knife, 40, Some(30), 4),
            (of("safes").start, 85, None, 20),
            (roof, 120, Some(12), 36),
        ]
        .map(|(place, far, rise, turn)| corner::Near {
            place,
            far,
            turn,
            rise,
        })
        .to_vec();
        let card = corner::nearby_for_tests(near, 2160).unwrap();
        let gap = 40;
        let (cw, ch) = (card.width + 2 * gap, card.height + 2 * gap);
        let mut rgb = vec![[0x2a, 0x2e, 0x36]; (cw * ch) as usize];
        let px = shown(&card);
        for y in 0..card.height {
            for x in 0..card.width {
                rgb[((y + gap) * cw + gap + x) as usize] = px[(y * card.width + x) as usize];
            }
        }
        png(&dir.join("poblizu-tagi.png"), cw, ch, &rgb);
    }

    /// The map's pins in Vice City's downtown (cash machines, bars, food,
    /// shops and the like, ice cream, crates, safes, hold-ups), a crate and
    /// a safe done, a hold-up robbed and an ice cream chosen, with their
    /// layers' signs as the list has them, as `<ICONS_NAME>.png` (by default
    /// `ikony-nowe`) in `ICONS_PNG` (a folder; by default the builds' folder
    /// of pictures; with `cargo test -- --ignored`).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn signs_as_a_picture() {
        let dir = std::env::var_os("ICONS_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            PathBuf::from,
        );
        let name = std::env::var("ICONS_NAME").unwrap_or_else(|_| "ikony-nowe".into());
        std::fs::create_dir_all(&dir).unwrap();
        let (x, y, m, k) = (-900.0, 220.0, 1.0, 1.5);
        let (w, h) = (1500, 960);
        let d = map::data();
        let near = |key: &str| {
            let l = d.layers.iter().find(|l| l.key == key).unwrap();
            let mut of: Vec<usize> = l.places.clone().collect();
            let far = |i: &usize| (d.places[*i].x - x).abs() + (d.places[*i].y - y).abs();
            of.sort_by(|a, b| far(a).total_cmp(&far(b)));
            of
        };
        let done = [near("lootboxes")[0], near("safes")[0]];
        let robbed = [near("stickups")[0]];
        let layers = [
            "atms",
            "bars",
            "food",
            "clothes",
            "transit",
            "fuel",
            "scoops",
            "lootboxes",
            "safes",
            "stickups",
        ];
        let px = map_page::signs_for_tests(
            (x, y),
            m,
            (w, h),
            k,
            &layers,
            (&done, &robbed, &[]),
            Some(near("scoops")[0]),
            accent_of(&Config::default()),
        );
        let rgb: Vec<[u8; 3]> = px
            .iter()
            .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
            .collect();
        png(&dir.join(format!("{name}.png")), w, h, &rgb);
        // And every sign in each theme, both ways, as `<ICONS_NAME>-<theme>.png`.
        for theme in IconTheme::ALL {
            let (w, px) = map_page::every_sign_for_tests(theme, 1.5);
            let rgb: Vec<[u8; 3]> = px
                .iter()
                .map(|&p| [(p >> 16) as u8, (p >> 8) as u8, p as u8])
                .collect();
            let h = rgb.len() as u32 / w;
            let theme = theme.name();
            png(&dir.join(format!("{name}-{theme}.png")), w, h, &rgb);
        }
    }

    #[test]
    #[ignore]
    fn preview_map() {
        let Some(dir) = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_MAP").map(PathBuf::from)
        else {
            return;
        };
        static SHOWN: Mutex<Option<Painter>> = Mutex::new(None);
        struct Shots(PathBuf);
        impl Host for Shots {
            fn marks_at_once(&self) -> bool {
                true
            }
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, name: &str) -> Option<PathBuf> {
                Some(self.0.join(name))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
            }
            fn last_input(&self) -> Option<LastInput> {
                Some(LastInput::PlayStationPad)
            }
            fn set_toast_anchor(&self, _: u8) {}
            fn show_toast(&self, _: Painter) {}
            fn slide_toast(&self, _: u32) {}
            fn hide_toast(&self) {}
            fn show_board(&self, painter: Painter) {
                *SHOWN.lock().unwrap() = Some(painter);
            }
            fn hide_board(&self) {}
        }
        set_host(Box::leak(Box::new(Shots(dir.join("data")))));
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let settle = || {
            map::settle_for_tests();
            show_map();
        };
        let save = |name: &str, (w, h): (u32, u32)| {
            settle();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            painter(w, h);
            // (The page now knows the output's size.)
            show_board();
            settle();
            let painter = SHOWN.lock().unwrap().clone().unwrap();
            let image = painter(w, h).unwrap();
            let file = dir.join(format!("{name}.png"));
            png(&file, image.width, image.height, &shown(&image));
        };
        let big = (2560, 1440);
        let tap = |bits: &[u32]| {
            for &bit in bits {
                board_input(bit);
                settle();
                board_input(0);
            }
        };
        page_key_pressed();
        board_input(0);
        let line = |key: &str| {
            {
                let mut b = board();
                b.narrow(Filter::Checklist);
                let is = |i: &Item| matches!(i, Item::Goal(g) if g.line.key == key);
                b.selected = b.items.iter().position(is).unwrap();
                b.settle(true);
            }
            show_board();
            save(&format!("line-{key}"), big);
        };
        checklist::unfold_for_tests([true; 4]);
        line("flamingos");
        tap(&[NAV_RIGHT]);
        save("flamingos-in", big);
        tap(&[NAV_CONFIRM, NAV_RIGHT]);
        save("flamingos-ticked", big);
        // The arrow over the game to the chosen place: offered, then had.
        let place = map::scene().chosen.unwrap();
        let p = &map::data().places[place];
        let near = |dx: f32, dy: f32, ahead: (f32, f32)| Here {
            x: p.x + dx,
            y: p.y + dy,
            z: p.z.unwrap_or(0) as f32,
            ahead,
        };
        map::me_for_tests(Some(near(-300.0, -400.0, (0.0, 1.0))));
        // To one that is done too; it goes on while that stays so.
        assert!(checklist::place_had(place).done());
        tap(&[NAV_GUIDE]);
        assert!(guiding());
        assert!(guide_now(Some(near(-300.0, -400.0, (0.0, 1.0)))).is_some());
        save("guide-done", big);
        tap(&[NAV_GUIDE]);
        assert!(!guiding());
        checklist::place_ticked(place, false);
        save("guide-offer", big);
        tap(&[NAV_GUIDE]);
        assert!(guiding());
        save("guide-on", big);
        save("guide-on-720", (1280, 720));
        for (name, me) in [
            ("ahead-right", near(-300.0, -400.0, (0.0, 1.0))),
            ("behind", near(0.0, 2_345.0, (0.0, 1.0))),
            ("left", near(40.0, 0.0, (0.0, 1.0))),
        ] {
            let arrow = guide_now(Some(me)).unwrap();
            for (h, at) in [(1440, ""), (720, "-720")] {
                let image = guide_picture(arrow, h).unwrap();
                let file = dir.join(format!("guide-arrow-{name}{at}.png"));
                png(&file, image.width, image.height, &shown(&image));
            }
        }
        // There, it ends; and it is taken back as it is had.
        assert!(guide_now(Some(near(0.3, 0.4, (1.0, 0.0)))).is_none());
        assert!(!guiding());
        tap(&[NAV_GUIDE, NAV_GUIDE]);
        assert!(!guiding());
        // Ticked, it ends at once, however far the player is.
        tap(&[NAV_GUIDE]);
        let far = near(-300.0, -400.0, (0.0, 1.0));
        assert!(guiding() && guide_now(Some(far)).is_some());
        // Set on the game's own map, the game shows the way: no arrow.
        assert_eq!(guide::said(place), "@guided_map");
        on_game_map(true);
        assert!(guiding() && guide_now(Some(far)).is_none());
        assert_eq!(guide::said(place), "@guided_set");
        timers_tick();
        save("guide-game-map", big);
        // It could not be set: the arrow stays, and is what is told of.
        on_game_map(false);
        assert!(guiding() && guide_now(Some(far)).is_some());
        assert_eq!(guide::said(place), "@guided");
        checklist::place_ticked(place, true);
        assert!(guide_now(Some(far)).is_none() && !guiding());
        // Begun too near for the game's map: the arrow shows, until the player
        // goes away from it and the game shows the way.
        checklist::place_ticked(place, false);
        let close = near(-12.0, -16.0, (0.0, 1.0));
        map::me_for_tests(Some(close));
        tap(&[NAV_GUIDE]);
        assert!(guide_now(Some(close)).is_some());
        assert_eq!(guide::said(place), "@guided");
        map::me_for_tests(Some(near(-24.0, -32.0, (0.0, 1.0))));
        guide_now(Some(near(-24.0, -32.0, (0.0, 1.0))));
        assert_eq!(guide::said(place), "@guided_map");
        on_game_map(true);
        assert!(guide_now(Some(near(-24.0, -32.0, (0.0, 1.0)))).is_none());
        assert!(guide_now(Some(close)).is_none() && guiding());
        checklist::place_ticked(place, true);
        assert!(guide_now(Some(far)).is_none() && !guiding());
        map::me_for_tests(None);
        tap(&[NAV_SEARCH]);
        save("flamingos-photo", big);
        tap(&[NAV_BACK, NAV_BACK]);
        tap(&[NAV_SEARCH]);
        save("flamingos-list-photo", big);
        tap(&[NAV_BACK]);
        choose_two_photos();
        tap(&[NAV_SEARCH]);
        save("two-photos", big);
        tap(&[NAV_BACK, NAV_BACK]);
        // A code is kept back until it is asked for, in the map by a button of
        // its own.
        let coded = map::place_of("native_safe_c47d33c70487bffc").unwrap();
        map::set_for_tests(&[], &["safes"], &[]);
        let p = &map::data().places[coded];
        map::look_for_tests(p.x, p.y, 1.0);
        map::choose_for_tests(coded);
        map::focus(true, false);
        assert!(map::code_of(coded).is_some_and(|c| !c.1));
        save("code-kept", big);
        tap(&[NAV_CODE]);
        assert!(map::code_of(coded).is_some_and(|c| c.1));
        assert!(board().settings.is_none());
        save("code-told", big);
        save("code-told-720", (1280, 720));
        tap(&[NAV_GEAR]);
        assert!(board().settings.is_some());
        tap(&[NAV_BACK]);
        for (key, name) in [
            ("native_safe_0edc4d3bcbe13a37", "code-many"),
            ("native_safe_143224d4d5f3854c", "code-varies"),
            ("native_safe_07bf01f7c63c8628", "code-first"),
        ] {
            let place = map::place_of(key).unwrap();
            let p = &map::data().places[place];
            map::look_for_tests(p.x, p.y, 1.0);
            map::choose_for_tests(place);
            assert!(map::tell_code(place));
            save(name, big);
        }
        // The search circles: over a town, and one chosen; its button tells
        // where it is.
        change_config(|c| c.search_circle = 75, "search_circle", "75");
        map::circles::changed();
        map::set_for_tests(&[], &["flamingos", "eggs", "safes", "lootboxes"], &[]);
        for (name, m) in [
            ("circles-far", 4.0),
            ("circles", 1.2),
            ("circles-near", 0.5),
        ] {
            let at = map::circles::shown_at(coded);
            map::look_for_tests(at.0, at.1, m);
            refresh_board();
            map::choose_for_tests(coded);
            map::focus(true, false);
            save(name, big);
        }
        save("circles-720", (1280, 720));
        assert!(map::circles::vague(coded).is_some());
        tap(&[NAV_CODE]);
        assert!(map::circles::vague(coded).is_none());
        save("circles-told", big);
        change_config(|c| c.search_circle = 0, "search_circle", "off");
        map::circles::changed();
        board().narrow(Filter::Checklist);
        line("banks");
        tap(&[NAV_RIGHT, NAV_DOWN]);
        save("banks-step", big);
        for (key, name) in [
            ("hoops", "hoops-in"),
            ("doubloons", "doubloons-in"),
            ("bottles", "bottles-in"),
            ("standout", "standout-in"),
            ("stunts", "stunts-in"),
        ] {
            line(key);
            tap(&[NAV_RIGHT]);
            save(name, big);
            if key == "stunts" {
                board().settings = Some(Settings::default());
                show_board();
                save("settings-from-map", big);
                board().settings = None;
            }
            tap(&[NAV_BACK]);
        }
        line("cards");
        tap(&[NAV_RIGHT, NAV_DOWN, NAV_DOWN]);
        save("cards-step", big);
        save("cards-step-720", (1280, 720));
        save("cards-step-narrow", (800, 900));
        tap(&[NAV_CONFIRM]);
        tap(&[NAV_DOWN]);
        save("cards-set-in", big);
        // With the statistics of a game, if given: a line each of what it is
        // of and whose, the value last.
        let mut counts = checklist::shares_for_tests(&[
            ("vehicles", 29.0),
            ("weapons", 40.0),
            ("stunts", 1.0),
            ("story", 30.0),
        ]);
        if let Ok(told) = std::env::var("VODKA_ACHIEVEMENTS_PREVIEW_STATS") {
            for l in std::fs::read_to_string(told).unwrap().lines() {
                let l: Vec<&str> = l.split('\t').collect();
                let hash = |i: usize| u32::from_str_radix(l.get(i)?, 16).ok();
                if let (Some(name), Some(of), Some(1..)) = (hash(1), hash(2), hash(4)) {
                    counts.any.insert((name, of));
                }
            }
        }
        // And what its lists of things have, the keys one after another.
        if let Ok(found) = std::env::var("VODKA_ACHIEVEMENTS_PREVIEW_FOUND") {
            let text = std::fs::read_to_string(found).unwrap();
            let keys = (text.split_whitespace()).map(|w| u32::from_str_radix(w, 16).unwrap());
            counts.found = keys.collect();
            counts.met = true;
        }
        // Stores robbed: two the game has as completed, two only robbed.
        let stores = checklist::shares_for_tests(&[("stickups", 4.0)]);
        counts.shares.extend(stores.shares);
        for store in [0xe60a_0b3d, 0x0bab_32ce, 0xa6bc_8c2f, 0x5ff9_fcd3] {
            counts.counters.insert((0x3cc7_fbb1, store), 1);
        }
        counts.completed = Some([0xe60a_0b3d, 0xa6bc_8c2f].into());
        checklist::set_for_tests(Some(counts), &[], checklist::Reading::Done);
        for key in [
            "stickups",
            "kenton",
            "underwater",
            "books",
            "hoops",
            "cards",
            "waink",
            "story",
            "gangs",
            "meditation",
            "races",
        ] {
            line(key);
            tap(&[NAV_RIGHT, NAV_DOWN]);
            save(&format!("{key}-found"), big);
            tap(&[NAV_BACK]);
        }
        // The stores one by one: robbed (yellow) and done.
        line("stickups");
        tap(&[NAV_RIGHT, NAV_CONFIRM, NAV_DOWN, NAV_DOWN, NAV_DOWN]);
        save("stickups-rows", big);
        tap(&[NAV_BACK]);
        for key in ["weapons", "vehicles", "animals"] {
            line(key);
            tap(&[NAV_RIGHT]);
            for (i, name) in ["in", "kind", "one"].into_iter().enumerate() {
                match i {
                    0 => {}
                    1 => tap(&[NAV_DOWN]),
                    _ => tap(&[NAV_CONFIRM, NAV_DOWN, NAV_DOWN]),
                }
                save(&format!("{key}-{name}"), big);
            }
            tap(&[NAV_SEARCH]);
            save(&format!("{key}-photo"), big);
            tap(&[NAV_BACK, NAV_BACK]);
        }
        for key in ["story", "tasks", "strangers"] {
            line(key);
            tap(&[NAV_RIGHT, NAV_DOWN]);
            save(&format!("{key}-in"), big);
            if ["story", "tasks", "strangers"].contains(&key) {
                // What its single ones are about, and one that can be missed.
                for (what, least) in [("step", false), ("missable", true)] {
                    {
                        let mut b = board();
                        for i in (0..b.items.len()).rev() {
                            if matches!(&b.items[i], Item::Head(h) if h.open == Some(false)) {
                                b.selected = i;
                                b.choose();
                            }
                        }
                        let is = |i: &Item| matches!(i, Item::Step(s) if !s.veiled && s.step.missable == least);
                        if let Some(i) = b.items.iter().rposition(is) {
                            b.selected = i;
                        }
                    }
                    show_board();
                    tap(&[NAV_UP, NAV_DOWN]);
                    save(&format!("{key}-{what}"), big);
                }
            }
            tap(&[NAV_BACK]);
        }
        board().narrow(Filter::Map);
        show_board();
        save("tab", big);
        save("tab-720", (1280, 720));
        map::set_for_tests(
            &["@explore", "@m_secrets"],
            &["flamingos", "ahol", "murals", "eggs"],
            &[],
        );
        board().refresh();
        tap(&[NAV_DOWN, NAV_DOWN]);
        save("tab-layers", big);
        tap(&[NAV_RIGHT]);
        save("tab-in", big);
        map::look_for_tests(-2_500.0, 1_500.0, 1.4);
        save("tab-near", big);
        board().device = Device::Keys;
        show_board();
        save("tab-keys", big);
        board().device = Device::PlayStation;
        map::me_for_tests(Some(Here {
            x: -2_350.0,
            y: 1_420.0,
            z: 0.0,
            ahead: (0.6, 0.8),
        }));
        save("me-near", big);
        map::look_for_tests(-5_500.0, 1_500.0, 1.4);
        save("me-away", big);
        map::me_for_tests(None);
        board().device = Device::PlayStation;
        for (name, key, open) in [
            (
                "heat-animal",
                "a.alligator_american",
                ["@heat_animals", "w.reptiles_amphibians"],
            ),
            ("heat-vehicle", "", ["@heat_vehicles", "c.motorcycle"]),
        ] {
            let of = |s: &&map::Species| {
                s.key == key || key.is_empty() && s.key.starts_with("v.") && s.photo.is_some()
            };
            let key = map::data().species.iter().find(of).unwrap().key;
            let kind = map::data().kinds.iter().find(|k| {
                map::data().species[k.species.clone()]
                    .iter()
                    .any(|s| s.key == key)
            });
            map::set_for_tests(&["@heatmaps", open[0], kind.unwrap().key], &[], &[key]);
            {
                let mut b = board();
                b.refresh();
                let on = |i: &Item| matches!(i, Item::Map(map::Row::Species { on: true, .. }));
                b.selected = b.items.iter().position(on).unwrap();
            }
            show_board();
            save(name, big);
        }
        board().search = "fleeca".into();
        board().narrow(Filter::Map);
        show_board();
        save("tab-search", big);
        board().close();
    }

    /// Writes the pictures as PNG files into `VODKA_ACHIEVEMENTS_PREVIEW`
    /// (a folder), over a grey ground where they are not drawn, to look at.
    #[test]
    #[ignore]
    fn preview() {
        let Some(dir) = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW") else {
            return;
        };
        // The game's button pictures, if given: its icon movie (xbox.gfx)
        // and VODKA's PlayStation redraw of it (playstation.gfx).
        if let Some(from) = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_PROMPTS") {
            let from = std::path::PathBuf::from(from);
            let mut known = PICTURES.lock().unwrap();
            for (name, playstation) in [("xbox.gfx", false), ("playstation.gfx", true)] {
                let Ok(movie) = std::fs::read(from.join(name)) else {
                    continue;
                };
                let movie = larp_formats::gfx::Movie::parse(&movie).expect(name);
                for number in [10, 30, 31, 34, 36] {
                    let class = format!("platform_xbsx.input_icons.Main_Button_{number}");
                    match movie.picture(class.as_bytes()) {
                        Some(p) => known.push(((playstation, number), Arc::new(p))),
                        None => eprintln!("{name}: icon {number} not read"),
                    }
                }
            }
        }
        // The maker's line at the page's bottom right, if given.
        struct Credited(String);
        impl Host for Credited {
            fn title_id(&self) -> u32 {
                0
            }
            fn file(&self, _: &str) -> Option<PathBuf> {
                None
            }
            fn credit(&self) -> Option<String> {
                Some(self.0.clone())
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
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
        if let Ok(credit) = std::env::var("VODKA_ACHIEVEMENTS_PREVIEW_CREDIT") {
            set_host(Box::leak(Box::new(Credited(credit))));
        }
        let dir = std::path::PathBuf::from(dir);
        std::fs::write(dir.join("chime.wav"), chime()).unwrap();
        let (got, names, config) = sample();
        // The notices too from VODKA_ACHIEVEMENTS_PREVIEW_FROM's names and
        // settings, if given.
        let (names, config) = match std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM") {
            Some(from) => {
                let from = std::path::PathBuf::from(from);
                let read = |n: &str| decode(&std::fs::read(from.join(n)).unwrap());
                let mut c = parse_config(&read(CONFIG_FILE)).0;
                c.total = c.total.max(config.total);
                (parse_names(&read(NAMES_FILE)), c)
            }
            None => (names, config),
        };
        let (w, h) = (2560, 1440);
        // Which achievement the notice is for, if given.
        let one: u32 = std::env::var("VODKA_ACHIEVEMENTS_PREVIEW_ONE")
            .ok()
            .and_then(|id| id.parse().ok())
            .unwrap_or(1);
        let notices = [
            (
                "notice-one",
                NoticeData {
                    notice: Notice::One(one),
                    config: config.clone(),
                    done: if one == 1 { 2 } else { 12 },
                    entry: names.get(&one).cloned(),
                    icon: std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM").and_then(|from| {
                        icons_in(
                            &std::path::PathBuf::from(from).join(ICONS_DIR),
                            std::iter::once(one),
                        )
                        .remove(&one)
                    }),
                    platinum: false,
                },
            ),
            (
                "notice-number",
                NoticeData {
                    notice: Notice::One(19),
                    config: config.clone(),
                    done: 2,
                    entry: None,
                    icon: None,
                    platinum: false,
                },
            ),
            (
                "notice-many",
                NoticeData {
                    notice: Notice::Many(12),
                    config: config.clone(),
                    done: 12,
                    entry: None,
                    icon: None,
                    platinum: false,
                },
            ),
            (
                "notice-platinum",
                NoticeData {
                    notice: Notice::One(55),
                    config: config.clone(),
                    done: 55,
                    entry: names.get(&55).cloned().or(Some(Entry {
                        name: "Vice ma swoją cenę!".into(),
                        points: Some(0),
                        ..Entry::default()
                    })),
                    icon: std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM").and_then(|from| {
                        icons_in(
                            &std::path::PathBuf::from(from).join(ICONS_DIR),
                            std::iter::once(55),
                        )
                        .remove(&55)
                    }),
                    platinum: true,
                },
            ),
        ];
        // Each in every look: the own one as notice-one.png, the others as
        // notice-one-xbox.png and so on.
        for theme in NoticeTheme::ALL {
            for (name, data) in &notices {
                let data = NoticeData {
                    config: Config {
                        theme,
                        ..data.config.clone()
                    },
                    ..data.clone()
                };
                let mut image = paint_notice(&data, w, h).unwrap();
                // As a frame of its light shows it.
                let k = scale(h);
                let (_, radius) = theme.shape(k);
                let edge = edge_pixels(image.width, image.height, radius, 7.0 * k);
                with_light(
                    &mut image.pixels,
                    &edge,
                    0.12,
                    if data.platinum { 2 } else { 1 },
                );
                let file = match theme {
                    NoticeTheme::Own => format!("{name}.png"),
                    _ => format!("{name}-{}.png", theme.short()),
                };
                png(&dir.join(file), image.width, image.height, &shown(&image));
            }
        }
        // The page from the files in VODKA_ACHIEVEMENTS_PREVIEW_FROM (a title's
        // data folder), if given; else the sample.
        let (got, names, config) = match std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM") {
            Some(from) => {
                let from = std::path::PathBuf::from(from);
                let read = |n: &str| decode(&std::fs::read(from.join(n)).unwrap());
                let got = parse_file(&read(FILE)).unwrap().0;
                let names = parse_names(&read(NAMES_FILE));
                let config = parse_config(&read(CONFIG_FILE)).0;
                (got, names, config)
            }
            None => (got, names, config),
        };
        let icons = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM")
            .map(|from| icons_in(&std::path::PathBuf::from(from).join(ICONS_DIR), 1..=200))
            .unwrap_or_default();
        let fold = items(&got, &config, &names, &Hidden::Folded).len() - 1;
        let first_masked = items(&got, &config, &names, &masked())
            .iter()
            .position(|i| matches!(i, Item::Masked { .. }))
            .unwrap_or(0);
        // English, from the English names' file if there is one.
        let english = std::env::var_os("VODKA_ACHIEVEMENTS_PREVIEW_FROM")
            .and_then(|from| {
                std::fs::read(std::path::PathBuf::from(from).join(names_file_for(Lang::En))).ok()
            })
            .map(|b| parse_names(&decode(&b)));
        if let Some(en) = &english {
            let config = Config {
                lang: Lang::En,
                ..config.clone()
            };
            let data = data_for(
                &got,
                &config,
                en,
                Hidden::Folded,
                1,
                Device::Xbox,
                icons.clone(),
            );
            let image = paint_board(&data, w, h).unwrap();
            png(
                &dir.join("page-en.png"),
                image.width,
                image.height,
                &shown(&image),
            );
        }
        for (name, hidden, selected, device) in [
            ("page", Hidden::Folded, 1, Device::Keys),
            ("page-fold", Hidden::Folded, fold, Device::Xbox),
            ("page-masked", masked(), first_masked, Device::PlayStation),
            ("page-shown", all_shown(&names), first_masked, Device::Xbox),
        ] {
            let data = data_for(
                &got,
                &config,
                &names,
                hidden,
                selected,
                device,
                icons.clone(),
            );
            let image = paint_board(&data, w, h).unwrap();
            png(
                &dir.join(format!("{name}.png")),
                image.width,
                image.height,
                &shown(&image),
            );
        }
        for (name, filter, search, device) in [
            ("page-filter", Filter::Locked, "", Device::PlayStation),
            ("page-gear", Filter::Locked, "", Device::PlayStation),
            ("page-search", Filter::All, "napad", Device::Keys),
            ("page-search-clicked", Filter::All, "", Device::Keys),
            ("page-search-all", Filter::All, "napad", Device::Keys),
            ("page-nothing", Filter::All, "qqq", Device::Xbox),
            ("page-keyboard", Filter::All, "raj", Device::PlayStation),
            ("page-keyboard-xbox", Filter::All, "raj", Device::Xbox),
            ("page-settings", Filter::All, "", Device::Keys),
            ("page-settings-pad", Filter::All, "", Device::Xbox),
            ("page-settings-hold", Filter::All, "", Device::PlayStation),
            ("page-settings-key", Filter::All, "", Device::Keys),
            ("page-settings-custom", Filter::All, "", Device::PlayStation),
        ] {
            // English words for an English page.
            let search = match (config.lang, search) {
                (Lang::En, "napad") => "rob",
                (Lang::En, "raj") => "par",
                _ => search,
            };
            let mut data = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                0,
                device,
                icons.clone(),
            );
            data.items = narrowed(data.items, filter, search);
            data.filter = filter;
            data.search = search.to_string();
            if name.starts_with("page-keyboard") {
                data.keyboard = Some(Osk {
                    row: 2,
                    col: 4,
                    ..Osk::new()
                });
                data.cursor = 2;
                data.pressed = Some(Press::Key(0, 0));
            }
            if let Some(what) = name.strip_prefix("page-settings") {
                let now = std::time::Instant::now();
                data.settings = Some(Settings {
                    photos: true,
                    confirm: None,
                    done: None,
                    failed: None,
                    pick: 0,
                    row: if what.is_empty() { 3 } else { 1 },
                    binds: matches!(what, "-pad" | "-hold" | "-key").then(|| {
                        let device = if what == "-key" {
                            Device::Keys
                        } else {
                            Device::Xbox
                        };
                        binds_page::Page::new(device)
                    }),
                    saves: None,
                    gps: None,
                    capture: match what {
                        "-hold" => Some(Capture::Pad {
                            armed: true,
                            held: 0x100 | 0x200 | PAD_DOWN,
                            since: now - Duration::from_millis(600),
                            started: now,
                        }),
                        "-key" => Some(Capture::Key),
                        _ => None,
                    },
                    refused: what == "-key",
                    editor: what == "-custom",
                    scroll: 0,
                });
                if what == "-custom" {
                    let c = &mut data.config;
                    c.custom = true;
                    c.custom_layout = NoticeTheme::Glass;
                    c.theme = NoticeTheme::Glass;
                    c.custom_accent = [0xff, 0x5c, 0xa8];
                    c.custom_background = 3;
                    c.custom_effect = 2;
                }
                if what == "-pad" {
                    data.config.pad_open = PadOpen::Combo(0x100 | 0x200 | PAD_DOWN);
                }
            }
            data.focus = name.starts_with("page-search-");
            data.all = name == "page-search-all";
            data.on_gear = name == "page-gear";
            if name == "page-filter" {
                data.pressed = Some(Press::Filter);
            }
            data.selected = data.items.iter().position(Item::selectable).unwrap_or(0);
            data.scroll = 0.0;
            let image = paint_board(&data, w, h).unwrap();
            png(
                &dir.join(format!("{name}.png")),
                image.width,
                image.height,
                &shown(&image),
            );
        }
        // The page in each look, and in two of the custom style's.
        let pink = Config {
            custom: true,
            theme: NoticeTheme::Glass,
            custom_layout: NoticeTheme::Glass,
            custom_accent: [0xff, 0x5c, 0xa8],
            custom_background: 3,
            custom_effect: 2,
            ..config.clone()
        };
        let orange = Config {
            theme: NoticeTheme::Own,
            custom_layout: NoticeTheme::Own,
            custom_accent: [0xff, 0x9d, 0x3c],
            custom_background: 2,
            custom_effect: 0,
            ..pink.clone()
        };
        let looks = NoticeTheme::ALL
            .map(|theme| {
                let config = Config {
                    theme,
                    ..config.clone()
                };
                (theme.short(), config)
            })
            .into_iter()
            .chain([("pink", pink), ("orange", orange)]);
        for (name, config) in looks {
            let data = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                1,
                Device::Xbox,
                icons.clone(),
            );
            let image = paint_board(&data, w, h).unwrap();
            png(
                &dir.join(format!("page-look-{name}.png")),
                image.width,
                image.height,
                &shown(&image),
            );
            let notice = NoticeData {
                notice: Notice::One(one),
                done: 12,
                entry: names.get(&one).cloned(),
                icon: icons.get(&one).cloned(),
                platinum: false,
                config,
            };
            let image = paint_notice(&notice, w, h).unwrap();
            png(
                &dir.join(format!("notice-look-{name}.png")),
                image.width,
                image.height,
                &shown(&image),
            );
        }
        // Each language: its page, its settings and a notice, with its
        // built-in names.
        for lang in Lang::ALL {
            let code = lang.code();
            let names = parse_names(built_in_names(0x7952_987A, lang).unwrap());
            let config = Config {
                lang,
                ..config.clone()
            };
            let notice = NoticeData {
                notice: Notice::One(one),
                config: config.clone(),
                done: 12,
                entry: names.get(&one).cloned(),
                icon: icons.get(&one).cloned(),
                platinum: false,
            };
            let image = paint_notice(&notice, w, h).unwrap();
            png(
                &dir.join(format!("lang-{code}-notice.png")),
                image.width,
                image.height,
                &shown(&image),
            );
            for settings in [false, true] {
                let mut data = data_for(
                    &got,
                    &config,
                    &names,
                    Hidden::Folded,
                    1,
                    Device::Xbox,
                    icons.clone(),
                );
                if settings {
                    data.settings = Some(Settings::default());
                }
                let image = paint_board(&data, w, h).unwrap();
                let what = if settings { "settings" } else { "page" };
                png(
                    &dir.join(format!("lang-{code}-{what}.png")),
                    image.width,
                    image.height,
                    &shown(&image),
                );
            }
        }
        // The checklist: in each language, then how it looks read, ticked
        // and not found.
        use checklist::Reading;
        let mut counts = Counts::default();
        for (row, share) in [
            (0, 47.31),
            (0xae6e_9c22, 56.43),
            (0x9cf7_e52d, 52.475),
            (0x3361_65a1, 100.0),
            (0xff8e_60ab, 27.27),
            (0x9fd5_c77f, 100.0),
            (0x986f_9d9b, 89.72),
            (0xf210_0f6e, 100.0),
            (0x3854_e2d1, 37.0),
            (0x5768_2bab, 100.0),
            (0x0a1a_8fe7, 41.67),
        ] {
            counts.shares.insert(row, share);
        }
        counts.counters.insert((0x41f1_4d28, 0x5768_2bab), 96);
        // The missions done in a real run, if given (hashes, by commas).
        if let Ok(done) = std::env::var("VODKA_ACHIEVEMENTS_PREVIEW_MISSIONS") {
            let hash = |h: &str| u32::from_str_radix(h, 16).ok();
            counts.missions = done.split(',').filter_map(hash).collect();
            counts.shares.insert(0xae6e_9c22, 19.8);
            counts.shares.insert(0x9cf7_e52d, 36.63);
        }
        for place in [0x7c33_2f0a, 0x02ac_6134, 0x0304_0242] {
            counts.counters.insert((0x3cc7_fbb1, place), 1);
        }
        let own = [
            ("waink", 52),
            ("murals", 5),
            ("doubloons", 12),
            ("strangers/skunk-apeology-101", 1),
            ("strangers/maritime-disputes", 1),
            ("strangers/search-the-dive-sites", 1),
            ("banks/fleeca-key-lento-small", 1),
        ];
        let pad = Device::PlayStation;
        let (no, yes) = (false, true);
        type Shot = (String, Lang, Device, &'static str, bool, Reading, [bool; 4]);
        let story = [yes, no, no, no];
        let mut shots: Vec<Shot> = Vec::new();
        for l in Lang::ALL {
            let name = format!("lang-{}-checklist", l.code());
            shots.push((name, l, pad, "story", no, Reading::Done, story));
            let name = format!("lang-{}-checklist-banks", l.code());
            shots.push((name, l, pad, "banks", yes, Reading::Done, [yes; 4]));
            let name = format!("lang-{}-checklist-tasks", l.code());
            shots.push((name, l, pad, "tasks", yes, Reading::Failed, [yes; 4]));
            let name = format!("lang-{}-checklist-shops", l.code());
            shots.push((name, l, pad, "stickups", no, Reading::Busy, [no; 4]));
        }
        let keys = Device::Keys;
        for (name, device, line, deep, reading, open) in [
            ("checklist-story", pad, "story", yes, Reading::Done, story),
            ("checklist-new", keys, "story", no, Reading::Never, story),
            ("checklist-tasks", pad, "tasks", yes, Reading::Done, story),
            ("checklist-fail", keys, "gangs", yes, Reading::Failed, story),
            (
                "checklist-strangers",
                pad,
                "strangers",
                yes,
                Reading::Done,
                story,
            ),
            (
                "checklist-waink",
                Device::Xbox,
                "waink",
                yes,
                Reading::Done,
                [no, yes, no, no],
            ),
            (
                "checklist-hoops",
                keys,
                "hoops",
                yes,
                Reading::Done,
                [no, yes, no, no],
            ),
            (
                "checklist-stunts",
                pad,
                "stunts",
                no,
                Reading::Done,
                [no, yes, no, no],
            ),
        ] {
            let name = name.into();
            shots.push((name, Lang::Pl, device, line, deep, reading, open));
        }
        for (name, lang, device, line, deep, reading, open) in shots {
            checklist::unfold_for_tests(open);
            let counts = (reading == Reading::Done).then(|| counts.clone());
            checklist::set_for_tests(counts, &own, reading);
            let config = Config {
                lang,
                ..config.clone()
            };
            let mut data = data_for(
                &got,
                &config,
                &names,
                Hidden::Folded,
                1,
                device,
                icons.clone(),
            );
            show_checklist(&mut data, line, deep);
            for (w, h, size) in [(w, h, ""), (1280, 720, "-720"), (800, 900, "-narrow")] {
                // (The small ones in one language.)
                if !size.is_empty() && !name.starts_with("checklist-") {
                    continue;
                }
                let image = paint_board(&data, w, h).unwrap();
                png(
                    &dir.join(format!("{name}{size}.png")),
                    image.width,
                    image.height,
                    &shown(&image),
                );
            }
        }
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
    }

    /// The story's line gone into, with `search` typed.
    fn open_the_story(search: &str) {
        use checklist::Reading;
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
        {
            let mut b = board();
            b.open = true;
            b.line = "story";
            b.search = search.into();
            b.narrow(Filter::All);
            b.narrow(Filter::Checklist);
        }
        board_input(0);
        let mut b = board();
        b.surface();
        let story = |i: &Item| matches!(i, Item::Goal(g) if g.line.key == "story");
        b.selected = b.items.iter().position(story).unwrap();
        b.go_in();
        assert!(b.deep);
    }

    /// The headings in the right column: where, and whether open.
    fn headings() -> Vec<(usize, Option<bool>)> {
        (board().items.iter().enumerate())
            .filter_map(|(i, it)| match it {
                Item::Head(h) => Some((i, h.open)),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_heading_unfolds_under_a_search_for_its_line() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let tap = |bit| {
            board_input(bit);
            board_input(0);
        };
        let name = checklist::text(config().lang, "story").0;
        let mut out = Vec::new();
        for search in ["", name] {
            open_the_story(search);
            let (i, _) = (headings().into_iter())
                .find(|h| h.1 == Some(false))
                .expect("a folded heading");
            board().selected = i;
            tap(NAV_CONFIRM);
            let open = |b: &Board| match &b.items[i] {
                Item::Head(h) => h.open,
                _ => None,
            };
            out.push(open(&board()));
            // And it folds again.
            tap(NAV_CONFIRM);
            out.push(open(&board()));
            board().close();
        }
        assert_eq!(out, [Some(true), Some(false), Some(true), Some(false)]);
        // What a search of the steps finds is all shown, nothing folded.
        open_the_story("");
        let step = (board().items.iter())
            .find_map(|i| match i {
                Item::Step(s) if !s.veiled => Some(s.step.name(config().lang).to_string()),
                _ => None,
            })
            .expect("a step shown");
        board().close();
        open_the_story(&step);
        let heads = headings();
        assert!(!heads.is_empty() && heads.iter().all(|h| h.1.is_none()));
        assert!((board().items.iter()).any(|i| matches!(i, Item::Step(_))));
        board().close();
        board().search.clear();
        checklist::unfold_for_tests([true, false, false, false]);
    }

    #[test]
    fn the_chosen_heading_stays_chosen_when_counts_arrive() {
        use checklist::Reading;
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        open_the_story("");
        let heads = headings();
        // The second folded heading is chosen.
        let (i, _) = (heads.iter().filter(|h| h.1 == Some(false)))
            .nth(1)
            .copied()
            .unwrap();
        let title = |b: &Board, i: usize| match &b.items[i] {
            Item::Head(h) => h.title.clone(),
            other => format!("{:?}", names_of(std::slice::from_ref(other))),
        };
        let chosen = title(&board(), i);
        board().selected = i;
        // The steps under the first heading done, as the game's counts
        // would tell: the story goes on under the next one, unfolded.
        let keys: Vec<String> = {
            let b = board();
            let next = heads.get(1).map_or(b.items.len(), |h| h.0);
            (b.items[heads[0].0..next].iter())
                .filter_map(|it| match it {
                    Item::Step(s) => Some(s.place_key()),
                    _ => None,
                })
                .collect()
        };
        let own: Vec<(&str, u32)> = keys.iter().map(|k| (k.as_str(), 1)).collect();
        checklist::set_for_tests(None, &own, Reading::Never);
        checklist::counts_read(None);
        let now = {
            let b = board();
            title(&b, b.selected)
        };
        board().close();
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
        assert_eq!(now, chosen);
    }

    /// A part opened alone (the simple view) folds the others over it: it
    /// is still the chosen card, wherever it is then.
    #[test]
    fn a_part_opened_alone_stays_chosen() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        checklist::unfold_for_tests([true, false, false, false]);
        let mut b = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        b.filter = Filter::Checklist;
        b.refresh();
        let parts: Vec<usize> = (0..b.items.len())
            .filter(|&i| matches!(b.items[i], Item::Part { .. }))
            .collect();
        assert_eq!(parts.len(), 4);
        // The third, under the first one's lines.
        assert!(parts[1] > parts[0] + 1);
        b.selected = parts[2];
        let was = b.items[b.selected].ident();
        let Item::Part { part, .. } = b.items[b.selected] else {
            unreachable!()
        };
        checklist::fold_only(part);
        b.show_unfolded();
        assert_eq!(b.items[b.selected].ident(), was);
        assert!(matches!(b.items[b.selected], Item::Part { open: true, .. }));
        assert!(b.selected < parts[2], "the first part folded over it");
        // Folded again, it stays chosen too.
        checklist::fold_only(part);
        b.show_unfolded();
        assert_eq!(b.items[b.selected].ident(), was);
        checklist::unfold_for_tests([true, false, false, false]);
    }

    /// A page at the player's own place that is kept in at the right and
    /// bottom edges: its corner taken, it is sized from where it stands,
    /// not from where the settings have it (which is further out).
    #[test]
    fn a_page_kept_in_at_an_edge_is_sized_from_where_it_is() {
        let (wk, hk) = (1920.0, 1080.0);
        let (bw, bh) = (1240.0 * 0.8, 1010.0 * 0.8);
        let own = Some((wk - bw, hk - bh));
        // Taken and moved by a hair: as large as it was (not the smallest).
        let size = dragged_size((wk - 1.0, hk - 1.0), (wk, hk), bw, own);
        assert_eq!(size, (80, 80));
        // Dragged in by a tenth of its own size each way.
        let size = dragged_size((wk - 124.0, hk - 101.0), (wk, hk), bw, own);
        assert_eq!(size, (70, 70));
    }

    /// The foot's prompts on the narrowest page and wider ones: never past
    /// the edge, those that take one out of the page always there.
    #[test]
    fn the_foot_fits_the_narrowest_page() {
        let mut c = paint::Canvas::new(1300, 60).unwrap();
        let config = Config::default();
        for lang in Lang::ALL {
            for device in [Device::Keys, Device::Xbox, Device::PlayStation] {
                let w = words(lang);
                let g = glyphs(device, &config);
                let second = checklist::word(lang, "@second_play");
                for wide in [600.0, 880.0, 1240.0] {
                    let hint = |glyphs, word, keep| Hint {
                        glyphs,
                        word,
                        lit: Vec::new(),
                        keep,
                    };
                    let hints = vec![
                        hint(&g.choose, w.choose, 2),
                        hint(&g.page, w.page_jump, 1),
                        hint(&g.confirm, w.expand, 5),
                        hint(&g.search, w.find, 4),
                        hint(&g.back[..1], second, 6),
                        hint(&g.confirm[..1], w.close, 6),
                    ];
                    let end = paint_hints(&mut c, hints, (PAD, wide - PAD), 30.0, 1.0, 34.0);
                    assert!(end <= wide - PAD + 1.0, "{lang:?} {device:?} {wide}: {end}");
                    let least = prompt_width(&mut c, &g.back[..1], second, 0.8);
                    assert!(end > PAD + least, "{lang:?} {device:?} {wide}: {end}");
                }
            }
        }
        // It shows on a monitor on its side, however large the game's texts.
        for (w, h) in [(1080, 1920), (1440, 2560), (720, 1280), (1920, 1080)] {
            for own in [50, 100, 150] {
                let k = page_scale(w, h, own) * 1.0001;
                let (bw, bh) = page_size_of(&config, (w as f32 / k, h as f32 / k));
                assert!(bw * k <= w as f32 + 1.0 && bh * k <= h as f32 + 1.0);
            }
        }
        // What a drag leaves is what shows.
        assert_eq!((widest_of(100), widest_of(60)), (172, 103));
    }

    /// The prompt of a page that only shows on another screen is in the
    /// middle of its foot, on it in every language, however many buttons.
    #[test]
    fn what_gives_the_page_the_pad_is_in_the_middle() {
        let (got, names, config) = sample();
        for lang in Lang::ALL {
            for (device, buttons) in [
                (Device::Keys, 0x0300),
                (Device::Xbox, 0x0300),
                (Device::PlayStation, 0x0370),
            ] {
                let config = Config {
                    lang,
                    pad_open: PadOpen::Combo(buttons),
                    ..config.clone()
                };
                let none = BTreeMap::new();
                let mut d = data_for(&got, &config, &names, Hidden::Folded, 0, device, none);
                for games_map in [false, true] {
                    d.games_map = games_map;
                    for wide in [600.0, 1240.0] {
                        // (Beside it the one for the whole screen.)
                        for full in [false, true] {
                            (d.aside, d.config.second_full) = (Some(true), full);
                            let mut c = paint::Canvas::new(wide as u32, 62).unwrap();
                            let left = paint_full(&mut c, &d, (PAD, wide - PAD), 31.0, 1.0);
                            assert!(left > wide * 0.68, "{lang:?} {device:?} {wide}: {left}");
                            let foot = (wide - left, left);
                            let end = paint_taker(&mut c, &d, foot, 31.0, 1.0);
                            assert!(
                                end <= left + 10.0,
                                "{lang:?} {device:?} {wide}: {end} {left}"
                            );
                            d.aside = None;
                            assert_eq!(paint_full(&mut c, &d, (0.0, wide), 31.0, 1.0), wide);
                        }
                        let mut c = paint::Canvas::new(wide as u32, 62).unwrap();
                        let end = paint_taker(&mut c, &d, (PAD, wide - PAD), 31.0, 1.0);
                        assert!(end <= wide - PAD + 1.0, "{lang:?} {device:?} {wide}: {end}");
                        let px = c.finish();
                        let on = |x: usize| (0..62).any(|y| px[y * wide as usize + x] != px[0]);
                        let first = (0..wide as usize).find(|&x| on(x)).unwrap() as f32;
                        assert!((first + end - wide).abs() < 4.0, "{lang:?}: {first} {end}");
                    }
                }
            }
        }
    }

    /// Pictures of it, to `ASIDE_PNG`.
    #[test]
    #[ignore = "writes pictures"]
    fn a_page_that_only_shows_as_pictures() {
        let dir = PathBuf::from(std::env::var_os("ASIDE_PNG").expect("ASIDE_PNG"));
        std::fs::create_dir_all(&dir).unwrap();
        let (got, names, config) = sample();
        for (name, lang, device, games_map, pad_open) in [
            ("pad", Lang::Pl, Device::Xbox, false, PadOpen::Combo(0x0300)),
            (
                "ps",
                Lang::Pl,
                Device::PlayStation,
                false,
                PadOpen::Combo(0x00c0),
            ),
            ("mapa", Lang::Pl, Device::Xbox, true, PadOpen::Combo(0x0300)),
            ("klawisz", Lang::De, Device::Keys, false, PadOpen::Off),
        ] {
            let config = Config {
                lang,
                pad_open,
                ..config.clone()
            };
            let none = BTreeMap::new();
            let mut d = data_for(&got, &config, &names, Hidden::Folded, 0, device, none);
            (d.aside, d.games_map) = (Some(true), games_map);
            d.config.second_full = name == "ps";
            for theme in IconTheme::ALL {
                d.config.icon_theme = theme;
                let image = paint_board(&d, 1920, 1080).expect("the page");
                let path = dir.join(format!("{}-{name}.png", theme.name()));
                welcome::tests_png(&path, image.width, image.height, &image.pixels);
            }
        }
    }

    /// The filters' tabs on the narrowest page, in every language, with the
    /// keys' and each pad's buttons beside them: all on the page, one after
    /// the other, clear of the gear and its button.
    #[test]
    fn the_tabs_fit_the_narrowest_page() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let (got, _, config) = sample();
        let names = BTreeMap::new();
        for lang in Lang::ALL {
            for device in [Device::Keys, Device::Xbox, Device::PlayStation] {
                let config = Config {
                    lang,
                    total: 55,
                    ..config.clone()
                };
                let hidden = Hidden::Folded;
                let d = data_for(&got, &config, &names, hidden, 0, device, BTreeMap::new());
                let done = d.got.values().filter(|g| g.unlocked()).count();
                for bw in [600.0, 620.0, 800.0, 1240.0] {
                    let mut c = paint::Canvas::new(bw as u32, 200).unwrap();
                    let head = paint_tabs(&mut c, &d, done, bw, 1.0).unwrap();
                    let what = format!("{lang:?}, {device:?}, {bw}: {:?}", head.spots);
                    assert_eq!(head.spots.len(), Filter::ALL.len());
                    let mut end = PAD;
                    let gps = (head.gps.0, head.gps.1, Filter::Map);
                    for &(left, right, _) in head.spots.iter().chain([&gps]) {
                        assert!(left >= end && right > left + 12.0, "{what}");
                        end = right;
                    }
                    assert!(end <= head.search_end + 0.01, "{what}");
                    assert!(head.search_end < head.gear.0, "{what}");
                    assert!(head.gear.1 <= bw - PAD + 0.01, "{what}");
                    // With room, they are easy to read, and the search has
                    // its own.
                    if bw == 1240.0 && device == Device::Keys {
                        assert!(head.size >= 14.0, "{what}");
                        assert!(head.search_end - end >= SEARCH_LEAST - 10.0, "{what}");
                    }
                }
                // The whole page, on an output that has room for no more.
                let image = paint_board(&d, 640, 1080).expect("the narrowest page");
                assert!(image.width <= 640);
            }
        }
    }

    /// The gear's page has the corner that sizes the page painted too: the
    /// mouse takes it there as on the list.
    #[test]
    fn the_gears_page_has_the_sizing_corner() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let (got, names, config) = sample();
        let hidden = Hidden::Folded;
        let mut d = data_for(
            &got,
            &config,
            &names,
            hidden,
            0,
            Device::Keys,
            BTreeMap::new(),
        );
        d.settings = Some(Settings::default());
        let image = paint_board(&d, 1920, 1080).expect("the gear");
        let (w, h) = (image.width as usize, image.height as usize);
        // A dot of it, and the page between two dots: at the right, or at
        // the left when the page stands at the right.
        let at = |x: usize, y: usize| image.pixels[(h - y) * w + x];
        let right = at(w - 10, 10) != at(w - 13, 13);
        let left = at(9, 10) != at(12, 13);
        assert!(right || left);
    }

    /// An achievement ticked by hand is unlocked now, and one taken back is as
    /// far as it was.
    #[test]
    fn an_achievement_is_ticked_by_hand() {
        let half = Got {
            percent: 40,
            when: 0,
        };
        let full = |when| Got { percent: 100, when };
        let mut kept = Progress::from([(1, half), (2, full(5))]);
        let mut before = Progress::new();
        for id in [1, 3] {
            set_by_hand(&mut kept, &mut before, id, true, 9);
            assert_eq!(kept[&id], full(9));
        }
        for id in [1, 2, 3] {
            set_by_hand(&mut kept, &mut before, id, false, 10);
        }
        assert_eq!(kept, Progress::from([(1, half)]));
        // What the title tells later is taken as ever.
        merge(&mut kept, &Update::from([(1, 100)]), 11);
        assert_eq!(kept[&1], full(11));
        assert!(!Config::default().edit);
        assert!(parse_config("edit_achievements = on").0.edit);
        // The achievements can be off; without them there are none to tick.
        assert!(Config::default().achievements && parse_config("").0.achievements);
        assert!(!parse_config("achievements = off").0.achievements);
        assert!(!WITHOUT.contains(&Row::Edit) && WITHOUT.contains(&Row::Achievements));
        let head = |rows: &[Row]| rows.iter().position(|&r| r == Row::Achievements);
        assert_eq!(head(&WITHOUT), head(&ROWS));
        assert!(!Config::default().teleport);
        assert!(parse_config("teleport = on").0.teleport);
    }

    /// The gear goes through the screens that are not the game's, and over
    /// the game.
    #[test]
    fn the_page_s_screen_is_chosen_by_its_number() {
        let screen = |number, game| Screen {
            number,
            name: String::new(),
            width: 1920,
            height: 1080,
            main: number == 2,
            game,
        };
        let all = [screen(1, false), screen(2, true), screen(3, false)];
        let through = |forward| {
            let mut at = 0;
            [(); 3].map(|()| {
                at = next_screen(at, &all, forward);
                at
            })
        };
        assert_eq!(through(true), [3, 1, 0]);
        assert_eq!(through(false), [1, 3, 0]);
        let named = Screen {
            name: "ABC 27".to_owned(),
            ..screen(2, true)
        };
        let text = |s| screen_text(Lang::Pl, s, false);
        assert_eq!(text(&named), "2 · ABC 27 · 1920×1080 (główny)");
        assert_eq!(text(&all[0]), "1 · 1920×1080");
        let short = screen_text(Lang::Pl, &named, true);
        assert_eq!(short, "2 · ABC 27 (główny)");
        // The one chosen is the game's now, or gone.
        assert_eq!(next_screen(2, &all, true), 3);
        assert_eq!(next_screen(9, &all, true), 3);
        assert_eq!(next_screen(0, &[screen(1, true)], true), 0);
        assert_eq!(next_screen(3, &[], true), 0);
        for (value, to) in [("off", Some(0)), ("2", Some(2)), ("left", None)] {
            let (c, bad) = parse_config(&format!("second_monitor = {value}"));
            assert_eq!((c.second, bad.is_empty()), (to.unwrap_or(0), to.is_some()));
        }
    }

    /// On another screen the page stays as the player goes back out of it,
    /// the game played meanwhile; its key gives it the keys again, and then
    /// the game: it stays.
    #[test]
    fn a_page_on_another_screen_stays_while_playing() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        *board() = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        board().close();
        page_key_pressed();
        assert!(board_open_now() && game_held() && !board_aside());
        assert!(game_stopped());
        ASIDE.store(true, Ordering::Release);
        assert!(board_aside() && game_held() && !game_stopped());
        assert!(hand_back(&mut board()));
        assert!(board_open_now() && board_aside() && !game_held() && !game_stopped());
        page_key_pressed();
        assert!(board_open_now() && game_held() && !game_stopped());
        page_key_pressed();
        assert!(board_aside() && !game_held() && !game_stopped());
        board().close();
        assert!(!board_open_now() && !game_held() && !board_aside());
        // Its screen gone, it is over the game again; or shut, while playing.
        for played in [false, true] {
            page_key_pressed();
            ASIDE.store(true, Ordering::Release);
            if played {
                hand_back(&mut board());
            }
            other_screen_gone();
            assert_eq!((board_open_now(), board_aside()), (!played, false));
            board().close();
        }
    }

    /// Opened there it only shows, the game going on; pressed again it is
    /// used, and once more the game is. The game never stands for it. It comes
    /// by itself, and once shut by hand only as it is asked for.
    #[test]
    fn a_page_opens_on_another_screen_with_the_game_played_on() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        *board() = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        board().close();
        change_config(|c| c.second = 99, "second_monitor", "99");
        page_key_pressed();
        assert!(board_aside() && !game_held() && !game_stopped());
        page_key_pressed();
        assert!(board_aside() && game_held() && !game_stopped());
        page_key_pressed();
        assert!(board_aside() && !game_held() && !game_stopped());
        aside_shut();
        assert!(!board_open_now() && !game_held() && !game_stopped());
        aside_by_itself();
        assert!(!board_open_now());
        // (Shut by hand, its key has it there to be used at once.)
        page_key_pressed();
        assert!(board_aside() && game_held() && !game_stopped());
        board().close();
        // By itself, but not before the welcome window and what is new.
        change_config(|c| c.tutorial = true, "tutorial", "on");
        aside_by_itself();
        assert!(!board_open_now());
        let seen = [u16::MAX; 3];
        change_config(
            |c| (c.tutorial, c.news_seen) = (false, seen),
            "tutorial",
            "off",
        );
        aside_by_itself();
        assert!(board_aside() && !game_held() && !game_stopped());
        // It can have the whole screen, and be a window again.
        let out = (1920.0, 1080.0);
        let window = page_size(out);
        assert!(!aside_full() && window.0 < out.0 && window.1 < out.1);
        aside_full_switch();
        assert!(aside_full() && board_aside() && !game_held());
        assert_eq!((page_size(out), page_origin(out, out)), (out, (0.0, 0.0)));
        assert_eq!((board_left(1920, 1920), board_top(1080, 1080)), (0, 0));
        aside_full_switch();
        assert!(!aside_full() && page_size(out) == window);
        board().close();
        aside_full_switch();
        assert!(!config().second_full);
        // Clicked while it only shows it is used, and the game is not.
        page_key_pressed();
        assert!(board_aside() && !game_held());
        assert!(clicked_on_aside() && game_held() && !game_stopped());
        assert!(!clicked_on_aside() && game_held());
        // Handed back it only shows again.
        assert!(hand_back(&mut board()) && board_aside() && !game_held());
        board().close();
        assert!(!clicked_on_aside() && !game_held());
        // A key to be caught, clicked for while it only shows, is the page's.
        page_key_pressed();
        board().settings = Some(Settings::default());
        wait_for(&mut board(), Capture::Key);
        assert!(capturing_key() && game_held() && !game_stopped());
        end_capture(&mut board());
        board().close();
        // From the map's filter it is there to be used at once, open or not.
        for open in [false, true] {
            if open {
                page_key_pressed();
            }
            page_in_place();
            assert!(board_aside() && game_held() && !game_stopped(), "{open}");
            board().close();
        }
        change_config(|c| c.second = 0, "second_monitor", "off");
    }

    /// The gear's rows that change what the list shows make it anew.
    #[test]
    fn the_list_is_made_anew_after_what_it_shows_is_set() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], checklist::Reading::Never);
        let mut b = board_of(Vec::new(), Hidden::Folded, 0, (1920.0, 1080.0));
        b.filter = Filter::Checklist;
        for row in [Row::Nearby, Row::NearbyRange, Row::Veil, Row::Language] {
            b.items.clear();
            row_changed(&mut b, row);
            assert!(!b.items.is_empty(), "{row:?}");
        }
        b.items.clear();
        row_changed(&mut b, Row::Mark);
        assert!(b.items.is_empty());
    }

    /// Back from the welcome window (opened from the gear) the gear's last
    /// row is the chosen one, and in sight on a page too small for all rows.
    #[test]
    fn back_from_the_welcome_window_the_chosen_row_is_in_sight() {
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let size = (1920.0 / 1.3, 1080.0 / 1.3);
        let mut b = board_of(Vec::new(), Hidden::Folded, 0, size);
        b.settings = Some(Settings::default());
        welcome::open(&mut b, true);
        assert!(welcome::shows());
        welcome::input(&mut b, NAV_BACK, NAV_BACK);
        assert!(b.welcome.is_none() && !welcome::shows());
        let s = b.settings.expect("the gear's page");
        assert_eq!(s.row, ROWS.len() - 1);
        let view = b.layout().view;
        let top = ROWS_TOP + row_top(&ROWS, s.row) - f32::from(s.scroll);
        assert!(s.scroll > 0, "the rows all fit: no test of it");
        assert!(top >= 0.0 && top + ROW_TALL <= view, "{top} of {view}");
        // (The list behind was made again.)
        assert!(!b.items.is_empty());
    }

    /// Several settings are written as one, and what is so already is not
    /// written again.
    #[test]
    fn settings_are_written_together_and_only_when_changed() {
        let text = "; mine\nlist_width = 100\nlist_height=100\nsound = on\n";
        let same = [("list_width", "100"), ("list_height", "100")];
        assert_eq!(with_settings(text, &same), None);
        assert_eq!(with_settings(text, &[]), None);
        let new = with_settings(text, &[("list_width", "80"), ("list_height", "90")]);
        assert_eq!(
            new.as_deref(),
            Some("; mine\nlist_width = 80\nlist_height = 90\nsound = on\n")
        );
        // One of two changed: both are in what is written.
        let new = with_settings(text, &[("list_width", "100"), ("volume", "40")]);
        assert_eq!(
            new.as_deref(),
            Some("; mine\nlist_width = 100\nlist_height=100\nsound = on\nvolume = 40\n")
        );
        // (A setting in a comment is not set.)
        assert!(with_settings("; sound = on\n", &[("sound", "on")]).is_some());
    }

    /// From a size, a range or a time that is not one of the gear's, a step
    /// goes to the next one that way, not past it.
    #[test]
    fn a_step_from_between_two_goes_to_the_next() {
        assert_eq!(stepped(&SIZES, 95, true, true), 100);
        assert_eq!(stepped(&SIZES, 95, false, true), 90);
        assert_eq!(stepped(&SIZES, 100, true, true), 110);
        assert_eq!(stepped(&SIZES, 100, false, true), 90);
        assert_eq!(stepped(&SIZES, 50, true, true), 80);
        // Round the ends.
        assert_eq!(stepped(&SIZES, SIZE_FULL, true, true), 80);
        assert_eq!(stepped(&SIZES, 50, false, true), SIZE_FULL);
        assert_eq!(stepped(&NEARBY_RANGES, 250, true, true), 300);
        assert_eq!(stepped(&NEARBY_RANGES, 250, false, true), 200);
        // The seconds stop at their ends.
        assert_eq!(stepped(&SECONDS, 7, true, false), 8);
        assert_eq!(stepped(&SECONDS, 7, false, false), 6);
        assert_eq!(stepped(&SECONDS, 15, true, false), 15);
        assert_eq!(stepped(&SECONDS, 3, false, false), 3);
    }

    /// The editor of the places shows the notice as off exactly when none
    /// would show: without the notices a line's has no say.
    #[test]
    fn the_notice_is_off_in_the_editor_when_none_shows() {
        let with = |popup, line_popup| Config {
            popup,
            line_popup,
            ..Config::default()
        };
        assert!(Element::Notice.shown(&with(true, true)));
        assert!(Element::Notice.shown(&with(true, false)));
        assert!(!Element::Notice.shown(&with(false, true)));
        assert!(!Element::Notice.shown(&with(false, false)));
    }

    /// Gone into a line, the places nearby are still those of the parts'
    /// column (the other one then): what `near_moved` compares.
    #[test]
    fn the_places_nearby_are_read_from_the_parts_column() {
        let near = corner::Near {
            place: 3,
            far: 40,
            turn: 0,
            rise: None,
        };
        let mut b = board_of(vec![Item::Near(near)], Hidden::Folded, 0, (1920.0, 1080.0));
        assert_eq!(near_shown(&b), [near]);
        std::mem::swap(&mut b.items, &mut b.other.items);
        b.deep = true;
        assert_eq!(near_shown(&b), [near]);
    }

    /// An earlier save loaded while the page is closed: a mission it has
    /// not reached is not named by the map's names (the card nearby), nor
    /// are its photos shown, though nothing listed the map anew.
    #[test]
    fn a_mission_not_reached_in_the_save_loaded_is_not_named() {
        use checklist::Reading;
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        if !config().veil {
            // (Some test left the names shown: nothing is kept back.)
            return;
        }
        let lang = config().lang;
        let place = (0..map::data().places.len())
            .find(|&i| map::data().places[i].step == "story/gear-up")
            .unwrap();
        // Far on: the mission before it is done, so its name shows.
        let done = [("story/prologue", 1), ("story/gone-fishing", 1)];
        checklist::set_for_tests(None, &done, Reading::Never);
        assert!(!map::secret(place));
        let name = map::place_name(lang, place);
        // The earlier save: nothing done. (As `counts_gone` and
        // `counts_read` do, this changes what is done; the page is closed,
        // and no list is made.)
        checklist::set_for_tests(None, &[], Reading::Never);
        assert!(map::secret(place));
        assert_ne!(map::place_name(lang, place), name);
        assert!(map::photos_of(place).is_empty());
        // And back.
        checklist::set_for_tests(None, &done, Reading::Never);
        assert_eq!(map::place_name(lang, place), name);
        checklist::set_for_tests(None, &[], Reading::Never);
    }

    /// With the search circles on, a thing hidden about the world shows as a
    /// circle it is somewhere in, and nothing tells where in it: till it is
    /// had, or its exact place is asked for.
    #[test]
    fn a_hidden_thing_is_only_a_circle_till_it_is_had() {
        use checklist::Reading;
        use map::circles::{self, shown_at, vague};
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], Reading::Never);
        circles::untold_for_tests();
        guide::stop("another test");
        let d = map::data();
        let lang = config().lang;
        let of = |key: &str| {
            let l = d.layers.iter().find(|l| l.key == key).unwrap();
            l.places.clone()
        };
        let exact = |i: usize| (d.places[i].x, d.places[i].y);
        // Off, as at first: each is where it is.
        assert_eq!(Config::default().search_circle, 0);
        assert!((0..d.places.len()).all(|i| vague(i).is_none() && shown_at(i) == exact(i)));
        // One with a name of its own that is no step.
        let named = of("eggs").find(|&i| {
            let own = map::own_name_for_tests(Lang::En, i);
            !own.is_empty() && !map::place_near(lang, i).is_empty()
        });
        let place = named.unwrap();
        let name = map::place_name(lang, place);
        while config().search_circle != 100 {
            settings_step(Row::SearchCircle, true);
        }
        assert_eq!(vague(place), Some(100.0));
        let middle = shown_at(place);
        assert_eq!(middle, circles::middle(place, 100.0));
        // Neither its name, nor what is by it, nor its photo or height.
        assert_ne!(map::place_name(lang, place), name);
        let district = map::district_of_place(place);
        assert!(map::place_name(lang, place).ends_with(district));
        let word = |key| checklist::word(lang, key);
        assert_eq!(map::place_hint(lang, place), word("@circle_in"));
        assert!(map::place_near(lang, place).is_empty() && map::photos_of(place).is_empty());
        assert_eq!(map::spot(place), Some(map::Spot::Circle));
        assert_eq!(circles::circles().spot(place).2, None);
        // The sign in its middle is another one than where a thing is.
        let asked = || map_page::vague(&circles::circles(), place) != 0;
        assert!(asked());
        // Nor does a search by its name tell.
        let own = map::own_name_for_tests(lang, place);
        let found = |i: &Item| matches!(i, Item::Map(map::Row::Spot(p)) if *p == place);
        assert!(!map::rows(own, lang).iter().any(found));
        // What one goes to is where it is: shops, missions, robberies, races.
        for key in [
            "guns",
            "food",
            "story",
            "banks",
            "races",
            "landmarks",
            "jobs",
        ] {
            assert!(of(key).all(|i| vague(i).is_none()), "{key}");
        }
        // The way there leads to the circle's middle, as far as its edge.
        let me = |x: f32, y: f32| Here {
            x,
            y,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        let out = me(middle.0, middle.1 - 400.0);
        map::me_for_tests(Some(out));
        guide::go_to(place, Some(out));
        let arrow = guide_now(Some(out)).unwrap();
        assert_eq!((arrow.metres, arrow.rise), (400, 0));
        let inside = me(middle.0, middle.1 - 99.0);
        assert!(guide_now(Some(inside)).is_none() && !guiding());
        // From within there is nowhere to lead.
        map::me_for_tests(Some(inside));
        assert!(!guide::can(place));
        map::me_for_tests(Some(out));
        assert!(guide::can(place));
        // Had, it is where it is; not had after all, the same circle again.
        checklist::place_ticked(place, true);
        assert_eq!((vague(place), shown_at(place)), (None, exact(place)));
        assert_eq!(map::place_name(lang, place), name);
        checklist::place_ticked(place, false);
        assert_eq!(shown_at(place), middle);
        // Asked for, that one is told, and no other.
        guide::go_to(place, Some(out));
        let changes = checklist::changes();
        assert!(circles::reveal(place) && !circles::reveal(place));
        assert!(checklist::changes() > changes && guiding());
        assert_eq!((vague(place), shown_at(place)), (None, exact(place)));
        assert!(!asked());
        assert_eq!(map::place_name(lang, place), name);
        guide::stop("the test is done");
        let others = of("eggs").filter(|&i| i != place);
        assert!(others.clone().all(|i| vague(i) == Some(100.0)));
        // The code of a safe comes after its place.
        let safe = map::place_of("native_safe_c47d33c70487bffc").unwrap();
        assert!(map::code_of(safe).is_none() && !map::tell_code(safe));
        assert!(circles::reveal(safe));
        assert!(map::code_of(safe).is_some_and(|c| !c.1));
        // Two that stand in one bunch by their circles do so there.
        let pins: Vec<(usize, bool)> = others.map(|i| (i, false)).collect();
        let lists = map::Lists {
            pins: pins.clone(),
            ..map::Lists::default()
        };
        assert_eq!(map::bunches(&lists, 0.001).len(), pins.len());
        // Off again, after the largest; and in the file as it was.
        while config().search_circle != 0 {
            settings_step(Row::SearchCircle, true);
        }
        assert!((0..d.places.len()).all(|i| vague(i).is_none()));
        circles::untold_for_tests();
        map::me_for_tests(None);
        checklist::set_for_tests(None, &[], Reading::Never);
    }

    #[test]
    fn the_circles_size_is_read() {
        let read = |text: &str| parse_config(text).0.search_circle;
        for (text, r) in [
            ("search_circle = 25", 25),
            ("search_circle = 75", 75),
            ("search_circle = 150", 150),
            ("search_circle = off", 0),
            ("", 0),
            // (Out of what it may be: as at first.)
            ("search_circle = 10", 0),
            ("search_circle = 151", 0),
            ("search_circle = on", 0),
        ] {
            assert_eq!(read(text), r, "{text}");
        }
        assert_eq!((SEARCH_CIRCLES[0], SEARCH_CIRCLES[1]), (0, 25));
        assert!(SEARCH_CIRCLES[1..].windows(2).all(|w| w[1] == w[0] + 5));
        assert_eq!(SEARCH_CIRCLES[26], *map::circles::SIZES.end());
    }

    /// What is done goes to a file of its own, beside the one that has the
    /// rest, and only once all of the game's counts are read.
    #[test]
    fn what_is_done_is_told_once_all_is_read() {
        use checklist::Reading;
        struct Here(PathBuf);
        impl Host for Here {
            fn title_id(&self) -> u32 {
                0x7952_987A
            }
            fn file(&self, _: &str) -> Option<PathBuf> {
                None
            }
            fn one_file(&self) -> Option<PathBuf> {
                Some(self.0.join("local_achievements.txt"))
            }
            fn key(&self, name: &str) -> Option<u8> {
                keys::key(name)
            }
            fn key_name(&self, vk: u8) -> String {
                keys::key_name(vk)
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
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        let dir = std::env::temp_dir().join(format!("told-whole-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        set_host(Box::leak(Box::new(Here(dir.clone()))));
        let key = "card_top_hooker_chastity_standard";
        checklist::set_for_tests(None, &[], Reading::Never);
        checklist::place_ticked(map::place_of(key).unwrap(), true);
        let file = dir.join("progress.txt");
        let counts = || Some(checklist::Counts::default());
        checklist::counts_read_as(counts(), false);
        assert!(!file.exists());
        checklist::counts_read_as(None, true);
        assert!(!file.exists());
        checklist::counts_read_as(counts(), true);
        let told = std::fs::read_to_string(&file).unwrap();
        assert!(told.lines().any(|l| l == format!("{key}\town")), "{told}");
        // From then on a tick is there at once, and one taken back is not.
        checklist::place_ticked(map::place_of(key).unwrap(), false);
        assert!(!std::fs::read_to_string(&file).unwrap().contains(key));
        // Another save: first it is read whole.
        counts_gone();
        checklist::place_ticked(map::place_of(key).unwrap(), true);
        assert!(!std::fs::read_to_string(&file).unwrap().contains(key));
        // (The player's own file has nothing of it.)
        let one = std::fs::read_to_string(dir.join("local_achievements.txt")).unwrap_or_default();
        assert!(!one.contains("progress.txt"));
        checklist::set_for_tests(None, &[], Reading::Never);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// How far the places are is made once and kept until what is done
    /// changes: a tick, the game's counts, the achievements' progress.
    #[test]
    fn the_places_are_kept_until_something_changes() {
        use checklist::Reading;
        let _page = PAGE.lock().unwrap_or_else(PoisonError::into_inner);
        checklist::set_for_tests(None, &[], Reading::Never);
        let first = checklist::places_had();
        assert!(Arc::ptr_eq(&first, &checklist::places_had()));
        assert_eq!(checklist::place_had(0), first[0]);
        let open = checklist::places_open();
        assert!(Arc::ptr_eq(&open, &checklist::places_open()));
        // The achievements' progress changed: made anew, the same.
        let changes = checklist::changes();
        checklist::progress_changed();
        assert!(checklist::changes() > changes);
        let again = checklist::places_had();
        assert!(!Arc::ptr_eq(&first, &again));
        assert_eq!(*first, *again);
        // A tick by hand: anew, and it shows.
        let place = map::place_of("card_top_hooker_chastity_standard").unwrap();
        assert!(!checklist::place_had(place).done() && checklist::places_open()[place]);
        checklist::place_ticked(place, true);
        assert!(checklist::place_had(place).done() && !checklist::places_open()[place]);
        checklist::place_ticked(place, false);
        assert!(!checklist::place_had(place).done());
        // The game's counts gone (another save): anew.
        let before = checklist::places_had();
        counts_gone();
        assert!(!Arc::ptr_eq(&before, &checklist::places_had()));
        checklist::set_for_tests(None, &[], Reading::Never);
    }
}
