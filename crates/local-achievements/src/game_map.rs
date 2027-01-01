//! The game's own map while the player has it open: how it shows (only
//! read), and the places it does not have itself put over it, on a window
//! of ours that lets everything through.
//!
//! Where it is kept is of one build of the game (1.0.2.1): on another
//! nothing is read (`straight::can` knows it by its code), and what is read
//! has to be a map's (`GameMap::new`), or nothing shows.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicU32, Ordering};
use std::time::{Duration, Instant};

use larp_achievements::{GameMap, Here, Shown, Sizes};

use crate::input::{read_into, read_u32, read_u64};

/// The game's map: in its image the way to it, and in it whether it is open.
const MAP: usize = 0x74f_c260;
const OPEN: usize = 0x40d;
/// The number of the game's own sign that is pointed at; 0: none is.
const SIGN: usize = 0x4bc;
/// How deep the player is in the open map's menu: 1 on the map itself, 2 in
/// the lists the strip on its left opens to.
const DEEP: usize = 0x98f_8054;
/// What listens to the game's events, and among it the map's camera: by the
/// event's number, in a table of chains.
const LISTENERS: usize = 0x7f0_0518;
const TABLE: usize = 0x20;
const EVENT: u32 = 0x23;
const NEXT_EVENT: usize = 0x28;
const NEXT: usize = 0x10;
/// In the camera: this listener, what tells that it shows, what it draws
/// on, what is in its middle, a building's inside, and how it opens.
const LISTENER: usize = 0x2b0;
const FLAGS: usize = 0x148;
const SHOWS: [usize; 2] = [0x153, 0x155];
const DRAWS_ON: usize = 0x1c0;
const MIDDLE: usize = 0x300;
const INSIDE: usize = 0x3cc;
const OPENS: usize = 0x450;
/// In what it draws on: its size, where it is pointed at, whether that
/// holds, and the steps from
/// the world to its pixels.
const SIZE: usize = 0x1_9a44;
const POINTER: usize = 0x1_9a58;
const HOLDS: usize = 0x1_abf4;
const STEPS: usize = 0x1_a4e0;
const STEP: [usize; 4] = [0, 0x40, 0x80, 0x200];

/// What the minimap is drawn on; whether the game wants it there (it comes
/// and goes as the player has it in the game's settings), 0: it is gone by
/// then; how much of it shows, 0 to 1, as it comes; and how near it looks,
/// 1 but while the player asks for more of it (the clock is on it then).
const RADAR: usize = 0x745_72c8;
const RADAR_WANTED: usize = 0x765_97d0;
const RADAR_SHOWS: usize = 0x765_97dc;
const RADAR_NEAR: usize = 0x74e_17f4;
/// In what it draws on: where the player is, and how wide its edge is, 83.3
/// of 994 wide in the usual of the game's two sizes and 64 in the large one.
const PLAYER: usize = 0x1_9ab8;
const EDGE: usize = 0x1_9a94;

/// Among what the game has of each kind, in order of their kinds' numbers:
/// its settings of what it shows. In them, how large its texts are (1 to 4),
/// and whether the signs on its map and on its minimap are large.
const ALL_KINDS: usize = 0x999_abd8;
const SETTINGS: u32 = 0x7241_7e17;
const KIND: usize = 8;
const TEXT: usize = 0x38c;
const MAP_SIGNS: usize = 0x3a8;
const RADAR_SIGNS: usize = 0x3a4;

/// And how it has its compass: 0 always, 1 while there is a destination, 2
/// not at all.
const COMPASS_SET: usize = 0x3dc;
/// What the game's interface is made of, by number: the compass, and in it
/// how it is (these: it shows, there is none) and its number.
const PARTS: usize = 0x74d_dc08;
const COMPASS: u32 = 88;
const SHOWN: u32 = 4;
const NOT_THERE: u32 = 2;
const NUMBER: usize = 0xc;

/// The sheet the game's interface is laid out on: how wide and high, then
/// the half of each.
const SHEET: usize = 0x74e_1930;

fn way(at: usize) -> Option<usize> {
    let to = read_u64(at)?;
    (to >= 0x1_0000 && to >> 47 == 0 && to.is_multiple_of(4)).then_some(to as usize)
}

