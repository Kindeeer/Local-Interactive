//! The game stands still while the page shows over it (not while that is on
//! another screen): it is held where it asks for
//! its pad (`wait_here`), in the middle of a frame, and goes on from there
//! as soon as the page is shut, with no menu of its own to leave. Every few
//! seconds it is let go for a frame: it ends itself when it stands for 30 s.
//! (Not more often: it goes on by 67 ms each time, which four times a second
//! is a quarter of its speed.)
//!
//! Before it is held its time is stopped by itself (`time`), as its own menu
//! does it, and it goes on so for a few frames: its sounds hear of it. Held
//! at once, the last of them would go on for as long as the page shows (the
//! tyres of a car in a drift).
//!
//! A place is set on the game's own map (`mark`), which that map has to be
//! open for: the game is let go then, its map opened by its own button
//! behind the page, and left again once the place is set, for the game to be
//! held as before. The page has a blurred picture of the game behind it
//! meanwhile; one shut before that is done leaves the picture (not blurred)
//! till the game is seen again. A game that does not open its map has Menu
//! pressed, and one that cannot be held is paused by either the whole time.
//!
//! Whether the game runs is told by its clocks, which are only read: they
//! stand while it is paused, by whatever. Where they are is of one build of
//! the game (1.0.2.1); on another they do not go like clocks, and nothing is
//! pressed. A game that is paused already is left as it is, and one that did
//! not pause (it does not always) is not "unpaused". Menu is pressed once
//! as the page closes: a game that does not go on is left as it is.

use crate::mark::{BACK, MENU, VIEW};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, AtomicU64, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

/// Clocks of the game, in ms, set once a frame.
const CLOCKS: [usize; 3] = [0x74f_a558, 0x759_336c, 0x765_8b70];
/// The most they go on by between two frames.
const STEP: u32 = 1000;
/// Standing for so long, they stand.
const STANDS: Duration = Duration::from_millis(250);
/// A frame of the game's takes no longer.
const SLOW: Duration = Duration::from_millis(1500);
/// How long the button is down, and longer till the game read it so often.
const READS: u32 = 4;
const PRESS: Duration = Duration::from_millis(120);
/// How long the game's menu may take to fade.
const WAIT: Duration = Duration::from_millis(1200);
/// How long the game may take to pause: asked for its map as a weapon is
/// out it opens it once that is lowered, 1 to 2 s later, whatever was
/// pressed meanwhile. It is left again then, if the page was shut.
const LATE: Duration = Duration::from_millis(3500);
/// The picture hides a game that did not pause yet no longer than this.
const SOON: Duration = Duration::from_millis(700);
/// How long it may take to go on (its menu fades out slowly at times).
const GO_ON: Duration = Duration::from_millis(3 * 1200);
/// The menu takes a button once the game stands for so long; and its map
/// opened by its own button, Back.
const MENU_THERE: Duration = Duration::from_millis(600);
const MAP_THERE: Duration = Duration::from_millis(600);
/// The map's button did nothing.
const NO_MAP: Duration = Duration::from_millis(2500);
/// Where the mod had the game's own map open, a button is pressed again if
/// the game stands for so long after it (one pressed as the map opens is
/// lost, and it goes on 0.6 to 0.8 s after one that is not), so many times
/// at the most: Menu and Back in turn. The picture hides it for the first
/// `HIDDEN` of them only: something may wait for the player there.
const AGAIN: Duration = Duration::from_millis(1100);
const TIMES: u8 = 6;
/// The page shut, its map opened for it is looked for so long.
const LOOKED_FOR: Duration = Duration::from_secs(20);
const HIDDEN: u8 = 3;
/// How many times it still may be.
static LEFT_AGAIN: AtomicU8 = AtomicU8::new(0);
/// The game leaves its map by a dark screen, and is seen again so long after
/// it went on: the picture hides it till then.
const DARK: Duration = Duration::from_millis(260);
/// The longest the picture of the game is waited for.
const PICTURE: Duration = Duration::from_millis(400);

/// The game asked for its pad or its keys so long ago at the most: it can be
/// held there.
const ASKS: u64 = 300;
/// Held, it is let go each time after so long, for a frame: all it asks for
/// within `BREATHES` of that.
const BREATH: u64 = 3000;
const BREATHES: u64 = 12;
/// Its clocks go on by half of the time or more after so long: holding it
/// there does not stop it.
const HOLDS_BY: Duration = Duration::from_millis(700);
/// The page's thread looks at the game every 50 ms: gone for so long, the
/// game is not held any more.
const TICKS: u64 = 2000;
/// Let go, its clocks jump within this.
const JUMPS: Duration = Duration::from_millis(3000);
/// As the page opens, or back from its map, the game may not be seen to go
/// on at once.
const BACK_IN_PLAY: Duration = Duration::from_millis(2000);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Is {
    /// Nothing of ours: the page is closed, or the game was left as it was.
    Idle,
    Left,
    /// The page opened: its picture of the game is still to be taken.
    Opening(Instant),
    /// It is held where it asks for its pad.
    Held(Instant),
    /// The button is down, or was: the game is to pause.
    Pausing(Instant),
    Paused,
    /// The same, for it to go on (pressed once only).
    Going(Instant),
}

