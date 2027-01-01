//! The yellow loot boxes, the Scoop containers and the safes tick themselves
//! as the player empties them. The game keeps no count of its own that tells
//! which one it was; what it knows is how the things right around the player
//! are at this moment (the mod asks it for those: `Thing`), and from that it
//! is seen here.
//!
//! - A Scoop or a loot box is told as such once it is open.
//! - Of a safe the game does not tell that it is open. What is inside lies
//!   there all the time, though, and nobody reaches it while the safe is
//!   shut: once something of it was taken, it is ticked.
//!
//! What the player wears or holds is among those things too: only what lay
//! still for some looks was in a safe.
//!
//! Only what the player is right beside is looked at, and only near a place
//! that is not ticked yet. Where the game cannot be asked (another build of
//! it), these are ticked by hand as ever.
//!
//! What was opened with no mod there to see it is in a list of the game's own
//! (`loot_opened`). It may forget: what is not in it says nothing.

use std::collections::HashSet;
use std::ops::Range;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError};
use std::time::{Duration, Instant};

use super::checklist::{self, Source};
use super::knows::Thrice;
use super::{Here, config, map};

/// A thing in the game's world, as it is now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Thing {
    /// What it looks like.
    pub model: u64,
    /// Where it is, in metres.
    pub at: [f32; 3],
    /// Which way it is turned, in radians.
    pub turned: f32,
    /// Broken open, or taken.
    pub taken: bool,
}

/// How the things around the player are asked for, in metres from them. (The
/// middle of a Scoop is four metres from its doors.)
pub const AROUND: f32 = 5.5;

/// The Scoops', the loot boxes' and the safes' models.
const SCOOPS: [u64; 2] = [0x30c4_edff_75b2_2870, 0x37a9_bc83_71c0_2112];
/// (The second one is fixed to a wall.)
const BOXES: [u64; 2] = [0x1bee_d6ba_c032_3ac3, 0xf106_9774_0c04_07bd];
/// The safes, each with how far from its middle, sideways, and how high above
/// its foot things in it lie.
const SAFES: [(u64, f32, f32); 4] = [
    (0x57df_03b5_f643_befc, 0.3, 0.2),
    (0x422a_c5ed_6cce_d611, 0.3, 0.2),
    (0xe0e6_e7d0_ccf3_392b, 0.3, 0.45),
    (0x5d0f_c75b_2979_b549, 0.4, 1.2),
];

/// Places farther from the player than this are not looked at.
const NEAR: f32 = 14.0;
const LEVEL: f32 = 8.0;
/// So far from the place's point its thing may be: a box is not always
/// where the point is.
const SCOOP_BY: f32 = 3.0;
const BOX_BY: f32 = 8.0;
const SAFE_BY: f32 = 1.4;
/// What is taken is within the player's reach.
const REACH: f32 = 2.6;
/// What lies still does not move by more than this, nor turn.
const STILL: f32 = 0.01;
/// What was only nudged is no farther than this from where it lay.
const NUDGED: f32 = 0.15;
/// In so many looks, one after the other.
const LOOKS: u8 = 3;
/// Two looks farther from each other in time, or with the player so far from
/// where they were, are not of the same things.
const APART: Duration = Duration::from_millis(1500);
const MOVED: f32 = 1.5;
/// Of two places as near as this to each other it is not known which it was.
const EITHER: f32 = 0.7;

/// The game can be asked for the things around the player.
static CAN: AtomicBool = AtomicBool::new(false);

/// Whether the game can be asked.
pub fn loot_can(can: bool) {
    if CAN.swap(can, Ordering::AcqRel) != can {
        checklist::progress_changed();
    }
}

/// Whether the places of the layer `key` tick themselves.
pub(crate) fn watched(key: &str) -> bool {
    matches!(key, "lootboxes" | "scoops" | "safes")
        && CAN.load(Ordering::Acquire)
        && config().checklist != Source::Hand
}

fn places_of(key: &str) -> Range<usize> {
    let layers = &map::data().layers;
    (layers.iter().find(|l| l.key == key)).map_or(0..0, |l| l.places.clone())
}

/// Whether the player is near a place that would tick itself: only then the
/// game is asked for the things around them.
pub fn loot_near(me: &Here) -> bool {
    let d = map::data();
    let near = |p: &map::Place| {
        (p.x - me.x).abs() < NEAR
            && (p.y - me.y).abs() < NEAR
            && p.z.is_none_or(|z| (z as f32 - me.z).abs() < LEVEL)
    };
    let mut all = ["lootboxes", "scoops", "safes"]
        .into_iter()
        .filter(|key| watched(key))
        .flat_map(places_of)
        .filter(|&i| near(&d.places[i]))
        .peekable();
    if all.peek().is_none() {
        return false;
    }
    let had = checklist::places_had();
    all.any(|i| !had[i].done())
}

