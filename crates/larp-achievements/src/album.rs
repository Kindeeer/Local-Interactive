//! The album: a page of pictures of what there is to find (vehicles, weapons,
//! cards, watches...), its parts in the left column and their things as tiles
//! in the right one. What is had is in colour, what is missing grey. A tile
//! opens its thing's card: the photos, what is said of it, how it does, and
//! the way to it on the map.
//!
//! The tiles' pictures are read in the background, one by one: the page shows
//! at once, and they come in as they are ready.

use std::collections::HashMap;
#[cfg(test)]
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use super::checklist::{self, Had};
use super::checklist_page::{self, CARD, Row, Span, card, tick_box};
use super::map_page::{self, wrapped};
use super::{
    Board, BoardData, Filter, Item, Lang, NAV_BACK, NAV_CONFIRM, NAV_DOWN, NAV_LEFT, NAV_RIGHT,
    NAV_UP, Place, Press, accent_of, board_open_now, folded, glyphs, layout, map, pack, paint, pal,
    photos, press, pressed_glyph, show_board, small_top,
};

/// A thing of the album: a place of the map (where it is), an animal, a
/// vehicle or a weapon, or a step of the checklist the map has no place of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Thing {
    Place(usize),
    Met(usize),
    Step(usize),
}

/// One of the album's parts: what it is known by, and the map's layer it is
/// of ("": the animals, vehicles or weapons of the line called so).
struct Section {
    key: &'static str,
    layer: &'static str,
}

const fn part(key: &'static str, layer: &'static str) -> Section {
    Section { key, layer }
}

const SECTIONS: [Section; 17] = [
    part("standout", "standout"),
    part("variants", "weapons"),
    part("vehicles", ""),
    part("weapons", ""),
    part("animals", ""),
    part("cards", "cards"),
    part("watches", "watches"),
    part("flamingos", "flamingos"),
    part("styles", "styles"),
    part("books", "books"),
    part("relics", "relics"),
    part("doubloons", "doubloons"),
    part("playlists", "playlists"),
    part("waink", "waink"),
    part("ahol", "ahol"),
    part("murals", "murals"),
    part("bottles", "bottles"),
];

/// The part that shows first.
pub(crate) const FIRST: &str = SECTIONS[0].key;

/// What the page shows of the album.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct At {
    /// The part in the right column.
    pub(crate) section: &'static str,
    /// Which tile of the row chosen is.
    pub(crate) col: usize,
    /// The thing whose card is open, and which of its photos.
    pub(crate) open: Option<(Thing, usize)>,
}

impl At {
    pub(crate) const NEW: At = At {
        section: FIRST,
        col: 0,
        open: None,
    };
}

/// A part's row in the left column.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct SectionRow {
    pub(crate) key: &'static str,
    done: usize,
    n: usize,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tile {
    pub(crate) thing: Thing,
    pub(crate) done: bool,
    /// Kept back when it is empty.
    name: String,
    photo: Option<usize>,
}

/// A row of tiles.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Tiles {
    pub(crate) tiles: Vec<Tile>,
    /// How many fit in a row.
    cols: usize,
    /// How high the row is, its gap included.
    pub(crate) high: f32,
}

impl Tiles {
    pub(crate) fn ident(&self) -> String {
        format!("tiles {:?}", self.tiles.first().map(|t| t.thing))
    }

    /// The tile in column `col`, or the last one before it.
    pub(crate) fn at(&self, col: usize) -> Option<&Tile> {
        self.tiles.get(col).or(self.tiles.last())
    }
}

/// The gap between tiles, and about how wide one is, in units.
const BETWEEN: f32 = 10.0;
const WIDE: f32 = 226.0;
/// The room for a name under its picture.
const NAME: f32 = 44.0;

/// How many tiles are side by side in a column `wide`, and how wide each is.
fn columns(wide: f32) -> (usize, f32) {
    let n = ((wide + BETWEEN) / (WIDE + BETWEEN))
        .floor()
        .clamp(1.0, 8.0);
    (n as usize, (wide - (n - 1.0) * BETWEEN) / n)
}

/// The photo that shows a vehicle or a weapon best, and whether it shows the
/// thing alone: nothing of where it is.
fn face(place: usize) -> Option<(usize, bool)> {
    static READ: OnceLock<HashMap<&'static str, (usize, bool)>> = OnceLock::new();
    let all = READ.get_or_init(|| {
        let read = |l: &'static str| {
            let mut f = l.split('|');
            let (key, n) = (f.next()?, f.next()?.parse().ok()?);
            Some((key, (n, f.next().is_none())))
        };
        (include_str!("map/album.txt").lines())
            .filter(|l| !l.starts_with('#'))
            .filter_map(read)
            .collect()
    });
    let p = &map::data().places[place];
    let (n, alone) = *all.get(p.key)?;
    Some((*p.photos.get(n)?, alone))
}

impl Thing {
    fn name(self, lang: Lang) -> String {
        match self {
            Thing::Place(p) => map::place_name(lang, p),
            Thing::Met(m) => map::heat_name(lang, map::data().species[m].key).to_owned(),
            Thing::Step(i) => checklist::step_at(i).name(lang).to_owned(),
        }
    }

    /// Its photos, the one that shows it best first: with the thing alone on
    /// it that one tells nothing of where it is, and shows for a circle too.
    fn photos(self) -> Vec<usize> {
        match self {
            Thing::Place(p) if map::secret(p) => Vec::new(),
            Thing::Place(p) => {
                let all = map::photos_of(p);
                // (The player's own before any.)
                let mine = all.first().copied().filter(|&i| photos::place(i).is_some());
                let first = face(p)
                    .filter(|f| pack::has_pack() && (f.1 || all.contains(&f.0)))
                    .map(|f| f.0);
                let others = (all.iter().copied()).filter(|&i| Some(i) != first && Some(i) != mine);
                mine.into_iter().chain(first).chain(others).collect()
            }
            Thing::Met(m) => map_page::shown(map::data().species[m].photo)
                .into_iter()
                .collect(),
            Thing::Step(_) => Vec::new(),
        }
    }