/// What the game's clocks say.
#[derive(Debug, Clone, Copy)]
struct Clocks {
    was: [u32; CLOCKS.len()],
    moved: [Option<Instant>; CLOCKS.len()],
    /// When they were anything else last, by a jump too (one of them makes
    /// up for a frame that took long): they stand since. None where one
    /// never went.
    changed: [Option<Instant>; CLOCKS.len()],
}

impl Clocks {
    const NEW: Clocks = Clocks {
        was: [0; CLOCKS.len()],
        moved: [None; CLOCKS.len()],
        changed: [None; CLOCKS.len()],
    };

    /// `jumps`: the game was held, and one of them goes on by all of that
    /// at once then; else so long a step is none.
    fn seen(&mut self, is: [u32; CLOCKS.len()], jumps: bool, now: Instant) {
        for (i, is) in is.into_iter().enumerate() {
            let step = is.wrapping_sub(self.was[i]);
            if step != 0 {
                self.moved[i] = (jumps || step <= STEP).then_some(now);
                self.changed[i] = self.moved[i].or(self.changed[i].and(Some(now)));
                self.was[i] = is;
            }
        }
    }

    /// Whether one of them moved since `at`.
    fn any(&self, at: Instant) -> bool {
        self.moved.iter().any(|m| m.is_some_and(|m| m > at))
    }

    /// Whether all of them moved since `at`.
    fn since(&self, at: Instant) -> bool {
        self.moved.iter().all(|m| m.is_some_and(|m| m > at))
    }

    fn run(&self, now: Instant) -> bool {
        now.checked_sub(STANDS).is_some_and(|at| self.since(at))
    }

    /// How long all of them stand by now (none where one never went).
    fn stood(&self, now: Instant) -> Duration {
        let last = self.changed.iter().copied().min().flatten();
        let last = last.and(self.changed.iter().copied().max().flatten());
        last.map_or(Duration::ZERO, |at| now.saturating_duration_since(at))
    }

    /// How far the one that went least went on from `at`, in ms.
    fn gone(&self, at: [u32; CLOCKS.len()]) -> u32 {
        let steps = self.was.iter().zip(at).map(|(is, at)| is.wrapping_sub(at));
        steps.min().unwrap_or(0)
    }

    /// They went, and none does now.
    fn stand(&self, now: Instant) -> bool {
        let still = |m: &Option<Instant>| m.is_some_and(|m| now - m >= STANDS);
        self.changed.iter().all(still)
    }
}

struct State {
    is: Is,
    clocks: Clocks,
    /// The clocks could be read the last time.
    readable: bool,
    /// When they were last looked at.
    looked: Option<Instant>,
    /// The game is paused by its map, not its menu.
    by_map: bool,
    /// The game went on from its map just then, and is dark yet.
    dark: Option<Instant>,
    /// It did so with the page still open: it is to be held again.
    again: bool,
    /// A weapon was out as the game was held (it is still, then).
    weapon: bool,
    /// When it was held last.
    held: Option<Instant>,
    /// Its clocks as it began to be held.
    held_at: [u32; CLOCKS.len()],
    /// When its map's button was pressed for the page, until the game is
    /// seen to go on without it.
    mapped: Option<Instant>,
}

static STATE: Mutex<State> = Mutex::new(State {
    is: Is::Idle,
    clocks: Clocks::NEW,
    readable: false,
    looked: None,
    by_map: false,
    dark: None,
    again: false,
    weapon: false,
    held: None,
    held_at: [0; CLOCKS.len()],
    mapped: None,
});
/// The game is to be held where it asks for its pad since then, in ms since
/// `epoch()`; 0: it is not.
static HELD_FROM: AtomicU64 = AtomicU64::new(0);
/// When it was let go for a frame last.
static LET_GO: AtomicU64 = AtomicU64::new(0);
/// How often the game was given the button that is down.
static READ: AtomicU32 = AtomicU32::new(0);
/// When it last asked, and when the page's thread last looked.
static ASKED: AtomicU64 = AtomicU64::new(0);
static TICKED: AtomicU64 = AtomicU64::new(0);
/// Holding it did not stop it: not tried again.
static GOES_ON: AtomicBool = AtomicBool::new(false);

/// In ms since the mod started, never 0.
fn ms_now() -> u64 {
    static AT: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();
    AT.get_or_init(Instant::now).elapsed().as_millis() as u64 + 1
}

/// Held since `from` and let go last at `last`, the game is let go now: for
/// one more frame (true), or for the rest of that one.
fn breathes(from: u64, last: u64, now: u64) -> Option<bool> {
    if now.saturating_sub(from.max(last)) >= BREATH {
        Some(true)
    } else {
        (last > from && now.saturating_sub(last) < BREATHES).then_some(false)
    }
}

/// Called where the game asks for its pad or its keys, on its own thread:
/// comes back once the game may go on.
pub fn wait_here() {
    #[cfg(feature = "pilot")]
    if crate::pilot::DEAF.load(Ordering::Acquire) {
        return;
    }
    stand();
    crate::straight::on_the_games_thread();
    crate::icons::on_the_games_thread();
    crate::loot::on_the_games_thread();
    crate::gps::on_the_games_thread();
    crate::tele::on_the_games_thread();
    crate::knows::on_the_games_thread();
    #[cfg(feature = "pilot")]
    crate::pilot::on_the_games_thread();
}

