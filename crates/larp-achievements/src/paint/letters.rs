//! Letters out of the system's own font files, for where there is no GDI:
//! TrueType outlines (`glyf`) and PostScript ones (`CFF `), the character
//! map, how far each letter goes. No kerning, no hinting, and of a variable
//! font only its own first weight (a bolder one is made by smearing it, as
//! GDI does).
//!
//! A font file is not ours: whatever is wrong in one gives no letter, and
//! never a panic.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, PoisonError};

/// A part of a letter's edge, in the font's units, y up.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Step {
    Move(f32, f32),
    Line(f32, f32),
    Quad(f32, f32, f32, f32),
    Cubic(f32, f32, f32, f32, f32, f32),
}

fn u8_at(d: &[u8], at: usize) -> Option<usize> {
    d.get(at).map(|b| usize::from(*b))
}

fn u16_at(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn i16_at(d: &[u8], at: usize) -> Option<f32> {
    let b = d.get(at..at.checked_add(2)?)?;
    Some(f32::from(i16::from_be_bytes([b[0], b[1]])))
}

fn u32_at(d: &[u8], at: usize) -> Option<usize> {
    let b = d.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

/// Where each font of a file begins (a collection has several).
fn fonts_of(head: &[u8]) -> Vec<usize> {
    if head.get(..4) == Some(b"ttcf") {
        let n = u32_at(head, 8).unwrap_or(0).min(64);
        (0..n).filter_map(|i| u32_at(head, 12 + i * 4)).collect()
    } else {
        vec![0]
    }
}

/// Where the table `tag` of the font at `font` is, and how long.
fn table_place(head: &[u8], font: usize, tag: &[u8; 4]) -> Option<(usize, usize)> {
    let n = u16_at(head, font.checked_add(4)?)?;
    (0..n).find_map(|i| {
        let at = font + 12 + i * 16;
        (head.get(at..at + 4)? == tag)
            .then(|| Some((u32_at(head, at + 8)?, u32_at(head, at + 12)?)))
            .flatten()
    })
}

fn table<'a>(data: &'a [u8], font: usize, tag: &[u8; 4]) -> Option<&'a [u8]> {
    let (at, len) = table_place(data, font, tag)?;
    data.get(at..at.checked_add(len)?)
}

/// The number of `ch`'s letter by the table `cmap`; None: it has none.
fn letter_of(cmap: &[u8], ch: char) -> Option<u16> {
    let n = u16_at(cmap, 2)?;
    // The one with the most characters: of format 12, else 4.
    let mut best: Option<(usize, usize)> = None;
    for i in 0..n {
        let at = 4 + i * 8;
        let (platform, encoding) = (u16_at(cmap, at)?, u16_at(cmap, at + 2)?);
        if !(platform == 0 && encoding != 5 || platform == 3 && matches!(encoding, 1 | 10)) {
            continue;
        }
        let from = u32_at(cmap, at + 4)?;
        let format = u16_at(cmap, from).unwrap_or(0);
        if matches!(format, 4 | 12) && best.is_none_or(|(f, _)| format > f) {
            best = Some((format, from));
        }
    }
    let (format, from) = best?;
    let t = cmap.get(from..)?;
    let code = ch as usize;
    let number = if format == 12 {
        let (mut lo, mut hi) = (0, u32_at(t, 12)?);
        loop {
            if lo >= hi {
                return None;
            }
            let mid = (lo + hi) / 2;
            let at = mid.checked_mul(12)?.checked_add(16)?;
            let (first, last) = (u32_at(t, at)?, u32_at(t, at + 4)?);
            if code < first {
                hi = mid;
            } else if code > last {
                lo = mid + 1;
            } else {
                break u32_at(t, at + 8)? + (code - first);
            }
        }
    } else {
        if code > 0xffff {
            return None;
        }
        let twice = u16_at(t, 6)?;
        let segment = (0..twice / 2).find(|i| u16_at(t, 14 + i * 2).is_some_and(|e| code <= e))?;
        let first = u16_at(t, 16 + twice + segment * 2)?;
        if code < first {
            return None;
        }
        let delta = u16_at(t, 16 + twice * 2 + segment * 2)?;
        let range_at = 16 + twice * 3 + segment * 2;
        let range = u16_at(t, range_at)?;
        if range == 0 {
            (code + delta) & 0xffff
        } else {
            match u16_at(t, range_at + range + (code - first) * 2)? {
                0 => 0,
                n => (n + delta) & 0xffff,
            }
        }
    };
    u16::try_from(number).ok().filter(|n| *n != 0)
}

enum Edges {
    /// Where `glyf` keeps each (`loca`, and whether its numbers are long).
    TrueType {
        loca: &'static [u8],
        long: bool,
        glyf: &'static [u8],
    },
    PostScript(Cff),
}

/// One font.
pub(super) struct Face {
    cmap: &'static [u8],
    hmtx: &'static [u8],
    /// How many letters have a width of their own.
    widths: usize,
    units: f32,
    edges: Edges,
    weight: i32,
    italic: bool,
    wide: usize,
}

