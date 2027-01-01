//! The patterns the page can have on its ground, under its cards and words:
//! drawn from shapes (`patterns/`), as large as the page's own things, faint.
//! One of them has snow that falls.
//!
//! What is painted over the ground covers it. The snow goes on a page painted
//! already, and only where its ground still shows: the page itself is not
//! painted again for it.

use std::cell::Cell;
use std::sync::{Arc, Mutex, OnceLock, PoisonError};
use std::time::Instant;

use super::paint::{Canvas, Rgb};
use super::{Image, pal};

/// By name in `achievements.ini`, the word it is called by, and its shapes.
const ALL: [(&str, &str, &str); 17] = [
    (
        "pink-coast",
        "@pat_coast",
        include_str!("patterns/pink-coast.txt"),
    ),
    (
        "dusk-leaves",
        "@pat_leaves",
        include_str!("patterns/dusk-leaves.txt"),
    ),
    (
        "bay-sunset",
        "@pat_sunset",
        include_str!("patterns/bay-sunset.txt"),
    ),
    (
        "retro-neon",
        "@pat_neon",
        include_str!("patterns/retro-neon.txt"),
    ),
    (
        "palm-avenue",
        "@pat_palms",
        include_str!("patterns/palm-avenue.txt"),
    ),
    (
        "green-blocks",
        "@pat_blocks",
        include_str!("patterns/green-blocks.txt"),
    ),
    (
        "steel-bridge",
        "@pat_bridge",
        include_str!("patterns/steel-bridge.txt"),
    ),
    (
        "grey-towers",
        "@pat_towers",
        include_str!("patterns/grey-towers.txt"),
    ),
    (
        "sunny-hills",
        "@pat_hills",
        include_str!("patterns/sunny-hills.txt"),
    ),
    (
        "contours",
        "@pat_contours",
        include_str!("patterns/contours.txt"),
    ),
    (
        "golden-fans",
        "@pat_fans",
        include_str!("patterns/golden-fans.txt"),
    ),
    (
        "calm-waves",
        "@pat_waves",
        include_str!("patterns/calm-waves.txt"),
    ),
    (
        "christmas",
        "@pat_christmas",
        include_str!("patterns/christmas.txt"),
    ),
    (
        "new-year",
        "@pat_newyear",
        include_str!("patterns/new-year.txt"),
    ),
    (
        "valentines",
        "@pat_valentines",
        include_str!("patterns/valentines.txt"),
    ),
    ("easter", "@pat_easter", include_str!("patterns/easter.txt")),
    (
        "halloween",
        "@pat_halloween",
        include_str!("patterns/halloween.txt"),
    ),
];

/// One of them, or none (as the settings start).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct Pattern(u8);

impl Pattern {
    pub(crate) const NONE: Pattern = Pattern(0);

    pub(crate) fn all() -> impl Iterator<Item = Pattern> {
        (0..=ALL.len() as u8).map(Pattern)
    }

    fn of(self) -> Option<&'static (&'static str, &'static str, &'static str)> {
        ALL.get(usize::from(self.0).checked_sub(1)?)
    }

    pub(crate) fn name(self) -> &'static str {
        self.of().map_or("none", |p| p.0)
    }

    /// The key of the word it is called by.
    pub(crate) fn word(self) -> &'static str {
        self.of().map_or("@pat_none", |p| p.1)
    }

    pub(crate) fn parse(name: &str) -> Option<Pattern> {
        Pattern::all().find(|p| p.name().eq_ignore_ascii_case(name))
    }

    /// The next one, or the one before.
    pub(crate) fn step(self, forward: bool) -> Pattern {
        let n = ALL.len() as u8 + 1;
        Pattern((self.0 + if forward { 1 } else { n - 1 }) % n)
    }

    /// Whether snow falls on it.
    pub(crate) fn snows(self) -> bool {
        self.name() == "christmas"
    }
}

thread_local! {
    /// The one the page being painted has.
    static ON: Cell<Pattern> = const { Cell::new(Pattern::NONE) };
}

