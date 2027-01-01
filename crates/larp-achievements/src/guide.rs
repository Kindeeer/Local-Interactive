//! The arrow over the game to a place chosen on the map (or beside the
//! checklist): which way it is as the camera looks, and how far. There is
//! nothing to draw until a place is chosen; it ends at the place, or once
//! the place is done (if it was not as the guiding began), and another
//! place chosen takes its place.

use std::sync::atomic::{AtomicBool, AtomicU8, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Here, Image, Lang, checklist, config, host, map, paint, trip};

/// No place.
const NONE: usize = usize::MAX;
/// The place guided to.
static TO: AtomicUsize = AtomicUsize::new(NONE);
/// When the place was last asked whether it is done.
static ASKED: Mutex<Option<Instant>> = Mutex::new(None);
/// Something was ticked since: it is asked at once.
static TICKED: AtomicBool = AtomicBool::new(false);
/// The place guided to was done already as the guiding began: its being
/// done ends nothing then.
static WAS_DONE: AtomicBool = AtomicBool::new(false);
/// How often the place is asked whether it is done.
const ASK_EVERY: Duration = Duration::from_secs(1);
/// Closer than this, in metres, the player is there (and not far above
/// or under it).
pub(crate) const THERE: f32 = 1.0;
/// How the place stands on the game's own map: it is to be set there (or
/// was not asked for), it is the destination there, so that the game shows
/// the way and there is no arrow of ours, or it could not be set.
const WAITS: u8 = 0;
const SET: u8 = 1;
const NOT_SET: u8 = 2;
/// (Not asked for yet: the player was too near as the guiding began.)
const TOO_NEAR: u8 = 3;
static GAME_MAP: AtomicU8 = AtomicU8::new(WAITS);
/// Where the place chosen on the page is, as the host was told of it.
static AIMED: Mutex<Option<(f32, f32)>> = Mutex::new(None);
/// That changed: the page says it anew.
static TOLD: AtomicBool = AtomicBool::new(false);
/// From so far, in metres, the place is set on the game's map (which sets
/// none where the player stands).
const MARKED_FROM: f32 = 25.0;
/// From so many metres up or down the height is shown.
const HIGH: f32 = 3.0;
/// The arrow turns in so many steps a turn.
pub(crate) const STEPS: u16 = 120;

/// The place guided to, if any.
pub(crate) fn to() -> Option<usize> {
    Some(TO.load(Ordering::Acquire)).filter(|&p| p != NONE)
}

/// Whether there is an arrow to draw (as cheap as a load).
pub fn guiding() -> bool {
    TO.load(Ordering::Acquire) != NONE
}

/// Whether the arrow can be had to `place`: where the player is is known
/// (or it is the one guided to, to be taken back). Any place on the map,
/// done or not, its timer running or not: each has its spot. (Not to a
/// circle the player is in already.)
pub(crate) fn can(place: usize) -> bool {
    place < map::data().places.len()
        && (to() == Some(place) || map::me().is_some_and(|me| !in_circle(&me, place)))
}

/// Whether `place` is only a circle to look for it in, and the player is in
/// that: nothing leads them further.
fn in_circle(me: &Here, place: usize) -> bool {
    let (x, y) = map::circles::shown_at(place);
    map::circles::vague(place).is_some_and(|r| (x - me.x).hypot(y - me.y) < r)
}

/// Something was ticked, or a tick taken back.
pub(crate) fn ticked() {
    TICKED.store(true, Ordering::Release);
}

/// Guides to `place`, or stops if it is the one guided to; whether it
/// guides now. A trip ends either way.
pub(crate) fn toggle(place: usize) -> bool {
    if to() == Some(place) {
        stop("taken back");
        return false;
    }
    trip::end();
    go_to(place, map::me());
    true
}

/// Guides to `place`, for a player `me`.
pub(super) fn go_to(place: usize, me: Option<Here>) {
    ticked();
    WAS_DONE.store(checklist::place_had(place).done(), Ordering::Release);
    TO.store(place, Ordering::Release);
    mark_it(place, me);
    let key = map::data().places[place].key;
    tracing::info!(place = key, "guiding to a place");
}

/// `place`, guided to, is to be set on the game's map where it shows now.
fn mark_it(place: usize, me: Option<Here>) {
    let marked = marks_for(place, me);
    let stands = if marked { WAITS } else { TOO_NEAR };
    GAME_MAP.store(stands, Ordering::Release);
    let at = map::circles::shown_at(place);
    host().mark(marked.then_some(at));
    TOLD.store(true, Ordering::Release);
}

/// The place guided to may show somewhere else now: its circle is another
/// one, or its exact place was told.
pub(crate) fn moved() {
    if let Some(place) = to() {
        mark_it(place, map::me());
    }
}

/// Whether `place` is set on the game's own map when it is guided to.
pub(crate) fn marks(place: usize) -> bool {
    marks_for(place, map::me())
}

fn marks_for(place: usize, me: Option<Here>) -> bool {
    let (x, y) = map::circles::shown_at(place);
    let from = map::circles::vague(place).map_or(MARKED_FROM, |r| r.max(MARKED_FROM));
    config().mark && me.is_some_and(|me| (x - me.x).hypot(y - me.y) >= from)
}

/// The place guided to was set as the destination on the game's map
/// (`Host::mark`): the game's way there is in the arrow's place. Or it could
/// not be, and the arrow stays. (From any thread: the page is made anew at
/// its next tick.)
pub fn on_game_map(set: bool) {
    GAME_MAP.store(if set { SET } else { NOT_SET }, Ordering::Release);
    TOLD.store(true, Ordering::Release);
}

/// The page is made anew once what it says of the place changed; and the
/// host is told of the place chosen now, which may be guided to next.
pub(crate) fn tick() {
    let aimed = super::aimed_on_page();
    let was = {
        let mut told = AIMED.lock().unwrap_or_else(PoisonError::into_inner);
        std::mem::replace(&mut *told, aimed)
    };
    if was != aimed {
        host().aim(aimed);
    }
    if TOLD.swap(false, Ordering::AcqRel) && super::board_open_now() {
        super::refresh_board();
    }
}

