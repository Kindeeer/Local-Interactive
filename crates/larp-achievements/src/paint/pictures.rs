//! Pictures read without GDI+: PNG (not interlaced) and JPEG as nearly all
//! are (sequential, 8 bits). What cannot be read gives None, and never a
//! panic: the player's own files come through here too.

use super::Icon;

/// The picture in the file at `path`; None when it cannot be read.
pub(crate) fn load_icon(path: &std::path::Path) -> Option<Icon> {
    if std::fs::metadata(path).ok()?.len() > 32 << 20 {
        return None;
    }
    read_picture(&std::fs::read(path).ok()?)
}

/// The picture in `bytes` (a PNG's or a JPEG's).
pub(crate) fn read_picture(bytes: &[u8]) -> Option<Icon> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        png(bytes)
    } else if bytes.starts_with(&[0xff, 0xd8]) {
        jpeg(bytes)
    } else {
        None
    }
}

fn sized(w: usize, h: usize) -> Option<()> {
    ((1..=1280).contains(&w) && (1..=1280).contains(&h)).then_some(())
}

fn icon(w: usize, h: usize, bgra: Vec<u8>) -> Icon {
    Icon {
        w: w as u32,
        h: h as u32,
        bgra,
        kept: Default::default(),
    }
}

fn be32(b: &[u8], at: usize) -> Option<usize> {
    let b = b.get(at..at.checked_add(4)?)?;
    Some(u32::from_be_bytes([b[0], b[1], b[2], b[3]]) as usize)
}

fn be16(b: &[u8], at: usize) -> Option<usize> {
    let b = b.get(at..at.checked_add(2)?)?;
    Some(usize::from(u16::from_be_bytes([b[0], b[1]])))
}

fn png(bytes: &[u8]) -> Option<Icon> {
    let mut at = 8;
    let (mut head, mut packed) = (None, Vec::new());
    let (mut palette, mut clear): (&[u8], &[u8]) = (&[], &[]);
    while let Some(len) = be32(bytes, at) {
        let kind = bytes.get(at + 4..at + 8)?;
        let body = bytes.get(at + 8..(at + 8).checked_add(len)?)?;
        match kind {
            b"IHDR" => head = Some(body),
            b"PLTE" => palette = body,
            b"tRNS" => clear = body,
            b"IDAT" => packed.extend_from_slice(body),
            b"IEND" => break,
            _ => {}
        }
        at += 12 + len;
    }
    let head = head?;
    let (w, h) = (be32(head, 0)?, be32(head, 4)?);
    sized(w, h)?;
    let &[depth, colour, _, _, interlaced] = head.get(8..13)? else {
        return None;
    };
    let channels = match colour {
        0 | 3 => 1,
        2 => 3,
        4 => 2,
        6 => 4,
        _ => return None,
    };
    if interlaced != 0 || !matches!(depth, 1 | 2 | 4 | 8 | 16) || depth < 8 && channels > 1 {
        return None;
    }
    let depth = usize::from(depth);
    let (line, back) = ((w * channels * depth).div_ceil(8), (channels * depth).div_ceil(8));
    let whole = (line + 1) * h;
    let mut data = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&packed, whole).ok()?;
    if data.len() < whole {
        return None;
    }
    let mut above = vec![0u8; line];
    let mut out = Vec::with_capacity(w * h * 4);
    for row in data.chunks_exact_mut(line + 1).take(h) {
        let (filter, row) = row.split_first_mut()?;
        for i in 0..line {
            let left = if i >= back { row[i - back] } else { 0 };
            let up = above[i];
            let by = match *filter {
                0 => 0,
                1 => left,
                2 => up,
                3 => ((u16::from(left) + u16::from(up)) / 2) as u8,
                4 => {
                    let corner = if i >= back { above[i - back] } else { 0 };
                    let (a, b, c) = (i32::from(left), i32::from(up), i32::from(corner));
                    let (pa, pb, pc) = ((b - c).abs(), (a - c).abs(), (a + b - 2 * c).abs());
                    if pa <= pb && pa <= pc {
                        left
                    } else if pb <= pc {
                        up
                    } else {
                        corner
                    }
                }
                _ => return None,
            };
            row[i] = row[i].wrapping_add(by);
        }
        above.copy_from_slice(row);
        // A sample's own number, and as 8 bits.
        let raw = |i: usize| match depth {
            8 => usize::from(row[i]),
            16 => usize::from(row[i * 2]) << 8 | usize::from(row[i * 2 + 1]),
            _ => usize::from(row[i * depth / 8]) >> (8 - depth - i * depth % 8) & ((1 << depth) - 1),
        };
        let byte = |i: usize| (raw(i) * 255 / ((1 << depth) - 1)) as u8;
        for x in 0..w {
            let i = x * channels;
            let [r, g, b, a] = match colour {
                3 => {
                    let n = raw(i);
                    let c = palette.get(n * 3..n * 3 + 3)?;
                    [c[0], c[1], c[2], clear.get(n).copied().unwrap_or(255)]
                }
                0 | 4 => {
                    let v = byte(i);
                    let a = if colour == 4 {
                        byte(i + 1)
                    } else {
                        u8::from(be16(clear, 0) != Some(raw(i))) * 255
                    };
                    [v, v, v, a]
                }
                _ => {
                    let a = if colour == 6 {
                        byte(i + 3)
                    } else {
                        let same = |c: usize| be16(clear, c * 2) == Some(raw(i + c));
                        u8::from(!(same(0) && same(1) && same(2))) * 255
                    };
                    [byte(i), byte(i + 1), byte(i + 2), a]
                }
            };
            out.extend_from_slice(&[b, g, r, a]);
        }
    }
    Some(icon(w, h, out))
}

