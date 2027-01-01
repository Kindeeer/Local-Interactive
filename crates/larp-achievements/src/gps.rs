//! "Better GPS": what the mod does with the game's own way to a place. All
//! of it is off until it is switched on, each part of it by itself: the
//! minimap nearer or farther, arrows on the road, the player's own
//! destination back after a trip, tours put in a shorter order, a way
//! without motorways or against one-way roads, and turn signals. (The game's
//! part is the host's.)

use super::map_page::Shot;
use super::{Lang, checklist, on_off, stepped, switch};

/// How near the minimap can be, in percent of the game's own, as stepped
/// through.
const ZOOMS: [u8; 16] = [
    50, 60, 70, 80, 90, 100, 110, 120, 130, 140, 150, 160, 170, 180, 190, 200,
];

/// What the arrows on the road are painted in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ArrowColor {
    /// As the way on the minimap.
    Route,
    White,
    Yellow,
    Orange,
    Red,
    Pink,
    Purple,
    Blue,
    Green,
}

impl ArrowColor {
    pub const ALL: [ArrowColor; 9] = [
        ArrowColor::Route,
        ArrowColor::White,
        ArrowColor::Yellow,
        ArrowColor::Orange,
        ArrowColor::Red,
        ArrowColor::Pink,
        ArrowColor::Purple,
        ArrowColor::Blue,
        ArrowColor::Green,
    ];

    /// As the settings' file names it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            ArrowColor::Route => "route",
            ArrowColor::White => "white",
            ArrowColor::Yellow => "yellow",
            ArrowColor::Orange => "orange",
            ArrowColor::Red => "red",
            ArrowColor::Pink => "pink",
            ArrowColor::Purple => "purple",
            ArrowColor::Blue => "blue",
            ArrowColor::Green => "green",
        }
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        let key = match self {
            ArrowColor::Route => "@gps_c_route",
            ArrowColor::White => "@gps_c_white",
            ArrowColor::Yellow => "@gps_c_yellow",
            ArrowColor::Orange => "@gps_c_orange",
            ArrowColor::Red => "@gps_c_red",
            ArrowColor::Pink => "@gps_c_pink",
            ArrowColor::Purple => "@gps_c_purple",
            ArrowColor::Blue => "@gps_c_blue",
            ArrowColor::Green => "@gps_c_green",
        };
        checklist::word(lang, key)
    }

    /// About what it looks like (for the pictures of it).
    pub(crate) fn rgb(self) -> super::paint::Rgb {
        match self {
            ArrowColor::Route => [0xff, 0x6f, 0xa8],
            ArrowColor::White => [0xf4, 0xf4, 0xf6],
            ArrowColor::Yellow => [0xf6, 0xd1, 0x45],
            ArrowColor::Orange => [0xf5, 0x8f, 0x35],
            ArrowColor::Red => [0xe8, 0x45, 0x45],
            ArrowColor::Pink => [0xf7, 0x84, 0xc4],
            ArrowColor::Purple => [0x9a, 0x67, 0xe8],
            ArrowColor::Blue => [0x4a, 0x9c, 0xf0],
            ArrowColor::Green => [0x55, 0xc4, 0x6a],
        }
    }

    fn named(name: &str) -> Option<ArrowColor> {
        let name = name.trim().to_ascii_lowercase();
        ArrowColor::ALL.into_iter().find(|c| c.name() == name)
    }

    fn step(self, forward: bool) -> ArrowColor {
        let all = ArrowColor::ALL;
        let at = all.iter().position(|&c| c == self).unwrap_or(0);
        all[(at + if forward { 1 } else { all.len() - 1 }) % all.len()]
    }
}

/// Its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Gps {
    /// How near the minimap is on foot, and in a vehicle, in percent of the
    /// game's own (more is nearer).
    pub on_foot: u8,
    pub in_vehicle: u8,
    /// Arrows on the road along the way, and what they are painted in.
    pub arrows: bool,
    pub arrow_color: ArrowColor,
    /// The player's own destination is set again once a trip is over.
    pub keep_goal: bool,
    /// A tour is put in the order that is shortest.
    pub short_tours: bool,
    /// The way keeps off motorways; it may go against one-way roads.
    pub no_motorways: bool,
    pub wrong_way: bool,
    /// The vehicle's turn signals go on by themselves before a turn.
    pub signals: bool,
}

impl Gps {
    /// All of it off, the game as it is.
    pub const OFF: Gps = Gps {
        on_foot: 100,
        in_vehicle: 100,
        arrows: false,
        arrow_color: ArrowColor::Route,
        keep_goal: false,
        short_tours: false,
        no_motorways: false,
        wrong_way: false,
        signals: false,
    };

    /// How many of its parts can be on.
    #[cfg(test)]
    pub(crate) const PARTS: usize = 8;

    /// Whether the game is to do something for it.
    pub fn for_the_game(&self) -> bool {
        (self.on_foot, self.in_vehicle) != (100, 100)
            || self.arrows
            || self.no_motorways
            || self.wrong_way
            || self.signals
    }