/// Comes back once the game may go on.
fn stand() {
    ASKED.store(ms_now(), Ordering::Relaxed);
    loop {
        let from = HELD_FROM.load(Ordering::Acquire);
        let now = ms_now();
        let looks = now.saturating_sub(TICKED.load(Ordering::Relaxed)) < TICKS;
        if from == 0 || !looks {
            time::goes_on();
            return;
        }
        if time::stops(now) {
            // (For the frames in which its sounds hear of it.)
            return;
        }
        if crate::straight::waits() {
            // (For the frame that sets a destination.)
            LET_GO.store(now, Ordering::Release);
            return;
        }
        if let Some(anew) = breathes(from, LET_GO.load(Ordering::Acquire), now) {
            if anew {
                LET_GO.store(now, Ordering::Release);
            }
            return;
        }
        std::thread::sleep(Duration::from_millis(1));
        ASKED.store(ms_now(), Ordering::Relaxed);
    }
}

/// The game's own time, stopped and let go on by the game itself: by the two
/// functions its menu and its scripts do it with, each of which only leaves
/// word for the game's next frame. They are of one build of the game
/// (1.0.2.1) and called only where they are, byte for byte, the ones known,
/// on the game's own thread; elsewhere it is held without that.
mod time {
    use super::{AtomicU8, AtomicU64, Ordering};

    const STOP: usize = 0x222_6a50;
    const GO_ON: usize = 0x222_6a60;
    /// The two, and where the game takes their word and goes by it.
    pub(super) const CODE: [(usize, usize, u64); 4] = [
        (STOP, 0xf, 0xd0e4_9a1b_476a_ceeb),
        (GO_ON, 0xf, 0x0e80_53bc_805e_888d),
        (0x222_65d7, 0x2e, 0xe81b_3dfd_bc52_002b),
        (0x222_6710, 0x2b, 0xaa2c_48c5_993e_0537),
    ];
    /// So long it goes on with its time stopped before it is held, in ms.
    pub(super) const HEARD: u64 = 250;

    /// 0: not looked yet; 1: they are there; 2: they are not.
    static CAN: AtomicU8 = AtomicU8::new(0);
    /// When it was stopped by us, by `ms_now`; 0: it is not.
    static SINCE: AtomicU64 = AtomicU64::new(0);
    /// For the pilot: held as before.
    #[cfg(feature = "pilot")]
    pub static OFF: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);
    /// For the pilot: only its time is stopped, it is not held.
    #[cfg(feature = "pilot")]
    pub static LONG: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

    fn can() -> bool {
        #[cfg(feature = "pilot")]
        if OFF.load(Ordering::Acquire) {
            return false;
        }
        let image = crate::here::image();
        if CAN.load(Ordering::Acquire) == 0 && image != 0 {
            let can = crate::straight::known(image, &CODE);
            CAN.store(if can { 1 } else { 2 }, Ordering::Release);
            tracing::info!(can, "asking the game to stop its time");
        }
        CAN.load(Ordering::Acquire) == 1
    }

    /// Asks for it.
    fn ask(at: usize) {
        // SAFETY: the game's code is the one known (`can`), and this is its
        // thread; it takes nothing and returns nothing.
        unsafe {
            let f: unsafe extern "system" fn() = std::mem::transmute(crate::here::image() + at);
            f();
        }
    }

    /// It is to be held: its time is stopped, the first time; whether it is
    /// to go on yet for its sounds to hear of it.
    pub(super) fn stops(now: u64) -> bool {
        let since = SINCE.load(Ordering::Acquire);
        if since != 0 {
            return hears(since, now);
        }
        let can = can();
        if can {
            SINCE.store(now, Ordering::Release);
            ask(STOP);
        }
        can
    }

    pub(super) fn hears(since: u64, now: u64) -> bool {
        #[cfg(feature = "pilot")]
        if LONG.load(Ordering::Acquire) {
            return true;
        }
        now.saturating_sub(since) < HEARD
    }

    /// It is not held any more. (What it did not get from us stays: its own
    /// menu may have stopped its time.)
    pub(super) fn goes_on() {
        if SINCE.swap(0, Ordering::AcqRel) != 0 {
            ask(GO_ON);
        }
    }
}
#[cfg(feature = "pilot")]
pub use time::{LONG as ONLY_TIME, OFF as TIME_OFF};

/// The right stick, right, in a frame a held game is let go for, to the left
/// and back in turn: with nothing pressed for half a minute the game goes to
/// a view of its own, which it would be found in.
pub fn nudge() -> Option<f32> {
    let from = HELD_FROM.load(Ordering::Acquire);
    (from != 0).then(|| nudged(ms_now().saturating_sub(from)))?
}

/// (Not before it was held for as long as that.)
fn nudged(held: u64) -> Option<f32> {
    let turn = held / BREATH;
    (turn > 0).then(|| if turn.is_multiple_of(2) { 0.4 } else { -0.4 })
}

/// The game asked for its pad or its keys not long ago: what is to be done on
/// its thread will be. Not where the mod is not in front of that (another
/// build, or another mod's code there); a save being loaded is no such time,
/// nor the game held for the page (it asks all the while then).
pub fn comes() -> bool {
    comes_at(ASKED.load(Ordering::Relaxed), ms_now())
}

fn comes_at(asked: u64, now: u64) -> bool {
    /// So long without it, and it does not come any more.
    const GONE: u64 = 10_000;
    asked != 0 && now.saturating_sub(asked) < GONE
}