// ----------------------------------------------------------------- JPEG

/// Where a block's numbers go, as they come.
const ZIGZAG: [usize; 64] = [
    0, 1, 8, 16, 9, 2, 3, 10, 17, 24, 32, 25, 18, 11, 4, 5, 12, 19, 26, 33, 40, 48, 41, 34, 27, 20,
    13, 6, 7, 14, 21, 28, 35, 42, 49, 56, 57, 50, 43, 36, 29, 22, 15, 23, 30, 37, 44, 51, 58, 59,
    52, 45, 38, 31, 39, 46, 53, 60, 61, 54, 47, 55, 62, 63,
];

/// A Huffman table: by the length of a code, the first one after those that
/// long, and where its values are.
#[derive(Default, Clone)]
struct Codes {
    ends: [i32; 17],
    from: [i32; 17],
    values: Vec<u8>,
}

impl Codes {
    fn new(counts: &[u8], values: &[u8]) -> Codes {
        let (mut code, mut at) = (0i32, 0i32);
        let mut c = Codes {
            values: values.to_vec(),
            ..Codes::default()
        };
        for len in 1..=16 {
            let n = i32::from(counts[len - 1]);
            c.from[len] = at - code;
            code += n;
            c.ends[len] = code;
            at += n;
            code <<= 1;
        }
        c
    }
}

struct Bits<'a> {
    data: &'a [u8],
    at: usize,
    has: u32,
    n: u32,
}

impl Bits<'_> {
    fn bit(&mut self) -> i32 {
        if self.n == 0 {
            // (Past the end, or at a mark, there are only zeros.)
            let b = self.data.get(self.at).copied().unwrap_or(0);
            if b == 0xff {
                if self.data.get(self.at + 1) == Some(&0) {
                    self.at += 2;
                    self.has = 0xff;
                } else {
                    self.has = 0;
                }
            } else {
                self.at += 1;
                self.has = u32::from(b);
            }
            self.n = 8;
        }
        self.n -= 1;
        (self.has >> self.n & 1) as i32
    }

    fn value(&mut self, codes: &Codes) -> Option<u8> {
        let mut code = 0;
        for len in 1..=16 {
            code = code << 1 | self.bit();
            if code < codes.ends[len] {
                return codes.values.get((codes.from[len] + code) as usize).copied();
            }
        }
        None
    }

    /// A number `n` bits long, as JPEG has them (the lower half negative).
    fn number(&mut self, n: u8) -> i32 {
        let v = (0..n).fold(0, |v, _| v << 1 | self.bit());
        if n > 0 && v < 1 << (n - 1) {
            v - (1 << n) + 1
        } else {
            v
        }
    }

    /// On past the next restart mark.
    fn restart(&mut self) {
        self.n = 0;
        while let Some(two) = self.data.get(self.at..self.at + 2) {
            if two[0] == 0xff && matches!(two[1], 0xd0..=0xd7) {
                self.at += 2;
                return;
            }
            if two[0] == 0xff && two[1] == 0xd9 {
                return;
            }
            self.at += 1;
        }
    }
}