    /// It has another photo to turn to.
    pub(crate) fn turns(self) -> bool {
        self.photos().len() > 1
    }

    /// Whether there is something of it to show on the map.
    pub(crate) fn on_map(self) -> bool {
        match self {
            Thing::Place(_) => true,
            Thing::Step(_) => false,
            Thing::Met(m) => {
                let s = &map::data().species[m];
                if s.what == map::WEAPONS {
                    !map::sold_at(s.key).is_empty()
                } else {
                    s.n > 0
                }
            }
        }
    }
}

/// The things of a part, whatever they are called.
fn things_of(s: &Section) -> Vec<Thing> {
    let d = map::data();
    if s.layer.is_empty() {
        return (d.species.iter().enumerate())
            .filter(|(_, of)| of.what == s.key && of.counts)
            .map(|(i, _)| Thing::Met(i))
            .collect();
    }
    let layer = d.layers.iter().find(|l| l.key == s.layer);
    (layer.into_iter().flat_map(|l| l.places.clone()))
        .filter(|&p| map::is_first(p))
        .map(Thing::Place)
        .chain(checklist::unplaced(s.key).map(Thing::Step))
        .collect()
}

/// How far all there is is.
struct AllHad {
    places: Arc<Vec<Had>>,
    mets: Vec<Had>,
    steps: Vec<Had>,
}

impl AllHad {
    fn now() -> AllHad {
        AllHad {
            places: checklist::places_had(),
            mets: checklist::mets_had(),
            steps: checklist::steps_had(),
        }
    }

    fn of(&self, thing: Thing) -> Had {
        match thing {
            Thing::Place(p) => self.places[p],
            Thing::Met(m) => self.mets[m],
            Thing::Step(i) => self.steps[i],
        }
    }
}

/// The tiles of a part that a search finds (all without one), by name.
fn tiles(lang: Lang, s: &Section, search: &str, had: &AllHad) -> Vec<Tile> {
    let hides = super::config().album_hides;
    let mut all: Vec<(String, Tile)> = things_of(s)
        .into_iter()
        .filter_map(|thing| {
            let done = had.of(thing).done();
            let name = thing.name(lang);
            // (The part's own name is over them all.)
            let name = match (thing, name.split_once(" · ")) {
                (Thing::Place(_), Some((_, near))) if !near.is_empty() => near.to_owned(),
                _ => name,
            };
            let sorted = folded(&name);
            // (A name kept back is not found by.)
            let kept = hides && !done;
            if !search.is_empty() && (kept || !sorted.contains(search)) {
                return None;
            }
            let name = if kept { String::new() } else { name };
            let photo = thing.photos().first().copied();
            let tile = Tile {
                thing,
                done,
                name,
                photo,
            };
            Some((sorted, tile))
        })
        .collect();
    all.sort_by(|a, b| a.0.cmp(&b.0));
    all.into_iter().map(|t| t.1).collect()
}

fn section_name(lang: Lang, s: &Section) -> &'static str {
    let layer = map::data().layers.iter().find(|l| l.key == s.layer);
    match layer {
        Some(l) => map::layer_name(lang, l),
        None => checklist::word(lang, s.key),
    }
}

/// The left column: the parts, under a search those with something it finds.
pub(crate) fn items(lang: Lang, search: &str) -> Vec<Item> {
    let search = folded(search.trim());
    let had = AllHad::now();
    let mut out = vec![Item::Reading(checklist::reading())];
    for s in &SECTIONS {
        let all = tiles(lang, s, &search, &had);
        if !all.is_empty() {
            out.push(Item::AlbumSection(SectionRow {
                key: s.key,
                done: all.iter().filter(|t| t.done).count(),
                n: all.len(),
            }));
        }
    }
    if out.len() == 1 {
        out.push(Item::NoMatch);
    }
    out
}

/// The right column: the tiles of the part `key`, on a page `bw` wide.
pub(crate) fn rows(lang: Lang, search: &str, key: &str, bw: f32) -> Vec<Item> {
    let Some(s) = SECTIONS.iter().find(|s| s.key == key) else {
        return Vec::new();
    };
    let all = tiles(lang, s, &folded(search.trim()), &AllHad::now());
    if all.is_empty() {
        return vec![Item::NoMatch];
    }
    let (_, (x0, x1)) = checklist_page::spans(bw);
    let (cols, wide) = columns(x1 - x0);
    let high = (wide * 9.0 / 16.0 + NAME).round() + BETWEEN;
    all.chunks(cols)
        .map(|row| {
            Item::Tiles(Tiles {
                tiles: row.to_vec(),
                cols,
                high,
            })
        })
        .collect()
}

/// Paints both columns, or the open card in the right one's place.
pub(crate) fn paint(c: &mut paint::Canvas, d: &BoardData, size: Span, k: f32) -> Option<()> {
    let bw = c.w as f32 / k;
    let (a, b) = checklist_page::spans(bw);
    let (left, right) = checklist_page::columns(d);
    card_left(c, d, &left.items, a, k);
    let lit = !d.on_gear;
    let open = d.album.open;
    checklist_page::list(
        c,
        d,
        &left,
        (Place::Left, a),
        size,
        lit && !d.deep && open.is_none(),
        k,
    )?;
    if let Some((thing, photo)) = open {
        let l = layout(&[], size, Place::Right);
        let at = [b.0, CARD.start, b.1, l.top + l.view].map(|v| v * k);
        return thing_card(c, d, thing, photo, at, k);
    }
    card_right(c, d, &left.items, b, k);
    // (What was asked for before is not on the page any more.)
    thumbs().wanted.clear();
    checklist_page::list(c, d, &right, (Place::Right, b), size, lit && d.deep, k)?;
    ask();
    Some(())
}

