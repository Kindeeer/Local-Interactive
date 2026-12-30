//! What "Better GPS" does, as its page and the tutorial show it: made up of
//! our ground with ways the game has planned, and of a road drawn.

use super::tour::{WAY_RGB, chosen, look_at, pins_as_set, signs_on, spread};
use super::*;
use crate::{Config, Gps};

/// One of the pictures.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shot {
    /// The minimap on foot, and in a vehicle.
    OnFoot,
    InVehicle,
    /// A road with a turn ahead: the arrows, the turn signals.
    Road,
    /// The way with motorways and without, along one-way roads and against.
    Motorways,
    OneWay,
    /// A tour, and the player's own destination after it.
    Tour,
}

impl Shot {
    /// Of the settings those it shows, the others as at first.
    fn of(self, gps: &Gps) -> Gps {
        let off = Gps::OFF;
        match self {
            Shot::OnFoot => Gps {
                on_foot: gps.on_foot,
                ..off
            },
            Shot::InVehicle => Gps {
                in_vehicle: gps.in_vehicle,
                ..off
            },
            Shot::Road => Gps {
                arrows: gps.arrows,
                arrow_color: gps.arrow_color,
                signals: gps.signals,
                ..off
            },
            Shot::Motorways => Gps {
                no_motorways: gps.no_motorways,
                ..off
            },
            Shot::OneWay => Gps {
                wrong_way: gps.wrong_way,
                ..off
            },
            Shot::Tour => Gps {
                keep_goal: gps.keep_goal,
                short_tours: gps.short_tours,
                ..off
            },
        }
    }
}

/// What a picture is painted for: which, how large, how, whether the mod's
/// places are on the minimap, the icons' theme and the accent.
type Of = (Shot, (u32, u32), Gps, bool, IconTheme, Rgb);
/// (All of the tutorial's page, and the one before each.)
static SHOTS: Mutex<paint::Kept<Of, Arc<Vec<u32>>>> = Mutex::new(paint::Kept::new(12));

pub(super) fn let_go() {
    SHOTS.lock().unwrap_or_else(PoisonError::into_inner).clear();
}

/// The picture `size` large, with the settings as `c` has them.
pub(crate) fn shot(c: &Config, what: Shot, size: (u32, u32)) -> Option<Arc<Vec<u32>>> {
    let gps = what.of(&c.gps);
    let of = (what, size, gps, c.on_minimap(), c.icon_theme, accent_of(c));
    let mut kept = SHOTS.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(had) = kept.get(&of) {
        return Some(had.clone());
    }
    let mut cv = Canvas::new(size.0, size.1)?;
    match what {
        Shot::OnFoot => minimap(&mut cv, c, (&ONE_WAY, 0), 1.0, gps.on_foot),
        Shot::InVehicle => minimap(&mut cv, c, (&MOTORWAY, 15), 2.4, gps.in_vehicle),
        Shot::Road => road(&mut cv, &gps),
        Shot::Motorways => ways(&mut cv, [&MOTORWAY, &NO_MOTORWAY], gps.no_motorways),
        Shot::OneWay => ways(&mut cv, [&ONE_WAY, &WRONG_WAY], gps.wrong_way),
        Shot::Tour => tour(&mut cv, c, &gps),
    }
    let shown = Arc::new(cv.words().to_vec());
    kept.put(of, shown.clone());
    Some(shown)
}

