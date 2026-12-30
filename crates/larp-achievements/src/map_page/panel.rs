//! How far the kinds that show on a map are: a few bars in its corner, those
//! nearest to their end first (`progress_panel`), on the mod's own map and
//! on the game's.

use std::collections::BTreeSet;

use super::beside::Slab;
use super::*;
use crate::{Config, Element, element_place};

/// So many at the most.
const MOST_BARS: usize = 5;
const WIDE: f32 = 272.0;
const HIGH: f32 = 36.0;
const AROUND: f32 = 10.0;
const ROUND_BY: f32 = 10.0;

/// A kind, and how many of its things are had and there are.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Bar {
    layer: usize,
    done: usize,
    n: usize,
}

/// Those of `layers`, as many as are counted in `regions` (none: in all of
/// them): what is nearest to its end first, what is all had last.
pub(super) fn bars(layers: &[usize], regions: &BTreeSet<usize>) -> Vec<Bar> {
    let d = map::data();
    let mut all: Vec<Bar> = (layers.iter())
        .filter(|&&l| d.layers[l].ticks)
        .map(|&layer| {
            let (done, n) = map::region::of_layer(regions, layer);
            Bar { layer, done, n }
        })
        .filter(|b| b.n > 0)
        .collect();
    // (By how much is done, as parts of the whole; as much of each: the
    // smaller one first.)
    all.sort_by(|a, b| {
        let over = |b: &Bar| b.done >= b.n;
        (over(a).cmp(&over(b)))
            .then((b.done * a.n).cmp(&(a.done * b.n)))
            .then(a.n.cmp(&b.n))
    });
    all.truncate(MOST_BARS);
    all
}

/// Its picture; None: there is nothing to tell.
fn canvas(c: &Config, bars: &[Bar], k: f32) -> Option<Canvas> {
    if bars.is_empty() {
        return None;
    }
    crate::use_list_look(c);
    let accent = accent_of(c);
    let high = bars.len() as f32 * HIGH + 2.0 * AROUND - 6.0;
    let mut cv = Canvas::new((WIDE * k).round() as u32, (high * k).round() as u32)?;
    gui::ground(&mut cv, k);
    let name_f = paint::font(14.5 * k, 500);
    let n_f = paint::font(13.5 * k, 600);
    for (i, b) in bars.iter().enumerate() {
        let layer = &map::data().layers[b.layer];
        let top = (AROUND + i as f32 * HIGH) * k;
        let (x, end) = (AROUND * k, (WIDE - AROUND - 2.0) * k);
        let r = 12.0 * k;
        let middle = top + 14.0 * k;
        let icon = layer.icon;
        sign(
            &mut cv,
            (x + r, middle),
            r,
            icon,
            Style::of_layer(layer),
            false,
        );
        let x = x + 2.0 * r + 9.0 * k;
        let cy = top + 8.0 * k;
        let n = format!("{}/{}", b.done, b.n);
        let over = b.done >= b.n;
        let rgb = if over { accent } else { pal().white };
        cv.text_right(end, small_top(cy, n_f), &n, n_f, rgb);
        let room = end - x - cv.width(&n, n_f) - 8.0 * k;
        let name = cv.fitted(map::layer_name(c.lang, layer), name_f, room);
        cv.text(x, small_top(cy, name_f), &name, name_f, pal().white);
        let (by, t) = (top + 20.0 * k, 5.0 * k);
        cv.rounded(x, by, end, by + t, t / 2.0, pal().track);
        let full = x + (end - x) * b.done as f32 / b.n as f32;
        if b.done > 0 {
            cv.rounded(x, by, full.max(x + t), by + t, t / 2.0, accent);
        }
    }
    Some(cv)
}

/// On the mod's own map, in its corner.
pub(super) fn on_page(
    c: &mut Canvas,
    config: &Config,
    layers: &[usize],
    regions: &BTreeSet<usize>,
    k: f32,
) {
    if let Some(mut of) = canvas(config, &bars(layers, regions), k) {
        let at = 12.0 * k;
        gui::lay(c, (at, at), &mut of, ROUND_BY * k, k);
    }
}

/// What the one over the game's map is painted of.
#[derive(PartialEq)]
pub(super) struct PanelFor {
    shows: map::Over,
    look: (IconTheme, Lang, Rgb),
    k: u32,
}

/// None: it is off, or none of ours is to show.
pub(super) fn over_for(k: f32) -> Option<PanelFor> {
    let c = crate::config();
    let on = c.progress_panel && !map::over_hidden();
    on.then(|| PanelFor {
        shows: map::over_for(),
        look: (c.icon_theme, c.lang, accent_of(c)),
        k: k.to_bits(),
    })
}

/// None: there is nothing on it.
pub(super) fn over_picture(c: &Config, of: &PanelFor) -> Option<Slab> {
    let k = f32::from_bits(of.k);
    let cv = canvas(c, &bars(&of.shows.0, &of.shows.3), k)?;
    Some(Slab::of(cv, ROUND_BY * k, 250.0, 0.0, k))
}

pub(super) fn over_place(s: &Slab, area: (u32, u32)) -> (i32, i32) {
    let (x, y) = element_place(Element::Panel, (s.w as u32, s.h as u32), area);
    (x as i32, y as i32)
}

/// It as the editor of the places and the tutorial show it, made up, and how
/// round it is.
pub(crate) fn panel_sample(c: &Config, k: f32) -> Option<(Canvas, f32)> {
    let d = map::data();
    let part = [
        ("flamingos", 0.86),
        ("murals", 0.6),
        ("waink", 0.42),
        ("eggs", 0.3),
    ];
    let bars: Vec<Bar> = (part.iter())
        .filter_map(|&(key, part)| {
            let layer = d.layers.iter().position(|l| l.key == key)?;
            let n = map::things(layer);
            let done = (n as f32 * part) as usize;
            Some(Bar { layer, done, n })
        })
        .collect();
    Some((canvas(c, &bars, k)?, ROUND_BY * k))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_to_its_end_is_first() {
        let _page = crate::PAGE
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        let d = map::data();
        let layer = |key: &str| d.layers.iter().position(|l| l.key == key).unwrap();
        let (waink, eggs, fuel) = (layer("waink"), layer("eggs"), layer("fuel"));
        let places: Vec<usize> = d.layers[eggs].places.clone().collect();
        for &p in &places {
            checklist::place_ticked(p, false);
        }
        checklist::place_ticked(places[0], true);
        let whole = BTreeSet::new();
        let all = bars(&[waink, fuel, eggs], &whole);
        let of: Vec<usize> = all.iter().map(|b| b.layer).collect();
        // (There is nothing to tick at a shop.)
        assert_eq!(of, [eggs, waink]);
        assert_eq!((all[0].done, all[0].n), (1, map::things(eggs)));
        // All had, it is the last one.
        for &p in &places {
            checklist::place_ticked(p, true);
        }
        assert_eq!(bars(&[eggs, waink], &whole)[1].layer, eggs);
        let every: Vec<usize> = (0..d.layers.len()).collect();
        assert_eq!(bars(&every, &whole).len(), MOST_BARS);
        assert!(bars(&[fuel], &whole).is_empty() && canvas(crate::config(), &[], 1.0).is_none());
        for &p in &places {
            checklist::place_ticked(p, false);
        }
    }
}
