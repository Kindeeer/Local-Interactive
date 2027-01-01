//! The map of Leonida: where things are (built in, see `map/places.txt`),
//! which of them it shows, where it looks, and how it is moved.
//!
//! Nothing is loaded from anywhere: it is all in the program.

use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::checklist::{self, Had};
use super::knows::Knows;
use super::{Config, Filter, Here, Item, Lang, folded, guide, own, photos, trip, went};

pub(crate) mod circles;
pub(crate) mod cooldown;
pub(crate) mod gangs;
pub(crate) mod herds;
pub(crate) mod plan;
pub(crate) mod region;
pub(crate) mod sets;
pub(crate) mod signs;
pub(crate) mod theirs;

/// Metres from the world's middle to its edge.
pub(crate) const EDGE: f32 = 16384.0;
/// How far the map can be looked at: metres a unit (a pixel at 1080 rows).
const NEAR: f32 = 0.45;
const FAR: f32 = 44.0;

// ------------------------------------------------------------ the data

/// A kind of places, shown or hidden together.
#[derive(Debug)]
pub(crate) struct Layer {
    pub(crate) key: &'static str,
    pub(crate) icon: usize,
    /// The checklist's line it belongs to ("": none).
    pub(crate) line: &'static str,
    /// Its places can be ticked.
    pub(crate) ticks: bool,
    /// Each of its places counts as one of its line.
    pub(crate) each: bool,
    /// Each whole set of them does.
    pub(crate) sets: bool,
    /// Its places are there again some time after they were had (robbed,
    /// emptied...).
    pub(crate) again: bool,
    /// Its places are ticked for being a member there: nothing to be had.
    pub(crate) member: bool,
    /// How long its places are not there again (`cd=`), unless their own say.
    pub(crate) rule: Option<cooldown::Rule>,
    pub(crate) places: Range<usize>,
}

impl Layer {
    /// Nothing of it is ever done (a shop, a cash machine...): told apart on
    /// the map from what is to be had.
    pub(crate) fn service(&self) -> bool {
        !self.ticks && self.line.is_empty()
    }

    /// Something of it is to be had: its places are told of nearby.
    pub(crate) fn to_be_had(&self) -> bool {
        (self.ticks || !self.line.is_empty()) && !self.member
    }
}

#[derive(Debug)]
pub(crate) struct Place {
    pub(crate) key: &'static str,
    pub(crate) layer: usize,
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) icon: usize,
    /// What it is of its layer ("": its layer has one kind).
    pub(crate) sub: &'static str,
    /// Its photos: of this very place, or none.
    pub(crate) photos: Vec<usize>,
    /// The checklist's step it is ("<line>/<step>"), or its steps, with
    /// commas between.
    pub(crate) step: &'static str,
    /// How high it is, in metres over the sea, where that is known.
    pub(crate) z: Option<i32>,
    /// It is only somewhere about there.
    pub(crate) about: bool,
    /// What the game keeps it under: one, or each thing that lies there
    /// (none: that is not known).
    pub(crate) game: Vec<u32>,
    /// Which one of its layer it is, by the districts' names, from 1.
    pub(crate) n: usize,
    /// The first place of its layer of the very same thing: a card or a
    /// watch that may lie at one of several places, a book's copies.
    pub(crate) same: usize,
    /// How long it is not there again once had (`cd=`), where its own.
    pub(crate) rule: Option<cooldown::Rule>,
    /// What else of the game's tells that it was had (`eo=`, `mb=`).
    pub(crate) knows: Option<Knows>,
}

/// How far a code is the one to type in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CodeKind {
    /// The same in every game.
    Same,
    /// Only the first time; another one after.
    First,
    /// For some players another of those.
    Differs,
    /// Another one each time.
    Varies,
}

/// The code to a door or a safe.
#[derive(Debug)]
pub(crate) struct Code {
    pub(crate) kind: CodeKind,
    /// "" when it is another one each time.
    pub(crate) code: &'static str,
    /// Where it is found: in English, and in Polish.
    at: [&'static str; 2],
    /// The same in the other languages is with their names, as "c.<place>".
    place: &'static str,
}

impl Code {
    pub(crate) fn found_at(&self, lang: Lang) -> &'static str {
        if matches!(lang, Lang::En | Lang::Pl) {
            return self.at[usize::from(lang == Lang::Pl)];
        }
        let own = named(lang, &format!("c.{}", self.place)).1;
        if own.is_empty() { self.at[0] } else { own }
    }
}

/// The codes, by their places.
fn codes() -> &'static HashMap<usize, Code> {
    static READ: OnceLock<HashMap<usize, Code>> = OnceLock::new();
    READ.get_or_init(|| {
        let lines = include_str!("map/codes.txt").lines();
        let read = |l: &'static str| {
            let mut f = l.split('|').map(str::trim);
            let key = f.next()?;
            let place = place_of(key)?;
            let kind = match f.next()? {
                "s" => CodeKind::Same,
                "f" => CodeKind::First,
                "d" => CodeKind::Differs,
                "v" => CodeKind::Varies,
                _ => return None,
            };
            let code = f.next()?;
            let at = [f.next()?, f.next()?];
            let code = Code {
                kind,
                code,
                at,
                place: key,
            };
            Some((place, code))
        };
        lines
            .filter(|l| !l.starts_with('#'))
            .filter_map(read)
            .collect()
    })
}

/// The places whose code was asked for, until the game is closed.
static TOLD: Mutex<BTreeSet<usize>> = Mutex::new(BTreeSet::new());

/// The code of `place`, if it has one, and whether it was asked for. (Not
/// while the place is only looked for.)
pub(crate) fn code_of(place: usize) -> Option<(&'static Code, bool)> {
    let code = codes().get(&place)?;
    if circles::vague(place).is_some() {
        return None;
    }
    let told = TOLD.lock().unwrap_or_else(PoisonError::into_inner);
    Some((code, told.contains(&place)))
}

/// Tells the code of `place`; whether there was one kept back.
pub(crate) fn tell_code(place: usize) -> bool {
    codes().contains_key(&place)
        && circles::vague(place).is_none()
        && (TOLD.lock().unwrap_or_else(PoisonError::into_inner)).insert(place)
}

impl Place {
    /// The checklist's steps it has.
    pub(crate) fn steps(&self) -> impl Iterator<Item = &'static str> {
        self.step.split(',').filter(|s| !s.is_empty())
    }
}

#[derive(Debug)]
pub(crate) struct Group {
    pub(crate) key: &'static str,
    pub(crate) layers: Range<usize>,
}

/// Animals, vehicles or weapons of a kind.
#[derive(Debug)]
pub(crate) struct Kind {
    pub(crate) key: &'static str,
    /// Which of the three: the key of their line in the checklist.
    pub(crate) what: &'static str,
    pub(crate) species: Range<usize>,
}

/// An animal or a vehicle, with where it is met; or a weapon.
#[derive(Debug)]
pub(crate) struct Species {
    pub(crate) key: &'static str,
    pub(crate) what: &'static str,
    /// What the game keeps it under, in its statistics and its lists (none:
    /// that is not known).
    pub(crate) game: Vec<u32>,
    /// It counts as one of its kind's line: not the one-off vehicles, nor
    /// the trailers.
    pub(crate) counts: bool,
    /// Its heat map (none for a weapon).
    heat: usize,
    pub(crate) n: u32,
    /// What it looks like.
    pub(crate) photo: Option<usize>,
}

#[derive(Debug)]
pub(crate) struct District {
    pub(crate) title: &'static str,
    pub(crate) x: f32,
    pub(crate) y: f32,
    /// From how near it is named: 0 the largest parts.
    pub(crate) z: u8,
}

#[derive(Debug, Default)]
pub(crate) struct Data {
    pub(crate) groups: Vec<Group>,
    pub(crate) layers: Vec<Layer>,
    pub(crate) places: Vec<Place>,
    pub(crate) kinds: Vec<Kind>,
    pub(crate) species: Vec<Species>,
    pub(crate) districts: Vec<District>,
    by_key: HashMap<&'static str, usize>,
    /// Of those that were on the map twice: the key that went, and the one
    /// that stays.
    were: HashMap<&'static str, &'static str>,
    by_step: HashMap<&'static str, usize>,
    by_met: HashMap<&'static str, usize>,
    /// How many places each set of a layer has.
    sets: HashMap<&'static str, u32>,
}

pub(crate) fn data() -> &'static Data {
    static READ: OnceLock<Data> = OnceLock::new();
    READ.get_or_init(|| parse(include_str!("map/places.txt")))
}

fn parse(text: &'static str) -> Data {
    let mut d = Data::default();
    let mut what = "";
    for l in text.lines() {
        let Some((kind, rest)) = l.split_once('|') else {
            continue;
        };
        let f: Vec<&'static str> = rest.split('|').collect();
        let at = |i: usize| f.get(i).copied().unwrap_or("");
        let n = |i: usize| at(i).parse::<usize>().unwrap_or(0);
        let m = |i: usize| at(i).parse::<f32>().unwrap_or(0.0);
        // (`cd=` and its rule, among the fields from `from` on.)
        let rule = |from: usize| {
            (f.iter().skip(from))
                .find_map(|f| f.strip_prefix("cd="))
                .and_then(cooldown::Rule::parse)
        };
        let hashes = |i: usize| -> Vec<u32> {
            (at(i).split(','))
                .filter_map(|h| u32::from_str_radix(h, 16).ok())
                .collect()
        };
        match kind {
            "G" => {
                let from = d.layers.len();
                d.groups.push(Group {
                    key: at(0),
                    layers: from..from,
                });
            }
            "L" => {
                let from = d.places.len();
                d.layers.push(Layer {
                    key: at(0),
                    icon: n(1),
                    line: at(2),
                    ticks: at(3).contains('t'),
                    each: at(3).contains('c'),
                    sets: at(3).contains('s'),
                    again: at(3).contains('r'),
                    member: at(3).contains('m'),
                    rule: rule(4),
                    places: from..from,
                });
                if let Some(g) = d.groups.last_mut() {
                    g.layers.end = d.layers.len();
                }
            }
            "P" => {
                let i = d.places.len();
                let layer = d.layers.len() - 1;
                let of = &mut d.layers[layer];
                of.places.end = i + 1;
                let icon = at(3).parse().unwrap_or(of.icon);
                d.places.push(Place {
                    key: at(0),
                    layer,
                    x: m(1),
                    y: m(2),
                    icon,
                    sub: at(4),
                    photos: (at(5).split(',')).filter_map(|p| p.parse().ok()).collect(),
                    about: at(6) == "~",
                    step: at(7),
                    // (0 is what the lists have where it is not known.)
                    z: at(8).parse().ok().filter(|&z| z != 0),
                    game: hashes(9),
                    n: 0,
                    same: i,
                    rule: rule(10),
                    knows: f.iter().skip(10).find_map(|f| Knows::parse(f)),
                });
                d.by_key.insert(at(0), i);
                if !at(7).is_empty() {
                    for step in at(7).split(',') {
                        d.by_step.entry(step).or_insert(i);
                    }
                }
            }
            "W" => {
                d.were.insert(at(0), at(1));
            }
            "H" => what = at(0),
            "K" => {
                let from = d.species.len();
                d.kinds.push(Kind {
                    key: at(0),
                    what,
                    species: from..from,
                });
            }
            "S" => {
                d.by_met.insert(at(0), d.species.len());
                d.species.push(Species {
                    key: at(0),
                    what,
                    game: hashes(4),
                    counts: at(5) != "x",
                    heat: n(1),
                    n: n(2) as u32,
                    photo: at(3).parse().ok(),
                });
                if let Some(k) = d.kinds.last_mut() {
                    k.species.end = d.species.len();
                }
            }
            "D" => d.districts.push(District {
                title: at(0),
                x: m(1),
                y: m(2),
                z: n(3) as u8,
            }),
            _ => {}
        }
    }
    // Those without a name are told apart by a number: the ones of a
    // district follow one another.
    for l in &d.layers {
        let mut order: Vec<(&str, usize)> = l
            .places
            .clone()
            .map(|i| (district_of(&d.districts, d.places[i].x, d.places[i].y), i))
            .collect();
        order.sort_unstable();
        for (n, (_, i)) in order.into_iter().enumerate() {
            d.places[i].n = n + 1;
        }
    }
    // One thing at several places is the game's one hash at each. (A car
    // somebody wants is not: its places are its missions.)
    for l in d.layers.iter().filter(|l| l.key != "jobs") {
        let mut first: HashMap<u32, usize> = HashMap::new();
        for i in l.places.clone() {
            if let [game] = d.places[i].game[..] {
                d.places[i].same = *first.entry(game).or_insert(i);
            }
        }
    }
    // An encounter known by what happens in it is one, wherever it may be.
    for l in d.layers.iter().filter(|l| l.key == ENCOUNTERS) {
        let mut first: HashMap<&str, usize> = HashMap::new();
        for i in l.places.clone() {
            let sub = d.places[i].sub;
            if !sub.is_empty() {
                d.places[i].same = *first.entry(sub).or_insert(i);
            }
        }
        // What the game knows of it, it knows for all of them; one alone may
        // be called what the game calls it.
        for i in l.places.clone() {
            let p = &d.places[i];
            match p.knows {
                Some(knows) if !p.sub.is_empty() => {
                    let sub = p.sub;
                    for q in d.places[l.places.clone()].iter_mut() {
                        if q.sub == sub {
                            q.knows = Some(knows);
                        }
                    }
                }
                None if p.sub.is_empty() => d.places[i].knows = Knows::by_name(p.key),
                _ => {}
            }
        }
    }
    for (i, p) in d.places.iter().enumerate() {
        if d.layers[p.layer].sets && p.same == i {
            *d.sets.entry(p.sub).or_default() += 1;
        }
    }
    d
}

const ENCOUNTERS: &str = "encounters";

/// Whether something may happen at the place: it is begun, then done.
pub(crate) fn encounter(place: usize) -> bool {
    let d = data();
    d.layers[d.places[place].layer].key == ENCOUNTERS
}

/// Whether pressing on the place only begins it: an encounter nothing was
/// told of yet.
pub(crate) fn begins(place: usize) -> bool {
    encounter(place) && checklist::place_had(place) == Had::No
}

/// Whether the place is the one that counts for its thing.
pub(crate) fn is_first(place: usize) -> bool {
    data().places[place].same == place
}

/// How many things a layer has: one at several places is one.
pub(crate) fn things(layer: usize) -> usize {
    data().layers[layer]
        .places
        .clone()
        .filter(|&p| is_first(p))
        .count()
}

/// The place called `key`, or called so before, if there is one.
pub(crate) fn place_of(key: &str) -> Option<usize> {
    let d = data();
    let key = d.were.get(key).copied().unwrap_or(key);
    d.by_key.get(key).copied()
}

/// The place of the checklist's step `key` ("<line>/<step>"), if any.
pub(crate) fn place_of_step(key: &str) -> Option<usize> {
    data().by_step.get(key).copied()
}

/// The animal, vehicle or weapon called `key`, if there is one.
pub(crate) fn met_of(key: &str) -> Option<usize> {
    data().by_met.get(key).copied()
}

/// How many of each line the places ticked make (`keys`: theirs).
pub(crate) fn counted<'a>(keys: impl Iterator<Item = &'a str>) -> HashMap<&'static str, u32> {
    let d = data();
    let mut lines: HashMap<&'static str, u32> = HashMap::new();
    let mut sets: HashMap<(&'static str, &'static str), u32> = HashMap::new();
    let things: BTreeSet<usize> = keys
        .filter_map(place_of)
        .map(|i| d.places[i].same)
        .collect();
    for p in things.into_iter().map(|i| &d.places[i]) {
        let layer = &d.layers[p.layer];
        if layer.each {
            *lines.entry(layer.line).or_default() += 1;
        } else if layer.sets {
            *sets.entry((layer.line, p.sub)).or_default() += 1;
        }
    }
    for ((line, set), n) in sets {
        if d.sets.get(set).is_some_and(|&all| n >= all) {
            *lines.entry(line).or_default() += 1;
        }
    }
    lines
}

// ------------------------------------------------------------ the names

const NAMES: [(Lang, &str); 14] = [
    (Lang::En, include_str!("map/names-en.txt")),
    (Lang::Pl, include_str!("map/names-pl.txt")),
    (Lang::De, include_str!("map/names-de.txt")),
    (Lang::Fr, include_str!("map/names-fr.txt")),
    (Lang::It, include_str!("map/names-it.txt")),
    (Lang::Es, include_str!("map/names-es.txt")),
    (Lang::Pt, include_str!("map/names-pt.txt")),
    (Lang::Ru, include_str!("map/names-ru.txt")),
    (Lang::Ja, include_str!("map/names-ja.txt")),
    (Lang::Ko, include_str!("map/names-ko.txt")),
    (Lang::ZhHans, include_str!("map/names-zh-hans.txt")),
    (Lang::ZhHant, include_str!("map/names-zh-hant.txt")),
    (Lang::Tr, include_str!("map/names-tr.txt")),
    (Lang::Uk, include_str!("map/names-uk.txt")),
];

type Names = HashMap<&'static str, (&'static str, &'static str)>;

/// What a step or a layer is about, and when it has to be done, in a language
/// that is neither English nor Polish: with its names, as "a.<key>" ("": it is
/// not there).
pub(crate) fn told(lang: Lang, key: &str) -> (&'static str, &'static str) {
    named(lang, &format!("a.{key}"))
}

/// What a statistic or a group of them is called, and the sentence about it
/// (`t.<key>`).
pub(crate) fn stat_named(lang: Lang, key: &str) -> (&'static str, &'static str) {
    named(lang, &format!("t.{key}"))
}