/// The way the game plans from one place in the city to another, and the
/// one it plans there without motorways.
const MOTORWAY: [(f32, f32); 27] = [
    (255.8, -1513.5),
    (50.3, -1543.5),
    (-110.3, -1587.0),
    (-184.4, -1615.2),
    (-243.4, -1676.7),
    (-389.7, -1704.3),
    (-591.5, -1697.8),
    (-1017.1, -1574.0),
    (-1060.8, -1613.0),
    (-1223.1, -1666.2),
    (-1277.3, -1732.4),
    (-1347.4, -1735.6),
    (-1406.3, -1698.6),
    (-1422.5, -1631.9),
    (-1380.2, -1489.8),
    (-1119.7, -759.0),
    (-967.2, -471.6),
    (-931.1, -330.9),
    (-927.3, -238.7),
    (-952.9, -10.3),
    (-1042.0, -2.6),
    (-1066.2, 12.4),
    (-1064.7, 108.9),
    (-1079.5, 157.8),
    (-1107.3, 180.3),
    (-1192.6, 182.4),
    (-1217.0, 299.2),
];
const NO_MOTORWAY: [(f32, f32); 24] = [
    (255.8, -1513.5),
    (12.0, -1552.3),
    (-170.7, -1607.2),
    (-233.8, -1671.4),
    (-285.6, -1692.4),
    (-446.2, -1708.6),
    (-611.0, -1693.2),
    (-982.4, -1570.2),
    (-991.4, -1528.9),
    (-975.0, -1441.5),
    (-1116.7, -1397.3),
    (-1126.9, -1379.6),
    (-1032.1, -1110.2),
    (-1041.8, -1077.8),
    (-1090.7, -1057.2),
    (-1058.2, -926.8),
    (-1241.5, -853.3),
    (-1185.8, -607.6),
    (-1320.2, -312.7),
    (-1390.1, -245.4),
    (-1537.4, -41.9),
    (-1328.1, 127.4),
    (-1201.8, 174.3),
    (-1217.0, 299.2),
];
/// The same along one-way roads, and against them where that is shorter.
const ONE_WAY: [(f32, f32); 13] = [
    (-701.7, -507.6),
    (-683.1, -497.8),
    (-658.8, -494.1),
    (-618.7, -502.2),
    (-600.3, -500.3),
    (-591.9, -483.8),
    (-568.2, -355.4),
    (-566.2, -213.9),
    (-559.9, -199.9),
    (-538.0, -194.1),
    (-446.7, -195.4),
    (-442.9, -204.2),
    (-442.8, -297.0),
];
const WRONG_WAY: [(f32, f32); 9] = [
    (-701.7, -507.6),
    (-683.1, -497.8),
    (-658.8, -494.1),
    (-484.7, -527.6),
    (-462.8, -523.8),
    (-453.5, -503.3),
    (-422.7, -346.4),
    (-424.1, -334.3),
    (-442.7, -299.8),
];

/// Where a way begins, its first step level and of length 1.
fn begins(way: &[(f32, f32)]) -> crate::Here {
    let (x, y) = way[0];
    let (dx, dy) = way.get(1).map_or((0.0, 1.0), |b| (b.0 - x, b.1 - y));
    let far = dx.hypot(dy).max(1e-3);
    crate::Here {
        x,
        y,
        z: 0.0,
        ahead: (dx / far, dy / far),
    }
}

/// A way on the ground, `t` pixels wide.
fn line(cv: &mut Canvas, look: &Look, way: &[(f32, f32)], (t, rgb): (f32, Rgb)) {
    let at: Vec<_> = way.iter().map(|&(x, y)| look.at(x, y)).collect();
    for p in at.windows(2) {
        cv.line(p[0], p[1], t, rgb);
    }
}

/// The mark at the end of a way, `r` large.
fn end(cv: &mut Canvas, (x, y): (f32, f32), r: f32, rgb: Rgb) {
    cv.disc(x, y, r * 1.2, DARK);
    cv.disc(x, y, r, [0xff; 3]);
    cv.disc(x, y, r * 0.66, rgb);
}

/// The minimap with the player where the point `from` of `way` is: `mpp`
/// metres are a pixel of the game's own, nearer by `percent`.
fn minimap(
    cv: &mut Canvas,
    c: &Config,
    (way, from): (&[(f32, f32)], usize),
    mpp: f32,
    percent: u8,
) {
    let k = cv.h as f32 / 168.0;
    let me = begins(&way[from..]);
    let mpp = mpp / k * 100.0 / f32::from(percent.max(1));
    let look = look_at(cv, (me.x, me.y), mpp);
    for look_of in [(8.0 * k, DARK), (5.5 * k, WAY_RGB)] {
        line(cv, &look, &way[from..], look_of);
    }
    if c.on_minimap() {
        let r = 11.0 * k;
        signs_on(cv, &look, r, 40.0 * k);
    }
    player(cv, &me, &look, 0.8 * k);
}