fn byte(at: usize) -> Option<u8> {
    let mut b = [0u8];
    read_into(at, &mut b).then_some(b[0])
}

fn floats<const N: usize>(bytes: &[u8]) -> [f32; N] {
    let words = bytes.as_chunks::<4>().0;
    std::array::from_fn(|i| f32::from_le_bytes(words[i]))
}

/// Whether the game's map is open.
fn is_open(image: usize) -> bool {
    way(image + MAP).and_then(|map| byte(map + OPEN)) == Some(1)
}

/// Where the game keeps its settings of what it shows.
fn settings(image: usize) -> Option<usize> {
    let all = way(image + ALL_KINDS)?;
    let first = way(all + TABLE)?;
    let many = (read_u32(all + TABLE + 8)? & 0xffff) as usize;
    let kind = |i: usize| read_u32(first + i * 16);
    let (mut from, mut to) = (0, many);
    while from < to {
        let middle = usize::midpoint(from, to);
        if kind(middle)? < SETTINGS {
            from = middle + 1;
        } else {
            to = middle;
        }
    }
    (from < many && kind(from)? == SETTINGS)
        .then(|| way(first + from * 16 + 8))?
        .filter(|&s| read_u32(s + KIND) == Some(SETTINGS))
}

fn sheet(image: usize) -> Option<(f32, f32)> {
    let [w, h, half_w, half_h] = floats_at(image + SHEET)?;
    (w == half_w * 2.0 && h == half_h * 2.0).then_some((w, h))
}

/// How large the player has the game's texts and signs, told to the page now
/// and then: it changes in the game's settings, and what is ours goes along.
pub struct Follow {
    looked: Option<Instant>,
    was: Option<Sizes>,
    /// Whether it has its compass, as told, and whether that was on the
    /// screen as last seen.
    compass: Option<u8>,
    seen: bool,
    /// The settings' word for it as last read, and since when there is none.
    word: Option<u32>,
    gone: Option<Instant>,
}

impl Follow {
    pub const NEW: Follow = Follow {
        looked: None,
        was: None,
        compass: None,
        seen: false,
        word: None,
        gone: None,
    };
    const EACH: Duration = Duration::from_millis(250);
    const GONE: Duration = Duration::from_secs(180);

    pub fn look(&mut self) {
        if self.looked.is_some_and(|t| t.elapsed() < Self::EACH) || !crate::straight::can() {
            return;
        }
        self.looked = Some(Instant::now());
        let now = settings(crate::here::image()).and_then(|s| {
            let at = |of: usize| read_u32(s + of);
            let sizes = Sizes::of(at(TEXT)?, at(MAP_SIGNS)?, at(RADAR_SIGNS)?);
            Some(match sheet(crate::here::image()) {
                Some(sheet) => sizes.on_a_sheet(sheet),
                None => sizes,
            })
        });
        if let Some(now) = now.filter(|_| now != self.was) {
            tracing::info!(?now, "the game's texts and signs");
            larp_achievements::game_sizes(now);
            self.was = Some(now);
        }
        let has = settings(crate::here::image()).and_then(|s| read_u32(s + COMPASS_SET));
        if has != std::mem::replace(&mut self.word, has) {
            self.seen = false;
        }
        let has = match has {
            Some(0) => 1,
            Some(1) => 2,
            Some(2) => 0,
            _ => u8::MAX,
        };
        // (Set in an earlier game it can be there with the settings' word for
        // none: then what is on the screen tells. The game's own camera, as
        // one stands still, has none for a while.)
        match compass_at(crate::here::image()) {
            Some(SHOWN) => (self.seen, self.gone) = (true, None),
            Some(NOT_THERE) => {
                let since = *self.gone.get_or_insert_with(Instant::now);
                self.seen &= since.elapsed() < Self::GONE;
            }
            _ => self.gone = None,
        }
        let has = if has == 0 && self.seen { 1 } else { has };
        if self.compass != Some(has) {
            tracing::info!(has, "the game's compass");
            larp_achievements::compass_is(has);
            self.compass = Some(has);
        }
    }
}