    /// So much more of the world the minimap shows at the most, 1 as usual.
    pub(crate) fn farther(&self) -> f32 {
        100.0 / f32::from(self.on_foot.min(self.in_vehicle).min(100))
    }

    /// How many of its parts are on.
    #[cfg(test)]
    pub(crate) fn on(&self) -> usize {
        let zooms = [self.on_foot, self.in_vehicle].map(|z| z != 100);
        let others = [
            self.arrows,
            self.keep_goal,
            self.short_tours,
            self.no_motorways,
            self.wrong_way,
            self.signals,
        ];
        zooms.iter().chain(&others).filter(|&&on| on).count()
    }
}

/// One of its settings.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub(crate) enum Part {
    OnFoot,
    InVehicle,
    Arrows,
    ArrowColor,
    KeepGoal,
    ShortTours,
    NoMotorways,
    WrongWay,
    Signals,
}

impl Part {
    pub(crate) const ALL: [Part; 9] = [
        Part::OnFoot,
        Part::InVehicle,
        Part::Arrows,
        Part::ArrowColor,
        Part::Signals,
        Part::NoMotorways,
        Part::WrongWay,
        Part::KeepGoal,
        Part::ShortTours,
    ];

    /// As the settings' file names it.
    pub(crate) fn name(self) -> &'static str {
        match self {
            Part::OnFoot => "gps_minimap_on_foot",
            Part::InVehicle => "gps_minimap_in_vehicle",
            Part::Arrows => "gps_arrows",
            Part::ArrowColor => "gps_arrows_color",
            Part::KeepGoal => "gps_keep_destination",
            Part::ShortTours => "gps_shorter_tours",
            Part::NoMotorways => "gps_avoid_motorways",
            Part::WrongWay => "gps_one_way_both_ways",
            Part::Signals => "gps_turn_signals",
        }
    }

    /// Its name and what it does.
    pub(crate) fn word(self) -> &'static str {
        match self {
            Part::OnFoot => "@gps_foot",
            Part::InVehicle => "@gps_vehicle",
            Part::Arrows => "@gps_arrows",
            Part::ArrowColor => "@gps_color",
            Part::KeepGoal => "@gps_keep",
            Part::ShortTours => "@gps_tours",
            Part::NoMotorways => "@gps_motorways",
            Part::WrongWay => "@gps_wrong_way",
            Part::Signals => "@gps_signals",
        }
    }

    /// The picture that shows what it does.
    pub(crate) fn shot(self) -> Shot {
        match self {
            Part::OnFoot => Shot::OnFoot,
            Part::InVehicle => Shot::InVehicle,
            Part::Arrows | Part::ArrowColor | Part::Signals => Shot::Road,
            Part::NoMotorways => Shot::Motorways,
            Part::WrongWay => Shot::OneWay,
            Part::KeepGoal | Part::ShortTours => Shot::Tour,
        }
    }

    /// Whether it is as at first.
    pub(crate) fn as_at_first(self, gps: &Gps) -> bool {
        self.as_in(*gps, &Gps::OFF) == *gps
    }

    /// Whether it is on or off; None: it has another value.
    pub(crate) fn switch(self, gps: &Gps) -> Option<bool> {
        match self {
            Part::OnFoot | Part::InVehicle | Part::ArrowColor => None,
            Part::Arrows => Some(gps.arrows),
            Part::KeepGoal => Some(gps.keep_goal),
            Part::ShortTours => Some(gps.short_tours),
            Part::NoMotorways => Some(gps.no_motorways),
            Part::WrongWay => Some(gps.wrong_way),
            Part::Signals => Some(gps.signals),
        }
    }

    /// Its value, as it is told.
    pub(crate) fn value(self, gps: &Gps, lang: Lang) -> String {
        match self {
            Part::OnFoot => format!("{}%", gps.on_foot),
            Part::InVehicle => format!("{}%", gps.in_vehicle),
            Part::ArrowColor => gps.arrow_color.label(lang).to_owned(),
            _ => match self.switch(gps) {
                Some(true) => checklist::word(lang, "@on").to_owned(),
                _ => super::words(lang).off.to_owned(),
            },
        }
    }

    /// What the settings' file says of it.
    fn written(self, gps: &Gps) -> String {
        match self {
            Part::OnFoot => gps.on_foot.to_string(),
            Part::InVehicle => gps.in_vehicle.to_string(),
            Part::ArrowColor => gps.arrow_color.name().to_owned(),
            _ => on_off(self.switch(gps) == Some(true)).to_owned(),
        }
    }

    /// The settings with it stepped on, or back.
    pub(crate) fn stepped(self, mut gps: Gps, forward: bool) -> Gps {
        let zoom = |now| stepped(&ZOOMS, now, forward, false);
        match self {
            Part::OnFoot => gps.on_foot = zoom(gps.on_foot),
            Part::InVehicle => gps.in_vehicle = zoom(gps.in_vehicle),
            Part::ArrowColor => gps.arrow_color = gps.arrow_color.step(forward),
            Part::Arrows => gps.arrows = !gps.arrows,
            Part::KeepGoal => gps.keep_goal = !gps.keep_goal,
            Part::ShortTours => gps.short_tours = !gps.short_tours,
            Part::NoMotorways => gps.no_motorways = !gps.no_motorways,
            Part::WrongWay => gps.wrong_way = !gps.wrong_way,
            Part::Signals => gps.signals = !gps.signals,
        }
        gps
    }

    /// The settings with it as in `from`.
    fn as_in(self, mut gps: Gps, from: &Gps) -> Gps {
        match self {
            Part::OnFoot => gps.on_foot = from.on_foot,
            Part::InVehicle => gps.in_vehicle = from.in_vehicle,
            Part::Arrows => gps.arrows = from.arrows,
            Part::ArrowColor => gps.arrow_color = from.arrow_color,
            Part::KeepGoal => gps.keep_goal = from.keep_goal,
            Part::ShortTours => gps.short_tours = from.short_tours,
            Part::NoMotorways => gps.no_motorways = from.no_motorways,
            Part::WrongWay => gps.wrong_way = from.wrong_way,
            Part::Signals => gps.signals = from.signals,
        }
        gps
    }
}