/// Two ways between the same places: the first of them is the way, or with
/// `other` the second; the one it is not is grey under it.
fn ways(cv: &mut Canvas, two: [&[(f32, f32)]; 2], other: bool) {
    let k = cv.h as f32 / 200.0;
    let all = || two.iter().flat_map(|w| w.iter().copied());
    let most = |of: fn((f32, f32)) -> f32| all().map(of).fold(f32::MIN, f32::max);
    let (x0, x1) = (-most(|p| -p.0), most(|p| p.0));
    let (y0, y1) = (-most(|p| -p.1), most(|p| p.1));
    let room = (cv.w as f32 - 44.0 * k, cv.h as f32 - 44.0 * k);
    let mpp = ((x1 - x0) / room.0).max((y1 - y0) / room.1);
    let look = look_at(cv, ((x0 + x1) / 2.0, (y0 + y1) / 2.0), mpp);
    let [is, not] = if other { [two[1], two[0]] } else { two };
    let grey = mix(DARK, [0xff; 3], 0.45);
    for (way, of) in [
        (not, (5.5 * k, DARK)),
        (not, (3.2 * k, grey)),
        (is, (8.5 * k, DARK)),
        (is, (5.5 * k, WAY_RGB)),
    ] {
        line(cv, &look, way, of);
    }
    if let Some(&(x, y)) = is.last() {
        end(cv, look.at(x, y), 8.0 * k, WAY_RGB);
    }
    player(cv, &begins(is), &look, 0.75 * k);
}

/// Where the player is on the picture of a tour, what the tour goes to, and
/// the player's own destination: parts of its width and height. (Always to
/// the nearest is much longer here.)
const FROM: (f32, f32) = (0.42, 0.5);
const STOPS: [(f32, f32); 6] = [
    (0.249, 0.399),
    (0.342, 0.748),
    (0.534, 0.767),
    (0.096, 0.690),
    (0.393, 0.154),
    (0.826, 0.253),
];
const GOAL: (f32, f32) = (0.9, 0.86);

/// A tour from place to place, always to the nearest or in the order that
/// is shortest, and after it to the player's own destination.
fn tour(cv: &mut Canvas, c: &Config, gps: &Gps) {
    let Some(place) = chosen() else {
        return;
    };
    let p = &map::data().places[place];
    let k = cv.h as f32 / 200.0;
    let look = look_at(cv, (p.x + 60.0, p.y - 40.0), 2.1 / k);
    let r = 11.0 * k;
    let on = |(x, y): (f32, f32)| (x * look.w, y * look.h);
    let (from, goal) = (on(FROM), on(GOAL));
    let at = STOPS.map(on);
    let mut order = order_of(&at, from);
    if gps.short_tours {
        order = crate::trip::shortest(from, &order, |i| at[i]);
    }
    let mut way = vec![from];
    way.extend(order.iter().map(|&i| at[i]));
    let last = way[way.len() - 1];
    let grey = mix(DARK, [0xff; 3], 0.55);
    if gps.keep_goal {
        for (t, rgb) in [(7.0, DARK), (4.0, WAY_RGB)] {
            cv.line(last, goal, t * k, rgb);
        }
    }
    for (t, rgb) in [(7.0, DARK), (4.0, accent_of(c))] {
        for p in way.windows(2) {
            cv.line(p[0], p[1], t * k, rgb);
        }
    }
    let of_goal = if gps.keep_goal { WAY_RGB } else { grey };
    end(cv, goal, 11.0 * k, of_goal);
    // (Signs of what is around there.)
    let signs = spread(&look, r, 0.0, |_| true);
    let signs = signs.iter().map(|s| s.0).cycle();
    let pins: Vec<_> = signs.zip(order.iter().map(|&i| at[i])).collect();
    pins_as_set(cv, c, &pins, r, k);
    // Which comes when.
    let f = paint::font(11.0 * k, 700);
    for (n, &(_, (x, y))) in (1..).zip(&pins) {
        let (x, y, t) = (x + r * 0.9, y - r * 0.9, n.to_string());
        cv.disc(x, y, 7.6 * k, DARK);
        cv.disc(x, y, 6.6 * k, [0xff; 3]);
        let wide = cv.width(&t, f);
        cv.text(x - wide / 2.0, crate::small_top(y, f), &t, f, DARK);
    }
    // The player, on the way to the first.
    let me = crate::Here {
        x: look.view.x + (from.0 - look.w / 2.0) * look.mpp,
        y: look.view.y - (from.1 - look.h / 2.0) * look.mpp,
        z: 0.0,
        ahead: (0.0, 1.0),
    };
    player(cv, &me, &look, 0.7 * k);
}

