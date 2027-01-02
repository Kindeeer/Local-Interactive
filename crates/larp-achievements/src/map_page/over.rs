//! The places on the game's own map: the same pins as on the page's, put
//! where the game's map has their places as it is moved, turned and tilted.
//! Those of the kinds the game marks itself are left to it (`map::over`).

use std::collections::HashSet;
use std::time::{Duration, Instant};

use super::beside::{
    FilterFor, Slab, card_about, card_place, filter_for, filter_picture, filter_place, filter_put,
    shared,
};
use super::details::{
    Painted, TALL, darker, details_card, details_open, details_put, details_wide, list_card,
    list_put, painted_card, painted_of, points_at,
};
use super::*;
use crate::config;

/// How the game's open map shows, for one of its frames.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GameMap {
    /// From a place of the world (x, y, height, 1) to the map's pixels.
    to: [f32; 16],
    /// What is in its middle, and how large it is in those pixels.
    middle: [f32; 3],
    size: (f32, f32),
    /// Where it is pointed at (its cross, or the mouse), 0 to 1.
    pointer: (f32, f32),
    /// The game points at a sign of its own: its card about that shows.
    pub on_its_sign: bool,
    /// Whether the strip on its left is opened to its lists.
    pub strip_open: bool,
    /// That sign is one of ours, of this place.
    pub of_ours: Option<usize>,
    /// It is the game's own, for this place of ours.
    pub of_theirs: Option<usize>,
}

/// `a`, then `b` (rows by columns, as the game keeps them).
fn then(a: &[f32; 16], b: &[f32; 16]) -> [f32; 16] {
    std::array::from_fn(|i| (0..4).map(|j| a[i / 4 * 4 + j] * b[j * 4 + i % 4]).sum())
}

impl GameMap {
    /// Of the four steps the game draws it by, one after the other, and how
    /// large it says it is; None where these are not a map's: what is in its
    /// middle has to be there.
    ///
    /// On a screen wider than 16:9 (or less wide) the last step is of
    /// another size than the one told: it is drawn by that step and then
    /// stretched to the size told, and so is what is had of it here.
    pub fn new(
        steps: &[[f32; 16]; 4],
        middle: [f32; 3],
        size: (f32, f32),
        pointer: (f32, f32),
    ) -> Option<GameMap> {
        let mut to = then(&then(&then(&steps[0], &steps[1]), &steps[2]), &steps[3]);
        let drawn = (steps[3][0] * 2.0, steps[3][5] * -2.0);
        let sane = |v: f32| (100.0..=16_384.0).contains(&v);
        if ![size.0, size.1, drawn.0, drawn.1].into_iter().all(sane) {
            return None;
        }
        for row in to.as_chunks_mut::<4>().0 {
            row[0] *= size.0 / drawn.0;
            row[1] *= size.1 / drawn.1;
        }
        if !to.iter().all(|v| v.is_finite()) {
            return None;
        }
        let on = |v: f32, of: f32| if v.is_finite() { v / of } else { 0.5 };
        let map = GameMap {
            to,
            middle,
            size,
            pointer: (on(pointer.0, drawn.0), on(pointer.1, drawn.1)),
            on_its_sign: false,
            strip_open: false,
            of_ours: None,
            of_theirs: None,
        };
        let (x, y) = map.at(middle)?;
        ((x - 0.5).abs() < 0.01 && (y - 0.5).abs() < 0.01).then_some(map)
    }

    /// As [`Self::new`], of the minimap: the player is in it, not in its
    /// middle.
    pub fn radar(steps: &[[f32; 16]; 4], player: [f32; 3], size: (f32, f32)) -> Option<GameMap> {
        let map = GameMap {
            to: then(&then(&then(&steps[0], &steps[1]), &steps[2]), &steps[3]),
            middle: player,
            size,
            pointer: (0.5, 0.5),
            on_its_sign: false,
            strip_open: false,
            of_ours: None,
            of_theirs: None,
        };
        let sane = |v: f32| (100.0..=16_384.0).contains(&v);
        if !map.to.iter().all(|v| v.is_finite()) || !sane(size.0) || !sane(size.1) {
            return None;
        }
        let (x, y) = map.at(player)?;
        ((0.0..1.0).contains(&x) && (0.0..1.0).contains(&y)).then_some(map)
    }

    /// Of the minimap: whether the game looks from near the player (`from`).
    /// From high up, as a save is loaded, it has the minimap by its own word
    /// but does not show it.
    pub fn seen_from_near(&self, from: &crate::Here) -> bool {
        const FAR: f32 = 150.0;
        let [x, y, z] = self.middle;
        let z = z / super::mini::FLAT;
        (from.x - x).hypot(from.y - y).hypot(from.z - z) < FAR
    }

    pub(super) fn middle(&self) -> [f32; 3] {
        self.middle
    }

    pub(super) fn size(&self) -> (f32, f32) {
        self.size
    }

    /// Where a place is on it, in its pixels.
    pub(super) fn pixel(&self, place: [f32; 3]) -> Option<(f32, f32)> {
        let (x, y) = self.at(place)?;
        Some((x * self.size.0, y * self.size.1))
    }

    /// Its ground, `z` high, on a picture that has `by` pixels for each of
    /// its own from `from` on.
    pub(super) fn ground(&self, z: f32, by: (f32, f32), from: (f32, f32)) -> rounds::Ground {
        rounds::Ground::tilted(&self.to, z, by, from)
    }

    /// Where a place is on it, 0 to 1 of its width and height (beyond that
    /// it does not show); None: behind who looks.
    fn at(&self, [x, y, z]: [f32; 3]) -> Option<(f32, f32)> {
        let t = &self.to;
        let on = |i: usize| x * t[i] + y * t[4 + i] + z * t[8 + i] + t[12 + i];
        let w = on(3);
        (w > 1e-3).then(|| (on(0) / w / self.size.0, on(1) / w / self.size.1))
    }

    /// Between this one and `next`, `t` of the way.
    #[must_use]
    pub fn between(&self, next: &GameMap, t: f32) -> GameMap {
        let mix = |a: f32, b: f32| a + (b - a) * t;
        GameMap {
            to: std::array::from_fn(|i| mix(self.to[i], next.to[i])),
            middle: std::array::from_fn(|i| mix(self.middle[i], next.middle[i])),
            size: next.size,
            pointer: next.pointer,
            on_its_sign: next.on_its_sign,
            strip_open: next.strip_open,
            of_ours: next.of_ours,
            of_theirs: next.of_theirs,
        }
    }

