//! Arrows on the road along the way: the chevrons the game has for its
//! races, laid on the ground. Each lies still where it was laid, so many
//! metres before the way's end, and is taken away as the player comes to it.
//!
//! The game has room for a number of them: some is always left to it. Theirs
//! are not touched: one is ours only while it is where we put it. The colour
//! is that of one kind of chevron the game itself has no use for.

use std::time::{Duration, Instant};

use larp_achievements::ArrowColor;

use crate::mem::game;

use super::way::{Way, far};
use super::{At, GROUND, ask, known, read_into, read_u32, read_u64};

/// What makes one, how large it is, how it looks, what takes it away, and
/// how much of it shows.
const MAKE: usize = 0x39f_9760;
const SIZE: usize = 0x39f_9e60;
const LOOK: usize = 0x39f_4780;
const TAKE: usize = 0x39f_4620;
const FADE: usize = 0x39f_a040;
pub(super) const CODE: [(usize, usize, u64); 5] = [
    (MAKE, 0x406, 0xb648_934d_c032_faee),
    (SIZE, 0x233, 0x12c3_abd6_4b02_df3e),
    (LOOK, 0x27e, 0x836c_38d9_0338_d948),
    (TAKE, 0x158, 0x950d_755f_f25d_3b30),
    (FADE, 0x53, 0x156b_1010_9a62_416c),
];
/// All there are, how long each is, and in one: what it is made of (0: none
/// is there) and where it is. Which is free next, and how many there are.
const ALL: usize = 0x914_b7e0;
const EACH: usize = 0x150;
const PLACE: usize = 0x120;
const NEXT_FREE: usize = 0x914_b3d0;
const IN_USE: usize = 0x914_b5d8;
const ROOM: u32 = 128;
/// So many of them are the game's.
const LEFT_TO_THE_GAME: u32 = 48;

/// The kinds there are, by name: where, and how many.
const KINDS: usize = 0x914_b398;
const KINDS_MANY: usize = 0x914_b3a0;
/// Ours, and the races', which is left as it is.
const OURS: u32 = 0x6538_c6cc;
const RACES: u32 = 0xc792_8b7e;
/// How one is there: seen.
const SEEN: u32 = 0xb68b_7ff0;

/// How far from the player they begin, how far they go, and how far apart
/// they are, in metres; one so near is behind; it fades over so much before.
const FIRST: f32 = 9.0;
const REACH: f32 = 180.0;
const APART: f32 = 6.0;
const BEHIND: f32 = 3.0;
const FADES: f32 = 8.0;
const SHADES: f32 = 8.0;
/// None on the last few metres.
const LAST: f32 = 4.0;
/// So far from the way (metres) nobody follows it.
const OFF: f32 = 30.0;
/// One so far beside the way does not lie on it (any more).
const BESIDE: f32 = 0.8;
/// How the way goes there is seen over so much of it, to either side.
const AROUND: f32 = 4.0;
/// So many are laid at a time.
const AT_A_TIME: usize = 3;
/// Whoever stands so long needs none.
const STANDS: Duration = Duration::from_secs(10);
/// How large they are (1.4 m wide), and half their thickness at size 1.
const LARGE: f32 = 2.0;
const THICK: f32 = 0.043;
/// The ground is looked for from so far above the way, and so far from it
/// it is something else (a bridge over it); where there is none yet the
/// arrow lies so far above the way, and is laid again nearer to it.
const ABOVE: f32 = 2.0;
const WITHIN: f32 = 3.0;
const OVER: f32 = 0.2;
const NEARER: f32 = 90.0;
const TRIES: Duration = Duration::from_secs(1);
/// No road is steeper, along and across (else it is a kerb).
const STEEP: (f32, f32) = (0.46, 0.21);

/// What the game makes one of: its kind, which way it points, which way is
/// up from it, the third of the two, and where it is.
#[repr(C, align(16))]
struct Made {
    kind: u32,
    _0: [u32; 3],
    along: [f32; 4],
    up: [f32; 4],
    across: [f32; 4],
    at: [f32; 4],
}

