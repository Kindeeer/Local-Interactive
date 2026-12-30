//! Where the player goes while they play: the trail on the mod's own map
//! (`trail`), and the shops they stopped at (`shop_visits`). Both only look
//! at where they are, now and then, and only while they are switched on.

use std::collections::{HashMap, HashSet};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::{Here, checklist, config, map, own, store};

/// The player is at `me`: asked now and then in play, not while the game
/// stands.
pub fn went(me: Here) {
    let c = config();
    if c.trail {
        with(|t| t.step((me.x, me.y), Instant::now()));
        keep(false);
    }
    if c.shop_visits
        && let Some(place) = STOP
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .step(&me, Instant::now())
    {
        tracing::info!(place = map::data().places[place].key, "a shop was visited");
        // (It is written down: not while the game waits for this.)
        std::thread::spawn(move || own::visit(place, true));
    }
}

// --------------------------------------------------------------- the trail

/// Where it is kept, a line for each part of it: "x,y x,y ...", in metres.
const FILE: &str = "trail.txt";
const HEADER: &str = "# Where you went, in parts, in metres east and north: <x>,<y> <x>,<y> ...\n";
/// Written down as often as this while it grows, and as the page opens.
const EVERY: Duration = Duration::from_secs(120);
/// Nearer than this to where they last were nothing is taken: the camera
/// goes round the player, and where they are is known by it.
const STEP: f32 = 6.0;
/// So far from the line between two points a third is needed, and none is
/// longer than this.
const OFF: f32 = 3.0;
const LONG: f32 = 200.0;
/// A part shorter than this is none; nor is one so short with a jump at both
/// its ends: a scene the game showed from elsewhere, as while a save loads.
const SHORT: f32 = 25.0;
const SCENE: f32 = 150.0;
/// Ground gone over is known by squares of so many metres. Gone over again
/// (not just now: so many metres ago) no second line lies beside the first,
/// so that it grows no larger than the roads there are.
const SQUARE: f32 = 10.0;
const AGO: f32 = 80.0;
/// Further at once, in metres, or faster, in metres a second, the player did
/// not go: they were put there (a save, the hospital, the other of the two).
const JUMP: f32 = 45.0;
const FASTEST: f32 = 150.0;

type At = (f32, f32);

fn far(a: At, b: At) -> f32 {
    (a.0 - b.0).hypot(a.1 - b.1)
}

/// How far `p` is from the line from `a` to `b`.
fn off_line(p: At, a: At, b: At) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let long = dx * dx + dy * dy;
    let t = if long > 0.0 {
        (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / long).clamp(0.0, 1.0)
    } else {
        0.0
    };
    far(p, (a.0 + dx * t, a.1 + dy * t))
}

fn square((x, y): At) -> (i16, i16) {
    ((x / SQUARE).floor() as i16, (y / SQUARE).floor() as i16)
}

#[derive(Default)]
struct Trail {
    read: bool,
    /// The parts of it; the last one is being made while `open`.
    parts: Vec<Vec<At>>,
    open: bool,
    /// Where they were since the last point but one of that part.
    since: Vec<At>,
    /// How long the way was as it began.
    began: f32,
    /// It began where they were put, or as the game started.
    put_there: bool,
    /// Nothing was gone over since then.
    anew: bool,
    /// The squares gone over, and how long the way was then.
    known: HashMap<(i16, i16), f32>,
    way: f32,
    last: Option<(At, Instant)>,
    /// Asked for last (they may stand for long).
    seen: Option<Instant>,
    changed: bool,
    written: Option<Instant>,
}

impl Trail {
    /// The squares from `a` to `b` are gone over.
    fn mark(&mut self, a: At, b: At, way: f32) {
        let n = (far(a, b) / (SQUARE * 0.5)).ceil().max(1.0) as usize;
        for i in 0..=n {
            let t = i as f32 / n as f32;
            let at = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
            self.known.entry(square(at)).or_insert(way);
        }
    }

    fn was_here(&self, at: At) -> bool {
        let (x, y) = square(at);
        (-1..=1).any(|dx| {
            (-1..=1).any(|dy| {
                let to = (x.saturating_add(dx), y.saturating_add(dy));
                (self.known.get(&to)).is_some_and(|&way| way < self.way - AGO)
            })
        })
    }

    /// The part being made is over; one too short is taken back.
    fn close(&mut self, jumped: bool) {
        if !std::mem::take(&mut self.open) {
            return;
        }
        self.since.clear();
        let long = |p: &Vec<At>| p.windows(2).map(|t| far(t[0], t[1])).sum::<f32>();
        let least = if jumped && self.put_there {
            SCENE
        } else {
            SHORT
        };
        if self.parts.last().is_some_and(|p| long(p) < least) {
            self.parts.pop();
            let began = self.began;
            self.known.retain(|_, way| *way < began);
        }
    }