/// Another value of one of them, kept.
pub(crate) fn step(part: Part, forward: bool) {
    keep(part, part.stepped(super::config().gps, forward));
}

/// One of them as it is by itself.
pub(crate) fn put_back(part: Part) {
    keep(part, part.as_in(super::config().gps, &Gps::OFF));
}

fn keep(part: Part, gps: Gps) {
    super::change_config(|c| c.gps = gps, part.name(), &part.written(&gps));
}

/// A line of the settings' file, `key` one of these: whether its value is
/// one there is. None: another key.
pub(crate) fn read(gps: &mut Gps, key: &str, value: &str) -> Option<bool> {
    let part = Part::ALL.into_iter().find(|p| p.name() == key)?;
    let zoom = |to: &mut u8| {
        let value = value.trim_end_matches('%').trim().parse::<u8>().ok();
        let value = value.filter(|v| (ZOOMS[0]..=200).contains(v));
        value.map(|v| *to = v).is_some()
    };
    Some(match part {
        Part::OnFoot => zoom(&mut gps.on_foot),
        Part::InVehicle => zoom(&mut gps.in_vehicle),
        Part::ArrowColor => ArrowColor::named(value)
            .map(|c| gps.arrow_color = c)
            .is_some(),
        _ => match switch(value) {
            Some(on) if part.switch(gps) != Some(on) => {
                *gps = part.stepped(*gps, true);
                true
            }
            on => on.is_some(),
        },
    })
}

/// How it is set now.
pub fn gps() -> Gps {
    super::config().gps
}

/// What the settings' file has of it at first.
pub(crate) const IN_THE_FILE: &str = "\
; Better GPS (all of it off at first). How near the minimap is, on foot and in a vehicle, in
; percent (50 to 200, 100 as the game has it; not together with another mod that does this).
gps_minimap_on_foot = 100
gps_minimap_in_vehicle = 100
; Arrows on the road along the way (on or off), and their colour: route (as on the minimap),
; white, yellow, orange, red, pink, purple, blue or green.
gps_arrows = off
gps_arrows_color = route
; The turn signals go on by themselves before a turn: on or off.
gps_turn_signals = off
; The way keeps off motorways, and may go against one-way roads: on or off each.
gps_avoid_motorways = off
gps_one_way_both_ways = off
; Your own destination is set again once a route or a tour is over: on or off.
gps_keep_destination = off
; A tour goes through its places in the shortest order: on or off.
gps_shorter_tours = off
";

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_read_as_it_is_written() {
        let mut gps = Gps::OFF;
        assert_eq!((gps.on(), gps.farther()), (0, 1.0));
        for part in Part::ALL {
            gps = part.stepped(gps, false);
        }
        assert_eq!(
            (gps.on(), gps.on_foot, gps.in_vehicle),
            (Gps::PARTS, 90, 90)
        );
        assert_eq!(gps.arrow_color, ArrowColor::Green);
        let mut read_back = Gps::OFF;
        for part in Part::ALL {
            let wrote = part.written(&gps);
            assert_eq!(read(&mut read_back, part.name(), &wrote), Some(true));
        }
        assert_eq!(read_back, gps);
        for part in Part::ALL {
            gps = part.as_in(gps, &Gps::OFF);
        }
        assert_eq!(gps, Gps::OFF);
        for (key, value) in [
            ("gps_minimap_on_foot", "49"),
            ("gps_minimap_in_vehicle", "201"),
            ("gps_arrows", "x"),
            ("gps_arrows_color", "x"),
        ] {
            assert_eq!(read(&mut gps, key, value), Some(false));
        }
        assert_eq!((gps, read(&mut gps, "trail", "on")), (Gps::OFF, None));
        // What the file has at first is all of it, off.
        for part in Part::ALL {
            let line = format!("\n{} = {}\n", part.name(), part.written(&Gps::OFF));
            assert!(IN_THE_FILE.contains(&line), "{line}");
        }
    }
}
