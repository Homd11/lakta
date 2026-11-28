//! Text recognition with the OCR engine built into Windows.

use std::path::Path;

use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapInterpolationMode, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode, SoftwareBitmap,
};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::{FileAccessMode, StorageFile};
use windows::System::UserProfile::GlobalizationPreferences;
use windows::core::HSTRING;

use crate::{Error, Result, com};

/// The OCR languages installed on this PC, as BCP-47 tags (e.g. `ar-SA`).
pub fn installed_languages() -> Result<Vec<String>> {
    com::ensure();
    let mut tags = Vec::new();
    for language in OcrEngine::AvailableRecognizerLanguages()? {
        tags.push(language.LanguageTag()?.to_string_lossy());
    }
    Ok(tags)
}

/// The user's Windows languages, in priority order.
pub fn preferred_languages() -> Result<Vec<String>> {
    com::ensure();
    Ok(GlobalizationPreferences::Languages()?
        .into_iter()
        .map(|tag| tag.to_string_lossy())
        .collect())
}

/// The largest width or height the OCR engine accepts, in pixels.
pub fn max_image_dimension() -> Result<u32> {
    com::ensure();
    Ok(OcrEngine::MaxImageDimension()?)
}

/// Recognized text from one image.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct OcrOutput {
    /// All recognized lines, joined with newlines.
    pub text: String,
    /// The original image width in pixels, before any scaling.
    pub width: u32,
    /// The original image height in pixels, before any scaling.
    pub height: u32,
}

/// An OCR engine for one language.
pub struct Ocr {
    engine: OcrEngine,
}

impl Ocr {
    /// Creates an engine for `language_tag`, which must be installed.
    pub fn new(language_tag: &str) -> Result<Self> {
        com::ensure();
        let not_installed = || Error::OcrLanguageNotInstalled(language_tag.to_owned());
        let language =
            Language::CreateLanguage(&HSTRING::from(language_tag)).map_err(|_| not_installed())?;
        if !OcrEngine::IsLanguageSupported(&language)? {
            return Err(not_installed());
        }
        Ok(Self {
            engine: OcrEngine::TryCreateFromLanguage(&language)?,
        })
    }

    /// Reads the text in an image file (PNG, JPEG, BMP).
    ///
    /// Images larger than the engine's maximum are scaled down first. The
    /// caller must not pass cloud-only files: opening one downloads it.
    pub fn recognize_file(&self, path: &Path) -> Result<OcrOutput> {
        com::ensure();
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(path.as_os_str()))?.join()?;
        let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;

        let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
        let max = OcrEngine::MaxImageDimension()?;
        let bitmap = if width > max || height > max {
            let scale = f64::from(max) / f64::from(width.max(height));
            let transform = BitmapTransform::new()?;
            transform.SetScaledWidth(scaled(width, scale))?;
            transform.SetScaledHeight(scaled(height, scale))?;
            transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
            decoder
                .GetSoftwareBitmapTransformedAsync(
                    BitmapPixelFormat::Bgra8,
                    BitmapAlphaMode::Premultiplied,
                    &transform,
                    ExifOrientationMode::IgnoreExifOrientation,
                    ColorManagementMode::DoNotColorManage,
                )?
                .join()?
        } else {
            decoder.GetSoftwareBitmapAsync()?.join()?
        };
        self.recognize(&bitmap, width, height)
    }

    /// Reads the text in raw top-down BGRA8 pixels.
    pub fn recognize_bgra8(&self, width: u32, height: u32, pixels: &[u8]) -> Result<OcrOutput> {
        com::ensure();
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            return Err(Error::InvalidImage(format!(
                "{width}x{height} BGRA8 needs {expected} bytes, got {}",
                pixels.len()
            )));
        }
        let (Ok(w), Ok(h)) = (i32::try_from(width), i32::try_from(height)) else {
            return Err(Error::InvalidImage(format!(
                "{width}x{height} is too large"
            )));
        };
        let buffer = CryptographicBuffer::CreateFromByteArray(pixels)?;
        let bitmap = SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Bgra8, w, h)?;
        self.recognize(&bitmap, width, height)
    }

    /// Runs OCR; `width` and `height` are the original image size.
    fn recognize(&self, bitmap: &SoftwareBitmap, width: u32, height: u32) -> Result<OcrOutput> {
        let result = self.engine.RecognizeAsync(bitmap)?.join()?;
        let mut lines = Vec::new();
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string_lossy());
        }
        Ok(OcrOutput {
            text: lines.join("\n"),
            width,
            height,
        })
    }
}

/// Scales one side, rounding down but never to zero.
fn scaled(side: u32, scale: f64) -> u32 {
    ((f64::from(side) * scale) as u32).max(1)
}