fn card_box(c: &mut paint::Canvas, (x0, x1): Span, k: f32) -> f32 {
    let (top, bottom) = (CARD.start * k, CARD.end * k);
    c.rounded(x0 * k, top, x1 * k, bottom, 9.0 * k, pal().card);
    (top + bottom) / 2.0
}

/// How much of `n` is had, as a whole percent: 100 only when all of it is.
fn percent(done: usize, n: usize) -> usize {
    (done * 100).checked_div(n).unwrap_or(0)
}

/// A card's name, what is under it, and the bar of how much is had.
fn card_words(
    c: &mut paint::Canvas,
    d: &BoardData,
    (name, about): (&str, &str),
    (done, n): (usize, usize),
    span: Span,
    k: f32,
) {
    let cy = card_box(c, span, k);
    let (x, right) = ((span.0 + 24.0) * k, (span.1 - 20.0) * k);
    let big = paint::font(22.0 * k, 600);
    let count = format!("{}%", percent(done, n));
    let count_at = small_top(cy - 22.0 * k, big);
    c.text_right(right, count_at, &count, big, pal().white);
    let room = right - c.width(&count, big) - 14.0 * k - x;
    let name = c.fitted(name, big, room);
    c.text(x, count_at, &name, big, pal().white);
    let small = paint::font(15.0 * k, 400);
    let of = format!("{done} / {n}");
    let of_at = small_top(cy + 7.0 * k, small);
    c.text_right(right, of_at, &of, small, pal().muted);
    let room = right - c.width(&of, small) - 14.0 * k - x;
    let about = c.fitted(about, small, room);
    c.text(x, of_at, &about, small, pal().muted);
    let part = done as f32 / n.max(1) as f32;
    let accent = accent_of(&d.config);
    super::progress_bar(c, (x, right), cy + 25.0 * k, k, part, accent);
}

fn sections(items: &[Item]) -> impl Iterator<Item = &SectionRow> {
    items.iter().filter_map(|i| match i {
        Item::AlbumSection(s) => Some(s),
        _ => None,
    })
}

/// The left card: the album's name and how much of it all is had.
fn card_left(c: &mut paint::Canvas, d: &BoardData, items: &[Item], span: Span, k: f32) {
    let all = sections(items).fold((0, 0), |a, s| (a.0 + s.done, a.1 + s.n));
    let words = checklist::text(d.config.lang, "@album_tab");
    card_words(c, d, words, all, span, k);
}

/// The right card: the part's name and how much of it is had.
fn card_right(c: &mut paint::Canvas, d: &BoardData, items: &[Item], span: Span, k: f32) {
    let lang = d.config.lang;
    let key = d.album.section;
    let Some(s) = SECTIONS.iter().find(|s| s.key == key) else {
        return;
    };
    let had = sections(items).find(|r| r.key == key);
    let had = had.map_or((0, 0), |r| (r.done, r.n));
    let line = map::data().layers.iter().find(|l| l.key == s.layer);
    let line = line.map_or(s.key, |l| l.line);
    let about = if line.is_empty() {
        ""
    } else {
        checklist::text(lang, line).1
    };
    card_words(c, d, (section_name(lang, s), about), had, span, k);
}

/// A part's row, or a row of tiles.
pub(crate) fn row(c: &mut paint::Canvas, item: &Item, at: &Row, d: &BoardData) {
    match item {
        Item::AlbumSection(s) => section_row(c, s, at, d),
        Item::Tiles(tiles) => tiles_row(c, tiles, at, d),
        _ => {}
    }
}

fn section_row(c: &mut paint::Canvas, s: &SectionRow, at: &Row, d: &BoardData) {
    let (k, cy) = (at.k, at.cy());
    let accent = accent_of(&d.config);
    let right = at.w - 14.0 * k;
    let x = 14.0 * k;
    let shown = d.album.section == s.key;
    let bg = if shown {
        paint::mix(pal().card, accent, 0.22)
    } else {
        pal().page
    };
    if shown || at.chosen {
        card(c, at, x, bg, accent);
    }
    let small = paint::font(14.5 * k, 400);
    let count = format!("{} / {}", s.done, s.n);
    let rgb = if s.done == s.n { accent } else { pal().muted };
    c.text_right(right, small_top(cy, small), &count, small, rgb);
    let x = x + 16.0 * k;
    let f = paint::font(16.0 * k, 600);
    let room = right - c.width(&count, small) - 12.0 * k - x;
    let of = SECTIONS.iter().find(|of| of.key == s.key);
    let name = of.map_or("", |of| section_name(d.config.lang, of));
    let name = c.fitted(name, f, room);
    let rgb = if shown || at.chosen {
        pal().white
    } else {
        pal().name_locked
    };
    c.text(x, small_top(cy, f), &name, f, rgb);
}