/// The nearest of `at` to `from`, then the nearest to that one, and so on.
fn order_of(at: &[(f32, f32)], from: (f32, f32)) -> Vec<usize> {
    let mut left: Vec<usize> = (0..at.len()).collect();
    let (mut out, mut here) = (Vec::new(), from);
    while !left.is_empty() {
        let far = |i: usize| (at[i].0 - here.0).hypot(at[i].1 - here.1);
        let near = (0..left.len()).min_by(|&a, &b| far(left[a]).total_cmp(&far(left[b])));
        let Some(near) = near else {
            break;
        };
        let next = left.swap_remove(near);
        here = at[next];
        out.push(next);
    }
    out
}

/// A road seen from behind a car, with a turn to the right ahead.
fn road(cv: &mut Canvas, gps: &Gps) {
    let (w, h) = (cv.w as f32, cv.h as f32);
    let horizon = h * 0.28;
    // (A place on the road: metres to the right of the middle, and ahead.)
    let at = |(x, z): (f32, f32)| {
        let near = h * 0.9 / z;
        (w / 2.0 + (x - CAR.0) * near, horizon + HIGH * near)
    };
    // The sky and what is before it.
    let rows = horizon.ceil().max(1.0) as u16;
    for y in 0..rows {
        let t = f32::from(y) / f32::from(rows);
        let y = f32::from(y);
        cv.rect(0.0, y, w, y + 1.0, mix(SKY.0, SKY.1, t * t));
    }
    let one = h * 0.085;
    for i in 0..=(w / one) as u16 {
        let n = u32::from(i).wrapping_mul(0x9e37_79b1) >> 24;
        let (x, high) = (f32::from(i) * one, h * (0.05 + n as f32 / 255.0 * 0.17));
        cv.rect(x, horizon - high, x + one * 0.86, horizon, HOUSES.0);
        for (across, up) in [(0.2, 0.3), (0.5, 0.6), (0.2, 0.8)] {
            let (x, y) = (x + one * across, horizon - high * up);
            let s = one * 0.14;
            cv.rect(x, y, x + s, y + s, HOUSES.1);
        }
    }
    cv.rect(0.0, horizon, w, h, GRASS);
    let area = |cv: &mut Canvas, [x0, x1]: [f32; 2], [z0, z1]: [f32; 2], rgb| {
        let points = [(x0, z0), (x0, z1), (x1, z1), (x1, z0)].map(at);
        cv.polygon(&points, rgb);
    };
    let ours = [-HALF, HALF];
    area(cv, [-HALF - 2.0, HALF + 2.0], [4.4, 90.0], PAVEMENT);
    area(
        cv,
        [-90.0, 90.0],
        [CROSS[0] - 2.0, CROSS[1] + 2.0],
        PAVEMENT,
    );
    area(cv, ours, [4.4, 90.0], ROAD);
    area(cv, [-90.0, 90.0], CROSS, ROAD);
    for [z0, z1] in [[4.4, CROSS[0] - 3.0], [CROSS[1] + 1.0, 90.0]] {
        for x in [-0.22, 0.12] {
            area(cv, [x, x + 0.12], [z0, z1], YELLOW);
        }
        for x in [-HALF + 0.3, HALF - 0.42] {
            area(cv, [x, x + 0.14], [z0, z1], LINE);
        }
    }
    area(
        cv,
        [0.5, HALF - 0.5],
        [CROSS[0] - 2.4, CROSS[0] - 1.6],
        LINE,
    );
    if gps.arrows {
        arrows(cv, at, gps.arrow_color.rgb());
    }
    car(cv, at((CAR.0, CAR.1)), h * 0.9 / CAR.1, gps.signals);
}

