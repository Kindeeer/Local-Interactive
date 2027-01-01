//! What [`super::Canvas`] draws on in Windows: a picture of GDI's, its text
//! with GDI, and pictures read with GDI+.

use std::ffi::c_void;
use std::sync::{Mutex, PoisonError};

use windows_sys::Win32::Foundation::SIZE;
use windows_sys::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    DIB_RGB_COLORS, DeleteDC, DeleteObject, GdiFlush, GetTextExtentPoint32W, GetTextFaceW,
    OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor, TRANSPARENT, TextOutW,
};

use super::{Font, Icon, Rgb};

/// Whether Windows has the typeface `name` (it names another when asked for
/// one it lacks).
pub(super) fn installed(name: &str) -> bool {
    let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
    let mut got = [0u16; 64];
    // SAFETY: a DC and a font made here, the font selected out and both
    // released before returning; the face is written into `got`.
    let n = unsafe {
        let dc = CreateCompatibleDC(std::ptr::null_mut());
        if dc.is_null() {
            return false;
        }
        let font = CreateFontW(
            -16,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            u32::from(OUT_DEFAULT_PRECIS),
            u32::from(CLIP_DEFAULT_PRECIS),
            u32::from(ANTIALIASED_QUALITY),
            u32::from(DEFAULT_PITCH),
            wide.as_ptr(),
        );
        let old = SelectObject(dc, font);
        let n = GetTextFaceW(dc, got.len() as i32, got.as_mut_ptr());
        SelectObject(dc, old);
        DeleteObject(font);
        DeleteDC(dc);
        n
    };
    let got = String::from_utf16_lossy(&got[..usize::try_from(n).unwrap_or(0).min(got.len())]);
    got.trim_end_matches('\0').eq_ignore_ascii_case(name)
}

/// The GDI fonts made so far, kept for every canvas of the process until it
/// ends (a font can be selected into several DCs at once, on any thread):
/// each is made once, not for every picture. By `Font`; the handles as
/// numbers.
static KEPT_FONTS: std::sync::LazyLock<Mutex<std::collections::HashMap<Font, usize>>> =
    std::sync::LazyLock::new(Default::default);
/// So many fonts are kept at most (a few sizes for each output's height);
/// past them a canvas makes its own and deletes them with itself.
const MOST_KEPT_FONTS: usize = 256;

/// A GDI font of `f`; null where it could not be made.
fn make_font(f: Font) -> *mut c_void {
    let name: Vec<u16> = f.0.encode_utf16().chain([0]).collect();
    // SAFETY: a font made from a terminated name; whoever keeps it deletes
    // it (or keeps it for the process).
    unsafe {
        CreateFontW(
            -(f.1 as i32),
            0,
            0,
            0,
            f.2,
            0,
            0,
            0,
            u32::from(DEFAULT_CHARSET),
            u32::from(OUT_DEFAULT_PRECIS),
            u32::from(CLIP_DEFAULT_PRECIS),
            u32::from(ANTIALIASED_QUALITY),
            u32::from(DEFAULT_PITCH),
            name.as_ptr(),
        )
    }
}

/// A picture GDI draws on: a DIB section in a memory DC.
pub(super) struct Surface {
    dc: *mut c_void,
    bitmap: *mut c_void,
    old: *mut c_void,
    bits: *mut u8,
    w: u32,
    h: u32,
    /// The fonts of its own (past those kept for the process), deleted on
    /// drop.
    fonts: Vec<(Font, *mut c_void)>,
    /// The DC's font before one of ours was selected into it.
    old_font: *mut c_void,
}