fn tiles_row(c: &mut paint::Canvas, row: &Tiles, at: &Row, d: &BoardData) {
    let k = at.k;
    let accent = accent_of(&d.config);
    let gap = BETWEEN * k;
    let wide = (at.w - (row.cols as f32 - 1.0) * gap) / row.cols as f32;
    let (y0, y1) = (at.y, at.y + (row.high - BETWEEN) * k);
    let chosen = at.chosen.then(|| d.album.col.min(row.tiles.len() - 1));
    for (i, tile) in row.tiles.iter().enumerate() {
        let x0 = i as f32 * (wide + gap);
        let x1 = x0 + wide;
        let r = 9.0 * k;
        let on = chosen == Some(i);
        let e = if on { 3.0 * k } else { 0.0 };
        if on {
            c.rounded(x0, y0, x1, y1, r, accent);
        }
        let back = if on {
            paint::mix(pal().card, pal().white, 0.07)
        } else {
            pal().card
        };
        c.rounded(x0 + e, y0 + e, x1 - e, y1 - e, r - e / 2.0, back);
        picture(
            c,
            tile,
            [x0 + e, y0 + e, x1 - e, y1 - NAME * k],
            r - e / 2.0,
            k,
        );
        // What it is called, in the middle of the room under it.
        let f = paint::font(14.5 * k, 600);
        let left = x0 + 11.0 * k;
        let mut end = x1 - 11.0 * k;
        let cy = y1 - NAME * k / 2.0;
        if tile.done {
            let side = 17.0 * k;
            tick_box(c, (end - side, cy), side, k, true, accent);
            end -= side + 7.0 * k;
        }
        let (name, rgb) = match (&tile.name[..], tile.done) {
            ("", _) => ("???", pal().subtle),
            (name, true) => (name, pal().white),
            (name, false) => (name, pal().muted),
        };
        let mut lines = wrapped(c, name, f, end - left, 2);
        lines.retain(|l| !l.trim().is_empty());
        let step = 17.0 * k;
        let first = cy - step * (lines.len() as f32 - 1.0) / 2.0;
        for (n, line) in lines.iter().enumerate() {
            let top = small_top(first + n as f32 * step, f);
            c.text(left, top, line.trim_end(), f, rgb);
        }
    }
}

/// A tile's picture (grey while it is missing), or where it will be.
fn picture(c: &mut paint::Canvas, tile: &Tile, [x0, y0, x1, y1]: [f32; 4], r: f32, k: f32) {
    let (w, h) = ((x1 - x0).round() as u32, (y1 - y0).round() as u32);
    let read = tile.photo.and_then(|i| thumb((i, w, h)));
    match read.filter(|p| !p.is_empty()) {
        Some(p) if tile.done => c.lay(x0, y0, (w, h), &p, r),
        Some(p) => c.lay(x0, y0, (w, h), &greyed(&p, pal().card), r),
        None => {
            c.rounded(x0, y0, x1, y1, r, pal().track);
            if tile.photo.is_none() {
                let f = paint::font(38.0 * k, 700);
                let x = (x0 + x1 - c.width("?", f)) / 2.0;
                let top = small_top((y0 + y1) / 2.0, f);
                c.text(x, top, "?", f, pal().subtle);
            }
        }
    }
}

/// Four pictures, two by two, of which two are not had yet: for what is new.
pub(crate) fn half_found(mut four: paint::Canvas) -> paint::Canvas {
    let (w, h) = (four.w as usize, four.h as usize);
    let grey = greyed(four.words(), pal().page);
    for (i, (to, grey)) in four.words().iter_mut().zip(grey).enumerate() {
        if (i % w < w / 2) != (i / w < h / 2) {
            *to = grey;
        }
    }
    four
}

/// The picture without its colours, on the way to `under`.
fn greyed(px: &[u32], under: paint::Rgb) -> Vec<u32> {
    let to = under.map(u32::from);
    px.iter()
        .map(|p| {
            let [b, g, r, _] = p.to_le_bytes().map(u32::from);
            let l = (r * 77 + g * 150 + b * 29) >> 8;
            let [r, g, b] = to.map(|t| (l * 6 + t * 4) / 10);
            r << 16 | g << 8 | b
        })
        .collect()
}

/// Four names of the first part, for the tour's own small tiles.
pub(crate) fn examples(lang: Lang) -> [String; 4] {
    let things = things_of(&SECTIONS[0]);
    std::array::from_fn(|i| things.get(i).map_or_else(String::new, |t| t.name(lang)))
}

/// A tile's picture: which photo, and how large.
type Key = (usize, u32, u32);

struct Thumbs {
    /// Read, the one asked for longest ago first (empty: it cannot be read).
    ready: Vec<(Key, Arc<Vec<u32>>)>,
    /// To be read, in the order they are on the page.
    wanted: Vec<Key>,
    /// The one being read, and whether somebody reads them.
    reading: Option<Key>,
    busy: bool,
}

static THUMBS: Mutex<Thumbs> = Mutex::new(Thumbs {
    ready: Vec::new(),
    wanted: Vec::new(),
    reading: None,
    busy: false,
});
/// So many stay read (about 130 KB each at 1080 rows).
const KEPT: usize = 90;
/// What is read shows this often while more is to come.
const SHOWS_EVERY: Duration = Duration::from_millis(80);
/// The tests' pictures wait for them.
#[cfg(test)]
pub(crate) static WAITS: AtomicBool = AtomicBool::new(false);

fn thumbs() -> std::sync::MutexGuard<'static, Thumbs> {
    THUMBS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The picture if it is read; else it is asked for.
fn thumb(key: Key) -> Option<Arc<Vec<u32>>> {
    #[cfg(test)]
    if WAITS.load(Ordering::Relaxed) {
        return Some(Arc::new(read(key)));
    }
    let mut t = thumbs();
    if let Some(i) = t.ready.iter().position(|(k, _)| *k == key) {
        // (Looked at just now: it stays the longest.)
        let it = t.ready.remove(i);
        let px = it.1.clone();
        t.ready.push(it);
        return Some(px);
    }
    if t.reading != Some(key) && !t.wanted.contains(&key) {
        t.wanted.push(key);
    }
    None
}

fn read((photo, w, h): Key) -> Vec<u32> {
    map_page::photo_anew(photo)
        .map(|p| p.covering(w as f32 / h.max(1) as f32).resized(w, h))
        .unwrap_or_default()
}