/// Paints the page's ground with `pattern` from now on (on this thread).
pub(crate) fn use_pattern(pattern: Pattern) {
    ON.set(pattern);
}

// ---- The shapes ----

/// What a shape is painted in: the ground itself, or one of the tile's
/// colours (or shades, where the colour goes down the page).
type Ink = u8;

enum Shape {
    Disc([f32; 3]),
    /// Its middle, radius and how thick its line is.
    Ring([f32; 4]),
    /// A box: where, how large, and its corners' radius.
    Box([f32; 5]),
    Poly(Vec<[f32; 2]>),
    /// How thick, and its points; round at the ends and the joints.
    Line(f32, Vec<[f32; 2]>),
}

#[derive(Default)]
struct Drawing {
    size: (f32, f32),
    strength: f32,
    colours: Vec<Rgb>,
    /// Down the page, for one drawn in shades.
    down: Vec<Rgb>,
    shapes: Vec<(Ink, Shape)>,
}

fn hex(word: &str) -> Option<Rgb> {
    u32::from_str_radix(word, 16).ok().map(super::paint::rgb)
}

fn read(text: &str) -> Option<Drawing> {
    let mut d = Drawing::default();
    for line in text.lines() {
        let mut words = line.split_ascii_whitespace();
        let what = words.next()?;
        match what {
            "size" => d.size = (words.next()?.parse().ok()?, words.next()?.parse().ok()?),
            "strength" => d.strength = words.next()?.parse::<f32>().ok()? / 100.0,
            // (In order: a, b, c...)
            "colour" => d.colours.push(hex(words.nth(1)?)?),
            "shade" => d.colours.push([words.nth(1)?.parse().ok()?; 3]),
            "down" => d.down = words.map(hex).collect::<Option<_>>()?,
            _ => {
                let ink = match words.next()?.as_bytes()[0] {
                    b'-' => 0,
                    letter => letter - b'a' + 1,
                };
                let n: Vec<f32> = words
                    .map(|w| w.parse::<f32>().map(|v| v / 10.0).ok())
                    .collect::<Option<_>>()?;
                let points = |n: &[f32]| n.chunks_exact(2).map(|p| [p[0], p[1]]).collect();
                let shape = match what {
                    "d" => Shape::Disc(n.try_into().ok()?),
                    "o" => Shape::Ring(n.try_into().ok()?),
                    "b" => Shape::Box(n.try_into().ok()?),
                    "p" => Shape::Poly(points(&n)),
                    "l" => Shape::Line(*n.first()?, points(&n[1..])),
                    _ => return None,
                };
                d.shapes.push((ink, shape));
            }
        }
    }
    Some(d)
}

/// What the shapes are painted on, by ink, finer than the tile they make.
struct Fine {
    w: usize,
    h: usize,
    px: Vec<Ink>,
    /// Where a row crosses a shape's edge, and which way.
    crossed: Vec<(f32, i32)>,
}

impl Fine {
    /// `ink` on row `y` from `x0` to `x1`: the pixels with their middles in it.
    fn run(&mut self, y: usize, x0: f32, x1: f32, ink: Ink) {
        let at = |x: f32| (x - 0.5).ceil().clamp(0.0, self.w as f32) as usize;
        let (a, b) = (at(x0), at(x1));
        if a < b {
            self.px[y * self.w + a..y * self.w + b].fill(ink);
        }
    }

    /// The rows with their middles between `y0` and `y1`.
    fn rows(&self, y0: f32, y1: f32) -> std::ops::Range<usize> {
        let at = |y: f32| (y - 0.5).ceil().clamp(0.0, self.h as f32) as usize;
        at(y0)..at(y1)
    }

    fn disc(&mut self, [x, y, r]: [f32; 3], ink: Ink) {
        for row in self.rows(y - r, y + r) {
            let dy = row as f32 + 0.5 - y;
            let half = (r * r - dy * dy).max(0.0).sqrt();
            self.run(row, x - half, x + half, ink);
        }
    }

