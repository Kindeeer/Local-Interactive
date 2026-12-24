//! What is new, shown once after the mod was updated to a version that has
//! something to tell: in place of the tutorial, which is for new players
//! only. One page with the newest version's points, each with a picture.

use super::*;

/// The version told of. (One without anything to tell leaves this as it is.)
const VERSION: [u16; 3] = [5, 0, 0];

/// Whether it is to be shown: to one who has had the tutorial, once.
pub(crate) fn due(c: &Config) -> bool {
    !c.tutorial && c.news_seen < VERSION
}

/// "5.0.0", or "none" (no version yet).
pub(crate) fn parse(value: &str) -> Option<[u16; 3]> {
    if value.eq_ignore_ascii_case("none") {
        return Some([0; 3]);
    }
    let mut parts = value.split('.').map(|p| p.trim().parse().ok());
    let version = [parts.next()??, parts.next()??, parts.next()??];
    parts.next().is_none().then_some(version)
}

fn text([a, b, c]: [u16; 3]) -> String {
    format!("{a}.{b}.{c}")
}

/// The window, on its button that closes it.
pub(crate) fn open(b: &mut Board) {
    super::open(b, false);
    if let Some(w) = &mut b.welcome {
        w.spot = Spot::News(false);
    }
}

/// It, or the tutorial, was seen: what is new is not told again.
pub(super) fn seen() {
    if config().news_seen < VERSION {
        change_config(|c| c.news_seen = VERSION, "news_seen", &text(VERSION));
    }
}

/// The points: each with its name and what it is. The first three stand
/// side by side, the last two under them.
const POINTS: [&str; 5] = ["@n_map", "@n_mini", "@n_cross", "@n_filter", "@n_pattern"];
/// The patterns shown.
const PATTERNS: [&str; 4] = ["pink-coast", "bay-sunset", "palm-avenue", "christmas"];

const ABOUT: Pen = (16.5, 400);

/// `t` from `(x, y)` down, in lines no wider than `room`, `most` of them.
fn lines(s: &mut Sheet, lang: Lang, (x, y): (f32, f32), t: &str, (room, most): (f32, usize)) {
    // (Where words have no spaces between, a line ends after any letter.)
    let spaced = !matches!(lang, Lang::Ja | Lang::ZhHans | Lang::ZhHant);
    let words: Vec<&str> = if spaced {
        t.split_inclusive(' ').collect()
    } else {
        t.split_inclusive(|_: char| true).collect()
    };
    let mut all: Vec<String> = vec![String::new()];
    for word in words {
        let last = all.last().cloned().unwrap_or_default();
        let longer = format!("{last}{word}");
        // (A stop does not start a line.)
        let stop = !spaced && matches!(word, "。" | "、" | "，" | "）");
        if stop || last.is_empty() || s.wide(longer.trim_end(), ABOUT) <= room {
            if let Some(last) = all.last_mut() {
                *last = longer;
            }
        } else {
            all.push(word.to_owned());
        }
    }
    if all.len() > most {
        s.cut.push(t.to_owned());
    }
    let mut y = y;
    for line in all.iter().take(most) {
        s.text(x, y, line.trim_end(), ABOUT, pal().muted);
        y += 23.0;
    }
}

pub(super) fn draw(
    s: &mut Sheet,
    d: &BoardData,
    spot: Spot,
    at: Area,
    spots: &mut Vec<Hit>,
) -> Option<()> {
    let c = &d.config;
    let (lang, k) = (c.lang, s.k);
    let [x0, y0, x1, y1] = at;
    let gap = 16.0;
    let wide = (x1 - x0 - 2.0 * gap) / 3.0;
    let middle = y0 + 408.0;
    let px = |w: f32, h: f32| ((w * k).round() as u32, (h * k).round() as u32);
    let (large, small) = ((wide - 18.0, 284.0), (384.0, y1 - middle - gap - 18.0));
    let sizes = [px(large.0, large.1), px(small.0, small.1)];
    let shown = map_page::news(c, sizes)?;
    use_list_look(c);
    for (i, key) in POINTS.into_iter().enumerate() {
        let (name, about) = checklist::text(lang, key);
        // (Where the patterns are switched on, by the settings' own words.)
        let (pattern, _) = checklist::text(lang, "@pattern");
        let there = format!("{} → {pattern}", words(lang).settings);
        let about = &about.replace("{}", &there);
        if i < 3 {
            let x = x0 + i as f32 * (wide + gap);
            s.area([x, y0, x + wide, middle], 9.0, pal().card);
            let to = ((x + 9.0) * k, (y0 + 9.0) * k);
            s.c.lay(to.0, to.1, sizes[0], &shown[i], 7.0 * k);
            let (x, y) = (x + 22.0, y0 + large.1 + 20.0);
            let (t, pen) = s.fit(name, NAME, wide - 44.0);
            s.text(x, y, &t, pen, pal().white);
            lines(s, lang, (x, y + 31.0), about, (wide - 44.0, 2));
            continue;
        }
        let wide = (x1 - x0 - gap) / 2.0;
        let x = x0 + (i - 3) as f32 * (wide + gap);
        let y = middle + gap;
        s.area([x, y, x + wide, y1], 9.0, pal().card);
        let to = ((x + 9.0) * k, (y + 9.0) * k);
        if i == 3 {
            s.c.lay(to.0, to.1, sizes[1], &shown[3], 7.0 * k);
        } else {
            swatches(s, c, [x + 9.0, y + 9.0, x + 9.0 + small.0, y1 - 9.0])?;
        }
        let (x, room) = (x + small.0 + 31.0, wide - small.0 - 31.0 - 20.0);
        let (t, pen) = s.fit(name, NAME, room);
        s.text(x, y + 20.0, &t, pen, pal().white);
        lines(s, lang, (x, y + 56.0), about, (room, 8));
    }
    // The buttons: to close it, and to the tutorial.
    let cy = TALL - 43.0;
    let label = super::large(words(lang).close);
    let close = Spot::News(false);
    let at = button(s, d, (x1, cy), &label, None, (true, spot == close))?;
    spots.push((close, at, false));
    let tour = Spot::News(true);
    let label = word(lang, "@n_tour");
    let at = button(s, d, (at[0] - 14.0, cy), label, None, (false, spot == tour))?;
    spots.push((tour, at, false));
    Some(())
}