/// How it is to look: one name.
#[repr(C)]
struct Looks {
    room: u32,
    many: u32,
    names: *const u32,
    more: u8,
}

struct Arrow {
    /// Which of the game's it is, and where that was put.
    number: u32,
    at: At,
    /// The point of the way it is for, and how far that is from its end.
    of: At,
    left: f32,
    /// How much of it shows, of `SHADES`.
    shade: u8,
    /// There was no ground yet, as last looked.
    floats: Option<Instant>,
}

/// Where the names of our kind's colours are, and what the game had there;
/// the same for how far it jumps back as it blinks.
struct Colours {
    names: Vec<(usize, u32)>,
    jumps: Vec<(usize, u32)>,
}

pub(super) struct Arrows {
    all: Vec<Arrow>,
    /// Whether the game is the one known.
    can: Option<bool>,
    colours: Option<Option<Colours>>,
    colour: Option<ArrowColor>,
    /// Where the player stands, and since when.
    stands: Option<(At, Instant)>,
}

/// The game's names of the colours: the sign's own, its light, and as it
/// blinks. (By name they go with the game's settings for the colour-blind.)
fn names(colour: ArrowColor) -> [u32; 3] {
    let two = |own, light| [own, light, light];
    match colour {
        ArrowColor::Route => [0x2799_c363, 0xec43_f4ee, 0x9f9c_f4d7],
        ArrowColor::White => two(0x067f_a8f3, 0x067f_a8f3),
        ArrowColor::Yellow => two(0x95d0_4bea, 0xd41c_ab1d),
        ArrowColor::Orange => two(0x598c_0df7, 0x1834_3fd7),
        ArrowColor::Red => two(0x780b_9ebb, 0xd85d_c4c1),
        ArrowColor::Pink => two(0xd19f_3df6, 0x06f7_7286),
        ArrowColor::Purple => two(0x50ee_be42, 0x0cdc_e4d3),
        ArrowColor::Blue => two(0x2601_bee4, 0x6188_70ff),
        ArrowColor::Green => two(0xfd7c_0139, 0x1d1f_793f),
    }
}

/// Which of the three each of a kind's twelve is, and how many jumps it has.
const WHICH: [usize; 12] = [1, 0, 1, 0, 0, 2, 1, 0, 0, 0, 1, 0];
const JUMPS: usize = 2;
/// A quarter of a metre, and none.
const JUMP: [u32; 2] = [0x3e80_0000, 0];

fn at_of(at: usize) -> Option<usize> {
    read_u64(at).filter(|&a| a > 0x1_0000).map(|a| a as usize)
}

impl Colours {
    /// Where they are for a kind; None: it is not made as it is known.
    fn of(kind: u32) -> Option<Colours> {
        let image = crate::here::image();
        let many = read_u32(image + KINDS_MANY)? as usize & 0xffff;
        let kinds = at_of(image + KINDS)?;
        let it = (0..many.min(64)).find(|i| read_u32(kinds + i * 16) == Some(kind))?;
        let it = at_of(kinds + it * 16 + 8)?;
        if read_u32(it + 0xc)? != 1 {
            return None;
        }
        let part = at_of(at_of(it + 0x10)?)?;
        let (looks, many) = (
            at_of(part + 0x48)?,
            read_u32(part + 0x50)? as usize & 0xffff,
        );
        let mut c = Colours {
            names: Vec::new(),
            jumps: Vec::new(),
        };
        let keep = |to: &mut Vec<(usize, u32)>, at| read_u32(at).map(|was| to.push((at, was)));
        for i in 0..many.min(16) {
            let tracks = at_of(looks + i * 16 + 8)?;
            for track in [0, 5, 6] {
                let keys = read_u32(tracks + track * 16 + 4)? as usize;
                if keys == 0 {
                    continue;
                }
                let first = at_of(tracks + track * 16 + 8).filter(|_| keys <= 8)?;
                for key in (0..keys).map(|n| first + n * 0x18) {
                    if track == 0 {
                        keep(&mut c.jumps, key + 0x10)?;
                    } else {
                        keep(&mut c.names, key + 0x10)?;
                        keep(&mut c.names, key + 0x14)?;
                    }
                }
            }
        }
        (c.names.len() == WHICH.len() && c.jumps.len() == JUMPS).then_some(c)
    }