/// Whether the game's compass is on the screen: not with the phone or a menu,
/// in a scene, or where the player has it off.
pub fn compass_shows() -> bool {
    crate::straight::can() && compass_at(crate::here::image()) == Some(SHOWN)
}

fn compass_at(image: usize) -> Option<u32> {
    let part = way(image + PARTS + COMPASS as usize * 8)?;
    (read_u32(part + NUMBER)? == COMPASS).then(|| read_u32(part))?
}

/// Which way the game looks, as the screen shows it by now.
#[derive(Default)]
pub struct Ways {
    seen: VecDeque<(Instant, Here)>,
    /// The last few ways it gave, and when it first did.
    given: VecDeque<(Instant, Here)>,
}

impl Ways {
    /// The game looks another way once a frame of its own, and it is looked
    /// at more often: the way stays the same only once it has for so long.
    const STAYS: Duration = Duration::from_millis(25);
    /// In the middle of each frame the game has the way of the frame before
    /// for a while: one it gave so short ago is not where it looks now.
    const AGAIN: Duration = Duration::from_millis(150);

    /// `behind` what is read.
    pub fn look(&mut self, behind: Duration) -> Option<Here> {
        let now = Instant::now();
        self.add(now, crate::here::here()?);
        self.at(now.checked_sub(behind)?)
    }

    /// The newest way, of what the game gives now and gave before.
    fn newest(&mut self, now: Instant, is: Here) -> Here {
        if let Some(&(_, last)) = self.given.back() {
            let again = |g: &(Instant, Here)| g.1 == is && now - g.0 < Self::AGAIN;
            if last == is || self.given.iter().any(again) {
                return last;
            }
        }
        if self.given.len() > 3 {
            self.given.pop_front();
        }
        self.given.push_back((now, is));
        is
    }

    fn add(&mut self, now: Instant, is: Here) {
        let is = self.newest(now, is);
        if let Some(&(at, was)) = self.seen.back()
            && was == is
        {
            let many = self.seen.len();
            if many > 1 && self.seen[many - 2].1 == is {
                self.seen[many - 1].0 = now;
                return;
            }
            if now - at < Self::STAYS {
                return;
            }
        }
        self.seen.push_back((now, is));
    }

    fn at(&mut self, then: Instant) -> Option<Here> {
        while self.seen.len() > 1 && self.seen[1].0 <= then {
            self.seen.pop_front();
        }
        let &(at, was) = self.seen.front()?;
        let Some(&(next, is)) = self.seen.get(1).filter(|_| at <= then) else {
            return Some(was);
        };
        let t = (then - at).as_secs_f32() / (next - at).as_secs_f32().max(1e-6);
        Some(between(&was, &is, t))
    }

    /// It is not looked at any more.
    pub fn shut(&mut self) {
        self.seen.clear();
        self.given.clear();
    }
}

/// So much of the way from `a` to `b`; at a cut of the camera's, `b`.
fn between(a: &Here, b: &Here, t: f32) -> Here {
    let of = |a: f32, b: f32| a + (b - a) * t;
    let ahead = (of(a.ahead.0, b.ahead.0), of(a.ahead.1, b.ahead.1));
    let long = ahead.0.hypot(ahead.1);
    if long < 0.7 || (a.x - b.x).hypot(a.y - b.y) > 50.0 {
        return *b;
    }
    Here {
        x: of(a.x, b.x),
        y: of(a.y, b.y),
        z: of(a.z, b.z),
        ahead: (ahead.0 / long, ahead.1 / long),
    }
}

/// The camera of the open map, where it shows, and what it draws on.
fn camera(image: usize) -> Option<(usize, usize)> {
    let all = way(image + LISTENERS)?;
    let many = read_u32(all + TABLE + 8).filter(|n| (1..=65_536).contains(n))?;
    let mut event = way(way(all + TABLE)? + (EVENT % many) as usize * 8)?;
    for _ in 0..32 {
        if read_u32(event)? == EVENT {
            break;
        }
        event = way(event + NEXT_EVENT)?;
    }
    if read_u32(event)? != EVENT {
        return None;
    }
    let mut at = way(event + 8)?;
    for _ in 0..16 {
        let camera = at.checked_sub(LISTENER)?;
        let shows = || {
            let on = way(camera + DRAWS_ON)?;
            let there = read_u32(camera + FLAGS)? & 0x400 == 0
                && byte(camera + SHOWS[0])? == 1
                && byte(camera + SHOWS[1])? == 1
                && byte(on + HOLDS)? == 1;
            there.then_some((camera, on))
        };
        if let Some(found) = shows() {
            return Some(found);
        }
        at = way(at + NEXT)?;
    }
    None
}