/// What `key` is called and the hint about it ("": none), in `lang` or in
/// English.
fn named(lang: Lang, key: &str) -> (&'static str, &'static str) {
    if let Lang::File(i) = lang {
        let own = super::lang_file::of(i).and_then(|l| l.place(key));
        return both(own.unwrap_or_default(), named(Lang::En, key));
    }
    static READ: [OnceLock<Names>; 14] = [const { OnceLock::new() }; 14];
    let of = |at: usize| {
        READ[at]
            .get_or_init(|| {
                NAMES[at]
                    .1
                    .lines()
                    .filter_map(|l| {
                        let (key, rest) = l.split_once('=')?;
                        Some((key, rest.split_once('|').unwrap_or((rest, ""))))
                    })
                    .collect()
            })
            .get(key)
            .copied()
            .unwrap_or_default()
    };
    let (name, hint) = of(NAMES.iter().position(|(l, _)| *l == lang).unwrap_or(0));
    let other = if name.is_empty() || hint.is_empty() {
        of(0)
    } else {
        (name, hint)
    };
    both((name, hint), other)
}

/// A name and the sentence about it, each `other`'s where it is missing.
pub(crate) fn both(
    (name, hint): (&'static str, &'static str),
    other: (&'static str, &'static str),
) -> (&'static str, &'static str) {
    (
        if name.is_empty() { other.0 } else { name },
        if hint.is_empty() { other.1 } else { hint },
    )
}

/// The English names, whole.
pub(crate) fn english() -> &'static str {
    NAMES[0].1
}

/// What the English ones have elsewhere, as the other languages have it with
/// their names: what the steps and layers are about, where codes are found.
pub(crate) fn english_told() -> Vec<(String, String)> {
    let about = checklist::english_about().map(|(key, what, when)| {
        let bar = if when.is_empty() { "" } else { "|" };
        (format!("a.{key}"), format!("{what}{bar}{when}"))
    });
    let codes = codes().values().filter(|c| !c.at[0].is_empty());
    let mut codes: Vec<(String, String)> = codes
        .map(|c| (format!("c.{}", c.place), format!("|{}", c.at[0])))
        .collect();
    codes.sort();
    about.chain(codes).collect()
}

pub(crate) fn layer_name(lang: Lang, layer: &Layer) -> &'static str {
    let own = checklist::word(lang, &format!("@l_{}", layer.key));
    if !own.is_empty() {
        return own;
    }
    match named(lang, &format!("l.{}", layer.key)).0 {
        "" => checklist::word(lang, layer.line),
        name => name,
    }
}

/// What is said of a place's kind ("": nothing).
pub(crate) fn sub_hint(lang: Lang, p: &Place) -> &'static str {
    if p.sub.is_empty() {
        return "";
    }
    named(lang, &format!("s.{}", p.sub)).1
}

/// A place that can be ticked which the game never reports: only a tick by
/// hand counts it. (A bottle counts once one has been there, a loot box, a
/// Scoop and a safe once emptied: `loot`; some more by what else the game
/// knows: `knows`.)
pub(crate) fn by_hand(place: usize) -> bool {
    let d = data();
    let p = &d.places[place];
    let layer = &d.layers[p.layer];
    let itself =
        layer.key == "bottles" || super::loot::watched(layer.key) || super::knows::itself(p);
    layer.ticks && p.step.is_empty() && p.game.is_empty() && !itself
}

/// A place only to go to (a shop, a bus stop): there is nothing to tick.
pub(crate) fn nothing_to_have(place: usize) -> bool {
    !data().layers[data().places[place].layer].ticks
}

/// What a place is of, when its layer has more than one kind.
pub(crate) fn sub_name(lang: Lang, p: &Place) -> &'static str {
    if p.sub.is_empty() {
        return "";
    }
    named(lang, &format!("s.{}", p.sub)).0
}

/// What the titles are made for: what is done (the checklist's changes),
/// the language, whether the names to come are kept back, and where what is
/// done is from.
type TitlesFor = (u64, Lang, bool, checklist::Source);

/// What the missions' places are called, as the checklist has it, and which
/// of the names are kept back, and what they were made for: made anew
/// whenever that is not as it is now. (Another save loaded with the page
/// closed, and the card nearby would name a mission not reached in it.)
static TITLES: Mutex<Option<(TitlesFor, HashMap<String, (String, bool)>)>> = Mutex::new(None);

fn titles_for() -> TitlesFor {
    let c = super::config();
    (checklist::changes(), c.lang, c.veil, c.checklist)
}

/// The titles as they are now, for `f`.
fn with_titles<T>(f: impl FnOnce(&HashMap<String, (String, bool)>) -> T) -> T {
    let now = titles_for();
    {
        let titles = TITLES.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some((made_for, titles)) = &*titles
            && *made_for == now
        {
            return f(titles);
        }
    }
    // (Not with them held: the checklist is asked. What changes meanwhile
    // has another number, and they are made again.)
    let made = checklist::titles();
    let mut titles = TITLES.lock().unwrap_or_else(PoisonError::into_inner);
    f(&titles.insert((now, made)).1)
}

fn title(p: &Place) -> Option<(String, bool)> {
    if p.step.is_empty() {
        return None;
    }
    with_titles(|titles| titles.get(p.step).cloned())
}

/// How high the lowest of what is known around there is, on land.
pub(crate) fn street_at(x: f32, y: f32) -> Option<f32> {
    const AROUND: f32 = 40.0;
    let d = data();
    (d.places.iter())
        .filter(|p| (p.x - x).hypot(p.y - y) < AROUND && !UP.contains(&d.layers[p.layer].key))
        .filter_map(|p| p.z.map(|z| z as f32))
        .filter(|z| *z > 0.0)
        .min_by(f32::total_cmp)
}

/// These kinds are up in the air.
const UP: [&str; 2] = ["knife", "base"];

/// How high the ground is under a place, for its sign on the game's tilted
/// map: one of what is high up (on a roof, a billboard) at its own height
/// stands beside where it is there, as if it floated. None: not known.
///
/// It is told by the places around it: one much higher than the lower of
/// them, and by more than a hill rises on the way to them, is over it.
pub(crate) fn ground_at(place: usize) -> Option<f32> {
    static ALL: OnceLock<Vec<Option<f32>>> = OnceLock::new();
    ALL.get_or_init(grounds).get(place).copied().flatten()
}

/// So near (metres), so many at the most and at the least tell of it; those
/// on the very spot are as high up as it.
const GROUND_BY: f32 = 150.0;
const GROUND_MOST: usize = 7;
const GROUND_LEAST: usize = 3;
const ON_THE_SPOT: f32 = 4.0;
/// It is over the ground from so high on, and so much more for each metre
/// the others are away.
const OVER_IT: f32 = 8.0;
const RISES: f32 = 0.15;

fn grounds() -> Vec<Option<f32>> {
    let d = data();
    let cell = |v: f32| (v / GROUND_BY).floor() as i32;
    let mut cells: HashMap<(i32, i32), Vec<(f32, f32, f32)>> = HashMap::new();
    for p in &d.places {
        if let Some(z) = p.z.filter(|_| !UP.contains(&d.layers[p.layer].key)) {
            let at = (cell(p.x), cell(p.y));
            cells.entry(at).or_default().push((p.x, p.y, z as f32));
        }
    }
    let of = |p: &Place| {
        let own = p.z.map(|z| z as f32);
        let mut near: Vec<(f32, f32)> = (-1..=1)
            .flat_map(|i| (-1..=1).map(move |j| (i, j)))
            .filter_map(|(i, j)| cells.get(&(cell(p.x) + i, cell(p.y) + j)))
            .flatten()
            .map(|&(x, y, z)| ((x - p.x).hypot(y - p.y), z))
            .filter(|n| (ON_THE_SPOT..GROUND_BY).contains(&n.0))
            .collect();
        near.sort_by(|a, b| a.0.total_cmp(&b.0));
        near.truncate(GROUND_MOST);
        if near.len() < GROUND_LEAST {
            // (Under water its sign is on the water.)
            return own.map(|z| z.max(0.0));
        }
        let away = near.iter().map(|n| n.0).sum::<f32>() / near.len() as f32;
        near.sort_by(|a, b| a.1.total_cmp(&b.1));
        let ground = near[near.len() / 3].1.max(0.0);
        match own {
            Some(z) if z - ground <= OVER_IT + RISES * away => Some(z.max(0.0)),
            _ => Some(ground),
        }
    };
    d.places.iter().map(of).collect()
}

/// Where the player is put for `place`, at once (`teleport`).
pub(crate) fn teleport_to(place: usize) -> super::Teleport {
    /// The kinds of things lying about: the player is put right beside one.
    /// (Not the cars and the containers: larger, and not there from afar.)
    const THINGS: [&str; 22] = [
        "cards",
        "flamingos",
        "waink",
        "underwater",
        "books",
        "styles",
        "watches",
        "kenton",
        "relics",
        "medals",
        "doubloons",
        "bottles",
        "weapons",
        "lootboxes",
        "stashes",
        "pickups",
        "diving",
        "outfits",
        "parachutes",
        "eggs",
        "meteorites",
        "safes",
    ];
    /// These are under water, where it is not known how deep too.
    const UNDER: [&str; 2] = ["underwater", "diving"];
    let p = &data().places[place];
    let key = data().layers[p.layer].key;
    super::Teleport {
        x: p.x,
        y: p.y,
        z: p.z.map(|z| z as f32),
        street: street_at(p.x, p.y),
        close: THINGS.contains(&key),
        under: p.z.is_some() || UNDER.contains(&key),
    }
}

/// Whether what a place is of is kept back, as a mission to come is.
pub(crate) fn secret(place: usize) -> bool {
    let p = &data().places[place];
    !p.step.is_empty() && title(p).is_some_and(|t| t.1)
}

/// The photos to be shown of a place: the player's own first (`photos`),
/// then the map's, if its pack is there; none of one that is only a circle.
pub(crate) fn photos_of(place: usize) -> Cow<'static, [usize]> {
    if secret(place) || circles::vague(place).is_some() {
        return Cow::Borrowed(&[]);
    }
    let maps: &[usize] = if super::pack::has_pack() {
        &data().places[place].photos
    } else {
        &[]
    };
    match photos::of(place) {
        Some(own) => std::iter::once(own).chain(maps.iter().copied()).collect(),
        None => Cow::Borrowed(maps),
    }
}

/// What a place is called: its own name (or its step's); else what it is,
/// one of them, and by what: a place one knows the town by near it, or
/// its district ("Pool · Tasty Temaki"); its number when neither is there.
/// One that is only a circle is called by what it is and its district: its
/// own name often tells where it is.
pub(crate) fn place_name(lang: Lang, i: usize) -> String {
    /// So near a known place a place is called by it.
    const BY: f32 = 400.0;
    let d = data();
    let p = &d.places[i];
    let vague = circles::vague(i).is_some();
    let (name, _) = named(lang, p.key);
    if !name.is_empty() && !vague {
        return name.to_owned();
    }
    if let Some((title, _)) = title(p) {
        return title;
    }
    let layer = &d.layers[p.layer];
    let one = checklist::word(lang, &format!("@one_{}", layer.key));
    let what = match (one, sub_name(lang, p)) {
        ("", "") => layer_name(lang, layer),
        ("", sub) => sub,
        (one, _) => one,
    };
    let by = match landmark(i).filter(|n| n.1 < BY && !vague) {
        Some((o, _)) => named(lang, d.places[o].key).0,
        None => district_of_place(i),
    };
    if by.is_empty() {
        format!("{what} #{}", p.n)
    } else {
        format!("{what} · {by}")
    }
}

/// The place one knows the town by nearest to place `i` (of a name, no
/// secret: shops, bars, banks), and how far it is.
fn landmark(i: usize) -> Option<(usize, f32)> {
    fn known() -> &'static [usize] {
        static KNOWN: OnceLock<Vec<usize>> = OnceLock::new();
        KNOWN.get_or_init(|| {
            let d = data();
            let of = |g: &&Group| matches!(g.key, "@m_services" | "@m_heists");
            d.groups
                .iter()
                .filter(of)
                .flat_map(|g| g.layers.clone())
                // (Nor a parked car, which may not be there.)
                .filter(|&l| {
                    let not = ["gangs", "atms", "contacts", "fishing", "vehicles"];
                    !not.contains(&d.layers[l].key)
                })
                .flat_map(|l| d.layers[l].places.clone())
                .filter(|&p| !named(Lang::En, d.places[p].key).0.is_empty())
                .collect()
        })
    }
    let d = data();
    let p = &d.places[i];
    known()
        .iter()
        .filter(|&&o| o != i)
        .map(|&o| (o, (d.places[o].x - p.x).hypot(d.places[o].y - p.y)))
        .min_by(|a, b| a.1.total_cmp(&b.1))
}

/// What there is to say about where a place is.
pub(crate) fn place_hint(lang: Lang, i: usize) -> &'static str {
    if circles::vague(i).is_some() {
        return checklist::word(lang, "@circle_in");
    }
    if data().places[i].about {
        return checklist::word(lang, "@about");
    }
    named(lang, data().places[i].key).1
}

/// What may be in a loot box, and what of a card from one. Of any other place nothing.
pub(crate) fn place_inside(lang: Lang, i: usize) -> (&'static str, &'static str) {
    let d = data();
    if circles::vague(i).is_some() || d.layers[d.places[i].layer].key != "lootboxes" {
        return ("", "");
    }
    checklist::text(lang, "@loot_inside")
}

/// What is near a place, and how far under water it is: "Near: Burger Shot,
/// 120 m".
pub(crate) fn place_near(lang: Lang, i: usize) -> String {
    if circles::vague(i).is_some() {
        return String::new();
    }
    let p = &data().places[i];
    let mut out = Vec::new();
    if let Some((o, far)) = landmark(i).filter(|n| n.1 < 1500.0) {
        let far = super::guide::far_text(lang, super::guide::shown_metres(far));
        let name = place_name(lang, o);
        out.push(format!("{}: {name}, {far}", checklist::word(lang, "@near")));
    }
    if let Some(z) = p.z.filter(|&z| z < -3) {
        out.push(format!("{}: {} m", checklist::word(lang, "@deep"), -z));
    }
    out.join("  ·  ")
}

/// Where a place is, as its words say it: on a roof, under water...
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Spot {
    Water,
    Cave,
    Underground,
    Basement,
    Garage,
    Roof,
    Balcony,
    Boat,
    Bridge,
    /// Somewhere in its circle (`circles`).
    Circle,
}

impl Spot {
    #[cfg(test)]
    pub(crate) const ALL: [Spot; 10] = [
        Spot::Water,
        Spot::Cave,
        Spot::Underground,
        Spot::Basement,
        Spot::Garage,
        Spot::Roof,
        Spot::Balcony,
        Spot::Boat,
        Spot::Bridge,
        Spot::Circle,
    ];

    /// It in words: "On a roof".
    pub(crate) fn word(self, lang: Lang) -> &'static str {
        checklist::word(
            lang,
            match self {
                Spot::Water => "@where_water",
                Spot::Cave => "@where_cave",
                Spot::Underground => "@where_under",
                Spot::Basement => "@where_basement",
                Spot::Garage => "@where_garage",
                Spot::Roof => "@where_roof",
                Spot::Balcony => "@where_balcony",
                Spot::Boat => "@where_boat",
                Spot::Bridge => "@where_bridge",
                Spot::Circle => "@where_circle",
            },
        )
    }
}

/// Where a place is, where its words say it plainly (and it is not only
/// somewhere about there): read once, for all places. Of one that is only a
/// circle, that.
pub(crate) fn spot(place: usize) -> Option<Spot> {
    if circles::vague(place).is_some() {
        return Some(Spot::Circle);
    }
    static READ: OnceLock<Vec<Option<Spot>>> = OnceLock::new();
    READ.get_or_init(|| {
        (data().places.iter())
            .map(|p| spot_in(named(Lang::En, p.key).1).filter(|_| !p.about))
            .collect()
    })
    .get(place)
    .copied()
    .flatten()
}

/// Where a place is in its words (English), from where it is said (up to
/// the first full stop or semicolon), the most telling where several are:
/// under water, in a cave, under ground, in a basement, in a garage, on a
/// roof, on a balcony, on a boat, under a bridge. Not where it is
/// only aimed at from afar, nor where a jump only lands.
fn spot_in(text: &str) -> Option<Spot> {
    const UNDER: [&str; 3] = ["under", "beneath", "below"];
    let first = text.split(['.', ';']).next().unwrap_or("");
    let said: Vec<&str> = first
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .collect();
    let lower: Vec<String> = said.iter().map(|w| w.to_lowercase()).collect();
    let w: Vec<&str> = lower.iter().map(String::as_str).collect();
    let has = |of: &[&str]| w.iter().any(|x| of.contains(x));
    // One of `a`, then one of `b` at most `gap` words on.
    let then = |a: &[&str], b: &[&str], gap: usize| {
        (0..w.len())
            .any(|i| a.contains(&w[i]) && w[i + 1..].iter().take(gap).any(|x| b.contains(x)))
    };
    match w.first().copied() {
        None | Some("aim" | "scan") => return None,
        // A jump: only where it starts.
        Some("launch" | "leap") => {
            let to = ["over", "onto", "across", "into", "to"];
            let end = w.iter().position(|x| to.contains(x)).unwrap_or(w.len());
            return on_roof(&w[..end]).then_some(Spot::Roof);
        }
        _ => {}
    }
    let deep = w
        .windows(3)
        .any(|t| t[0].parse::<u32>().is_ok() && t[1] == "m" && t[2] == "deep");
    if deep || has(&["underwater", "submerged", "seabed", "seafloor"]) {
        return Some(Spot::Water);
    }
    // ("Cougar's Cave" is a shop.)
    // One of `of`, not in a name ("Cougar's Cave", "Fuji Kitchen"): in
    // small letters, or the first word.
    let said_of = |of: &[&str]| {
        (said.iter().zip(&w).enumerate())
            .any(|(i, (s, low))| of.contains(low) && (i == 0 || low == s))
    };
    if said_of(&["cave", "caves", "cavern"]) && !has(&["mouth", "start"]) {
        return Some(Spot::Cave);
    }
    if (has(&["underground", "sewer", "sewers"]) && !has(&["grate", "hatch"]))
        || then(
            &["in", "inside", "through", "follow"],
            &["tunnel", "tunnels"],
            3,
        )
        || then(&["in", "inside"], &["bunker"], 4)
        || then(&["bunker"], &["in"], 1)
        || then(&["basement"], &["level"], 1)
    {
        return Some(Spot::Underground);
    }
    if has(&["basement", "cellar"]) && !has(&["climb"]) {
        return Some(Spot::Basement);
    }
    let garage = then(&["in", "inside", "within"], &["garage"], 5)
        || (w.first() == Some(&"garage") && w.get(1) == Some(&"of"));
    let not_in = [
        "roof", "rooftop", "level", "floor", "deck", "top", "above", "outside", "door", "doors",
    ];
    if garage && !has(&not_in) {
        return Some(Spot::Garage);
    }
    if on_roof(&w) {
        return Some(Spot::Roof);
    }
    let balcony = has(&["balcony", "balconies"]) && !then(&["by"], &["balcony"], 2);
    if balcony && !has(&["beyond"]) {
        return Some(Spot::Balcony);
    }
    if then(&["on", "aboard"], &["boat", "barge", "yacht", "ship"], 3) && !has(&["trailer"]) {
        return Some(Spot::Boat);
    }
    if then(&UNDER, &["bridge", "overpass", "flyover"], 4) {
        return Some(Spot::Bridge);
    }
    None
}