impl Face {
    fn open(data: &'static [u8], font: usize) -> Option<Face> {
        let head = table(data, font, b"head")?;
        let units = u16_at(head, 18).filter(|u| (16..=16384).contains(u))? as f32;
        let edges = if let Some(cff) = table(data, font, b"CFF ") {
            Edges::PostScript(Cff::open(cff)?)
        } else {
            Edges::TrueType {
                loca: table(data, font, b"loca")?,
                long: u16_at(head, 50)? != 0,
                glyf: table(data, font, b"glyf")?,
            }
        };
        let os2 = table(data, font, b"OS/2").unwrap_or(&[]);
        let style = u16_at(head, 44)?;
        Some(Face {
            cmap: table(data, font, b"cmap")?,
            hmtx: table(data, font, b"hmtx")?,
            widths: u16_at(table(data, font, b"hhea")?, 34)?.max(1),
            units,
            edges,
            weight: u16_at(os2, 4).unwrap_or(if style & 1 != 0 { 700 } else { 400 }) as i32,
            italic: style & 2 != 0 || u16_at(os2, 62).unwrap_or(0) & 1 != 0,
            wide: u16_at(os2, 6).unwrap_or(5),
        })
    }

    pub(super) fn letter(&self, ch: char) -> Option<u16> {
        letter_of(self.cmap, ch)
    }

    /// How far the letter `n` goes, in ems.
    pub(super) fn far(&self, n: u16) -> f32 {
        let i = usize::from(n).min(self.widths - 1);
        u16_at(self.hmtx, i * 4).unwrap_or(0) as f32 / self.units
    }

    /// The letter's edge; empty: it has none, or it cannot be read.
    pub(super) fn edge(&self, n: u16) -> Vec<Step> {
        let mut out = Vec::new();
        let read = match &self.edges {
            Edges::TrueType { loca, long, glyf } => {
                true_type(loca, *long, glyf, n, 0, [1.0, 0.0, 0.0, 1.0, 0.0, 0.0], &mut out)
            }
            Edges::PostScript(cff) => cff.edge(n, &mut out),
        };
        if read.is_none() {
            out.clear();
        }
        out
    }
}

/// A TrueType letter's edge, moved by `m` (x' = ax + cy + e, y' = bx + dy + f).
fn true_type(
    loca: &[u8],
    long: bool,
    glyf: &[u8],
    n: u16,
    deep: u32,
    m: [f32; 6],
    out: &mut Vec<Step>,
) -> Option<()> {
    let n = usize::from(n);
    let (from, to) = if long {
        (u32_at(loca, n * 4)?, u32_at(loca, n * 4 + 4)?)
    } else {
        (u16_at(loca, n * 2)? * 2, u16_at(loca, n * 2 + 2)? * 2)
    };
    if from >= to {
        return Some(());
    }
    let g = glyf.get(from..to)?;
    let contours = i16_at(g, 0)?;
    let moved = |x: f32, y: f32| {
        (
            m[0] * x + m[2] * y + m[4],
            m[1] * x + m[3] * y + m[5],
        )
    };
    if contours < 0.0 {
        if deep > 5 {
            return None;
        }
        let mut at = 10;
        loop {
            let (flags, part) = (u16_at(g, at)?, u16_at(g, at + 2)?);
            at += 4;
            let (dx, dy) = if flags & 1 != 0 {
                at += 4;
                (i16_at(g, at - 4)?, i16_at(g, at - 2)?)
            } else {
                at += 2;
                let of = |at| u8_at(g, at).map(|b| f32::from(b as u8 as i8));
                (of(at - 2)?, of(at - 1)?)
            };
            // (Placed by matched points: not known here, so where it is.)
            let (dx, dy) = if flags & 2 != 0 { (dx, dy) } else { (0.0, 0.0) };
            let part_of = |at| i16_at(g, at).map(|v| v / 16384.0);
            let s = if flags & 8 != 0 {
                at += 2;
                let s = part_of(at - 2)?;
                [s, 0.0, 0.0, s]
            } else if flags & 0x40 != 0 {
                at += 4;
                [part_of(at - 4)?, 0.0, 0.0, part_of(at - 2)?]
            } else if flags & 0x80 != 0 {
                at += 8;
                [
                    part_of(at - 8)?,
                    part_of(at - 6)?,
                    part_of(at - 4)?,
                    part_of(at - 2)?,
                ]
            } else {
                [1.0, 0.0, 0.0, 1.0]
            };
            let (e, f) = moved(dx, dy);
            let inner = [
                m[0] * s[0] + m[2] * s[1],
                m[1] * s[0] + m[3] * s[1],
                m[0] * s[2] + m[2] * s[3],
                m[1] * s[2] + m[3] * s[3],
                e,
                f,
            ];
            true_type(loca, long, glyf, part as u16, deep + 1, inner, out)?;
            if flags & 0x20 == 0 || out.len() > 100_000 {
                return Some(());
            }
        }
    }
    let contours = contours as usize;
    let ends: Vec<usize> = (0..contours)
        .map(|i| u16_at(g, 10 + i * 2))
        .collect::<Option<_>>()?;
    let points = ends.last().map_or(0, |e| e + 1);
    let mut at = 10 + contours * 2;
    at += 2 + u16_at(g, at)?;
    let mut flags = Vec::with_capacity(points);
    while flags.len() < points {
        let f = u8_at(g, at)?;
        at += 1;
        let again = if f & 8 != 0 {
            at += 1;
            u8_at(g, at - 1)?
        } else {
            0
        };
        flags.extend(std::iter::repeat_n(f, again + 1));
    }
    flags.truncate(points);
    let mut along = |short: usize, same: usize| -> Option<Vec<f32>> {
        let mut v = 0.0;
        flags
            .iter()
            .map(|f| {
                if f & short != 0 {
                    at += 1;
                    let by = u8_at(g, at - 1)? as f32;
                    v += if f & same != 0 { by } else { -by };
                } else if f & same == 0 {
                    at += 2;
                    v += i16_at(g, at - 2)?;
                }
                Some(v)
            })
            .collect()
    };
    let (xs, ys) = (along(2, 16)?, along(4, 32)?);
    let mut first = 0;
    for end in ends {
        if end < first || end >= points {
            return None;
        }
        let (begin, n) = (first, end - first + 1);
        let point = |i: usize| {
            let i = begin + i % n;
            let (x, y) = moved(xs[i], ys[i]);
            (x, y, flags[i] & 1 != 0)
        };
        first = end + 1;
        if n < 2 {
            continue;
        }
        let half = |a: (f32, f32, bool), b: (f32, f32, bool)| ((a.0 + b.0) / 2.0, (a.1 + b.1) / 2.0);
        // From a point on the edge, or between two off it.
        let start = (0..n).find(|&i| point(i).2);
        let (from, begins) = match start {
            Some(i) => (i, (point(i).0, point(i).1)),
            None => (0, half(point(n - 1), point(0))),
        };
        out.push(Step::Move(begins.0, begins.1));
        let mut off: Option<(f32, f32, bool)> = None;
        let steps = if start.is_some() { 1..n } else { 0..n };
        for i in steps {
            let p = point(from + i);
            match (off, p.2) {
                (None, true) => out.push(Step::Line(p.0, p.1)),
                (None, false) => off = Some(p),
                (Some(c), true) => {
                    out.push(Step::Quad(c.0, c.1, p.0, p.1));
                    off = None;
                }
                (Some(c), false) => {
                    let h = half(c, p);
                    out.push(Step::Quad(c.0, c.1, h.0, h.1));
                    off = Some(p);
                }
            }
        }
        match off {
            Some(c) => out.push(Step::Quad(c.0, c.1, begins.0, begins.1)),
            None => out.push(Step::Line(begins.0, begins.1)),
        }
    }
    Some(())
}