    fn ring(&mut self, [x, y, r, t]: [f32; 4], ink: Ink) {
        let (out, inside) = (r + t / 2.0, r - t / 2.0);
        for row in self.rows(y - out, y + out) {
            let dy = row as f32 + 0.5 - y;
            let half = (out * out - dy * dy).max(0.0).sqrt();
            let hole = (inside * inside - dy * dy).max(0.0).sqrt();
            self.run(row, x - half, x - hole, ink);
            self.run(row, x + hole, x + half, ink);
        }
    }

    fn rounded(&mut self, [x, y, w, h, r]: [f32; 5], ink: Ink) {
        for row in self.rows(y, y + h) {
            let mid = row as f32 + 0.5;
            let dy = (y + r - mid).max(mid - (y + h - r)).max(0.0);
            let cut = r - (r * r - dy * dy).max(0.0).sqrt();
            self.run(row, x + cut, x + w - cut, ink);
        }
    }

    fn poly(&mut self, points: &[[f32; 2]], ink: Ink) {
        let ys = || points.iter().map(|p| p[1]);
        let (top, low) = (ys().fold(f32::MAX, f32::min), ys().fold(f32::MIN, f32::max));
        let mut crossed = std::mem::take(&mut self.crossed);
        for row in self.rows(top, low) {
            let y = row as f32 + 0.5;
            crossed.clear();
            for (i, a) in points.iter().enumerate() {
                let b = points[(i + 1) % points.len()];
                if (a[1] <= y) != (b[1] <= y) {
                    let x = a[0] + (y - a[1]) / (b[1] - a[1]) * (b[0] - a[0]);
                    crossed.push((x, if a[1] < b[1] { 1 } else { -1 }));
                }
            }
            crossed.sort_by(|a, b| a.0.total_cmp(&b.0));
            let mut turns = 0;
            for two in crossed.windows(2) {
                turns += two[0].1;
                if turns != 0 {
                    self.run(row, two[0].0, two[1].0, ink);
                }
            }
        }
        self.crossed = crossed;
    }

    fn line(&mut self, t: f32, points: &[[f32; 2]], ink: Ink) {
        let r = t / 2.0;
        for two in points.windows(2) {
            let ([x0, y0], [x1, y1]) = (two[0], two[1]);
            let far = (x1 - x0).hypot(y1 - y0);
            if far > 0.0 {
                let (nx, ny) = ((y0 - y1) / far * r, (x1 - x0) / far * r);
                let side = [
                    [x0 + nx, y0 + ny],
                    [x1 + nx, y1 + ny],
                    [x1 - nx, y1 - ny],
                    [x0 - nx, y0 - ny],
                ];
                self.poly(&side, ink);
            }
        }
        for &[x, y] in points {
            self.disc([x, y, r], ink);
        }
    }
}

/// How much finer than the tile the shapes are painted, for smooth edges.
const FINE: usize = 3;

/// One tile of a drawing at `k`: what of each colour a pixel has of its own,
/// and how much of it there is of 255 (the rest is the ground).
struct Tile {
    w: usize,
    h: usize,
    px: Vec<(Rgb, u8)>,
}

