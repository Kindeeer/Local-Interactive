//! What the user made themself, besides the ticks: the sets of the map's
//! filter, the notes about places, the shops they were at. Each is a part of its own in the file
//! (`store`), and all of them go into a copy of the progress together.

use std::collections::BTreeMap;
use std::io::ErrorKind;
use std::sync::{Mutex, PoisonError};

use super::map;
use super::store;

/// Something of the user's own, kept as a part named `name`: read when it is
/// first asked for, written whenever it changes.
pub(crate) struct Kept<T: 'static> {
    name: &'static str,
    /// What the part begins with: what it is, for who looks into the file.
    about: &'static str,
    read: fn(&str) -> T,
    text: fn(&T) -> String,
    now: Mutex<Now<T>>,
    /// The turn of the last text written: of two writers at once the newer
    /// text stays.
    written: Mutex<u64>,
}

struct Now<T> {
    all: Option<T>,
    /// It could not be read: it is not written over this run.
    frozen: bool,
    turn: u64,
}

impl<T: Default + Clone + PartialEq> Kept<T> {
    pub(crate) const fn new(
        name: &'static str,
        about: &'static str,
        read: fn(&str) -> T,
        text: fn(&T) -> String,
    ) -> Kept<T> {
        Kept {
            name,
            about,
            read,
            text,
            now: Mutex::new(Now {
                all: None,
                frozen: false,
                turn: 0,
            }),
            written: Mutex::new(0),
        }
    }

    fn held<R>(&self, f: impl FnOnce(&mut Now<T>) -> R) -> R {
        let mut now = self.now.lock().unwrap_or_else(PoisonError::into_inner);
        if now.all.is_none() {
            let (all, frozen) = match store::read(self.name) {
                Ok(bytes) => ((self.read)(&super::decode(&bytes)), false),
                Err(e) if e.kind() == ErrorKind::NotFound => (T::default(), false),
                Err(e) => {
                    tracing::warn!(name = self.name, "not read ({e}); not written this run");
                    (T::default(), true)
                }
            };
            (now.all, now.frozen) = (Some(all), frozen);
        }
        f(&mut now)
    }

    pub(crate) fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        self.held(|now| f(now.all.get_or_insert_default()))
    }

    /// Changes it, and writes it down; whether it is another now.
    pub(crate) fn change(&self, how: impl FnOnce(&mut T)) -> bool {
        let (text, turn, frozen) = {
            let mut out = None;
            self.held(|now| {
                let all = now.all.get_or_insert_default();
                let was = all.clone();
                how(all);
                if *all != was {
                    now.turn += 1;
                    out = Some((
                        (self.text)(now.all.get_or_insert_default()),
                        now.turn,
                        now.frozen,
                    ));
                }
            });
            let Some(out) = out else {
                return false;
            };
            out
        };
        if !frozen {
            let mut written = self.written.lock().unwrap_or_else(PoisonError::into_inner);
            if turn > *written {
                match store::write(self.name, &format!("{}{text}", self.about)) {
                    Ok(()) => *written = turn,
                    Err(e) => tracing::warn!(name = self.name, "not written: {e}"),
                }
            }
        }
        true
    }
}

/// The parts of a line of one of these, `n` of them, the last with all that
/// is left; None: not a line of theirs.
pub(crate) fn fields<const N: usize>(line: &str) -> Option<[&str; N]> {
    let line = line.trim_start_matches('\u{FEFF}').trim_end();
    if line.starts_with('#') {
        return None;
    }
    let mut parts = line.splitn(N, '\t');
    let mut out = [""; N];
    for part in &mut out {
        *part = parts.next()?;
    }
    Some(out)
}

/// What was typed, as it is kept: one line, no space around it, no more
/// than `most` characters.
pub(crate) fn tidy(text: &str, most: usize) -> String {
    let line: String = (text.chars())
        .map(|ch| if ch.is_control() { ' ' } else { ch })
        .collect();
    let line: String = line.trim().chars().take(most).collect();
    line.trim_end().to_owned()
}

// -------------------------------------------------------- the filter's sets

/// A set of the filter: what of the map shows, under a name.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct FilterSet {
    pub(crate) name: String,
    pub(crate) hide_done: bool,
    /// The layers' keys, and those of the animals and vehicles.
    pub(crate) layers: Vec<String>,
    pub(crate) species: Vec<String>,
}

/// How many of their own the user can have, and how long a name is.
pub(crate) const SETS: usize = 8;
pub(crate) const SET_NAME: usize = 24;

fn listed(keys: &[String]) -> String {
    if keys.is_empty() {
        "-".to_owned()
    } else {
        keys.join(",")
    }
}