/// Whether the words (lower case) say a place is on a roof: a roof, or on
/// top of a building, and not under one, a vehicle's, one with something
/// else on it, one only gone through or its ladder.
fn on_roof(w: &[&str]) -> bool {
    const ROOF: [&str; 4] = ["roof", "rooftop", "roofs", "rooftops"];
    const NOT: [&str; 14] = [
        "room",
        "office",
        "enter",
        "not",
        "doghouse",
        "wagon",
        "camper",
        "van",
        "truck",
        "bus",
        "trailer",
        "caravan",
        "windowsill",
        "collapsed",
    ];
    let then = |a: &[&str], b: &[&str], gap: usize| {
        (0..w.len())
            .any(|i| a.contains(&w[i]) && w[i + 1..].iter().take(gap).any(|x| b.contains(x)))
    };
    let top = w.windows(3).any(|t| t == ["on", "top", "of"]);
    let roof = w.iter().any(|x| ROOF.contains(x));
    // A car's roof, but not a car park's.
    let car = (0..w.len()).any(|i| w[i] == "car" && w.get(i + 1) != Some(&"park"));
    (roof || top)
        && !car
        && !w.iter().any(|x| NOT.contains(x))
        && !then(&["under", "beneath", "below"], &ROOF, 3)
        && !then(&["with"], &ROOF, 8)
        && !then(&ROOF, &["ladder", "hatch"], 1)
        && !(top && !roof && then(&["top"], &["the", "a", "an"], 2))
}

/// How a vehicle or a weapon does, rated 0 to 10.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Perf {
    /// Speed, acceleration, handling, off-road, strength.
    Car([Option<f32>; 5]),
    /// Damage, accuracy, handling, range; the magazine and the price.
    Gun([Option<f32>; 4], Option<u32>, Option<u32>),
}

/// How `key` does: a step's (line/name), or an animal's, vehicle's or
/// weapon's.
pub(crate) fn perf(key: &str) -> Option<&'static Perf> {
    static READ: OnceLock<HashMap<&'static str, Perf>> = OnceLock::new();
    READ.get_or_init(|| {
        let read = |l: &'static str| {
            let mut f = l.split('|');
            let key = f.next()?;
            let kind = f.next()?;
            let v: Vec<&str> = f.collect();
            let n = |i: usize| v.get(i).and_then(|s| s.parse::<f32>().ok());
            let u = |i: usize| v.get(i).and_then(|s| s.parse::<u32>().ok());
            let perf = match kind {
                "v" => Perf::Car(std::array::from_fn(n)),
                "w" => Perf::Gun(std::array::from_fn(n), u(4), u(5)),
                _ => return None,
            };
            Some((key, perf))
        };
        (include_str!("map/stats.txt").lines())
            .filter(|l| !l.starts_with('#'))
            .filter_map(read)
            .collect()
    })
    .get(key)
}

/// The gun shops that sell the weapon `key`, as far as known (none: it is
/// not known to be sold).
pub(crate) fn sold_at(key: &str) -> Vec<usize> {
    static READ: OnceLock<HashMap<&'static str, Vec<&'static str>>> = OnceLock::new();
    let all = READ.get_or_init(|| {
        (include_str!("map/sold.txt").lines())
            .filter(|l| !l.starts_with('#'))
            .filter_map(|l| l.split_once('|'))
            .map(|(k, v)| (k, v.split(',').collect()))
            .collect()
    });
    (all.get(key).into_iter().flatten())
        .filter_map(|p| place_of(p))
        .collect()
}

/// What there is to say about a weapon: where it is got.
pub(crate) fn met_hint(lang: Lang, key: &str) -> &'static str {
    named(lang, key).1
}

pub(crate) fn heat_name(lang: Lang, key: &str) -> &'static str {
    named(lang, key).0
}

/// The district a place shows in: that of its circle's middle, while it is
/// only a circle.
pub(crate) fn district_of_place(place: usize) -> &'static str {
    let (x, y) = circles::shown_at(place);
    district(x, y)
}

/// The district `(x, y)` is in: of those near, the smallest one.
pub(crate) fn district(x: f32, y: f32) -> &'static str {
    district_of(&data().districts, x, y)
}

/// How far a point is from a district, a large one reaching further.
fn reach(d: &District, x: f32, y: f32) -> f32 {
    let far = (d.x - x).hypot(d.y - y);
    far * if d.z >= 4 {
        1.5
    } else {
        1.0 + f32::from(d.z) * 0.05
    }
}

fn district_of(districts: &[District], x: f32, y: f32) -> &'static str {
    districts
        .iter()
        .filter(|d| d.z > 0)
        .map(|d| (reach(d, x, y), d.title))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or("", |d| d.1)
}

/// Where a species is met most: the districts with the most of it.
pub(crate) fn haunts(species: usize) -> Vec<&'static str> {
    let mut n: HashMap<&str, u32> = HashMap::new();
    for (x, y, many) in cells(data().species[species].heat) {
        let at = district(f32::from(x) * 32.0 - EDGE, EDGE - f32::from(y) * 32.0);
        *n.entry(at).or_default() += u32::from(many);
    }
    let mut n: Vec<_> = n.into_iter().collect();
    n.sort_unstable_by_key(|&(name, n)| (std::cmp::Reverse(n), name));
    n.into_iter().map(|n| n.0).take(3).collect()
}

/// A heat map's cells: where (32 m each way), and how many are there.
fn cells(heat: usize) -> impl Iterator<Item = (u16, u16, u8)> {
    super::map_page::blob(super::map_page::Blob::Heat(heat))
        .as_chunks::<5>()
        .0
        .iter()
        .map(|c| {
            (
                u16::from_le_bytes([c[0], c[1]]),
                u16::from_le_bytes([c[2], c[3]]),
                c[4],
            )
        })
}

// ------------------------------------------------------------ what shows

/// Where the map looks: its middle, and metres a unit.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct View {
    pub(crate) x: f32,
    pub(crate) y: f32,
    pub(crate) m: f32,
}

impl View {
    /// All of Leonida.
    pub(crate) const ALL: View = View {
        x: -3600.0,
        y: 1100.0,
        m: 28.0,
    };

    fn kept(self) -> View {
        View {
            x: self.x.clamp(-13_000.0, 6_000.0),
            y: self.y.clamp(-11_000.0, 13_000.0),
            m: self.m.clamp(NEAR, FAR),
        }
    }
}

/// The map's two looks: beside the checklist, and the tab of its own.
const CHECKLIST: usize = 0;
const TAB: usize = 1;

/// What the map lists, made anew when a tick or a layer changes.
#[derive(Debug, Clone, Default)]
pub(crate) struct Lists {
    /// The places it shows, and whether each is done.
    pub(crate) pins: Vec<(usize, bool)>,
    /// Those of them robbed that the game does not have as done yet.
    pub(crate) robbed: HashSet<usize>,
    /// Those of them not there again yet (their timers run): grey.
    pub(crate) cooling: HashSet<usize>,
    /// Those of them with a note of the user's.
    pub(crate) noted: HashSet<usize>,
    /// Those the player was at (`shop_visits`).
    pub(crate) visited: HashSet<usize>,
    /// Where animals or vehicles are: x, y, how many, in cells of 32 m.
    pub(crate) heat: Vec<(u16, u16, u8)>,
    /// The animals' own points (`herds`).
    pub(crate) herds: Arc<Vec<herds::Spot>>,
}

/// What shows on the game's own map.
#[derive(Clone, Default)]
struct Choice {
    layers: BTreeSet<usize>,
    hide_done: bool,
    locked: bool,
    /// None of them shows on the open map, whatever is chosen.
    hidden: bool,
    /// Only what is in these regions shows (`region`); none: all of it.
    regions: BTreeSet<usize>,
}

struct State {
    /// The tab shows, not the one beside the checklist.
    at: usize,
    views: [View; 2],
    chosen: [Option<usize>; 2],
    /// Where it slides to.
    to: Option<View>,
    line: &'static str,
    /// The animal or vehicle chosen beside the checklist.
    species: Option<usize>,
    /// The set chosen there ("": none): only its places show.
    set: &'static str,
    /// The layers and species the tab shows; None until they are read. (An
    /// animal's points are a switch of their own beside its heat map: see
    /// [`points`].)
    on: Option<(BTreeSet<usize>, BTreeSet<usize>)>,
    hide_done: bool,
    /// What the tab shows is not changed by its list, until this is off.
    locked: bool,
    /// Only what is in these regions shows (`region`); none: all of it.
    regions: BTreeSet<usize>,
    /// The same three for the game's own map and its minimap, chosen in the
    /// filter there; None until they are read.
    game: Option<Choice>,
    /// The place a search found while it is locked: it shows by itself,
    /// its layer left as it was.
    visit: Option<usize>,
    /// The headings unfolded, by their keys.
    open: BTreeSet<&'static str>,
    /// The place of the user's own route that is unfolded, and whether the
    /// next press empties it.
    stop: Option<usize>,
    sure: bool,
    lists: Option<Arc<Lists>>,
    /// The photo shown large: which of the chosen place's.
    large: Option<usize>,
    /// The place the album showed on the tab's map: it stays chosen though
    /// its layer is off.
    sent: Option<usize>,
    /// The animal's point chosen on the tab's map.
    herd: Option<herds::Spot>,
    /// Its size on the page, in units.
    size: (f32, f32),
    moved_at: Option<Instant>,
}

/// Where the player was when last asked, when that was, and where the tab
/// was last brought to them.
#[derive(Default)]
struct Me {
    now: Option<Here>,
    asked: Option<Instant>,
    seen: Option<(f32, f32)>,
}

static ME: Mutex<Me> = Mutex::new(Me {
    now: None,
    asked: None,
    seen: None,
});

/// Asks where the player is; whether that is elsewhere than it was shown.
fn look_for_me() -> bool {
    #[cfg(test)]
    if TOLD_BY_TEST.load(Ordering::Relaxed) {
        return false;
    }
    let now = super::host().here();
    let mut me = ME.lock().unwrap_or_else(PoisonError::into_inner);
    me.asked = Some(Instant::now());
    let same = match (me.now, now) {
        (None, None) => true,
        (Some(a), Some(b)) => {
            let turn = a.ahead.0 * b.ahead.0 + a.ahead.1 * b.ahead.1;
            (a.x - b.x).hypot(a.y - b.y) < 1.0 && (a.z - b.z).abs() < 1.0 && turn > 0.998
        }
        _ => false,
    };
    if !same {
        me.now = now;
    }
    !same
}

/// Where the player is now, asked of the game first.
pub(crate) fn me_now() -> Option<Here> {
    look_for_me();
    me()
}

/// Where the player is, if that is known.
pub(crate) fn me() -> Option<Here> {
    ME.lock().unwrap_or_else(PoisonError::into_inner).now
}

/// Brings the map to the player; false when nobody knows where they are.
pub(crate) fn to_me(at_once: bool) -> bool {
    look_for_me();
    let Some(me) = me() else {
        return false;
    };
    let mut s = state();
    let at = s.at;
    s.large = None;
    s.chosen[at] = None;
    let to = View {
        x: me.x,
        y: me.y,
        m: s.views[at].m.min(3.0),
    };
    if at_once {
        s.views[at] = to.kept();
        s.to = None;
    } else {
        slide(&mut s, to);
    }
    true
}

/// When a hand last moved the map, or was at it.
static TOUCHED: Mutex<Option<Instant>> = Mutex::new(None);
/// So long after that it follows the player again.
const FOLLOWS_AFTER: Duration = Duration::from_secs(8);

/// The mouse is at the map (or the player just was).
pub(crate) fn touched() {
    *TOUCHED.lock().unwrap_or_else(PoisonError::into_inner) = Some(Instant::now());
}

/// The map's tab on another screen goes along with the player.
fn follow_me() {
    let left = (TOUCHED.lock().unwrap_or_else(PoisonError::into_inner))
        .is_none_or(|at| at.elapsed() >= FOLLOWS_AFTER);
    let Some(me) = me().filter(|_| left && super::only_shows()) else {
        return;
    };
    let mut s = state();
    if s.at == TAB && s.large.is_none() {
        let m = s.views[TAB].m;
        s.views[TAB] = View {
            x: me.x,
            y: me.y,
            m,
        }
        .kept();
        s.to = None;
    }
}

/// The map's tab shows: at the player, unless they are about where they were
/// when it last did.
pub(crate) fn arrive() {
    look_for_me();
    let near = {
        let mut me = ME.lock().unwrap_or_else(PoisonError::into_inner);
        let Some(now) = me.now else {
            return;
        };
        let near = |(x, y): (f32, f32)| (now.x - x).hypot(now.y - y) < 150.0;
        let was = me.seen.is_some_and(near);
        me.seen = Some((now.x, now.y));
        was
    };
    if !near {
        to_me(true);
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    at: CHECKLIST,
    views: [View::ALL; 2],
    chosen: [None; 2],
    to: None,
    line: "",
    species: None,
    set: "",
    on: None,
    hide_done: false,
    locked: false,
    regions: BTreeSet::new(),
    game: None,
    visit: None,
    open: BTreeSet::new(),
    stop: None,
    sure: false,
    lists: None,
    large: None,
    sent: None,
    herd: None,
    size: (732.0, 400.0),
    moved_at: None,
});

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The layers the map's tab shows (as the user switched them on there); the
/// ones of the game's map where only that has the places (`on_games`).
pub(crate) fn layers_on(on_games: bool) -> Vec<usize> {
    let mut s = state();
    let layers = if on_games {
        &s.game().layers
    } else {
        &s.on().0
    };
    layers.iter().copied().collect()
}

/// The map takes the sticks, the d-pad and the keys.
static FOCUS: AtomicBool = AtomicBool::new(false);
/// It slides to somewhere.
static SLIDES: AtomicBool = AtomicBool::new(false);
/// A hand moved it since the last tick (a mouse moves far more often).
static DRAGGED: AtomicBool = AtomicBool::new(false);
/// The left stick, which may have led into the map, was let go since.
static STICK_FREE: AtomicBool = AtomicBool::new(true);

/// Whether the sticks and the triggers move the map now.
pub fn map_focused() -> bool {
    FOCUS.load(Ordering::Relaxed)
}

/// The layers of a line, and the one kind of them it is about.
fn layers_of(line: &str) -> impl Iterator<Item = (usize, &'static str)> {
    // (The vaults are the large banks'.)
    let (line, sub) = match line {
        "vaults" => ("banks", "big_banks"),
        line => (line, ""),
    };
    data()
        .layers
        .iter()
        .enumerate()
        // (Beside the weapons are the shops that sell them.)
        .filter(|(_, l)| l.line == line && !line.is_empty() || line == WEAPONS && l.key == "guns")
        .map(|(i, _)| i)
        .collect::<Vec<_>>()
        .into_iter()
        .map(move |i| (i, sub))
}

/// The places a trip through `of` can go to: things to be had, and not the
/// story and its people (where they are is not told ahead).
pub(crate) fn to_go(of: trip::Of) -> Vec<usize> {
    let d = data();
    if of == trip::Of::Route {
        return own::route().into_iter().map(|s| s.0).collect();
    }
    let whole = |layers: Vec<usize>| layers.into_iter().map(|l| (l, "")).collect();
    let regions = match of {
        trip::Of::Page => regions_on(false),
        trip::Of::Game => regions_on(true),
        _ => BTreeSet::new(),
    };
    let layers: Vec<(usize, &str)> = match of {
        trip::Of::Line(WEAPONS) | trip::Of::Route => Vec::new(),
        trip::Of::Line(line) => layers_of(line).collect(),
        trip::Of::Page => whole(state().on().0.iter().copied().collect()),
        trip::Of::Game => whole(over_for().0),
    };
    (layers.into_iter())
        .filter(|&(l, _)| {
            let l = &d.layers[l];
            (l.ticks || !l.line.is_empty()) && !matches!(l.line, "story" | "tasks" | "strangers")
        })
        .flat_map(|(l, sub)| d.layers[l].places.clone().map(move |p| (p, sub)))
        .filter(|&(p, sub)| sub.is_empty() || d.places[p].sub == sub)
        .map(|(p, _)| p)
        .filter(|&p| region::shows(&regions, p))
        .collect()
}

/// The line of the checklist with the weapons: beside it is the map of the
/// gun shops, and the weapon chosen.
pub(crate) const WEAPONS: &str = "weapons";

/// Whether `line` is about animals, vehicles or weapons, and not places.
fn met(line: &str) -> bool {
    matches!(line, "animals" | "vehicles" | WEAPONS)
}

/// Whether there is a map (or a picture) beside `line` of the checklist.
pub(crate) fn has(line: &str) -> bool {
    met(line) || layers_of(line).next().is_some()
}

/// The layers shown in the tab until the user chooses.
const AT_FIRST: [&str; 8] = [
    "flamingos",
    "waink",
    "underwater",
    "meditation",
    "kenton",
    "ahol",
    "murals",
    "eggs",
];