#[derive(Default)]
struct Plane {
    id: u8,
    /// How many blocks of it a unit has across and down.
    h: usize,
    v: usize,
    quant: usize,
    dc: usize,
    ac: usize,
    /// Its width, in samples (whole blocks), and the samples.
    wide: usize,
    px: Vec<u8>,
    last: i32,
}

fn jpeg(bytes: &[u8]) -> Option<Icon> {
    let mut quant = [[1f32; 64]; 4];
    let mut dc: [Codes; 4] = Default::default();
    let mut ac: [Codes; 4] = Default::default();
    let mut planes: Vec<Plane> = Vec::new();
    let (mut w, mut h, mut every, mut plain) = (0, 0, 0, false);
    let mut at = 2;
    let from = loop {
        while bytes.get(at..at + 2)? == [0xff, 0xff] {
            at += 1;
        }
        if bytes[at] != 0xff {
            return None;
        }
        let (mark, len) = (bytes[at + 1], be16(bytes, at + 2)?);
        let body = bytes.get(at + 4..(at + 2).checked_add(len)?)?;
        at += 2 + len;
        match mark {
            0xdb => {
                let mut b = body;
                while let Some((&what, rest)) = b.split_first() {
                    let size = if what >> 4 == 0 { 1 } else { 2 };
                    let table = quant.get_mut(usize::from(what & 15))?;
                    for (i, z) in ZIGZAG.iter().enumerate() {
                        table[*z] = if size == 1 {
                            f32::from(*rest.get(i)?)
                        } else {
                            be16(rest, i * 2)? as f32
                        };
                    }
                    b = rest.get(64 * size..)?;
                }
            }
            0xc4 => {
                let mut b = body;
                while let Some((&what, rest)) = b.split_first() {
                    let counts = rest.get(..16)?;
                    let n: usize = counts.iter().map(|c| usize::from(*c)).sum();
                    let codes = Codes::new(counts, rest.get(16..16 + n)?);
                    let to = if what >> 4 == 0 { &mut dc } else { &mut ac };
                    *to.get_mut(usize::from(what & 15))? = codes;
                    b = &rest[16 + n..];
                }
            }
            0xc0 | 0xc1 => {
                (h, w) = (be16(body, 1)?, be16(body, 3)?);
                sized(w, h)?;
                let n = usize::from(*body.get(5)?);
                if *body.first()? != 8 || !matches!(n, 1 | 3) {
                    return None;
                }
                planes = (0..n)
                    .map(|i| {
                        let c = body.get(6 + i * 3..9 + i * 3)?;
                        let (h, v) = (usize::from(c[1] >> 4), usize::from(c[1] & 15));
                        let fits = |n| (1..=4).contains(&n);
                        (fits(h) && fits(v) && c[2] < 4).then(|| Plane {
                            id: c[0],
                            h,
                            v,
                            quant: usize::from(c[2]),
                            ..Plane::default()
                        })
                    })
                    .collect::<Option<_>>()?;
                if n == 1 {
                    (planes[0].h, planes[0].v) = (1, 1);
                }
            }
            // (Progressive and the rarer ones.)
            0xc2..=0xcf => return None,
            0xdd => every = be16(body, 0)?,
            // Adobe's mark: whether its colours are red, green and blue.
            0xee => plain = body.starts_with(b"Adobe") && body.get(11) == Some(&0),
            0xda => {
                let n = usize::from(*body.first()?);
                if planes.is_empty() || n != planes.len() {
                    return None;
                }
                for i in 0..n {
                    let (id, t) = (*body.get(1 + i * 2)?, *body.get(2 + i * 2)?);
                    let p = planes.iter_mut().find(|p| p.id == id)?;
                    (p.dc, p.ac) = (usize::from(t >> 4 & 3), usize::from(t & 3));
                }
                break at;
            }
            _ => {}
        }
    };
    let (most_h, most_v) = planes
        .iter()
        .fold((1, 1), |(h, v), p| (h.max(p.h), v.max(p.v)));
    let (across, down) = (w.div_ceil(8 * most_h), h.div_ceil(8 * most_v));
    for p in &mut planes {
        p.wide = across * p.h * 8;
        p.px = vec![0; p.wide * down * p.v * 8];
    }
    let mut bits = Bits {
        data: bytes.get(from..)?,
        at: 0,
        has: 0,
        n: 0,
    };
    for unit in 0..across * down {
        if every > 0 && unit > 0 && unit % every == 0 {
            bits.restart();
            planes.iter_mut().for_each(|p| p.last = 0);
        }
        for p in &mut planes {
            for block in 0..p.h * p.v {
                let mut c = [0f32; 64];
                let table = &quant[p.quant];
                let n = bits.value(&dc[p.dc])?.min(15);
                p.last = p.last.wrapping_add(bits.number(n));
                c[0] = p.last as f32 * table[0];
                let mut i = 1;
                while i < 64 {
                    let v = bits.value(&ac[p.ac])?;
                    let (zeros, size) = (usize::from(v >> 4), v & 15);
                    if size == 0 {
                        if zeros < 15 {
                            break;
                        }
                        i += 16;
                        continue;
                    }
                    i += zeros;
                    let z = *ZIGZAG.get(i)?;
                    c[z] = bits.number(size) as f32 * table[z];
                    i += 1;
                }
                let x = (unit % across * p.h + block % p.h) * 8;
                let y = (unit / across * p.v + block / p.h) * 8;
                let wide = p.wide;
                back(&mut c, |i, v| p.px[(y + i / 8) * wide + x + i % 8] = v);
            }
        }
    }
    let full: Vec<Vec<u8>> = planes
        .into_iter()
        .map(|p| widened(p, (w, h), (most_h, most_v)))
        .collect();
    let mut out = Vec::with_capacity(w * h * 4);
    for i in 0..w * h {
        let y = full[0][i];
        let [r, g, b] = match full.get(1..3) {
            Some([b, r]) if plain => [y, b[i], r[i]],
            Some([b, r]) => {
                let (y, b, r) = (f32::from(y), f32::from(b[i]) - 128.0, f32::from(r[i]) - 128.0);
                [y + 1.402 * r, y - 0.344_136 * b - 0.714_136 * r, y + 1.772 * b]
                    .map(|v| (v + 0.5).clamp(0.0, 255.0) as u8)
            }
            _ => [y; 3],
        };
        out.extend_from_slice(&[b, g, r, 255]);
    }
    Some(icon(w, h, out))
}