fn keys_in(text: &str) -> Vec<String> {
    let keys = text.split(',').map(str::trim);
    keys.filter(|k| !k.is_empty() && *k != "-")
        .map(str::to_owned)
        .collect()
}

fn sets_in(text: &str) -> Vec<FilterSet> {
    let mut out: Vec<FilterSet> = Vec::new();
    for [hide, layers, species, name] in text.lines().filter_map(fields::<4>) {
        let name = tidy(name, SET_NAME);
        if name.is_empty() || out.len() >= SETS || out.iter().any(|s| s.name == name) {
            continue;
        }
        out.push(FilterSet {
            name,
            hide_done: hide.trim() == "1",
            layers: keys_in(layers),
            species: keys_in(species),
        });
    }
    out
}

fn sets_text(sets: &Vec<FilterSet>) -> String {
    let mut out = String::new();
    for s in sets {
        out.push_str(&format!(
            "{}\t{}\t{}\t{}\n",
            u8::from(s.hide_done),
            listed(&s.layers),
            listed(&s.species),
            s.name
        ));
    }
    out
}

pub(crate) static SETS_KEPT: Kept<Vec<FilterSet>> = Kept::new(
    "filters.txt",
    "# Your sets of the map's filter: <done hidden>\t<layers>\t<animals, vehicles>\t<name>\n",
    sets_in,
    sets_text,
);

/// The user's own sets, in the order they were made.
pub(crate) fn sets() -> Vec<FilterSet> {
    SETS_KEPT.with(Vec::clone)
}

/// Keeps `set`, in place of one of the same name; false: there is no room.
pub(crate) fn keep_set(set: FilterSet) -> bool {
    if set.name.is_empty() {
        return false;
    }
    let mut fits = true;
    SETS_KEPT.change(|all| {
        let same = all
            .iter()
            .position(|s| s.name.to_lowercase() == set.name.to_lowercase());
        match same {
            Some(i) => all[i] = set,
            None if all.len() < SETS => all.push(set),
            None => fits = false,
        }
    });
    fits
}

pub(crate) fn drop_set(name: &str) {
    SETS_KEPT.change(|all| all.retain(|s| s.name != name));
}

// --------------------------------------------------------------- the notes

/// How long a note is, in characters.
pub(crate) const NOTE: usize = 200;

/// By the places' keys (also those no map of this version has).
type Notes = BTreeMap<String, String>;

fn notes_in(text: &str) -> Notes {
    let lines = text.lines().filter_map(fields::<2>);
    lines
        .map(|[place, note]| {
            // (A place may have had another key before.)
            let place = map::place_of(place).map_or(place, |p| map::data().places[p].key);
            (place.to_owned(), tidy(note, NOTE))
        })
        .filter(|(place, note)| !place.is_empty() && !note.is_empty())
        .collect()
}

fn notes_text(notes: &Notes) -> String {
    let lines = notes.iter();
    lines
        .map(|(place, note)| format!("{place}\t{note}\n"))
        .collect()
}

pub(crate) static NOTES_KEPT: Kept<Notes> = Kept::new(
    "notes.txt",
    "# Your notes about places: <place>\t<note>\n",
    notes_in,
    notes_text,
);

/// The user's note about `place`.
pub(crate) fn note(place: usize) -> Option<String> {
    let key = map::data().places[place].key;
    NOTES_KEPT.with(|all| all.get(key).cloned())
}

/// The places with a note.
pub(crate) fn noted() -> std::collections::HashSet<usize> {
    NOTES_KEPT.with(|all| all.keys().filter_map(|k| map::place_of(k)).collect())
}

/// The places whose note is one `of` those looked for.
pub(crate) fn notes_with(of: impl Fn(&str) -> bool) -> std::collections::HashSet<usize> {
    NOTES_KEPT.with(|all| {
        let found = all.iter().filter(|(_, note)| of(note));
        found.filter_map(|(k, _)| map::place_of(k)).collect()
    })
}

/// The note about `place` is `text`; none when that is empty.
pub(crate) fn set_note(place: usize, text: &str) {
    let key = map::data().places[place].key;
    let text = tidy(text, NOTE);
    let another = NOTES_KEPT.change(|all| {
        if text.is_empty() {
            all.remove(key);
        } else {
            all.insert(key.to_owned(), text);
        }
    });
    if another {
        super::checklist::progress_changed();
    }
}

// --------------------------------------------------------------- the visits

/// When the player was at each shop last, by its key.
type Visits = BTreeMap<String, u64>;

fn visits_in(text: &str) -> Visits {
    (text.lines().filter_map(fields::<2>))
        .filter_map(|[place, at]| Some((place.to_owned(), at.trim().parse().ok()?)))
        .collect()
}