/// The things around the player, who is at `me`, as the game told them at
/// `when`: what was emptied is ticked.
pub fn loot_seen(things: Vec<Thing>, me: [f32; 3], when: Instant) {
    static WATCH: Mutex<Watch> = Mutex::new(Watch::new());
    let emptied = (WATCH.lock().unwrap_or_else(PoisonError::into_inner)).step(things, me, when);
    let had = checklist::places_had();
    for place in emptied {
        if had[place].done() {
            continue;
        }
        tracing::info!(place = map::data().places[place].key, "emptied: ticked");
        // (It is written down: not while the game waits for this.)
        std::thread::spawn(move || {
            checklist::place_ticked(place, true);
            super::found_sounds();
            super::photos::got(place);
        });
    }
}

/// What the game has as opened, all over the map: each thing's model and
/// where it is. The boxes and Scoops among them are ticked, once they were
/// told of so often in a row (while a save is loaded it may be another's).
pub fn loot_opened(all: &[(u64, [f32; 3])]) {
    static OPENED: Mutex<Thrice> = Mutex::new(Thrice::new());
    if config().checklist == Source::Hand {
        return;
    }
    let had = checklist::places_had();
    let new = (OPENED.lock().unwrap_or_else(PoisonError::into_inner))
        .step(opened(all), |i| had[i].done());
    if !new.is_empty() {
        tracing::info!(places = new.len(), "opened before: ticked");
        checklist::places_told(&new);
    }
}

/// The boxes and the Scoops among what is opened.
fn opened(all: &[(u64, [f32; 3])]) -> HashSet<usize> {
    let places = all.iter().filter_map(|&(model, at)| match model {
        _ if BOXES.contains(&model) => place_at("lootboxes", at, BOX_BY),
        _ if SCOOPS.contains(&model) => place_at("scoops", at, SCOOP_BY),
        _ => None,
    });
    places.collect()
}

fn flat(a: [f32; 3], b: [f32; 3]) -> f32 {
    (a[0] - b[0]).hypot(a[1] - b[1])
}

fn far(a: [f32; 3], b: [f32; 3]) -> f32 {
    flat(a, b).hypot(a[2] - b[2])
}

/// How far it is from one way to another, in radians.
fn turn(a: f32, b: f32) -> f32 {
    use std::f32::consts::{PI, TAU};
    let d = (a - b).rem_euclid(TAU);
    if d > PI { TAU - d } else { d }
}

/// The place of `key` that a thing at `at` is, no farther than `by` from its
/// point: the nearest, and none where another is about as near.
fn place_at(key: &str, at: [f32; 3], by: f32) -> Option<usize> {
    let d = map::data();
    let mut near: Vec<(usize, f32)> = places_of(key)
        .filter_map(|i| {
            let p = &d.places[i];
            let level = p.z.is_none_or(|z| (z as f32 - at[2]).abs() < 3.0);
            let off = (p.x - at[0]).hypot(p.y - at[1]);
            (level && off <= by).then_some((i, off))
        })
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    match near[..] {
        [] => None,
        [(i, _)] => Some(i),
        [(i, a), (_, b), ..] => (b - a >= EITHER).then_some(i),
    }
}

/// Whether `t` is inside `safe`, and that is a safe.
fn inside(safe: &Thing, t: &Thing) -> bool {
    SAFES.iter().any(|&(model, wide, high)| {
        safe.model == model
            && t.model != model
            && flat(safe.at, t.at) < wide
            && (0.0..high).contains(&(t.at[2] - safe.at[2]))
    })
}

/// What was seen around the player so far.
struct Watch {
    /// What was there at the last look, and in how many looks up to that it
    /// lay just so.
    before: Vec<(Thing, u8)>,
    /// What lay in a safe, where it did.
    lay: Vec<Thing>,
    me: [f32; 3],
    when: Option<Instant>,
}

impl Watch {
    const fn new() -> Watch {
        Watch {
            before: Vec::new(),
            lay: Vec::new(),
            me: [0.0; 3],
            when: None,
        }
    }