    /// Whether it is pointed at by its cross, which stays in its middle (the
    /// mouse goes about).
    pub fn by_cross(&self) -> bool {
        (self.pointer.0 - 0.5).abs() < 0.004 && (self.pointer.1 - 0.5).abs() < 0.004
    }

    /// It shows as `was` did, to less than a unit: it stands (once moved it
    /// creeps on by next to nothing for a second).
    pub fn stands_as(&self, was: &GameMap) -> bool {
        let [x, y, z] = was.middle;
        [[x, y, z], [x + 100.0, y, z], [x, y + 100.0, z]]
            .into_iter()
            .all(|p| {
                (self.at(p).zip(was.at(p)))
                    .is_some_and(|(a, b)| (a.0 - b.0).abs().max((a.1 - b.1).abs()) < 0.0007)
            })
    }

    /// Where in the world its middle has to go for what shows at `at` (0 to
    /// 1) to be in the middle.
    fn centred(&self, at: (f32, f32)) -> Option<(f32, f32)> {
        let [x, y, z] = self.middle;
        let far = 10.0;
        let (o, e, n) = (
            self.at([x, y, z])?,
            self.at([x + far, y, z])?,
            self.at([x, y + far, z])?,
        );
        let (ax, ay) = ((e.0 - o.0) / far, (e.1 - o.1) / far);
        let (bx, by) = ((n.0 - o.0) / far, (n.1 - o.1) / far);
        let (dx, dy) = (at.0 - o.0, at.1 - o.1);
        let area = ax * by - ay * bx;
        let to = (
            x + (dx * by - dy * bx) / area,
            y + (dy * ax - dx * ay) / area,
        );
        (to.0.is_finite() && to.1.is_finite()).then_some(to)
    }

    /// Metres a unit (1080 of them its height, on a screen less wide than
    /// 16:9 1920 its width) across its middle.
    pub(super) fn metres(&self) -> f32 {
        let [x, y, z] = self.middle;
        let far = 50.0;
        let across = (self.at([x - far, y, z]).zip(self.at([x + far, y, z])))
            .map_or(0.0, |(a, b)| {
                (b.0 - a.0).hypot((b.1 - a.1) * self.size.1 / self.size.0)
            });
        let units = across * (self.size.0 * 1080.0 / self.size.1).max(1920.0)
            / crate::sizes::sizes().interface;
        (2.0 * far / units.max(1e-3)).clamp(0.02, 200.0)
    }
}

/// The pins' size, in units: as large as the game's own signs, which stay so
/// however near its map is.
pub(super) const RADIUS: f32 = 14.2;

/// How much farther apart than on the page's map pins are to be for each to
/// show, at so many metres a unit and the pins so large: from afar the
/// game's map is to be seen between them.
fn apart(m: f32, large: f32) -> f32 {
    (1.0 + 0.7 * (m / 0.8).max(1.0).log2()).min(3.1) * large
}

/// Farther than this, in metres a unit, the services do not show.
const SERVICES: f32 = 2.6;

/// The game's own sign of a place stands on it: so far to each side and up,
/// in units (at its usual size).
const SIGN: (f32, f32) = (15.0, 40.0);

/// Where a pin of radius `r` goes, for none of the game's signs (each
/// standing on one of `signs`) to be under it: below the sign.
fn clear_of((x, y): (f32, f32), r: f32, signs: &[(f32, f32)], k: f32) -> (f32, f32) {
    let covers = |s: &&(f32, f32)| {
        (x - s.0).abs() < r + SIGN.0 * k && y > s.1 - SIGN.1 * k - r && y < s.1 + r + 2.0 * k
    };
    // (Of several, the lowest.)
    (signs.iter().filter(covers))
        .max_by(|a, b| a.1.total_cmp(&b.1))
        .map_or((x, y), |s| (x, s.1 + r + 2.0 * k))
}

/// The game's card about the sign pointed at: beside the pointer, from so
/// far to so far at its right, and as far up as down (the tallest), in units.
/// Too near the right edge it is at the left.
const ITS_CARD: (f32, f32, f32) = (58.0, 622.0, 330.0);

/// Whether a pin at `(x, y)` would be over that card, the pointer at `p` and
/// the game's texts `text` large.
fn over_its_card((x, y): (f32, f32), p: (f32, f32), wide: f32, text: f32) -> bool {
    let (from, to, high) = (ITS_CARD.0, ITS_CARD.1 * text, ITS_CARD.2 * text);
    let right = p.0 + to <= wide;
    let beside = if right { x - p.0 } else { p.0 - x };
    (from..to).contains(&beside) && (y - p.1).abs() < high
}

/// Where that card may be, the pointer at `p`: at its right, and at its left
/// where the longest has no room there. Of a sign of `ours` it is a name
/// alone.
fn its_card(p: (f32, f32), wide: f32, text: f32, ours: Option<usize>) -> [[f32; 4]; 2] {
    let (from, to) = (ITS_CARD.0, ITS_CARD.1 * text);
    let high = if ours.is_some() { 34.0 } else { ITS_CARD.2 } * text;
    let (top, bottom) = (p.1 - high, p.1 + high);
    let right = [p.0 + from, top, p.0 + to, bottom];
    let left = [p.0 - to, top, p.0 - from, bottom];
    if p.0 + to <= wide {
        [right, right]
    } else {
        [right, left]
    }
}

/// A pin near the pointer: its place, how far from it in units, and where in
/// the world the map's middle has to go for the pin to be there.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Close {
    pub place: usize,
    pub far: f32,
    pub to: (f32, f32),
}

/// So near the cross is drawn to a pin, in units, at so many metres a unit:
/// farther where the map is close, and its pins far from each other.
fn drawn_from(m: f32) -> f32 {
    70.0 * (0.55 / m).sqrt().clamp(1.0, 1.7)
}

/// The places, and which of them stand for others.
#[derive(Default)]
pub(super) struct Found {
    /// The places, and what they were found for: the layers and the
    /// checklist's changes.
    pub(super) lists: map::Lists,
    of: Option<map::Over>,
    /// The places the game has a sign for, and which of these it is that show
    /// by that alone.
    theirs: Arc<HashSet<usize>>,
    beneath: Vec<usize>,
    /// Which stand for which, at so many metres a unit.
    pub(super) bunches: (f32, Vec<map::Bunch>),
    /// How large the pins were then, in percent.
    size: u8,
}