// ------------------------------------------------------- PostScript edges

/// A list of a CFF font: where its things are.
#[derive(Clone, Copy, Default)]
struct Index {
    data: &'static [u8],
    n: usize,
    /// How many bytes an offset has.
    size: usize,
}

impl Index {
    /// The one at `at` of `cff`, and where it ends.
    fn open(cff: &'static [u8], at: usize) -> Option<(Index, usize)> {
        let n = u16_at(cff, at)?;
        if n == 0 {
            return Some((Index::default(), at + 2));
        }
        let size = u8_at(cff, at + 2).filter(|s| (1..=4).contains(s))?;
        let index = Index {
            data: cff.get(at..)?,
            n,
            size,
        };
        Some((index, at + index.from(n)?))
    }

    /// Where the thing `i` begins, from the list's own beginning.
    fn from(&self, i: usize) -> Option<usize> {
        let at = 3 + i * self.size;
        let b = self.data.get(at..at + self.size)?;
        let off = b.iter().fold(0, |v, b| v << 8 | usize::from(*b));
        (2 + (self.n + 1) * self.size).checked_add(off)
    }

    fn get(&self, i: usize) -> Option<&'static [u8]> {
        if i >= self.n {
            return None;
        }
        self.data.get(self.from(i)?..self.from(i + 1)?)
    }

    /// The subroutine a letter names by `n`.
    fn sub(&self, n: f32) -> Option<&'static [u8]> {
        let bias = match self.n {
            ..1240 => 107,
            1240..33900 => 1131,
            _ => 32768,
        };
        self.get(usize::try_from(n as i64 + bias).ok()?)
    }
}

/// The numbers a CFF dictionary has for `key` (two bytes long: 0x0c00 and
/// more).
fn dict(d: &[u8], key: usize) -> Option<Vec<f64>> {
    let mut at = 0;
    let mut had = Vec::new();
    while at < d.len() {
        let b = u8_at(d, at)?;
        at += 1;
        match b {
            0..=21 => {
                let k = if b == 12 {
                    at += 1;
                    0x0c00 | u8_at(d, at - 1)?
                } else {
                    b
                };
                if k == key {
                    return Some(had);
                }
                had.clear();
            }
            28 => {
                had.push(f64::from(i16_at(d, at)?));
                at += 2;
            }
            29 => {
                had.push(f64::from(u32_at(d, at)? as u32 as i32));
                at += 4;
            }
            30 => {
                // A real number, half a byte for each of its signs.
                let mut text = String::new();
                'read: loop {
                    let b = u8_at(d, at)?;
                    at += 1;
                    for half in [b >> 4, b & 15] {
                        match half {
                            0..=9 => text.push((b'0' + half as u8) as char),
                            10 => text.push('.'),
                            11 => text.push('E'),
                            12 => text.push_str("E-"),
                            14 => text.push('-'),
                            _ => break 'read,
                        }
                    }
                }
                had.push(text.parse().unwrap_or(0.0));
            }
            32..=246 => had.push(b as f64 - 139.0),
            247..=250 => {
                had.push(((b - 247) * 256 + u8_at(d, at)?) as f64 + 108.0);
                at += 1;
            }
            251..=254 => {
                had.push(-(((b - 251) * 256 + u8_at(d, at)?) as f64) - 108.0);
                at += 1;
            }
            _ => return None,
        }
    }
    None
}

struct Cff {
    letters: Index,
    global: Index,
    /// The subroutines of each part of the font.
    local: Vec<Index>,
    /// Which part a letter is of; None: there is one.
    select: Option<&'static [u8]>,
}