/// How high the road is seen from; half its width; where the one across
/// begins and ends; where the car is on it. In metres.
const HIGH: f32 = 4.6;
const HALF: f32 = 5.6;
const CROSS: [f32; 2] = [17.0, 27.0];
const CAR: (f32, f32) = (2.7, 6.7);
const SKY: (Rgb, Rgb) = ([0x33, 0x3c, 0x63], [0xe0, 0x91, 0x86]);
const HOUSES: (Rgb, Rgb) = ([0x2c, 0x2b, 0x42], [0xd9, 0xb0, 0x7c]);
const GRASS: Rgb = [0x35, 0x4a, 0x3c];
const PAVEMENT: Rgb = [0x7d, 0x7a, 0x7c];
const ROAD: Rgb = [0x45, 0x48, 0x50];
const LINE: Rgb = [0xd4, 0xd4, 0xd0];
const YELLOW: Rgb = [0xd9, 0xa8, 0x3a];

/// The arrows along the lane, round the corner and on.
fn arrows(cv: &mut Canvas, at: impl Fn((f32, f32)) -> (f32, f32), rgb: Rgb) {
    let lane = CROSS[0] + HALF / 2.0;
    let round = 4.0;
    let corner = lane - round;
    let bend = round * std::f32::consts::FRAC_PI_2;
    let mut along = CAR.1 + 3.6;
    // (Those far away first: the near ones lie before them.)
    let mut all = Vec::new();
    while along < corner + bend + 16.0 {
        let (x, z, dx, dz) = if along < corner {
            (CAR.0, along, 0.0, 1.0)
        } else if along < corner + bend {
            let (sin, cos) = ((along - corner) / round).sin_cos();
            (CAR.0 + round * (1.0 - cos), corner + round * sin, sin, cos)
        } else {
            (CAR.0 + round + along - corner - bend, lane, 1.0, 0.0)
        };
        all.push((x, z, dx, dz));
        along += 3.3;
    }
    for (x, z, dx, dz) in all.into_iter().rev() {
        let shape = [
            (1.0, 0.0),
            (-0.2, 1.05),
            (-1.0, 1.05),
            (0.2, 0.0),
            (-1.0, -1.05),
            (-0.2, -1.05),
        ];
        // Ahead of it, and to its right.
        let points = shape.map(|(a, r)| at((x + dx * a + dz * r, z + dz * a - dx * r)));
        cv.polygon(&points, rgb);
    }
}