impl Found {
    /// Finds them, the pins `apart` as far as on the page's map at `m`
    /// metres a unit; those done are hidden where chosen so, or `only`
    /// those not done are asked for. The checklist's changes they are of.
    pub(super) fn look(&mut self, m: f32, apart: f32, only: bool) -> u64 {
        let mut now = map::over_for();
        let changes = now.2;
        now.1 |= only;
        if self.of.as_ref() != Some(&now) {
            self.lists = map::over(&now.0, now.1, &now.3);
            self.of = Some(now);
            self.bunches = (0.0, Vec::new());
        }
        let theirs = map::theirs::now();
        if !Arc::ptr_eq(&theirs, &self.theirs) {
            self.theirs = theirs;
            self.bunches = (0.0, Vec::new());
        }
        let size = config().icon_size;
        if self.bunches.0 != m || self.size != size {
            self.size = size;
            let mut lists = self.lists.clone();
            lists
                .pins
                .retain(|p| m <= SERVICES || !Style::of(p.0).service);
            let gives_way =
                |p: &(usize, bool)| map::theirs::gives_way(&self.theirs, &self.lists, p);
            self.beneath = (lists.pins.iter())
                .filter(|p| gives_way(p))
                .map(|p| p.0)
                .collect();
            lists.pins.retain(|p| !gives_way(p));
            self.bunches = (m, map::bunches(&lists, m * apart));
        }
        changes
    }

    /// The same for the open map; also how many metres a unit it was for.
    pub(super) fn look_on(&mut self, map: &GameMap) -> (f32, u64) {
        // (In steps, for the same ones to stay together as it is zoomed.)
        let m = 2f32.powf((map.metres().log2() * 3.0).round() / 3.0);
        if map::over_hidden() {
            *self = Found::default();
            return (m, checklist::changes());
        }
        let large = crate::sizes::sizes().on_the_map();
        (m, self.look(m, apart(m, large), false))
    }

    pub(super) fn looks_of(&self, on: &map::circles::Circles, g: &map::Bunch) -> Looks {
        let style = Style::of(g.place);
        let cooling = self.lists.cooling.contains(&g.place);
        let done = g.done && !style.service && !cooling;
        Looks::Sign {
            icon: map::data().places[g.place].icon,
            style,
            done,
            robbed: !done && !cooling && self.lists.robbed.contains(&g.place),
            cooling,
            chosen: true,
            marks: marks(&self.lists, on, g.place),
        }
    }
}

/// What the details were painted of, their card, and its arrows.
type Large = ((u32, u64, Painted), Slab, Has);

/// What can be pressed on it: the arrows of its photo, or the rows of the
/// list.
enum Has {
    Arrows([Option<[f32; 4]>; 2]),
    Rows(Vec<[f32; 4]>),
}

/// The pins as last put on it.
#[derive(Default)]
pub struct OverMap {
    /// Keep pins at their projected positions even beside the game's signs.
    anchored: bool,
    /// Positions used by the host's markers for snapping and navigation.
    native_places: Vec<(usize, [f32; 3])>,
    /// Places whose custom icon is already drawn by the game.
    native_icons: Vec<usize>,
    /// The native icon kept as the game's destination.
    native_destination: Option<usize>,
    /// Those the cross may be drawn to, the nearest first.
    close: Vec<Close>,
    found: Found,
    /// The place under the pointer, and since when.
    under: Option<(usize, Instant)>,
    /// The card about one, and what it was painted of (its size, the
    /// checklist's changes).
    card: Option<((usize, u32, u64, Painted), Slab)>,
    /// A place's details, their arrows, and what they were painted of.
    details: Option<Large>,
    /// The filter (or how to open it), and what it was painted of.
    filter: Option<(FilterFor, Slab, (i32, i32))>,
    /// How far the kinds on it are, and what that was painted of.
    panel: Option<(super::panel::PanelFor, Option<Slab>)>,
    /// What was painted, to be cleared: left, top, right, bottom.
    painted: Vec<(i32, i32, i32, i32)>,
}

/// Where the game's own things are over its map, its texts `text` large, in
/// units from the left and from the top of a screen `wide` by `high`: no pin
/// goes there.
fn taken(at: (f32, f32), whole: (f32, f32), text: f32, strip_open: bool) -> bool {
    taken_by(whole, text, strip_open)
        .iter()
        .any(|r| holds(r, at))
}

/// How far from the left the opened strip goes, as high as the screen.
fn strip_wide(text: f32) -> f32 {
    546.0 * text.max(1.0)
}

/// The same as what they take: left, top, right, bottom.
fn taken_by((wide, high): (f32, f32), text: f32, strip_open: bool) -> [[f32; 4]; 5] {
    let [buttons, money] = words_at((wide, high), text);
    [
        [f32::MIN, f32::MIN, f32::MAX, 104.0],
        if strip_open {
            [f32::MIN, f32::MIN, strip_wide(text), f32::MAX]
        } else {
            [f32::MIN, f32::MIN, 108.0, 636.0]
        },
        buttons,
        money,
        // (The street's name, from afar.)
        [f32::MIN, high - 80.0 * text, 345.0, f32::MAX],
    ]
}

fn holds(&[x0, y0, x1, y1]: &[f32; 4], (x, y): (f32, f32)) -> bool {
    (x0..x1).contains(&x) && (y0..y1).contains(&y)
}

/// Where it has words with nothing under them, its buttons and the money:
/// they cannot be read over an icon, whoever draws that.
fn of_words(at: (f32, f32), whole: (f32, f32), text: f32) -> bool {
    words_at(whole, text).iter().any(|r| holds(r, at))
}

/// Where those are: left, top, right, bottom.
fn words_at((wide, high): (f32, f32), text: f32) -> [[f32; 4]; 2] {
    // (Its buttons grow by nearly as much.)
    let grown = 1.0 + (text - 1.0) * 0.85;
    let right = |by: f32| wide - by * grown;
    [
        [right(400.0), high - 290.0 * grown, f32::MAX, f32::MAX],
        [right(290.0), f32::MIN, f32::MAX, 215.0],
    ]
}

/// Whether a place shows under those words on the game's window, so large.
pub(super) fn under_words(
    map: &GameMap,
    (x, y, z): (f32, f32, Option<f32>),
    (w, h): (u32, u32),
) -> bool {
    let k = crate::sizes::unit((w, h));
    let whole = (w as f32 / k, h as f32 / k);
    let at = map.at([x, y, z.unwrap_or(map.middle[2])]);
    at.is_some_and(|(x, y)| {
        of_words(
            (x * whole.0, y * whole.1),
            whole,
            crate::sizes::sizes().text,
        )
    })
}

/// So long the pointer is to be on a pin for its card to show: none flashes
/// as the map is moved over them.
const LOOKED_AT: Duration = Duration::from_millis(110);

impl OverMap {
    /// Paint pins at their projected positions, including beside the game's signs.
    pub fn anchored() -> Self {
        Self {
            anchored: true,
            ..Self::default()
        }
    }