/// What the page just painted asked for is read, in the background.
fn ask() {
    {
        let mut t = thumbs();
        if t.busy || t.wanted.is_empty() {
            return;
        }
        t.busy = true;
    }
    std::thread::spawn(|| {
        let mut shown = Instant::now();
        loop {
            let next = {
                let mut t = thumbs();
                if t.wanted.is_empty() || !board_open_now() {
                    t.wanted.clear();
                    t.busy = false;
                    None
                } else {
                    t.reading = Some(t.wanted.remove(0));
                    t.reading
                }
            };
            let Some(key) = next else {
                break;
            };
            let px = Arc::new(read(key));
            let left = {
                let mut t = thumbs();
                if t.ready.len() >= KEPT {
                    t.ready.remove(0);
                }
                t.ready.push((key, px));
                t.reading = None;
                t.wanted.len()
            };
            if left == 0 || shown.elapsed() >= SHOWS_EVERY {
                shown = Instant::now();
                show_board();
            }
        }
    });
}

/// The player's own photos are others now.
pub(crate) fn own_photos_changed() {
    let own = |key: &Key| photos::place(key.0).is_some();
    let mut t = thumbs();
    t.ready.retain(|(key, _)| !own(key));
    t.wanted.retain(|key| !own(key));
}

/// The pictures go as the page closes.
pub(crate) fn let_go() {
    let mut t = thumbs();
    t.ready = Vec::new();
    t.wanted.clear();
}

/// Where the open card's own spots are on the page, in units: the arrows of
/// its photo, its way to the map and the cross that shuts it.
static SPOTS: Mutex<[Option<[f32; 4]>; 4]> = Mutex::new([None; 4]);