/// What is said of `place` while it is guided to: it is on the game's map,
/// it will be, or the arrow shows the way.
pub(crate) fn said(place: usize) -> &'static str {
    match GAME_MAP.load(Ordering::Acquire) {
        SET => "@guided_set",
        WAITS if marks(place) => "@guided_map",
        _ => "@guided",
    }
}

/// No more arrow, and no trip.
pub(crate) fn stop(why: &str) {
    trip::end();
    if TO.swap(NONE, Ordering::AcqRel) != NONE {
        GAME_MAP.store(WAITS, Ordering::Release);
        host().mark(None);
        tracing::info!(why, "guiding ended");
    }
}

/// Which way `to` is from the player as they look: clockwise from straight
/// ahead, in radians (-π to π), and how far, in metres.
pub(crate) fn bearing(me: &Here, (x, y): (f32, f32)) -> (f32, f32) {
    let (dx, dy) = (x - me.x, y - me.y);
    let (ax, ay) = me.ahead;
    // Ahead, and to the right of it (east of north).
    let ahead = dx * ax + dy * ay;
    let right = dx * ay - dy * ax;
    (right.atan2(ahead), dx.hypot(dy))
}

/// What the arrow shows: its turn, in steps clockwise from up, how far
/// as it is written (metres, rounded as shown), and how far up (or down,
/// below 0) the place is, as shown (0: not shown), and where it is, as
/// its words say.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Arrow {
    pub turn: u16,
    pub metres: u32,
    pub rise: i32,
    pub(crate) spot: Option<map::Spot>,
}

/// How far as shown, in metres: each metre under 10 m, then to 10 m, and
/// to 100 m from a kilometre on.
pub(crate) fn shown_metres(m: f32) -> u32 {
    if m < 9.5 {
        return (m.round() as u32).max(1);
    }
    let step = if m >= 995.0 { 100.0 } else { 10.0 };
    ((m / step).round() * step) as u32
}

/// How far up (or down, below 0) `place` is from the player, as shown,
/// where both heights are known and it is far enough to tell.
pub(crate) fn rise(me: &Here, place: usize) -> Option<i32> {
    let p = &map::data().places[place];
    let z =
        p.z.filter(|_| !p.about && map::circles::vague(place).is_none())?;
    let dz = z as f32 - me.z;
    (dz.abs() >= HIGH).then(|| shown_metres(dz.abs()) as i32 * dz.signum() as i32)
}

/// How far up or down, written: "↑ 12 m", "↓ 5 m".
pub(crate) fn rise_text(lang: Lang, rise: i32) -> String {
    let way = if rise > 0 { '↑' } else { '↓' };
    format!("{way} {}", far_text(lang, rise.unsigned_abs()))
}

/// How far, and how far up or down if that shows: "40 m · ↑ 12 m".
pub(crate) fn far_and_rise(lang: Lang, metres: u32, rise: Option<i32>) -> String {
    let far = far_text(lang, metres);
    match rise {
        Some(r) => format!("{far} · {}", rise_text(lang, r)),
        None => far,
    }
}

/// How far, how far up or down and where it is, as much as fits in `room`
/// in `f`: "40 m · ↑ 12 m · On a roof", else where it is before how far up
/// ("40 m · On a roof"), else as much of it as fits.
pub(crate) fn far_line(
    c: &mut paint::Canvas,
    lang: Lang,
    (metres, rise, spot): (u32, Option<i32>, Option<map::Spot>),
    f: paint::Font,
    room: f32,
) -> String {
    let all = far_and_rise(lang, metres, rise);
    let Some(spot) = spot else {
        return c.fitted(&all, f, room);
    };
    let word = spot.word(lang);
    let all = format!("{all} · {word}");
    if c.width(&all, f) <= room {
        return all;
    }
    let less = format!("{} · {word}", far_text(lang, metres));
    c.fitted(&less, f, room)
}

/// The arrow for a player `me` (none when where they are is not known);
/// none when there is nothing to draw. Ends the guiding at the place, and
/// once the place is done (one done already as it began goes on); a trip
/// goes on to its next place.
pub fn guide_now(me: Option<Here>) -> Option<Arrow> {
    let place = to()?;
    {
        let mut asked = ASKED.lock().unwrap_or_else(PoisonError::into_inner);
        if TICKED.swap(false, Ordering::AcqRel) || asked.is_none_or(|at| at.elapsed() >= ASK_EVERY)
        {
            *asked = Some(Instant::now());
            let done = checklist::place_had(place).done();
            if !done {
                // (Taken back: had again later, it ends then.)
                WAS_DONE.store(false, Ordering::Release);
            } else if !WAS_DONE.load(Ordering::Acquire) {
                drop(asked);
                // (Another one may be guided to by now.)
                if !trip::had(me, place) && to() == Some(place) {
                    stop("the place is done");
                }
                return None;
            }
            drop(asked);
            if me.is_some_and(|me| trip::later(me, place)) {
                return None;
            }
        }
    }
    let me = me?;
    if trip::passed(me, place, Instant::now()) {
        return None;
    }
    if in_circle(&me, place) {
        // (Within it the player looks for it: a trip waits till it is had.)
        if !trip::on() {
            stop("the player is in the circle");
        }
        return None;
    }
    let (turn, far) = bearing(&me, map::circles::shown_at(place));
    let rise = rise(&me, place);
    if far < THERE && rise.is_none() && !trip::on() {
        stop("the player is there");
        return None;
    }
    match GAME_MAP.load(Ordering::Acquire) {
        SET => return None,
        // Begun close by, and the player went away from it: the game shows
        // the way from here on.
        TOO_NEAR if marks_for(place, Some(me)) && host().marks_at_once() => {
            mark_it(place, Some(me));
        }
        _ => {}
    }
    let step = std::f32::consts::TAU / f32::from(STEPS);
    let turn = (turn / step).round().rem_euclid(f32::from(STEPS)) as u16;
    Some(Arrow {
        turn,
        metres: shown_metres(far),
        rise: rise.unwrap_or(0),
        spot: map::spot(place),
    })
}