    /// Align the overlay icons with the markers used for navigation.
    pub fn set_native_places(&mut self, places: &[(usize, [f32; 3])]) {
        self.native_places.clear();
        self.native_places.extend_from_slice(places);
    }

    /// Keep cards and actions on these points while the game draws their icons.
    pub fn set_native_icons(&mut self, places: &[(usize, [f32; 3])], destination: Option<usize>) {
        self.set_native_places(places);
        self.native_icons.clear();
        self.native_icons
            .extend(places.iter().map(|&(place, _)| place));
        self.native_destination = destination;
    }

    /// Whether it is to be drawn again soon though nothing moved: a card is
    /// about to show.
    pub fn waits(&self) -> bool {
        let shows = self.card.as_ref().map(|c| c.0.0);
        self.details.is_none() && self.under.is_some_and(|u| shows != Some(u.0))
    }

    /// The pins near the cross as last put there, the nearest first.
    pub fn close(&self) -> &[Close] {
        &self.close
    }

    /// Puts the pins on `px` (`w` by `h`, premultiplied, clear where nothing
    /// is), as `map` shows; those of the last time go. How many there are.
    /// `by_the_game`: it draws the signs itself, and only what stands beside
    /// them is put there.
    pub fn draw(
        &mut self,
        map: &GameMap,
        px: &mut [u32],
        (w, h): (u32, u32),
        by_the_game: bool,
    ) -> usize {
        self.clear(px, (w, h));
        let sizes = crate::sizes::sizes();
        let large = sizes.on_the_map();
        let (m, now_changes) = self.found.look_on(map);
        let data = map::data();
        let accent = accent_of(config());
        let k = crate::sizes::unit((w, h));
        let own = config().icons();
        let r = (RADIUS * large * own * k * 4.0).round() / 4.0;
        // (Its texts, and ours beside them.)
        let kt = k * sizes.text;
        let (wf, hf) = (w as f32, h as f32);
        let whole = (wf / k, hf / k);
        let on = map::circles::circles();
        let mut shown: Vec<(&map::Bunch, (f32, f32))> = (self.found.bunches.1.iter())
            .filter_map(|g| {
                let position = self
                    .native_places
                    .iter()
                    .find(|(id, _)| *id == g.place)
                    .map_or_else(
                        || {
                            let (x, y, z) = on.on_the_ground(g.place);
                            [x, y, z.unwrap_or(map.middle[2])]
                        },
                        |&(_, at)| at,
                    );
                let (x, y) = map.at(position)?;
                let at = (x * wf, y * hf);
                let inside = (0.0..wf).contains(&at.0) && (0.0..hf).contains(&at.1);
                (inside && !taken((at.0 / k, at.1 / k), whole, sizes.text, map.strip_open))
                    .then_some((g, at))
            })
            .collect();
        // (From afar the game shows few of its own.)
        if m <= SERVICES && !by_the_game && !self.anchored {
            let signs: Vec<(f32, f32)> = (map::games_places().iter())
                .filter_map(|&p| {
                    let p = &data.places[p];
                    let (x, y) = map.at([p.x, p.y, p.z.map_or(map.middle[2], |z| z as f32)])?;
                    let inside = (-0.02..1.02).contains(&x) && (-0.02..1.06).contains(&y);
                    inside.then_some((x * wf, y * hf))
                })
                .collect();
            for (_, at) in &mut shown {
                *at = clear_of(*at, r, &signs, k * large);
            }
            // (Moved so, one may be where another of the game's things is.)
            shown.retain(|(_, at)| !taken((at.0 / k, at.1 / k), whole, sizes.text, map.strip_open));
        }
        let c = config();
        let (px0, py0) = (map.pointer.0 * wf, map.pointer.1 * hf);
        let far = |at: &(f32, f32)| (at.0 - px0).hypot(at.1 - py0);
        let snapped = self
            .native_places
            .iter()
            .filter(|_| map.on_its_sign && map.of_ours.is_none() && map.of_theirs.is_none())
            .filter_map(|&(place, position)| {
                let (x, y) = map.at(position)?;
                let at = (x * wf, y * hf);
                let distance = far(&at);
                (distance <= r).then_some((place, at, distance))
            })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let game_card = map.on_its_sign && snapped.is_none();
        if game_card && !by_the_game {
            let units = |at: (f32, f32)| (at.0 / k, at.1 / k);
            shown.retain(|(_, at)| {
                !over_its_card(units(*at), units((px0, py0)), wf / k, sizes.text)
            });
        }
        self.close = (shown.iter())
            .filter(|(_, at)| far(at) < drawn_from(m) * k)
            .filter_map(|(g, at)| {
                let to = map.centred((at.0 / wf, at.1 / hf))?;
                let (place, far) = (g.place, far(at) / k);
                Some(Close { place, far, to })
            })
            .collect();
        self.close.sort_by(|a, b| a.far.total_cmp(&b.far));
        let found = &self.found;
        let under = |g: &map::Bunch| g.done || found.lists.cooling.contains(&g.place);
        shown.sort_by(|(a, p), (b, q)| under(b).cmp(&under(a)).then(p.1.total_cmp(&q.1)));
        let mut had: HashMap<Looks, Option<Arc<Pin>>> = HashMap::new();
        let area = (w as i32, h as i32);
        // The circles, whoever draws the signs: under ours, over the game's.
        // (None on the game's own things.)
        let size = map.size;
        let ground = map.ground(map.middle[2], (wf / size.0, hf / size.1), (0.0, 0.0));
        let places = found.lists.pins.iter().map(|p| p.0);
        let line = 1.8 * k;
        if let Some(it) = rounds::rounds(px, area, &ground, (&on, places), (r, line, 1.0)) {
            for [x0, y0, x1, y1] in taken_by(whole, sizes.text, map.strip_open) {
                let to = |v: f32, most: u32| (v * k).round().clamp(0.0, most as f32) as usize;
                let (x0, x1) = (to(x0, w), to(x1, w));
                for y in to(y0, h)..to(y1, h) {
                    px[y * w as usize..][x0..x1.max(x0)].fill(0);
                }
            }
            self.painted.push(it);
        }
        let mut lay = |looks: Looks, r: f32, at: (f32, f32)| {
            if let Some(p) = had.entry(looks).or_insert_with(|| pin(looks, r, k, accent)) {
                self.painted.push(put_clear(px, area, at, p));
            }
        };
        let looks_of = |g: &map::Bunch| found.looks_of(&on, g);
        for (g, (x, y)) in shown.iter().filter(|_| !by_the_game) {
            let looks = looks_of(g);
            if !self.native_icons.contains(&g.place) {
                lay(looks, r, (*x, *y));
                if g.count > 1 {
                    let n = Looks::Count(g.count.min(MOST));
                    lay(n, r * 0.5, (x + r * 0.8, y + r * 0.8));
                }
            } else if (map.of_ours == Some(g.place) || self.native_destination == Some(g.place))
                && !matches!(looks, Looks::Sign { done: true, .. })
            {
                // Keep the focus size for unfinished icons. A completed native
                // icon already contains the check, at its own opacity and offset.
                lay(looks, (r * 1.1 * 4.0).round() / 4.0, (*x, *y));
            }
        }
        // The one pointed at, the nearest: its card. (Of ours the game draws
        // the one it says: of two on one spot that may be the other, or one
        // that is only among others as the map shows now.
        // The same of the game's own, where ours is among those that show.)
        let of_theirs = (map.of_theirs).filter(|p| found.lists.pins.iter().any(|l| l.0 == *p));
        let its = map.of_ours.or(of_theirs).map(|p| {
            let it = shown.iter().find(|s| s.0.place == p);
            it.map_or((p, (px0, py0), 0.0), |(_, at)| (p, *at, far(at)))
        });
        // (Where the game has a sign for it ours is not there, but its card.)
        let beneath = found.beneath.iter().filter_map(|&p| {
            let (x, y, z) = on.on_the_ground(p);
            let (x, y) = map.at([x, y, z.unwrap_or(map.middle[2])])?;
            let at = (x * wf, y * hf);
            Some((p, at, far(&at)))
        });
        let nearest = (shown.iter().map(|(g, at)| (g.place, *at, far(at))))
            .chain(beneath)
            // (Beside a sign of the game's, whose card shows too, only the
            // one right under it.)
            .filter(|u| u.2 < if game_card { 8.0 * k } else { r + 7.0 * k })
            .min_by(|a, b| a.2.total_cmp(&b.2));
        let under = its.or(snapped).or(nearest);
        let count = shown.len();
        self.under = under.map(|u| {
            let was = self.under.filter(|w| w.0 == u.0);
            was.unwrap_or_else(|| (u.0, Instant::now()))
        });
        // (With the largest texts and signs it would not fit the screen.)
        let room = hf / k - 112.0 - crate::filter_up();
        let of = filter_for(kt.min(room * k / super::beside::FILTER_TALL));
        if self.filter.as_ref().is_none_or(|f| f.0 != of) {
            self.filter = filter_picture(c, &of).map(|s| (of, s, (0, 0)));
        }
        let opened = map.strip_open.then(|| strip_wide(sizes.text));
        if let Some((of, s, at)) = &mut self.filter {
            // (It gives way to the game's strip as that opens.)
            let to = filter_place((s.w, s.h), (w, h), of.open, opened);
            filter_put((to.0 - at.0, to.1 - at.1));
            *at = to;
        }
        let filter = self.filter.as_ref().map(|(_, s, at)| (s, *at));
        let on = |s: &Slab, at: (i32, i32)| [at.0, at.1, at.0 + s.w, at.1 + s.h].map(|v| v as f32);
        let mut kept: Vec<[f32; 4]> = (taken_by(whole, sizes.text, map.strip_open).iter())
            .map(|r| r.map(|v| (v * k).clamp(0.0, wf.max(hf))))
            .collect();
        kept.extend(filter.map(|(s, at)| on(s, at)));
        let of = super::panel::over_for(kt);
        if self.panel.as_ref().map(|p| &p.0) != of.as_ref() {
            self.panel = of.map(|of| {
                let s = super::panel::over_picture(c, &of);
                (of, s)
            });
        }
        // (Where the game's opened strip goes nothing of ours is over it.)
        let strip = if map.strip_open {
            strip_wide(sizes.text) * k
        } else {
            0.0
        };
        if let Some((_, Some(s))) = &self.panel {
            let mut at = super::panel::over_place(s, (w, h));
            // (Beside the open filter, where that is as high as it.)
            if let Some((f, to)) = filter.filter(|f| shared(on(f.0, f.1), on(s, at)) > 0.0) {
                at.0 = to.0 + f.w + (12.0 * k) as i32;
            }
            if at.0 as f32 >= strip && at.0 + s.w <= area.0 {
                self.painted.push(s.lay(px, area, at));
                kept.push(on(s, at));
            }
        }
        let looked_at = self.under.filter(|u| u.1.elapsed() >= LOOKED_AT);
        let highlight = under
            .filter(|_| looked_at.is_some() && !by_the_game)
            .and_then(|u| shown.iter().find(|s| s.0.place == u.0))
            .filter(|(g, _)| !self.native_icons.contains(&g.place));
        if let Some((g, at)) = highlight {
            let r = (r * 5.2).round() / 4.0;
            let mut lay = |looks: Looks, r: f32, at: (f32, f32)| {
                if let Some(p) = pin(looks, r, k, accent) {
                    self.painted.push(put_clear(px, area, at, &p));
                }
            };
            lay(looks_of(g), r, *at);
            if g.count > 1 {
                let n = Looks::Count(g.count.min(MOST));
                lay(n, r * 0.4, (at.0 + r * 0.8, at.1 + r * 0.8));
            }
        }
        if let (Some(u), Some(_)) = (under, looked_at) {
            let now = painted_card().on_place(u.0);
            let of = (u.0, kt.to_bits(), now_changes, now);
            if self.card.as_ref().is_none_or(|c| c.0 != of) {
                self.card = card_about(c, &now, u.0, kt).map(|s| (of, s));
            }
            points_at(self.card.as_ref().map(|_| u.0));
            // (Under the details it would show through them.)
            if let Some((_, s)) = self.card.as_ref().filter(|_| !details_open()) {
                if game_card {
                    let its = its_card((px0 / k, py0 / k), wf / k, sizes.text, map.of_ours);
                    kept.extend(its.map(|r| r.map(|v| v * k)));
                }
                let at = card_place(u.1, (s.w as f32, s.h as f32), (wf, hf), &kept, k);
                self.painted.push(s.lay(px, area, at));
            }
        } else {
            points_at(None);
            if self.under.is_none() {
                self.card = None;
            }
        }
        if let Some((s, at)) = filter {
            self.painted.push(s.lay(px, area, at));
        }
        self.show_details(px, area, now_changes, kt);
        count
    }