    fn step(&mut self, at: At, now: Instant) {
        let unseen = self.seen.replace(now).map(|t| now - t);
        let Some((last, _)) = self.last else {
            self.last = Some((at, now));
            self.anew = true;
            return;
        };
        let went = far(last, at);
        let took = unseen.unwrap_or_default().as_secs_f32().max(0.1);
        // (Asked for again after long, as they were on the page or in a
        // menu, they are where they were.)
        if went > JUMP.max(FASTEST * took.min(2.0)) {
            self.close(true);
            self.last = Some((at, now));
            self.anew = true;
            return;
        }
        if went < STEP {
            return;
        }
        self.last = Some((at, now));
        self.way += went;
        let anew = std::mem::take(&mut self.anew);
        if self.was_here(at) {
            if self.open {
                self.put(at);
                self.close(false);
            }
            return;
        }
        if !self.open {
            self.open = true;
            self.began = self.way;
            self.put_there = anew;
            self.parts.push(vec![last]);
        }
        self.put(at);
        self.mark(last, at, self.way);
        self.changed = true;
    }

    /// The part being made goes on to `at`.
    fn put(&mut self, at: At) {
        let Some(part) = self.parts.last_mut() else {
            return;
        };
        // (The last point moves on while all since lie by the line.)
        if let [.., a, _] = part[..]
            && far(a, at) < LONG
            && self.since.iter().all(|&p| off_line(p, a, at) < OFF)
        {
            let n = part.len();
            part[n - 1] = at;
        } else {
            part.push(at);
            self.since.clear();
        }
        self.since.push(at);
    }

    fn of(text: &str) -> Trail {
        let point = |t: &str| {
            let (x, y) = t.split_once(',')?;
            let n = |v: &str| v.parse::<f32>().ok().filter(|v| v.abs() < 20_000.0);
            Some((n(x)?, n(y)?))
        };
        let mut trail = Trail {
            read: true,
            // (All of it was gone over long ago.)
            way: AGO * 2.0,
            ..Trail::default()
        };
        for line in text.lines().filter(|l| !l.starts_with('#')) {
            let part: Vec<At> = line.split_whitespace().filter_map(point).collect();
            if part.len() > 1 {
                for two in part.windows(2) {
                    trail.mark(two[0], two[1], 0.0);
                }
                trail.parts.push(part);
            }
        }
        trail
    }
}

fn text(parts: &[Vec<At>]) -> String {
    let mut out = HEADER.to_owned();
    for part in parts {
        for (i, (x, y)) in part.iter().enumerate() {
            let gap = if i == 0 { "" } else { " " };
            out.push_str(&format!("{gap}{x:.0},{y:.0}"));
        }
        out.push('\n');
    }
    out
}

static TRAIL: Mutex<Option<Trail>> = Mutex::new(None);

/// The trail, read the first time it is asked for.
fn with<R>(f: impl FnOnce(&mut Trail) -> R) -> R {
    let mut kept = TRAIL.lock().unwrap_or_else(PoisonError::into_inner);
    let trail = kept.get_or_insert_with(|| match store::read(FILE) {
        Ok(bytes) => Trail::of(&super::decode(&bytes)),
        Err(e) => {
            let read = e.kind() == std::io::ErrorKind::NotFound;
            if !read {
                tracing::warn!("the trail could not be read ({e}); not written this run");
            }
            Trail {
                read,
                ..Trail::default()
            }
        }
    });
    f(trail)
}

/// What is new of it is written down, on a thread of its own: once it is
/// time (or at once: `now`).
pub(crate) fn keep(now: bool) {
    let parts = with(|t| {
        let due = t.written.is_none_or(|at| at.elapsed() >= EVERY);
        if !(t.changed && t.read && (now || due)) {
            return None;
        }
        t.changed = false;
        t.written = Some(Instant::now());
        Some(t.parts.clone())
    });
    let Some(parts) = parts else {
        return;
    };
    let write = move || {
        // (One after another, the newest last.)
        static ONE: Mutex<()> = Mutex::new(());
        let _one = ONE.lock().unwrap_or_else(PoisonError::into_inner);
        if let Err(e) = store::write(FILE, &text(&parts)) {
            tracing::warn!("the trail could not be written ({e})");
        }
    };
    if cfg!(test) {
        write();
    } else {
        std::thread::spawn(write);
    }
}

/// Its parts, for the map.
pub(crate) fn parts<R>(f: impl FnOnce(&[Vec<At>]) -> R) -> R {
    with(|t| f(&t.parts))
}