impl Cff {
    fn open(cff: &'static [u8]) -> Option<Cff> {
        let (_, at) = Index::open(cff, u8_at(cff, 2)?)?;
        let (tops, at) = Index::open(cff, at)?;
        let (_, at) = Index::open(cff, at)?;
        let (global, _) = Index::open(cff, at)?;
        let top = tops.get(0)?;
        let place = |key| Some(*dict(top, key)?.first()? as usize);
        let (letters, _) = Index::open(cff, place(17)?)?;
        let subs = |d: &[u8]| -> Index {
            let read = || {
                let private = dict(d, 18)?;
                let (len, from) = (*private.first()? as usize, *private.get(1)? as usize);
                let own = cff.get(from..from.checked_add(len)?)?;
                let at = *dict(own, 19)?.first()? as usize;
                Some(Index::open(cff, from.checked_add(at)?)?.0)
            };
            read().unwrap_or_default()
        };
        let (local, select) = match place(0x0c24) {
            Some(at) => {
                let (parts, _) = Index::open(cff, at)?;
                let local = (0..parts.n).filter_map(|i| parts.get(i)).map(subs).collect();
                (local, Some(cff.get(place(0x0c25)?..)?))
            }
            None => (vec![subs(top)], None),
        };
        Some(Cff {
            letters,
            global,
            local,
            select,
        })
    }

    /// The part of the font the letter `n` is of.
    fn part(&self, n: usize) -> Option<usize> {
        let Some(s) = self.select else {
            return Some(0);
        };
        if u8_at(s, 0)? == 0 {
            return u8_at(s, 1 + n);
        }
        let (mut lo, mut hi) = (0, u16_at(s, 1)?);
        while lo + 1 < hi {
            let mid = (lo + hi) / 2;
            if u16_at(s, 3 + mid * 3)? <= n {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        u8_at(s, 5 + lo * 3)
    }

    fn edge(&self, n: u16, out: &mut Vec<Step>) -> Option<()> {
        let n = usize::from(n);
        let mut pen = Pen {
            out,
            has: Vec::new(),
            at: (0.0, 0.0),
            begun: None,
            hints: 0,
            width: false,
            steps: 0,
        };
        let local = self.local.get(self.part(n)?).copied().unwrap_or_default();
        pen.run(self.letters.get(n)?, &self.global, &local, 0)?;
        pen.close();
        Some(())
    }
}

/// Draws a letter as its program says (Type 2 charstrings).
struct Pen<'a> {
    out: &'a mut Vec<Step>,
    has: Vec<f32>,
    at: (f32, f32),
    begun: Option<(f32, f32)>,
    hints: usize,
    /// The letter's width, which may come before all, was passed.
    width: bool,
    steps: u32,
}

impl Pen<'_> {
    fn close(&mut self) {
        if let Some((x, y)) = self.begun.take() {
            self.out.push(Step::Line(x, y));
        }
    }

    fn go(&mut self, dx: f32, dy: f32) {
        self.close();
        self.at = (self.at.0 + dx, self.at.1 + dy);
        self.begun = Some(self.at);
        self.out.push(Step::Move(self.at.0, self.at.1));
    }

    fn line(&mut self, dx: f32, dy: f32) {
        self.at = (self.at.0 + dx, self.at.1 + dy);
        self.out.push(Step::Line(self.at.0, self.at.1));
    }

    fn curve(&mut self, d: [f32; 6]) {
        let a = (self.at.0 + d[0], self.at.1 + d[1]);
        let b = (a.0 + d[2], a.1 + d[3]);
        self.at = (b.0 + d[4], b.1 + d[5]);
        let (x, y) = self.at;
        self.out.push(Step::Cubic(a.0, a.1, b.0, b.1, x, y));
    }

    /// Lets go of the width where there is one more number than `most`.
    fn no_width(&mut self, one_more: bool) {
        if !self.width {
            self.width = true;
            if one_more && !self.has.is_empty() {
                self.has.remove(0);
            }
        }
    }

    /// Whether the letter ended.
    fn run(&mut self, code: &[u8], global: &Index, local: &Index, deep: u32) -> Option<bool> {
        if deep > 10 {
            return None;
        }
        let mut i = 0;
        while i < code.len() {
            self.steps += 1;
            if self.steps > 200_000 || self.has.len() > 513 {
                return None;
            }
            let b = u8_at(code, i)?;
            i += 1;
            match b {
                28 => {
                    self.has.push(i16_at(code, i)?);
                    i += 2;
                }
                32..=246 => self.has.push(b as f32 - 139.0),
                247..=250 => {
                    self.has.push(((b - 247) * 256 + u8_at(code, i)?) as f32 + 108.0);
                    i += 1;
                }
                251..=254 => {
                    self.has.push(-(((b - 251) * 256 + u8_at(code, i)?) as f32) - 108.0);
                    i += 1;
                }
                255 => {
                    self.has.push(u32_at(code, i)? as u32 as i32 as f32 / 65536.0);
                    i += 4;
                }
                10 | 29 => {
                    let n = self.has.pop()?;
                    let sub = if b == 10 { local } else { global }.sub(n)?;
                    if self.run(sub, global, local, deep + 1)? {
                        return Some(true);
                    }
                }
                11 => return Some(false),
                14 => return Some(true),
                // The hints: only how many there are.
                1 | 3 | 18 | 23 | 19 | 20 => {
                    self.no_width(self.has.len() % 2 == 1);
                    self.hints += self.has.len() / 2;
                    self.has.clear();
                    if matches!(b, 19 | 20) {
                        i += self.hints.div_ceil(8);
                    }
                }
                21 => {
                    self.no_width(self.has.len() > 2);
                    let &[dx, dy, ..] = self.has.as_slice() else {
                        return None;
                    };
                    self.go(dx, dy);
                    self.has.clear();
                }
                22 | 4 => {
                    self.no_width(self.has.len() > 1);
                    let by = *self.has.first()?;
                    let (dx, dy) = if b == 22 { (by, 0.0) } else { (0.0, by) };
                    self.go(dx, dy);
                    self.has.clear();
                }
                12 => {
                    let two = u8_at(code, i)?;
                    i += 1;
                    self.flex(two)?;
                }
                _ => {
                    let d = std::mem::take(&mut self.has);
                    self.draw(b, &d)?;
                }
            }
        }
        Some(false)
    }