impl Surface {
    pub(super) fn new(w: u32, h: u32) -> Option<Surface> {
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w as i32,
                // Rows top to bottom.
                biHeight: -(h as i32),
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [unsafe { std::mem::zeroed() }],
        };
        // SAFETY: a memory DC and a DIB section of it, both released on drop.
        unsafe {
            let dc = CreateCompatibleDC(std::ptr::null_mut());
            if dc.is_null() {
                return None;
            }
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap);
            SetBkMode(dc, TRANSPARENT as i32);
            Some(Surface {
                dc,
                bitmap,
                old,
                bits: bits.cast(),
                w,
                h,
                fonts: Vec::new(),
                old_font: std::ptr::null_mut(),
            })
        }
    }

    /// The pixels, BGRA, GDI's drawing so far finished first.
    pub(super) fn px(&mut self) -> &mut [u8] {
        // SAFETY: the DIB section's pixels, ours while the canvas lives.
        unsafe {
            GdiFlush();
            std::slice::from_raw_parts_mut(self.bits, (self.w * self.h * 4) as usize)
        }
    }

    /// The pixels, 0x00RRGGBB each, row by row.
    pub(super) fn words(&mut self) -> &mut [u32] {
        self.px();
        // SAFETY: the same pixels: 32 bits each, on a boundary of 4 bytes
        // (a DIB section's are), ours while the canvas lives.
        unsafe { std::slice::from_raw_parts_mut(self.bits.cast(), (self.w * self.h) as usize) }
    }

    /// `f`'s GDI font: one kept for the whole process (made once), or,
    /// past so many of those, one of this canvas's own (deleted on drop).
    fn font(&mut self, f: Font) -> *mut c_void {
        if let Some((_, h)) = self.fonts.iter().find(|(k, _)| *k == f) {
            return *h;
        }
        let mut kept = KEPT_FONTS.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(&h) = kept.get(&f) {
            return h as *mut c_void;
        }
        let h = make_font(f);
        if h.is_null() || kept.len() >= MOST_KEPT_FONTS {
            drop(kept);
            self.fonts.push((f, h));
        } else {
            kept.insert(f, h as usize);
        }
        h
    }

    /// Selects the font `h` (from `font`) into the DC.
    fn select_font(&mut self, h: *mut c_void) {
        // SAFETY: the canvas's own DC, and a font that outlives it (kept
        // for the process, or deleted with the canvas).
        let was = unsafe { SelectObject(self.dc, h) };
        if self.old_font.is_null() {
            self.old_font = was;
        }
    }

    /// `text`'s width in `f`.
    pub(super) fn width(&mut self, text: &str, f: Font) -> f32 {
        let h = self.font(f);
        let wide: Vec<u16> = text.encode_utf16().collect();
        let mut size = SIZE { cx: 0, cy: 0 };
        self.select_font(h);
        // SAFETY: the DC, its font and the text's units.
        unsafe {
            GetTextExtentPoint32W(self.dc, wide.as_ptr(), wide.len() as i32, &mut size);
        }
        size.cx as f32
    }

    /// `text` with its top at `top`, smoothed against what is drawn under it.
    pub(super) fn text(&mut self, x: f32, top: f32, text: &str, f: Font, [r, g, b]: Rgb) {
        let h = self.font(f);
        let wide: Vec<u16> = text.encode_utf16().collect();
        self.px();
        self.select_font(h);
        // SAFETY: the DC, its font and the text's units.
        unsafe {
            SetTextColor(
                self.dc,
                u32::from(r) | u32::from(g) << 8 | u32::from(b) << 16,
            );
            TextOutW(
                self.dc,
                x.round() as i32,
                top.round() as i32,
                wide.as_ptr(),
                wide.len() as i32,
            );
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: the objects made in `new` and `font`, released once (the
        // fonts kept for the process are selected out, not deleted).
        unsafe {
            SelectObject(self.dc, self.old);
            if !self.old_font.is_null() {
                SelectObject(self.dc, self.old_font);
            }
            for (_, h) in &self.fonts {
                DeleteObject(*h);
            }
            DeleteObject(self.bitmap);
            DeleteDC(self.dc);
        }
    }
}

/// The picture in the file at `path` (PNG, JPEG, BMP or GIF, read with
/// GDI+); None when it cannot be read.
pub(crate) fn load_icon(path: &std::path::Path) -> Option<Icon> {
    use std::os::windows::ffi::OsStrExt;

    use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateBitmapFromFile, Ok};
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    // SAFETY: a bitmap made from a terminated name.
    bitmap(|bitmap| unsafe { GdipCreateBitmapFromFile(name.as_ptr(), bitmap) == Ok })
}

/// The picture in `bytes` (a PNG's or a JPEG's), as [`load_icon`] reads a
/// file.
pub(crate) fn read_picture(bytes: &[u8]) -> Option<Icon> {
    use windows_sys::Win32::Graphics::GdiPlus::{GdipCreateBitmapFromStream, Ok};
    use windows_sys::Win32::UI::Shell::SHCreateMemStream;
    /// The first functions of every COM object, the stream's too.
    #[repr(C)]
    struct Unknown {
        query: usize,
        add: usize,
        release: unsafe extern "system" fn(*mut c_void) -> u32,
    }
    // SAFETY: a stream over a copy of the bytes, released once the bitmap
    // was read and disposed of (`bitmap` does both before it returns).
    unsafe {
        let stream = SHCreateMemStream(bytes.as_ptr(), bytes.len() as u32);
        if stream.is_null() {
            return None;
        }
        let read = bitmap(|bitmap| GdipCreateBitmapFromStream(stream, bitmap) == Ok);
        let functions = *stream.cast::<*const Unknown>();
        ((*functions).release)(stream);
        read
    }
}