/// How long it is, in metres.
pub(crate) fn long() -> f32 {
    parts(|all| {
        let of = |p: &Vec<At>| p.windows(2).map(|t| far(t[0], t[1])).sum::<f32>();
        all.iter().map(of).sum()
    })
}

/// None of it any more; false: there was none.
pub(crate) fn clear() -> bool {
    let had = with(|t| {
        let had = !t.parts.is_empty();
        if had {
            *t = Trail {
                read: true,
                changed: true,
                ..Trail::default()
            };
        }
        had
    });
    keep(true);
    had
}

// --------------------------------------------------------------- the shops

/// What a stop is a visit to, by the layers' keys.
const SHOPS: [&str; 16] = [
    "guns", "clothes", "hair", "tattoos", "mods", "spray", "washes", "fuel", "chargers", "rentals",
    "bars", "food", "gyms", "golfing", "fishing", "atms",
];
/// So near a shop, in metres, for so long, is a visit.
const AT: f32 = 15.0;
const STAYED: Duration = Duration::from_secs(5);
/// Not asked for so long, they may have been elsewhere.
const UNSEEN: Duration = Duration::from_secs(3);

/// Whether a visit to `place` can be noted.
pub(crate) fn visitable(place: usize) -> bool {
    let d = map::data();
    config().shop_visits && d.layers[d.places[place].layer].service()
}

fn shops() -> &'static [usize] {
    static ALL: std::sync::OnceLock<Vec<usize>> = std::sync::OnceLock::new();
    ALL.get_or_init(|| {
        let of = |l: &&map::Layer| SHOPS.contains(&l.key);
        let layers = map::data().layers.iter().filter(of);
        layers.flat_map(|l| l.places.clone()).collect()
    })
}

/// The shop the player is at, since when, and whether that was a visit
/// already.
struct Stop {
    at: Option<(usize, Instant, bool)>,
    seen: Option<Instant>,
}

static STOP: Mutex<Stop> = Mutex::new(Stop {
    at: None,
    seen: None,
});

impl Stop {
    /// The shop visited just now, if any.
    fn step(&mut self, me: &Here, now: Instant) -> Option<usize> {
        let gone = (self.seen.replace(now)).is_some_and(|t| now - t > UNSEEN);
        let d = map::data();
        let near = |&p: &usize| {
            let p = &d.places[p];
            let off = (p.x - me.x).hypot(p.y - me.y);
            let level = p.about || p.z.is_none_or(|z| (z as f32 - me.z).abs() <= AT);
            (off <= AT && level).then_some(off)
        };
        let nearest = (shops().iter())
            .filter_map(|p| Some((*p, near(p)?)))
            .min_by(|a, b| a.1.total_cmp(&b.1));
        let Some((place, _)) = nearest else {
            self.at = None;
            return None;
        };
        // (Of two side by side the one come to first stays the one.)
        match &mut self.at {
            Some((at, since, was)) if !gone && (*at == place || near(at).is_some()) => {
                let visit = !*was && now - *since >= STAYED;
                *was |= visit;
                visit.then_some(*at)
            }
            at => {
                *at = Some((place, now, false));
                None
            }
        }
    }
}

/// The places with the dot of a visit.
pub(crate) fn visited() -> HashSet<usize> {
    if config().shop_visits {
        own::visited()
    } else {
        HashSet::new()
    }
}