    /// The details of a place, where they are open, on the rest made darker.
    fn show_details(&mut self, px: &mut [u32], area: (i32, i32), changes: u64, k: f32) {
        let of = painted_of();
        let Some(open) = of.open else {
            self.details = None;
            return;
        };
        let (w, h) = (area.0 as f32, area.1 as f32);
        let wide = details_wide(open.0) + 80.0;
        let k = k.min(h / TALL).min(w / wide);
        let key = (k.to_bits(), changes, of);
        if self.details.as_ref().is_none_or(|d| d.0 != key) {
            self.details = if let Some(at) = of.list {
                let card = list_card(config(), &of, (open.0, at), k);
                card.map(|(s, rows)| (key, s, Has::Rows(rows)))
            } else {
                let card = details_card(config(), &of, open, k);
                card.map(|(s, arrows)| (key, s, Has::Arrows(arrows)))
            };
        }
        let Some((_, s, has)) = &self.details else {
            return;
        };
        darker(px);
        let at = ((area.0 - s.w) / 2, ((area.1 - s.h) / 2).max(0));
        s.lay(px, area, at);
        match has {
            Has::Arrows(arrows) => details_put(at, (s.w, s.h), *arrows),
            Has::Rows(rows) => list_put(at, (s.w, s.h), rows),
        }
        self.painted.push((0, 0, area.0, area.1));
    }