impl Drawing {
    fn tile(&self, k: f32) -> Tile {
        let (w, h) = (
            ((self.size.0 * k).round() as usize).max(1),
            ((self.size.1 * k).round() as usize).max(1),
        );
        let mut fine = Fine {
            w: w * FINE,
            h: h * FINE,
            px: vec![0; w * h * FINE * FINE],
            crossed: Vec::new(),
        };
        let s = k * FINE as f32;
        let (fw, fh) = (fine.w as f32, fine.h as f32);
        // What is over an edge is there again at the other side: the whole of
        // it above, here and below, so that what covers what stays the same.
        for down in [-fh, 0.0, fh] {
            for (ink, shape) in &self.shapes {
                let (x0, y0, x1, y1) = shape.within();
                if y1 * s + down < 0.0 || y0 * s + down > fh {
                    continue;
                }
                for right in [-fw, 0.0, fw] {
                    if x1 * s + right >= 0.0 && x0 * s + right <= fw {
                        shape.on(&mut fine, s, (right, down), *ink);
                    }
                }
            }
        }
        let shaded = !self.down.is_empty();
        let mut px = Vec::with_capacity(w * h);
        for y in 0..h {
            for x in 0..w {
                let (mut sum, mut n) = ([0u32; 3], 0u32);
                for row in 0..FINE {
                    let from = (y * FINE + row) * fine.w + x * FINE;
                    for &ink in &fine.px[from..from + FINE] {
                        if ink > 0 {
                            let of = self.colours[usize::from(ink) - 1];
                            sum = std::array::from_fn(|c| sum[c] + u32::from(of[c]));
                            n += 1;
                        }
                    }
                }
                let all = (FINE * FINE) as u32;
                px.push(if shaded {
                    ([0; 3], (sum[0] / all) as u8)
                } else {
                    (sum.map(|c| (c / n.max(1)) as u8), (n * 255 / all) as u8)
                });
            }
        }
        Tile { w, h, px }
    }

    /// The colour there is `t` (0 to 1) down the page.
    fn down_at(&self, t: f32) -> Rgb {
        let last = self.down.len().saturating_sub(2);
        let t = t.clamp(0.0, 1.0) * (self.down.len() - 1) as f32;
        let i = (t as usize).min(last);
        super::paint::mix(self.down[i], self.down[i + 1], t - i as f32)
    }
}

impl Shape {
    /// The box it is within.
    fn within(&self) -> (f32, f32, f32, f32) {
        let round = |x: f32, y: f32, r: f32| (x - r, y - r, x + r, y + r);
        match self {
            Shape::Disc([x, y, r]) => round(*x, *y, *r),
            Shape::Ring([x, y, r, t]) => round(*x, *y, r + t),
            Shape::Box([x, y, w, h, _]) => (*x, *y, x + w, y + h),
            Shape::Poly(points) | Shape::Line(_, points) => {
                let g = if let Shape::Line(t, _) = self {
                    *t
                } else {
                    0.0
                };
                points.iter().fold(
                    (f32::MAX, f32::MAX, f32::MIN, f32::MIN),
                    |(a, b, c, d), p| {
                        (
                            a.min(p[0] - g),
                            b.min(p[1] - g),
                            c.max(p[0] + g),
                            d.max(p[1] + g),
                        )
                    },
                )
            }
        }
    }

    fn on(&self, fine: &mut Fine, s: f32, (dx, dy): (f32, f32), ink: Ink) {
        let moved = |points: &[[f32; 2]]| -> Vec<[f32; 2]> {
            (points.iter())
                .map(|p| [p[0] * s + dx, p[1] * s + dy])
                .collect()
        };
        match self {
            Shape::Disc([x, y, r]) => fine.disc([x * s + dx, y * s + dy, r * s], ink),
            Shape::Ring([x, y, r, t]) => {
                fine.ring([x * s + dx, y * s + dy, r * s, t * s], ink);
            }
            Shape::Box([x, y, w, h, r]) => {
                fine.rounded([x * s + dx, y * s + dy, w * s, h * s, r * s], ink);
            }
            Shape::Poly(points) => fine.poly(&moved(points), ink),
            Shape::Line(t, points) => fine.line(t * s, &moved(points), ink),
        }
    }
}

// ---- The ground ----

/// The whole page's ground, 0x00RRGGBB each, kept while the page shows.
pub(crate) struct Ground {
    of: Of,
    px: Vec<u32>,
}

/// What a ground is made for: the pattern, the page's size and scale, and its
/// own colour.
#[derive(Clone, Copy, PartialEq)]
struct Of {
    pattern: Pattern,
    size: (u32, u32),
    k: f32,
    page: Rgb,
    theme: super::IconTheme,
}

#[derive(Default)]
struct Kept {
    ground: Option<Arc<Ground>>,
    /// The drawing and its tile, for a page that is only sized.
    tile: Option<(Pattern, f32, Arc<(Drawing, Tile)>)>,
}