/// A block's pixels out of its waves (the inverse DCT, along its columns
/// and then its rows).
fn back(c: &mut [f32; 64], mut to: impl FnMut(usize, u8)) {
    static WAVES: std::sync::LazyLock<[[f32; 8]; 8]> = std::sync::LazyLock::new(|| {
        std::array::from_fn(|x| {
            std::array::from_fn(|u| {
                let k = if u == 0 { std::f32::consts::FRAC_1_SQRT_2 } else { 1.0 };
                let a = (2 * x + 1) as f32 * u as f32 * std::f32::consts::PI / 16.0;
                k * a.cos() / 2.0
            })
        })
    });
    let waves = &*WAVES;
    if c[1..].iter().all(|v| *v == 0.0) {
        let v = (c[0] / 8.0 + 128.5).clamp(0.0, 255.0) as u8;
        (0..64).for_each(|i| to(i, v));
        return;
    }
    let mut half = [0f32; 64];
    for u in 0..8 {
        for y in 0..8 {
            half[y * 8 + u] = (0..8).map(|v| waves[y][v] * c[v * 8 + u]).sum();
        }
    }
    for y in 0..8 {
        for x in 0..8 {
            let v: f32 = (0..8).map(|u| waves[x][u] * half[y * 8 + u]).sum();
            to(y * 8 + x, (v + 128.5).clamp(0.0, 255.0) as u8);
        }
    }
}