    /// Ours, if nothing of it is the races' too.
    fn ours() -> Option<Colours> {
        let (ours, races) = (Colours::of(OURS)?, Colours::of(RACES)?);
        let all = |c: &Colours| -> Vec<usize> {
            c.names.iter().chain(&c.jumps).map(|&(at, _)| at).collect()
        };
        let theirs = all(&races);
        let apart = !all(&ours).iter().any(|at| theirs.contains(at));
        let known = ours.jumps.iter().all(|(_, was)| JUMP.contains(was));
        (apart && known).then_some(ours)
    }

    /// `colour`, or what the game had.
    fn put(&self, colour: Option<ArrowColor>) {
        let write = |at: usize, what: u32| {
            // SAFETY: read there as it was found, aligned, and the game's own
            // data of a kind it has no use for; on its thread.
            unsafe { crate::mem::write(at, what) };
        };
        for (&(at, was), which) in self.names.iter().zip(WHICH) {
            write(at, colour.map_or(was, |c| names(c)[which]));
        }
        for &(at, was) in &self.jumps {
            write(at, colour.map_or(was, |_| 0));
        }
    }
}

type MakeIt = unsafe extern "win64" fn(*const Made) -> i32;
type SizeIt = unsafe extern "win64" fn(u32, f32, u32);
type LookIt = unsafe extern "win64" fn(u32, *const Looks);
type TakeIt = unsafe extern "win64" fn(u32, u8, u32, u8);
type FadeIt = unsafe extern "win64" fn(u32, f32);

