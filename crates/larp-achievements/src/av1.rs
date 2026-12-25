//! The photos' pictures: single AV1 frames (the picture data of an AVIF
//! file, without the file's box round it), 8 bits, 4:2:0, full range, BT.601.

use std::mem::MaybeUninit;
use std::ptr::NonNull;

use rav1d::include::dav1d::data::Dav1dData;
use rav1d::include::dav1d::dav1d::Dav1dSettings;
use rav1d::include::dav1d::picture::Dav1dPicture;
use rav1d::src::lib::{
    dav1d_close, dav1d_data_create, dav1d_data_unref, dav1d_default_settings, dav1d_get_picture,
    dav1d_open, dav1d_picture_unref, dav1d_send_data,
};

/// The width, the height and the pixels (blue, green, red, 255) of the
/// picture in `bytes`; None when it cannot be read.
pub(crate) fn read(bytes: &[u8]) -> Option<(u32, u32, Vec<u8>)> {
    if bytes.is_empty() {
        return None;
    }
    // SAFETY: the decoder is opened with its own settings, given a copy of
    // the bytes in a buffer it made, and closed; the picture's planes are
    // read while it is held, then it is let go of.
    unsafe {
        let mut settings = MaybeUninit::<Dav1dSettings>::uninit();
        dav1d_default_settings(NonNull::from(&mut settings).cast());
        let mut settings = settings.assume_init();
        // One frame in, one frame out; its four tiles side by side.
        settings.n_threads = 4;
        settings.max_frame_delay = 1;
        settings.frame_size_limit = 1280 * 1280;
        settings.logger = std::mem::zeroed();
        let mut decoder = None;
        if dav1d_open(
            Some(NonNull::from(&mut decoder)),
            Some(NonNull::from(&mut settings)),
        )
        .0 < 0
        {
            return None;
        }
        let mut data: Dav1dData = std::mem::zeroed();
        let to = dav1d_data_create(Some(NonNull::from(&mut data)), bytes.len());
        let mut out = None;
        if !to.is_null() {
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), to, bytes.len());
            let sent = dav1d_send_data(decoder, Some(NonNull::from(&mut data))).0 >= 0;
            let mut picture: Dav1dPicture = std::mem::zeroed();
            if sent && dav1d_get_picture(decoder, Some(NonNull::from(&mut picture))).0 >= 0 {
                out = pixels(&picture);
                dav1d_picture_unref(Some(NonNull::from(&mut picture)));
            }
            dav1d_data_unref(Some(NonNull::from(&mut data)));
        }
        dav1d_close(Some(NonNull::from(&mut decoder)));
        out
    }
}

/// The colours of a decoded picture.
///
/// # Safety
/// `p` is a picture the decoder gave and that is still held.
unsafe fn pixels(p: &Dav1dPicture) -> Option<(u32, u32, Vec<u8>)> {
    const HALVED: u32 = 1; // 4:2:0
    let (w, h) = (p.p.w as usize, p.p.h as usize);
    if p.p.bpc != 8 || p.p.layout != HALVED || w == 0 || h == 0 || w > 1280 || h > 1280 {
        return None;
    }
    let (cw, ch) = (w.div_ceil(2), h.div_ceil(2));
    // SAFETY: a plane has as many rows as told, each `stride` after the last.
    let row = |plane: usize, y: usize, len: usize| unsafe {
        let start = p.data[plane]?.as_ptr().cast::<u8>().cast_const();
        let stride = p.stride[usize::from(plane > 0)];
        Some(std::slice::from_raw_parts(
            start.offset(stride * y as isize),
            len,
        ))
    };
    let mut out = vec![255u8; w * h * 4];
    // A row of a colour's plane between its two nearest rows (3 to 1), times 4.
    let mut mixed = [vec![0i32; cw], vec![0i32; cw]];
    for y in 0..h {
        let near = y / 2;
        let far = if y % 2 == 0 {
            near.saturating_sub(1)
        } else {
            (near + 1).min(ch - 1)
        };
        for (c, line) in mixed.iter_mut().enumerate() {
            let (a, b) = (row(1 + c, near, cw)?, row(1 + c, far, cw)?);
            for ((to, a), b) in line.iter_mut().zip(a).zip(b) {
                *to = 3 * i32::from(*a) + i32::from(*b);
            }
        }
        let light = row(0, y, w)?;
        let to = &mut out[y * w * 4..][..w * 4];
        for (x, (px, l)) in to.as_chunks_mut::<4>().0.iter_mut().zip(light).enumerate() {
            let near = x / 2;
            let far = if x % 2 == 0 {
                near.saturating_sub(1)
            } else {
                (near + 1).min(cw - 1)
            };
            // Times 16, about the middle.
            let u = 3 * mixed[0][near] + mixed[0][far] - 128 * 16;
            let v = 3 * mixed[1][near] + mixed[1][far] - 128 * 16;
            let l = (i32::from(*l) << 16) + (1 << 15);
            // BT.601's 1.402, 0.344136, 0.714136 and 1.772, times 65536 / 16.
            let part = |v: i32| (v >> 16).clamp(0, 255) as u8;
            px[2] = part(l + 5743 * v);
            px[1] = part(l - 1410 * u - 2925 * v);
            px[0] = part(l + 7258 * u);
        }
    }
    Some((w as u32, h as u32, out))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_is_no_picture_is_not_read() {
        assert!(read(&[]).is_none());
        assert!(read(b"\xff\xd8 a JPEG, not a frame").is_none());
        assert!(read(&[0x12, 0, 0x0a, 0x0a, 0x19, 0x26]).is_none());
        // Cut short: none, or a picture of its own size, and no panic.
        let whole = crate::map_page::blob(crate::map_page::Blob::Photo(0));
        let (w, h, bgra) = read(whole).expect("a photo");
        assert_eq!(bgra.len(), (w * h * 4) as usize);
        for n in [1, 20, whole.len() / 2, whole.len() - 1] {
            if let Some((a, b, _)) = read(&whole[..n]) {
                assert_eq!((a, b), (w, h));
            }
        }
    }
}