/// How far, written: "350 m", "1.2 km" (a comma where the language has).
pub(crate) fn far_text(lang: Lang, metres: u32) -> String {
    if metres < 1000 {
        return format!("{metres} m");
    }
    let km = format!("{:.1}", metres as f32 / 1000.0);
    let dot = matches!(
        lang,
        Lang::En | Lang::Ja | Lang::Ko | Lang::ZhHans | Lang::ZhHant
    );
    let km = if dot { km } else { km.replace('.', ",") };
    format!("{km} km")
}

/// The arrow's picture for an output `h` high: a small pill in the
/// notices' look, the arrow in the accent and how far beside it.
///
/// The pill without its arrow is kept for what it shows (how far, the look,
/// the size), and the arrow is laid on it from `apply_marks`: the arrow
/// turning as the camera does paints neither again.
pub fn guide_picture(arrow: Arrow, h: u32) -> Option<Image> {
    picture_of(config(), arrow, h)
}

/// `guide_picture` in `config`'s look.
fn picture_of(config: &super::Config, arrow: Arrow, h: u32) -> Option<Image> {
    super::use_card_look(config);
    let key: PillKey = (
        config.lang,
        super::pal(),
        super::accent_of(config),
        h,
        arrow.metres,
        arrow.rise,
        arrow.spot,
    );
    let mut kept = PILLS.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.get(&key).is_none() {
        let (mut c, r, mark) = pill(config, Arrow { turn: 0, ..arrow }, h, false)?;
        let mask = super::gui::mask(&mut c, r, super::over_scale(h) * 0.9);
        let (w, h) = (c.w, c.h);
        let base = Image {
            width: w,
            height: h,
            pixels: c.finish(),
            mask: Some(mask),
            alpha: None,
        };
        kept.put(key, (base, mark));
    }
    let (base, mark) = kept.get(&key)?;
    let mut image = Image {
        width: base.width,
        height: base.height,
        pixels: base.pixels.clone(),
        mask: base.mask.clone(),
        alpha: base.alpha.clone(),
    };
    let mark = Mark {
        turn: turn_of(arrow.turn, STEPS),
        ..*mark
    };
    drop(kept);
    apply_marks(&mut image.pixels, (image.width, image.height), &[mark]);
    Some(image)
}

/// What a pill without its arrow is painted of: the language, the look,
/// the accent, the output's height, and how far (and up, and where) it
/// shows.
type PillKey = (
    Lang,
    super::Palette,
    paint::Rgb,
    u32,
    u32,
    i32,
    Option<map::Spot>,
);

/// The pills without their arrows painted last, and where the arrow goes.
static PILLS: Mutex<paint::Kept<PillKey, (Image, Mark)>> = Mutex::new(paint::Kept::new(8));

/// `turn` steps of `steps` a turn, in radians clockwise from up.
pub(crate) fn turn_of(turn: u16, steps: u16) -> f32 {
    f32::from(turn) * std::f32::consts::TAU / f32::from(steps)
}

/// How fast an arrow turns at most, in turns a second (250° a second, 25°
/// a tick of the side card): one with far to go (the player ran past what
/// it points to, the camera swung) turns there rather than jumping.
const TURNS_A_SECOND: f32 = 250.0 / 360.0;
/// An arrow not shown for so long shows its way at once again.
const STALE: Duration = Duration::from_secs(1);

/// An arrow's turn as shown, `shown` steps of `steps` a turn, eased towards
/// `target` by `most` steps at most, the shortest way round; at it at once
/// where it is a step away or less.
pub(crate) fn eased(shown: f32, target: u16, steps: u16, most: f32) -> f32 {
    let (n, to) = (f32::from(steps), f32::from(target));
    let d = (to - shown + n / 2.0).rem_euclid(n) - n / 2.0;
    if d.abs() <= 1.0 {
        return to;
    }
    (shown + d.clamp(-most, most)).rem_euclid(n)
}

/// Arrows as they show, each to its row's place: their turns, in steps
/// (eased: `eased`), and when they last turned.
pub(crate) struct Turning {
    rows: Vec<(usize, f32)>,
    at: Option<Instant>,
    /// One was still on its way then.
    moving: bool,
}

impl Turning {
    pub(crate) const fn new() -> Turning {
        Turning {
            rows: Vec::new(),
            at: None,
            moving: false,
        }
    }

    /// Whether one is still on its way `now`: it was as they last turned,
    /// a moment ago (no more once they are not shown).
    pub(crate) fn moving(&self, now: Instant) -> bool {
        let lately = |at: Instant| now.saturating_duration_since(at) < Duration::from_millis(300);
        self.moving && self.at.is_some_and(lately)
    }

    /// Each of `rows` (its place, and the turn it is to have, of `steps` a
    /// turn) as it is to show `now`: eased from how it showed, at once
    /// where the row's place is another one or the arrows did not show
    /// lately. Whether any is still on its way.
    pub(crate) fn turn<'a>(
        &mut self,
        rows: impl Iterator<Item = (usize, &'a mut u16)>,
        steps: u16,
        now: Instant,
    ) -> bool {
        let since = self.at.map(|at| now.saturating_duration_since(at));
        let lately = since.is_some_and(|s| s < STALE);
        // (A late tick turns no further than one a little late would.)
        let secs = since.map_or(0.0, |s| s.as_secs_f32().min(0.2));
        let most = TURNS_A_SECOND * f32::from(steps) * secs;
        let mut was = std::mem::take(&mut self.rows).into_iter();
        let mut moving = false;
        for (place, turn) in rows {
            let target = *turn % steps;
            let shown = match was.next() {
                Some((p, shown)) if p == place && lately => eased(shown, target, steps, most),
                _ => f32::from(target),
            };
            moving |= shown != f32::from(target);
            *turn = (shown.round() as u16) % steps;
            self.rows.push((place, shown));
        }
        self.at = Some(now);
        self.moving = moving;
        moving
    }
}

/// The arrow over the game as it turns.
static GUIDE_TURNING: Mutex<Turning> = Mutex::new(Turning::new());

