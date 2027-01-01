//! The place guided to, set as the destination on the game's own map, so
//! that the game draws the way there along its streets, where the game can
//! not simply be asked for that (`straight`). It is done nearly as
//! a player does it, by the pad: the game's map is opened by its own button
//! (or chosen in the game's menu, where that does nothing), the map's cursor
//! put on the place at once (`leap`) or steered there by the stick, the
//! destination chosen there and the map left again. All of it is behind the
//! page's picture of the game: the map is opened as the page's own is moved
//! or a place is chosen there, the cursor taken along (`aim`), so that all
//! that is left is a press; and it is left as soon as the place is set. It
//! is never opened once the page is shut.
//!
//! Where the cursor is kept is of one build of the game (1.0.2.1); on
//! another it does not follow the stick, the map is left as it was, and it
//! is not tried again.
//!
//! The pad is the one the game reads (`input`), which asks for it once a
//! frame: the cursor is steered by where it is now, not by the clock.

use std::sync::atomic::{AtomicBool, AtomicU8, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Where the map's cursor is in the world: x and y, in the game's image.
const CURSOR: usize = 0x74e_1780;
/// The world is this large at the most, each way.
const WORLD: f32 = 16_000.0;

/// The pad's buttons, as the game reads them.
pub const MENU: u32 = 0x1;
/// Opens the game's map at once.
pub const VIEW: u32 = 0x2;
const CHOOSE: u32 = 0x4;
pub const BACK: u32 = 0x8;

const fn ms(n: u64) -> Duration {
    Duration::from_millis(n)
}

/// How long a button is down.
const PRESS: Duration = ms(100);
/// How long the game may take to pause.
const PAUSES: Duration = ms(3500);
/// The map's own button pauses it within 0.15 s, or once a weapon is
/// lowered, up to 2 s later; or does nothing.
const NO_MAP: Duration = ms(2500);
/// The map opened by it has its cursor on the player once the game stands
/// for 0.3 s, and takes the stick and a button after 0.5 to 0.75 s.
const TAKES: Duration = ms(850);
/// Its clocks standing for so long, the game paused.
const STANDS: Duration = ms(250);
/// The menu is there and takes a button once the game stands for so long
/// (it took one after 500 ms, and none after 400).
const MENU_THERE: Duration = ms(700);
/// The same where a place is only aimed at: a page shut at once is not to
/// wait for the map.
const AIM_FROM: Duration = ms(900);
const LOOKS: Duration = ms(250);
/// A place chosen for so long is only looked at: the game's map is not kept
/// open for it.
const ONLY_LOOKS: Duration = ms(12_000);
/// Another place may be chosen so soon after one.
const NEXT: Duration = ms(3000);
/// What the page has chosen as it opens is there by then.
const SETTLES: Duration = ms(600);
/// The map can be left by Menu once its cursor follows the stick, or so
/// long after it was put on the player (Menu pressed as the map opens is
/// lost).
const MAP_LEAVES: Duration = ms(500);
/// How long the map may take to open; and when it surely has, where the
/// cursor was at the player already.
const OPENS: Duration = ms(4000);
const OPENED: Duration = ms(1500);
/// The cursor has to have moved so long after the stick was (the map takes
/// the stick some 0.3 s after its cursor was put on the player).
const FOLLOWS: Duration = ms(1500);
/// The longest it is steered.
const STEERS: Duration = ms(12_000);
/// The longest all of it takes before the map is left.
const ALL: Duration = ms(25_000);
/// The stick at rest before the destination is chosen, and the time the
/// map takes to have it.
const RESTS: Duration = ms(100);
const CHOSEN: Duration = ms(100);
/// Between two presses to leave, and how many there are at the most. (From
/// the map the game went on 0.6 to 0.8 s after Menu.)
const LEAVES: Duration = ms(1200);
const BACKS: u32 = 4;

/// So close, in metres, it is there; and close enough when time is up.
const THERE: f32 = 4.0;
const NEAR: f32 = 25.0;
/// The destination chosen again where it is would be taken away: it is first
/// put so far beside.
const ASIDE: f32 = 120.0;
/// Farther than this the cursor is put there at once, tried for so long: the
/// map takes it with the stick, some 0.3 s after it opened.
const LEAPS: f32 = 40.0;
const LEAPS_FOR: Duration = ms(1000);
/// A place only aimed at is gone to once the page has rested on it for so
/// long: at once, and not after the page's map all the way it is moved.
const STILL: Duration = ms(200);
/// Farther than this the map is zoomed out on the way, up to a cursor that
/// goes so fast (metres a second, the stick all the way).
const FAR: f32 = 900.0;
const FAST: f32 = 7000.0;
/// Closer than this it is zoomed in, down to one so slow.
const CLOSE: f32 = 250.0;
const SLOW: f32 = 500.0;
/// The least the stick is moved (less does nothing).
const LEAST: f32 = 0.42;

/// What the pad is to be.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Pad {
    pub buttons: u32,
    /// The left trigger (zooms out) and the right one (zooms in).
    pub out: f32,
    pub into: f32,
    /// The left stick: right and up.
    pub stick: (f32, f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Step {
    /// The game's menu is opened, or is there.
    Menu,
    MenuThere,
    /// Its map opens; or it does by its own button.
    Map,
    Opens,
    Steer,
    Rest,
    Choose,
    /// Back to the game, so many presses so far.
    Back(u32),
}

/// Where the game is as it begins.
#[derive(Debug, Clone, Copy, PartialEq)]
enum From {
    /// (Never over the player's game any more: only the tests begin there.)
    #[cfg_attr(not(test), allow(dead_code))]
    Play,
    Menu,
    /// Its map was opened by its own button, the cursor there till then.
    Opens(Option<(f32, f32)>),
    /// The map is there, `direct`ly or from the menu.
    Map(bool),
}

/// What is seen of the game.
#[derive(Debug, Clone, Copy)]
struct Seen {
    now: Instant,
    cursor: Option<(f32, f32)>,
    /// Its clocks run, or how long all stand.
    runs: bool,
    stood: Duration,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    Set,
    /// The cursor is at the place, which is not asked for (yet).
    Aimed,
    /// Why it is not.
    Not(&'static str),
}

struct Run {
    /// Where it goes: the place last, before it perhaps one beside it.
    to: Vec<(f32, f32)>,
    /// That place.
    place: Option<(f32, f32)>,
    /// It ends on the game's map: the game is paused for the page, which
    /// lets it go on.
    stays: bool,
    /// The map was opened by its own button: Back leaves it for the game.
    direct: bool,
    /// The place is asked for; else the cursor is only taken there.
    chooses: bool,
    /// It is only aimed at, and the page is shut: it ends as soon as the
    /// game can go on.
    over: bool,
    step: Step,
    since: Instant,
    began: Instant,
    /// When the map's cursor was put on the player.
    put: Instant,
    /// The cursor as the map was chosen, and as the steering began.
    was: Option<(f32, f32)>,
    /// The last look at it while steered: when, where, and what the pad was
    /// made then.
    looked: Option<(Instant, (f32, f32), Pad)>,
    /// How fast it goes with the stick all the way, in metres a second.
    speed: f32,
    /// Puts the cursor (seen there) on a place at once, if it can.
    leap: fn((f32, f32), (f32, f32)) -> bool,
    /// How many times it may still be steered again.
    again: u32,
    end: End,
}

fn far(a: (f32, f32), b: (f32, f32)) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

impl Run {
    fn new(to: Vec<(f32, f32)>, from: From, now: Instant) -> Run {
        Run {
            place: to.last().copied(),
            stays: from != From::Play,
            direct: !matches!(from, From::Menu | From::Map(false)),
            chooses: true,
            over: false,
            to,
            step: match from {
                From::Play => Step::Menu,
                From::Menu => Step::MenuThere,
                From::Opens(_) => Step::Opens,
                From::Map(_) => Step::Steer,
            },
            since: now,
            began: now,
            put: now,
            was: match from {
                From::Opens(was) => was,
                _ => None,
            },
            looked: None,
            speed: 600.0,
            leap: crate::leap::leap,
            again: 5,
            end: End::Not("the game did not go on"),
        }
    }

    /// The cursor is only taken to `to`.
    fn aim(to: (f32, f32), from: From, now: Instant) -> Run {
        let mut run = Run::new(vec![to], from, now);
        run.chooses = false;
        run
    }

    /// Another way from where it is by now.
    fn turn(&mut self, to: Vec<(f32, f32)>, chooses: bool, now: Instant) {
        (self.place, self.to) = (to.last().copied(), to);
        self.chooses = chooses;
        (self.again, self.began) = (5, now);
        if matches!(self.step, Step::Steer | Step::Rest) {
            self.looked = None;
            self.was = None;
            self.go(Step::Steer, now);
        }
    }

    fn go(&mut self, step: Step, now: Instant) {
        let (took, all) = (now - self.since, now - self.began);
        tracing::debug!(from = ?self.step, ?took, ?all, "marking");
        (self.step, self.since) = (step, now);
    }

    fn fail(&mut self, why: &'static str, now: Instant) {
        self.end = End::Not(why);
        self.go(Step::Back(0), now);
    }

    /// What the pad is now; None once it is over.
    fn next(&mut self, seen: Seen) -> Option<Pad> {
        let now = seen.now;
        let for_ = now.saturating_duration_since(self.since);
        let press = |buttons: u32| Pad {
            buttons: if for_ <= PRESS { buttons } else { 0 },
            ..Pad::default()
        };
        let leaves = matches!(self.step, Step::Menu | Step::MenuThere | Step::Back(_));
        if !leaves && now.saturating_duration_since(self.began) > ALL {
            self.fail("it took too long", now);
            return Some(Pad::default());
        }
        // Only aimed at, the page shut: the game goes on, but not as its map
        // opens.
        let opens = match self.step {
            Step::Map => true,
            Step::Steer | Step::Rest => {
                let moved = self
                    .was
                    .zip(seen.cursor)
                    .is_none_or(|(a, b)| far(a, b) > 1.0);
                !moved && now.saturating_duration_since(self.put) < MAP_LEAVES
            }
            _ => false,
        };
        let opens = opens && !self.direct;
        if self.over && !self.chooses && !opens && !matches!(self.step, Step::Back(_)) {
            self.end = End::Not("the page was shut");
            return None;
        }
        match self.step {
            Step::Menu => {
                self.was = self.was.or(seen.cursor);
                if for_ > PRESS && seen.stood >= STANDS {
                    let there = if self.direct {
                        Step::Opens
                    } else {
                        Step::MenuThere
                    };
                    self.go(there, now);
                } else if self.direct && for_ > NO_MAP && seen.runs {
                    self.direct = false;
                    self.go(Step::Menu, now);
                } else if for_ > PAUSES {
                    // (Nothing opened: nothing to leave.)
                    self.end = End::Not("the game did not pause");
                    return None;
                }
                Some(press(if self.direct { VIEW } else { MENU }))
            }
            Step::MenuThere => {
                if seen.runs {
                    self.end = End::Not("the game went on");
                    return None;
                }
                let from = if self.chooses { MENU_THERE } else { AIM_FROM };
                if seen.stood >= from {
                    self.was = seen.cursor;
                    self.go(Step::Map, now);
                    if self.stays {
                        crate::pause::map_opened();
                    }
                }
                Some(Pad::default())
            }
            Step::Map => {
                let put = seen.cursor.is_some() && seen.cursor != self.was;
                if for_ > PRESS && (put || for_ > OPENED && seen.cursor.is_some()) {
                    self.put = now;
                    self.steers(seen);
                } else if for_ > OPENS {
                    self.fail("the map did not open", now);
                }
                Some(press(CHOOSE))
            }
            Step::Opens => {
                if seen.runs {
                    self.end = End::Not("the game went on");
                    return None;
                }
                let put = self.was.zip(seen.cursor).is_some_and(|(a, b)| a != b);
                if put || seen.stood >= TAKES && seen.cursor.is_some() {
                    self.put = now;
                    self.steers(seen);
                } else if for_ > OPENS {
                    self.fail("the map did not open", now);
                }
                Some(Pad::default())
            }
            Step::Steer => Some(self.steer(seen, for_)),
            Step::Rest => {
                if for_ > RESTS {
                    // It may have gone on a little: steered once more.
                    let off = seen.cursor.zip(self.to.first().copied());
                    let off = off.is_some_and(|(at, to)| far(at, to) > THERE * 1.5);
                    if off && self.again > 0 {
                        self.again -= 1;
                        self.looked = None;
                        self.go(Step::Steer, now);
                    } else if self.chooses {
                        if seen.stood >= TAKES {
                            self.go(Step::Choose, now);
                        }
                    } else {
                        self.end = End::Aimed;
                        return None;
                    }
                }
                Some(Pad::default())
            }
            Step::Choose => {
                if for_ > PRESS + CHOSEN {
                    self.to.remove(0);
                    if self.to.is_empty() {
                        self.end = End::Set;
                        if self.stays {
                            return None;
                        }
                        self.go(Step::Back(0), now);
                    } else {
                        self.steers(seen);
                    }
                }
                Some(press(CHOOSE))
            }
            Step::Back(n) => {
                // (Back would leave a map opened by its own button for the
                // game, which the page still holds.)
                let stays = self.stays && (self.direct || n > 0 && for_ > LEAVES);
                if seen.runs || stays {
                    return None;
                }
                if n == 0 || for_ > LEAVES {
                    if n >= BACKS {
                        self.end = End::Not("the game did not go on");
                        return None;
                    }
                    self.go(Step::Back(n + 1), now);
                    return Some(Pad {
                        buttons: self.leaves_by(n + 1),
                        ..Pad::default()
                    });
                }
                Some(press(self.leaves_by(n)))
            }
        }
    }

    /// Menu leaves the map and the menu at once; Back one of them, where
    /// the menu is to stay or Menu did nothing, and a map opened by its own
    /// button.
    fn leaves_by(&self, n: u32) -> u32 {
        let menu = if self.direct { n == 2 } else { n <= 1 };
        if menu && !self.stays { MENU } else { BACK }
    }

    /// The cursor is steered from where it is.
    fn steers(&mut self, seen: Seen) {
        self.was = seen.cursor;
        self.looked = None;
        self.go(Step::Steer, seen.now);
    }

    fn steer(&mut self, seen: Seen, for_: Duration) -> Pad {
        let now = seen.now;
        let (Some(at), Some(&to)) = (seen.cursor, self.to.first()) else {
            self.fail("where the cursor is is not known", now);
            return Pad::default();
        };
        if !self.chooses && for_ < STILL {
            return Pad::default();
        }
        let left = far(at, to);
        if left <= THERE && self.chooses && self.was.is_none() && self.looked.is_none() {
            // It was taken there before, and rests.
            self.go(Step::Choose, now);
            return Pad::default();
        }
        if left <= THERE || for_ > STEERS && left <= NEAR {
            self.go(Step::Rest, now);
            return Pad::default();
        }
        if for_ > STEERS {
            self.fail("the cursor did not get there", now);
            return Pad::default();
        }
        if for_ > FOLLOWS && self.was.is_some_and(|was| far(was, at) < 1.0) {
            self.fail(STUCK, now);
            return Pad::default();
        }
        if left > LEAPS && for_ < LEAPS_FOR && (self.leap)(at, to) {
            // (Hardly pushed: the map takes it, and goes on by next to nothing.)
            let way = |d: f32| d / left * TOUCH;
            return Pad {
                stick: (way(to.0 - at.0), way(to.1 - at.1)),
                ..Pad::default()
            };
        }
        // How fast it goes, by how far it got since it was last looked at.
        let pushed = match self.looked {
            Some((when, was, pad)) => {
                let time = now.saturating_duration_since(when).as_secs_f32();
                if time < 0.012 {
                    // (Asked twice in a frame.)
                    return pad;
                }
                let pushed = pad.stick.0.hypot(pad.stick.1);
                let speed = far(was, at) / time / pushed.max(LEAST);
                if speed > 20.0 {
                    self.speed += (speed.min(20_000.0) - self.speed) * 0.3;
                }
                pushed
            }
            None => 0.0,
        };
        // Slower as it comes near: what is left takes 0.15 s.
        let want = (left / (self.speed * 0.15)).clamp(LEAST, 1.0);
        // (Not all at once: the map's cursor gathers speed.)
        let pad = self.push(at, to, want.min(pushed.max(LEAST) + 0.2), left);
        self.looked = Some((now, at, pad));
        pad
    }

    fn push(&self, at: (f32, f32), to: (f32, f32), push: f32, left: f32) -> Pad {
        let way = |d: f32| d / left.max(0.01) * push;
        Pad {
            buttons: 0,
            out: f32::from(u8::from(left > FAR && self.speed < FAST)),
            into: f32::from(u8::from(left < CLOSE && self.speed > SLOW)),
            stick: (way(to.0 - at.0), way(to.1 - at.1)),
        }
    }
}

/// The stick pushed just enough for the map to take it.
const TOUCH: f32 = 0.35;

/// Why it is not tried again: this is another build of the game.
const STUCK: &str = "the cursor does not follow the stick";

struct State {
    /// The place to be set, once it can be.
    wanted: Option<(f32, f32)>,
    run: Option<Run>,
    /// The one asked for last, set by now or not; None: none is.
    goal: Option<(f32, f32)>,
    /// The one set last, and how long the game had gone on by then.
    last: Option<(f32, f32)>,
    at: Option<u64>,
    /// The game's map was left open behind the page, when the game had gone
    /// on for so long.
    on_map: Option<u64>,
    /// The place chosen on the page, and the one the cursor was taken to.
    aim: Option<(f32, f32)>,
    /// Since when one is chosen without a break.
    aims_from: Option<Instant>,
    aimed: Option<(f32, f32)>,
    /// The map's cursor before the map was opened for the page.
    before: Option<(f32, f32)>,
    /// When the page was opened, and what it had chosen then: only another
    /// place takes the game's map before it is guided to.
    opened: Option<Instant>,
    first: Option<(f32, f32)>,
    /// When the game's map was last needed.
    needed: Option<Instant>,
    /// When another place was chosen, or the page's map moved, last.
    turned: Option<Instant>,
}

impl State {
    /// Where the game is, paused for the page `by_map` or by its menu, when
    /// it had gone on for so long.
    fn from(&mut self, by_map: bool, played: u64) -> From {
        if self.on_map.take() == Some(played) {
            From::Map(by_map)
        } else if by_map {
            From::Opens(self.before)
        } else {
            From::Menu
        }
    }

    /// Whether `to` is on the game's map for sure: it was set last, and the
    /// game did not go on since.
    fn still(&self, to: (f32, f32), played: Option<u64>) -> bool {
        self.last == Some(to) && played.is_some() && self.at == played
    }

    /// The way to `to`: where it may be the destination already (which a
    /// press would take away), by a place beside it.
    fn way(&self, to: (f32, f32)) -> Vec<(f32, f32)> {
        let mut way = vec![to];
        if self.last.is_some_and(|last| far(last, to) < 2.0 * NEAR) {
            way.insert(0, (to.0 - ASIDE.copysign(to.0), to.1));
        }
        way
    }

    /// Another place is chosen on the page than as it was opened, and than
    /// the one set last.
    fn chosen(&self) -> bool {
        let same = |to: Option<(f32, f32)>| {
            (self.aim.zip(to)).is_some_and(|(aim, to)| far(aim, to) < NEAR)
        };
        !GIVEN_UP.load(Ordering::Acquire)
            && self.aim.is_some()
            && !same(self.first)
            && !same(self.last)
    }

    /// The cursor is to be taken to the place chosen on the page.
    fn aims(&self, played: u64) -> bool {
        let there = self.on_map == Some(played) && self.aimed == self.aim;
        // (Not for a page's tab only gone by.)
        let looks = self.aims_from.is_some_and(|at| at.elapsed() >= LOOKS);
        self.run.is_none() && looks && self.aim.is_some() && !there
    }

    /// `to` is asked for. One being set just now, or there already, is not
    /// set again; whether it is there.
    fn ask(&mut self, to: Option<(f32, f32)>, played: Option<u64>) -> bool {
        self.goal = to;
        self.wanted = to;
        let Some(to) = to else {
            return false;
        };
        let still = self.still(to, played);
        let way = self.way(to);
        if let Some(run) = &mut self.run {
            if run.chooses {
                if run.place == Some(to) {
                    self.wanted = None;
                }
                return false;
            }
            // The cursor is on its way there, or somewhere else.
            if !still {
                let at = run.step;
                tracing::info!(?at, x = to.0, y = to.1, "setting the destination");
                run.turn(way, true, Instant::now());
            }
            self.wanted = None;
            return still;
        }
        if still {
            self.wanted = None;
        }
        still
    }
}

static STATE: Mutex<State> = Mutex::new(State {
    wanted: None,
    run: None,
    goal: None,
    last: None,
    at: None,
    on_map: None,
    aim: None,
    aims_from: None,
    aimed: None,
    before: None,
    opened: None,
    first: None,
    needed: None,
    turned: None,
});
/// A place is chosen on the page (as cheap as a load).
static AIMS: AtomicBool = AtomicBool::new(false);
/// Something is wanted or under way (as cheap as a load).
const NOTHING: u8 = 0;
const WANTED: u8 = 1;
const RUNS: u8 = 2;
static IS: AtomicU8 = AtomicU8::new(NOTHING);
/// Not tried any more.
static GIVEN_UP: AtomicBool = AtomicBool::new(false);

fn state() -> std::sync::MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(PoisonError::into_inner)
}

/// `to` is to be the destination; None: no more.
pub fn want(to: Option<(f32, f32)>) {
    if crate::straight::will() {
        return crate::straight::want(to);
    }
    if GIVEN_UP.load(Ordering::Acquire) {
        if to.is_some() {
            larp_achievements::on_game_map(false);
        }
        return;
    }
    let mut s = state();
    if s.ask(to, crate::pause::played_ms()) {
        larp_achievements::on_game_map(true);
    }
    if s.run.is_none() {
        let is = if s.wanted.is_some() { WANTED } else { NOTHING };
        IS.store(is, Ordering::Release);
    }
}

/// A place waits to be set.
pub fn wanted() -> bool {
    IS.load(Ordering::Acquire) == WANTED
}

/// It is under way: the game's pad is ours.
pub fn runs() -> bool {
    IS.load(Ordering::Acquire) == RUNS
}

/// Whether the game is to be paused by its map, which is about to open: a
/// place may be set there.
pub fn by_map() -> bool {
    let by = larp_achievements::sets_on_game_map()
        && !GIVEN_UP.load(Ordering::Acquire)
        && !crate::straight::will()
        && !crate::input::aims();
    if by {
        state().before = cursor();
    }
    by
}

/// A place waits and can be set: it begins, with the game paused for the
/// page, `by_map` or by its menu.
pub fn begin(by_map: bool) {
    let mut s = state();
    let Some(to) = s.wanted.take() else {
        return;
    };
    let way = s.way(to);
    // (The game went on since: its map is not there any more.)
    let played = crate::pause::PLAYED.load(Ordering::Acquire);
    let from = s.from(by_map, played);
    tracing::info!(?from, x = to.0, y = to.1, "setting the destination");
    s.run = Some(Run::new(way, from, Instant::now()));
    IS.store(RUNS, Ordering::Release);
}

/// `to` is chosen on the page, and may be asked for next; None: none is.
pub fn aim(to: Option<(f32, f32)>) {
    let to = to.filter(|_| !GIVEN_UP.load(Ordering::Acquire) && !crate::straight::will());
    let mut s = state();
    if s.aim.is_some() && s.aim == s.last {
        // (The card of the place just set is closed: that chooses none.)
        s.first = to;
    }
    s.aim = to;
    s.turned = Some(Instant::now());
    if s.opened.is_some_and(|at| at.elapsed() < SETTLES) {
        s.first = to;
    }
    s.aims_from = to.and(s.aims_from.or_else(|| Some(Instant::now())));
    AIMS.store(to.is_some(), Ordering::Release);
    if let (Some(to), Some(run)) = (to, &mut s.run)
        && !run.chooses
        && !run.over
    {
        run.turn(vec![to], false, Instant::now());
    }
}

/// A place is chosen on the page.
pub fn aims() -> bool {
    AIMS.load(Ordering::Acquire)
}

/// The page is opened.
pub fn opened() {
    let mut s = state();
    s.opened = Some(Instant::now());
    s.first = s.aim;
}

/// The game's map is to be opened behind the page: a place is to be set, or
/// one was chosen for a while, which is not the one set last.
pub fn needs_map() -> bool {
    let s = state();
    let looks = s.aims_from.is_some_and(|at| at.elapsed() >= LOOKS);
    s.wanted.is_some() || looks && s.chosen()
}

/// It is still needed: at once not once the place is set, and a little
/// later where none is chosen any more (another may be next).
pub fn keeps_map() -> bool {
    let mut s = state();
    if s.wanted.is_none() && s.turned.is_some_and(|at| at.elapsed() > ONLY_LOOKS) {
        // (Only looked at, it seems: the page may be shut next.)
        s.first = s.aim;
    }
    if s.wanted.is_some() || s.run.is_some() || s.chosen() {
        s.needed = Some(Instant::now());
        return true;
    }
    s.aim.is_none() && s.needed.is_some_and(|at| at.elapsed() < NEXT)
}

/// The game is paused for the page: the cursor is taken to the place chosen
/// there, if it is not there yet.
pub fn begin_aim(by_map: bool) {
    let mut s = state();
    let played = crate::pause::PLAYED.load(Ordering::Acquire);
    if !s.aims(played) {
        return;
    }
    let Some(to) = s.aim else {
        return;
    };
    let from = s.from(by_map, played);
    s.run = Some(Run::aim(to, from, Instant::now()));
    IS.store(RUNS, Ordering::Release);
}

/// The page is shut: a place only aimed at is left.
pub fn leave_aim() {
    if let Some(run) = &mut state().run {
        run.over = true;
    }
}

/// The page was shut before the game's map was there for the place: it is
/// not set, and the arrow shows the way.
pub fn drop_wanted() {
    want(None);
    larp_achievements::on_game_map(false);
    tracing::info!("the page is shut; no destination is set");
}

/// The game's own map is open for sure.
pub fn map_is_open() -> bool {
    cursor().is_some_and(crate::leap::is_open)
}

/// Where the cross of the game's map is, in the world.
pub fn cursor() -> Option<(f32, f32)> {
    let at = crate::here::words([CURSOR, CURSOR + 4])?.map(f32::from_bits);
    let is = at.iter().all(|v| v.is_finite() && v.abs() < WORLD);
    is.then_some((at[0], at[1]))
}

/// The pad as it is to be now, if it is ours: asked by the game each frame,
/// and now and then by the page's thread (a game that asks for no pad must
/// not leave it under way).
pub fn pad() -> Option<Pad> {
    if !runs() {
        return None;
    }
    // (Before the state is held: it has one of its own.)
    let (goes, stood) = crate::pause::goes_or_stands();
    let mut s = state();
    let run = s.run.as_mut()?;
    let pad = run.next(Seen {
        now: Instant::now(),
        cursor: cursor(),
        runs: goes,
        stood,
    });
    if pad.is_some() {
        return pad;
    }
    let run = s.run.take()?;
    match run.end {
        End::Set => {
            s.last = run.place;
            s.at = crate::pause::played_ms();
            s.aimed = run.place;
            s.on_map = s.at.filter(|_| run.stays);
            // (Another place asked for meanwhile is not on it yet.)
            if s.goal == run.place {
                larp_achievements::on_game_map(true);
            }
            tracing::info!("the destination is set on the game's map");
        }
        End::Aimed => {
            s.aimed = run.place;
            s.on_map = crate::pause::played_ms();
        }
        End::Not(why) if !run.chooses => {
            tracing::debug!(why, "the place is not aimed at");
            // (Not over and over: once a place is guided to, it is told.)
            s.aim = None;
            AIMS.store(false, Ordering::Release);
            GIVEN_UP.store(why == STUCK, Ordering::Release);
        }
        End::Not(why) => {
            tracing::info!(why, "the destination is not set");
            // (What was there before may be gone.)
            (s.last, s.at) = (None, None);
            if s.wanted.is_none() || why == STUCK {
                larp_achievements::on_game_map(false);
            }
            if why == STUCK {
                GIVEN_UP.store(true, Ordering::Release);
                s.wanted = None;
            }
        }
    }
    let is = if s.wanted.is_some() { WANTED } else { NOTHING };
    IS.store(is, Ordering::Release);
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A game that pauses, has a map, and a cursor on it, 16 ms at a time.
    struct Game {
        now: Instant,
        /// 0: in play, 1: its menu, 2: its map.
        page: u8,
        /// When the page last changed, and when it paused.
        since: Instant,
        paused: Instant,
        me: (f32, f32),
        cursor: (f32, f32),
        /// How fast the cursor goes now, for the zoom and as it gathers.
        zoom: f32,
        set: Option<(f32, f32)>,
        was: u32,
        /// The map was opened by its own button, which the game may not take.
        direct: bool,
        takes: bool,
        /// Another build: the cursor is not where it is looked for.
        other: bool,
    }

    impl Game {
        fn new(me: (f32, f32), page: u8) -> Game {
            let now = Instant::now();
            Game {
                now,
                page,
                since: now,
                paused: now,
                me,
                cursor: (5.0, 5.0),
                zoom: 600.0,
                set: None,
                was: 0,
                direct: false,
                takes: true,
                other: false,
            }
        }

        fn frame(&mut self, pad: Pad) {
            const DT: f32 = 0.016;
            self.now += ms(16);
            let there = self.now - self.since > ms(400);
            let pressed = pad.buttons & !self.was;
            self.was = pad.buttons;
            let page = match (self.page, pressed) {
                (0, MENU) => 1,
                (0, VIEW) if self.takes => 2,
                (1, CHOOSE) if there => 2,
                (1, BACK) if there => 0,
                (2, MENU) if there => 0,
                (2, BACK) if there && self.direct => 0,
                (2, BACK) if there => 1,
                (2, CHOOSE) if there => {
                    // Where it is set already it is taken away.
                    let same = self.set.is_some_and(|s| far(s, self.cursor) < 20.0);
                    self.set = (!same).then_some(self.cursor);
                    2
                }
                (page, _) => page,
            };
            if page != self.page {
                if self.page == 0 {
                    self.paused = self.now;
                    self.direct = page == 2;
                }
                if page == 2 {
                    (self.cursor, self.zoom) = (self.me, 600.0);
                }
                (self.page, self.since) = (page, self.now);
            }
            if self.page == 2 && there {
                self.zoom *= 1.0 + (pad.out - pad.into) * 2.0 * DT;
                self.zoom = self.zoom.clamp(60.0, 11_000.0);
                let (x, y) = pad.stick;
                if x.hypot(y) > 0.3 {
                    self.cursor = PUT.take().unwrap_or(self.cursor);
                    self.cursor.0 += x * self.zoom * DT;
                    self.cursor.1 += y * self.zoom * DT;
                }
            }
        }

        /// The run to its end, and how long it took.
        fn play(&mut self, mut run: Run) -> (End, Duration) {
            let began = self.now;
            loop {
                let seen = Seen {
                    now: self.now,
                    cursor: Some(if self.other { (1.0, 1.0) } else { self.cursor }),
                    runs: self.page == 0,
                    stood: if self.page == 0 {
                        Duration::ZERO
                    } else {
                        self.now - self.paused
                    },
                };
                let Some(pad) = run.next(seen) else {
                    return (run.end, self.now - began);
                };
                self.frame(pad);
                assert!(self.now - began < Duration::from_secs(40), "it never ends");
            }
        }
    }

    #[test]
    fn the_destination_is_set_and_the_game_goes_on() {
        let me = (-1700.0, -430.0);
        for to in [(-1500.0, -300.0), (1500.0, 3000.0), (-7000.0, 6200.0)] {
            for page in [0, 1] {
                let mut g = Game::new(me, page);
                let (end, took) = g.play(Run::new(
                    vec![to],
                    [From::Play, From::Menu][page as usize],
                    g.now,
                ));
                // (It ends in play, or on the map behind the page.)
                assert_eq!((end, g.page), (End::Set, 2 * page), "{to:?}");
                assert!(far(g.set.unwrap(), to) <= 2.0 * THERE, "{:?}", g.set);
                assert!(
                    took < Duration::from_secs(12),
                    "{to:?}: {took:?} {:?}",
                    g.set
                );
            }
        }
    }

    /// The next place while the page is still open: the map is there.
    #[test]
    fn another_place_is_set_from_the_map() {
        let mut g = Game::new((0.0, 0.0), 1);
        g.play(Run::new(vec![(900.0, 400.0)], From::Menu, g.now));
        let to = (-1200.0, 2500.0);
        let (end, took) = g.play(Run::new(vec![to], From::Map(false), g.now));
        assert_eq!((end, g.page), (End::Set, 2));
        assert!(far(g.set.unwrap(), to) <= 2.0 * THERE, "{:?}", g.set);
        assert!(took < Duration::from_secs(6), "{took:?}");
    }

    /// Aimed at before it is asked for: a press is all that is left.
    #[test]
    fn a_place_aimed_at_is_set_at_once() {
        let to = (-1200.0, 2500.0);
        let mut g = Game::new((0.0, 0.0), 1);
        let (end, _) = g.play(Run::aim(to, From::Menu, g.now));
        assert_eq!((end, g.page, g.set), (End::Aimed, 2, None));
        assert!(far(g.cursor, to) <= 2.0 * THERE);
        let (end, took) = g.play(Run::new(vec![to], From::Map(false), g.now));
        assert_eq!((end, g.page), (End::Set, 2));
        assert!(far(g.set.unwrap(), to) <= 2.0 * THERE);
        assert!(took < Duration::from_millis(400), "{took:?}");
    }

    /// The page shut as the place is aimed at: the game may go on at once,
    /// but for the time its map opens.
    #[test]
    fn aiming_ends_with_the_page() {
        let mut g = Game::new((0.0, 0.0), 1);
        let mut run = Run::aim((900.0, 400.0), From::Menu, g.now);
        run.over = true;
        let (end, took) = g.play(run);
        assert!(end != End::Set && took.is_zero() && g.page == 1);
        // On its way over the map; asked for, it is set all the same.
        let mut run = Run::aim((900.0, 400.0), From::Map(false), g.now);
        (g.page, run.over) = (2, true);
        run.turn(vec![(-500.0, 80.0)], true, g.now);
        assert_eq!(g.play(run).0, End::Set);
        assert!(far(g.set.unwrap(), (-500.0, 80.0)) <= 2.0 * THERE);
    }

    /// Set where it is already, it would be taken away: by a way aside it
    /// is there in the end.
    #[test]
    fn the_same_again_is_set_too() {
        let (me, to) = ((0.0, 0.0), (900.0, 400.0));
        let mut g = Game::new(me, 0);
        g.set = Some(to);
        g.play(Run::new(vec![to], From::Play, g.now));
        assert_eq!(g.set, None);
        g.set = Some(to);
        g.play(Run::new(vec![(to.0 - ASIDE, to.1), to], From::Play, g.now));
        assert!(far(g.set.unwrap(), to) <= 2.0 * THERE);
    }

    /// Guiding taken back and begun again, over and over, sets the place
    /// once; another place, or the game having gone on, sets it again.
    #[test]
    fn the_same_is_not_set_over_and_over() {
        let (a, b) = ((900.0, 400.0), (-300.0, 50.0));
        let mut s = State {
            wanted: None,
            run: Some(Run::new(vec![a], From::Menu, Instant::now())),
            goal: Some(a),
            last: None,
            at: None,
            on_map: None,
            aim: None,
            aims_from: None,
            aimed: None,
            before: None,
            opened: None,
            first: None,
            needed: None,
            turned: None,
        };
        // As it is being set.
        assert!(!s.ask(None, Some(5)) && s.goal.is_none());
        assert!(!s.ask(Some(a), Some(5)));
        assert_eq!((s.wanted, s.goal), (None, Some(a)));
        assert!(!s.ask(Some(b), Some(5)) && s.wanted == Some(b));
        // Once it is, the game standing since.
        (s.run, s.last, s.at) = (None, Some(a), Some(5));
        assert!(s.ask(Some(a), Some(5)) && s.wanted.is_none());
        assert!(!s.ask(Some(b), Some(5)) && s.wanted == Some(b));
        // The game went on, or it cannot be told: it is set anew.
        assert!(!s.ask(Some(a), Some(6)) && s.wanted == Some(a));
        s.at = None;
        assert!(!s.ask(Some(a), None) && s.wanted == Some(a));
    }

    /// The game paused by its map: as fast as that opens, whatever its
    /// cursor was at before; and the map stays, set or not.
    #[test]
    fn a_map_opened_for_the_page_is_there_at_once() {
        let to = (-1200.0, 300.0);
        for was in [(5.0, 5.0), (0.0, 0.0), to] {
            let mut g = Game::new((0.0, 0.0), 0);
            g.cursor = was;
            g.frame(Pad {
                buttons: VIEW,
                ..Pad::default()
            });
            let run = Run::new(vec![to], From::Opens(Some(was)), g.now);
            let (end, took) = g.play(run);
            assert_eq!((end, g.page), (End::Set, 2));
            assert!(far(g.set.unwrap(), to) <= 2.0 * THERE);
            assert!(took < Duration::from_secs(4), "{took:?}");
        }
        let mut g = Game::new((0.0, 0.0), 2);
        g.other = true;
        let (end, _) = g.play(Run::new(vec![to], From::Opens(Some((5.0, 5.0))), g.now));
        assert_eq!((end, g.page), (End::Not(STUCK), 2));
    }

    thread_local! {
        static PUT: std::cell::Cell<Option<(f32, f32)>> = const { std::cell::Cell::new(None) };
    }

    /// Where the cursor can be put at once a far place takes no longer than
    /// a near one.
    #[test]
    fn a_far_place_is_leapt_to() {
        for to in [(-1500.0, -300.0), (1500.0, 3000.0), (-7000.0, 6200.0)] {
            let mut g = Game::new((0.0, 0.0), 1);
            let mut run = Run::new(vec![to], From::Menu, g.now);
            run.leap = |_, to| {
                PUT.set(Some(to));
                true
            };
            let (end, took) = g.play(run);
            assert_eq!((end, g.page), (End::Set, 2));
            assert!(far(g.set.unwrap(), to) <= 2.0 * THERE, "{:?}", g.set);
            assert!(took < ms(2500), "{to:?}: {took:?}");
        }
        PUT.set(None);
    }

    /// The map's own button does nothing: by the menu.
    #[test]
    fn without_the_button_it_is_by_the_menu() {
        let mut g = Game::new((0.0, 0.0), 0);
        g.takes = false;
        let (end, _) = g.play(Run::new(vec![(900.0, 400.0)], From::Play, g.now));
        assert_eq!((end, g.page), (End::Set, 0));
    }

    #[test]
    fn another_build_is_left_as_it_was() {
        let mut g = Game::new((0.0, 0.0), 0);
        g.other = true;
        let (end, _) = g.play(Run::new(vec![(900.0, 400.0)], From::Play, g.now));
        assert_eq!((end, g.page, g.set), (End::Not(STUCK), 0, None));
    }
}