/// The card of a thing, all of the right column.
fn thing_card(
    c: &mut paint::Canvas,
    d: &BoardData,
    thing: Thing,
    photo: usize,
    [x0, y0, x1, y1]: [f32; 4],
    k: f32,
) -> Option<()> {
    let lang = d.config.lang;
    let accent = accent_of(&d.config);
    let mut spots = [None; 4];
    let spot = |r: [f32; 4]| Some(r.map(|v| v / k));
    c.rounded(x0, y0, x1, y1, 11.0 * k, pal().card);
    let m = 18.0 * k;
    let (inner, foot) = (x1 - x0 - 2.0 * m, 58.0 * k);
    // What is said of it is beside its photo on a wide page, else under it:
    // how it does then beside the words, or under them on a narrow one.
    let tall = y1 - y0 - foot;
    let beside = inner >= 1.5 * tall;
    let halves = !beside && inner >= 560.0 * k;
    let photos = thing.photos();
    let pw = if beside { (inner * 0.6).round() } else { inner };
    let most = match (beside, halves) {
        (true, _) => 0.7,
        (_, true) => 0.56,
        _ => 0.42,
    };
    let ph = (pw * 9.0 / 16.0).min(tall * most).round();
    let (px, py) = (x0 + m, y0 + m);
    c.rounded(px, py, px + pw, py + ph, 8.0 * k, pal().track);
    let n = photos.len();
    let photo = photo.min(n.saturating_sub(1));
    if let Some(&i) = photos.get(photo) {
        // (All of it, whatever the room's shape.)
        let w = (ph * 16.0 / 9.0).min(pw).round();
        let left = (px + (pw - w) / 2.0).round();
        map_page::put_photo(c, i, (left, py, left + w, py + ph), 8.0 * k);
        map_page::own_label(c, &d.config, i, (left, py), 1.1 * k);
        if n > 1 {
            let (r, cy) = (17.0 * k, py + ph / 2.0);
            for (at, way) in [(0, -1.0), (1, 1.0)] {
                let cx = if way < 0.0 {
                    px + 12.0 * k + r
                } else {
                    px + pw - 12.0 * k - r
                };
                c.disc(cx, cy, r, DARK);
                let (tip, end) = (cx + way * 4.0 * k, cx - way * 3.0 * k);
                for dy in [-7.0 * k, 7.0 * k] {
                    c.line((end, cy + dy), (tip, cy), 2.6 * k, [0xff; 3]);
                }
                let e = r + 7.0 * k;
                spots[at] = spot([cx - e, cy - e, cx + e, cy + e]);
            }
            let f = paint::font(14.0 * k, 600);
            let text = format!("{} / {n}", photo + 1);
            let wide = c.width(&text, f) + 20.0 * k;
            let (x, cy) = (px + pw - 10.0 * k - wide, py + ph - 22.0 * k);
            c.rounded(x, cy - 12.0 * k, x + wide, cy + 12.0 * k, 12.0 * k, DARK);
            c.text(x + 10.0 * k, small_top(cy, f), &text, f, [0xff; 3]);
        }
    } else {
        let f = paint::font(60.0 * k, 700);
        let x = px + (pw - c.width("?", f)) / 2.0;
        c.text(x, small_top(py + ph / 2.0, f), "?", f, pal().subtle);
    }
    // What it is called and what is said of it.
    let (tx, mut y) = if beside {
        (px + pw + m, py + 4.0 * k)
    } else {
        (px, py + ph + 14.0 * k)
    };
    let (right, words_top) = (x1 - m, y);
    let end = if halves {
        px + (inner * 0.56).round()
    } else {
        right
    };
    // (The cross that shuts it, over the words.)
    let cross = 13.0 * k;
    let (cx, cy) = if beside {
        (right - cross, y0 + m + cross)
    } else {
        (right - cross - 8.0 * k, y0 + m + cross + 8.0 * k)
    };
    c.disc(cx, cy, cross, if beside { pal().track } else { DARK });
    let s = 4.4 * k;
    let rgb = if beside { pal().muted } else { [0xff; 3] };
    c.line((cx - s, cy - s), (cx + s, cy + s), 2.2 * k, rgb);
    c.line((cx - s, cy + s), (cx + s, cy - s), 2.2 * k, rgb);
    let e = cross + 6.0 * k;
    spots[3] = spot([cx - e, cy - e, cx + e, cy + e]);
    let f = paint::font(23.0 * k, 600);
    let step = 29.0 * k;
    let room = end - tx - if beside { 2.0 * cross + 8.0 * k } else { 0.0 };
    for line in wrapped(c, &thing.name(lang), f, room, 3) {
        c.text(
            tx,
            small_top(y + step / 2.0, f),
            line.trim_end(),
            f,
            pal().white,
        );
        y += step;
    }
    let had = AllHad::now().of(thing);
    let f = paint::font(15.0 * k, 400);
    y += 6.0 * k;
    let cy = y + 11.0 * k;
    tick_box(c, (tx, cy), 17.0 * k, k, had.done(), accent);
    let word = match had {
        Had::Own => "@by_you_tag",
        Had::Game => "@done",
        _ => "@album_missing",
    };
    let word = c.fitted(checklist::word(lang, word), f, end - tx - 26.0 * k);
    c.text(tx + 26.0 * k, small_top(cy, f), &word, f, pal().white);
    y += 28.0 * k;
    let below = y1 - foot;
    let step = 20.0 * k;
    let mut say = |c: &mut paint::Canvas, text: &str, most: usize, rgb: paint::Rgb| {
        let fits = ((below - y) / step).floor().max(0.0) as usize;
        if text.is_empty() || fits == 0 {
            return;
        }
        for line in wrapped(c, text, f, end - tx, most.min(fits)) {
            let top = small_top(y + step / 2.0, f);
            c.text(tx, top, line.trim_end(), f, rgb);
            y += step;
        }
        y += 5.0 * k;
    };
    // (Whose photo it is, and how it is sent to somebody.)
    if photos
        .get(photo)
        .is_some_and(|&i| crate::photos::place(i).is_some())
    {
        say(c, checklist::word(lang, "@photo_album"), 3, pal().muted);
    }
    match thing {
        Thing::Place(p) => {
            say(c, &map_page::of_what(lang, p), 2, accent);
            let hint = match map::place_hint(lang, p) {
                "" => map_page::what_is(lang, p, true),
                hint => hint,
            };
            say(c, hint, 10, pal().white);
            let (inside, card) = map::place_inside(lang, p);
            say(c, inside, 2, pal().muted);
            say(c, card, 3, pal().muted);
            say(c, map::place_near(lang, p).as_str(), 2, pal().muted);
        }
        Thing::Met(m) => {
            let d = map::data();
            let kind = d.kinds.iter().find(|k| k.species.contains(&m));
            say(
                c,
                kind.map_or("", |k| map::heat_name(lang, k.key)),
                1,
                accent,
            );
            say(c, &map_page::met_told(lang, m), 8, pal().white);
        }
        Thing::Step(i) => {
            let (about, when) = checklist::step_at(i).about(lang);
            say(c, about, 8, pal().white);
            say(c, when, 3, pal().muted);
        }
    }
    // How it does: under its photo (or its words).
    let (at, wide) = if beside {
        ((px, py + ph + 16.0 * k), pw)
    } else if halves {
        let left = end + 28.0 * k;
        ((left, words_top + 6.0 * k), right - left)
    } else {
        ((px, y + 6.0 * k), inner)
    };
    rated(c, lang, thing, (at, wide, below), (k, accent));
    // The way to the map.
    if thing.on_map() {
        let f = paint::font(16.0 * k, 700);
        let word = checklist::word(lang, "@album_map");
        let glyph = glyphs(d.device, &d.config).confirm.into_iter().next();
        let mut scratch = paint::Canvas::new(1, 1)?;
        let gw = glyph.as_ref().map_or(0.0, |g| {
            super::glyph(&mut scratch, g, -1000.0, -1000.0, k) + 9.0 * k
        });
        let word = c.fitted(word, f, inner - gw - 44.0 * k);
        let wide = c.width(&word, f) + 44.0 * k;
        let cy = y1 - foot / 2.0 - 2.0 * k;
        let h = 19.0 * k;
        c.rounded(right - wide, cy - h, right, cy + h, h, accent);
        c.text(
            right - wide + 22.0 * k,
            small_top(cy, f),
            &word,
            f,
            crate::gui::on(accent),
        );
        if let Some(g) = &glyph {
            let lit = d.pressed == Some(Press::Confirm);
            pressed_glyph(c, g, right - wide - gw, cy, k, lit);
        }
        spots[2] = spot([right - wide - gw, cy - h, right, cy + h]);
    }
    *SPOTS.lock().unwrap_or_else(PoisonError::into_inner) = spots;
    Some(())
}

const DARK: paint::Rgb = [0x16, 0x1c, 0x22];

