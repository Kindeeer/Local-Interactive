//! Our own signs, drawn for the mod: in place of some of the map's own file,
//! and a few it does not have. And which shape a sign's tile is of, so that
//! what a place is can be told before its sign is made out.

/// The signs from here on are none of the file's.
const FIRST: usize = 900;
static NEW: [&[u8]; 3] = [
    include_bytes!("signs/hospital.png"),
    include_bytes!("signs/fire.png"),
    include_bytes!("signs/kirk.png"),
];

/// Our picture of a sign, if there is one.
pub(crate) fn own(icon: usize) -> Option<&'static [u8]> {
    Some(match icon {
        // WAiNK's sights.
        12..=14 => include_bytes!("signs/waink.png"),
        76 => include_bytes!("signs/door.png"),
        78 => include_bytes!("signs/scoop.png"),
        93 => include_bytes!("signs/station.png"),
        99 => include_bytes!("signs/atm.png"),
        100 => include_bytes!("signs/tow.png"),
        117 => include_bytes!("signs/police.png"),
        130 => include_bytes!("signs/pump.png"),
        _ => return NEW.get(icon.checked_sub(FIRST)?).copied(),
    })
}

/// The colour of a tile that the file has only a white mark for: its
/// neighbours' in the filter.
pub(crate) fn colour(icon: usize) -> Option<[u8; 3]> {
    matches!(icon, 94 | 96 | 98 | 102 | 105).then_some([0x84, 0xae, 0xec])
}

/// A tile's shape.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Shape {
    /// The theme's own: what is to be found.
    Own,
    /// The story's missions, and a hospital.
    Circle,
    /// Other missions, strangers and what happens on the way.
    Diamond,
    /// Challenges and sport.
    Hexagon,
    /// Gangs and robberies, and a fire station.
    Octagon,
    /// The police.
    Shield,
}

impl Shape {
    pub(crate) fn of(icon: usize) -> Shape {
        match icon {
            0 | 900 => Shape::Circle,
            1 | 3 | 79 => Shape::Diamond,
            20 | 24..=47 => Shape::Hexagon,
            48..=65 | 100 | 901 => Shape::Octagon,
            117 => Shape::Shield,
            _ => Shape::Own,
        }
    }

    /// How large a mark is on it, against one on a square.
    pub(crate) fn room(self) -> f32 {
        match self {
            Shape::Own => 1.0,
            Shape::Circle | Shape::Shield => 0.92,
            Shape::Octagon | Shape::Hexagon => 0.96,
            Shape::Diamond => 0.86,
        }
    }

    /// How far `(u, v)` of a tile (0 to 1 each way) is from its edge, that
    /// far in from the tile's sides; below 0: on it.
    pub(crate) fn far(self, (u, v): (f32, f32), inset: f32) -> f32 {
        let (x, y) = ((u - 0.5).abs(), v - 0.5);
        let r = 0.5 - inset;
        match self {
            Shape::Own | Shape::Circle => x.hypot(y) - r,
            Shape::Diamond => {
                // (Its corners round, and a little further out.)
                let (h, q) = ((r + 0.05) * std::f32::consts::FRAC_1_SQRT_2, 0.07);
                let s = std::f32::consts::FRAC_1_SQRT_2;
                let (a, b) = (((x + y) * s).abs() - h + q, ((x - y) * s).abs() - h + q);
                a.max(0.0).hypot(b.max(0.0)) + a.max(b).min(0.0) - q
            }
            Shape::Hexagon => {
                let y = y.abs();
                (x * 0.866 + y * 0.5).max(y) - (r + 0.015) * 0.9
            }
            Shape::Octagon => {
                let y = y.abs();
                x.max(y).max((x + y) * std::f32::consts::FRAC_1_SQRT_2) - r * 0.965
            }
            Shape::Shield => {
                // A straight top; below it two arcs that meet in a point.
                let side = if y < -0.08 {
                    x - r * 0.9
                } else {
                    let c = r * 0.75;
                    (x + c).hypot((y + 0.08) * 1.12) - (r * 0.9 + c)
                };
                side.max(-y - r * 0.93)
            }
        }
    }
}