/// The user's choice of layers, as kept with the ticks.
const CHOSEN_KEY: &str = "@map/chosen";
const HIDE_KEY: &str = "@map/hide-done";
const LOCK_KEY: &str = "@map/locked";
/// The same for the game's own map.
const GAME_CHOSEN_KEY: &str = "@game/chosen";
const GAME_HIDE_KEY: &str = "@game/hide-done";
const GAME_LOCK_KEY: &str = "@game/locked";
const GAME_HIDDEN_KEY: &str = "@game/hidden";
/// Kept with any choice made since what lies about has layers of its own.
const GEAR_KEY: &str = "@map/gear";
/// Those layers: up to 6.0 all of it was among the stashes.
const GEAR: [&str; 4] = ["pickups", "diving", "outfits", "parachutes"];

/// Whether the layer `key` was kept as chosen (`begin`: for which map). A
/// choice from before the gear had its own layers shows it with the stashes.
fn kept_on(kept: &BTreeSet<String>, begin: &str, key: &str) -> bool {
    let of = |key: &str| kept.contains(&format!("{begin}{key}"));
    of(key) || (GEAR.contains(&key) && !kept.contains(GEAR_KEY) && of("stashes"))
}

/// The regions kept as chosen, by what their keys begin with.
fn regions_kept(kept: &BTreeSet<String>, begin: &str) -> BTreeSet<usize> {
    (kept.iter())
        .filter_map(|k| region::of_name(k.strip_prefix(begin)?))
        .collect()
}
/// The switch of a species' points, in the same set as those of the heat maps:
/// after all of them.
fn points(species: usize) -> usize {
    data().species.len() + species
}

/// The species whose points `switch` shows (None: it is a heat map's).
fn points_of(switch: usize) -> Option<usize> {
    switch.checked_sub(data().species.len())
}

/// The name of a species' switch, in the user's own sets.
fn met_key(switch: usize) -> String {
    let d = data();
    match points_of(switch) {
        Some(i) => format!("{POINTS_KEY}{}", d.species[i].key),
        None => d.species[switch].key.to_owned(),
    }
}
const POINTS_KEY: &str = "points/";

/// The same as it is kept with the ticks.
fn met_flag(switch: usize) -> String {
    match points_of(switch) {
        Some(i) => format!("@points/{}", data().species[i].key),
        None => format!("@heat/{}", data().species[switch].key),
    }
}

const REGION_KEY: &str = "@map/region/";
const GAME_REGION_KEY: &str = "@game/region/";

impl State {
    fn on(&mut self) -> &mut (BTreeSet<usize>, BTreeSet<usize>) {
        if self.on.is_none() {
            let kept = checklist::flags();
            let chosen = kept.contains(CHOSEN_KEY);
            self.hide_done = kept.contains(HIDE_KEY);
            self.locked = kept.contains(LOCK_KEY);
            self.regions = regions_kept(&kept, REGION_KEY);
            let d = data();
            let layers = (0..d.layers.len())
                .filter(|&i| {
                    if chosen {
                        kept_on(&kept, "@layer/", d.layers[i].key)
                    } else {
                        AT_FIRST.contains(&d.layers[i].key)
                    }
                })
                .collect();
            let species = (0..d.species.len() * 2)
                .filter(|&i| kept.contains(&met_flag(i)))
                .collect();
            self.on = Some((layers, species));
            // (The game's map begins with this, before anything here changes.)
            self.game();
            if crate::config().same_filter {
                self.as_one();
            }
        }
        self.on.get_or_insert_default()
    }

    /// One choice for both maps, of two: what either shows shows on both
    /// (nothing goes from a map by this), so what is done is hidden, and all
    /// of it locked, only if it was on both.
    fn as_one(&mut self) {
        let mut one = self.game().clone();
        let tab = self.on().0.iter().copied();
        one.layers.extend(tab.filter(|&l| !games_own(l)));
        one.hide_done &= self.hide_done;
        one.locked &= self.locked;
        if one.regions.is_empty() || self.regions.is_empty() {
            one.regions.clear();
        } else {
            one.regions.extend(&self.regions);
        }
        self.game = Some(one);
        self.tab_as_game();
    }

    /// The tab shows what the game's map does; what the game marks itself is
    /// the tab's alone.
    fn tab_as_game(&mut self) {
        let of = self.game().clone();
        let tab = &mut self.on().0;
        tab.retain(|&l| games_own(l));
        tab.extend(of.layers);
        (self.hide_done, self.locked) = (of.hide_done, of.locked);
        self.regions = of.regions;
    }

    /// The same the other way.
    fn game_as_tab(&mut self) {
        let layers = self.on().0.iter().copied();
        let layers = layers.filter(|&l| !games_own(l)).collect();
        let (hide_done, locked) = (self.hide_done, self.locked);
        let regions = self.regions.clone();
        let game = self.game();
        (game.layers, game.hide_done, game.locked) = (layers, hide_done, locked);
        game.regions = regions;
    }

    /// What shows on the game's own map: till it is chosen there, what the
    /// tab shows (both maps had one choice up to 5.0.0).
    fn game(&mut self) -> &mut Choice {
        if self.on.is_none() {
            // (Both are read at once: they may be one.)
            self.on();
        }
        if self.game.is_none() {
            let kept = checklist::flags();
            let d = data();
            self.game = Some(if kept.contains(GAME_CHOSEN_KEY) {
                Choice {
                    layers: (0..d.layers.len())
                        .filter(|&i| !games_own(i))
                        .filter(|&i| kept_on(&kept, "@game/", d.layers[i].key))
                        .collect(),
                    hide_done: kept.contains(GAME_HIDE_KEY),
                    locked: kept.contains(GAME_LOCK_KEY),
                    hidden: kept.contains(GAME_HIDDEN_KEY),
                    regions: regions_kept(&kept, GAME_REGION_KEY),
                }
            } else {
                let layers = self.on().0.clone();
                Choice {
                    layers: layers.into_iter().filter(|&l| !games_own(l)).collect(),
                    hide_done: self.hide_done,
                    locked: self.locked,
                    hidden: false,
                    regions: self.regions.clone(),
                }
            });
        }
        self.game.get_or_insert_default()
    }

    /// Keeps which layers are on, as they were changed over the game's map.
    fn keep_games(&mut self) {
        if crate::config().same_filter {
            self.tab_as_game();
        }
        self.keep();
    }

    /// Keeps which layers are on, as they were changed in the tab.
    fn keep(&mut self) {
        if crate::config().same_filter {
            self.game_as_tab();
        }
        let d = data();
        let game = self.game().clone();
        let (layers, species) = self.on().clone();
        let mut flags: Vec<String> = vec![CHOSEN_KEY.to_owned(), GEAR_KEY.to_owned()];
        flags.extend(self.hide_done.then(|| HIDE_KEY.to_owned()));
        flags.extend(self.locked.then(|| LOCK_KEY.to_owned()));
        flags.extend(
            layers
                .iter()
                .map(|&i| format!("@layer/{}", d.layers[i].key)),
        );
        flags.extend(species.iter().map(|&i| met_flag(i)));
        let of = |begin: &str, on: &BTreeSet<usize>| -> Vec<String> {
            on.iter()
                .map(|&r| format!("{begin}{}", region::name(r)))
                .collect()
        };
        flags.extend(of(REGION_KEY, &self.regions));
        flags.extend(of(GAME_REGION_KEY, &game.regions));
        flags.push(GAME_CHOSEN_KEY.to_owned());
        flags.extend(game.hide_done.then(|| GAME_HIDE_KEY.to_owned()));
        flags.extend(game.locked.then(|| GAME_LOCK_KEY.to_owned()));
        flags.extend(game.hidden.then(|| GAME_HIDDEN_KEY.to_owned()));
        let on_games = game.layers.iter();
        flags.extend(on_games.map(|&i| format!("@game/{}", d.layers[i].key)));
        checklist::set_flags(&flags);
    }
}

/// Makes the map's lists for what the page shows: the tab of its own, or
/// `line` of the checklist.
pub(crate) fn relist(filter: Filter, line: &'static str) {
    if !matches!(filter, Filter::Map | Filter::Checklist) {
        return;
    }
    let had = checklist::places_had();
    // (The titles for what is done now, before the map's own state is held.)
    with_titles(|_| ());
    let d = data();
    let mut s = state();
    s.at = if filter == Filter::Map {
        TAB
    } else {
        CHECKLIST
    };
    s.line = line;
    let mut lists = Lists::default();
    let mut heat: BTreeMap<(u16, u16), u32> = BTreeMap::new();
    let regions = if s.at == TAB {
        s.on();
        s.regions.clone()
    } else {
        BTreeSet::new()
    };
    let mut add = |i: usize| {
        if d.species[i].what == WEAPONS {
            return;
        }
        let at = |v: u16| f32::from(v) * 32.0 - EDGE;
        for (x, y, n) in cells(d.species[i].heat) {
            if !region::shows_at(&regions, at(x), -at(y)) {
                continue;
            }
            *heat.entry((y, x)).or_default() += u32::from(n);
        }
    };
    if s.at == TAB {
        let (layers, species) = s.on().clone();
        let hide = s.hide_done;
        for i in layers {
            lists.pins.extend(
                d.layers[i]
                    .places
                    .clone()
                    .filter(|&p| region::shows(&regions, p))
                    .map(|p| (p, had[p].done()))
                    .filter(|&(_, done)| !(hide && done)),
            );
        }
        if let Some(p) = s.visit
            && !lists.pins.iter().any(|pin| pin.0 == p)
        {
            lists.pins.push((p, had[p].done()));
        }
        let points: Vec<usize> = species.iter().filter_map(|&i| points_of(i)).collect();
        lists.herds = herds::shown(points, &regions);
        (species.into_iter().filter(|&i| points_of(i).is_none())).for_each(&mut add);
    } else {
        // A weapon chosen: the shops that sell it.
        let sold = (line == WEAPONS)
            .then(|| s.species.map(|w| sold_at(d.species[w].key)))
            .flatten();
        for (layer, sub) in layers_of(line) {
            lists.pins.extend(
                d.layers[layer]
                    .places
                    .clone()
                    .filter(|p| sold.as_ref().is_none_or(|sold| sold.contains(p)))
                    .filter(|&p| sub.is_empty() || d.places[p].sub == sub)
                    .filter(|&p| s.set.is_empty() || d.places[p].sub == s.set)
                    .map(|p| (p, had[p].done())),
            );
        }
        s.species.into_iter().for_each(&mut add);
    }
    lists.robbed = (lists.pins.iter())
        .filter(|p| had[p.0] == Had::Tried)
        .map(|p| p.0)
        .collect();
    let grey = cooldown::grey();
    lists.cooling = (lists.pins.iter())
        .map(|p| p.0)
        .filter(|p| grey.contains(p))
        .collect();
    lists.noted = own::noted();
    lists.visited = went::visited();
    lists.heat = heat
        .into_iter()
        .map(|((y, x), n)| (x, y, n.min(255) as u8))
        .collect();
    let at = s.at;
    let gone = |c| !lists.pins.iter().any(|p| p.0 == c) && s.sent != Some(c);
    if s.chosen[at].is_some_and(gone) {
        s.chosen[at] = None;
        s.large = None;
    }
    let herd = s.herd.map(|h| h.species);
    if herd.is_some_and(|i| !lists.herds.iter().any(|h| h.species == i)) {
        s.herd = None;
    }
    s.lists = Some(Arc::new(lists));
}

/// Which map the places are on.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum MapOn {
    /// The page's own.
    Page,
    /// The game's own, as the player has it open.
    Game,
    Both,
}

impl MapOn {
    pub(crate) const ALL: [MapOn; 3] = [MapOn::Both, MapOn::Page, MapOn::Game];

    pub(crate) fn name(self) -> &'static str {
        match self {
            MapOn::Page => "mod",
            MapOn::Game => "game",
            MapOn::Both => "both",
        }
    }

    pub(crate) fn parse(value: &str) -> Option<MapOn> {
        let value = value.to_ascii_lowercase();
        MapOn::ALL.into_iter().find(|m| m.name() == value)
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        checklist::word(
            lang,
            match self {
                MapOn::Page => "@maps_mod",
                MapOn::Game => "@maps_game",
                MapOn::Both => "@maps_both",
            },
        )
    }

    /// The next one, or the one before.
    pub(crate) fn step(self, forward: bool) -> MapOn {
        let all = MapOn::ALL;
        let at = all.iter().position(|&m| m == self).unwrap_or(0);
        all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
    }
}

/// The kinds of places the game marks on its own map by itself: none of
/// ours is put over its signs there.
const THE_GAMES: [&str; 28] = [
    "story",
    "tasks",
    "strangers",
    "contacts",
    "guns",
    "clothes",
    "hair",
    "tattoos",
    "mods",
    "spray",
    "garages",
    "smash",
    "banks",
    "payday",
    "stickups",
    "food",
    "bars",
    "gyms",
    "safehouses",
    "golfing",
    "golf",
    "range",
    "races",
    "medals",
    "fuel",
    "transit",
    "emergency",
    "helipads",
];

/// The kinds it marks itself once they are done: until then ours show.
const THE_GAMES_ONCE_DONE: [&str; 2] = ["gangs", "meditation"];

/// Whether the game's own map has the places of this layer.
pub(crate) fn games_own(layer: usize) -> bool {
    THE_GAMES.contains(&data().layers[layer].key)
}

/// How many kinds the game marks itself.
#[cfg(test)]
pub(crate) fn games_kinds() -> usize {
    let known = |k: &str| data().layers.iter().any(|l| l.key == k);
    assert!(THE_GAMES_ONCE_DONE.iter().all(|k| known(k)));
    THE_GAMES.len()
}

/// The places the game marks itself.
pub(crate) fn games_places() -> &'static [usize] {
    static ALL: OnceLock<Vec<usize>> = OnceLock::new();
    ALL.get_or_init(|| {
        let own = (0..data().layers.len()).filter(|&l| games_own(l));
        own.flat_map(|l| data().layers[l].places.clone()).collect()
    })
}

/// What the places over the game's map are found for: the layers, whether
/// those done are hidden, the checklist's changes, and the regions chosen
/// (none is all of them).
pub(crate) type Over = (Vec<usize>, bool, u64, BTreeSet<usize>);

pub(crate) fn over_for() -> Over {
    let (layers, hide, regions) = {
        let mut s = state();
        let on = s.game();
        let layers = on.layers.iter().copied().collect();
        (layers, on.hide_done, on.regions.clone())
    };
    (layers, hide, checklist::changes(), regions)
}

/// The regions a map shows: the page's own, or the game's.
pub(crate) fn regions_on(on_games: bool) -> BTreeSet<usize> {
    let mut s = state();
    if on_games {
        s.game().regions.clone()
    } else {
        s.on();
        s.regions.clone()
    }
}

/// The filter over the game's map: one region more, or less; None: all of
/// Leonida.
pub(crate) fn over_region(region: Option<usize>) {
    over_change(|on| turned_region(&mut on.regions, region));
}

fn turned_region(on: &mut BTreeSet<usize>, region: Option<usize>) {
    match region {
        None => on.clear(),
        Some(r) => {
            if !on.remove(&r) {
                on.insert(r);
            }
        }
    }
}

/// Whether what shows there is locked.
pub(crate) fn over_locked() -> bool {
    state().game().locked
}

/// The filter over the game's map: it is locked there, or let go.
pub(crate) fn over_lock() {
    let mut s = state();
    let on = s.game();
    on.locked = !on.locked;
    if crate::config().same_filter {
        s.visit = None;
    }
    s.keep_games();
}

/// Whether none of ours is to show on the game's open map now.
pub(crate) fn over_hidden() -> bool {
    state().game().hidden
}

/// All of ours go from the game's open map, or are there again just as they
/// were: what is chosen stays, and the lock does not stop this.
pub(crate) fn over_hidden_switch() {
    let mut s = state();
    let on = s.game();
    on.hidden = !on.hidden;
    s.keep_games();
}

/// The filter over the game's map: `change`, unless it is locked.
fn over_change(change: impl FnOnce(&mut Choice)) {
    let mut s = state();
    let on = s.game();
    if !on.locked {
        change(on);
        s.keep_games();
    }
}

/// The filter over the game's map: the ones done are hidden, or shown again.
pub(crate) fn over_hide() {
    over_change(|on| on.hide_done = !on.hide_done);
}

/// A layer there is switched on, or off.
pub(crate) fn over_layer(layer: usize) {
    over_change(|on| {
        if !on.layers.remove(&layer) {
            on.layers.insert(layer);
        }
    });
}

/// The layers of `group` (None: all of them) that the game's map has not
/// itself are switched on, or off.
pub(crate) fn over_whole(group: Option<usize>, on: bool) {
    let d = data();
    let of = group.map_or(0..d.layers.len(), |g| d.groups[g].layers.clone());
    over_change(|c| {
        for layer in of.filter(|&l| !games_own(l)) {
            if on {
                c.layers.insert(layer);
            } else {
                c.layers.remove(&layer);
            }
        }
    });
}

/// Only those there that count for the checklist are switched on.
pub(crate) fn over_counted() {
    let layers = (0..data().layers.len()).filter(|&l| counts(l) && !games_own(l));
    let layers = layers.collect();
    over_change(|on| on.layers = layers);
}

/// Whether a layer counts for the checklist.
fn counts(layer: usize) -> bool {
    let l = &data().layers[layer];
    l.ticks && !l.line.is_empty()
}

/// The places of these layers in these regions, for the game's own map.
pub(crate) fn over(layers: &[usize], hide_done: bool, regions: &BTreeSet<usize>) -> Lists {
    let had = checklist::places_had();
    let d = data();
    let mut lists = Lists::default();
    let of = layers.iter().flat_map(|&l| d.layers[l].places.clone());
    lists.pins = of
        .filter(|&p| region::shows(regions, p))
        .map(|p| (p, had[p].done()))
        .filter(|&(p, done)| {
            let its = THE_GAMES_ONCE_DONE.contains(&d.layers[d.places[p].layer].key);
            !(done && (hide_done || its))
        })
        .collect();
    let mut told = |p: usize| {
        if had[p] == Had::Tried {
            lists.robbed.insert(p);
        }
    };
    lists.pins.iter().for_each(|p| told(p.0));
    let grey = cooldown::grey();
    lists.cooling = (lists.pins.iter())
        .map(|p| p.0)
        .filter(|p| grey.contains(p))
        .collect();
    lists.noted = own::noted();
    lists.visited = went::visited();
    lists
}

