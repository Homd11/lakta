//! Copying a picture or text to the clipboard.

use std::path::Path;
use std::time::Duration;

use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::Win32::Foundation::{GlobalFree, HANDLE};
use windows::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, OpenClipboard, RegisterClipboardFormatW, SetClipboardData,
};
use windows::Win32::System::Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock};
use windows::Win32::System::Ole::{CF_DIB, CF_UNICODETEXT};
use windows::core::{HSTRING, w};

use crate::{Error, Result, com};

/// Size of a `BITMAPINFOHEADER`.
const HEADER_LEN: usize = 40;
/// Another app may hold the clipboard for a moment: try this often, this far
/// apart, before giving up with [`Error::ClipboardBusy`].
const OPEN_TRIES: u32 = 10;
const OPEN_WAIT: Duration = Duration::from_millis(20);
const PNG_SIGNATURE: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A];

/// A packed DIB (the payload of `CF_DIB`) for top-down BGRA pixels: a 40-byte
/// `BITMAPINFOHEADER`, then the rows bottom-up, as `BI_RGB` 32-bit requires.
fn dib(width: u32, height: u32, top_down_bgra: &[u8]) -> Vec<u8> {
    let stride = width as usize * 4;
    let mut out = Vec::with_capacity(HEADER_LEN + top_down_bgra.len());
    out.extend_from_slice(&(HEADER_LEN as u32).to_le_bytes());
    out.extend_from_slice(&(width as i32).to_le_bytes());
    out.extend_from_slice(&(height as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes()); // planes
    out.extend_from_slice(&32u16.to_le_bytes()); // bit count
    out.extend_from_slice(&0u32.to_le_bytes()); // BI_RGB
    out.extend_from_slice(&(top_down_bgra.len() as u32).to_le_bytes());
    out.extend_from_slice(&[0u8; 16]); // resolution and palette: unused
    for row in top_down_bgra.chunks_exact(stride).rev() {
        out.extend_from_slice(row);
    }
    out
}

/// Puts the picture in the file on the clipboard, as both `CF_DIB` and the
/// registered `"PNG"` format: Discord and WhatsApp paste from the latter, and
/// Paint and older apps from the former.
///
/// Like thumbnails, this must not be given cloud-only files.
pub fn set_image(path: &Path) -> Result<()> {
    if !path.is_file() {
        return Err(Error::Missing(path.to_owned()));
    }
    com::ensure();
    let full = std::path::absolute(path)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full.as_os_str()))?.join()?;
    let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;
    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let pixels = decoder
        .GetPixelDataTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Straight,
            &BitmapTransform::new()?,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?
        .DetachPixelData()?;

    let bytes = std::fs::read(&full)?;
    let png = if bytes.starts_with(&PNG_SIGNATURE) {
        bytes
    } else {
        encode_png(width, height, &pixels)?
    };

    let clipboard = Clipboard::open()?;
    clipboard.set(CF_DIB.0.into(), &dib(width, height, &pixels))?;
    // SAFETY: a plain string registration.
    let png_format = unsafe { RegisterClipboardFormatW(w!("PNG")) };
    clipboard.set(png_format, &png)
}

/// Puts `text` on the clipboard as Unicode text.
pub fn set_text(text: &str) -> Result<()> {
    let mut wide: Vec<u8> = text
        .encode_utf16()
        .chain(std::iter::once(0))
        .flat_map(u16::to_le_bytes)
        .collect();
    wide.shrink_to_fit();
    Clipboard::open()?.set(CF_UNICODETEXT.0.into(), &wide)
}