/// So many looks one after the other found it shown in no known way; told
/// once there were this many (as it opens a few may).
static UNKNOWN: AtomicU32 = AtomicU32::new(0);
const TOLD_AT: u32 = 120;

/// `N` floats of the game's.
fn floats_at<const N: usize>(at: usize) -> Option<[f32; N]> {
    let mut b = [[0u8; 4]; N];
    read_into(at, b.as_flattened_mut()).then(|| b.map(f32::from_le_bytes))
}

/// The steps from the world to the pixels of what is drawn on `on`, and the
/// place that is kept at `middle`, of one frame.
fn steps_and(on: usize, middle: usize) -> Option<([[f32; 16]; STEP.len()], [f32; 3])> {
    let once = || {
        let mut b = [0u8; STEP[3] + 64];
        let mut place = [0u8; 12];
        (read_into(on + STEPS, &mut b) && read_into(middle, &mut place)).then_some((b, place))
    };
    // (Read as the game writes it, it may be of two frames: the same twice.)
    let mut last = once()?;
    for _ in 0..8 {
        let now = once()?;
        if now == last {
            let steps = STEP.map(|s| floats::<16>(&now.0[s..s + 64]));
            return Some((steps, floats::<3>(&now.1)));
        }
        last = now;
    }
    None
}

/// The number of the sign the open map's cross is on.
pub fn pointed_at() -> Option<u32> {
    way(crate::here::image() + MAP)
        .and_then(|m| read_u32(m + SIGN))
        .filter(|&sign| sign != 0)
}

/// Whether the strip on the open map's left is opened to its lists.
fn strip_open(image: usize) -> bool {
    read_u32(image + DEEP).is_some_and(|deep| (2..16).contains(&deep))
}

/// How it shows now; None: it does not, or a building's inside does.
fn read((camera, on): (usize, usize)) -> Option<GameMap> {
    if byte(camera + INSIDE)? != 0 || read_u32(camera + OPENS)? != 0 {
        return None;
    }
    let (steps, middle) = steps_and(on, camera + MIDDLE)?;
    let [w, h] = floats_at(on + SIZE)?;
    let [x, y] = floats_at(on + POINTER)?;
    let known = GameMap::new(&steps, middle, (w, h), (x, y));
    let looks = if known.is_some() {
        UNKNOWN.store(0, Ordering::Relaxed);
        0
    } else {
        UNKNOWN.fetch_add(1, Ordering::Relaxed)
    };
    if looks == TOLD_AT {
        let by = [steps[3][0], steps[3][5], steps[3][12], steps[3][13]];
        tracing::warn!(
            w,
            h,
            ?by,
            "the game's map shows in no known way: none of ours"
        );
    }
    let mut map = known?;
    let sign = pointed_at();
    map.on_its_sign = sign.is_some();
    map.strip_open = strip_open(crate::here::image());
    map.of_ours = sign.and_then(crate::icons::place_of);
    map.of_theirs = sign.and_then(larp_achievements::place_of_games_sign);
    Some(map)
}

/// How the minimap shows; None: it does not.
fn radar_shows(image: usize) -> Option<Shown> {
    let much = f32::from_bits(read_u32(image + RADAR_SHOWS)?);
    let near = f32::from_bits(read_u32(image + RADAR_NEAR)?);
    if read_u32(image + RADAR_WANTED)? == 0 || !(much > 0.0 && much <= 1.0) {
        return None;
    }
    let on = way(image + RADAR)?;
    let edge = f32::from_bits(read_u32(on + EDGE)?);
    let wide = f32::from_bits(read_u32(on + SIZE)?);
    Some(Shown {
        much,
        clock: near != 1.0,
        large: edge / wide < 0.074,
    })
}