/// The game can be held: it asks for its pad where that is seen.
fn holds() -> bool {
    !GOES_ON.load(Ordering::Relaxed)
        && ms_now().saturating_sub(ASKED.load(Ordering::Relaxed)) < ASKS
}

/// How long the game went on (its clocks running) since the mod started,
/// in ms; and whether its clocks were ever seen going (read, they may not
/// be clocks: of another build of the game).
pub static PLAYED: AtomicU64 = AtomicU64::new(0);
static EVER_READ: AtomicBool = AtomicBool::new(false);
/// The most one look adds to it (the looks are some 50 ms apart; one much
/// later is not all played).
const ONE_LOOK: Duration = Duration::from_secs(1);
/// The button that is down for the game; 0: none.
static DOWN: AtomicU32 = AtomicU32::new(0);
/// 1: the game is on its way back to the player, its menu still there.
static GOING: AtomicU8 = AtomicU8::new(0);
/// The page has its picture of the game, or goes without.
static PICTURED: AtomicBool = AtomicBool::new(false);
/// Why the game was last left as it was when the page opened (`why`), so
/// that the same is not logged again.
static LEFT_WHY: AtomicU32 = AtomicU32::new(u32::MAX);

/// What the game's pause goes by.
#[derive(Debug, Clone, Copy)]
struct Sees {
    /// The page is open, its picture of the game taken.
    open: bool,
    pictured: bool,
    /// The game is in play (not in its own start menu).
    play: bool,
    /// It can be held.
    holds: bool,
    /// Its map is open for a place, and not needed any more.
    done: bool,
    /// Its menu takes a button once it stands for so long.
    there: Duration,
}

/// Held for so long, the game went on by `gone` ms: that is more than the
/// frames it was let go for.
fn goes_on(gone: u32, held: Duration) -> bool {
    u128::from(gone) * 2 > held.as_millis()
}

/// What comes next.
fn next(is: Is, sees: Sees, clocks: &Clocks, now: Instant) -> Is {
    let Sees { open, there, .. } = sees;
    match is {
        Is::Idle if open => Is::Opening(now),
        Is::Left if !open => Is::Idle,
        Is::Opening(_) if !open => Is::Idle,
        Is::Opening(at) if sees.pictured || now - at > PICTURE => {
            if sees.play && clocks.run(now) {
                if sees.holds {
                    Is::Held(now)
                } else {
                    Is::Pausing(now)
                }
            } else if now - at < BACK_IN_PLAY {
                // (A frame may take long just then, or its map be left yet.)
                is
            } else {
                Is::Left
            }
        }
        Is::Held(_) if !open => Is::Idle,
        // (One that was held stood before, too.)
        Is::Pausing(at)
            if now - at > PRESS && clocks.stand(now) && (clocks.any(at) || now - at > SLOW) =>
        {
            Is::Paused
        }
        Is::Pausing(at) if now - at > LATE => Is::Left,
        // (It is held where it goes on by itself.)
        Is::Paused if clocks.run(now) && open && sees.holds => Is::Opening(now),
        Is::Paused if clocks.run(now) => Is::Left,
        // The page is opened again, and the game did not go on yet: it is
        // paused for it as it is.
        Is::Going(at) if open && now - at >= AGAIN && clocks.stand(now) => Is::Paused,
        // (Pressed as the menu still opens it would be lost.)
        Is::Paused if (!open || sees.done) && clocks.stood(now) >= there => Is::Going(now),
        Is::Going(at) if now - at > PRESS && (clocks.since(at) || now - at > GO_ON) => Is::Idle,
        _ => is,
    }
}

fn down(is: Is, reads: u32, now: Instant) -> bool {
    matches!(is, Is::Pausing(at) | Is::Going(at)
        if now - at <= PRESS || reads < READS && now - at <= SLOW)
}

/// What was seen as the page opened and the game was left as it was: in
/// play, its clocks going, readable, the camera found.
fn why(play: bool, running: bool, readable: bool, camera: bool) -> u32 {
    u32::from(play) | u32::from(running) << 1 | u32::from(readable) << 2 | u32::from(camera) << 3
}

/// Menu is pressed once more: the game stands still, on its map.
fn once_more(is: Is, clocks: &Clocks, now: Instant) -> bool {
    matches!(is, Is::Going(at) if now - at > AGAIN && clocks.stand(now))
}

/// The game's map is opened behind the page.
pub fn map_opened() {
    LEFT_AGAIN.store(TIMES, Ordering::Release);
}