    fn draw(&mut self, what: usize, d: &[f32]) -> Option<()> {
        let six = |d: &[f32]| -> Option<[f32; 6]> { d.get(..6)?.try_into().ok() };
        match what {
            5 => d.as_chunks::<2>().0.iter().for_each(|d| self.line(d[0], d[1])),
            6 | 7 => {
                for (i, by) in d.iter().enumerate() {
                    if (i % 2 == 0) == (what == 6) {
                        self.line(*by, 0.0);
                    } else {
                        self.line(0.0, *by);
                    }
                }
            }
            8 => d.as_chunks::<6>().0.iter().for_each(|d| self.curve(*d)),
            24 => {
                let n = d.len().checked_sub(2)? / 6 * 6;
                d[..n].as_chunks::<6>().0.iter().for_each(|d| self.curve(*d));
                self.line(*d.get(n)?, *d.get(n + 1)?);
            }
            25 => {
                let n = d.len().checked_sub(6)? / 2 * 2;
                d[..n].as_chunks::<2>().0.iter().for_each(|d| self.line(d[0], d[1]));
                self.curve(six(&d[n..])?);
            }
            // Curves that begin and end upright (26) or level (27).
            26 | 27 => {
                let mut first = if d.len() % 4 == 1 { d[0] } else { 0.0 };
                for c in d[d.len() % 4..].as_chunks::<4>().0 {
                    let [a, x, y, e] = *c;
                    self.curve(if what == 26 {
                        [first, a, x, y, 0.0, e]
                    } else {
                        [a, first, x, y, e, 0.0]
                    });
                    first = 0.0;
                }
            }
            // Curves level and upright in turn (31; 30 upright first).
            30 | 31 => {
                let mut level = what == 31;
                let n = d.len() / 4;
                for (i, c) in d.as_chunks::<4>().0.iter().enumerate() {
                    let [a, x, y, e] = *c;
                    let last = if i + 1 == n && d.len() % 4 == 1 {
                        d[d.len() - 1]
                    } else {
                        0.0
                    };
                    self.curve(if level {
                        [a, 0.0, x, y, last, e]
                    } else {
                        [0.0, a, x, y, e, last]
                    });
                    level = !level;
                }
            }
            _ => return None,
        }
        Some(())
    }

    /// Two curves that are nearly one line.
    fn flex(&mut self, what: usize) -> Option<()> {
        let d = std::mem::take(&mut self.has);
        let g = |i: usize| d.get(i).copied();
        let (one, two) = match what {
            35 => (
                [g(0)?, g(1)?, g(2)?, g(3)?, g(4)?, g(5)?],
                [g(6)?, g(7)?, g(8)?, g(9)?, g(10)?, g(11)?],
            ),
            34 => (
                [g(0)?, 0.0, g(1)?, g(2)?, g(3)?, 0.0],
                [g(4)?, 0.0, g(5)?, -g(2)?, g(6)?, 0.0],
            ),
            36 => (
                [g(0)?, g(1)?, g(2)?, g(3)?, g(4)?, 0.0],
                [g(5)?, 0.0, g(6)?, g(7)?, g(8)?, -(g(1)? + g(3)? + g(7)?)],
            ),
            37 => {
                let dx = g(0)? + g(2)? + g(4)? + g(6)? + g(8)?;
                let dy = g(1)? + g(3)? + g(5)? + g(7)? + g(9)?;
                let end = if dx.abs() > dy.abs() {
                    (g(10)?, -dy)
                } else {
                    (-dx, g(10)?)
                };
                (
                    [g(0)?, g(1)?, g(2)?, g(3)?, g(4)?, g(5)?],
                    [g(6)?, g(7)?, g(8)?, g(9)?, end.0, end.1],
                )
            }
            _ => return None,
        };
        self.curve(one);
        self.curve(two);
        Some(())
    }
}

// ------------------------------------------------------------ the files

/// The typefaces for the letters, the best first, as their files are named
/// (small letters and digits only).
const FAMILIES: [&str; 14] = [
    "segoeui",
    "notosans",
    "inter",
    "opensans",
    "selawik",
    "roboto",
    "ubuntu",
    "ubuntusans",
    "adwaitasans",
    "cantarell",
    "sourcesans3",
    "liberationsans",
    "arial",
    "dejavusans",
];

/// Those with what the first ones lack, looked at before all the others.
const OTHERS: [&str; 14] = [
    "notosanscjk",
    "notosanssc",
    "notosansjp",
    "notosanskr",
    "notosanstc",
    "sourcehansans",
    "wqymicrohei",
    "droidsansfallback",
    "nanumgothic",
    "malgun",
    "msyh",
    "yugoth",
    "dejavusans",
    "notosanssymbols",
];

/// The weight a file's name ends with; None: it is of another typeface.
fn plain_style(rest: &str) -> bool {
    let mut rest = rest;
    while !rest.is_empty() {
        let Some(less) = [
            "regular", "semibold", "demibold", "medium", "bold", "variable", "font", "vf", "wght",
            "wdth", "opsz", "text", "bd", "sb", "r", "b", "l",
        ]
        .iter()
        .find_map(|w| rest.strip_prefix(w)) else {
            return false;
        };
        rest = less;
    }
    true
}