/// How the minimap shows now.
fn radar(image: usize) -> Option<GameMap> {
    let on = way(image + RADAR)?;
    if byte(on + HOLDS)? != 1 {
        return None;
    }
    let (steps, player) = steps_and(on, on + PLAYER)?;
    let [w, h] = floats_at(on + SIZE)?;
    GameMap::radar(&steps, player, (w, h))
}

/// The map as it showed a moment ago: what is read is ahead of the screen
/// by the time the game's picture takes to get there.
#[derive(Default)]
struct Past {
    seen: VecDeque<(Instant, GameMap)>,
    /// When it was last read, whether or not it had changed.
    read: Option<Instant>,
}

impl Past {
    /// So long is kept.
    const KEPT: Duration = Duration::from_millis(400);
    /// Longer than this without a change, it stood.
    const STOOD: Duration = Duration::from_millis(60);
    const FRAME: Duration = Duration::from_millis(16);

    fn add(&mut self, now: Instant, map: GameMap) {
        let was = self.seen.back().copied();
        if was.is_none_or(|w| w.1 != map) {
            // It stood until about a frame ago: it did not creep since then.
            if let Some((at, old)) = was
                && now - at > Self::STOOD
                && let Some(until) = now.checked_sub(Self::FRAME)
                && until > at
            {
                self.seen.push_back((until, old));
            }
            self.seen.push_back((now, map));
        }
        self.read = Some(now);
        while self.seen.len() > 2 && now - self.seen[1].0 > Self::KEPT {
            self.seen.pop_front();
        }
    }

    /// How it showed at `then`.
    fn at(&self, then: Instant) -> Option<GameMap> {
        let i = self.seen.partition_point(|s| s.0 <= then);
        let Some(before) = i.checked_sub(1).map(|i| self.seen[i]) else {
            return self.seen.front().map(|s| s.1);
        };
        let Some(next) = self.seen.get(i) else {
            return Some(before.1);
        };
        let whole = (next.0 - before.0).as_secs_f32();
        let t = (then - before.0).as_secs_f32() / whole.max(1e-6);
        Some(before.1.between(&next.1, t))
    }

    fn forget(&mut self) {
        self.seen.clear();
        self.read = None;
    }
}

/// What looks at the game's map, frame by frame.
#[derive(Default)]
pub struct Watch {
    past: Past,
    camera: Option<(usize, usize)>,
}

impl Watch {
    /// Whether the player's own map is open, as cheap as two reads.
    pub fn open() -> bool {
        crate::straight::can() && is_open(crate::here::image())
    }

    /// The map as the screen shows it by now, `behind` what is read.
    pub fn look(&mut self, behind: Duration) -> Option<GameMap> {
        let now = Instant::now();
        let image = crate::here::image();
        let map = (self.camera.and_then(read)).or_else(|| {
            self.camera = camera(image);
            self.camera.and_then(read)
        });
        if let Some(map) = map {
            self.past.add(now, map);
        } else if (self.past.read).is_none_or(|t| now - t > Duration::from_millis(100)) {
            // (One look may miss it as it changes: the last ones serve.)
            self.shut();
            return None;
        }
        self.past.at(now.checked_sub(behind)?)
    }

    /// The map is shut: nothing of it is kept.
    pub fn shut(&mut self) {
        self.past.forget();
        self.camera = None;
    }
}

/// What looks at the minimap, frame by frame.
#[derive(Default)]
pub struct RadarWatch {
    past: Past,
    asked: Asked,
}

/// The minimap that came as the player asked for it goes once it is not
/// asked for any more, a while before the game says so.
#[derive(Default)]
struct Asked {
    /// Whether it shows, and came so.
    shows: bool,
    came: bool,
    /// Since when it is not asked for.
    over: Option<Instant>,
}

impl Asked {
    /// It starts to go so long after that, takes so long, and stays after
    /// all if the game has it still after this (the player got in a car).
    /// (In a hitch the game had it for 0.8 s more, long gone on the screen.)
    const STARTS: Duration = Duration::from_millis(70);
    const GOES: Duration = Duration::from_millis(140);
    const STAYS: Duration = Duration::from_millis(1500);