/// Once every tick of the page's thread; whether what the page's window has
/// to show changed.
pub fn tick() -> bool {
    if let Some(to) = crate::straight::tick() {
        crate::mark::want(Some(to));
    }
    let now = Instant::now();
    // (No window of the game's: it is quitting, and is not to be held.)
    let open = larp_achievements::game_stopped() && crate::overlay::game_is_there();
    TICKED.store(ms_now(), Ordering::Relaxed);
    let mut s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let words = crate::here::words(CLOCKS);
    s.readable = words.is_some();
    if let Some(clocks) = words {
        if let Is::Held(_) = s.is {
            s.held = Some(now);
        }
        let jumps = s.held.is_some_and(|at| now - at < JUMPS);
        s.clocks.seen(clocks, jumps, now);
        if s.clocks.run(now) {
            EVER_READ.store(true, Ordering::Release);
        }
    }
    if let Some(at) = s.looked.replace(now)
        && s.readable
        && !matches!(s.is, Is::Held(_))
        && s.clocks.run(now)
    {
        PLAYED.fetch_add(played(now - at), Ordering::AcqRel);
    }
    let mut was = s.is;
    // A place waits to be set on the game's map: from the game's menu while
    // it is paused for the page, behind the page's picture; else from play,
    // once the page is shut.
    if crate::mark::wanted() {
        let runs = s.clocks.run(now);
        if was == Is::Paused && !runs {
            crate::mark::begin(s.by_map);
        } else if was == Is::Idle && !larp_achievements::game_stopped() {
            // (Not over the player's game: the arrow shows the way then.)
            crate::mark::drop_wanted();
        }
    } else if was == Is::Paused && open && crate::mark::aims() && !s.clocks.run(now) {
        // The place chosen on the page, before it is guided to.
        crate::mark::begin_aim(s.by_map);
    }
    // Until that is done the game stays paused, the page shut or not, and
    // the picture hides it.
    if was == Is::Paused && crate::mark::runs() {
        drop(s);
        if !open {
            crate::mark::leave_aim();
        }
        return (GOING.swap(u8::from(!open), Ordering::AcqRel) != 0) == open;
    }
    let dark = s.dark.is_some_and(|at| now - at <= DARK);
    if was == Is::Idle && !open && s.mapped.is_some() {
        // Whatever went wrong, the map opened for the page is not to stay.
        // (One the player opens comes after the game went on.)
        let there = crate::mark::map_is_open();
        if there && s.clocks.stood(now) >= AGAIN {
            tracing::info!("the game's map is open yet; it is left");
            map_opened();
            (s.is, s.by_map) = (Is::Going(now), true);
            was = s.is;
        }
        let over = s.mapped.is_some_and(|at| now - at > LOOKED_FOR);
        if over || !there && s.clocks.run(now) {
            s.mapped = None;
        }
    }
    if was == Is::Idle && !open {
        crate::input::look();
        crate::loot::tick();
        crate::theirs::tick();
        crate::opened::tick();
        crate::knows::tick();
        (s.again, s.weapon) = (false, false);
        PICTURED.store(false, Ordering::Release);
        return (GOING.swap(u8::from(dark), Ordering::AcqRel) != 0) != dark;
    }
    if was == Is::Idle && !s.again {
        crate::mark::opened();
    }
    // (Dark yet, the game is not to be held.)
    let pictured = PICTURED.load(Ordering::Acquire) && !dark;
    let camera = matches!(was, Is::Opening(_)) && crate::here::here().is_some();
    let play = camera;
    let sees = Sees {
        open,
        pictured,
        play,
        holds: holds(),
        done: holds() && !crate::mark::keeps_map(),
        there: if s.by_map { MAP_THERE } else { MENU_THERE },
    };
    s.is = match was {
        // A place is to be set, or was chosen and may be: that takes the
        // game's map.
        Is::Held(_) if crate::mark::wanted() || open && crate::mark::needs_map() => {
            s.by_map = !s.weapon && crate::mark::by_map();
            if s.by_map {
                map_opened();
            }
            Is::Pausing(now)
        }
        Is::Held(at)
            if now - at > HOLDS_BY
                && now - at < 3 * HOLDS_BY
                && goes_on(s.clocks.gone(s.held_at), now - at) =>
        {
            tracing::info!("the game goes on though it is held; it is paused instead");
            GOES_ON.store(true, Ordering::Relaxed);
            Is::Opening(now)
        }
        _ => next(was, sees, &s.clocks, now),
    };
    match s.is {
        Is::Held(_) if !matches!(was, Is::Held(_)) => {
            s.weapon |= crate::input::aims();
            s.held_at = s.clocks.was;
        }
        Is::Pausing(_) if matches!(was, Is::Opening(_)) => {
            s.by_map = crate::mark::by_map();
            if s.by_map {
                map_opened();
            }
        }
        Is::Pausing(at) if s.by_map && open && now - at > NO_MAP && s.clocks.run(now) => {
            tracing::info!("the game did not open its map; Menu is pressed");
            s.by_map = false;
            s.is = Is::Pausing(now);
        }
        Is::Paused if matches!(was, Is::Going(_)) => map_opened(),
        _ => {}
    }
    let left = LEFT_AGAIN.load(Ordering::Acquire);
    if left > 0 && once_more(s.is, &s.clocks, now) {
        s.is = Is::Going(now);
        LEFT_AGAIN.store(left - 1, Ordering::Release);
        tracing::info!(
            left,
            "the game stands on its map; a button is pressed again"
        );
    }
    let is = s.is;
    if matches!(is, Is::Pausing(_)) {
        s.mapped = Some(now);
    }
    let button = match is {
        Is::Pausing(_) if s.by_map => VIEW,
        // (`left`: before this press was counted.)
        Is::Going(_) if s.by_map && LEFT_AGAIN.load(Ordering::Acquire).is_multiple_of(2) => BACK,
        _ => MENU,
    };
    let running = s.clocks.run(now);
    let readable = s.readable;
    let went_on = matches!(was, Is::Going(at) if s.clocks.since(at));
    if went_on && s.by_map && is == Is::Idle {
        s.dark = Some(now);
    }
    let back = matches!(was, Is::Going(_)) && is == Is::Idle;
    if (back || was == Is::Paused && matches!(is, Is::Opening(_))) && open {
        s.again = true;
    }
    let dark = !open && s.dark.is_some_and(|at| now - at <= DARK);
    drop(s);
    let held = if let Is::Held(_) = is {
        HELD_FROM.load(Ordering::Acquire).max(1)
    } else {
        0
    };
    if is != was {
        READ.store(0, Ordering::Release);
    }
    let button = if down(is, READ.load(Ordering::Acquire), now) {
        button
    } else {
        0
    };
    // (Before the game is let go: it reads its pad at once then.)
    DOWN.store(button, Ordering::Release);
    if held <= 1 {
        let from = if held == 0 { 0 } else { ms_now() };
        HELD_FROM.store(from, Ordering::Release);
    }
    // (The picture of the game hides its menu while it fades, not longer.)
    let hides = match left {
        0 => WAIT,
        _ if left > TIMES - HIDDEN => AGAIN,
        _ => PRESS,
    };
    let going = match is {
        Is::Going(at) => now - at <= hides,
        Is::Pausing(at) => !open && now - at <= SOON,
        _ => is == Is::Paused && !open,
    };
    let going = going || dark;
    let changed = (GOING.swap(u8::from(going), Ordering::AcqRel) != 0) != going;
    if is == was {
        return changed;
    }
    match (was, is) {
        (Is::Pausing(_), Is::Left) => tracing::info!("the game did not pause for the page"),
        (Is::Opening(_), Is::Left) => {
            let why = why(play, running, readable, camera);
            if LEFT_WHY.swap(why, Ordering::AcqRel) != why {
                tracing::info!(
                    play,
                    clocks_running = running,
                    clocks_readable = readable,
                    camera,
                    "the page opened; the game is not paused for it"
                );
            }
        }
        (Is::Going(_), Is::Idle) if !went_on => {
            tracing::info!("the game did not go on after the page; Menu is not pressed again")
        }
        _ => tracing::debug!(?was, ?is, "the game's pause"),
    }
    if matches!(is, Is::Idle) {
        LEFT_AGAIN.store(0, Ordering::Release);
    }
    changed
}

