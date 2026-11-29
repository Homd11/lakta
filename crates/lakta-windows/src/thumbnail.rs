//! Small JPEG copies of screenshots, for the result list.

use std::path::Path;

use windows::Foundation::PropertyValue;
use windows::Graphics::Imaging::{
    BitmapAlphaMode, BitmapDecoder, BitmapEncoder, BitmapInterpolationMode, BitmapPixelFormat,
    BitmapPropertySet, BitmapTransform, BitmapTypedValue, ColorManagementMode, ExifOrientationMode,
};
use windows::Storage::Streams::{DataReader, InMemoryRandomAccessStream};
use windows::Storage::{FileAccessMode, StorageFile};
use windows::core::{HSTRING, Interface};

use crate::{Result, com};

/// The longest side of a thumbnail, in pixels.
const MAX_SIDE: u32 = 400;

/// Writes a JPEG thumbnail of the image `source` to `dest`: scaled to fit
/// within 400 x 400, keeping the shape and never enlarging.
///
/// The file appears all at once (written next to `dest`, then renamed), so a
/// reader never sees half a thumbnail. Like OCR, it must not be given
/// cloud-only files: opening one downloads it.
pub fn write(source: &Path, dest: &Path) -> Result<()> {
    com::ensure();
    let full = std::path::absolute(source)?;
    let file = StorageFile::GetFileFromPathAsync(&HSTRING::from(full.as_os_str()))?.join()?;
    let stream = file.OpenAsync(FileAccessMode::Read)?.join()?;
    let decoder = BitmapDecoder::CreateAsync(&stream)?.join()?;

    let (width, height) = (decoder.PixelWidth()?, decoder.PixelHeight()?);
    let scale = (f64::from(MAX_SIDE) / f64::from(width.max(height))).min(1.0);
    let scaled = |side: u32| ((f64::from(side) * scale).round() as u32).max(1);
    let transform = BitmapTransform::new()?;
    transform.SetScaledWidth(scaled(width))?;
    transform.SetScaledHeight(scaled(height))?;
    transform.SetInterpolationMode(BitmapInterpolationMode::Fant)?;
    // JPEG has no transparency: drop the alpha channel.
    let bitmap = decoder
        .GetSoftwareBitmapTransformedAsync(
            BitmapPixelFormat::Bgra8,
            BitmapAlphaMode::Ignore,
            &transform,
            ExifOrientationMode::IgnoreExifOrientation,
            ColorManagementMode::DoNotColorManage,
        )?
        .join()?;

    let quality = BitmapPropertySet::new()?;
    quality.Insert(
        &HSTRING::from("ImageQuality"),
        &BitmapTypedValue::Create(
            &PropertyValue::CreateSingle(0.85)?.cast::<windows::core::IInspectable>()?,
            windows::Foundation::PropertyType::Single,
        )?,
    )?;
    let memory = InMemoryRandomAccessStream::new()?;
    let encoder = BitmapEncoder::CreateWithEncodingOptionsAsync(
        BitmapEncoder::JpegEncoderId()?,
        &memory,
        &quality,
    )?
    .join()?;
    encoder.SetSoftwareBitmap(&bitmap)?;
    encoder.FlushAsync()?.join()?;

    let size = memory.Size()? as u32;
    let reader = DataReader::CreateDataReader(&memory.GetInputStreamAt(0)?)?;
    reader.LoadAsync(size)?.join()?;
    let mut bytes = vec![0u8; size as usize];
    reader.ReadBytes(&mut bytes)?;

    let mut temp_name = dest.as_os_str().to_owned();
    temp_name.push(".tmp");
    let temp = std::path::PathBuf::from(temp_name);
    std::fs::write(&temp, &bytes)?;
    if let Err(error) = std::fs::rename(&temp, dest) {
        let _ = std::fs::remove_file(&temp);
        return Err(error.into());
    }
    Ok(())
}
