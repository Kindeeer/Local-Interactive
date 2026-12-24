//! How large the player has the game show its texts and signs, of the game's
//! own settings: what is ours goes along.

use std::sync::{Mutex, PoisonError};

/// How large they are, 1 the game's usual size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sizes {
    /// Its texts, and all that is about them (the signs, too).
    pub text: f32,
    /// The signs on its map, and those on its minimap: that much larger yet.
    pub map: f32,
    pub minimap: f32,
    /// All of its interface: VODKA can have it larger or smaller.
    pub interface: f32,
}

impl Sizes {
    const USUAL: Sizes = Sizes {
        text: 1.0,
        map: 1.0,
        minimap: 1.0,
        interface: 1.0,
    };

    /// By where its settings stand: the texts' of 1 to 4 (the first two are
    /// as large over the game), the signs' large or not. What is none of
    /// these is the usual.
    pub fn of(text: u32, map: u32, minimap: u32) -> Sizes {
        Sizes {
            text: match text {
                3 => 1.25,
                4 => 1.5,
                _ => 1.0,
            },
            map: if map == 1 { 1.2 } else { 1.0 },
            minimap: if minimap == 1 { 1.22 } else { 1.0 },
            interface: 1.0,
        }
    }

    /// The same in an interface laid out on a sheet `wide` by `high`: that of
    /// 16:9 is 3840 by 2160, on a wider screen it is wider, on one less wide
    /// higher. A smaller sheet shows larger.
    pub fn on_a_sheet(self, (wide, high): (f32, f32)) -> Sizes {
        let small = (wide / 3840.0).min(high / 2160.0);
        let known = (0.45..=1.35).contains(&small);
        let interface = if known { 1.0 / small } else { 1.0 };
        Sizes { interface, ..self }
    }

    /// How large the texts of what is ours over the game are.
    pub(crate) fn over(self) -> f32 {
        self.text * self.interface
    }

    pub(crate) fn on_the_map(self) -> f32 {
        self.text * self.map
    }

    pub(crate) fn on_the_minimap(self) -> f32 {
        self.text * self.minimap
    }
}

static NOW: Mutex<Sizes> = Mutex::new(Sizes::USUAL);

/// The host tells how the game has them now.
pub fn game_sizes(now: Sizes) {
    *NOW.lock().unwrap_or_else(PoisonError::into_inner) = now;
}

pub(crate) fn sizes() -> Sizes {
    *NOW.lock().unwrap_or_else(PoisonError::into_inner)
}

/// How high a picture of 16:9 as wide as this one is, or this one's own
/// height if that is less: what the game sizes its signs and its minimap by.
/// (On a wide screen by the height; on one less wide, a 16:10 say, they are
/// as large as its width has room for.)
pub(crate) fn games_height((w, h): (u32, u32)) -> u32 {
    h.min((w * 9 + 8) / 16)
}

/// How many pixels a unit of the game's interface has (1920 by 1080 of them
/// on a 16:9 at its usual size).
pub(crate) fn unit(area: (u32, u32)) -> f32 {
    games_height(area) as f32 / 1080.0 * sizes().interface
}

/// How large the page is with the player's own size of it (in percent) and
/// the game's `text`: with the game's no larger than fits it.
pub(crate) fn of_the_page(own: u8, text: f32) -> f32 {
    let own = f32::from(own) / 100.0;
    (own * text).min(own.max(1.3))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_the_games() {
        assert_eq!(Sizes::of(2, 0, 0), Sizes::USUAL);
        assert_eq!(Sizes::of(1, 0, 0), Sizes::USUAL);
        assert_eq!(Sizes::of(900, 7, 9), Sizes::USUAL);
        let most = Sizes::of(4, 1, 1);
        assert!((most.on_the_map() - 1.8).abs() < 1e-3);
        assert!((most.on_the_minimap() - 1.83).abs() < 1e-3);
    }

    /// As read of it on 23 December 2026: 21:9, 32:9, 16:10 and 4:3, and
    /// 3440x1440 with VODKA's `hud_scale` at 1.3.
    #[test]
    fn the_interface_as_vodka_has_it() {
        let of = |wide, high| Sizes::USUAL.on_a_sheet((wide, high)).interface;
        for (wide, high) in [
            (3840, 2160),
            (5160, 2160),
            (7680, 2160),
            (3840, 2400),
            (3840, 2880),
        ] {
            assert_eq!(of(wide as f32, high as f32), 1.0, "{wide} {high}");
        }
        assert!((of(3969.0, 1662.0) - 1.3).abs() < 1e-3);
        assert!((of(4800.0, 2700.0) - 0.8).abs() < 1e-3);
        // What is no such sheet changes nothing.
        assert!(of(0.0, 0.0) == 1.0 && of(f32::NAN, 9.0) == 1.0 && of(1e9, 1e9) == 1.0);
    }

    #[test]
    fn by_the_height_or_the_width() {
        assert_eq!(games_height((1920, 1080)), 1080);
        assert_eq!(games_height((1366, 768)), 768);
        assert_eq!(games_height((3440, 1440)), 1440);
        assert_eq!(games_height((1920, 1200)), 1080);
        assert_eq!(games_height((1728, 1080)), 972);
    }

    #[test]
    fn the_page_still_fits() {
        assert_eq!(of_the_page(100, 1.0), 1.0);
        assert_eq!(of_the_page(100, 1.25), 1.25);
        assert_eq!(of_the_page(100, 1.5), 1.3);
        assert_eq!(of_the_page(130, 1.5), 1.3);
        assert!((of_the_page(70, 1.5) - 1.05).abs() < 1e-3);
    }
}