/// Forgets what it was doing, as the page closes or goes elsewhere.
pub(crate) fn leave() {
    FOCUS.store(false, Ordering::Relaxed);
    state().large = None;
}

/// What the map shows, for painting.
#[derive(Clone)]
pub(crate) struct Scene {
    pub(crate) view: View,
    pub(crate) lists: Arc<Lists>,
    pub(crate) chosen: Option<usize>,
    /// How far the chosen place is, and whether it can be ticked (or its
    /// tick taken back).
    pub(crate) had: Had,
    pub(crate) tick: Option<bool>,
    /// What pressing on it does to its timer: starts it, or takes it back
    /// (it is pressed for that instead of a tick); and what its timer says.
    pub(crate) timer: Option<bool>,
    pub(crate) cooling: Option<cooldown::Status>,
    pub(crate) focus: bool,
    pub(crate) large: Option<usize>,
    /// The animal or vehicle chosen beside the checklist.
    pub(crate) met: Option<usize>,
    /// The animal's point chosen on the tab's map, while no place is.
    pub(crate) herd: Option<herds::Spot>,
    pub(crate) me: Option<Here>,
}

/// The place chosen there, and the middle of what shows.
pub(crate) fn looked_at() -> (Option<usize>, (f32, f32)) {
    let s = state();
    let view = s.views[s.at];
    (s.chosen[s.at], (view.x, view.y))
}

pub(crate) fn scene() -> Scene {
    let (view, lists, chosen, large, met, herd) = {
        let s = state();
        let list = s.at == CHECKLIST;
        (
            s.views[s.at],
            s.lists.clone().unwrap_or_default(),
            s.chosen[s.at],
            s.large,
            s.species.filter(|_| list),
            s.herd.filter(|_| !list && s.chosen[TAB].is_none()),
        )
    };
    let had = chosen.map_or(Had::No, checklist::place_had);
    Scene {
        view,
        chosen,
        had,
        tick: chosen.and_then(|c| can_tick(c, had)),
        timer: chosen.and_then(timer_of),
        cooling: chosen.and_then(cooldown::status),
        focus: map_focused(),
        large: large.filter(|_| chosen.is_some() || met.is_some()),
        met,
        herd,
        me: me(),
        lists,
    }
}

/// The same, as it stands.
pub(crate) fn can_tick_now(place: usize) -> Option<bool> {
    can_tick(place, checklist::place_had(place))
}

/// What [`tick`] would do now, as a word of the languages' files; None: not
/// a thing (no place is chosen, or it is a shop or had by the game).
pub(crate) fn tick_word() -> Option<&'static str> {
    let chosen = {
        let s = state();
        s.chosen[s.at]
    };
    let place = chosen?;
    match timer_of(place) {
        Some(on) => Some(timer_word(on)),
        None => press_word(place),
    }
}

/// What pressing on a place without a timer does, as such a word.
pub(crate) fn press_word(place: usize) -> Option<&'static str> {
    match checklist::place_had(place) {
        Had::No if encounter(place) => Some("@enc_start"),
        Had::Tried if encounter(place) => Some("@enc_end"),
        had => word_of(can_tick(place, had)),
    }
}

/// What pressing does to a place's timer, as a word of the languages' files.
pub(crate) fn timer_word(on: bool) -> &'static str {
    if on { "@cd_mark" } else { "@cd_clear" }
}

/// Whether pressing on `place` starts its timer (true) or takes it back,
/// instead of ticking it: None where it ticks (or does nothing). A place
/// there again after a while is pressed for its timer, its tick being the
/// game's; where the checklist is ticked by hand only, it is ticked as
/// ever, and its timer goes with the tick (`press`).
pub(crate) fn timer_of(place: usize) -> Option<bool> {
    let can = cooldown::can(place)?;
    let by_hand = checklist::numbers_by_hand() && can_tick_now(place).is_some();
    (!by_hand).then_some(can)
}

/// Presses on `place`: its timer, or its tick (and with that its timer
/// where it has one); false when nothing is done.
pub(crate) fn press(place: usize) -> bool {
    if let Some(on) = timer_of(place) {
        cooldown::set(place, on);
        return true;
    }
    let Some(on) = can_tick_now(place) else {
        return false;
    };
    if begins(place) {
        checklist::place_begun(place);
        return true;
    }
    checklist::place_ticked(place, on);
    if cooldown::repeats(place) {
        cooldown::set(place, on);
    }
    true
}

fn word_of(ticks: Option<bool>) -> Option<&'static str> {
    ticks.map(|on| if on { "@tick" } else { "@untick" })
}

/// The same of an animal, a vehicle or a weapon.
pub(crate) fn can_tick_met(species: usize) -> Option<bool> {
    ticks_to(checklist::mets_had()[species])
}

/// Whether a place can be ticked (true) or its tick taken back (false).
fn can_tick(place: usize, had: Had) -> Option<bool> {
    let p = &data().places[place];
    if !data().layers[p.layer].ticks && p.step.is_empty() {
        return None;
    }
    ticks_to(had)
}

fn ticks_to(had: Had) -> Option<bool> {
    match had {
        Had::No | Had::Tried => Some(true),
        Had::Own => Some(false),
        Had::Game => None,
    }
}

// ------------------------------------------------------------ the moves

/// The page has room for a map of `size` units.
pub(crate) fn sized(size: (f32, f32)) {
    state().size = size;
}

fn slide(s: &mut State, to: View) {
    s.to = Some(to.kept());
    SLIDES.store(true, Ordering::Relaxed);
}

/// What shows all of `spots` on a map `size` large.
fn seen_all(spots: impl Iterator<Item = (f32, f32)>, size: (f32, f32)) -> Option<View> {
    let mut b: Option<(f32, f32, f32, f32)> = None;
    for (x, y) in spots {
        let (x0, y0, x1, y1) = b.unwrap_or((x, y, x, y));
        b = Some((x0.min(x), y0.min(y), x1.max(x), y1.max(y)));
    }
    b.map(|(x0, y0, x1, y1)| View {
        x: (x0 + x1) / 2.0,
        y: (y0 + y1) / 2.0,
        m: ((x1 - x0) / (size.0 - 70.0))
            .max((y1 - y0) / (size.1 - 70.0))
            .max(1.6),
    })
}

/// Looks at all of what it shows.
fn fit(s: &mut State, on: &circles::Circles, at_once: bool) {
    let Some(lists) = s.lists.clone() else {
        return;
    };
    let spots = lists.pins.iter().map(|&(p, _)| on.at(p)).chain(
        lists
            .heat
            .iter()
            .map(|&(x, y, _)| (f32::from(x) * 32.0 - EDGE, EDGE - f32::from(y) * 32.0)),
    );
    let to = seen_all(spots, s.size).unwrap_or(View::ALL);
    if at_once {
        s.views[s.at] = to.kept();
        s.to = None;
    } else {
        slide(s, to);
    }
}

/// The checklist's line changed: all of it shows, at once or sliding there.
pub(crate) fn show_line(at_once: bool) {
    let on = circles::circles();
    let mut s = state();
    if s.at != CHECKLIST {
        return;
    }
    s.chosen[CHECKLIST] = None;
    s.large = None;
    fit(&mut s, &on, at_once);
}

/// Chooses a place, and goes there.
pub(crate) fn go_to(place: usize, at_once: bool) {
    let (x, y) = circles::shown_at(place);
    let mut s = state();
    let at = s.at;
    if s.chosen[at] == Some(place) && s.to.is_none() && !at_once {
        let v = s.views[at];
        if (v.x - x).hypot(v.y - y) < 2.0 {
            return;
        }
    }
    s.chosen[at] = Some(place);
    s.large = None;
    let to = View {
        x,
        y,
        m: s.views[at].m.min(2.6),
    };
    if at_once {
        s.views[at] = to.kept();
        s.to = None;
    } else {
        slide(&mut s, to);
    }
}

/// The tab's map is at `place`, chosen, whatever its filter shows.
pub(crate) fn show(place: usize) {
    state().sent = Some(place);
    go_to(place, true);
    focus(true, false);
}

/// What is chosen in the checklist's right column shows on the map: a step
/// by its place, an animal or a vehicle by where it is met. True when the
/// lists are to be made anew.
pub(crate) fn follow(item: Option<&Item>, at_once: bool) -> bool {
    let (step, species) = match item {
        Some(Item::Step(step)) => (Some(step.place_key()), None),
        Some(Item::Map(Row::Species { species, .. })) => (None, Some(*species)),
        _ => (None, None),
    };
    let place = match item {
        Some(Item::Map(Row::Place { place, .. })) => Some(*place),
        _ => step.and_then(|k| data().by_step.get(k.as_str()).copied()),
    };
    let set = match item {
        Some(Item::Map(Row::Set { sub, .. })) => sub,
        Some(Item::Map(Row::Place { place, .. })) => {
            let p = &data().places[*place];
            if in_sets(p.layer) { p.sub } else { "" }
        }
        _ => "",
    };
    let changed = {
        let mut s = state();
        if s.at != CHECKLIST {
            return false;
        }
        let changed = std::mem::replace(&mut s.species, species) != species;
        let set = std::mem::replace(&mut s.set, set) != set;
        if changed || set {
            s.large = None;
        }
        if set {
            s.chosen[CHECKLIST] = None;
        }
        changed || set
    };
    if changed {
        if let Some(place) = place {
            go_to(place, at_once);
        }
        return true;
    }
    if let Some(place) = place {
        go_to(place, at_once);
    } else if item.is_some() {
        let mut s = state();
        s.chosen[CHECKLIST] = None;
        s.large = None;
    }
    false
}

/// After [`follow`] changed what is met, or which set: all of it shows.
pub(crate) fn show_met() {
    let on = circles::circles();
    let mut s = state();
    if s.species.is_some() || s.chosen[CHECKLIST].is_none() && !met(s.line) {
        fit(&mut s, &on, false);
    }
}

/// The kind `species` is of is unfolded beside its line.
pub(crate) fn unfold_kind(species: usize) {
    let kind = data().kinds.iter().find(|k| k.species.contains(&species));
    if let Some(kind) = kind {
        state().open.insert(kind.key);
    }
}

/// Into the map, or out of it; with `start` a place is chosen if none is.
pub(crate) fn focus(on: bool, start: bool) {
    let was = FOCUS.swap(on, Ordering::Relaxed);
    if on && !was {
        STICK_FREE.store(false, Ordering::Relaxed);
    }
    let shown = circles::circles();
    let mut s = state();
    if on != was {
        s.large = None;
    }
    if on && !was && start && s.chosen[s.at].is_none() {
        // Somewhere to start: the nearest one not done.
        let v = s.views[s.at];
        let far = |p: usize| {
            let (x, y) = shown.at(p);
            (x - v.x).hypot(y - v.y)
        };
        let near = |todo: bool| {
            s.lists.as_ref().and_then(|l| {
                l.pins
                    .iter()
                    .filter(|p| !(todo && p.1))
                    .map(|&(p, _)| (p, far(p)))
                    .min_by(|a, b| a.1.total_cmp(&b.1))
                    .map(|p| p.0)
            })
        };
        let start = near(true).or_else(|| near(false));
        drop(s);
        if let Some(p) = start {
            go_to(p, false);
        }
    }
}

/// To the next place that way (`dx`, `dy`: right and up); without one, the
/// map moves.
pub(crate) fn jump(dx: f32, dy: f32) {
    let on = circles::circles();
    let (from, next) = {
        let s = state();
        let v = s.to.unwrap_or(s.views[s.at]);
        let from = s.chosen[s.at].map_or((v.x, v.y), |c| on.at(c));
        let next = s.lists.as_ref().and_then(|l| {
            l.pins
                .iter()
                .filter(|p| Some(p.0) != s.chosen[s.at])
                .filter_map(|&(p, _)| {
                    let at = on.at(p);
                    let (x, y) = (at.0 - from.0, at.1 - from.1);
                    let along = x * dx + y * dy;
                    let off = (x * dy - y * dx).abs();
                    (along > 0.5 && off <= along * 1.3).then_some((p, along + off * 2.0))
                })
                .min_by(|a, b| a.1.total_cmp(&b.1))
                .map(|p| p.0)
        });
        (v, next)
    };
    if let Some(p) = next {
        go_to(p, false);
    } else {
        let mut s = state();
        let to = View {
            x: from.x + dx * 120.0 * from.m,
            y: from.y + dy * 120.0 * from.m,
            m: from.m,
        };
        slide(&mut s, to);
    }
}

/// Nearer (below 1) or further, `by` as much, what is `(x, y)` units from
/// the map's middle staying where it is.
pub(crate) fn zoom(by: f32, (x, y): (f32, f32), at_once: bool) {
    let mut s = state();
    let at = s.at;
    let v = if at_once {
        s.views[at]
    } else {
        s.to.unwrap_or(s.views[at])
    };
    let m = (v.m * by).clamp(NEAR, FAR);
    let to = View {
        x: v.x + x * (v.m - m),
        y: v.y - y * (v.m - m),
        m,
    };
    if at_once {
        s.views[at] = to.kept();
        s.to = None;
    } else {
        slide(&mut s, to);
    }
}

/// Moves the map by so many units, as a hand drags it.
pub(crate) fn drag(dx: f32, dy: f32) {
    DRAGGED.store(true, Ordering::Relaxed);
    let mut s = state();
    let at = s.at;
    let v = s.views[at];
    s.views[at] = View {
        x: v.x - dx * v.m,
        y: v.y + dy * v.m,
        m: v.m,
    }
    .kept();
    s.to = None;
}

/// The pins' size, in units: smaller the further the map is, but always
/// enough for the sign in them.
pub(crate) fn pin_radius(m: f32) -> f32 {
    (18.5 * (3.0 / m).powf(0.12)).clamp(14.5, 19.5) * super::config().icons()
}

/// Pins as they show: one, or as many as would cover one another.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Bunch {
    /// The place whose pin shows.
    pub(crate) place: usize,
    pub(crate) done: bool,
    pub(crate) count: u32,
}

/// The pins at `m` metres a unit. Which ones are together does not depend on
/// where the map is, so that moving it changes nothing.
pub(crate) fn bunches(lists: &Lists, m: f32) -> Vec<Bunch> {
    bunches_on(&circles::circles(), lists, m)
}

/// The same with the places where `on` has them.
fn bunches_on(on: &circles::Circles, lists: &Lists, m: f32) -> Vec<Bunch> {
    const NONE: u32 = u32::MAX;
    let d = data();
    // Closer than this one would cover most of the other: of one layer they
    // are together sooner, so that each layer's are seen.
    let near = pin_radius(m) * 1.45 * m;
    let other = near * 0.72;
    let cell = near.max(128.0);
    let across = (EDGE * 2.0 / cell) as usize + 1;
    // The last bunch of each cell, and the one before it in its cell.
    let mut last = vec![NONE; across * across];
    let mut before: Vec<u32> = Vec::new();
    let mut made: Vec<Bunch> = Vec::new();
    let mut stands: Vec<(f32, f32)> = Vec::new();
    let of = |v: f32| (((v + EDGE) / cell).max(0.0) as usize).min(across - 1);
    for &(place, done) in &lists.pins {
        let p = &d.places[place];
        let (px, py) = on.at(place);
        let (cx, cy) = (of(px), of(py));
        let mut best: Option<(bool, f32, usize)> = None;
        for y in cy.saturating_sub(1)..=(cy + 1).min(across - 1) {
            for x in cx.saturating_sub(1)..=(cx + 1).min(across - 1) {
                let mut i = last[y * across + x];
                while i != NONE {
                    let g = &made[i as usize];
                    let q = &d.places[g.place];
                    let (qx, qy) = stands[i as usize];
                    let far = (qx - px).hypot(qy - py);
                    let another = q.layer != p.layer;
                    let robbed = |p| lists.robbed.contains(p);
                    let cooling = |p| lists.cooling.contains(p);
                    if g.done == done
                        && robbed(&g.place) == robbed(&place)
                        && cooling(&g.place) == cooling(&place)
                        && far < if another { other } else { near }
                        && best.is_none_or(|b| (another, far) < (b.0, b.1))
                    {
                        best = Some((another, far, i as usize));
                    }
                    i = before[i as usize];
                }
            }
        }
        if let Some((.., i)) = best {
            made[i].count += 1;
        } else {
            let here = &mut last[cy * across + cx];
            before.push(*here);
            *here = made.len() as u32;
            stands.push((px, py));
            made.push(Bunch {
                place,
                done,
                count: 1,
            });
        }
    }
    made
}

/// The nearest of `places` to `(x, y)` units from the map's middle, no more
/// than `reach` from it.
fn nearest(
    on: &circles::Circles,
    places: impl Iterator<Item = usize>,
    v: View,
    (x, y): (f32, f32),
    reach: f32,
) -> Option<usize> {
    places
        .map(|p| {
            let at = on.at(p);
            let (px, py) = ((at.0 - v.x) / v.m, (v.y - at.1) / v.m);
            (p, (px - x).hypot(py - y))
        })
        .filter(|p| p.1 <= reach)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|p| p.0)
}

/// A click `(x, y)` units from the middle: the pin there is chosen, or none.
/// Where it stands for more than one the map comes nearer.
pub(crate) fn click(at: (f32, f32)) {
    let on = circles::circles();
    let mut s = state();
    let look = s.at;
    let v = s.views[look];
    let bunches = s
        .lists
        .as_ref()
        .map_or(Vec::new(), |l| bunches_on(&on, l, v.m));
    let pin = nearest(
        &on,
        bunches.iter().map(|g| g.place),
        v,
        at,
        pin_radius(v.m) + 4.0,
    );
    if s.chosen[look] != pin {
        s.large = None;
    }
    s.chosen[look] = pin;
    s.herd = None;
    if pin.is_none() && look == TAB {
        // (No place there: an animal's point may be.)
        let (size, reach) = (s.size, pin_radius(v.m) + 4.0);
        let herd = (s.lists.as_ref()).and_then(|l| herds::nearest(&l.herds, v, size, at, reach));
        s.herd = herd.map(|h| h.spot);
        if let Some(h) = herd.filter(|h| h.count > 1 && v.m > NEAR) {
            let to = View {
                x: h.spot.x,
                y: h.spot.y,
                m: (v.m / 2.5).max(NEAR),
            };
            slide(&mut s, to);
        }
    }
    let many = bunches.iter().any(|g| Some(g.place) == pin && g.count > 1);
    if let Some(p) = pin.filter(|_| many && v.m > NEAR) {
        let (x, y) = on.at(p);
        let to = View {
            x,
            y,
            m: (v.m / 2.5).max(NEAR),
        };
        slide(&mut s, to);
    }
}