/// The version's title, and the line under it.
pub(super) fn title(lang: Lang) -> (String, &'static str) {
    let what = format!("Local-Interactive {}", text(VERSION));
    (
        word(lang, "@n_title").replace("{}", &what),
        word(lang, "@n_about"),
    )
}

/// Some patterns, two by two, stronger than on the page: there is nothing
/// over them, and they are small.
fn swatches(s: &mut Sheet, c: &Config, [x0, y0, x1, y1]: Area) -> Option<()> {
    let k = s.k;
    let gap = 8.0;
    let (w, h) = ((x1 - x0 - gap) / 2.0, (y1 - y0 - gap) / 2.0);
    let size = ((w * k).round() as u32, (h * k).round() as u32);
    for (i, name) in PATTERNS.into_iter().enumerate() {
        pattern::use_pattern(pattern::Pattern::parse(name)?);
        let mut own = paint::Canvas::new(size.0, size.1)?;
        let whole = (size.0 as f32, size.1 as f32);
        pattern::ground(&mut own, (0.0, 0.0), whole, 0.62 * k);
        let page = pal().page;
        for p in own.words() {
            let [b, g, r, _] = p.to_le_bytes();
            let more = |v: u8, of: u8| {
                let (v, of) = (i32::from(v), i32::from(of));
                (of + (v - of) * 9 / 5).clamp(0, 255) as u8
            };
            let [r, g, b] = [more(r, page[0]), more(g, page[1]), more(b, page[2])];
            *p = u32::from_le_bytes([b, g, r, 0]);
        }
        let x = x0 + (i % 2) as f32 * (w + gap);
        let y = y0 + (i / 2) as f32 * (h + gap);
        s.c.lay(x * k, y * k, size, own.words(), 7.0 * k);
    }
    use_list_look(c);
    Some(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_new_player_has_only_the_tutorial() {
        let new = Config::default();
        assert!(new.tutorial && !due(&new));
        // An older version's file: the tutorial seen, nothing of this.
        let old = crate::parse_config("tutorial = off\n").0;
        assert!(due(&old));
        assert!(!due(&crate::parse_config("tutorial = on\n").0));
        let text = format!("tutorial = off\nnews_seen = {}\n", text(VERSION));
        assert!(!due(&crate::parse_config(&text).0));
        assert!(!due(&crate::parse_config(
            "tutorial = off\nnews_seen = 5.0.1"
        )
        .0));
        assert!(due(&crate::parse_config(
            "tutorial = off\nnews_seen = 4.2.0"
        )
        .0));
        assert!(due(&crate::parse_config(
            "tutorial = off\nnews_seen = none"
        )
        .0));
        for bad in ["5", "5.0", "5.0.0.1", "a.b.c", ""] {
            assert_eq!(parse(bad), None, "{bad}");
        }
    }

    /// In every language, on a pad and on the keys: no text is cut. Its
    /// pictures in Polish go to `NEWS_PNG`, where that is set.
    #[test]
    fn it_is_painted_in_every_language() {
        let dir = std::env::var_os("NEWS_PNG").map(std::path::PathBuf::from);
        for lang in Lang::ALL {
            for (device, spot) in [
                (Device::Xbox, Spot::News(false)),
                (Device::Keys, Spot::News(true)),
            ] {
                let config = Config {
                    lang,
                    tutorial: false,
                    ..Config::default()
                };
                let d = super::super::tests::data(config, device, spot);
                let w = Welcome { spot, again: false };
                let image = super::super::paint(&d, &w, 1920, 1080).unwrap();
                if let Some(dir) = dir.as_ref().filter(|_| device == Device::Xbox) {
                    std::fs::create_dir_all(dir).unwrap();
                    let to = dir.join(format!("news-{}.png", lang.code()));
                    super::super::tests_png(&to, image.width, image.height, &image.pixels);
                }
            }
        }
    }

    #[test]
    fn left_and_right_go_between_its_buttons() {
        let (close, tour) = (Spot::News(false), Spot::News(true));
        assert_eq!(moved(close, NAV_LEFT, 0, 0), tour);
        assert_eq!(moved(tour, NAV_RIGHT, 0, 0), close);
        for nav in [NAV_UP, NAV_DOWN] {
            assert_eq!(moved(close, nav, 0, 0), close);
            assert_eq!(moved(tour, nav, 0, 0), tour);
        }
    }
}