/// `guide_now`, its arrow turning (`Turning`) rather than jumping to where
/// it points now: what shows over the game.
pub fn guide_shown(me: Option<Here>) -> Option<Arrow> {
    let mut arrow = guide_now(me)?;
    let place = to()?;
    let row = std::iter::once((place, &mut arrow.turn));
    (GUIDE_TURNING.lock().unwrap_or_else(PoisonError::into_inner)).turn(row, STEPS, Instant::now());
    Some(arrow)
}

/// The arrow as it shows over the game, made up (350 m, a little to the
/// right), in `config`'s look for an output `h` high; how round it is.
pub(crate) fn sample(config: &super::Config, h: u32) -> Option<(paint::Canvas, f32)> {
    let arrow = Arrow {
        turn: STEPS / 12,
        metres: 350,
        rise: 0,
        spot: None,
    };
    pill(config, arrow, h, true).map(|(c, r, _)| (c, r))
}

/// The arrow's pill, how round it is, and its arrow (drawn on it when
/// `with_mark`).
fn pill(
    config: &super::Config,
    arrow: Arrow,
    h: u32,
    with_mark: bool,
) -> Option<(paint::Canvas, f32, Mark)> {
    super::use_card_look(config);
    let pal = super::pal();
    let k = super::over_scale(h) * 0.9;
    let text = far_text(config.lang, arrow.metres);
    let f = paint::font(19.0 * k, 600);
    let height = (40.0 * k).round();
    let r = height / 2.0;
    let mut measure = paint::Canvas::new(8, 8)?;
    let text_w = measure.width(&text, f);
    // How far up or down, after a dot, in the accent.
    let up = (arrow.rise != 0).then(|| format!("·  {}", rise_text(config.lang, arrow.rise)));
    let up_w = up.as_ref().map_or(0.0, |t| 8.0 * k + measure.width(t, f));
    // Where it is, after a dot, where it is short enough.
    let at = (arrow.spot.map(|s| format!("·  {}", s.word(config.lang))))
        .map(|t| (8.0 * k + measure.width(&t, f), t))
        .filter(|(w, _)| *w <= SPOT_ROOM * k);
    let at_w = at.as_ref().map_or(0.0, |(w, _)| *w);
    let width = (height + 4.0 * k + text_w + up_w + at_w + 16.0 * k).round();
    let mut c = super::gui::card(width, height, r, k, pal.pill_edge, pal.pill)?;
    let (cx, cy) = (r, r);
    let accent = super::accent_of(config);
    let disc = r - 5.0 * k;
    let mark = Mark {
        at: (cx, cy),
        disc,
        r: disc - 4.0 * k,
        turn: turn_of(arrow.turn, STEPS),
        rise: arrow.rise,
        accent,
    };
    if with_mark {
        mark.draw(&mut c);
    }
    let x = height + 4.0 * k;
    c.text(x, super::small_top(cy, f), &text, f, pal.white);
    let mut x = x + text_w;
    if let Some(up) = up {
        c.text(x + 8.0 * k, super::small_top(cy, f), &up, f, accent);
        x += up_w;
    }
    if let Some((_, at)) = at {
        c.text(x + 8.0 * k, super::small_top(cy, f), &at, f, pal.muted);
    }
    Some((c, r, mark))
}

/// So wide at most (at 1080 lines) where the place is shows in the pill.
const SPOT_ROOM: f32 = 190.0;

/// A disc of `accent`, `disc` round, at `(x, y)`, and on it the arrow which
/// way, `r` long from its middle, turned `turn` radians clockwise from up.
/// With the place up or down (`rise`; 0: neither), the arrow a little
/// smaller and to the left, and a thin arrow up or down to its right.
pub(crate) fn mark(
    c: &mut paint::Canvas,
    (x, y): (f32, f32),
    disc: f32,
    r: f32,
    turn: f32,
    rise: i32,
    accent: paint::Rgb,
) {
    c.disc(x, y, disc, accent);
    let ink = super::gui::on(accent);
    if rise == 0 {
        arrow_3d(c, (x, y), r, turn, ink);
        return;
    }
    arrow_3d(c, (x - disc * 0.22, y), r * 0.78, turn, ink);
    up_or_down(c, (x + disc * 0.5, y), disc * 0.95, rise > 0, ink);
}

/// A mark as `mark` draws it: where, how large its disc and its arrow,
/// which way (radians clockwise from up), up or down, in which accent.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Mark {
    pub(crate) at: (f32, f32),
    pub(crate) disc: f32,
    pub(crate) r: f32,
    pub(crate) turn: f32,
    pub(crate) rise: i32,
    pub(crate) accent: paint::Rgb,
}

impl Mark {
    pub(crate) fn draw(&self, c: &mut paint::Canvas) {
        mark(
            c,
            self.at,
            self.disc,
            self.r,
            self.turn,
            self.rise,
            self.accent,
        );
    }

    /// The pixels it may paint, of a picture `w` x `h`: `[x0, y0, x1, y1]`
    /// (all its shapes' boxes, the arrow's reaching 1.3 times its length,
    /// and the pixel more `Canvas::shape` looks at).
    fn reach(&self, (w, h): (u32, u32)) -> [u32; 4] {
        let m = 1.3 * self.disc.max(self.r) + 3.0;
        let (x, y) = self.at;
        let at = |v: f32, n: u32| (v.max(0.0) as u32).min(n);
        [
            at((x - m).floor(), w),
            at((y - m).floor(), h),
            at((x + m).ceil(), w),
            at((y + m).ceil(), h),
        ]
    }

    /// All it is drawn of, exactly (its numbers' bits).
    fn key(&self) -> [u32; 7] {
        let [r, g, b] = self.accent;
        [
            self.at.0.to_bits(),
            self.at.1.to_bits(),
            self.disc.to_bits(),
            self.r.to_bits(),
            self.turn.to_bits(),
            self.rise.signum() as u32,
            u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b),
        ]
    }
}

