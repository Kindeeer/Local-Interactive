//! How many of the game's players have each achievement: the mean of what
//! two public sites counted for Xbox and for PS5 on 18 December 2026. Kept
//! here, as nothing is ever asked of the net; so they are of that day.

use super::paint;
use super::{Lang, checklist, corner, pal};

/// By the achievements' numbers, from 1; in hundredths of a percent. (The
/// 55th, for having all the others, was not counted on both.)
const GTA_VI: [u16; 54] = [
    9952, 8434, 7269, 3543, 1875, 1660, 7989, 3559, 2424, 2137, // 1..=10
    2106, 1823, 63, 107, 497, 565, 294, 650, 4967, 1132, // 11..=20
    3349, 2635, 2714, 597, 1292, 2219, 674, 778, 191, 178, // 21..=30
    110, 4121, 1167, 7175, 835, 860, 634, 1893, 688, 1187, // 31..=40
    570, 1531, 994, 2178, 5102, 2948, 965, 970, 3591, 682, // 41..=50
    2603, 4673, 2541, 2369, // 51..=54
];

/// Fewer than one player in ten have a rare one.
const RARE: u16 = 1_000;

/// How many of `title`'s players have its achievement `id`, in hundredths
/// of a percent, if that is known.
fn of(title: u32, id: u32) -> Option<u16> {
    let at = usize::try_from(id).ok()?.checked_sub(1)?;
    (title == 0x7952_987A)
        .then(|| GTA_VI.get(at).copied())
        .flatten()
}

/// "99.5% of players", and whether so few make it a rare one.
fn told(lang: Lang, share: u16) -> (String, bool) {
    let part = corner::share(lang, f32::from(share) / 100.0);
    let text = checklist::text(lang, "@players").0.replace("{}", &part);
    (text, share < RARE)
}

/// Draws how many players have `title`'s achievement `id`, a rare one with
/// a tag, up to `right` in a line whose top is `y`; the room it took. Only
/// what fits in `room` is drawn: the tag goes first, then the rest.
#[allow(clippy::too_many_arguments)]
pub(super) fn paint(
    c: &mut paint::Canvas,
    (title, id): (u32, u32),
    lang: Lang,
    (right, y): (f32, f32),
    room: f32,
    k: f32,
    accent: paint::Rgb,
    card: paint::Rgb,
) -> f32 {
    let Some((text, rare)) = of(title, id).map(|s| told(lang, s)) else {
        return 0.0;
    };
    let f = paint::font(15.0 * k, 400);
    let mut took = c.width(&text, f) + 14.0 * k;
    if took > room {
        return 0.0;
    }
    c.text_right(right, y + 1.0 * k, &text, f, pal().muted);
    let tag = checklist::text(lang, "@players").1;
    let tag_f = paint::font(13.0 * k, 600);
    let wide = c.width(tag, tag_f) + 18.0 * k;
    if rare && took + wide + 10.0 * k <= room {
        let x = right - took + 4.0 * k;
        let (cy, r) = (y + 11.0 * k, 11.0 * k);
        c.rounded(
            x - wide,
            cy - r,
            x,
            cy + r,
            r,
            paint::mix(card, accent, 0.3),
        );
        let top = super::small_top(cy, tag_f);
        c.text(x - wide + 9.0 * k, top, tag, tag_f, pal().white);
        took += wide + 6.0 * k;
    }
    took
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn they_are_told_as_each_language_writes_them() {
        assert_eq!(told(Lang::En, 9952), ("99.5% of players".to_owned(), false));
        assert_eq!(told(Lang::Pl, 63), ("0,6% graczy".to_owned(), true));
        assert!(!told(Lang::Pl, RARE).1);
    }

    #[test]
    fn only_the_game_s_own_are_known() {
        assert_eq!(of(0x7952_987A, 1), Some(9952));
        assert_eq!(of(0x7952_987A, 54), Some(2369));
        for (title, id) in [(0x7952_987A, 0), (0x7952_987A, 55), (1, 1)] {
            assert_eq!(of(title, id), None);
        }
        assert!(GTA_VI.iter().all(|&s| s <= 10_000));
    }
}