/// The chosen place is ticked, or its tick taken back; false when it cannot
/// be.
pub(crate) fn tick() -> bool {
    let chosen = {
        let s = state();
        s.chosen[s.at]
    };
    chosen.is_some_and(press)
}

/// The chosen place's photo is shown large, then the next one, then small
/// again.
pub(crate) fn enlarge() -> bool {
    let n = photos_now();
    if n == 0 {
        return false;
    }
    let mut s = state();
    s.large = match s.large {
        None => Some(0),
        Some(i) if i + 1 < n => Some(i + 1),
        Some(_) => None,
    };
    true
}

/// Whether a photo is shown large.
pub(crate) fn large_open() -> bool {
    state().large.is_some()
}

/// Whether the large photo can be turned: it is one of several.
pub(crate) fn turns() -> bool {
    large_open() && chosen_now().1.is_some_and(|p| photos_of(p).len() > 1)
}

/// The large photo, of several, one on or back, round the ends.
pub(crate) fn turn(on: bool) -> bool {
    let n = chosen_now().1.map_or(0, |p| photos_of(p).len());
    let mut s = state();
    let Some(i) = s.large.filter(|_| n > 1) else {
        return false;
    };
    s.large = Some(turned(i, n, on));
    true
}

/// The one after the `i`th of `n`, or before it.
pub(crate) fn turned(i: usize, n: usize, on: bool) -> usize {
    (i + if on { 1 } else { n - 1 }) % n
}

/// Which map shows, and the place chosen on it. (Its photos are asked for
/// without the map's own state held: whether it is only a circle is asked of
/// the checklist.)
fn chosen_now() -> (usize, Option<usize>) {
    let s = state();
    (s.at, s.chosen[s.at])
}

/// How many photos what is chosen has.
fn photos_now() -> usize {
    match chosen_now().1 {
        Some(p) => photos_of(p).len(),
        None => usize::from(photo_met(&state()).is_some()),
    }
}

/// The photo of the animal or vehicle chosen beside the checklist.
fn photo_met(s: &State) -> Option<usize> {
    let of = &data().species[s.species.filter(|_| s.at == CHECKLIST)?];
    of.photo.filter(|_| super::pack::has_pack())
}

/// Whether what is chosen beside the checklist has a photo, to be looked at
/// from the list as well.
pub(crate) fn has_photo() -> bool {
    chosen_now().0 == CHECKLIST && photos_now() > 0
}

/// Whether the place chosen on the map's own tab has a photo (while the map
/// has the pad, its button looks at it large: [`enlarge`]).
pub(crate) fn tab_has_photo() -> bool {
    let (at, chosen) = chosen_now();
    at == TAB && chosen.is_some_and(|p| !photos_of(p).is_empty())
}

/// Puts the large photo away; false when there was none.
pub(crate) fn shrink() -> bool {
    state().large.take().is_some()
}

/// A tick (some 16 ms) of the sticks and triggers, -1 to 1 and 0 to 1, as
/// they are while the map has them; and of what slides.
pub fn map_moves(left: (f32, f32), right: (f32, f32), triggers: (f32, f32)) {
    let focused = map_focused();
    if DRAGGED.swap(false, Ordering::Relaxed) {
        super::show_map();
    }
    // (They may walk on while the page shows.)
    let due = {
        let me = ME.lock().unwrap_or_else(PoisonError::into_inner);
        me.asked
            .is_none_or(|t| t.elapsed() > Duration::from_millis(250))
    };
    if due && super::on_a_map() && look_for_me() {
        follow_me();
        super::show_map();
        super::near_moved();
    }
    if !focused && !SLIDES.load(Ordering::Relaxed) {
        return;
    }
    let eased = |v: f32| {
        let over = ((v.abs() - 0.18) / 0.82).clamp(0.0, 1.0);
        over * over * v.signum()
    };
    if left.0.hypot(left.1) < 0.3 {
        STICK_FREE.store(true, Ordering::Relaxed);
    }
    let left = if STICK_FREE.load(Ordering::Relaxed) {
        left
    } else {
        (0.0, 0.0)
    };
    let (x, y) = (
        (eased(left.0) + eased(right.0)).clamp(-1.0, 1.0),
        (eased(left.1) + eased(right.1)).clamp(-1.0, 1.0),
    );
    let pull = eased(triggers.1) - eased(triggers.0);
    let on = circles::circles();
    {
        let mut s = state();
        let now = Instant::now();
        let dt = s
            .moved_at
            .replace(now)
            .map_or(0.016, |t| (now - t).as_secs_f32())
            .min(0.05);
        let at = s.at;
        let v = s.views[at];
        if focused && s.large.is_none() && (x != 0.0 || y != 0.0 || pull != 0.0) {
            let speed = 950.0 * dt * v.m;
            s.views[at] = View {
                x: v.x + x * speed,
                y: v.y + y * speed,
                m: v.m * (-1.9 * dt * pull).exp(),
            }
            .kept();
            s.to = None;
            SLIDES.store(false, Ordering::Relaxed);
            if x != 0.0 || y != 0.0 {
                // What comes under the middle is chosen, as on the game's.
                let v = s.views[at];
                s.chosen[at] = s.lists.as_ref().and_then(|l| {
                    let all = l.pins.iter().map(|p| p.0);
                    nearest(&on, all, v, (0.0, 0.0), pin_radius(v.m) + 14.0)
                });
                s.herd = None;
                if at == TAB && s.chosen[at].is_none() {
                    let (size, reach) = (s.size, pin_radius(v.m) + 14.0);
                    let herd = (s.lists.as_ref())
                        .and_then(|l| herds::nearest(&l.herds, v, size, (0.0, 0.0), reach));
                    s.herd = herd.map(|h| h.spot);
                }
            }
        } else if let Some(to) = s.to {
            let part = 1.0 - (-13.0 * dt).exp();
            let mut next = View {
                x: v.x + (to.x - v.x) * part,
                y: v.y + (to.y - v.y) * part,
                m: v.m * (to.m / v.m).powf(part),
            };
            let close = (to.x - next.x).hypot(to.y - next.y) < next.m * 0.6
                && (to.m / next.m - 1.0).abs() < 0.004;
            if close {
                next = to;
                s.to = None;
                SLIDES.store(false, Ordering::Relaxed);
            }
            s.views[at] = next;
        } else {
            SLIDES.store(false, Ordering::Relaxed);
            let chosen = s.chosen[at];
            drop(s);
            if focused {
                hints_follow(chosen);
            }
            return;
        }
    }
    super::show_map();
}

/// The place the page's hints were last looked at for, and what they said.
type Hints = (Option<&'static str>, bool);
static HINTED: Mutex<Option<(Option<usize>, Hints)>> = Mutex::new(None);

/// The stick chose another place, or let it go: the hints under the map say
/// what can be done with it. (Once the map rests: the page is painted whole.)
fn hints_follow(chosen: Option<usize>) {
    let mut last = HINTED.lock().unwrap_or_else(PoisonError::into_inner);
    if last.is_some_and(|l| l.0 == chosen) {
        return;
    }
    let now = (tick_word(), chosen.is_some_and(super::guide::can));
    let same = last.is_some_and(|l| l.1 == now);
    *last = Some((chosen, now));
    drop(last);
    if !same {
        super::show_board();
    }
}

// ------------------------------------------------------------ the rows

/// A row of the map's list.
#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Row {
    /// What shows is locked: the rows that change it do nothing.
    Lock(bool),
    /// What is done is left out.
    HideDone(bool),
    /// All layers on or off at once: of the tab, or of a group.
    Whole {
        group: Option<usize>,
        on: bool,
    },
    /// Only what counts for the 100%.
    Counted,
    /// The heading over the filter's sets: which one shows now.
    Sets {
        now: Option<String>,
        open: bool,
    },
    /// One of them; whether it is what shows.
    OfSet {
        which: sets::Which,
        name: String,
        on: bool,
    },
    /// What shows is kept as another, to be named.
    KeepSet,
    /// The heading over the regions: what is chosen of them.
    Regions {
        now: String,
        open: bool,
    },
    /// All of Leonida shows.
    Everywhere(bool),
    /// One of them; how many of its things are had, of how many.
    Region {
        region: usize,
        on: bool,
        found: (usize, usize),
    },
    /// The user's own that shows is one no more.
    DropSet(String),
    /// The heading over the user's own route: how many places it has, and at
    /// how many the player was.
    Plan {
        been: usize,
        n: usize,
        open: bool,
    },
    /// There are none: how to put one in.
    PlanHint,
    /// The `n`-th of them; `now`: it is guided to.
    Stop {
        place: usize,
        n: usize,
        been: bool,
        now: bool,
        open: bool,
    },
    StopDo {
        place: usize,
        what: plan::Do,
    },
    /// All of them go; `sure`: at the next press.
    PlanClear {
        sure: bool,
    },
    /// A heading over layers: how many of them are on.
    Group {
        group: usize,
        on: usize,
        open: bool,
    },
    Layer {
        layer: usize,
        on: bool,
        /// How many are had, of how many (in the regions chosen).
        done: usize,
        n: usize,
    },
    /// The heading over all the heat maps, and the one over the animals'
    /// points: how many of them show.
    Heatmaps {
        on: usize,
        open: bool,
    },
    Herds {
        on: usize,
        open: bool,
    },
    /// All the points of a kind (None: of every animal), or its heat maps, on
    /// or off at once.
    WholeKind {
        kind: Option<usize>,
        points: bool,
        on: bool,
    },
    /// The heading over the animals' or the vehicles' kinds.
    Heats {
        animals: bool,
        on: usize,
        open: bool,
    },
    /// Beside the checklist none can be shown along with another.
    Kind {
        kind: usize,
        /// It is about the points, not the heat maps.
        points: bool,
        on: usize,
        open: bool,
    },
    Species {
        species: usize,
        /// Its switch is that of its points.
        points: bool,
        on: bool,
        /// It is a switch (in the tab), not one to be ticked.
        switch: bool,
        done: bool,
    },
    /// A place that a search found.
    Spot(usize),
    /// One of the places of the checklist's line.
    /// With how far it is, in metres, while the nearest come first.
    Place {
        place: usize,
        done: bool,
        far: Option<u32>,
    },
    /// The heading over a layer's, where the line has more than one.
    Under {
        layer: usize,
        done: usize,
        open: bool,
    },
    /// The heading over one set of a layer, or one kind of its places: how
    /// many are done of how many, and one of them.
    Set {
        sub: &'static str,
        place: usize,
        done: usize,
        n: usize,
        open: bool,
    },
}

const ANIMALS: &str = "@heat_animals";
const VEHICLES: &str = "@heat_vehicles";
const HEATMAPS: &str = "@heatmaps";
const HERDS: &str = "@animal_points";
const SETS: &str = "@sets";
const PLAN: &str = "@trip_own";
const REGION: &str = "@regions";

impl Row {
    /// Which one it is, whatever it says now.
    pub(crate) fn ident(&self) -> String {
        match self {
            Row::Lock(_) => "lock".into(),
            Row::HideDone(_) => "hide done".into(),
            Row::Whole { group, on } => format!("whole {group:?} {on}"),
            Row::Counted => "counted".into(),
            Row::Sets { .. } => "sets".into(),
            Row::OfSet { which, .. } => format!("of set {which:?}"),
            Row::KeepSet => "keep set".into(),
            Row::Regions { .. } => "regions".into(),
            Row::Everywhere(_) => "everywhere".into(),
            Row::Region { region, .. } => format!("region {region}"),
            Row::DropSet(_) => "drop set".into(),
            Row::Plan { .. } => "plan".into(),
            Row::PlanHint => "plan hint".into(),
            Row::Stop { place, .. } => format!("stop {}", data().places[*place].key),
            Row::StopDo { place, what } => {
                format!("stop {} {what:?}", data().places[*place].key)
            }
            Row::PlanClear { .. } => "plan clear".into(),
            Row::Group { group, .. } => format!("group {group}"),
            Row::Layer { layer, .. } => format!("layer {layer}"),
            Row::Heats { animals, .. } => format!("heats {animals}"),
            Row::Heatmaps { .. } => "heatmaps".into(),
            Row::Herds { .. } => "herds".into(),
            Row::WholeKind { kind, points, on } => format!("whole kind {kind:?} {points} {on}"),
            Row::Kind { kind, points, .. } => format!("kind {kind} {points}"),
            Row::Species {
                species, points, ..
            } => format!("species {species} {points}"),
            Row::Spot(place) => format!("spot {}", data().places[*place].key),
            Row::Place { place, .. } => format!("place {}", data().places[*place].key),
            Row::Under { layer, .. } => format!("under {layer}"),
            Row::Set { sub, place, .. } => format!("set {sub} {}", data().places[*place].layer),
        }
    }

    pub(crate) fn height(&self) -> f32 {
        match self {
            Row::Lock(_) | Row::HideDone(_) | Row::Whole { .. } | Row::Counted => 38.0,
            Row::OfSet { .. } | Row::KeepSet | Row::DropSet(_) | Row::Everywhere(_) => 38.0,
            Row::StopDo { .. } | Row::PlanClear { .. } => 38.0,
            Row::PlanHint | Row::Stop { .. } => 46.0,
            Row::Place { .. } => 50.0,
            Row::Under { .. } | Row::Set { .. } => 50.0,
            Row::Group { .. } | Row::Sets { .. } => 56.0,
            Row::Heatmaps { .. } | Row::Herds { .. } => 56.0,
            Row::Heats { .. } => 50.0,
            Row::WholeKind { .. } => 38.0,
            Row::Plan { .. } | Row::Regions { .. } => 56.0,
            Row::Region { .. } => 50.0,
            Row::Layer { .. } | Row::Spot(_) => 48.0,
            Row::Kind { .. } => 46.0,
            Row::Species { .. } => 40.0,
        }
    }

    /// The key it folds by.
    fn fold(&self) -> Option<&'static str> {
        match self {
            Row::Group { group, .. } => Some(data().groups[*group].key),
            Row::Heats { animals: true, .. } => Some(ANIMALS),
            Row::Heats { .. } => Some(VEHICLES),
            Row::Sets { .. } => Some(SETS),
            Row::Plan { .. } => Some(PLAN),
            Row::Regions { .. } => Some(REGION),
            Row::Heatmaps { .. } => Some(HEATMAPS),
            Row::Herds { .. } => Some(HERDS),
            Row::Kind {
                kind, points: true, ..
            } => Some(points_fold(*kind)),
            Row::Kind { kind, .. } => Some(data().kinds[*kind].key),
            Row::Under { layer, .. } => Some(data().layers[*layer].key),
            Row::Set { sub, .. } => Some(sub),
            _ => None,
        }
    }

    /// Whether choosing it changes what the map shows: what the lock stops.
    fn sets(&self) -> bool {
        matches!(
            self,
            Row::HideDone(_)
                | Row::Whole { .. }
                | Row::WholeKind { .. }
                | Row::Counted
                | Row::OfSet { .. }
                | Row::Everywhere(_)
                | Row::Region { .. }
                | Row::Layer { .. }
                | Row::Species { switch: true, .. }
        )
    }

    /// Whether it does nothing now, as what shows is locked.
    pub(crate) fn locked(&self) -> bool {
        self.sets() && {
            let mut s = state();
            s.on();
            s.locked
        }
    }

    /// There is something left to find at it, or under it.
    pub(crate) fn to_do(&self) -> bool {
        match self {
            Row::Place { done, .. } => !done,
            Row::Set { done, n, .. } => done < n,
            Row::Under { layer, done, .. } => *done < things(*layer),
            _ => false,
        }
    }

    /// Whether what is under it shows; None when it has nothing under it.
    pub(crate) fn unfolded(&self) -> Option<bool> {
        match self {
            Row::Group { open, .. }
            | Row::Heats { open, .. }
            | Row::Heatmaps { open, .. }
            | Row::Herds { open, .. }
            | Row::Sets { open, .. }
            | Row::Plan { open, .. }
            | Row::Regions { open, .. }
            | Row::Stop { open, .. }
            | Row::Kind { open, .. }
            | Row::Under { open, .. }
            | Row::Set { open, .. } => Some(*open),
            _ => None,
        }
    }
}

/// What the heading of a kind's points folds by: not what that of its heat
/// maps does.
fn points_fold(kind: usize) -> &'static str {
    static KEYS: OnceLock<Vec<&'static str>> = OnceLock::new();
    let kinds = data().kinds.iter();
    let keys = KEYS.get_or_init(|| {
        kinds
            .map(|k| &*Box::leak(format!("{POINTS_KEY}{}", k.key).into_boxed_str()))
            .collect()
    });
    keys[kind]
}

/// What a species' row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Does {
    /// It is ticked, beside the checklist.
    Tick,
    /// It shows the heat map.
    Heat,
    /// It shows the points.
    Points,
}

/// The switches of `species` that `does` is about.
fn switches(species: Range<usize>, does: Does) -> impl Iterator<Item = usize> {
    species
        .filter(move |&i| does != Does::Points || herds::many(i) > 0)
        .map(move |i| if does == Does::Points { points(i) } else { i })
}