/// The bars of how a vehicle or a weapon does, from `(x, y)`, no further
/// than `bottom`: one under the other if they fit, else in two columns.
fn rated(
    c: &mut paint::Canvas,
    lang: Lang,
    thing: Thing,
    ((x, y), wide, bottom): (Span, f32, f32),
    (k, accent): (f32, paint::Rgb),
) {
    let d = map::data();
    let perf = match thing {
        Thing::Place(p) => d.places[p].steps().find_map(map::perf),
        Thing::Met(m) => map::perf(d.species[m].key),
        Thing::Step(i) => map::perf(&checklist::step_at(i).tick_key()),
    };
    let Some(perf) = perf else {
        return;
    };
    let (bars, more) = map_page::perf_rows(lang, perf);
    let (gap, pitch) = (24.0 * k, 34.0 * k);
    let one = y + (bars.len() + more.len()) as f32 * pitch <= bottom && wide < 460.0 * k;
    let (cols, col) = if one {
        (1, wide)
    } else {
        (2, (wide - gap) / 2.0)
    };
    let f = paint::font(14.0 * k, 400);
    let bold = paint::font(14.0 * k, 700);
    let rated = bars.into_iter().map(|(w, v)| {
        let told = super::stats_page::decimal(lang, v);
        (w, told, Some(v / 10.0))
    });
    let all = rated.chain(more.into_iter().map(|(w, v)| (w, v, None)));
    for (i, (word, told, part)) in all.enumerate() {
        let x = x + (i % cols) as f32 * (col + gap);
        let y = y + (i / cols) as f32 * pitch;
        if y + pitch > bottom {
            break;
        }
        let cy = y + 9.0 * k;
        let right = x + col;
        c.text_right(right, small_top(cy, bold), &told, bold, pal().white);
        let room = col - c.width(&told, bold) - 8.0 * k;
        let word = c.fitted(checklist::word(lang, word), f, room);
        c.text(x, small_top(cy, f), &word, f, pal().muted);
        if let Some(part) = part {
            super::progress_bar(c, (x, right), y + 21.0 * k, k, part, accent);
        }
    }
}

/// The part chosen in the left column shows in the right one.
pub(super) fn show_section(b: &mut Board, key: &'static str) {
    if b.deep || key == b.album.section {
        return;
    }
    b.album.section = key;
    b.album.col = 0;
    let bw = b.layout().bw;
    b.other.items = rows(super::config().lang, &b.search, key, bw);
    b.other.selected = 0;
    b.other.scroll = 0.0;
}

/// Left or right among the tiles: false when it did nothing.
pub(super) fn sideways(b: &mut Board, more: bool, again: bool) -> bool {
    if !b.deep {
        let there = matches!(b.items.get(b.selected), Some(Item::AlbumSection(_)));
        let tiles = matches!(b.other.items.first(), Some(Item::Tiles(_)));
        if more && !again && there && tiles {
            b.go_in();
            return true;
        }
        return false;
    }
    let Some(Item::Tiles(row)) = b.items.get(b.selected) else {
        return !more && !again && b.surface();
    };
    let at = b.album.col.min(row.tiles.len() - 1);
    if more {
        if at + 1 >= row.tiles.len() {
            return false;
        }
        b.album.col = at + 1;
    } else if at > 0 {
        b.album.col = at - 1;
    } else {
        // (Held, it stops at the first one.)
        return !again && b.surface();
    }
    true
}

/// The card of the tile chosen opens.
pub(super) fn open(b: &mut Board) -> bool {
    let Some(Item::Tiles(row)) = b.items.get(b.selected) else {
        return false;
    };
    b.album.open = row.at(b.album.col).map(|t| (t.thing, 0));
    b.album.open.is_some()
}

/// To the tile before or after the one whose card is open.
fn beside(b: &mut Board, on: bool) {
    let Some(Item::Tiles(row)) = b.items.get(b.selected) else {
        return;
    };
    let at = b.album.col.min(row.tiles.len() - 1);
    if on && at + 1 < row.tiles.len() {
        b.album.col = at + 1;
    } else if !on && at > 0 {
        b.album.col = at - 1;
    } else {
        let was = b.selected;
        if !b.step(on) || b.selected == was {
            return;
        }
        let n = match b.items.get(b.selected) {
            Some(Item::Tiles(row)) => row.tiles.len(),
            _ => 1,
        };
        b.album.col = if on { 0 } else { n - 1 };
    }
    b.settle(true);
    open(b);
}

/// The photo before or after it in the open card.
fn turn(b: &mut Board, on: bool) -> bool {
    let Some((thing, photo)) = b.album.open else {
        return false;
    };
    let n = thing.photos().len();
    if n < 2 {
        return false;
    }
    b.album.open = Some((thing, map::turned(photo.min(n - 1), n, on)));
    true
}

/// The open card's thing on the map: the map's tab at its place, or the
/// checklist's line with where it is met.
fn to_map(b: &mut Board) {
    let Some((thing, _)) = b.album.open.filter(|o| o.0.on_map()) else {
        return;
    };
    b.album.open = None;
    b.search.clear();
    b.focus = false;
    let d = map::data();
    let place = match thing {
        Thing::Place(p) => Some(p),
        // (A weapon: the nearest shop that sells it.)
        Thing::Met(m) if d.species[m].what == map::WEAPONS => {
            let me = map::me().map_or((0.0, 0.0), |me| (me.x, me.y));
            let far = |p: &usize| (d.places[*p].x - me.0).hypot(d.places[*p].y - me.1);
            let shops = map::sold_at(d.species[m].key);
            (shops.into_iter()).min_by(|a, b| far(a).total_cmp(&far(b)))
        }
        Thing::Met(_) | Thing::Step(_) => None,
    };
    if let Some(place) = place {
        b.narrow(Filter::Map);
        b.size_map();
        map::show(place);
    } else if let Thing::Met(m) = thing {
        map::unfold_kind(m);
        b.line = d.species[m].what;
        b.narrow(Filter::Checklist);
        b.go_in();
        let is =
            |i: &Item| matches!(i, Item::Map(map::Row::Species { species, .. }) if *species == m);
        b.selected = b.items.iter().position(is).unwrap_or(b.selected);
        b.settle(true);
        b.follow();
    }
}

