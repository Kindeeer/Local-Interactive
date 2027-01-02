//! The places as signs the game draws itself, on its own open map:
//! which of them, where, what each looks like (a picture of its own) and
//! what it is called.

use std::hash::{DefaultHasher, Hash, Hasher};

use super::*;
use crate::config;

/// The sign's radius in its picture, of the picture's side: there is room
/// for how many it stands for, at its corner.
const RADIUS: f32 = 0.3;

/// So many metres a unit no two are near.
const APART: f32 = 0.5;
/// How many are on the open map, the nearest to its middle.
const MAP_MOST: usize = 800;

/// A place's sign.
#[derive(Clone, Copy, PartialEq)]
pub struct Sign {
    pub place: usize,
    /// Where it shows, on the ground; its height is not known of each.
    pub at: (f32, f32, Option<f32>),
    looks: Looks,
    count: u32,
}

impl Sign {
    fn new(place: usize, looks: Looks, count: u32) -> Sign {
        Sign {
            place,
            at: map::circles::circles().on_the_ground(place),
            looks,
            count: count.min(MOST),
        }
    }

    /// Prefer the recorded height for an exact location.
    pub fn use_recorded_height(&mut self) {
        let circles = map::circles::circles();
        self.at.2 = circles
            .spot(self.place)
            .2
            .or(self.at.2)
            .or_else(|| map::ground_at(self.place));
    }

    /// The same, not saying how many it stands for.
    pub fn alone(self) -> Sign {
        Sign { count: 1, ..self }
    }

    /// What tells its picture from others'.
    pub fn look(&self) -> u64 {
        let mut h = DefaultHasher::new();
        // (Only one done has the accent's colour.)
        let accent =
            matches!(self.looks, Looks::Sign { done: true, .. }).then(|| accent_of(config()));
        let c = config();
        let set = (c.icon_size, c.icon_opacity, c.icon_theme);
        (self.looks, self.count, accent, set).hash(&mut h);
        h.finish()
    }

    /// Its picture: red, green, blue and alpha, `side` by `side`.
    pub fn picture(&self, side: usize) -> Option<Vec<u8>> {
        self.picture_scaled(side, 1.0)
    }

    /// Fill more or less of the same sprite without changing its dimensions.
    pub fn picture_scaled(&self, side: usize, scale: f32) -> Option<Vec<u8>> {
        let mut px = vec![0u32; side * side];
        let area = (side as i32, side as i32);
        let radius = side as f32 * RADIUS * scale;
        let (middle, k) = (side as f32 / 2.0, radius / over::RADIUS);
        let c = config();
        let accent = accent_of(c);
        // Leave room for the antialiased edge of the completion badge.
        let badge_limit = (scale > 1.0 && matches!(self.looks, Looks::Sign { done: true, .. }))
            .then_some((middle - 2.0).max(0.0));
        let icon = pin_with_badge_limit(
            self.looks,
            radius,
            k,
            accent,
            (c.icon_opacity, c.icon_theme),
            badge_limit,
        )?;
        over::put_part(&mut px, area, (middle, middle), &icon, 256);
        if self.count > 1 {
            let at = (middle + radius * 0.8).min(side as f32 - radius * 0.5 - 1.0);
            let n = pin(Looks::Count(self.count), radius * 0.5, k, accent)?;
            over::put_part(&mut px, area, (at, at), &n, 256);
        }
        let mut out = Vec::with_capacity(px.len() * 4);
        for p in px {
            let [b, g, r, a] = p.to_le_bytes();
            let of = |c: u8| (u32::from(c) * 255 / u32::from(a.max(1))).min(255) as u8;
            out.extend([of(r), of(g), of(b), a]);
        }
        Some(out)
    }

    /// What it is called. (A `~` begins an order in the game's texts.)
    pub fn name(&self) -> String {
        let mut name = map::place_name(config().lang, self.place);
        name.retain(|c| c != '~' && !c.is_control());
        name
    }
}

/// The nearest of `signs` to `(x, y)`, so many at the most and so far.
fn nearest(signs: &mut Vec<Sign>, (x, y): (f32, f32), most: usize, far: f32) {
    let to = |s: &Sign| (s.at.0 - x).hypot(s.at.1 - y);
    signs.retain(|s| to(s) < far);
    signs.sort_by(|a, b| to(a).total_cmp(&to(b)));
    signs.truncate(most);
}

/// The places' signs, and what they were found for.
#[derive(Default)]
pub struct Signs {
    found: over::Found,
    all: over::Found,
}