/// Whether GDI+ is there to be used.
fn gdi_plus() -> bool {
    use windows_sys::Win32::Graphics::GdiPlus::{GdiplusStartup, GdiplusStartupInput, Ok};
    static STARTED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *STARTED.get_or_init(|| {
        let mut token = 0usize;
        let input = GdiplusStartupInput {
            GdiplusVersion: 1,
            DebugEventCallback: 0,
            SuppressBackgroundThread: 0,
            SuppressExternalCodecs: 0,
        };
        // SAFETY: plain out-parameters; GDI+ stays started for the process.
        unsafe { GdiplusStartup(&mut token, &input, std::ptr::null_mut()) == Ok }
    })
}

/// Writes the pixels `bgra` of a picture `w` by `h` to `path` as a JPEG;
/// whether it did.
pub(crate) fn write_jpeg(path: &std::path::Path, (w, h): (u32, u32), bgra: &[u8]) -> bool {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Graphics::GdiPlus::{
        EncoderParameter, EncoderParameters, GdipCreateBitmapFromScan0, GdipDisposeImage,
        GdipSaveImageToFile, GpBitmap, Ok,
    };
    use windows_sys::core::GUID;
    const PIXEL_FORMAT_32BPP_RGB: i32 = 0x0002_2009;
    const JPEG: GUID = GUID::from_u128(0x557cf401_1a04_11d3_9a73_0000f81ef32e);
    const QUALITY: GUID = GUID::from_u128(0x1d5be4b5_fa4a_452d_9cdd_5db35105e7eb);
    /// A number of 32 bits (`EncoderParameterValueTypeLong`).
    const LONG: u32 = 4;
    if w == 0 || h == 0 || bgra.len() != (w * h * 4) as usize || !gdi_plus() {
        return false;
    }
    let name: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    let mut quality = 86u32;
    let how = EncoderParameters {
        Count: 1,
        Parameter: [EncoderParameter {
            Guid: QUALITY,
            NumberOfValues: 1,
            Type: LONG,
            Value: (&raw mut quality).cast(),
        }],
    };
    let (wide, high, row) = (w as i32, h as i32, w as i32 * 4);
    // SAFETY: the bitmap reads the pixels, `h` rows of `row` bytes, only until
    // it is disposed of; the name ends in a zero, the quality is one number.
    unsafe {
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        let format = PIXEL_FORMAT_32BPP_RGB;
        if GdipCreateBitmapFromScan0(wide, high, row, format, bgra.as_ptr(), &mut bitmap) != Ok {
            return false;
        }
        let done = GdipSaveImageToFile(bitmap.cast(), name.as_ptr(), &JPEG, &how) == Ok;
        GdipDisposeImage(bitmap.cast());
        done
    }
}

/// The pixels of the bitmap that `make` makes with GDI+.
fn bitmap(
    make: impl FnOnce(*mut *mut windows_sys::Win32::Graphics::GdiPlus::GpBitmap) -> bool,
) -> Option<Icon> {
    use windows_sys::Win32::Graphics::GdiPlus::{
        BitmapData, GdipBitmapLockBits, GdipBitmapUnlockBits, GdipDisposeImage, GdipGetImageHeight,
        GdipGetImageWidth, GpBitmap, ImageLockModeRead, Ok, Rect,
    };
    const PIXEL_FORMAT_32BPP_ARGB: i32 = 0x0026_200A;
    if !gdi_plus() {
        return None;
    }
    // SAFETY: the bitmap made, its bits read while locked, then disposed of.
    unsafe {
        let mut bitmap: *mut GpBitmap = std::ptr::null_mut();
        if !make(&mut bitmap) || bitmap.is_null() {
            return None;
        }
        let (mut w, mut h) = (0u32, 0u32);
        GdipGetImageWidth(bitmap.cast(), &mut w);
        GdipGetImageHeight(bitmap.cast(), &mut h);
        let mut icon = None;
        if (1..=1280).contains(&w) && (1..=1280).contains(&h) {
            let rect = Rect {
                X: 0,
                Y: 0,
                Width: w as i32,
                Height: h as i32,
            };
            let mut data = BitmapData::default();
            if GdipBitmapLockBits(
                bitmap,
                &rect,
                ImageLockModeRead as u32,
                PIXEL_FORMAT_32BPP_ARGB,
                &mut data,
            ) == Ok
            {
                let mut bgra = Vec::with_capacity((w * h * 4) as usize);
                for y in 0..h as isize {
                    let row = data.Scan0.cast::<u8>().offset(y * data.Stride as isize);
                    bgra.extend_from_slice(std::slice::from_raw_parts(row, (w * 4) as usize));
                }
                GdipBitmapUnlockBits(bitmap, &mut data);
                icon = Some(Icon {
                    w,
                    h,
                    bgra,
                    kept: Default::default(),
                });
            }
        }
        GdipDisposeImage(bitmap.cast());
        icon
    }
}