fn bare(path: &Path) -> String {
    path.file_stem()
        .map(|s| s.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default()
        .chars()
        .filter(char::is_ascii_alphanumeric)
        .collect()
}

fn folders() -> Vec<PathBuf> {
    let mut all = Vec::new();
    let home = std::env::var_os("HOME").map(PathBuf::from);
    match std::env::var_os("XDG_DATA_HOME") {
        Some(d) => all.push(PathBuf::from(d).join("fonts")),
        None => all.extend(home.iter().map(|h| h.join(".local/share/fonts"))),
    }
    all.extend(home.iter().map(|h| h.join(".fonts")));
    if let Some(dirs) = std::env::var_os("XDG_DATA_DIRS") {
        all.extend(std::env::split_paths(&dirs).map(|d| d.join("fonts")));
    }
    all.extend(
        [
            "/usr/local/share/fonts",
            "/usr/share/fonts",
            "/run/host/fonts",
            "/run/host/usr/share/fonts",
            "/run/current-system/sw/share/X11/fonts",
        ]
        .map(PathBuf::from),
    );
    #[cfg(windows)]
    all.push(PathBuf::from(r"C:\Windows\Fonts"));
    all.dedup();
    all
}

/// The font files there are, by name.
fn files() -> &'static [(String, PathBuf)] {
    static ALL: LazyLock<Vec<(String, PathBuf)>> = LazyLock::new(|| {
        fn look(dir: &Path, deep: u32, all: &mut Vec<(String, PathBuf)>) {
            let Ok(within) = std::fs::read_dir(dir) else {
                return;
            };
            for path in within.flatten().map(|e| e.path()) {
                if path.is_dir() {
                    if deep < 6 {
                        look(&path, deep + 1, all);
                    }
                } else if path
                    .extension()
                    .and_then(|e| e.to_str())
                    .is_some_and(|e| ["ttf", "otf", "ttc", "otc"].contains(&&*e.to_ascii_lowercase()))
                    && all.len() < 20_000
                {
                    all.push((bare(&path), path));
                }
            }
        }
        let mut all = Vec::new();
        folders().iter().for_each(|d| look(d, 0, &mut all));
        all.sort();
        all
    });
    &ALL
}

/// The fonts of the file at `path`, read once and kept.
fn open(path: &Path) -> Vec<&'static Face> {
    static OPEN: LazyLock<Mutex<HashMap<PathBuf, Vec<&'static Face>>>> =
        LazyLock::new(Default::default);
    let mut kept = OPEN.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(faces) = kept.get(path) {
        return faces.clone();
    }
    let faces: Vec<&'static Face> = std::fs::read(path)
        .map(|data| {
            let data: &'static [u8] = Vec::leak(data);
            fonts_of(data)
                .into_iter()
                .filter_map(|at| Face::open(data, at))
                .map(|f| &*Box::leak(Box::new(f)))
                .collect()
        })
        .unwrap_or_default();
    kept.insert(path.to_owned(), faces.clone());
    faces
}

/// The font nearest to `weight` of the first typeface there is.
fn first(weight: i32) -> Option<&'static Face> {
    let of = |family: &str| {
        files()
            .iter()
            .filter(|(name, _)| name.strip_prefix(family).is_some_and(plain_style))
            .flat_map(|(_, path)| open(path))
            .filter(|f| !f.italic && f.wide == 5 && f.letter('a').is_some())
            .min_by_key(|f| (f.weight - weight).abs())
    };
    FAMILIES.iter().find_map(|f| of(f)).or_else(|| {
        // None of those: the first there is with letters.
        files()
            .iter()
            .filter(|(_, path)| covers(path, 'a') && covers(path, 'ł'))
            .flat_map(|(_, path)| open(path))
            .find(|f| !f.italic && f.wide == 5 && f.letter('a').is_some())
    })
}

/// Whether the file has a letter for `ch`: only its character map is read.
fn covers(path: &Path, ch: char) -> bool {
    use std::io::{Read, Seek, SeekFrom};
    let read = || -> Option<bool> {
        let mut f = std::fs::File::open(path).ok()?;
        let mut part = |at: usize, len: usize| -> Option<Vec<u8>> {
            f.seek(SeekFrom::Start(at as u64)).ok()?;
            let mut b = Vec::new();
            f.by_ref().take(len as u64).read_to_end(&mut b).ok()?;
            Some(b)
        };
        let head = part(0, 512)?;
        let font = *fonts_of(&head).first()?;
        let tables = part(font, 12 + 16 * 64)?;
        let (at, len) = table_place(&tables, 0, b"cmap")?;
        Some(letter_of(&part(at, len.min(8 << 20))?, ch).is_some())
    };
    read().unwrap_or(false)
}

/// The font that has `ch` where the first has not, near `weight`.
fn other(ch: char, weight: i32) -> Option<&'static Face> {
    let near = |path: &Path| {
        open(path)
            .into_iter()
            .filter(|f| !f.italic && f.letter(ch).is_some())
            .min_by_key(|f| (f.weight - weight).abs())
    };
    let known = OTHERS.iter().find_map(|family| {
        files()
            .iter()
            .filter(|(name, _)| name.starts_with(family))
            .filter(|(name, path)| !name.contains("mono") && covers(path, ch))
            .filter_map(|(_, path)| near(path))
            .min_by_key(|f| (f.weight - weight).abs())
    });
    known.or_else(|| {
        let mut all = files().iter().filter(|(_, path)| covers(path, ch));
        all.find_map(|(_, path)| near(path))
    })
}