    /// How much of it is there on the screen, of what the game says.
    fn on_the_screen(&mut self, now: Instant, said: Option<Shown>) -> Option<Shown> {
        let Some(said) = said else {
            *self = Asked::default();
            return None;
        };
        // (The clock is on it while it is asked for.)
        if !self.shows {
            (self.shows, self.came) = (true, said.clock);
        }
        if said.clock || !self.came {
            self.over = None;
            return Some(said);
        }
        let since = now - *self.over.get_or_insert(now);
        if since > Self::STAYS && said.much == 1.0 {
            self.came = false;
            return Some(said);
        }
        let gone = since.saturating_sub(Self::STARTS).as_secs_f32() / Self::GOES.as_secs_f32();
        let much = said.much.min(1.0 - gone);
        (much > 0.0).then_some(Shown { much, ..said })
    }
}

impl RadarWatch {
    /// How it shows, at the cost of a few reads; None: it does not.
    pub fn shows(&mut self) -> Option<Shown> {
        let said = crate::straight::can()
            .then(|| radar_shows(crate::here::image()))
            .flatten();
        self.asked.on_the_screen(Instant::now(), said)
    }

    /// It as the screen shows it by now, `behind` what is read.
    pub fn look(&mut self, behind: Duration) -> Option<GameMap> {
        let now = Instant::now();
        if let Some(map) = radar(crate::here::image()) {
            self.past.add(now, map);
        } else if (self.past.read).is_none_or(|t| now - t > Duration::from_millis(100)) {
            self.past.forget();
            return None;
        }
        self.past.at(now.checked_sub(behind)?)
    }

    pub fn shut(&mut self) {
        self.past.forget();
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn it_turns_the_short_way_and_not_at_a_cut() {
        let at = |x: f32, ahead: (f32, f32)| super::Here {
            x,
            y: 0.0,
            z: 0.0,
            ahead,
        };
        let (north, east) = (at(0.0, (0.0, 1.0)), at(2.0, (1.0, 0.0)));
        let half = super::between(&north, &east, 0.5);
        assert!((half.ahead.0 - half.ahead.1).abs() < 1e-6 && half.x == 1.0);
        assert!((half.ahead.0.hypot(half.ahead.1) - 1.0).abs() < 1e-6);
        let away = at(900.0, (0.0, 1.0));
        assert_eq!(super::between(&north, &away, 0.1), away);
        assert_eq!(
            super::between(&north, &at(0.0, (0.0, -1.0)), 0.5).ahead.1,
            -1.0
        );
    }

    use super::*;

    fn map(x: f32) -> GameMap {
        let one: [f32; 16] = std::array::from_fn(|i| f32::from(u8::from(i % 5 == 0)));
        let mut look = one;
        look[12] = -x;
        let mut screen = one;
        (screen[0], screen[5], screen[12], screen[13]) = (960.0, -540.0, 960.0, 540.0);
        let (size, pointer) = ((1920.0, 1080.0), (960.0, 540.0));
        GameMap::new(&[one, look, one, screen], [x, 0.0, 0.0], size, pointer).unwrap()
    }

    /// As filmed on 23 December 2026: gone about 0.2 s after it is not asked
    /// for, though the game says it is all there for as long yet.
    #[test]
    fn the_minimap_asked_for_goes_when_it_goes() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let says = |much: f32, clock: bool| {
            Some(Shown {
                much,
                clock,
                large: false,
            })
        };
        let much = |a: &mut Asked, n: u64, said| a.on_the_screen(ms(n), said).map(|s| s.much);
        let mut a = Asked::default();
        assert_eq!(much(&mut a, 0, says(0.15, true)), Some(0.15));
        assert_eq!(much(&mut a, 900, says(1.0, true)), Some(1.0));
        assert_eq!(much(&mut a, 1000, says(1.0, false)), Some(1.0));
        let half = much(&mut a, 1140, says(1.0, false)).unwrap();
        assert!((half - 0.5).abs() < 0.01);
        assert_eq!(much(&mut a, 1215, says(0.85, false)), None);
        // It hung, and says so for longer.
        assert_eq!(much(&mut a, 1850, says(1.0, false)), None);
        assert_eq!(much(&mut a, 1900, None), None);
        // In a car it stays, and there it only loses its clock.
        assert_eq!(much(&mut a, 2000, says(1.0, false)), Some(1.0));
        assert_eq!(much(&mut a, 2100, says(1.0, true)), Some(1.0));
        assert_eq!(much(&mut a, 2400, says(1.0, false)), Some(1.0));
        assert_eq!(much(&mut a, 2700, says(1.0, false)), Some(1.0));
        // Got in one while it was asked for.
        assert_eq!(much(&mut a, 3000, None), None);
        assert_eq!(much(&mut a, 3100, says(1.0, true)), Some(1.0));
        assert_eq!(much(&mut a, 3200, says(1.0, false)), Some(1.0));
        assert_eq!(much(&mut a, 4800, says(1.0, false)), Some(1.0));
        assert_eq!(much(&mut a, 4900, says(1.0, false)), Some(1.0));
    }

