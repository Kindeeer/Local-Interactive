//! The mod's own map as by night (`map_colors`): its land and water dark,
//! the roads on them lighter; what is written and stands on it stays.

use std::sync::OnceLock;

use crate::{Config, Lang, checklist};

/// What the mod's map is coloured as.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub(crate) enum MapColors {
    #[default]
    Day,
    Night,
    /// By the computer's clock.
    Auto,
}

/// The hours it is night from, and till.
const FROM: u64 = 20;
const TILL: u64 = 7;

impl MapColors {
    const ALL: [MapColors; 3] = [MapColors::Day, MapColors::Night, MapColors::Auto];

    /// Its name in the settings' file.
    pub(crate) fn name(self) -> &'static str {
        ["day", "night", "auto"][self as usize]
    }

    pub(crate) fn named(name: &str) -> Option<MapColors> {
        let is = |c: &MapColors| name.eq_ignore_ascii_case(c.name());
        MapColors::ALL.into_iter().find(is)
    }

    pub(crate) fn label(self, lang: Lang) -> &'static str {
        checklist::word(lang, ["@col_day", "@col_night", "@col_auto"][self as usize])
    }

    pub(crate) fn step(self, forward: bool) -> MapColors {
        let n = MapColors::ALL.len();
        MapColors::ALL[(self as usize + if forward { 1 } else { n - 1 }) % n]
    }

    /// Whether that is by night at `hour`.
    fn at(self, hour: u64) -> bool {
        match self {
            MapColors::Day => false,
            MapColors::Night => true,
            MapColors::Auto => !(TILL..FROM).contains(&hour),
        }
    }
}

/// Whether the map is dark now.
pub(crate) fn night(c: &Config) -> bool {
    c.map_colors.at(crate::now_local() / 3600 % 24)
}

/// `px` as by night: darker, the light ones less so, and a little cooler.
pub(super) fn tint(px: &mut [u32]) {
    static MUCH: OnceLock<[[u32; 3]; 256]> = OnceLock::new();
    // How much of each colour stays, of 65536, by how light it is.
    let much = MUCH.get_or_init(|| {
        std::array::from_fn(|light| {
            let much = 0.18 + 0.40 * light as f32 / 255.0;
            [0.92, 0.98, 1.18].map(|by| (much * by * 65536.0) as u32)
        })
    });
    for p in px {
        let [b, g, r, _] = p.to_le_bytes().map(u32::from);
        let light = (77 * r + 151 * g + 28 * b) >> 8;
        let by = &much[light as usize & 0xff];
        // (Less colourful too.)
        let part = |v: u32, by: u32| ((((v * 4 + light) / 5) * by) >> 16).min(255);
        *p = part(r, by[0]) << 16 | part(g, by[1]) << 8 | part(b, by[2]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_is_night_by_the_clock() {
        let dark = |c: MapColors| (0..24).filter(|&h| c.at(h)).collect::<Vec<_>>();
        assert!(dark(MapColors::Day).is_empty() && dark(MapColors::Night).len() == 24);
        let auto = [0, 1, 2, 3, 4, 5, 6, 20, 21, 22, 23];
        assert_eq!(dark(MapColors::Auto), auto);
        for c in MapColors::ALL {
            assert_eq!(MapColors::named(c.name()), Some(c));
            assert_eq!(c.step(true).step(false), c);
        }
        assert_eq!(MapColors::named("dark"), None);
    }

    #[test]
    fn a_road_stays_lighter_than_the_land() {
        let light = |px: u32| (px >> 16 & 0xff) * 3 + (px >> 8 & 0xff) * 6 + (px & 0xff);
        let (road, land, water) = (0x00e8_e4d0, 0x0090_a890, super::super::WATER);
        let tint = |px: u32| {
            let mut px = [px];
            tint(&mut px);
            px[0]
        };
        assert!(light(tint(road)) * 10 > 17 * light(tint(land)));
        for px in [road, land, water] {
            assert!(light(tint(px)) < light(px) * 6 / 10, "{px:06x}");
        }
    }
}