static KEPT: Mutex<Kept> = Mutex::new(Kept {
    ground: None,
    tile: None,
});

/// The page is shut: nothing is kept.
pub(crate) fn let_go() {
    *KEPT.lock().unwrap_or_else(PoisonError::into_inner) = Kept::default();
}

/// How much of the pattern shows at row `y` of a page `h` high: all in the
/// header, less under the list, a little less in the footer.
fn shows(y: f32, h: f32, k: f32) -> f32 {
    let (head, list, foot) = (150.0 * k, 200.0 * k, h - 60.0 * k);
    if y >= foot {
        0.7 + 0.15 * ((y - foot) / (20.0 * k)).min(1.0)
    } else {
        1.0 - 0.3 * ((y - head) / (list - head)).clamp(0.0, 1.0)
    }
}

fn made(of: Of) -> Option<Arc<Ground>> {
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(ground) = kept.ground.as_ref().filter(|g| g.of == of) {
        return Some(ground.clone());
    }
    if of.pattern == Pattern::NONE {
        let px = super::gui::ground_of(of.size, of.k);
        let ground = Arc::new(Ground { of, px });
        kept.ground = Some(ground.clone());
        return Some(ground);
    }
    let tile = match &kept.tile {
        Some((p, k, tile)) if (*p, *k) == (of.pattern, of.k) => tile.clone(),
        _ => {
            let drawing = read(of.pattern.of()?.2)?;
            let tile = drawing.tile(of.k);
            let tile = Arc::new((drawing, tile));
            kept.tile = Some((of.pattern, of.k, tile.clone()));
            tile
        }
    };
    let (w, h) = (of.size.0 as usize, of.size.1 as usize);
    let mut px = vec![0; w * h];
    for (y, row) in px.chunks_exact_mut(w).enumerate() {
        let much = shows(y as f32, h as f32, of.k);
        on_row(row, 0, (y, h), &tile, of.page, much);
    }
    let ground = Arc::new(Ground { of, px });
    kept.ground = Some(ground.clone());
    Some(ground)
}

/// Row `y` of `h` from `x0` on: `page`, and the pattern on it, so `much`.
fn on_row(
    row: &mut [u32],
    x0: usize,
    (y, h): (usize, usize),
    (drawing, tile): &(Drawing, Tile),
    page: Rgb,
    much: f32,
) {
    let page = page.map(i32::from);
    let [r, g, b] = page;
    row.fill((r << 16 | g << 8 | b) as u32);
    // (Of 255 * 256.)
    let part = (drawing.strength * much * 65_536.0 / 255.0) as i32;
    let down =
        (!drawing.down.is_empty()).then(|| drawing.down_at(y as f32 / (h - 1).max(1) as f32));
    let line = &tile.px[(y % tile.h) * tile.w..][..tile.w];
    let line = line.iter().cycle().skip(x0 % tile.w);
    for (to, &(own, much)) in row.iter_mut().zip(line) {
        if much > 0 {
            let a = i32::from(much) * part;
            let own = down.unwrap_or(own);
            let of = |c: usize| (page[c] + ((i32::from(own[c]) - page[c]) * a / 65_536)) as u32;
            *to = of(0) << 16 | of(1) << 8 | of(2);
        }
    }
}

/// How large the pattern is on a window over the game's map, and how much of
/// it shows there, of what it is on the page: such a window is small, and its
/// words are on the ground itself.
const ON_WINDOW: (f32, f32) = (0.6, 0.75);

/// How much of it shows on the card of what is nearby: that is read while
/// driving.
const ON_CARD: f32 = 0.6;

/// The tiles of those (the filter, the card, the bars, the details and what is
/// nearby may each have a scale of their own), the last one used first. They are not
/// the page's: that may show at the same time.
static ON_WINDOWS: Mutex<Vec<(Pattern, f32, Arc<(Drawing, Tile)>)>> = Mutex::new(Vec::new());