    #[test]
    fn it_is_as_the_screen_shows_it() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let mut past = Past::default();
        assert!(past.at(t).is_none());
        past.add(ms(0), map(0.0));
        assert_eq!(past.at(ms(5)), Some(map(0.0)));
        // It stood, and then moves: it stands until a frame before.
        past.add(ms(200), map(10.0));
        assert_eq!(past.at(ms(150)), Some(map(0.0)));
        assert_eq!(past.at(ms(184)), Some(map(0.0)));
        assert_eq!(past.at(ms(200)), Some(map(10.0)));
        // Between two frames it is between them.
        past.add(ms(220), map(20.0));
        assert_eq!(past.at(ms(210)), Some(map(10.0).between(&map(20.0), 0.5)));
        // Read again without a change nothing is added.
        let n = past.seen.len();
        past.add(ms(230), map(20.0));
        assert_eq!(past.seen.len(), n);
        for i in 0..200 {
            past.add(ms(240 + i * 10), map(i as f32));
        }
        assert!(past.seen.len() < 60, "{}", past.seen.len());
        past.forget();
        assert!(past.at(ms(9000)).is_none());
    }

    /// Looked at more often than the game draws, the way goes on evenly.
    #[test]
    fn the_way_turns_evenly() {
        let t = Instant::now();
        let ms = |n: u64| t + Duration::from_millis(n);
        let way = |x: f32| Here {
            x,
            y: 0.0,
            z: 0.0,
            ahead: (0.0, 1.0),
        };
        let mut ways = Ways::default();
        assert!(ways.at(t).is_none());
        // (A frame of the game's each 12 ms, looked at each 4.)
        for n in 0..=10u64 {
            ways.add(ms(n * 4), way((n / 3) as f32));
        }
        for (n, x) in [(6, 0.5), (12, 1.0), (15, 1.25), (30, 2.5)] {
            assert!((ways.at(ms(n)).unwrap().x - x).abs() < 0.01, "{n}");
        }
        // It stands, and is still there as it turns again.
        for n in 0..50 {
            ways.add(ms(44 + n * 4), way(3.0));
        }
        ways.add(ms(244), way(4.0));
        assert_eq!(ways.at(ms(238)).unwrap().x, 3.0);
        assert!((ways.at(ms(242)).unwrap().x - 3.5).abs() < 0.01);
        assert!(ways.seen.len() < 4);
        // The game gives the way of the frame before again in every frame.
        let mut ways = Ways::default();
        for n in 1..=8u64 {
            ways.add(ms(n * 20), way(n as f32));
            ways.add(ms(n * 20 + 12), way(n as f32 - 1.0));
        }
        for n in 130..160 {
            let x = ways.at(ms(n)).unwrap().x;
            assert!((x - n as f32 / 20.0).abs() < 0.01, "{n}: {x}");
        }
        // It may look there again, and stay.
        for n in 0..50 {
            ways.add(ms(180 + n * 4), way(7.0));
        }
        assert_eq!(ways.at(ms(376)).unwrap().x, 7.0);
    }

    #[test]
    fn without_the_game_there_is_none() {
        assert!(!Watch::open() && !is_open(0) && settings(0).is_none());
        assert!(Watch::default().look(Duration::ZERO).is_none());
    }
}