    /// The places emptied by now.
    fn step(&mut self, now: Vec<Thing>, me: [f32; 3], when: Instant) -> Vec<usize> {
        let mut out = Vec::new();
        for t in now.iter().filter(|t| t.taken) {
            if SCOOPS.contains(&t.model) {
                out.extend(place_at("scoops", t.at, SCOOP_BY));
            } else if BOXES.contains(&t.model) && far(t.at, me) < REACH {
                out.extend(place_at("lootboxes", t.at, BOX_BY));
            }
        }
        let same = |a: &Thing, b: &Thing, by: f32| a.model == b.model && far(a.at, b.at) < by;
        let follows = self.when.is_some_and(|t| when - t < APART) && far(self.me, me) < MOVED;
        if !follows {
            self.lay.clear();
            self.before.clear();
        }
        // A safe that is gone too was not emptied: all of it is elsewhere.
        self.lay.retain(|b| now.iter().any(|safe| inside(safe, b)));
        for b in self.lay.iter().filter(|b| far(b.at, me) < REACH) {
            if !now.iter().any(|t| !t.taken && same(t, b, NUDGED))
                && let Some(safe) = now.iter().find(|safe| inside(safe, b))
            {
                out.extend(place_at("safes", safe.at, SAFE_BY));
            }
        }
        self.before = (now.into_iter())
            .map(|t| {
                let lay = |b: &&(Thing, u8)| {
                    same(&b.0, &t, STILL)
                        && b.0.taken == t.taken
                        && turn(b.0.turned, t.turned) < STILL
                };
                let n = self.before.iter().find(lay).map_or(0, |b| b.1);
                (t, n.saturating_add(1))
            })
            .collect();
        for (t, looks) in &self.before {
            if *looks == LOOKS && !t.taken && self.before.iter().any(|s| inside(&s.0, t)) {
                self.lay.push(*t);
            }
        }
        (self.me, self.when) = (me, Some(when));
        out.sort_unstable();
        out.dedup();
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn thing(model: u64, at: [f32; 3], taken: bool) -> Thing {
        Thing {
            model,
            at,
            turned: 0.0,
            taken,
        }
    }

    /// A place of a layer with none of its kind anywhere near, and where it is.
    fn alone(key: &str) -> (usize, [f32; 3]) {
        let d = map::data();
        let lone = |&i: &usize| {
            let far = |j: usize| {
                (d.places[i].x - d.places[j].x).hypot(d.places[i].y - d.places[j].y) > 40.0
            };
            places_of(key).all(|j| j == i || far(j))
        };
        let i = places_of(key).find(lone).unwrap();
        let p = &d.places[i];
        (i, [p.x, p.y, p.z.unwrap_or(5) as f32])
    }

    fn by(at: [f32; 3], x: f32, y: f32) -> [f32; 3] {
        [at[0] + x, at[1] + y, at[2]]
    }

    /// Looks at the same things so often, every 200 ms of `n`.
    fn looks(w: &mut Watch, things: &[Thing], me: [f32; 3], begin: Instant, n: Range<u64>) {
        for n in n {
            let when = begin + Duration::from_millis(200 * n);
            assert!(w.step(things.to_vec(), me, when).is_empty(), "{n}");
        }
    }

    #[test]
    fn a_scoop_broken_open_is_had() {
        let (place, at) = alone("scoops");
        let now = Instant::now();
        let mut w = Watch::new();
        let shut = thing(SCOOPS[0], by(at, 0.4, 0.0), false);
        assert!(w.step(vec![shut], by(at, 1.0, 1.0), now).is_empty());
        let open = Thing {
            taken: true,
            ..shut
        };
        assert_eq!(w.step(vec![open], by(at, 1.0, 1.0), now), [place]);
        // Seen open the first time, too; another thing that is taken, not.
        assert_eq!(Watch::new().step(vec![open], at, now), [place]);
        let other = thing(7, at, true);
        assert!(Watch::new().step(vec![other], at, now).is_empty());
    }

    #[test]
    fn what_was_opened_before_is_known_by_where_it_is() {
        let ((a, box_at), (b, scoop_at)) = (alone("lootboxes"), alone("scoops"));
        let all = [
            (BOXES[1], by(box_at, 1.0, 0.0)),
            (SCOOPS[1], by(scoop_at, 0.0, 1.0)),
            // A box far from any place, another thing at one.
            (BOXES[0], [90_000.0, 0.0, 0.0]),
            (7, box_at),
        ];
        assert_eq!(opened(&all), [a, b].into());
    }

    #[test]
    fn a_box_is_had_once_it_is_open() {
        let (place, at) = alone("lootboxes");
        let (me, begin) = (by(at, 0.8, 0.0), Instant::now());
        for model in BOXES {
            let mut w = Watch::new();
            looks(&mut w, &[thing(model, at, false)], me, begin, 0..5);
            let open = thing(model, at, true);
            assert_eq!(w.step(vec![open], me, begin), [place]);
            // Not one that is out of reach.
            let away = by(at, 4.0, 0.0);
            assert!(Watch::new().step(vec![open], away, begin).is_empty());
        }
    }

    #[test]
    fn a_safe_is_had_once_something_was_taken_out_of_it() {
        let (place, at) = alone("safes");
        let (me, begin) = (by(at, 0.8, 0.0), Instant::now());
        let after = |n: u64| begin + Duration::from_millis(200 * n);
        for (model, _, high) in SAFES {
            let safe = thing(model, at, false);
            let up = |mut t: Thing, by: f32| {
                t.at[2] += by;
                t
            };
            let cash = up(thing(7, by(at, 0.1, 0.1), false), 0.08);
            let begun = |first: &[Thing]| {
                let mut w = Watch::new();
                looks(&mut w, first, me, begin, 0..4);
                w
            };
            // It is taken; or it is gone; or it is on its way.
            let taken = Thing {
                taken: true,
                ..cash
            };
            assert_eq!(
                begun(&[safe, cash]).step(vec![safe, taken], me, after(4)),
                [place]
            );
            assert_eq!(begun(&[safe, cash]).step(vec![safe], me, after(4)), [place]);
            let moved = up(cash, 0.04);
            let mut w = begun(&[safe, cash]);
            assert!(w.step(vec![safe, moved], me, after(4)).is_empty());
            assert_eq!(w.step(vec![safe], me, after(5)), [place]);
            // Come back to after a jump, as well.
            let mut w = begun(&[safe, cash]);
            looks(&mut w, &[safe, cash], by(at, 3.0, 0.0), begin, 4..9);
            looks(&mut w, &[safe, cash], me, begin, 9..14);
            assert_eq!(w.step(vec![safe], me, after(14)), [place]);
            // From on top of it, or beside it.
            for out in [up(cash, high), thing(7, by(at, 0.5, 0.1), false)] {
                assert!(
                    begun(&[safe, out])
                        .step(vec![safe], me, after(4))
                        .is_empty()
                );
            }
            // With the safe, as the player left, or a while ago: nothing.
            assert!(begun(&[safe, cash]).step(vec![], me, after(4)).is_empty());
            let away = by(at, 9.0, 0.0);
            assert!(
                begun(&[safe, cash])
                    .step(vec![safe], away, after(4))
                    .is_empty()
            );
            assert!(
                begun(&[safe, cash])
                    .step(vec![safe], me, after(60))
                    .is_empty()
            );
        }
    }

    /// What the player wears moves with them, over a safe as well.
    #[test]
    fn what_is_on_the_player_is_not_taken_from_a_safe() {
        let (_, at) = alone("safes");
        let begin = Instant::now();
        let mut w = Watch::new();
        for n in 0..40u64 {
            let sway = (n % 7) as f32 * 0.02;
            let me = by(at, 0.2 - sway, 0.0);
            let mut all = vec![thing(SAFES[0].0, at, false)];
            all.push(Thing {
                turned: sway * 9.0,
                ..thing(8, by(me, 0.1, 0.0), false)
            });
            if n % 10 < 5 {
                all.push(thing(9, by(me, -0.1 - sway, 0.1), false));
            }
            let when = begin + Duration::from_millis(200 * n);
            assert!(w.step(all, me, when).is_empty(), "{n}");
        }
    }

    #[test]
    fn a_turn_is_the_short_way_round() {
        assert!((turn(3.1, -3.1) - 0.083).abs() < 0.01);
        assert!((turn(0.0, 1.5) - 1.5).abs() < 0.001);
    }

    /// Where the game can be asked they are not told as ticked by hand; what
    /// is near is by them only, and none that is ticked.
    #[test]
    fn of_two_places_side_by_side_none_is_guessed() {
        let d = map::data();
        let mut two = None;
        for i in places_of("safes") {
            for j in places_of("safes").filter(|&j| j > i) {
                let (a, b) = (&d.places[i], &d.places[j]);
                let off = (a.x - b.x).hypot(a.y - b.y);
                if off < 0.5 && a.z == b.z {
                    two = Some([a.x, a.y, a.z.unwrap_or(0) as f32]);
                }
            }
        }
        if let Some(at) = two {
            assert_eq!(place_at("safes", at, SAFE_BY), None);
        }
        let (place, at) = alone("safes");
        assert_eq!(place_at("safes", at, SAFE_BY), Some(place));
        assert_eq!(place_at("safes", by(at, 20.0, 0.0), SAFE_BY), None);
    }
}