/// The marks painted so far, by what they were drawn of and what was
/// under them: their pixels as drawn there. The arrow turns in its steps
/// (and the corner's arrows in theirs), each painted once: room for all of
/// the arrow's and of the card's three rows.
type Sprites = paint::Kept<([u32; 7], Arc<[paint::Rgb]>), Arc<[paint::Rgb]>>;
static SPRITES: Mutex<Sprites> = Mutex::new(paint::Kept::new(
    STEPS as usize + 3 * super::corner::STEPS as usize + 64,
));

/// `marks` drawn, one after the other, on `pixels` (a finished picture
/// `w` x `h`), as `Mark::draw` would on its canvas: each from what was
/// painted of it already for what is under it, else painted now (and
/// kept). A mark's pixels are painted where they are on the picture, on
/// what is under them there, so that they come out the same.
pub(crate) fn apply_marks(pixels: &mut [paint::Rgb], (w, h): (u32, u32), marks: &[Mark]) {
    for m in marks {
        let [x0, y0, x1, y1] = m.reach((w, h));
        if x0 >= x1 || y0 >= y1 {
            continue;
        }
        let (x0, y0, x1, y1) = (x0 as usize, y0 as usize, x1 as usize, y1 as usize);
        let row = w as usize;
        let under: Vec<paint::Rgb> = (y0..y1)
            .flat_map(|y| pixels[y * row + x0..y * row + x1].iter().copied())
            .collect();
        let under: Arc<[paint::Rgb]> = under.into();
        let key = (m.key(), under);
        let mut kept = SPRITES.lock().unwrap_or_else(PoisonError::into_inner);
        let drawn = match kept.get(&key) {
            Some(d) => d.clone(),
            None => {
                let Some(d) = draw_alone(m, &key.1, (x0, y0, x1, y1)) else {
                    continue;
                };
                // (What is under them is mostly the same: kept once.)
                let under = (kept.iter())
                    .find(|((_, u), _)| **u == *key.1)
                    .map_or(key.1, |((_, u), _)| u.clone());
                kept.put((key.0, under), d.clone());
                d
            }
        };
        drop(kept);
        let wide = x1 - x0;
        for (y, from) in (y0..y1).zip(drawn.chunks_exact(wide)) {
            pixels[y * row + x0..y * row + x1].copy_from_slice(from);
        }
    }
}

/// `m` drawn on `under` (what is in `(x0, y0)` to `(x1, y1)` of the
/// picture), on a canvas as far as there, so that each pixel is where it
/// is on the picture: that part of it, drawn.
fn draw_alone(
    m: &Mark,
    under: &[paint::Rgb],
    (x0, y0, x1, y1): (usize, usize, usize, usize),
) -> Option<Arc<[paint::Rgb]>> {
    let mut c = paint::Canvas::new(x1 as u32, y1 as u32)?;
    let wide = x1 - x0;
    {
        let words = c.words();
        for (y, from) in (y0..y1).zip(under.chunks_exact(wide)) {
            for (to, &[r, g, b]) in words[y * x1 + x0..y * x1 + x1].iter_mut().zip(from) {
                *to = u32::from(r) << 16 | u32::from(g) << 8 | u32::from(b);
            }
        }
    }
    m.draw(&mut c);
    let words = c.words();
    let drawn: Vec<paint::Rgb> = (y0..y1)
        .flat_map(|y| words[y * x1 + x0..y * x1 + x1].iter())
        .map(|&px| [(px >> 16) as u8, (px >> 8) as u8, px as u8])
        .collect();
    Some(drawn.into())
}

/// How far `(px, py)` is out over the line from `a` to `b` (to its left
/// going from `a`; below 0 on its right).
fn side((ax, ay): (f32, f32), (bx, by): (f32, f32), px: f32, py: f32) -> f32 {
    let (ex, ey) = (bx - ax, by - ay);
    ((px - ax) * ey - (py - ay) * ex) / ex.hypot(ey).max(1e-3)
}

/// Inside a triangle (below 0), whichever way round its corners go.
fn tri([a, b, c]: [(f32, f32); 3], px: f32, py: f32) -> f32 {
    let one = side(a, b, px, py)
        .max(side(b, c, px, py))
        .max(side(c, a, px, py));
    let two = side(a, c, px, py)
        .max(side(c, b, px, py))
        .max(side(b, a, px, py));
    one.min(two)
}

/// Inside the arrow of `[tip, right, notch, left]` (below 0).
fn whole([tip, right, notch, left]: [(f32, f32); 4], px: f32, py: f32) -> f32 {
    tri([tip, right, notch], px, py).min(tri([tip, notch, left], px, py))
}

/// The arrow as a solid thing lying flat, `r` long from its middle,
/// turned `turn` radians clockwise from up, as seen from above: two faces
/// split along its spine, one lit and one in shade, a light ridge between
/// them, and its thickness under it.
pub(crate) fn arrow_3d(
    c: &mut paint::Canvas,
    (x, y): (f32, f32),
    r: f32,
    turn: f32,
    rgb: paint::Rgb,
) {
    let (dx, dy) = (turn.sin(), -turn.cos());
    let to = |along: f32, aside: f32, (ox, oy): (f32, f32)| {
        (
            x + ox + (dx * along - dy * aside) * r,
            y + oy + (dy * along + dx * aside) * r,
        )
    };
    let corners = |at: (f32, f32)| {
        [
            to(0.95, 0.0, at),
            to(-0.65, 0.55, at),
            to(-0.3, 0.0, at),
            to(-0.65, -0.55, at),
        ]
    };
    let reach = r * 1.3;
    let area = (x - reach, y - reach, x + reach, y + reach);
    // Its thickness, under it.
    let deep = corners((0.0, r * 0.14));
    c.shape(area, rgb, |px, py| whole(deep, px, py));
    let [tip, right, notch, left] = corners((0.0, 0.0));
    // The light from the top left: the face on that side is lit.
    let lit_left = dx - dy > 0.0;
    let light = paint::mix(rgb, [0xff, 0xff, 0xff], 0.5);
    let shade = paint::mix(rgb, [0xff, 0xff, 0xff], 0.12);
    let (l_rgb, r_rgb) = if lit_left {
        (light, shade)
    } else {
        (shade, light)
    };
    c.shape(area, l_rgb, |px, py| tri([tip, notch, left], px, py));
    c.shape(area, r_rgb, |px, py| tri([tip, right, notch], px, py));
    // A thin ridge along the spine.
    let ridge = paint::mix(rgb, [0xff, 0xff, 0xff], 0.72);
    c.line(tip, notch, (r * 0.06).max(0.8), ridge);
}