/// Fills a part of `c`, a window over the game's map painted at scale `k`,
/// with the page's colour and the pattern on it; false: none is on.
pub(crate) fn window(c: &mut Canvas, part: (f32, f32, f32, f32), k: f32) -> bool {
    on_part(c, part, k, (ON.get(), pal().page, ON_WINDOW.1))
}

/// Fills all of `c`, a card over the game, with `body` and `pattern` on it;
/// false: that is none.
pub(crate) fn card(c: &mut Canvas, k: f32, pattern: Pattern, body: Rgb) -> bool {
    let all = (0.0, 0.0, c.w as f32, c.h as f32);
    on_part(c, all, k, (pattern, body, ON_CARD))
}

fn on_part(
    c: &mut Canvas,
    (x0, y0, x1, y1): (f32, f32, f32, f32),
    k: f32,
    (pattern, page, much): (Pattern, Rgb, f32),
) -> bool {
    let k = k * ON_WINDOW.0;
    let Some(of) = pattern.of() else {
        return false;
    };
    let tile = {
        let mut kept = ON_WINDOWS.lock().unwrap_or_else(PoisonError::into_inner);
        kept.retain(|t| t.0 == pattern);
        if let Some(i) = kept.iter().position(|t| t.1 == k) {
            kept[..=i].rotate_right(1);
        } else {
            let Some(drawing) = read(of.2) else {
                return false;
            };
            let tile = drawing.tile(k);
            kept.insert(0, (pattern, k, Arc::new((drawing, tile))));
            kept.truncate(4);
        }
        kept[0].2.clone()
    };
    let (w, h) = (c.w as usize, c.h as usize);
    let to = |v: f32, most: usize| (v.ceil().max(0.0) as usize).min(most);
    let (x0, x1) = (x0.max(0.0) as usize, to(x1, w));
    if x0 >= x1 {
        return true;
    }
    for y in y0.max(0.0) as usize..to(y1, h) {
        let row = &mut c.words()[y * w + x0..y * w + x1];
        on_row(row, x0, (y, h), &tile, page, much);
    }
    true
}

/// Fills `c`, a part of a page `whole` large with its corner at `at` there,
/// with the page's ground: its colour, and the pattern where one is on.
pub(crate) fn ground(c: &mut Canvas, at: (f32, f32), whole: (f32, f32), k: f32) {
    let of = Of {
        pattern: ON.get(),
        size: (whole.0 as u32, whole.1 as u32),
        k,
        page: pal().page,
        theme: super::gui::theme(),
    };
    let plain = of.pattern == Pattern::NONE && !super::gui::worn();
    let made = (!plain).then(|| made(of)).flatten();
    c.fill(of.page);
    let Some(ground) = made else {
        return;
    };
    let (w, wide) = (c.w as usize, of.size.0 as usize);
    let (x0, y0) = (at.0.max(0.0) as usize, at.1.max(0.0) as usize);
    let n = w.min(wide.saturating_sub(x0));
    let from = ground.px.chunks_exact(wide).skip(y0);
    for (to, from) in c.words().chunks_exact_mut(w).zip(from) {
        to[..n].copy_from_slice(&from[x0..x0 + n]);
    }
}

// ---- The snow ----

/// A page as painted, without the snow, for the output's size: the snow alone
/// moves on it.
pub(crate) type Still = Mutex<Option<((u32, u32), Image, Option<(Arc<Ground>, (u32, u32))>)>>;

/// How often it moves.
pub(crate) const SNOWS_EVERY: std::time::Duration = std::time::Duration::from_millis(28);