/// The heat maps' rows: the kinds, and the species of those unfolded.
fn heat_rows(
    what: &str,
    does: Does,
    (on, open): (&BTreeSet<usize>, &BTreeSet<&'static str>),
    query: &str,
    lang: Lang,
    out: &mut Vec<Item>,
) {
    let d = data();
    let had = checklist::mets_had();
    let switch = does != Does::Tick;
    let points = does == Does::Points;
    for (at, k) in d.kinds.iter().enumerate() {
        if k.what != what {
            continue;
        }
        let found: Vec<usize> = k
            .species
            .clone()
            .filter(|&i| !points || herds::many(i) > 0)
            .filter(|&i| {
                query.is_empty()
                    || folded(heat_name(lang, d.species[i].key)).contains(query)
                    || folded(heat_name(lang, k.key)).contains(query)
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        let fold = if points { points_fold(at) } else { k.key };
        let open = open.contains(fold) || !query.is_empty();
        out.push(Item::Map(Row::Kind {
            kind: at,
            points,
            on: switches(k.species.clone(), does)
                .filter(|i| {
                    if switch {
                        on.contains(i)
                    } else {
                        had[*i].done()
                    }
                })
                .count(),
            open,
        }));
        if open {
            if switch && query.is_empty() {
                let all = switches(k.species.clone(), does).all(|i| on.contains(&i));
                out.push(Item::Map(Row::WholeKind {
                    kind: Some(at),
                    points,
                    on: !all,
                }));
            }
            out.extend(found.into_iter().map(|species| {
                Item::Map(Row::Species {
                    species,
                    points,
                    on: on.contains(&if points {
                        self::points(species)
                    } else {
                        species
                    }),
                    switch,
                    done: had[species].done(),
                })
            }));
        }
    }
}

/// The species beside a line of the checklist, if it is of those.
pub(crate) fn met_rows(line: &str, query: &str, lang: Lang) -> Vec<Item> {
    let mut out = Vec::new();
    if met(line) {
        let (on, open) = {
            let s = state();
            (s.species.into_iter().collect(), s.open.clone())
        };
        heat_rows(line, Does::Tick, (&on, &open), query, lang, &mut out);
    }
    out
}

/// How a line's places stand by how far they are: from where the player was
/// when they were put so, those done by then last. They keep their places
/// until the player is somewhere else, so one ticked does not jump away.
#[derive(Clone)]
struct Order {
    line: String,
    from: (f32, f32),
    done: Vec<bool>,
}

static ORDER: Mutex<Option<Order>> = Mutex::new(None);

/// So far the player goes, in metres, before the places are put anew.
const ANEW: f32 = 30.0;

/// The order of `line`'s places by how far they are: put anew when it is
/// another line's or the player is somewhere else. None by name, and where
/// nobody knows where the player is.
fn order_of(line: &str, config: &Config) -> Option<Order> {
    let me = me_now().filter(|_| config.near_first)?;
    let had = checklist::places_had();
    let mut order = ORDER.lock().unwrap_or_else(PoisonError::into_inner);
    let same = |o: &&Order| o.line == line && (me.x - o.from.0).hypot(me.y - o.from.1) <= ANEW;
    if order.as_ref().filter(same).is_none() {
        *order = Some(Order {
            line: line.to_owned(),
            from: (me.x, me.y),
            done: had.iter().map(|h| h.done()).collect(),
        });
    }
    order.clone()
}

impl Order {
    /// What a place is put by: those done last, then how far it is (in
    /// tenths of a metre).
    fn by(&self, place: usize) -> (bool, u32) {
        let (x, y) = circles::shown_at(place);
        let far = (x - self.from.0).hypot(y - self.from.1);
        (self.done[place], (far * 10.0) as u32)
    }
}

/// The lines whose steps are put by how far their places are: not those of
/// the story and its people, which go one after the other (and where they are
/// is not told ahead).
pub(crate) fn steps_by_far(line: &str) -> bool {
    !matches!(line, "story" | "tasks" | "strangers")
        && (data().by_step.keys())
            .filter(|k| k.split_once('/').is_some_and(|(l, _)| l == line))
            .nth(1)
            .is_some()
}

/// The steps `keys` of `line` with the nearest first, and how far each is
/// now; those with no place of their own last, as they were.
pub(crate) fn steps_near(
    line: &str,
    config: &Config,
    keys: Vec<(usize, String)>,
) -> Option<Vec<(usize, Option<u32>)>> {
    let order = order_of(line, config)?;
    let me = me_now()?;
    let mut out: Vec<_> = (keys.into_iter())
        .map(|(step, key)| {
            let place = place_of_step(&key);
            let far = place.map(|p| {
                let (x, y) = circles::shown_at(p);
                guide::shown_metres((x - me.x).hypot(y - me.y))
            });
            (place.map_or((true, u32::MAX), |p| order.by(p)), step, far)
        })
        .collect();
    out.sort_by_key(|&(by, step, _)| (by, step));
    Some(out.into_iter().map(|(_, step, far)| (step, far)).collect())
}

/// The next list of places is put in order anew.
pub(crate) fn order_anew() {
    *ORDER.lock().unwrap_or_else(PoisonError::into_inner) = None;
}

/// Whether the player is no longer about where the places were put in order.
pub(crate) fn order_old(me: &Here) -> bool {
    (ORDER
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .as_ref())
    .is_some_and(|o| (me.x - o.from.0).hypot(me.y - o.from.1) > ANEW)
}

/// The places of a line of the checklist, one by one; those of more than one
/// layer under headings. By name, or the nearest first.
pub(crate) fn place_rows(line: &str, query: &str, config: &Config) -> Vec<Item> {
    // (The gun shops beside the weapons are only on the map.)
    if line == WEAPONS {
        return Vec::new();
    }
    let lang = config.lang;
    let d = data();
    let had = checklist::places_had();
    let me = me_now().filter(|_| config.near_first);
    let order = order_of(line, config);
    let by = |p: usize| order.as_ref().map_or((false, 0), |o| o.by(p));
    let open = state().open.clone();
    let noted = own::notes_with(|note| folded(note).contains(query));
    let layers: Vec<_> = layers_of(line).collect();
    let mut out = Vec::new();
    for &(layer, sub) in &layers {
        let mut found: Vec<usize> = d.layers[layer]
            .places
            .clone()
            .filter(|&p| sub.is_empty() || d.places[p].sub == sub)
            // (Those that are steps are in the list as such.)
            .filter(|&p| {
                !matches!(line, "standout" | "variants") || d.places[p].steps().next().is_none()
            })
            .filter(|&p| {
                query.is_empty()
                    || noted.contains(&p)
                    || folded(&place_name(lang, p)).contains(query)
                    || folded(district_of_place(p)).contains(query)
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        // (Sets by what is in them.)
        let set = |p: usize| {
            if d.layers[layer].sets && order.is_none() {
                d.places[p].sub
            } else {
                ""
            }
        };
        found.sort_by_key(|&p| (set(p), by(p), d.places[p].n));
        if layers.len() > 1 {
            let key = d.layers[layer].key;
            let open = open.contains(key) || !query.is_empty();
            out.push(Item::Map(Row::Under {
                layer,
                done: (found.iter())
                    .filter(|&&p| is_first(p) && had[p].done())
                    .count(),
                open,
            }));
            if !open {
                continue;
            }
        }
        let row = |&place: &usize| {
            Item::Map(Row::Place {
                place,
                done: had[place].done(),
                far: me.as_ref().map(|m| {
                    let (x, y) = circles::shown_at(place);
                    guide::shown_metres((x - m.x).hypot(y - m.y))
                }),
            })
        };
        if layers.len() > 1 || !sub.is_empty() || !in_sets(layer) {
            out.extend(found.iter().map(row));
            continue;
        }
        // Each set on its own: how many of it are done, then which.
        found.sort_by_key(|&p| (d.places[p].sub, by(p), d.places[p].n));
        for mine in found.chunk_by(|&a, &b| d.places[a].sub == d.places[b].sub) {
            let sub = d.places[mine[0]].sub;
            let open = open.contains(sub) || !query.is_empty();
            out.push(Item::Map(Row::Set {
                sub,
                place: mine[0],
                done: (mine.iter())
                    .filter(|&&p| is_first(p) && had[p].done())
                    .count(),
                n: mine.iter().filter(|&&p| is_first(p)).count(),
                open,
            }));
            if open {
                out.extend(mine.iter().map(row));
            }
        }
    }
    out
}

/// Whether the places of a layer are listed by sets, or by kinds: those that
/// are many and are all of some.
fn in_sets(layer: usize) -> bool {
    const MANY: usize = 40;
    let d = data();
    let places = &d.places[d.layers[layer].places.clone()];
    places.len() > MANY
        && places.iter().all(|p| !p.sub.is_empty())
        && places.iter().any(|p| p.sub != places[0].sub)
}

/// The most places a search lists.
const SPOTS: usize = 80;

/// The tab's list: what can be shown on the map.
pub(crate) fn rows(query: &str, lang: Lang) -> Vec<Item> {
    let query = folded(query.trim());
    let on = circles::circles();
    let noted = own::notes_with(|note| folded(note).contains(&query));
    let d = data();
    let mut s = state();
    let (layers, species) = s.on().clone();
    let regions = s.regions.clone();
    let mut out = Vec::new();
    if query.is_empty() {
        out.push(Item::Map(Row::Lock(s.locked)));
        // (Over what shows on the map: the trips through it.)
        drop(s);
        let (trips, own) = plan::trips();
        let (open, regions_open) = {
            let s = state();
            (s.open.contains(SETS), s.open.contains(REGION))
        };
        let plan = plan::rows(own);
        out.extend(sets::rows(open, lang).into_iter().map(Item::Map));
        let regions = region::rows(&regions, regions_open, lang);
        out.extend(regions.into_iter().map(Item::Map));
        s = state();
        out.splice(0..0, trips.into_iter().map(Item::Trip).chain(plan));
        for on in [true, false] {
            out.push(Item::Map(Row::Whole { group: None, on }));
        }
        out.push(Item::Map(Row::Counted));
        out.push(Item::Map(Row::HideDone(s.hide_done)));
    }
    for (at, g) in d.groups.iter().enumerate() {
        let found: Vec<usize> = g
            .layers
            .clone()
            .filter(|&i| {
                query.is_empty() || folded(layer_name(lang, &d.layers[i])).contains(&query)
            })
            .collect();
        if found.is_empty() {
            continue;
        }
        let open = s.open.contains(g.key) || !query.is_empty();
        out.push(Item::Map(Row::Group {
            group: at,
            on: g.layers.clone().filter(|i| layers.contains(i)).count(),
            open,
        }));
        if open {
            if query.is_empty() {
                let all = g.layers.clone().all(|i| layers.contains(&i));
                out.push(Item::Map(Row::Whole {
                    group: Some(at),
                    on: !all,
                }));
            }
            out.extend(found.into_iter().map(|layer| {
                let (done, n) = region::of_layer(&regions, layer);
                Item::Map(Row::Layer {
                    layer,
                    on: layers.contains(&layer),
                    done,
                    n,
                })
            }));
        }
    }
    let shown = |what: &str, does: Does| {
        let kinds = d.kinds.iter().filter(|k| k.what == what);
        kinds
            .flat_map(|k| switches(k.species.clone(), does))
            .filter(|i| species.contains(i))
            .count()
    };
    // The animals' points, and then all the heat maps under one heading.
    let mut rows = Vec::new();
    let shows = (&species, &s.open);
    heat_rows("animals", Does::Points, shows, &query, lang, &mut rows);
    if !rows.is_empty() {
        let n = shown("animals", Does::Points);
        let open = s.open.contains(HERDS) || !query.is_empty();
        out.push(Item::Map(Row::Herds { on: n, open }));
        if open {
            if query.is_empty() {
                let kinds = d.kinds.iter().filter(|k| k.what == "animals");
                let mut all = kinds.flat_map(|k| switches(k.species.clone(), Does::Points));
                out.push(Item::Map(Row::WholeKind {
                    kind: None,
                    points: true,
                    on: !all.all(|i| species.contains(&i)),
                }));
            }
            out.extend(rows);
        }
    }
    let mut rows = Vec::new();
    for animals in [true, false] {
        let mut kinds = Vec::new();
        let key = if animals { ANIMALS } else { VEHICLES };
        let open = s.open.contains(key) || !query.is_empty();
        let what = if animals { "animals" } else { "vehicles" };
        heat_rows(what, Does::Heat, shows, &query, lang, &mut kinds);
        if kinds.is_empty() {
            continue;
        }
        rows.push(Item::Map(Row::Heats {
            animals,
            on: shown(what, Does::Heat),
            open,
        }));
        if open {
            rows.extend(kinds);
        }
    }
    if !rows.is_empty() {
        let n = shown("animals", Does::Heat) + shown("vehicles", Does::Heat);
        let open = s.open.contains(HEATMAPS) || !query.is_empty();
        out.push(Item::Map(Row::Heatmaps { on: n, open }));
        if open {
            out.extend(rows);
        }
    }
    if !query.is_empty() {
        out.extend(
            (0..d.places.len())
                .filter(|&i| {
                    let p = &d.places[i];
                    // (By its own name one that is only a circle would tell
                    // where it is.)
                    let (name, _) = named(lang, p.key);
                    on.radius(i).is_none() && folded(name).contains(&query)
                        || noted.contains(&i)
                        || folded(sub_name(lang, p)) == query
                        || !p.step.is_empty()
                            && title(p).is_some_and(|t| folded(&t.0).contains(&query))
                })
                .take(SPOTS)
                .map(|i| Item::Map(Row::Spot(i))),
        );
    }
    if out.is_empty() {
        out.push(Item::NoMatch);
    }
    out
}

/// What is kept was put back from a copy: it is read again.
pub(crate) fn choices_restored() {
    let mut s = state();
    s.on = None;
    s.game = None;
    s.visit = None;
}

/// Both maps have one choice from now on (`same_filter`), or each its own,
/// which begins with that.
pub(crate) fn same_filter_switched() {
    if crate::config().same_filter {
        let mut s = state();
        s.as_one();
        s.keep();
    }
}

/// What choosing a row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Did {
    Nothing,
    /// The rows (and the map) are to be made anew.
    Changed,
    /// It unfolded or folded.
    Folded,
    /// The map is gone into.
    Entered,
    /// What shows is to be named, to be kept as a set.
    Named,
}

/// The tab shows one region more, or less, and goes where it shows them
/// all; None: all of Leonida.
fn region_chosen(region: Option<usize>) {
    let mut s = state();
    s.on();
    turned_region(&mut s.regions, region);
    s.visit = None;
    s.keep();
    let layers = s.on().0.clone();
    let to = region::view_of(&s.regions, &layers, s.size).unwrap_or(View::ALL);
    slide(&mut s, to);
}

pub(crate) fn choose(row: &Row) -> Did {
    if let Some(key) = row.fold() {
        let mut s = state();
        if !s.open.remove(key) {
            s.open.insert(key);
        }
        return Did::Folded;
    }
    if row.locked() {
        return Did::Nothing;
    }
    match row {
        Row::Lock(on) => {
            let mut s = state();
            s.on();
            s.locked = !on;
            s.visit = None;
            s.keep();
        }
        Row::HideDone(on) => {
            let mut s = state();
            s.hide_done = !on;
            s.keep();
        }
        Row::Whole { group, on } => {
            let d = data();
            let mut s = state();
            match group {
                Some(g) => {
                    let of = d.groups[*g].layers.clone();
                    let layers = &mut s.on().0;
                    if *on {
                        layers.extend(of);
                    } else {
                        layers.retain(|l| !of.contains(l));
                    }
                }
                None if *on => s.on().0 = (0..d.layers.len()).collect(),
                None => *s.on() = Default::default(),
            }
            s.keep();
        }
        Row::OfSet { which, .. } => sets::put_on(*which, false),
        Row::KeepSet => return Did::Named,
        Row::Everywhere(_) => region_chosen(None),
        Row::Region { region, .. } => region_chosen(Some(*region)),
        Row::Plan { .. }
        | Row::PlanHint
        | Row::Stop { .. }
        | Row::StopDo { .. }
        | Row::PlanClear { .. } => return plan::choose(row),
        Row::DropSet(name) => own::drop_set(name),
        Row::Counted => {
            let layers = (0..data().layers.len()).filter(|&l| counts(l)).collect();
            let mut s = state();
            *s.on() = (layers, BTreeSet::new());
            s.keep();
        }
        Row::Place { place, .. } => {
            if !press(*place) {
                return Did::Entered;
            }
        }
        Row::Layer { layer, on, .. } => {
            let mut s = state();
            let layers = &mut s.on().0;
            if *on {
                layers.remove(layer);
            } else {
                layers.insert(*layer);
            }
            s.keep();
        }
        Row::Species {
            species,
            points: of_points,
            on,
            switch: true,
            ..
        } => {
            let mut s = state();
            let shown = &mut s.on().1;
            let which = if *of_points {
                points(*species)
            } else {
                *species
            };
            if *on {
                shown.remove(&which);
            } else {
                shown.insert(which);
            }
            s.keep();
        }
        Row::WholeKind {
            kind,
            points: of_points,
            on,
        } => {
            let does = if *of_points { Does::Points } else { Does::Heat };
            let kinds = data().kinds.iter().enumerate();
            let kinds = kinds.filter(|(i, k)| kind.map_or(k.what == "animals", |of| of == *i));
            let of: Vec<usize> = kinds
                .flat_map(|(_, k)| switches(k.species.clone(), does))
                .collect();
            let mut s = state();
            let shown = &mut s.on().1;
            if *on {
                shown.extend(of);
            } else {
                shown.retain(|i| !of.contains(i));
            }
            s.keep();
        }
        Row::Species { species, .. } => {
            let Some(on) = can_tick_met(*species) else {
                return Did::Entered;
            };
            checklist::met_ticked(*species, on);
        }
        Row::Spot(place) => {
            let layer = data().places[*place].layer;
            {
                let mut s = state();
                s.on();
                if s.locked || !region::shows(&s.regions, *place) {
                    s.visit = Some(*place);
                }
                if !s.locked && s.on().0.insert(layer) {
                    s.keep();
                }
                s.chosen[TAB] = Some(*place);
            }
            go_to(*place, false);
            return Did::Entered;
        }
        _ => return Did::Nothing,
    }
    Did::Changed
}

/// How many of the places that can be ticked are done, and how many there
/// are.
pub(crate) fn found() -> (u32, u32) {
    let had = checklist::places_had();
    data()
        .layers
        .iter()
        .filter(|l| l.ticks)
        .flat_map(|l| l.places.clone())
        .filter(|&p| is_first(p))
        .fold((0, 0), |(a, b), p| (a + u32::from(had[p].done()), b + 1))
}

#[cfg(test)]
pub(crate) fn set_for_tests(open: &[&'static str], layers: &[&str], species: &[&str]) {
    let d = data();
    let mut s = state();
    s.open = open.iter().copied().collect();
    let of = |keys: &[&str], all: Vec<&str>| {
        (0..all.len()).filter(|&i| keys.contains(&all[i])).collect()
    };
    s.on = Some((
        of(layers, d.layers.iter().map(|l| l.key).collect()),
        (0..d.species.len() * 2)
            .filter(|&i| species.contains(&met_key(i).as_str()))
            .collect(),
    ));
    s.herd = None;
    s.views = [View::ALL; 2];
    s.chosen = [None; 2];
    s.to = None;
    s.hide_done = false;
    s.locked = false;
    s.regions.clear();
    let all = s.on().0.iter().copied();
    s.game = Some(Choice {
        layers: all.filter(|&l| !games_own(l)).collect(),
        ..Choice::default()
    });
    s.visit = None;
    s.large = None;
    FOCUS.store(false, Ordering::Relaxed);
}

#[cfg(test)]
pub(crate) fn own_name_for_tests(lang: Lang, place: usize) -> &'static str {
    named(lang, data().places[place].key).0
}

#[cfg(test)]
pub(crate) fn choose_for_tests(place: usize) {
    let s = &mut *state();
    s.chosen[s.at] = Some(place);
}

/// Chooses `place`, or none; what was chosen before.
#[cfg(test)]
pub(crate) fn chosen_for_tests(place: Option<usize>) -> Option<usize> {
    let s = &mut *state();
    std::mem::replace(&mut s.chosen[s.at], place)
}

#[cfg(test)]
pub(crate) fn look_for_tests(x: f32, y: f32, m: f32) {
    let mut s = state();
    let at = s.at;
    s.views[at] = View { x, y, m };
    s.to = None;
}

/// It is where it slides to.
#[cfg(test)]
pub(crate) fn settle_for_tests() {
    let mut s = state();
    if let Some(to) = s.to.take() {
        let at = s.at;
        s.views[at] = to;
    }
}

/// A test told where the player is: the game is not asked.
#[cfg(test)]
static TOLD_BY_TEST: AtomicBool = AtomicBool::new(false);

/// The player stands there.
#[cfg(test)]
pub(crate) fn me_for_tests(here: Option<Here>) {
    TOLD_BY_TEST.store(here.is_some(), Ordering::Relaxed);
    ME.lock().unwrap_or_else(PoisonError::into_inner).now = here;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Where a place is, as its words say it plainly; not where they only
    /// mention it.
    #[test]
    fn where_a_place_is_is_read_from_its_words() {
        let cases = [
            ("Up on the Neo Paloma apartments rooftop.", Some(Spot::Roof)),
            (
                "A bar on the roof of the Vice Rowing Club.",
                Some(Spot::Roof),
            ),
            (
                "Ride the Capri hotel lift to the roof: a mini golf hole.",
                Some(Spot::Roof),
            ),
            (
                "A Maverick helicopter is usually parked here on top of Pegassi Residences.",
                Some(Spot::Roof),
            ),
            (
                "Launch from the Gator Plaza garage roof edge, onto SW 10th Ave.",
                Some(Spot::Roof),
            ),
            (
                "Underwater, under a natural stone bridge.",
                Some(Spot::Water),
            ),
            (
                "29 m deep due east of the southernmost beach mansion.",
                Some(Spot::Water),
            ),
            (
                "Big cave, short walk west of a deserted campsite.",
                Some(Spot::Cave),
            ),
            (
                "Dirty mattress in a buried bunker in the forest.",
                Some(Spot::Underground),
            ),
            (
                "VIP area of the Sahara Arena car park, second basement level.",
                Some(Spot::Underground),
            ),
            (
                "Ajax Gym basement: on the pool table.",
                Some(Spot::Basement),
            ),
            (
                "Chest freezer in the garage under that blue house.",
                Some(Spot::Garage),
            ),
            (
                "Alley off East Royale St: card beneath a chair on a stone balcony.",
                Some(Spot::Balcony),
            ),
            (
                "On a boat right by the construction site.",
                Some(Spot::Boat),
            ),
            (
                "Beneath the rail bridge on the Kelly River.",
                Some(Spot::Bridge),
            ),
            ("Bedside table of the northwest bedroom.", None),
            (
                "Couch inside a big house's garage at the corner of Mamey Cir.",
                Some(Spot::Garage),
            ),
            ("Round table by the balcony in the upstairs bedroom.", None),
            (
                "Table corner under a gazebo, patio of a room near the roundabout.",
                None,
            ),
            (
                "Corner of a half wall on the open-air landing upstairs at Atlantis Hotel.",
                None,
            ),
            (
                "Ground before a locker beneath the bayview bleachers.",
                None,
            ),
            (
                "Pavement outside Fuji Kitchen at D St and Atlantic Ave.",
                None,
            ),
            (
                "Outer wall of Josefina Perfect Image, within the passage through the building.",
                None,
            ),
            ("Kitchen counter of a trailer on NW 24th Pl.", None),
            (
                "Windowsill in the tallest tower: stairs up, then scale the AC unit to the roof.",
                None,
            ),
            // Not where it is: under a roof, a vehicle's, something else's,
            // gone through, its ladder, said after, a name, a landing.
            ("Under the roof of the old barn.", None),
            (
                "Unlucky racer Beefslap stands on the roof of his broken wagon.",
                None,
            ),
            (
                "Issue on the roof of an abandoned camper by the railway.",
                None,
            ),
            ("On the roof of the car by the pier.", None),
            (
                "On the dock by the fishing shack with a Skunk Ape statue on its roof.",
                None,
            ),
            (
                "In an abandoned house: get onto the roof and enter through the hole.",
                None,
            ),
            (
                "Casa Guardia: table on the interior balcony at the top, near the roof ladder.",
                Some(Spot::Balcony),
            ),
            (
                "Police headquarters; a radio mast stands on the roof.",
                None,
            ),
            ("Diablo Roofing garage, roofed porch.", None),
            (
                "Launch from a green skip by a block, over the community center to the police station roof.",
                None,
            ),
            ("Readable copy at Cougar's Cave on Cargo Road.", None),
            ("At the mouth of a flamingo-packed cave.", None),
            (
                "Pale blue house, Grace Ave: hoop on the wall above the garage.",
                None,
            ),
            (
                "Card stand outside the Vice City Parking Department garage.",
                None,
            ),
            ("Aim at the door leading into the underground tunnel.", None),
            (
                "Listen at the drain grate: a believer lives in the sewer.",
                None,
            ),
            ("On a boat trailer at a house at Sunset Dr.", None),
            ("Gas-station store with ATM and fitting room.", None),
            (
                "Inside a book, beside an electrical box up on the top roof.",
                Some(Spot::Roof),
            ),
            ("", None),
        ];
        for (text, want) in cases {
            assert_eq!(spot_in(text), want, "{text}");
        }
        // Of the real places: the helicopter on a roof, a balcony's watch.
        let heli = place_of("standout_avalanche_supervolito").unwrap();
        assert_eq!(spot(heli), Some(Spot::Roof));
        // Each has its words in every language, short enough.
        for lang in Lang::ALL {
            for s in Spot::ALL {
                let word = s.word(lang);
                assert!(!word.is_empty() && !word.starts_with('@'), "{lang:?} {s:?}");
                assert!(word.chars().count() <= 22, "{lang:?} {s:?}: {word}");
            }
        }
    }

    /// How many places each is (with `-- --ignored --nocapture`).
    #[test]
    #[ignore = "prints how many"]
    fn where_places_are_counted() {
        let d = data();
        for s in Spot::ALL {
            let of: Vec<usize> = (0..d.places.len())
                .filter(|&i| spot(i) == Some(s))
                .collect();
            println!("{s:?}: {}", of.len());
            for &i in of.iter().take(400) {
                let text = named(Lang::En, d.places[i].key).1;
                println!(
                    "   {} | {}",
                    d.places[i].key,
                    text.split(['.', ';']).next().unwrap_or("")
                );
            }
        }
    }

    /// The loot boxes alone tell what may be in them, in every language.
    #[test]
    fn only_loot_boxes_tell_what_is_in_them() {
        let d = data();
        let first = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        for lang in Lang::ALL {
            let (inside, card) = place_inside(lang, first("lootboxes"));
            assert!(!inside.is_empty() && !card.is_empty(), "{lang:?}");
            assert_eq!(place_inside(lang, first("cards")), ("", ""));
        }
    }

    /// A card or a watch at one of several places, and a book's copies, are
    /// one thing each; a pin twice at one spot is no more.
    #[test]
    fn a_tick_is_offered_only_where_there_is_one() {
        // No place is chosen, or one that cannot be ticked: no prompt.
        assert_eq!(word_of(None), None);
        assert_eq!(word_of(Some(true)), Some("@tick"));
        assert_eq!(word_of(Some(false)), Some("@untick"));
        let d = data();
        let of = |key: &str| d.layers.iter().find(|l| l.key == key).unwrap().places.start;
        assert_eq!(word_of(can_tick(of("fuel"), Had::No)), None);
        assert_eq!(word_of(can_tick(of("flamingos"), Had::No)), Some("@tick"));
    }

    #[test]
    fn a_thing_at_several_places_counts_once() {
        let d = data();
        let layer = |key: &str| d.layers.iter().position(|l| l.key == key).unwrap();
        for (key, n) in [
            ("cards", 480),
            ("books", 34),
            ("watches", 34),
            ("hoops", 100),
        ] {
            assert_eq!(things(layer(key)), n, "{key}");
        }
        assert_eq!(d.layers[layer("books")].places.len(), 140);
        let (a, b) = (
            "card_top_hooker_chastity_standard",
            "card_top_hooker_chastity_standard_02",
        );
        assert_eq!(d.places[place_of(b).unwrap()].same, place_of(a).unwrap());
        assert!(is_first(place_of(a).unwrap()) && !is_first(place_of(b).unwrap()));
        // Its set is as whole with the card ticked at either place.
        let set = d.places[place_of(a).unwrap()].sub;
        let cards = &d.layers[layer("cards")];
        let all: Vec<&str> = (cards.places.clone())
            .map(|i| d.places[i].key)
            .filter(|&k| d.places[place_of(k).unwrap()].sub == set && k != b)
            .collect();
        assert_eq!(counted(all.iter().copied()).get(cards.line), Some(&1));
        let without = all.iter().copied().filter(|&k| k != a);
        assert_eq!(counted(without.chain([b])).get(cards.line), Some(&1));
        assert_eq!(
            counted(all.iter().copied().chain([b])).get(cards.line),
            Some(&1)
        );
    }

    /// Whatever is switched on over the game's map is there with all its
    /// places, but for what the game marks itself.
    #[test]
    fn every_layer_switched_on_is_on_the_games_map() {
        let _page = crate::tests::PAGE
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        for (i, l) in data().layers.iter().enumerate() {
            set_for_tests(&[], &[l.key], &[]);
            let (on, _, _, regions) = over_for();
            let shown = over(&on, false, &regions).pins.len();
            if games_own(i) {
                assert!(on.is_empty() && shown == 0, "{}", l.key);
            } else if !THE_GAMES_ONCE_DONE.contains(&l.key) {
                assert_eq!(shown, l.places.len(), "{}", l.key);
            }
        }
        set_for_tests(&[], &[], &[]);
    }

    #[test]
    fn the_places_are_whole() {
        let d = data();
        assert!(d.places.len() > 4_900, "{}", d.places.len());
        assert_eq!(d.kinds.iter().filter(|k| k.what == "animals").count(), 9);
        assert!(d.species.len() > 600);
        assert_eq!(d.districts.len(), 96);
        for p in &d.places {
            assert!(p.x.abs() < EDGE && p.y.abs() < EDGE, "{}", p.key);
            assert!(!p.key.contains(char::is_whitespace), "{}", p.key);
        }
        assert_eq!(d.by_key.len(), d.places.len());
        for (was, now) in &d.were {
            assert!(!d.by_key.contains_key(was) && d.by_key.contains_key(now));
        }
        // As many as the checklist has of them.
        for (key, n) in [
            ("flamingos", 125),
            ("ahol", 112),
            ("doubloons", 99),
            ("bottles", 6),
        ] {
            let layer = d.layers.iter().find(|l| l.key == key).unwrap();
            assert_eq!(layer.places.len(), n, "{key}");
        }
        let standout = d.layers.iter().find(|l| l.key == "standout").unwrap();
        let first = standout.places.clone().filter(|&i| is_first(i));
        assert_eq!((first.count(), standout.places.len()), (275, 290));
        let stunts: usize = layers_of("stunts")
            .map(|(l, _)| d.layers[l].places.len())
            .sum();
        assert_eq!(stunts, 397);
        // Each mission with a place has it once; a venue has all of its
        // courses, and there is none the checklist does not have.
        // (What is learnt at one of two places is at both, and some of the
        // standout vehicles, the weapons and the arcade machines are at more
        // than one.)
        let one = |p: &&Place| {
            p.steps().count() == 1
                && p.step != "meditation/learn"
                && !p.step.starts_with("standout/")
                && !p.step.starts_with("variants/")
                && !p.step.starts_with("arcade/")
        };
        let once: BTreeSet<&str> = (d.places.iter().filter(one)).map(|p| p.step).collect();
        assert_eq!(once.len(), d.places.iter().filter(one).count());
        let known = checklist::titles();
        for step in d.places.iter().flat_map(Place::steps) {
            assert!(known.contains_key(step), "{step}");
        }
        assert!(
            d.places
                .iter()
                .any(|p| p.step == "story/gear-up" && !p.about)
        );
        // What the game keeps them under.
        let known = |layer: &str| {
            let l = d.layers.iter().find(|l| l.key == layer).unwrap();
            let of = &d.places[l.places.clone()];
            (of.iter().filter(|p| !p.game.is_empty()).count(), of.len())
        };
        assert!(d.places.iter().filter(|p| !p.game.is_empty()).count() > 2_000);
        for all in ["hoops", "flamingos", "ahol", "cards", "doubloons"] {
            let (some, n) = known(all);
            assert!(some + 1 >= n, "{all}: {some} of {n}");
        }
        let known = |what: &str| {
            let of = d.species.iter().filter(|s| s.what == what);
            of.filter(|s| !s.game.is_empty()).count()
        };
        assert!(known("vehicles") > 350);
        assert_eq!(known(WEAPONS), 70);
        let counted = |what: &str| {
            let of = d.species.iter().filter(|s| s.what == what && s.counts);
            of.count()
        };
        assert_eq!((counted("vehicles"), counted("animals")), (277, 255));
    }

    #[test]
    fn every_layer_and_heat_map_is_named() {
        let d = data();
        for (lang, _) in NAMES {
            for l in &d.layers {
                assert!(!layer_name(lang, l).is_empty(), "{lang:?} {}", l.key);
            }
            for k in &d.kinds {
                assert!(!heat_name(lang, k.key).is_empty(), "{lang:?} {}", k.key);
            }
            for s in &d.species {
                assert!(!heat_name(lang, s.key).is_empty(), "{lang:?} {}", s.key);
            }
            for i in 0..d.places.len() {
                assert!(!place_name(lang, i).is_empty(), "{lang:?} {i}");
            }
        }
    }

    /// A place without a name of its own is called by what it is, one of
    /// them, and what is near it (a number only where nothing is): never so
    /// a place of the checklist's lines, in every language.
    #[test]
    fn places_are_called_by_what_is_near() {
        let d = data();
        for (lang, _) in NAMES {
            for (i, p) in d.places.iter().enumerate() {
                let name = place_name(lang, i);
                let own = !named(lang, p.key).0.is_empty() || !p.step.is_empty();
                let line = !d.layers[p.layer].line.is_empty();
                assert!(own || name.contains(" · ") || !line, "{lang:?} {name}");
            }
        }
    }

    #[test]
    fn places_count_for_their_line() {
        let d = data();
        let keys = |layer: &str| {
            let l = d.layers.iter().find(|l| l.key == layer).unwrap();
            d.places[l.places.clone()]
                .iter()
                .map(|p| (p.key, p.sub))
                .collect::<Vec<_>>()
        };
        let flamingos = keys("flamingos");
        let n = counted(flamingos[..7].iter().map(|p| p.0));
        assert_eq!(n.get("flamingos"), Some(&7));
        // A set of cards counts once it is whole.
        let cards = keys("cards");
        let set: Vec<_> = cards.iter().filter(|c| c.1 == cards[0].1).collect();
        let n = counted(set[1..].iter().map(|p| p.0));
        assert_eq!(n.get("cards"), None);
        let n = counted(set.iter().map(|p| p.0));
        assert_eq!(n.get("cards"), Some(&1));
        // A book's copies are one book; magazines and watches are styles.
        let books = keys("books");
        assert_eq!(counted(books.iter().map(|p| p.0)).get("books"), Some(&34));
        let styles = keys("styles").into_iter().chain(keys("watches"));
        // (As many as the game counts: the Crowex Octane 'Elite' and the
        // 'Bobby Ambrose' are one watch at two places.)
        assert_eq!(counted(styles.map(|p| p.0)).get("styles"), Some(&79));
    }

    #[test]
    fn what_is_under_the_cursor_stays_there() {
        let v = View {
            x: 100.0,
            y: 50.0,
            m: 4.0,
        };
        {
            let mut s = state();
            let at = s.at;
            s.views[at] = v;
        }
        // 60 units right and 20 down of the middle.
        let there = (v.x + 60.0 * v.m, v.y - 20.0 * v.m);
        zoom(0.5, (60.0, 20.0), true);
        let s = state();
        let w = s.views[s.at];
        assert_eq!(w.m, 2.0);
        assert!((w.x + 60.0 * w.m - there.0).abs() < 0.01);
        assert!((w.y - 20.0 * w.m - there.1).abs() < 0.01);
    }
}