    /// Clears what was put there last; false: nothing was.
    pub fn clear(&mut self, px: &mut [u32], (w, h): (u32, u32)) -> bool {
        let had = !self.painted.is_empty();
        for (x0, y0, x1, y1) in self.painted.drain(..) {
            for y in y0.max(0)..y1.min(h as i32) {
                let row = y as usize * w as usize;
                px[row + x0.max(0) as usize..row + x1.clamp(0, w as i32) as usize].fill(0);
            }
        }
        had
    }
}

/// As [`put`], on what is clear: how opaque it is goes along. Where it is.
fn put_clear(px: &mut [u32], area: (i32, i32), at: (f32, f32), pin: &Pin) -> (i32, i32, i32, i32) {
    put_part(px, area, at, pin, 256)
}

/// `much` of 256 of a premultiplied pixel.
pub(super) fn part(px: u32, much: u32) -> u32 {
    let rb = (((px & 0x00ff_00ff) * much) >> 8) & 0x00ff_00ff;
    let ag = ((px >> 8 & 0x00ff_00ff) * much) & 0xff00_ff00;
    rb | ag
}

/// The same with only `much` of 256 of it.
pub(super) fn put_part(
    px: &mut [u32],
    (w, h): (i32, i32),
    (x, y): (f32, f32),
    pin: &Pin,
    much: u32,
) -> (i32, i32, i32, i32) {
    let side = pin.side as i32;
    let (x0, y0) = (x.floor() as i32 - side / 2, y.floor() as i32 - side / 2);
    let (from, to) = ((-x0).clamp(0, side), (w - x0).clamp(0, side));
    for row in (-y0).max(0)..side.min(h - y0) {
        if from >= to {
            break;
        }
        let line = &pin.px[(row * side + from) as usize..(row * side + to) as usize];
        let at = ((y0 + row) * w + x0 + from) as usize;
        for (under, &(over, through)) in px[at..].iter_mut().zip(line) {
            if through == 256 {
                continue;
            }
            let mut over = over | (256 - through).min(255) << 24;
            let mut through = through;
            if much < 256 {
                over = part(over, much);
                through = 256 - (((256 - through) * much) >> 8);
            }
            *under = over.wrapping_add(part(*under, through));
        }
    }
    (x0 + from, y0, x0 + to, y0 + side)
}

/// Whether some of ours are put on the open map (or on the minimap), by us
/// and by the game.
#[cfg(test)]
pub(crate) fn found_for_tests(mini: bool) -> bool {
    let mut found = Found::default();
    if mini {
        found.look(0.5, 1.0, true);
        return !found.bunches.1.is_empty();
    }
    let map = tests::seen();
    found.look_on(&map);
    let some = !found.bunches.1.is_empty();
    let mut over = OverMap::default();
    let mut px = vec![0u32; 1920 * 1080];
    for by_the_game in [false, true] {
        let n = over.draw(&map, &mut px, (1920, 1080), by_the_game);
        assert!(some || n == 0 && over.close().is_empty());
    }
    let signs = super::signs::Signs::default().on(&map, (1920, 1080));
    assert!(some || signs.is_empty());
    some
}

#[cfg(test)]
mod tests {
    use super::*;

    /// As read of the game's open map, tilted (23 December 2026).
    pub(super) fn seen() -> GameMap {
        let one = [
            1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 1.0,
        ];
        let look = [
            1.0, 0.0, 0.0, 0.0, 0.0, 0.70496, -0.70924, 0.0, 0.0, 0.70924, 0.70496, 0.0, 582.46063,
            -728.425, -2570.169, 1.0,
        ];
        let lens = [
            4.58119, 0.0, 0.0, 0.0, 0.0, 8.14435, 0.0, 0.0, 0.0, 0.0, 3e-05, -1.0, 0.0, 0.0,
            1.00003, 0.0,
        ];
        let screen = [
            1920.0, 0.0, 0.0, 0.0, 0.0, -1080.0, 0.0, 0.0, 0.0, 0.0, 1.0, 0.0, 1920.0, 1080.0, 0.0,
            1.0,
        ];
        let middle = [-582.46063, 1033.674, -0.39216];
        GameMap::new(
            &[one, look, lens, screen],
            middle,
            (3840.0, 2160.0),
            (1920.0, 1080.0),
        )
        .unwrap()
    }

    #[test]
    fn a_place_is_where_the_game_has_it() {
        let map = seen();
        let at = |x: f32, y: f32, z: f32| {
            let (x, y) = map.at([x, y, z]).unwrap();
            (x * 1920.0, y * 1080.0)
        };
        // A tattooist's, whose sign's tip the game had at (371, 219).
        let (x, y) = at(-1058.8658, 1395.2306, 5.488);
        assert!(
            (x - 371.0).abs() < 2.0 && (y - 219.0).abs() < 4.0,
            "{x} {y}"
        );
        // North is up, east is right; higher is higher.
        assert!(at(-582.0, 1100.0, 0.0).1 < 530.0 && at(-500.0, 1033.0, 0.0).0 > 970.0);
        assert!(at(-582.0, 1033.0, 50.0).1 < at(-582.0, 1033.0, 0.0).1);
        // (About half a metre a unit.)
        assert!(
            (0.3..1.0).contains(&map.metres()),
            "{} metres",
            map.metres()
        );
        // Behind who looks there is nothing.
        assert!(map.at([-582.0, -9000.0, 9000.0]).is_none());
    }