/// The page `paint` paints for the output `size`, painted only the first
/// time, with the snow as it is now: on the page's ground, or, where only a
/// part of what is painted has one, on that, its corner `at`.
pub(crate) fn snowed(
    still: &Still,
    size: (u32, u32),
    at: impl FnOnce() -> Option<(u32, u32)>,
    paint: impl FnOnce() -> Option<Image>,
) -> Option<Image> {
    static SINCE: OnceLock<Instant> = OnceLock::new();
    let mut still = still.lock().unwrap_or_else(PoisonError::into_inner);
    if still.as_ref().is_none_or(|s| s.0 != size) {
        let image = paint()?;
        let kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
        let ground = (kept.ground.clone())
            .filter(|g| g.of.pattern.snows())
            .and_then(|g| {
                let whole = g.of.size == (image.width, image.height);
                let (x, y) = if whole { (0, 0) } else { at()? };
                let (w, h) = g.of.size;
                (x + w <= image.width && y + h <= image.height).then_some((g, (x, y)))
            });
        *still = Some((size, image, ground));
    }
    let (_, page, ground) = still.as_ref()?;
    let mut image = Image {
        width: page.width,
        height: page.height,
        pixels: page.pixels.clone(),
        mask: page.mask.clone(),
        alpha: page.alpha.clone(),
    };
    if let Some((ground, at)) = ground {
        let now = SINCE.get_or_init(Instant::now).elapsed().as_secs_f64();
        snow(&mut image, ground, *at, now);
    }
    Some(image)
}

/// A number of 0 to 1 that is always the same for the flake `i`.
fn chance(i: u32, of: u32) -> f32 {
    let mut v = i.wrapping_mul(0x9e37_79b1) ^ of.wrapping_mul(0x85eb_ca77);
    v = (v ^ v >> 15).wrapping_mul(0x2c1b_3c6d);
    v = (v ^ v >> 12).wrapping_mul(0x297a_2d39);
    (v ^ v >> 15) as f32 / u32::MAX as f32
}