/// A letter as it is painted: how much of each pixel it covers, and where
/// its box is from the pen.
pub(super) struct Painted {
    pub(super) left: i32,
    pub(super) top: i32,
    pub(super) w: usize,
    pub(super) cover: Vec<u8>,
}

/// A font as it was asked for: the first with its letters, and how much
/// bolder it is made than its file.
type Asked = (&'static Face, bool);

/// The font and the number of `ch`'s letter in it.
fn found(ch: char, weight: i32) -> Option<(Asked, u16)> {
    type Kept = HashMap<(char, i32), Option<(Asked, u16)>>;
    static FIRST: LazyLock<Mutex<HashMap<i32, Option<Asked>>>> = LazyLock::new(Default::default);
    static FOUND: LazyLock<Mutex<Kept>> = LazyLock::new(Default::default);
    let mut kept = FOUND.lock().unwrap_or_else(PoisonError::into_inner);
    if let Some(f) = kept.get(&(ch, weight)) {
        return *f;
    }
    let bolder = |f: &'static Face| (f, weight >= 600 && f.weight < 550);
    let one = *FIRST
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .entry(weight)
        .or_insert_with(|| first(weight).map(bolder));
    let got = one
        .and_then(|a| Some((a, a.0.letter(ch)?)))
        .or_else(|| {
            let f = other(ch, weight)?;
            Some((bolder(f), f.letter(ch)?))
        })
        // (Nothing has it: a box, as elsewhere.)
        .or_else(|| one.filter(|_| !ch.is_whitespace() && !ch.is_control()).map(|a| (a, 0)));
    kept.insert((ch, weight), got);
    got
}

/// Whether there are any letters at all.
pub(super) fn any() -> bool {
    found('a', 400).is_some_and(|(_, n)| n != 0)
}

/// How much a letter made bolder is smeared, in ems.
const SMEAR: f32 = 1.0 / 28.0;

/// How far `ch` takes the pen, `px` high.
pub(super) fn far(ch: char, px: u32, weight: i32) -> f32 {
    let Some(((face, bolder), n)) = found(ch, weight) else {
        return 0.0;
    };
    let more = if bolder { SMEAR / 2.0 } else { 0.0 };
    (face.far(n) + more) * px as f32
}

/// `ch` painted `px` high with the pen `part` quarters of a pixel into one.
pub(super) fn painted(ch: char, px: u32, weight: i32, part: u8) -> Option<Arc<Painted>> {
    type Key = (char, u32, i32, u8);
    static KEPT: LazyLock<Mutex<HashMap<Key, Option<Arc<Painted>>>>> =
        LazyLock::new(Default::default);
    const MOST: usize = 12_000;
    let key = (ch, px, weight, part);
    if let Some(p) = KEPT.lock().unwrap_or_else(PoisonError::into_inner).get(&key) {
        return p.clone();
    }
    let ((face, bolder), n) = found(ch, weight)?;
    let scale = px as f32 / face.units;
    let smear = if bolder { SMEAR * px as f32 } else { 0.0 };
    let made = paint(&face.edge(n), scale, f32::from(part) / 4.0, smear).map(Arc::new);
    let mut kept = KEPT.lock().unwrap_or_else(PoisonError::into_inner);
    if kept.len() >= MOST {
        kept.clear();
    }
    kept.insert(key, made.clone());
    made
}

type At = (f32, f32);

/// The lines of an edge, `scale` times as large, y down, `x` to the right.
fn lines(edge: &[Step], scale: f32, x: f32) -> Vec<(At, At)> {
    let to = |a: f32, b: f32| (x + a * scale, -b * scale);
    let mut out = Vec::new();
    let mut pen = (0.0, 0.0);
    for step in edge {
        let curve = match *step {
            Step::Move(a, b) => {
                pen = to(a, b);
                continue;
            }
            Step::Line(a, b) => {
                let p = to(a, b);
                out.push((pen, p));
                pen = p;
                continue;
            }
            Step::Quad(a, b, c, d) => {
                let (p, c, q) = (pen, to(a, b), to(c, d));
                // (As a cubic one: the same curve.)
                let third = |a: At, b: At| {
                    (a.0 + (b.0 - a.0) * 2.0 / 3.0, a.1 + (b.1 - a.1) * 2.0 / 3.0)
                };
                [p, third(p, c), third(q, c), q]
            }
            Step::Cubic(a, b, c, d, e, f) => [pen, to(a, b), to(c, d), to(e, f)],
        };
        let long: f32 = curve
            .windows(2)
            .map(|w| (w[1].0 - w[0].0).hypot(w[1].1 - w[0].1))
            .sum();
        let n = ((long / 1.5).ceil() as usize).clamp(2, 32);
        for i in 1..=n {
            let t = i as f32 / n as f32;
            let s = 1.0 - t;
            let k = [s * s * s, 3.0 * s * s * t, 3.0 * s * t * t, t * t * t];
            let p = (0..4).fold((0.0, 0.0), |p, i| {
                (p.0 + k[i] * curve[i].0, p.1 + k[i] * curve[i].1)
            });
            out.push((pen, p));
            pen = p;
        }
    }
    out
}

fn paint(edge: &[Step], scale: f32, x: f32, smear: f32) -> Option<Painted> {
    let all = lines(edge, scale, x);
    let none = (f32::MAX, f32::MAX, f32::MIN, f32::MIN);
    let (x0, y0, x1, y1) = all
        .iter()
        .flat_map(|(a, b)| [*a, *b])
        .fold(none, |(x0, y0, x1, y1), (x, y)| {
            (x0.min(x), y0.min(y), x1.max(x), y1.max(y))
        });
    let fits = |v: f32| v.is_finite() && v.abs() < 4096.0;
    if all.is_empty() || ![x0, y0, x1, y1].into_iter().all(fits) {
        return None;
    }
    let (left, top) = (x0.floor() as i32, y0.floor() as i32);
    let w = (x1 + smear).ceil() as i32 - left + 1;
    let h = y1.ceil() as i32 - top + 1;
    if w <= 0 || h <= 0 || w > 2048 || h > 2048 {
        return None;
    }
    let (w, h) = (w as usize, h as usize);
    let mut cover = vec![0u8; w * h];
    let mut row = vec![0f32; (w + 2) * h];
    let times = if smear > 0.0 {
        (smear.ceil() as usize).max(1) + 1
    } else {
        1
    };
    for i in 0..times {
        let by = if times > 1 {
            smear * i as f32 / (times - 1) as f32
        } else {
            0.0
        };
        row.fill(0.0);
        for (a, b) in &all {
            let local = |p: &At| (p.0 + by - left as f32, p.1 - top as f32);
            super::accumulate(&mut row, w + 2, h, local(a), local(b));
        }
        for (cells, to) in row.chunks_exact(w + 2).zip(cover.chunks_exact_mut(w)) {
            let mut sum = 0.0;
            for (c, to) in cells.iter().zip(to) {
                sum += c;
                *to = (*to).max((sum.abs().min(1.0) * 255.0).round() as u8);
            }
        }
    }
    Some(Painted {
        left,
        top,
        w,
        cover,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far letters go is as GDI has it, and they cover as much.
    #[cfg(windows)]
    #[test]
    fn letters_are_as_gdi_has_them() {
        let font = ("Segoe UI", 40, 400);
        let mut gdi = super::super::gdi::Surface::new(1200, 80).unwrap();
        let mut ours = super::super::plain::Surface::new(1200, 80).unwrap();
        for text in ["Zażółć gęślą jaźń", "Quick 0123456789 %&@", "Українська Ğğ ñ"] {
            let (a, b) = (gdi.width(text, font), ours.width(text, font));
            assert!((a - b).abs() < text.chars().count() as f32 * 0.6, "{a} {b}");
            gdi.px().fill(0);
            ours.px().fill(0);
            gdi.text(4.0, 4.0, text, font, [255; 3]);
            ours.text(4.0, 4.0, text, font, [255; 3]);
            let mass = |px: &[u8]| px.iter().step_by(4).map(|v| f64::from(*v)).sum::<f64>();
            let high = |px: &[u8]| {
                let mut rows = px.chunks_exact(1200 * 4).enumerate();
                let first = rows.find(|(_, r)| r.iter().any(|v| *v > 90)).unwrap().0;
                let last = rows.filter(|(_, r)| r.iter().any(|v| *v > 90)).last();
                (first as i32, last.unwrap().0 as i32)
            };
            let (a, b) = (mass(gdi.px()), mass(ours.px()));
            assert!((a / b - 1.0).abs() < 0.15, "{text}: {a} {b}");
            let (a, b) = (high(gdi.px()), high(ours.px()));
            assert!((a.0 - b.0).abs() <= 1 && (a.1 - b.1).abs() <= 1, "{a:?} {b:?}");
        }
    }

    /// Every language's letters are found, whatever font has them.
    #[test]
    fn every_language_has_its_letters() {
        for ch in "aąęłЯїңİğ日本語한국어简体繁體✓…·→".chars() {
            let Some((_, n)) = found(ch, 400) else {
                panic!("{ch}");
            };
            assert!(n != 0 || cfg!(not(windows)), "{ch}");
            assert!(n == 0 || painted(ch, 30, 400, 0).is_some(), "{ch}");
        }
        assert!(painted(' ', 30, 400, 0).is_none() && far(' ', 30, 400) > 3.0);
    }

    /// The letters of every font there is can be read: PostScript ones too.
    #[test]
    fn no_font_breaks_it() {
        let mut both = [0, 0];
        for (_, path) in files().iter().step_by(9) {
            for face in open(path).into_iter().take(2) {
                let post = matches!(face.edges, Edges::PostScript(_));
                for ch in "aBgŁ&8語".chars() {
                    if let Some(n) = face.letter(ch) {
                        let edge = face.edge(n);
                        both[usize::from(post)] += usize::from(!edge.is_empty());
                        paint(&edge, 30.0 / face.units, 0.0, 1.0);
                    }
                }
            }
        }
        assert!(both[0] > 0 || cfg!(not(windows)));
    }

    #[test]
    fn a_broken_font_has_no_letters() {
        let Some((_, path)) = files().iter().find(|f| f.0 == "arial" || f.0 == "dejavusans") else {
            return;
        };
        let whole = std::fs::read(path).unwrap();
        for cut in [0, 3, 100, 5000, whole.len() / 2] {
            let data: &'static [u8] = Vec::leak(whole[..cut].to_vec());
            assert!(Face::open(data, 0).is_none_or(|f| f.edge(40).len() < 100_000));
        }
        // One byte in a hundred is another.
        let mut bad = whole;
        for i in (400..bad.len()).step_by(97) {
            bad[i] ^= 0x5a;
        }
        if let Some(f) = Face::open(Vec::leak(bad), 0) {
            for n in 0..600 {
                paint(&f.edge(n), 0.02, 0.0, 0.0);
            }
        }
    }
}