/// The car from behind, its middle on the road at `(x, y)`, `m` pixels a
/// metre; with its turn signal on the right.
fn car(cv: &mut Canvas, (x, y): (f32, f32), m: f32, signal: bool) {
    const BODY: Rgb = [0x3b, 0x6f, 0xc4];
    const RED: Rgb = [0xb8, 0x2b, 0x33];
    const LAMP: Rgb = [0xff, 0xa2, 0x1f];
    let to = |a: f32, up: f32| (x + a * m, y - up * m);
    let part = |cv: &mut Canvas, a: [f32; 2], up: [f32; 2], r: f32, rgb: Rgb| {
        let ((x0, y0), (x1, y1)) = (to(a[0], up[1]), to(a[1], up[0]));
        cv.rounded(x0, y0, x1, y1, r * m, rgb);
    };
    cv.shadow(
        x - m,
        y - 0.2 * m,
        x + m,
        y + 0.1 * m,
        0.1 * m,
        0.3 * m,
        0.6,
    );
    for side in [[-0.92, -0.6], [0.6, 0.92]] {
        part(cv, side, [-0.05, 0.4], 0.06, DARK);
    }
    let roof = [(-0.86, 0.9), (-0.62, 1.42), (0.62, 1.42), (0.86, 0.9)];
    cv.polygon(&roof.map(|(a, up)| to(a, up)), mix(BODY, DARK, 0.25));
    let glass = [(-0.7, 0.92), (-0.54, 1.33), (0.54, 1.33), (0.7, 0.92)];
    cv.polygon(&glass.map(|(a, up)| to(a, up)), [0x1c, 0x22, 0x30]);
    part(cv, [-0.95, 0.95], [0.18, 0.96], 0.14, BODY);
    part(cv, [-0.95, 0.95], [0.18, 0.36], 0.08, mix(BODY, DARK, 0.55));
    part(cv, [-0.24, 0.24], [0.42, 0.56], 0.02, [0xe6, 0xe6, 0xe2]);
    part(cv, [-0.9, -0.5], [0.62, 0.82], 0.05, RED);
    part(cv, [0.5, 0.9], [0.62, 0.82], 0.05, RED);
    if signal {
        let (x, y) = to(0.8, 0.72);
        for (r, t) in [(0.34, 0.16), (0.26, 0.34), (0.19, 0.6)] {
            // (Its light on what is around it.)
            cv.disc(x, y, r * m, mix(BODY, LAMP, t));
        }
        part(cv, [0.66, 0.94], [0.62, 0.82], 0.05, LAMP);
        cv.disc(x, y, 0.08 * m, [0xff, 0xe6, 0xb0]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Each picture changes with what it shows, and with nothing else.
    #[test]
    fn each_shot_shows_its_settings() {
        use crate::gps::Part;
        let drawn = |gps: Gps, what: Shot, size: (u32, u32)| {
            let c = Config {
                gps,
                ..Config::default()
            };
            shot(&c, what, size).unwrap()
        };
        // (As wide for its height as on the page, and in the tutorial.)
        let sizes = [(300, 200), (420, 205)];
        for (part, size) in Part::ALL.into_iter().flat_map(|p| sizes.map(|s| (p, s))) {
            let what = part.shot();
            let mut before = Gps::OFF;
            // (The colour is seen where there are arrows.)
            before.arrows = part == Part::ArrowColor;
            let after = part.stepped(before, true);
            for other in [
                Shot::OnFoot,
                Shot::InVehicle,
                Shot::Road,
                Shot::Motorways,
                Shot::OneWay,
                Shot::Tour,
            ] {
                let (a, b) = (drawn(before, other, size), drawn(after, other, size));
                let changed = a.iter().zip(b.iter()).filter(|(a, b)| a != b).count();
                assert_eq!(changed > 40, other == what, "{part:?} {other:?}: {changed}");
            }
        }
    }

    /// The ways as they were in the game: the one without motorways and the
    /// one against one-way roads go between the same places, and are shorter.
    #[test]
    fn the_ways_go_between_the_same_places() {
        let long = |way: &[(f32, f32)]| -> f32 {
            let one = |p: &[(f32, f32)]| (p[1].0 - p[0].0).hypot(p[1].1 - p[0].1);
            way.windows(2).map(one).sum()
        };
        for (is, other) in [
            (&MOTORWAY[..], &NO_MOTORWAY[..]),
            (&ONE_WAY[..], &WRONG_WAY[..]),
        ] {
            assert_eq!(is[0], other[0]);
            let (a, b) = (is[is.len() - 1], other[other.len() - 1]);
            assert!((a.0 - b.0).hypot(a.1 - b.1) < 5.0);
            assert!(long(other) < long(is));
        }
    }
}