/// The snow `t` seconds on, where the ground shows, its corner `at`.
fn snow(image: &mut Image, ground: &Ground, at: (u32, u32), t: f64) {
    let k = ground.of.k;
    let (left, top) = (at.0 as usize, at.1 as usize);
    let (w, h) = (ground.of.size.0 as f32, ground.of.size.1 as f32);
    let (wide, high) = (w / k, h / k);
    let flakes = (wide * high / 5_200.0) as u32;
    let (row, wide_px) = (image.width as usize, ground.of.size.0 as usize);
    for i in 0..flakes {
        // Near ones are larger, brighter and fall faster.
        let near = chance(i, 1).powf(1.6);
        let r = 1.4 + 2.6 * near;
        let speed = 16.0 + 34.0 * near + 8.0 * chance(i, 2);
        let room = high + 12.0;
        let gone = ((f64::from(speed) * t) % f64::from(room)) as f32;
        let y = (chance(i, 3) * room + gone) % room - 6.0;
        let sways = 5.0 + 9.0 * chance(i, 4);
        let turn = t * f64::from(0.35 + 0.5 * chance(i, 5)) + f64::from(6.3 * chance(i, 6));
        let blown = ((f64::from(2.0 + 5.0 * near) * t) % f64::from(wide)) as f32;
        let x = (chance(i, 7) * wide + blown + sways * turn.sin() as f32).rem_euclid(wide);
        let much = (0.3 + 0.36 * near) * shows(y * k, h, k);
        let (x, y, r) = (x * k, y * k, r * k);
        let (x0, x1) = (
            (x - r - 1.0).max(0.0) as usize,
            (x + r + 2.0).min(w) as usize,
        );
        let (y0, y1) = (
            (y - r - 1.0).max(0.0) as usize,
            (y + r + 2.0).min(h).max(0.0) as usize,
        );
        for py in y0..y1 {
            for px in x0..x1 {
                let far = (px as f32 + 0.5 - x).hypot(py as f32 + 0.5 - y);
                // (Soft at its edge.)
                let a = ((r + 0.7 - far) / (0.45 * r + 0.7)).clamp(0.0, 1.0) * much;
                let under = ground.px[py * wide_px + px];
                let own = &mut image.pixels[(top + py) * row + left + px];
                let bare = [(under >> 16) as u8, (under >> 8) as u8, under as u8];
                if a > 0.0 && *own == bare {
                    *own = super::paint::mix(bare, [0xf2, 0xf6, 0xff], a);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_pattern_is_read_and_has_no_seam() {
        for (name, _, text) in ALL {
            let d = read(text).unwrap_or_else(|| panic!("{name}"));
            assert!(
                d.shapes.len() > 5 && (0.05..0.3).contains(&d.strength),
                "{name}"
            );
            assert!(d.colours.len() < 26 && d.down.len() != 1, "{name}");
            let inks = d.colours.len();
            assert!(d.shapes.iter().all(|s| usize::from(s.0) <= inks), "{name}");
            let tile = d.tile(1.0);
            assert_eq!((tile.w as f32, tile.h as f32), d.size, "{name}");
            let some = tile.px.iter().filter(|p| p.1 > 0).count();
            assert!(some * 50 > tile.px.len(), "{name}: {some}");
            // Across the seam it changes hardly more than anywhere else.
            let apart = |a: usize, b: usize| -> u32 {
                (0..tile.h)
                    .map(|y| {
                        let (a, b) = (tile.px[y * tile.w + a], tile.px[y * tile.w + b]);
                        u32::from(a.1.abs_diff(b.1))
                    })
                    .sum()
            };
            let most = (1..tile.w).map(|x| apart(x - 1, x)).max().unwrap();
            let seam = apart(tile.w - 1, 0);
            assert!(seam * 20 <= most * 21, "{name}: {seam} of {most}");
        }
    }

    #[test]
    fn they_are_stepped_through_and_named() {
        let mut p = Pattern::NONE;
        for want in Pattern::all().skip(1) {
            p = p.step(true);
            assert_eq!(p, want);
            assert_eq!(Pattern::parse(p.name()), Some(p));
            assert_eq!(p.step(true).step(false), p);
        }
        assert_eq!(p.step(true), Pattern::NONE);
        assert_eq!(Pattern::parse("none"), Some(Pattern::NONE));
        assert_eq!(Pattern::parse("x"), None);
        assert_eq!(Pattern::all().filter(|p| p.snows()).count(), 1);
    }

    #[test]
    fn a_row_through_a_shape_that_is_over_itself_is_whole() {
        let mut f = Fine {
            w: 10,
            h: 1,
            px: vec![0; 10],
            crossed: Vec::new(),
        };
        // The same way round twice: no hole in the middle.
        f.poly(
            &[
                [0.0, 0.0],
                [8.0, 0.0],
                [8.0, 1.0],
                [0.0, 1.0],
                [0.0, 0.0],
                [2.0, 0.0],
                [10.0, 0.0],
                [10.0, 1.0],
                [2.0, 1.0],
                [2.0, 0.0],
            ],
            3,
        );
        assert_eq!(f.px, [3; 10]);
    }

    #[test]
    fn the_snow_falls_only_on_the_ground() {
        let of = Of {
            pattern: Pattern::parse("christmas").unwrap(),
            size: (900, 600),
            k: 1.0,
            page: [21, 21, 24],
            theme: crate::IconTheme::Usual,
        };
        let ground = made(of).unwrap();
        let bare = |p: u32| [(p >> 16) as u8, (p >> 8) as u8, p as u8];
        let page = || Image {
            width: 900,
            height: 600,
            // A card in the middle.
            pixels: (ground.px.iter().enumerate())
                .map(|(i, &p)| {
                    if (300..600).contains(&(i % 900)) {
                        [40, 40, 44]
                    } else {
                        bare(p)
                    }
                })
                .collect(),
            mask: None,
            alpha: None,
        };
        let at = |t: f64| {
            let mut image = page();
            snow(&mut image, &ground, (0, 0), t);
            image.pixels
        };
        let (a, b) = (at(3.0), at(3.5));
        let other = |x: &[Rgb], y: &[Rgb]| x.iter().zip(y).filter(|(x, y)| x != y).count();
        assert!(other(&a, &page().pixels) > 300);
        assert!(other(&a, &b) > 300);
        for (i, p) in a.iter().enumerate() {
            if (300..600).contains(&(i % 900)) {
                assert_eq!(*p, [40, 40, 44]);
            }
        }
        // Hours on, too.
        assert!(other(&at(90_000.0), &page().pixels) > 300);
    }
}