/// For the pilot: the game's map is forgotten, as if something went wrong.
#[cfg(feature = "pilot")]
pub fn forget() {
    STATE.lock().unwrap_or_else(PoisonError::into_inner).is = Is::Idle;
}

/// The page's window took its picture of the game (or could not).
pub fn pictured() {
    PICTURED.store(true, Ordering::Release);
}

/// The page is closed and the game still behind its pause menu.
pub fn going() -> bool {
    GOING.load(Ordering::Acquire) != 0
}

/// The game goes on: its clocks run (none stands, whatever paused it).
pub fn running() -> bool {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    s.readable && !matches!(s.is, Is::Held(_)) && s.clocks.run(Instant::now())
}

/// Whether the game goes on, and how long it stands (neither where its
/// clocks cannot be told).
pub fn goes_or_stands() -> (bool, Duration) {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let now = Instant::now();
    if !s.readable {
        return (false, Duration::ZERO);
    }
    (s.clocks.run(now), s.clocks.stood(now))
}

/// How long the game went on since the mod started, in ms (not paused, not
/// in its menus, the mod's page shut or not); None until its clocks are
/// seen going, and where they cannot be (the real time is gone by then).
pub fn played_ms() -> Option<u64> {
    EVER_READ
        .load(Ordering::Acquire)
        .then(|| PLAYED.load(Ordering::Acquire))
}

/// What a look `since` the last one adds to the time played.
fn played(since: Duration) -> u64 {
    since.min(ONE_LOOK).as_millis() as u64
}

/// The game draws its frames (its title screen's too): the first of its
/// clocks goes. None where its clocks cannot be told.
pub fn draws() -> Option<bool> {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let moved = s.clocks.moved[0];
    s.readable
        .then(|| moved.is_some_and(|at| at.elapsed() < STANDS))
}

/// The page was just shut, and the game is still to go on.
pub fn to_go() -> bool {
    let s = STATE.lock().unwrap_or_else(PoisonError::into_inner);
    let is = match s.is {
        Is::Pausing(at) => at.elapsed() <= SOON,
        Is::Held(_) => crate::mark::wanted(),
        is => matches!(is, Is::Paused | Is::Going(_)),
    };
    let is = is || s.dark.is_some_and(|at| at.elapsed() <= DARK);
    is && !larp_achievements::game_stopped()
}

/// The button that is to be down as the game reads its pad; 0: none.
pub fn button() -> u32 {
    DOWN.load(Ordering::Acquire)
}