/// The actions held while a thing's card is open. False: they are the
/// page's (another tab, the gear, the search), and the card is shut.
pub(super) fn input(b: &mut Board, acts: u32, pressed: u32) -> bool {
    const OWN: u32 = NAV_BACK | NAV_CONFIRM | NAV_UP | NAV_DOWN | NAV_LEFT | NAV_RIGHT;
    if pressed & !OWN != 0 {
        b.album.open = None;
        return false;
    }
    for (bit, what) in [
        (NAV_BACK, Press::Back),
        (NAV_CONFIRM, Press::Confirm),
        (NAV_UP, Press::Up),
        (NAV_DOWN, Press::Down),
        (NAV_LEFT, Press::Left),
        (NAV_RIGHT, Press::Right),
    ] {
        if acts & bit != 0 {
            press(b, what);
        }
    }
    if pressed & NAV_BACK != 0 {
        b.album.open = None;
    } else if pressed & NAV_CONFIRM != 0 {
        to_map(b);
    } else if acts & (NAV_UP | NAV_DOWN) != 0 {
        beside(b, acts & NAV_DOWN != 0);
    } else if pressed & (NAV_LEFT | NAV_RIGHT) != 0 {
        turn(b, pressed & NAV_RIGHT != 0);
    }
    true
}

/// Which tile of a row is at `x` (from the column's left, in units).
pub(super) fn tile_at(row: &Tiles, wide: f32, x: f32) -> Option<usize> {
    let pitch = (wide + BETWEEN) / row.cols as f32;
    let i = (x / pitch).floor();
    let on = i >= 0.0 && x - i * pitch <= pitch - BETWEEN;
    Some(i as usize).filter(|&i| on && i < row.tiles.len())
}

/// The mouse at `(x, y)` while a thing's card is open; whether the page is
/// to be shown again.
pub(super) fn pointer(b: &mut Board, x: f32, y: f32, click: bool) -> bool {
    if !click {
        return false;
    }
    let spots = *SPOTS.lock().unwrap_or_else(PoisonError::into_inner);
    let on = |r: &Option<[f32; 4]>| {
        r.is_some_and(|r| (r[0]..r[2]).contains(&x) && (r[1]..r[3]).contains(&y))
    };
    let [back, next, map, cross] = spots;
    if on(&cross) {
        b.album.open = None;
    } else if on(&back) || on(&next) {
        turn(b, on(&next));
    } else if on(&map) {
        to_map(b);
    } else if x < checklist_page::spans(b.layout().bw).1.0 {
        // The parts beside it: the card gives way to what is clicked.
        b.album.open = None;
        return checklist_page::pointer(b, x, y, click) || true;
    } else {
        return false;
    }
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each part has things, none of them twice, and all that the
    /// checklist's vehicles and weapons lines have.
    #[test]
    fn every_part_has_its_things() {
        let d = map::data();
        for s in &SECTIONS {
            let all = things_of(s);
            assert!(!all.is_empty(), "{}", s.key);
            for (i, t) in all.iter().enumerate() {
                assert!(!all[..i].contains(t), "{}: {t:?}", s.key);
                assert!(!t.name(Lang::En).is_empty(), "{}: {t:?}", s.key);
                // It can be had: the game tells of it, or it can be ticked.
                if let Thing::Place(p) = *t {
                    let (p, l) = (&d.places[p], &d.layers[d.places[p].layer]);
                    let told = !p.step.is_empty() || !p.game.is_empty();
                    assert!(told || l.ticks || l.each || l.sets, "{}: {}", s.key, p.key);
                }
            }
            for lang in Lang::ALL {
                assert!(!section_name(lang, s).is_empty(), "{lang:?} {}", s.key);
            }
        }
        for key in ["standout", "variants"] {
            let s = SECTIONS.iter().find(|s| s.key == key).unwrap();
            let all = things_of(s);
            for step in checklist::steps_for_tests(key) {
                let step = step.key_for_tests();
                let there = all.iter().any(|t| match t {
                    Thing::Place(p) => d.places[*p].steps().any(|s| s == step),
                    Thing::Met(_) => false,
                    Thing::Step(i) => checklist::step_at(*i).tick_key() == step,
                });
                assert!(there, "{step}");
            }
        }
    }

    /// The table of the best photos has only places that are there, and
    /// photos they have.
    #[test]
    fn the_best_photos_are_there() {
        let d = map::data();
        let mut n = 0;
        for line in include_str!("map/album.txt").lines() {
            let Some((key, _)) = line.split_once('|').filter(|_| !line.starts_with('#')) else {
                continue;
            };
            let place = d.places.iter().position(|p| p.key == key);
            assert!(place.and_then(face).is_some(), "{line}");
            n += 1;
        }
        assert!(n > 300, "{n}");
    }

    #[test]
    fn the_tiles_fill_the_column() {
        for wide in [200.0, 460.0, 758.0, 1200.0, 2400.0] {
            let (n, one) = columns(wide);
            assert!(n >= 1 && (n as f32 * (one + BETWEEN) - BETWEEN - wide).abs() < 0.1);
        }
        let row = Tiles {
            tiles: vec![
                Tile {
                    thing: Thing::Place(0),
                    done: false,
                    name: String::new(),
                    photo: None,
                };
                2
            ],
            cols: 3,
            high: 100.0,
        };
        assert_eq!(tile_at(&row, 320.0, 5.0), Some(0));
        assert_eq!(tile_at(&row, 320.0, 105.0), None);
        assert_eq!(tile_at(&row, 320.0, 115.0), Some(1));
        assert_eq!(tile_at(&row, 320.0, 230.0), None);
        assert_eq!(tile_at(&row, 320.0, -3.0), None);
    }

    /// Whole percent, 100 only when nothing is missing.
    #[test]
    fn a_percent_is_never_too_much() {
        assert_eq!(percent(0, 0), 0);
        assert_eq!(percent(285, 286), 99);
        assert_eq!(percent(286, 286), 100);
    }
}