/// A thin arrow up or down, as "↑" or "↓" are, `h` tall with its middle at
/// `(x, y)`, in `rgb`: a place above the player or under them.
pub(crate) fn up_or_down(
    c: &mut paint::Canvas,
    (x, y): (f32, f32),
    h: f32,
    up: bool,
    rgb: paint::Rgb,
) {
    let way = if up { -1.0 } else { 1.0 };
    let (head, half) = (h * 0.38, h * 0.25);
    let t = (h * 0.11).max(1.3);
    let tip = (x, y + way * h / 2.0);
    let base = y + way * (h / 2.0 - head);
    c.line((x, y - way * (h - t) / 2.0), (x, base), t, rgb);
    c.polygon(&[tip, (x - half, base), (x + half, base)], rgb);
}

/// An arrow as the map's mark of the player has, `r` long from its middle,
/// pointing to `(dx, dy)` (right and down on the picture, one long).
pub(crate) fn pointer(
    c: &mut paint::Canvas,
    (x, y): (f32, f32),
    r: f32,
    dx: f32,
    dy: f32,
    rgb: paint::Rgb,
) {
    let to = |along: f32, aside: f32| {
        (
            x + (dx * along - dy * aside) * r,
            y + (dy * along + dx * aside) * r,
        )
    };
    let [tip, right, notch, left] = [
        to(0.95, 0.0),
        to(-0.65, 0.52),
        to(-0.3, 0.0),
        to(-0.65, -0.52),
    ];
    let side = |(ax, ay): (f32, f32), (bx, by): (f32, f32), px: f32, py: f32| {
        let (ex, ey) = (bx - ax, by - ay);
        ((px - ax) * ey - (py - ay) * ex) / ex.hypot(ey).max(1e-3)
    };
    c.shape((x - r, y - r, x + r, y + r), rgb, |px, py| {
        // Two triangles that meet along the middle.
        let one = side(tip, right, px, py)
            .max(side(right, notch, px, py))
            .max(side(notch, tip, px, py));
        let two = side(tip, notch, px, py)
            .max(side(notch, left, px, py))
            .max(side(left, tip, px, py));
        one.min(two)
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(ahead: (f32, f32)) -> Here {
        Here {
            x: 100.0,
            y: 200.0,
            z: 0.0,
            ahead,
        }
    }

    #[test]
    fn the_arrow_turns_with_the_camera() {
        use std::f32::consts::{FRAC_PI_2, PI};
        let close = |a: f32, b: f32| (a - b).abs() < 1e-4;
        // Looking north: north is ahead, east to the right, west to the
        // left, south behind.
        let north = at((0.0, 1.0));
        let (turn, far) = bearing(&north, (100.0, 300.0));
        assert!(close(turn, 0.0) && close(far, 100.0));
        assert!(close(bearing(&north, (150.0, 200.0)).0, FRAC_PI_2));
        assert!(close(bearing(&north, (50.0, 200.0)).0, -FRAC_PI_2));
        assert!(close(bearing(&north, (100.0, 100.0)).0.abs(), PI));
        // Looking east: north is to the left, south to the right.
        let east = at((1.0, 0.0));
        assert!(close(bearing(&east, (100.0, 300.0)).0, -FRAC_PI_2));
        assert!(close(bearing(&east, (100.0, 100.0)).0, FRAC_PI_2));
        assert!(close(bearing(&east, (300.0, 200.0)).0, 0.0));
        // As here.rs has it from a camera that looks north.
        let (s, c) = 0.2f32.sin_cos();
        let back = [0.0, -c, s];
        let ahead = (-back[0] / c, -back[1] / c);
        assert!(close(bearing(&at(ahead), (100.0, 300.0)).0, 0.0));
    }

    /// An arrow turns to its way the shortest way round, so far a tick at
    /// most, and is there at once a step away; across 0 too.
    #[test]
    fn an_arrow_turns_the_shortest_way() {
        // (In degrees: a step a degree.)
        assert_eq!(eased(350.0, 10, 360, 8.0), 358.0);
        assert_eq!(eased(358.0, 10, 360, 8.0), 6.0);
        assert_eq!(eased(6.0, 10, 360, 8.0), 10.0);
        assert_eq!(eased(10.0, 350, 360, 8.0), 2.0);
        assert_eq!(eased(2.0, 350, 360, 8.0), 354.0);
        // 359° to 1° and back: on over 0, never the long way round.
        assert_eq!(eased(359.0, 1, 360, 8.0), 1.0);
        assert_eq!(eased(1.0, 359, 360, 1.5), 359.5);
        assert_eq!(eased(359.5, 359, 360, 1.5), 359.0);
        assert_eq!(eased(100.0, 101, 360, 0.0), 101.0);
        assert_eq!(eased(90.0, 180, 360, 25.0), 115.0);
        assert_eq!(eased(270.0, 180, 360, 25.0), 245.0);
    }

    /// Rows' arrows turn on from how they showed at 250° a second (so far
    /// a tick, never more for a late one), each the shortest way and past
    /// 0; at once where the row's place is another, the first time, and
    /// after a while unseen.
    #[test]
    fn rows_turn_on_and_snap_when_their_place_changes() {
        let start = Instant::now();
        let ms = |n: u64| start + Duration::from_millis(n);
        let mut t = Turning::new();
        // (72 steps a turn: 5° a step.)
        let mut rows = [(7, 70u16), (8, 10)];
        let turn = |t: &mut Turning, rows: &mut [(usize, u16)], at| {
            t.turn(rows.iter_mut().map(|(p, s)| (*p, s)), 72, at)
        };
        assert!(!turn(&mut t, &mut rows, ms(0)));
        assert_eq!(rows, [(7, 70), (8, 10)]);
        // 100 ms on: 25°, five steps, the shortest way (over 0 for the
        // first, back for the second).
        let mut next = [(7, 10u16), (8, 50)];
        assert!(turn(&mut t, &mut next, ms(100)));
        assert_eq!(next, [(7, 3), (8, 5)]);
        let mut next = [(7, 10u16), (8, 50)];
        assert!(turn(&mut t, &mut next, ms(200)));
        assert_eq!(next, [(7, 8), (8, 0)]);
        // A step away, it is there.
        let mut next = [(7, 9u16), (8, 50)];
        assert!(turn(&mut t, &mut next, ms(300)));
        assert_eq!(next[0], (7, 9));
        // (On its way while it shows, no more once it does not.)
        assert!(t.moving(ms(350)) && !t.moving(ms(700)));
        // A tick late turns no further than one 200 ms late.
        let mut next = [(7, 9u16), (8, 50)];
        assert!(turn(&mut t, &mut next, ms(900)));
        assert_eq!(next[1], (8, 72 - 5 - 10));
        // Another place in a row: its own way at once.
        let mut next = [(7, 9u16), (3, 40)];
        assert!(!turn(&mut t, &mut next, ms(950)));
        assert_eq!(next, [(7, 9), (3, 40)]);
        // Unseen a while: at once.
        let mut next = [(7, 45u16), (3, 40)];
        assert!(!turn(&mut t, &mut next, ms(5000)));
        assert_eq!(next, [(7, 45), (3, 40)]);
    }

    /// Where a place is follows how far up it is, where it fits; else it
    /// comes before how far up, in every language.
    #[test]
    fn where_it_is_follows_how_far() {
        let mut c = paint::Canvas::new(8, 8).unwrap();
        let f = paint::font(13.0, 400);
        let roof = Some(map::Spot::Roof);
        assert_eq!(
            far_line(&mut c, Lang::En, (40, Some(12), roof), f, 400.0),
            "40 m · ↑ 12 m · On a roof"
        );
        assert_eq!(
            far_line(&mut c, Lang::Pl, (40, Some(12), roof), f, 110.0),
            "40 m · Na dachu"
        );
        assert_eq!(
            far_line(&mut c, Lang::En, (40, Some(-5), None), f, 400.0),
            "40 m · ↓ 5 m"
        );
        // In the corner's row (at 1080 lines, 308 wide at its narrowest):
        // where it is always shows whole.
        for lang in Lang::ALL {
            for s in map::Spot::ALL {
                let line = far_line(&mut c, lang, (1_200, Some(-120), Some(s)), f, 308.0);
                assert!(line.ends_with(s.word(lang)), "{lang:?}: {line}");
            }
        }
    }

    /// The pill from what is kept, its arrow laid on it, is the pill
    /// painted whole with its arrow: at every turn, up, down and level,
    /// at several sizes, the first time and again.
    #[test]
    fn the_kept_pill_is_the_one_painted_whole() {
        let config = crate::Config::default();
        let cases = [
            (350, 0, None),
            (40, 12, Some(map::Spot::Roof)),
            (1_200, -30, None),
        ];
        for h in [720, 1080, 2160] {
            for (metres, rise, spot) in cases {
                let every = if h == 1080 { 1 } else { 7 };
                for turn in (0..STEPS).step_by(every) {
                    let arrow = Arrow {
                        turn,
                        metres,
                        rise,
                        spot,
                    };
                    let (c, r, _) = pill(&config, arrow, h, true).unwrap();
                    let (w, ch) = (c.w, c.h);
                    let whole = c.finish();
                    for _ in 0..2 {
                        let kept = picture_of(&config, arrow, h).unwrap();
                        assert_eq!((kept.width, kept.height), (w, ch));
                        assert!(kept.pixels == whole, "{h} {arrow:?}");
                        assert_eq!(kept.mask, Some(crate::rounded_mask(w, ch, r)));
                    }
                }
            }
        }
    }

    #[test]
    fn how_far_is_written() {
        // Each metre under 10 m, then by 10 m.
        assert_eq!(shown_metres(0.2), 1);
        assert_eq!(shown_metres(1.4), 1);
        assert_eq!(shown_metres(3.0), 3);
        assert_eq!(shown_metres(8.6), 9);
        assert_eq!(shown_metres(9.4), 9);
        assert_eq!(shown_metres(9.6), 10);
        assert_eq!(shown_metres(14.9), 10);
        assert_eq!(shown_metres(15.0), 20);
        assert_eq!(shown_metres(26.0), 30);
        assert_eq!(shown_metres(346.0), 350);
        assert_eq!(shown_metres(994.0), 990);
        assert_eq!(shown_metres(996.0), 1000);
        assert_eq!(shown_metres(1_249.0), 1_200);
        assert_eq!(far_text(Lang::En, 350), "350 m");
        assert_eq!(far_text(Lang::En, 1_200), "1.2 km");
        assert_eq!(far_text(Lang::Pl, 12_300), "12,3 km");
        assert_eq!(far_text(Lang::Pl, 7), "7 m");
        assert_eq!(rise_text(Lang::En, 12), "↑ 12 m");
        assert_eq!(rise_text(Lang::En, -5), "↓ 5 m");
        assert_eq!(far_and_rise(Lang::En, 10, Some(30)), "10 m · ↑ 30 m");
        assert_eq!(far_and_rise(Lang::En, 40, None), "40 m");
    }
}

/// How the arrow shows a place up or down, as a picture to look at: the
/// guide's pill and a row of what is nearby, level, 30 m up and 20 m (and
/// 50 m) down, at the real size and three times as large.
#[cfg(test)]
mod height_pictures {
    use super::*;
    use crate::{Config, accent_of, notice_card, pal, rounded_mask, use_look};

    fn look() -> Config {
        let c = Config {
            lang: Lang::Pl,
            ..Config::default()
        };
        use_look(&c);
        c
    }

    /// The guide's pill, as over the game, at `(x0, y0)` of `big`; how high.
    fn pill_at(big: &mut paint::Canvas, (x0, y0): (f32, f32), h: u32, arrow: Arrow) -> f32 {
        let (mut c, r, _) = pill(&look(), arrow, h, true).unwrap();
        let mask = rounded_mask(c.w, c.h, r);
        big.paste_masked(x0, y0, &mut c, &mask);
        c.h as f32
    }

    /// What is nearby, in the corner, with one place, as `corner::nearby`
    /// draws it, at `(x0, y0)` of `big`; how high.
    fn row_at(
        big: &mut paint::Canvas,
        (x0, y0): (f32, f32),
        k: f32,
        (metres, rise, spot): (u32, i32, Option<map::Spot>),
        turn: u16,
    ) -> f32 {
        let cfg = look();
        let pal = pal();
        let accent = accent_of(&cfg);
        let (width, pad, row) = ((380.0 * k).round(), 14.0 * k, 46.0 * k);
        let height = (pad * 2.0 + 26.0 * k + row).round();
        let mut cv = notice_card(width, height, 16.0 * k, k, pal.pill_edge, pal.pill).unwrap();
        let head_f = paint::font(14.0 * k, 700);
        let name_f = paint::font(16.0 * k, 600);
        let far_f = paint::font(13.0 * k, 400);
        let head = format!("{} · 100 m", checklist::word(cfg.lang, "@near_title"));
        cv.text(pad, pad, &head, head_f, accent);
        let r = 16.0 * k;
        let (cx, cy) = (pad + r, pad + 26.0 * k + row / 2.0);
        let a = f32::from(turn) * std::f32::consts::TAU / f32::from(STEPS);
        mark(&mut cv, (cx, cy), r, r - 5.0 * k, a, rise, accent);
        let x = pad + 2.0 * r + 12.0 * k;
        cv.text(x, cy - 20.0 * k, "Wieża ciśnień", name_f, pal.white);
        let what = (metres, Some(rise).filter(|&r| r != 0), spot);
        let far = far_line(&mut cv, cfg.lang, what, far_f, width - x - pad);
        cv.text(x, cy + 1.0 * k, &far, far_f, pal.muted);
        let mask = rounded_mask(cv.w, cv.h, 16.0 * k);
        big.paste_masked(x0, y0, &mut cv, &mask);
        height
    }

    /// A dark, blurred ground, as a night street behind the overlay.
    fn backdrop(c: &mut paint::Canvas) {
        let (w, h) = (c.w as f32, c.h as f32);
        let (top, foot) = ([0x26, 0x2f, 0x3c], [0x16, 0x18, 0x17]);
        for y in 0..c.h {
            let rgb = paint::mix(top, foot, y as f32 / h);
            c.rect(0.0, y as f32, w, y as f32 + 1.0, rgb);
        }
        let lights = [
            [0x8a, 0x5a, 0x2e],
            [0x2e, 0x5a, 0x66],
            [0x4a, 0x4a, 0x52],
            [0x6a, 0x30, 0x3a],
            [0x30, 0x3a, 0x30],
        ];
        let mut seed = 0x2545_f491u32;
        let mut next = move |n: f32| {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 10_000) as f32 / 10_000.0 * n
        };
        for i in 0..90 {
            let (x, y, r) = (next(w), next(h), 12.0 + next(110.0));
            let rgb = paint::mix(foot, lights[i % lights.len()], 0.35 + next(0.5));
            c.disc(x, y, r, rgb);
        }
        c.blur((0.0, 0.0, w, h), 26.0);
    }

    /// Writes `wariant-C.png` into `HEIGHT_PNG` (a folder; by default the
    /// builds' folder of pictures).
    #[test]
    #[ignore = "writes a picture to look at"]
    fn up_and_down_as_a_picture() {
        let dir = std::env::var_os("HEIGHT_PNG").map_or_else(
            || std::env::temp_dir().join("local-achievements-pictures"),
            std::path::PathBuf::from,
        );
        std::fs::create_dir_all(&dir).unwrap();
        let states = [
            ("Na poziomie", (40, 0, None), (60, 0, None)),
            ("Wyżej o 30 m", (10, 30, None), (60, 30, None)),
            (
                "Niżej o 20 m (rząd: 50 m)",
                (20, -20, None),
                (60, -50, None),
            ),
            (
                "Na dachu (bez wysokości)",
                (10, 0, Some(map::Spot::Roof)),
                (60, 0, Some(map::Spot::Roof)),
            ),
            (
                "Wyżej o 12 m, w garażu",
                (40, 12, Some(map::Spot::Garage)),
                (60, 12, Some(map::Spot::Garage)),
            ),
        ];
        let (w, h) = (6600u32, 1100u32);
        let mut big = paint::Canvas::new(w, h).unwrap();
        backdrop(&mut big);
        let (white, grey) = ([0xf2, 0xf2, 0xf2], [0xb8, 0xbc, 0xc4]);
        let title = "Wariant C: płaska strzałka 3D, obok w kółku cienka strzałka w górę lub w dół";
        big.text(40.0, 24.0, title, paint::font(40.0, 800), white);
        let mut y = 100.0;
        for (m, label) in [
            (1.0, "Prawdziwa wielkość (1920x1080)"),
            (3.0, "Trzy razy większe"),
        ] {
            big.text(40.0, y, label, paint::font(26.0, 700), white);
            y += 46.0;
            let col = 60.0 + 420.0 * m;
            let mut bottom: f32 = y;
            for (i, (name, guide, near)) in states.iter().enumerate() {
                let x = 40.0 + 20.0 * m + i as f32 * col;
                big.text(x, y, name, paint::font(18.0 * m.min(1.5), 700), grey);
                let mut at = y + 34.0 * m.min(1.5) + 14.0 * m;
                let arrow = Arrow {
                    turn: STEPS / 12,
                    metres: guide.0,
                    rise: guide.1,
                    spot: guide.2,
                };
                at += pill_at(&mut big, (x, at), (1080.0 * m) as u32, arrow) + 26.0 * m;
                at += row_at(&mut big, (x, at), m, *near, STEPS - 10);
                bottom = bottom.max(at);
            }
            y = bottom + 40.0;
        }
        assert!(y <= h as f32, "{y}");
        crate::welcome::tests_png(&dir.join("wariant-C.png"), w, h, &big.finish());
    }
}