/// The game was given it.
pub fn read() {
    READ.fetch_add(1, Ordering::AcqRel);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The game and the page, 16 ms at a time.
    struct Play {
        now: Instant,
        is: Is,
        clocks: Clocks,
        time: u32,
        paused: bool,
        /// It pauses when asked to.
        can: bool,
        /// It goes on when asked to.
        goes_on: bool,
        was_down: bool,
        presses: u32,
        /// It can be held; it is; its map is not needed any more.
        holds: bool,
        held: bool,
        done: bool,
    }

    impl Play {
        fn new(can: bool) -> Play {
            Play {
                now: Instant::now() + Duration::from_secs(10),
                is: Is::Idle,
                clocks: Clocks::NEW,
                time: 5000,
                paused: false,
                can,
                goes_on: true,
                was_down: false,
                presses: 0,
                holds: false,
                held: false,
                done: false,
            }
        }

        fn go(&mut self, ms: u64, open: bool) {
            for _ in 0..ms / 16 {
                self.now += Duration::from_millis(16);
                if !self.paused && !self.held {
                    self.time += 16;
                }
                self.clocks.seen([self.time; CLOCKS.len()], false, self.now);
                let sees = Sees {
                    open,
                    pictured: true,
                    play: true,
                    holds: self.holds,
                    done: self.done,
                    there: MENU_THERE,
                };
                self.is = next(self.is, sees, &self.clocks, self.now);
                if let Is::Held(_) = self.is {
                    self.held = true;
                    continue;
                }
                self.held = false;
                let down = down(self.is, READS, self.now);
                if down && !self.was_down {
                    self.presses += 1;
                    if self.can && (!self.paused || self.goes_on) {
                        self.paused = !self.paused;
                    }
                }
                self.was_down = down;
            }
        }
    }

    #[test]
    fn it_is_paused_while_the_page_shows() {
        let mut p = Play::new(true);
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.paused && p.presses == 1 && p.is == Is::Paused);
        p.go(2000, false);
        assert!(!p.paused && p.presses == 2 && p.is == Is::Idle);
        // Closed as soon as it was opened: it goes on all the same.
        p.go(100, true);
        p.go(3000, false);
        assert!(!p.paused && p.presses == 4 && p.is == Is::Idle);
    }

    /// Held, it goes on the moment the page is shut, nothing pressed.
    #[test]
    fn a_game_that_can_be_held_is_not_paused_by_its_menu() {
        let mut p = Play::new(true);
        p.holds = true;
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.held && p.presses == 0);
        let time = p.time;
        p.go(2000, true);
        assert_eq!(p.time, time);
        p.go(16, false);
        assert!(!p.held && p.is == Is::Idle);
        p.go(320, false);
        assert!(p.time >= time + 300 && p.presses == 0);
    }

    /// Its map open for a place is left once that is done, the page still
    /// open, and the game held again.
    #[test]
    fn the_map_is_left_behind_the_page() {
        let mut p = Play::new(true);
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.is == Is::Paused && p.presses == 1);
        (p.holds, p.done) = (true, true);
        p.go(1500, true);
        assert!(p.held && !p.paused && p.presses == 2);
        p.go(16, false);
        assert!(p.is == Is::Idle);
    }

    /// Let go, one of the clocks makes up for the time it was held, and its
    /// map may open in that very frame: it is paused all the same.
    #[test]
    fn a_game_that_was_held_is_seen_to_pause() {
        let at = Instant::now();
        let ms = Duration::from_millis;
        let mut clocks = Clocks::NEW;
        for i in 0..40 {
            clocks.seen([5000 + 16 * i; 3], false, at + ms(16 * u64::from(i)));
        }
        let let_go = at + ms(4000);
        let sees = Sees {
            open: true,
            pictured: true,
            play: true,
            holds: true,
            done: false,
            there: MAP_THERE,
        };
        // (Not by how long it stood before that.)
        let is = Is::Pausing(let_go);
        assert_eq!(next(is, sees, &clocks, let_go + ms(200)), is);
        clocks.seen([9000, 5660, 5660], true, let_go + ms(20));
        assert_eq!(next(is, sees, &clocks, let_go + ms(200)), is);
        assert_eq!(next(is, sees, &clocks, let_go + ms(300)), Is::Paused);
    }

    /// A frame that takes long with its map open behind the page: the clock
    /// that makes up for it stands again after, and the map is left.
    #[test]
    fn a_game_that_stood_through_a_jump_is_let_go() {
        let at = Instant::now();
        let ms = Duration::from_millis;
        let mut clocks = Clocks::NEW;
        for i in 0..40 {
            clocks.seen([5000 + 16 * i; 3], false, at + ms(16 * u64::from(i)));
        }
        let jump = at + ms(4000);
        clocks.seen([9000, 5624, 5624], false, jump);
        let sees = Sees {
            open: false,
            pictured: true,
            play: true,
            holds: true,
            done: false,
            there: MAP_THERE,
        };
        assert!(!clocks.run(jump + ms(100)) && !clocks.stand(jump + ms(100)));
        let then = jump + ms(700);
        assert!(clocks.stand(then));
        assert_eq!(next(Is::Paused, sees, &clocks, then), Is::Going(then));
        assert!(once_more(Is::Going(then), &clocks, then + AGAIN + ms(1)));
        // Nothing is known of clocks that never went.
        let mut none = Clocks::NEW;
        none.seen([9000; 3], false, at);
        assert!(!none.stand(at + ms(900)) && none.stood(at + ms(900)).is_zero());
    }

    /// A frame that takes long as the page opens: it is held after it.
    #[test]
    fn a_slow_frame_is_waited_for() {
        let mut p = Play::new(true);
        p.holds = true;
        p.go(1000, false);
        p.held = true;
        for _ in 0..30 {
            p.now += Duration::from_millis(16);
        }
        p.held = false;
        p.go(500, true);
        assert!(p.held && p.presses == 0);
    }

    /// Held for a minute it is let go for a frame at a time, whatever a frame
    /// takes, and never stands for longer than `BREATH`.
    /// In the game's own file, where there is one (`LOCAL_ACHIEVEMENTS_GAME`).
    #[test]
    fn its_time_is_stopped_by_the_games_own() {
        crate::straight::in_the_games_file(&time::CODE);
    }

    #[test]
    fn a_held_game_breathes() {
        for frame in [16, 17, 25, 40] {
            let (from, mut last, mut asks) = (1000, 0, 1000);
            let (mut let_go, mut frames) = (0, 0);
            for now in 1000..61_000 {
                if now < asks {
                    continue;
                }
                if let Some(anew) = breathes(from, last, now) {
                    // It asks for its keys and its pad, then draws.
                    assert_eq!(breathes(from, now, now + 3), Some(false));
                    if anew {
                        assert!(now - from.max(last) <= BREATH + 1);
                        (last, let_go) = (now, let_go + 1);
                    }
                    (asks, frames) = (now + frame, frames + 1);
                }
            }
            assert_eq!(let_go, frames, "{frame}");
            assert!((19..=20).contains(&let_go), "{frame}: {let_go}");
        }
        // Its time stopped, it goes on for a few frames before.
        assert!(time::hears(1000, 1000) && time::hears(1000, 1100));
        assert!(!time::hears(1000, 1000 + time::HEARD));
        // Held anew, it stands at first, whenever it was let go before.
        // (Whether it comes for what it is asked.)
        assert!(!comes_at(0, 5) && comes_at(5, 5) && comes_at(5, 9_000));
        assert!(!comes_at(5, 20_000));
        assert!(breathes(5000, 4999, 5001).is_none() && breathes(5000, 0, 5001).is_none());
        // (It ends itself when it stands for 30 s.)
        const { assert!(BREATH < 10_000 && BREATHES < 16) };
    }

    /// The stick is moved in the frames it is let go for, to and fro.
    #[test]
    fn the_stick_is_moved_now_and_then() {
        let moves: Vec<f32> = (0..9).filter_map(|i| nudged(i * (BREATH + 17))).collect();
        assert_eq!(moves.len(), 8);
        assert!(moves.windows(2).all(|m| m[0] == -m[1]));
    }

    /// The frames it is let go for are not taken for a game that goes on
    /// though it is held.
    #[test]
    fn a_breathing_game_is_held_all_the_same() {
        for (ms, frame) in [(701, 17), (1500, 25), (2099, 60)] {
            let gone = (ms / BREATH + 1) as u32 * frame;
            assert!(!goes_on(gone, Duration::from_millis(ms)), "{ms} {frame}");
        }
        assert!(goes_on(700, Duration::from_millis(750)));
        let at = Instant::now();
        let mut clocks = Clocks::NEW;
        clocks.seen([5000; 3], false, at);
        let was = clocks.was;
        // One of them makes up for all of it, the others do not.
        clocks.seen([5900, 5020, 5019], true, at);
        assert_eq!(clocks.gone(was), 19);
    }

    #[test]
    fn a_paused_game_is_left_as_it_is() {
        let mut p = Play::new(true);
        p.go(1000, false);
        p.paused = true;
        p.go(1000, false);
        p.go(2000, true);
        p.go(2000, false);
        assert!(p.paused && p.presses == 0 && p.is == Is::Idle);
    }

    #[test]
    fn one_that_does_not_pause_is_asked_once() {
        let mut p = Play::new(false);
        p.go(1000, false);
        p.go(5000, true);
        p.go(5000, false);
        assert!(p.presses == 1 && p.is == Is::Idle);
    }

    #[test]
    fn menu_is_pressed_once_as_the_page_closes() {
        // The game pauses, but stays in its menu when asked to go on.
        let mut p = Play::new(true);
        p.goes_on = false;
        p.go(1000, false);
        p.go(2000, true);
        assert!(p.paused && p.presses == 1 && p.is == Is::Paused);
        p.go(3000, false);
        assert!(p.presses == 2 && matches!(p.is, Is::Going(_)));
        p.go(10_000, false);
        assert!(p.paused && p.presses == 2 && p.is == Is::Idle);
        // One slow to go on is waited for, and not pressed again.
        let mut p = Play::new(true);
        p.go(1000, false);
        p.go(2000, true);
        p.goes_on = false;
        p.go(2000, false);
        p.goes_on = true;
        p.paused = false;
        p.go(2000, false);
        assert!(!p.paused && p.presses == 2 && p.is == Is::Idle);
    }

    /// The page opened again before the game went on: it is paused for it,
    /// and goes on as the page is shut.
    #[test]
    fn a_page_opened_again_has_the_game_as_it_stands() {
        let mut p = Play::new(true);
        p.goes_on = false;
        p.go(1000, false);
        p.go(2000, true);
        p.go(300, false);
        p.go(2000, true);
        assert!(p.paused && p.is == Is::Paused);
        p.goes_on = true;
        p.go(2000, false);
        assert!(!p.paused && p.is == Is::Idle);
    }

    #[test]
    fn a_late_look_adds_little_to_the_time_played() {
        assert_eq!(played(Duration::from_millis(50)), 50);
        assert_eq!(played(Duration::from_secs(30)), 1000);
    }
}