/// A plane as large as the picture: one with fewer samples is stretched
/// smoothly.
fn widened(p: Plane, (w, h): (usize, usize), (most_h, most_v): (usize, usize)) -> Vec<u8> {
    if (p.h, p.v) == (most_h, most_v) {
        return (0..h)
            .flat_map(|y| &p.px[y * p.wide..y * p.wide + w])
            .copied()
            .collect();
    }
    // The samples that are of the picture, not of what fills its blocks.
    let (sw, sh) = ((w * p.h).div_ceil(most_h), (h * p.v).div_ceil(most_v));
    let along = |n: usize, by: f32, of: usize| -> Vec<(usize, usize, f32)> {
        (0..n)
            .map(|i| {
                let at = ((i as f32 + 0.5) * by - 0.5).clamp(0.0, (of - 1) as f32);
                (at as usize, (at as usize + 1).min(of - 1), at.fract())
            })
            .collect()
    };
    let xs = along(w, p.h as f32 / most_h as f32, sw);
    let ys = along(h, p.v as f32 / most_v as f32, sh);
    let mut out = Vec::with_capacity(w * h);
    for (y0, y1, fy) in ys {
        let (a, b) = (&p.px[y0 * p.wide..], &p.px[y1 * p.wide..]);
        for &(x0, x1, fx) in &xs {
            let mix = |row: &[u8]| f32::from(row[x0]) * (1.0 - fx) + f32::from(row[x1]) * fx;
            out.push((mix(a) * (1.0 - fy) + mix(b) * fy + 0.5) as u8);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(windows)]
    use super::super::gdi;

    /// The map's own tiles and signs are read as Windows reads them.
    #[cfg(windows)]
    #[test]
    fn pictures_are_as_windows_reads_them() {
        let mut seen = [0, 0];
        let tiles = crate::map_page::some_pictures();
        for bytes in tiles {
            let (a, b) = (gdi::read_picture(bytes).unwrap(), read_picture(bytes).unwrap());
            assert_eq!((a.w, a.h), (b.w, b.h));
            let jpeg = bytes[0] == 0xff;
            seen[usize::from(jpeg)] += 1;
            let (mut sum, mut most) = (0u64, 0);
            for (p, q) in a.bgra.chunks_exact(4).zip(b.bgra.chunks_exact(4)) {
                assert!(p[3].abs_diff(q[3]) == 0);
                for i in 0..3 {
                    let d = p[i].abs_diff(q[i]);
                    sum += u64::from(d);
                    most = most.max(if p[3] == 0 { 0 } else { d });
                }
            }
            let mean = sum as f64 / (a.w * a.h * 3) as f64;
            assert!(if jpeg { mean < 1.5 } else { most == 0 }, "{mean} {most} {jpeg}");
        }
        assert!(seen[0] > 5 && seen[1] > 5, "{seen:?}");
    }

    #[test]
    fn broken_pictures_are_none() {
        for bytes in crate::map_page::some_pictures() {
            for cut in [0, 1, 9, 40, bytes.len() / 2] {
                let _ = read_picture(&bytes[..cut.min(bytes.len())]);
            }
            for step in [7, 101] {
                let mut bad = bytes.to_vec();
                (30..bad.len()).step_by(step).for_each(|i| bad[i] ^= 0x35);
                let _ = read_picture(&bad);
            }
        }
        assert!(read_picture(b"GIF89a").is_none());
    }
}