impl Signs {
    /// Those for the open map, as it shows on the game's window, `size`
    /// large; none is under the game's words there.
    pub fn on(&mut self, map: &GameMap, size: (u32, u32)) -> Vec<Sign> {
        self.found.look_on(map);
        let on = map::circles::circles();
        let mut signs: Vec<Sign> = (self.found.bunches.1.iter())
            .map(|g| Sign::new(g.place, self.found.looks_of(&on, g), g.count))
            .collect();
        let [x, y, _] = map.middle();
        // (It is tilted: at its top it shows farther than to its sides.)
        nearest(&mut signs, (x, y), MAP_MOST, map.metres() * 1920.0 * 1.6);
        signs.retain(|s| !over::under_words(map, s.at, size));
        signs
    }

    /// The sign of one place, wherever it is, and whether it is done.
    pub fn of(&mut self, place: usize) -> Option<(Sign, bool)> {
        self.all.look(APART, 1.0, false);
        let &(_, done) = self.all.lists.pins.iter().find(|p| p.0 == place)?;
        let alone = map::Bunch {
            place,
            done,
            count: 1,
        };
        let on = map::circles::circles();
        Some((Sign::new(place, self.all.looks_of(&on, &alone), 1), done))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_has_the_sign_and_how_many() {
        let looks = Looks::Sign {
            icon: map::data().places[0].icon,
            style: Style::of(0),
            done: false,
            robbed: false,
            cooling: false,
            chosen: true,
            marks: 0,
        };
        let one = Sign::new(0, looks, 1);
        let some = Sign::new(0, looks, 7);
        assert!(
            some.alone() == one
                && one.look() != some.look()
                && one.look() == Sign::new(0, looks, 1).look()
        );
        for side in [64, 96] {
            let (a, b) = (one.picture(side).unwrap(), some.picture(side).unwrap());
            assert_eq!(a.len(), side * side * 4);
            let alpha = |px: &[u8], x: usize, y: usize| px[(y * side + x) * 4 + 3];
            // Its middle is opaque, its edge clear; the count is at its corner.
            assert_eq!(alpha(&a, side / 2, side / 2), 255);
            for i in 0..side {
                for (x, y) in [(i, 0), (0, i), (i, side - 1), (side - 1, i)] {
                    assert_eq!((alpha(&a, x, y), alpha(&b, x, y)), (0, 0));
                }
            }
            let corner = side / 2 + (side as f32 * RADIUS * 1.2) as usize;
            assert!(alpha(&a, corner, corner) == 0 && alpha(&b, corner, corner) == 255);
        }
    }

    #[test]
    fn the_completion_badge_fits_and_fades_with_the_icon() {
        let looks = Looks::Sign {
            icon: map::data().places[0].icon,
            style: Style::of(0),
            done: true,
            robbed: false,
            cooling: false,
            chosen: false,
            marks: 0,
        };
        let sign = Sign::new(0, looks, 1);
        for side in [64, 96] {
            let px = sign.picture_scaled(side, 1.0 / 0.64).unwrap();
            let alpha = |x, y| px[(y * side + x) * 4 + 3];
            let base_alpha = alpha(side / 2, side / 2);
            assert!(base_alpha > 0 && base_alpha < 255);
            assert!(px.chunks_exact(4).all(|p| p[3] <= base_alpha));
            assert!(px.chunks_exact(4).any(|p| p[3] == base_alpha && p[0] != p[1]));
            // Check the edges beside the badge, away from the base circle.
            for i in 0..side / 3 {
                assert_eq!(alpha(side - 1 - i, 0), 0);
                assert_eq!(alpha(side - 1, i), 0);
            }
        }
    }

    #[test]
    fn the_nearest_only() {
        let looks = Looks::Count(1);
        let mut signs: Vec<Sign> = (0..50).map(|p| Sign::new(p, looks, 1)).collect();
        let at = (signs[7].at.0, signs[7].at.1);
        nearest(&mut signs, at, 5, 9000.0);
        assert!(signs.len() <= 5 && (signs[0].at.0, signs[0].at.1) == at);
        nearest(&mut signs, at, 5, 0.5);
        assert!(!signs.is_empty() && signs.iter().all(|s| (s.at.0, s.at.1) == at));
        // None is called by what the game takes for an order.
        assert!((0..200).all(|p| {
            let n = Sign::new(p, looks, 1).name();
            !n.is_empty() && !n.contains('~')
        }));
    }
}