    /// One high up (on a billboard, 50 m) has its sign on the ground, where
    /// the map shows what is under it; at its own height it would stand some
    /// 50 m north of that. The far ones on the street stay as high as they are.
    #[test]
    fn a_sign_of_what_is_high_up_is_on_the_ground() {
        let d = map::data();
        let high = map::place_of("card_americas_hero_president_blunt_red").unwrap();
        assert_eq!(d.places[high].z, Some(50));
        let ground = map::ground_at(high).unwrap();
        assert!((0.0..15.0).contains(&ground), "{ground}");
        let on = map::circles::circles();
        let ((x, y, z), its) = (on.on_the_ground(high), on.spot(high));
        assert_eq!((x, y, z), (its.0, its.1, Some(ground)));
        let kind = |key: &str| {
            let l = d.layers.iter().find(|l| l.key == key).unwrap();
            l.places.clone().filter(|&p| d.places[p].z.is_some())
        };
        // Those flown through under bridges and between roofs are over it.
        let over = |p: usize| d.places[p].z.unwrap() as f32 - map::ground_at(p).unwrap();
        assert!(kind("knife").filter(|&p| over(p) > 8.0).count() > 30);
        for street in ["busstops", "stickups", "fuel"] {
            assert!(kind(street).all(|p| over(p) <= 0.0), "{street}");
        }
        // None is under the ground or the water.
        assert!((0..d.places.len()).all(|p| map::ground_at(p).is_none_or(|z| z >= 0.0)));
    }

    /// The minimap is only there while the game looks from near the player,
    /// not from high up as a save is loaded.
    #[test]
    fn the_minimap_is_not_there_from_high_up() {
        let mut map = seen();
        map.middle = [-900.0, 200.0, 20.0 * super::super::mini::FLAT];
        let from = |x: f32, z: f32| crate::Here {
            x,
            y: 200.0,
            z,
            ahead: (0.0, 1.0),
        };
        assert!(map.seen_from_near(&from(-900.0, 22.0)));
        // (Behind an aircraft it is farther.)
        assert!(map.seen_from_near(&from(-860.0, 60.0)));
        assert!(!map.seen_from_near(&from(-900.0, 400.0)));
        assert!(!map.seen_from_near(&from(2000.0, 22.0)));
    }

    /// As read of it at 2560x1080 (23 December 2026): it is told to be
    /// 5120 wide and drawn by a step for 3840.
    #[test]
    fn a_wide_screen_has_its_places_too() {
        let usual = seen();
        let one: [f32; 16] = std::array::from_fn(|i| f32::from(u8::from(i % 5 == 0)));
        let mut screen = one;
        (screen[0], screen[5], screen[12], screen[13]) = (1920.0, -1080.0, 1920.0, 1080.0);
        // (To the same height, and a third more to the sides.)
        let mut lens = one;
        (lens[0], lens[5], lens[10]) = (3.436, 8.144, 0.0);
        (lens[11], lens[14], lens[15]) = (-1.0, 1.0, 0.0);
        let mut look = one;
        (look[12], look[13], look[14]) = (-500.0, -1000.0, -2570.0);
        let steps = [one, look, lens, screen];
        let middle = [500.0, 1000.0, 0.0];
        let wide = |size| GameMap::new(&steps, middle, size, (1920.0, 1080.0));
        let map = wide((5120.0, 2160.0)).unwrap();
        assert!(map.by_cross());
        assert!(wide((f32::NAN, 2160.0)).is_none() && wide((5120.0, 0.0)).is_none());
        // As far to the right and up in pixels that are square.
        let (x, y) = map.pixel([600.0, 1000.0, 0.0]).unwrap();
        let (u, v) = map.pixel([500.0, 1100.0, 0.0]).unwrap();
        assert!((y - 1080.0).abs() < 0.1 && (u - 2560.0).abs() < 0.1);
        assert!(((x - 2560.0) / (1080.0 - v) - 1.0).abs() < 0.01, "{x} {v}");
        assert!((usual.size.1 - map.size.1).abs() < 0.1);
    }

    /// What shows somewhere is in the middle once the map's middle is where
    /// `centred` has it (nearly: it is tilted).
    #[test]
    fn a_pin_can_be_put_under_the_cross() {
        let map = seen();
        assert!(map.by_cross());
        let [x, y, z] = map.middle;
        for (dx, dy) in [(12.0, 0.0), (-9.0, 14.0), (0.0, -20.0)] {
            let at = map.at([x + dx, y + dy, z]).unwrap();
            let to = map.centred(at).unwrap();
            let off = (to.0 - x - dx).hypot(to.1 - y - dy);
            assert!(off < 0.6, "{off} m");
        }
        let mouse = GameMap {
            pointer: (0.3, 0.5),
            ..map
        };
        assert!(!mouse.by_cross());
        // Hardly moved it stands; by some metres it does not.
        let moved = |by: f32| {
            let mut m = map;
            m.to[12] += by;
            m
        };
        assert!(map.stands_as(&map) && moved(100.0).stands_as(&map));
        assert!(!moved(100_000.0).stands_as(&map));
    }

    #[test]
    fn it_is_drawn_from_farther_where_the_map_is_close() {
        assert!((drawn_from(3.0) - 70.0).abs() < 0.1);
        assert!(drawn_from(0.3) > 90.0 && drawn_from(0.05) < 120.0);
    }

    #[test]
    fn no_pin_is_over_the_games_card() {
        let p = (960.0, 540.0);
        assert!(over_its_card((1100.0, 560.0), p, 1920.0, 1.0));
        assert!(!over_its_card((980.0, 560.0), p, 1920.0, 1.0));
        assert!(!over_its_card((1100.0, 100.0), p, 1920.0, 1.0));
        assert!(over_its_card((1100.0, 100.0), p, 1920.0, 1.5));
        assert!(!over_its_card((800.0, 540.0), p, 1920.0, 1.0));
        // At the right edge it is at the other side.
        let p = (1700.0, 540.0);
        assert!(over_its_card((1500.0, 540.0), p, 1920.0, 1.0));
        assert!(!over_its_card((1800.0, 540.0), p, 1920.0, 1.0));
    }

    #[test]
    fn what_is_no_map_is_none() {
        let zero = [[0.0; 16]; 4];
        assert!(GameMap::new(&zero, [0.0; 3], (3840.0, 2160.0), (0.0, 0.0)).is_none());
        let nan = [[f32::NAN; 16]; 4];
        assert!(GameMap::new(&nan, [0.0; 3], (3840.0, 2160.0), (0.0, 0.0)).is_none());
    }