fn cross(a: [f32; 3], b: [f32; 3]) -> [f32; 3] {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn four(v: [f32; 3]) -> [f32; 4] {
    [v[0], v[1], v[2], 0.0]
}

/// An arrow at `at` on ground with this normal, which goes along `way` (level,
/// of length 1).
fn lies(at: At, way: [f32; 2], normal: [f32; 3]) -> Made {
    let [nx, ny, nz] = normal;
    // How much the ground rises along the way, and to its right.
    let along = (-(nx * way[0] + ny * way[1]) / nz).clamp(-STEEP.0, STEEP.0);
    let across = (-(nx * way[1] - ny * way[0]) / nz).clamp(-STEEP.1, STEEP.1);
    let a = (1.0 + along * along).sqrt().recip();
    let u = (1.0 + along * along + across * across).sqrt().recip();
    let to = [way[0] * a, way[1] * a, along * a];
    let up = [
        (-way[0] * along - way[1] * across) * u,
        (way[0] * across - way[1] * along) * u,
        u,
    ];
    // (Its underside just over the road.)
    let z = at[2] + 0.03 + THICK * LARGE / u;
    Made {
        kind: OURS,
        _0: [0; 3],
        along: four(to),
        up: four(up),
        across: four(cross(to, up)),
        at: [at[0], at[1], z, at[0]],
    }
}

/// The ground under `at`, a point of the way: how high, and its normal.
///
/// # Safety
/// The game's code is the one known, and this is its thread.
unsafe fn ground(at: At) -> Option<(f32, [f32; 3])> {
    #[repr(C, align(32))]
    struct Out([f32; 8]);
    let (mut z, mut normal) = (Out([0.0; 8]), Out([0.0; 8]));
    let two = |a: f32, b: f32| u64::from(a.to_bits()) | u64::from(b.to_bits()) << 32;
    let with = [
        two(at[0], at[1]),
        u64::from((at[2] + ABOVE).to_bits()),
        &raw mut z as u64,
        &raw mut normal as u64,
    ];
    // SAFETY: as the caller has it; it writes a number and a point there.
    let found = unsafe { ask(GROUND, &with) }[0] & 0xff != 0;
    // SAFETY: ours, written by the call.
    let (z, n) = unsafe {
        (
            (&raw const z.0[0]).read_volatile(),
            (&raw const normal.0).read_volatile(),
        )
    };
    let level = [0.0, 0.0, 1.0];
    let n = [n[0], n[1], n[2]];
    let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
    let good = (long - 1.0).abs() < 0.05 && n[2] >= 0.5;
    (found && (z - at[2]).abs() <= WITHIN).then_some((z, if good { n } else { level }))
}

impl Arrow {
    fn slot(&self) -> usize {
        crate::here::image() + ALL + self.number as usize * EACH
    }

    /// It is still there, where we put it.
    fn is_ours(&self) -> bool {
        let mut at = [0u8; 12];
        read_u64(self.slot()).is_some_and(|made| made != 0)
            && read_into(self.slot() + PLACE, &mut at)
            && (0..3).all(|i| {
                let bytes = [at[i * 4], at[i * 4 + 1], at[i * 4 + 2], at[i * 4 + 3]];
                (f32::from_le_bytes(bytes) - self.at[i]).abs() < 0.01
            })
    }

    /// # Safety
    /// As [`ground`].
    unsafe fn take(&self) {
        if self.is_ours() {
            // SAFETY: as the caller has it, and there is one there.
            unsafe {
                let at = crate::here::image() + TAKE;
                let take: TakeIt = std::mem::transmute(at);
                game(at, || take(self.number, 0, 0, 1));
            }
        }
    }

    /// The one for the point of the way so far before its end; None: there
    /// is no room, or no way.
    ///
    /// # Safety
    /// As [`ground`].
    unsafe fn lay(way: &Way, left: f32, now: Instant) -> Option<Arrow> {
        let image = crate::here::image();
        if read_u32(image + NEXT_FREE)? >= ROOM
            || read_u32(image + IN_USE)? >= ROOM - LEFT_TO_THE_GAME
        {
            return None;
        }
        let along = way.long() - left;
        let of = way.at(along)?;
        let (from, to) = (way.at(along - AROUND)?, way.at(along + AROUND)?);
        let d = [to[0] - from[0], to[1] - from[1]];
        let long = d[0].hypot(d[1]);
        if long < 0.5 {
            return None;
        }
        // SAFETY: as the caller has it.
        let ground = unsafe { ground(of) };
        let (z, normal) = ground.unwrap_or((of[2] + OVER, [0.0, 0.0, 1.0]));
        let made = lies([of[0], of[1], z], [d[0] / long, d[1] / long], normal);
        let looks = Looks {
            room: 1,
            many: 1,
            names: &SEEN,
            more: 0,
        };
        // SAFETY: as the caller has it, of what it was seen to take.
        let number = unsafe {
            let make: MakeIt = std::mem::transmute(image + MAKE);
            let look: LookIt = std::mem::transmute(image + LOOK);
            let size: SizeIt = std::mem::transmute(image + SIZE);
            let number = u32::try_from(game(image + MAKE, || make(&raw const made))?)
                .ok()
                .filter(|&n| n < ROOM)?;
            game(image + LOOK, || look(number, &raw const looks));
            game(image + SIZE, || size(number, LARGE, 0));
            number
        };
        Some(Arrow {
            number,
            at: [made.at[0], made.at[1], made.at[2]],
            of,
            left,
            shade: SHADES as u8,
            floats: ground.is_none().then_some(now),
        })
    }
}

/// How far before the way's end there are to be arrows, the nearest to the
/// player first: `APART` from each other, as the one at `like` is, for a
/// player `along` a way so `long`.
fn places(long: f32, along: f32, like: f32) -> Vec<f32> {
    let most = long - along - FIRST;
    let least = (long - along - REACH).max(LAST);
    let first = like + ((most - like) / APART).floor() * APART;
    std::iter::successors(Some(first), |l| Some(l - APART))
        .take_while(|&l| l >= least)
        .collect()
}

impl Arrows {
    pub const fn new() -> Arrows {
        Arrows {
            all: Vec::new(),
            can: None,
            colours: None,
            colour: None,
            stands: None,
        }
    }

    #[cfg(feature = "pilot")]
    pub fn count(&self) -> usize {
        self.all.len()
    }

    /// Whether anything of ours is there.
    pub fn out(&self) -> bool {
        !self.all.is_empty() || self.colour.is_some()
    }

    /// # Safety
    /// As [`ground`].
    pub unsafe fn take_all(&mut self) {
        for arrow in self.all.drain(..) {
            // SAFETY: as the caller has it.
            unsafe { arrow.take() };
        }
        if self.colour.take().is_some()
            && let Some(Some(colours)) = &self.colours
        {
            colours.put(None);
        }
    }

    fn can(&mut self) -> bool {
        *self.can.get_or_insert_with(|| {
            let can = known(crate::here::image(), &CODE);
            tracing::info!(can, "arrows on the road");
            can
        })
    }

    /// Whether the player stands there for long.
    fn stands(&mut self, me: At, now: Instant) -> bool {
        match self.stands {
            Some((at, since)) if far(at, me) < 2.0 => now.saturating_duration_since(since) > STANDS,
            _ => {
                self.stands = Some((me, now));
                false
            }
        }
    }

    /// The way may be another one: those that lie on it are for another
    /// point of it, the others go.
    ///
    /// # Safety
    /// As [`ground`].
    unsafe fn on_the_way(&mut self, way: &Way) {
        let long = way.long();
        let lies = |a: &Arrow| way.at(long - a.left).is_some_and(|p| far(p, a.of) < BESIDE);
        if self.all.iter().all(lies) {
            return;
        }
        let mut like = None;
        self.all.retain_mut(|a| {
            let on = way.nearest(a.of).filter(|n| n.1 < BESIDE);
            let left = on.map(|n| long - n.0);
            // (All as far apart as the first of them that stays.)
            let fits = left.is_some_and(|l| {
                let like: f32 = *like.get_or_insert(l);
                let off = (l - like).rem_euclid(APART);
                off.min(APART - off) < BESIDE
            });
            if let Some(left) = left.filter(|_| fits) {
                a.left = left;
            } else {
                // SAFETY: as the caller has it.
                unsafe { a.take() };
            }
            fits
        });
    }

    /// They are there along `way` ahead of the player, who is `me`, so far
    /// along it and so far from it.
    ///
    /// # Safety
    /// As [`ground`].
    pub unsafe fn lay(
        &mut self,
        way: &Way,
        me: At,
        (along, off): (f32, f32),
        colour: ArrowColor,
        now: Instant,
    ) {
        if !self.can() {
            return;
        }
        // SAFETY: as the caller has it, all of it.
        unsafe {
            let stands = self.stands(me, now);
            let none = way.points.len() < 2;
            if stands || none || off > OFF {
                // (A way that is planned anew is there again in a moment.)
                if stands || !(none && way.waited_for(now)) {
                    self.take_all();
                }
                return;
            }
            if self.colour != Some(colour) {
                let colours = self.colours.get_or_insert_with(Colours::ours);
                match colours {
                    Some(colours) => colours.put(Some(colour)),
                    None => tracing::warn!("the arrows' colours are not as they are known"),
                }
                self.colour = Some(colour);
            }
            self.on_the_way(way);
            let long = way.long();
            // Those behind go, and those the player went back from, and those
            // that are there no more.
            self.all.retain(|a| {
                let ahead = long - a.left - along;
                let stays = (BEHIND..REACH + 2.0 * APART).contains(&ahead) && a.is_ours();
                if !stays {
                    a.take();
                }
                stays
            });
            let mut laid = 0;
            for a in &mut self.all {
                let ahead = long - a.left - along;
                let shade = ((ahead - BEHIND) / FADES * SHADES)
                    .ceil()
                    .clamp(1.0, SHADES);
                if a.shade != shade as u8 {
                    a.shade = shade as u8;
                    let at = crate::here::image() + FADE;
                    let fade: FadeIt = std::mem::transmute(at);
                    game(at, || fade(a.number, shade / SHADES));
                }
                // The ground may be there by now.
                let tried = |at| now.saturating_duration_since(at) > TRIES;
                if laid < AT_A_TIME && ahead < NEARER && a.floats.is_some_and(tried) {
                    a.floats = Some(now);
                    if ground(a.of).is_some()
                        && let Some(new) = Arrow::lay(way, a.left, now)
                    {
                        a.take();
                        *a = new;
                        laid += 1;
                    }
                }
            }
            let like = self.all.first().map_or(0.0, |a| a.left);
            for left in places(long, along, like) {
                if laid >= AT_A_TIME {
                    break;
                }
                if (self.all.iter()).any(|a| (a.left - left).abs() < APART / 2.0) {
                    continue;
                }
                let Some(arrow) = Arrow::lay(way, left, now) else {
                    break;
                };
                self.all.push(arrow);
                laid += 1;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_where_they_were_as_the_player_goes() {
        let all = places(1000.0, 0.0, 0.0);
        assert_eq!(all[0], 990.0);
        assert_eq!(all.last(), Some(&822.0));
        // The game lets go of the way behind: the same ones, one less near,
        // one more far.
        let next = places(994.0, 0.0, 822.0);
        assert_eq!(next[0], 984.0);
        assert_eq!(next[..next.len() - 1], all[1..]);
        // None on the last metres, none at all at the end.
        assert_eq!(places(20.0, 0.0, 0.0), [6.0]);
        assert!(places(10.0, 0.0, 0.0).is_empty());
    }

    #[test]
    fn an_arrow_lies_on_the_road() {
        let level = lies([1.0, 2.0, 3.0], [0.0, 1.0], [0.0, 0.0, 1.0]);
        assert_eq!(level.along, [0.0, 1.0, 0.0, 0.0]);
        assert_eq!(level.up, [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(level.across, [1.0, 0.0, 0.0, 0.0]);
        assert_eq!(level.at[3], 1.0);
        assert!((level.at[2] - 3.116).abs() < 1e-4);
        // Up a hill to the north, which also falls to the east.
        let n = [0.1f32, -0.2, 1.0];
        let long = (n[0] * n[0] + n[1] * n[1] + n[2] * n[2]).sqrt();
        let n = n.map(|v| v / long);
        let m = lies([0.0; 3], [0.0, 1.0], n);
        assert!(m.along[2] > 0.0);
        let dot = |a: [f32; 4], b: [f32; 4]| a[0] * b[0] + a[1] * b[1] + a[2] * b[2];
        assert!(
            (0..3).all(|i| (m.up[i] - n[i]).abs() < 1e-3),
            "{:?} {n:?}",
            m.up
        );
        assert!(dot(m.along, m.up).abs() < 1e-5 && dot(m.across, m.up).abs() < 1e-5);
        assert_eq!(size_of::<Made>(), 0x50);
        assert_eq!(std::mem::offset_of!(Looks, names), 8);
        // A kerb's side is no road.
        let kerb = lies([0.0; 3], [0.0, 1.0], [0.0, -0.8, 0.6]);
        assert!(kerb.along[2] < 0.45);
    }

    #[test]
    fn each_colour_is_another() {
        let all = ArrowColor::ALL.map(names);
        for (i, a) in all.iter().enumerate() {
            assert!(!all[..i].iter().any(|b| a[0] == b[0]));
        }
    }
}
