//! Text recognition with the OCR engine built into Windows.

use std::path::Path;

use windows::Globalization::Language;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapBounds, BitmapDecoder, BitmapPixelFormat, BitmapTransform,
    ColorManagementMode, ExifOrientationMode, SoftwareBitmap,
};
use windows::Media::Ocr::OcrEngine;
use windows::Security::Cryptography::CryptographicBuffer;
use windows::Storage::{FileAccessMode, StorageFile};
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::System::Threading::{
    GetCurrentThread, SetThreadPriority, THREAD_MODE_BACKGROUND_BEGIN,
};
use windows::core::HSTRING;

use lakta_core::engine::{Recognized, TextRecognizer};
use lakta_core::ocr_merge::{Rect, Word};
use lakta_core::tiles::tile_plan;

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

/// A language's name as Windows shows it, in the Windows display language
/// (for example "Arabic (Saudi Arabia)").
pub fn language_name(tag: &str) -> Result<String> {
    com::ensure();
    Ok(Language::CreateLanguage(&HSTRING::from(tag))?
        .DisplayName()?
        .to_string_lossy())
}

/// The largest width or height the OCR engine accepts, in pixels.
pub fn max_image_dimension() -> Result<u32> {
    com::ensure();
    Ok(OcrEngine::MaxImageDimension()?)
}

/// Recognized text from one image.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct OcrOutput {
    /// All recognized lines, joined with newlines.
    pub text: String,
    /// Recognized words, boxes in original image coordinates.
    pub words: Vec<Word>,
    /// The original image width in pixels, before any scaling.
    pub width: u32,
    /// The original image height in pixels, before any scaling.
    pub height: u32,
}

/// Windows OCR as Lakta's `TextRecognizer` port, one engine per language.
pub struct WindowsRecognizer {
    languages: Vec<String>,
    engines: Vec<Ocr>,
}

impl WindowsRecognizer {
    /// Creates engines for `languages`, which must all be installed.
    pub fn new(languages: &[String]) -> Result<Self> {
        let engines = languages
            .iter()
            .map(|language| Ocr::new(language))
            .collect::<Result<Vec<_>>>()?;
        Ok(Self {
            languages: languages.to_vec(),
            engines,
        })
    }
}

impl TextRecognizer for WindowsRecognizer {
    fn languages(&self) -> &[String] {
        &self.languages
    }

    fn recognize(&self, path: &Path, language: &str) -> std::result::Result<Recognized, String> {
        let index = self
            .languages
            .iter()
            .position(|enabled| enabled == language)
            .ok_or_else(|| format!("OCR language {language} is not enabled"))?;
        let output = self.engines[index]
            .recognize_file(path)
            .map_err(|error| error.to_string())?;
        Ok(Recognized {
            width: output.width,
            height: output.height,
            words: output.words,
        })
    }
}

/// A recognizer for an OCR worker thread: call it on the worker's own thread.
///
/// It also lowers that thread's priority (CPU, disk and memory) to
/// "background", so indexing a big backlog never makes the PC feel slow.
/// Windows OCR objects belong to the thread that made them, so each worker
/// builds its own and reuses it for every image.
pub fn background_recognizer(
    languages: &[String],
) -> std::result::Result<WindowsRecognizer, String> {
    // SAFETY: both calls only act on the calling thread.
    unsafe {
        // Best effort: a refusal just means the worker runs at normal priority.
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_MODE_BACKGROUND_BEGIN);
    }
    WindowsRecognizer::new(languages).map_err(|error| error.to_string())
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
    /// Tall or oversized images are read as overlapping tiles (see
    /// `lakta_core::tiles`), so `text` may repeat lines from the overlaps;
    /// the engine's merge removes those duplicates by position. The caller
    /// must not pass cloud-only files: opening one downloads it.
    pub fn recognize_file(&self, path: &Path) -> Result<OcrOutput> {
        com::ensure();
        // StorageFile needs an absolute path with backslashes; turn relative
        // paths and forward slashes into one (GetFullPathNameW).
        let full = std::path::absolute(path)?;
        let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full.as_os_str()))?.join()?;
        let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
        let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;

        let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
        let tiles = tile_plan(width, height, OcrEngine::MaxImageDimension()?);
        let mut output = OcrOutput {
            width,
            height,
            ..OcrOutput::default()
        };
        let mut lines = Vec::new();
        for tile in tiles {
            let bitmap = if (tile.width, tile.height) == (width, height) {
                decoder.GetSoftwareBitmapAsync()?.join()?
            } else {
                let transform = BitmapTransform::new()?;
                transform.SetBounds(BitmapBounds {
                    X: tile.x,
                    Y: tile.y,
                    Width: tile.width,
                    Height: tile.height,
                })?;
                decoder
                    .GetSoftwareBitmapTransformedAsync(
                        BitmapPixelFormat::Bgra8,
                        BitmapAlphaMode::Premultiplied,
                        &transform,
                        ExifOrientationMode::IgnoreExifOrientation,
                        ColorManagementMode::DoNotColorManage,
                    )?
                    .join()?
            };
            self.read_into(&bitmap, tile.x, tile.y, &mut lines, &mut output.words)?;
        }
        output.text = lines.join("\n");
        Ok(output)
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
        let mut output = OcrOutput {
            width,
            height,
            ..OcrOutput::default()
        };
        let mut lines = Vec::new();
        self.read_into(&bitmap, 0, 0, &mut lines, &mut output.words)?;
        output.text = lines.join("\n");
        Ok(output)
    }

    /// Runs OCR on one tile at (`left`, `top`) of the original image, adding
    /// its lines and its words (moved to original coordinates).
    fn read_into(
        &self,
        bitmap: &SoftwareBitmap,
        left: u32,
        top: u32,
        lines: &mut Vec<String>,
        words: &mut Vec<Word>,
    ) -> Result<()> {
        let result = self.engine.RecognizeAsync(bitmap)?.join()?;
        for line in result.Lines()? {
            lines.push(line.Text()?.to_string_lossy());
            for word in line.Words()? {
                let rect = word.BoundingRect()?;
                words.push(Word {
                    text: word.Text()?.to_string_lossy(),
                    rect: Rect {
                        x: rect.X + left as f32,
                        y: rect.Y + top as f32,
                        width: rect.Width,
                        height: rect.Height,
                    },
                });
            }
        }
        Ok(())
    }
}