fn visits_text(all: &Visits) -> String {
    all.iter().map(|(p, at)| format!("{p}\t{at}\n")).collect()
}

static VISITS_KEPT: Kept<Visits> = Kept::new(
    "visits.txt",
    "# The shops you were at: <place>\t<when, in seconds since 1970>\n",
    visits_in,
    visits_text,
);

pub(crate) fn visited_at(place: usize) -> Option<u64> {
    let key = map::data().places[place].key;
    VISITS_KEPT.with(|all| all.get(key).copied())
}

pub(crate) fn visited() -> std::collections::HashSet<usize> {
    VISITS_KEPT.with(|all| all.keys().filter_map(|k| map::place_of(k)).collect())
}

/// The player was at `place` now, or (`been` false) never.
pub(crate) fn visit(place: usize, been: bool) {
    let key = map::data().places[place].key;
    let another = VISITS_KEPT.change(|all| {
        if been {
            all.insert(key.to_owned(), super::now());
        } else {
            all.remove(key);
        }
    });
    if another {
        super::checklist::progress_changed();
    }
}

// --------------------------------------------------------------- the route

/// How many places the user's own route has at the most.
pub(crate) const STOPS: usize = 20;

/// The places in their order, and whether the player was at each since it
/// began.
type Stops = Vec<(usize, bool)>;

fn route_in(text: &str) -> Stops {
    let mut out = Stops::new();
    for [place, been] in text.lines().filter_map(fields::<2>) {
        if let Some(place) = map::place_of(place)
            && out.len() < STOPS
            && !out.iter().any(|s| s.0 == place)
        {
            out.push((place, been.trim() == "1"));
        }
    }
    out
}

fn route_text(stops: &Stops) -> String {
    let key = |p: usize| map::data().places[p].key;
    let lines = stops.iter();
    lines
        .map(|&(p, been)| format!("{}\t{}\n", key(p), u8::from(been)))
        .collect()
}

/// (Not in the copies: it is what is to be done now, not what was done.)
static ROUTE_KEPT: Kept<Stops> = Kept::new(
    "route.txt",
    "# Your own route, in order: <place>\t<been there>\n",
    route_in,
    route_text,
);

pub(crate) fn route() -> Stops {
    ROUTE_KEPT.with(Vec::clone)
}

fn route_changed(how: impl FnOnce(&mut Stops)) {
    if ROUTE_KEPT.change(how) {
        super::checklist::progress_changed();
    }
}

/// Puts `place` at its end; false: there is no room.
pub(crate) fn route_add(place: usize) -> bool {
    let mut fits = true;
    route_changed(|all| {
        if !all.iter().any(|s| s.0 == place) {
            fits = all.len() < STOPS;
            if fits {
                all.push((place, false));
            }
        }
    });
    fits
}

pub(crate) fn route_drop(place: usize) {
    route_changed(|all| all.retain(|s| s.0 != place));
}

pub(crate) fn route_clear() {
    route_changed(Vec::clear);
}

/// `place` changes places with the one before it, or after it.
pub(crate) fn route_move(place: usize, up: bool) {
    route_changed(|all| {
        let Some(at) = all.iter().position(|s| s.0 == place) else {
            return;
        };
        let to = if up { at.checked_sub(1) } else { Some(at + 1) };
        if let Some(to) = to.filter(|&to| to < all.len()) {
            all.swap(at, to);
        }
    });
}

/// The player was at `place`, or left it out.
pub(crate) fn route_been(place: usize) {
    route_changed(|all| {
        for stop in all.iter_mut().filter(|s| s.0 == place) {
            stop.1 = true;
        }
    });
}

/// All of it is to be gone to again.
pub(crate) fn route_anew() {
    route_changed(|all| all.iter_mut().for_each(|s| s.1 = false));
}

// --------------------------------------------------------------- the copies

/// What they are called together, in a copy taken elsewhere (`carry`).
pub(crate) const COPY: &str = "mine.txt";

/// All of these as one text, for a copy of the progress: each line of each
/// after the name of what it is of.
pub(crate) fn copy_text() -> String {
    fn put<T: Default + Clone + PartialEq>(kept: &Kept<T>, out: &mut String) {
        for line in kept.with(kept.text).lines() {
            out.push_str(&format!("{}\t{line}\n", kept.name));
        }
    }
    let mut out = "# What you made yourself: <part>\t<its line>\n".to_owned();
    put(&SETS_KEPT, &mut out);
    put(&NOTES_KEPT, &mut out);
    put(&VISITS_KEPT, &mut out);
    out
}