/// When the user was at `place`, as the card says it.
pub(crate) fn been(lang: super::Lang, place: usize) -> Option<String> {
    let at = own::visited_at(place).filter(|_| visitable(place))?;
    let when = super::when_text(at, super::local_offset(), lang);
    Some(format!("{}: {when}", checklist::word(lang, "@been")))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Walks from point to point, `speed` metres a second.
    fn walk(t: &mut Trail, clock: &mut Instant, way: &[At], speed: f32) {
        for two in way.windows(2) {
            let n = (far(two[0], two[1]) / (speed * 0.6)).ceil() as usize;
            for i in 1..=n {
                let f = i as f32 / n as f32;
                let at = (
                    two[0].0 + (two[1].0 - two[0].0) * f,
                    two[0].1 + (two[1].1 - two[0].1) * f,
                );
                *clock += Duration::from_millis(600);
                t.step(at, *clock);
            }
        }
    }

    #[test]
    fn a_trail_is_what_was_gone_over() {
        let mut t = Trail::default();
        let mut now = Instant::now();
        let l = [(100.0, 100.0), (700.0, 100.0), (700.0, 500.0)];
        t.step(l[0], now);
        walk(&mut t, &mut now, &l, 25.0);
        assert_eq!(t.parts.len(), 1);
        // Few points tell of straight roads, and all of it is by them.
        assert!((4..=9).contains(&t.parts[0].len()), "{:?}", t.parts);
        let by = |at: At, t: &Trail| {
            let near = |p: &Vec<At>| p.windows(2).any(|w| off_line(at, w[0], w[1]) < OFF + 1.0);
            t.parts.iter().any(near)
        };
        assert!(by((400.0, 100.0), &t) && by((700.0, 300.0), &t) && by((698.0, 104.0), &t));
        // Back over the same road there is nothing new, a little beside too.
        let was = t.parts.clone();
        walk(
            &mut t,
            &mut now,
            &[(700.0, 500.0), (704.0, 104.0), (300.0, 96.0)],
            25.0,
        );
        assert_eq!(t.parts.len(), was.len());
        // Off it, a new part begins there.
        walk(&mut t, &mut now, &[(300.0, 96.0), (300.0, -300.0)], 25.0);
        assert_eq!(t.parts.len(), 2);
        assert!(far(t.parts[1][0], (300.0, 96.0)) < 45.0);
        // Put elsewhere, no line leads there.
        now += Duration::from_millis(600);
        t.step((5_000.0, 5_000.0), now);
        walk(
            &mut t,
            &mut now,
            &[(5_000.0, 5_000.0), (5_300.0, 5_000.0)],
            25.0,
        );
        assert_eq!(t.parts.len(), 3);
        assert!(!by((2_500.0, 2_500.0), &t));
        // A scene seen from elsewhere leaves nothing.
        for at in [(-900.0, 40.0), (-893.0, 40.0), (5_300.0, 5_000.0)] {
            now += Duration::from_millis(600);
            t.step(at, now);
        }
        walk(
            &mut t,
            &mut now,
            &[(5_300.0, 5_000.0), (5_300.0, 5_200.0)],
            25.0,
        );
        assert!(!by((-900.0, 40.0), &t));
        // Nor does a longer one, slow, before the player is where they are.
        let mut first = Trail::default();
        let scene = (0..9u8).map(|i| (858.0 + 5.0 * f32::from(i), -905.0));
        for at in scene.chain([(876.0, -635.0), (880.0, -635.0)]) {
            now += Duration::from_millis(600);
            first.step(at, now);
        }
        assert!(first.parts.is_empty(), "{:?}", first.parts);
        // Standing, looking about, neither.
        let was: usize = t.parts.iter().map(Vec::len).sum();
        for i in 0..200u16 {
            now += Duration::from_millis(600);
            let a = f32::from(i) * 0.7;
            t.step((5_300.0 + 2.5 * a.cos(), 5_200.0 + 2.5 * a.sin()), now);
        }
        assert_eq!(t.parts.iter().map(Vec::len).sum::<usize>(), was);
        // Written and read it is the same, and still known.
        let back = Trail::of(&text(&t.parts));
        assert_eq!(back.parts.len(), t.parts.len());
        assert_eq!(text(&back.parts), text(&t.parts));
        let mut back = back;
        now += Duration::from_secs(1);
        back.step((110.0, 100.0), now);
        walk(&mut back, &mut now, &[(110.0, 100.0), (600.0, 100.0)], 25.0);
        assert_eq!(back.parts.len(), t.parts.len());
        assert!(
            Trail::of("# x\n1,2\nx,1 2,3\n1,1 99999,2\n")
                .parts
                .is_empty()
        );
    }

    #[test]
    fn a_stop_at_a_shop_is_a_visit() {
        let d = map::data();
        let shop = shops()[0];
        let here = |p: usize, off: f32| Here {
            x: d.places[p].x + off,
            y: d.places[p].y,
            z: d.places[p].z.unwrap_or(0) as f32,
            ahead: (0.0, 1.0),
        };
        let mut s = Stop {
            at: None,
            seen: None,
        };
        let begun = Instant::now();
        let mut at =
            |off: f32, secs: f32| s.step(&here(shop, off), begun + Duration::from_secs_f32(secs));
        // Driven by, it is none.
        assert_eq!(
            (at(14.0, 0.0), at(2.0, 0.6), at(400.0, 1.2)),
            (None, None, None)
        );
        // Stopped at, it is one, once.
        for secs in [2.0, 4.0, 6.0] {
            assert_eq!(at(5.0, secs), None);
        }
        assert_eq!(at(4.0, 7.2), Some(shop));
        assert_eq!((at(4.0, 9.0), at(4.0, 11.0)), (None, None));
        // Not looked at for long (a menu): it begins anew.
        assert_eq!(
            (at(4.0, 60.0), at(4.0, 62.0), at(4.0, 64.0)),
            (None, None, None)
        );
        assert_eq!(at(4.0, 65.5), Some(shop));
    }
}