fn encode_png(width: u32, height: u32, bgra: &[u8]) -> Result<Vec<u8>> {
    let memory = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateAsync(BitmapEncoder::PngEncoderId()?, &memory)?.join()?;
    encoder.SetPixelData(
        BitmapPixelFormat::Bgra8,
        BitmapAlphaMode::Straight,
        width,
        height,
        96.0,
        96.0,
        bgra,
    )?;
    encoder.FlushAsync()?.join()?;
    let size = memory.Size()? as u32;
    let reader = DataReader::CreateDataReader(&memory.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut out = vec![0u8; size as usize];
    reader.ReadBytes(&mut out)?;
    Ok(out)
}

/// The clipboard, open and emptied; closed again on drop.
struct Clipboard;

impl Clipboard {
    fn open() -> Result<Self> {
        for attempt in 0..OPEN_TRIES {
            // SAFETY: no window owns it; the clipboard is closed in `drop`.
            if unsafe { OpenClipboard(None) }.is_ok() {
                let clipboard = Self;
                // SAFETY: the clipboard is open on this thread.
                unsafe { EmptyClipboard() }?;
                return Ok(clipboard);
            }
            if attempt + 1 < OPEN_TRIES {
                std::thread::sleep(OPEN_WAIT);
            }
        }
        Err(Error::ClipboardBusy)
    }

    /// Hands `bytes` to the clipboard as `format`. Windows owns the memory
    /// once it accepts it.
    fn set(&self, format: u32, bytes: &[u8]) -> Result<()> {
        // SAFETY: the block is allocated, filled while locked, and either
        // given to the clipboard or freed; it is never used afterwards.
        unsafe {
            let memory = GlobalAlloc(GMEM_MOVEABLE, bytes.len())?;
            let target = GlobalLock(memory);
            if target.is_null() {
                let _ = GlobalFree(Some(memory));
                return Err(windows::core::Error::from_thread().into());
            }
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), target.cast::<u8>(), bytes.len());
            let _ = GlobalUnlock(memory);
            if let Err(error) = SetClipboardData(format, Some(HANDLE(memory.0))) {
                let _ = GlobalFree(Some(memory));
                return Err(error.into());
            }
        }
        Ok(())
    }
}

impl Drop for Clipboard {
    fn drop(&mut self) {
        // SAFETY: opened in `open` on this thread.
        let _ = unsafe { CloseClipboard() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn field_u32(bytes: &[u8], at: usize) -> u32 {
        u32::from_le_bytes([bytes[at], bytes[at + 1], bytes[at + 2], bytes[at + 3]])
    }

    #[test]
    fn a_one_pixel_image_has_a_32_bit_header_and_its_pixel() {
        let out = dib(1, 1, &[10, 20, 30, 255]);

        assert_eq!(out.len(), HEADER_LEN + 4);
        assert_eq!(field_u32(&out, 0), 40, "biSize");
        assert_eq!(field_u32(&out, 4), 1, "biWidth");
        assert_eq!(
            field_u32(&out, 8) as i32,
            1,
            "biHeight, positive: bottom-up"
        );
        assert_eq!(&out[12..14], &1u16.to_le_bytes(), "biPlanes");
        assert_eq!(&out[14..16], &32u16.to_le_bytes(), "biBitCount");
        assert_eq!(field_u32(&out, 16), 0, "biCompression is BI_RGB");
        assert_eq!(field_u32(&out, 20), 4, "biSizeImage");
        assert_eq!(&out[HEADER_LEN..], &[10, 20, 30, 255]);
    }

    #[test]
    fn rows_are_written_bottom_up() {
        // 3 x 2: the top row is all 1s, the bottom row all 2s.
        let mut pixels = Vec::new();
        pixels.extend([1u8; 12]);
        pixels.extend([2u8; 12]);

        let out = dib(3, 2, &pixels);

        assert_eq!(field_u32(&out, 4), 3);
        assert_eq!(field_u32(&out, 8) as i32, 2);
        assert_eq!(field_u32(&out, 20), 24, "stride 12 x 2 rows");
        assert_eq!(
            &out[HEADER_LEN..HEADER_LEN + 12],
            &[2u8; 12],
            "bottom first"
        );
        assert_eq!(&out[HEADER_LEN + 12..], &[1u8; 12]);
    }
}