/// Whether what is kept as `name` is among those.
pub(crate) fn copied(name: &str) -> bool {
    [SETS_KEPT.name, NOTES_KEPT.name, VISITS_KEPT.name].contains(&name)
}

/// All of these for a copy; None when one could not be read this run.
pub(crate) fn copy_whole() -> Option<String> {
    let frozen = SETS_KEPT.held(|now| now.frozen)
        || NOTES_KEPT.held(|now| now.frozen)
        || VISITS_KEPT.held(|now| now.frozen);
    (!frozen).then(copy_text)
}

/// Those that are a profile's own (`profile`), as text like that of a copy;
/// None when one could not be read. (The sets of the filter are the same for
/// all of them.)
pub(crate) fn of_a_profile() -> Option<String> {
    fn put<T: Default + Clone + PartialEq>(kept: &Kept<T>, out: &mut String) -> Option<()> {
        let (text, frozen) =
            kept.held(|now| ((kept.text)(now.all.get_or_insert_default()), now.frozen));
        for line in text.lines() {
            out.push_str(&format!("{}\t{line}\n", kept.name));
        }
        (!frozen).then_some(())
    }
    let mut out = String::new();
    put(&NOTES_KEPT, &mut out)?;
    put(&VISITS_KEPT, &mut out)?;
    put(&ROUTE_KEPT, &mut out)?;
    Some(out)
}

/// Those are as in `text`.
pub(crate) fn profile_restored(text: &str) {
    take(&NOTES_KEPT, text);
    take(&VISITS_KEPT, text);
    take(&ROUTE_KEPT, text);
}

/// Whether there is nothing of the user's own.
#[cfg(test)]
pub(crate) fn none() -> bool {
    copy_text().lines().count() == 1
}

/// What `text` has of `kept` is it from now on.
fn take<T: Default + Clone + PartialEq>(kept: &Kept<T>, text: &str) {
    let mine: String = (text.lines())
        .filter_map(fields::<2>)
        .filter(|[of, _]| *of == kept.name)
        .map(|[_, line]| format!("{line}\n"))
        .collect();
    kept.change(|now| *now = (kept.read)(&mine));
}

/// All of these are as in a copy's `text`.
pub(crate) fn restore(text: &str) {
    take(&SETS_KEPT, text);
    take(&NOTES_KEPT, text);
    take(&VISITS_KEPT, text);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sets_and_notes_come_back_as_they_were() {
        let set = |name: &str, layers: &[&str]| FilterSet {
            name: name.to_owned(),
            hide_done: layers.len() > 1,
            layers: layers.iter().map(|l| (*l).to_owned()).collect(),
            species: Vec::new(),
        };
        let all = vec![set("[[x]]", &[]), set("Moje, żółte\u{1F600}", &["a", "b"])];
        assert_eq!(sets_in(&sets_text(&all)), all);
        // What is not a line of theirs is passed over, and one name is one.
        let odd = "# x\n1\ta\n1\ta\t-\t \n0\t-\t-\tA\n1\t-\t-\tA\n";
        assert_eq!(sets_in(odd), [set("A", &[])]);
        let key = map::data().places[3].key;
        let mut notes = Notes::new();
        notes.insert(key.to_owned(), "klucz\tpod matą".to_owned());
        notes.insert("not-there".to_owned(), "kept".to_owned());
        let back = notes_in(&notes_text(&notes));
        assert_eq!(back.len(), 2);
        assert_eq!(back[key], "klucz pod matą");
        assert_eq!(notes_in(&notes_text(&back)), back);
    }

    #[test]
    fn visits_are_read_as_they_were_written() {
        let all: Visits = [("a".to_owned(), 7), ("b".to_owned(), 1_790_000_000)].into();
        assert_eq!(visits_in(&visits_text(&all)), all);
        assert_eq!(visits_in("# x\na\t7\nb\tnever\nc\n").len(), 1);
    }

    #[test]
    fn a_route_is_read_as_it_was_written() {
        let stops: Stops = vec![(7, true), (3, false), (90, false)];
        assert_eq!(route_in(&route_text(&stops)), stops);
        let key = map::data().places[7].key;
        let odd = format!("# x\nnowhere\t0\n{key}\t1\n{key}\t0\n{key}\n");
        assert_eq!(route_in(&odd), [(7, true)]);
        let long: Stops = (0..STOPS + 5).map(|p| (p, false)).collect();
        assert_eq!(route_in(&route_text(&long)).len(), STOPS);
    }

    #[test]
    fn what_is_typed_is_one_short_line() {
        assert_eq!(tidy("  a\r\nb  ", 10), "a  b");
        assert_eq!(tidy("ąęść ż", 5), "ąęść");
        assert_eq!(tidy("\t \n", 5), "");
    }
}
