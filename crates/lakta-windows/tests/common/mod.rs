//! Test helpers: render text into pixels with GDI, and write BMP files.
//!
//! Fixture images are generated here so the repo never needs real
//! screenshots.
#![allow(dead_code, clippy::expect_used)]

use std::path::Path;

use windows::Win32::Foundation::{COLORREF, RECT};
use windows::Win32::Graphics::Gdi::{
    ANTIALIASED_QUALITY, BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CLIP_DEFAULT_PRECIS,
    CreateCompatibleDC, CreateDIBSection, CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS,
    DT_NOPREFIX, DT_RIGHT, DT_RTLREADING, DT_SINGLELINE, DeleteDC, DeleteObject, DrawTextW,
    FW_NORMAL, GdiFlush, HGDIOBJ, OUT_DEFAULT_PRECIS, PatBlt, SelectObject, SetBkMode,
    SetTextColor, TRANSPARENT, WHITENESS,
};
use windows::core::w;

/// An image of black text on white, as top-down BGRA8 pixels.
pub struct Rendered {
    pub width: u32,
    pub height: u32,
    pub pixels: Vec<u8>,
}

/// One line of text to render, `top` pixels from the top of the image.
pub struct Line<'a> {
    pub text: &'a str,
    pub top: i32,
    pub rtl: bool,
}

/// Renders one line of `text` at `font_px` pixels high, near the top.
pub fn render_text(text: &str, width: u32, height: u32, font_px: i32, rtl: bool) -> Rendered {
    render_lines(&[Line { text, top: 40, rtl }], width, height, font_px)
}

/// Renders several lines of text at `font_px` pixels high.
pub fn render_lines(lines: &[Line<'_>], width: u32, height: u32, font_px: i32) -> Rendered {
    unsafe {
        let dc = CreateCompatibleDC(None);
        let mut info = BITMAPINFO::default();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width as i32;
        info.bmiHeader.biHeight = -(height as i32);
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        info.bmiHeader.biCompression = BI_RGB.0;

        let mut bits = std::ptr::null_mut();
        let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)
            .expect("create DIB section");
        let old_bitmap = SelectObject(dc, HGDIOBJ(bitmap.0));
        let _ = PatBlt(dc, 0, 0, width as i32, height as i32, WHITENESS);

        let font = CreateFontW(
            font_px,
            0,
            0,
            0,
            FW_NORMAL.0 as i32,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            ANTIALIASED_QUALITY,
            0,
            w!("Segoe UI"),
        );
        let old_font = SelectObject(dc, HGDIOBJ(font.0));
        SetTextColor(dc, COLORREF(0));
        SetBkMode(dc, TRANSPARENT);

        for line in lines {
            let mut wide: Vec<u16> = line.text.encode_utf16().collect();
            let mut rect = RECT {
                left: 40,
                top: line.top,
                right: width as i32 - 40,
                bottom: height as i32,
            };
            let mut format = DT_SINGLELINE | DT_NOPREFIX;
            if line.rtl {
                format |= DT_RTLREADING | DT_RIGHT;
            }
            DrawTextW(dc, &mut wide, &mut rect, format);
        }
        let _ = GdiFlush();

        let len = (width * height * 4) as usize;
        let mut pixels = std::slice::from_raw_parts(bits as *const u8, len).to_vec();
        for alpha in pixels.iter_mut().skip(3).step_by(4) {
            *alpha = 255;
        }

        SelectObject(dc, old_font);
        SelectObject(dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(font.0));
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(dc);

        Rendered {
            width,
            height,
            pixels,
        }
    }
}

/// Writes `image` as a 32-bit top-down BMP file.
pub fn write_bmp(image: &Rendered, path: &Path) {
    let pixel_bytes = image.pixels.len() as u32;
    let mut out = Vec::with_capacity(54 + image.pixels.len());
    // BITMAPFILEHEADER
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(54 + pixel_bytes).to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&54u32.to_le_bytes());
    // BITMAPINFOHEADER
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(image.width as i32).to_le_bytes());
    out.extend_from_slice(&(-(image.height as i32)).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&32u16.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&pixel_bytes.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&2835i32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&image.pixels);
    std::fs::write(path, out).expect("write BMP");
}

/// A fresh empty folder for one test, under the system temp folder. It is
/// deleted when the guard is dropped, so tests don't fill the disk with
/// bitmaps. Derefs to `Path`, so `dir.join(..)` works as usual.
pub struct TempDir(std::path::PathBuf);

impl std::ops::Deref for TempDir {
    type Target = std::path::Path;

    fn deref(&self) -> &std::path::Path {
        &self.0
    }
}

impl AsRef<std::path::Path> for TempDir {
    fn as_ref(&self) -> &std::path::Path {
        &self.0
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        // Best effort: a file still open on Windows can block the delete.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

pub fn temp_dir(name: &str) -> TempDir {
    let dir = std::env::temp_dir().join(format!("lakta-test-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("create temp dir");
    TempDir(dir)
}