    #[test]
    fn what_was_painted_goes_again() {
        let (w, h) = (1920u32, 1080u32);
        let mut px = vec![0u32; (w * h) as usize];
        let layer = |key: &str| {
            let d = map::data();
            d.layers.iter().find(|l| l.key == key).unwrap()
        };
        let there = |px: &[u32]| px.iter().filter(|&&p| p >> 24 == 0xff).count();
        let (mut over, n, beside) = loop {
            let of = Some(map::over_for());
            let mut over = OverMap {
                found: Found {
                    of: of.clone(),
                    ..Found::default()
                },
                ..OverMap::default()
            };
            over.found.lists.pins = layer("flamingos")
                .places
                .clone()
                .map(|p| (p, false))
                .collect();
            // Those the game draws itself are not put there.
            let n = over.draw(&seen(), &mut px, (w, h), true);
            let beside = there(&px);
            let all = over.draw(&seen(), &mut px, (w, h), false);
            // (Another test may have changed what shows meanwhile.)
            if over.found.of == of {
                assert_eq!(all, n);
                break (over, n, beside);
            }
            px.fill(0);
        };
        assert!(n > 2 && there(&px) > beside, "{n} pins");
        assert!(px.iter().any(|p| p >> 24 == 0xff));
        // Premultiplied: no colour is over its alpha.
        for p in &px {
            let [b, g, r, a] = p.to_le_bytes();
            assert!(a >= b.max(g).max(r).saturating_sub(1), "{p:#x}");
        }
        // Its card is about the one the game says is under its cross.
        let places: Vec<usize> = over.found.bunches.1.iter().map(|g| g.place).collect();
        let said = |over: &mut OverMap, px: &mut [u32], place: usize| {
            let mut map = seen();
            (map.on_its_sign, map.of_ours) = (true, Some(place));
            over.draw(&map, px, (w, h), true);
            over.under.is_some_and(|u| u.0 == place)
        };
        let told = places.iter().filter(|&&p| said(&mut over, &mut px, p));
        assert_eq!(told.count(), places.len());
        assert!(over.clear(&mut px, (w, h)));
        assert!(px.iter().all(|&p| p == 0));
        assert!(!over.clear(&mut px, (w, h)));
    }

    #[test]
    fn a_pin_goes_below_the_games_sign() {
        let signs = [(500.0, 500.0), (900.0, 300.0)];
        let at = |x: f32, y: f32| clear_of((x, y), 13.0, &signs, 1.0);
        assert_eq!(at(500.0, 500.0), (500.0, 515.0));
        assert_eq!(at(505.0, 470.0), (505.0, 515.0));
        // Beside it, above it or already below it stays.
        for free in [(540.0, 490.0), (500.0, 440.0), (500.0, 516.0)] {
            assert_eq!(at(free.0, free.1), free);
        }
    }

    /// Each kind left to the game is one there is.
    #[test]
    fn the_games_kinds_are_known() {
        let layers = &map::data().layers;
        let own = (0..layers.len()).filter(|&l| map::games_own(l)).count();
        assert_eq!(own, map::games_kinds());
    }

    #[test]
    fn fewer_from_afar_and_when_large() {
        assert!(apart(0.4, 1.0) == 1.0 && apart(6.0, 1.0) > 2.5 && apart(100.0, 1.0) <= 3.1);
        assert!(apart(0.4, 1.8) == 1.8);
    }

    #[test]
    fn the_games_own_things_stay_free() {
        let is = |x: f32, y: f32, text: f32| taken((x, y), (1920.0, 1080.0), text, false);
        assert!(is(900.0, 50.0, 1.0) && is(50.0, 300.0, 1.0));
        assert!(is(1800.0, 1000.0, 1.0) && is(1800.0, 150.0, 1.0));
        assert!(!is(960.0, 540.0, 1.0) && !is(50.0, 800.0, 1.0));
        // Its buttons at its largest texts.
        assert!(!is(1500.0, 850.0, 1.0) && is(1500.0, 850.0, 1.5));
        // Its longest words (German) and the money are free of icons.
        assert!(is(1540.0, 960.0, 1.0) && is(1650.0, 200.0, 1.0));
        assert!(!is(1500.0, 960.0, 1.0) && !is(1540.0, 700.0, 1.0));
        assert!(!is(220.0, 985.0, 1.0) && is(220.0, 985.0, 1.5));
        // Its buttons are at the bottom on a 16:10 as well.
        let is = |x: f32, y: f32| taken((x, y), (1920.0, 1200.0), 1.0, false);
        assert!(!is(1800.0, 850.0) && is(1800.0, 1150.0));
    }

    /// A place's card is on nothing of the game's, nor of ours, wherever it
    /// is pointed at.
    #[test]
    fn a_card_is_on_nothing_else() {
        let (wide, high) = (1920.0, 1080.0);
        let card = (340.0, 420.0);
        for text in [1.0, 1.25] {
            let mut kept = taken_by((wide, high), text, false)
                .map(|r| r.map(|v| v.clamp(0.0, wide)))
                .to_vec();
            // (The panel; and the filter, open.)
            let filter = [122.0, 992.0 - 596.0 * text, 122.0 + 306.0 * text, 992.0];
            kept.push([122.0, 120.0, 122.0 + 272.0 * text, 120.0 + 194.0 * text]);
            for open in [false, true] {
                if open {
                    kept.push(filter);
                }
                for x in (130..1900).step_by(35) {
                    for y in (120..1060).step_by(35) {
                        let p = (x as f32, y as f32);
                        // (The pointer is on the map, not on what is over it.)
                        if kept.iter().any(|r| holds(r, p)) {
                            continue;
                        }
                        let its = its_card(p, wide, text, Some(0));
                        let all: Vec<_> = kept.iter().copied().chain(its).collect();
                        let size = (card.0 * text, card.1 * text);
                        let at = card_place(p, size, (wide, high), &all, 1.0);
                        let (l, t) = (at.0 as f32, at.1 as f32);
                        let it = [l, t, l + size.0, t + size.1];
                        let on: f32 = all.iter().map(|&r| shared(it, r)).sum();
                        // (With larger texts there may be no such place.)
                        let most = if text > 1.0 {
                            0.12 * size.0 * size.1
                        } else {
                            1.0
                        };
                        assert!(on < most, "{text} {open} {p:?} {at:?} {on}");
                    }
                }
            }
        }
    }

    #[test]
    fn nothing_of_ours_is_over_the_opened_strip() {
        let is = |x: f32, open: bool| taken((x, 800.0), (1920.0, 1080.0), 1.0, open);
        assert!(is(300.0, true) && is(540.0, true) && !is(560.0, true));
        assert!(!is(300.0, false));
    }
}
