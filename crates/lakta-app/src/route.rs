//! Which picture a `lakta` protocol request asks for.
//!
//! The URL only ever carries an id. The file behind it comes from the index
//! (`Searcher::screenshot`), never from the URL, so a request can't name a
//! path.

/// What a request asks for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    /// A small cached copy of screenshot `id`.
    Thumb(i64),
    /// The full image of screenshot `id`.
    Image(i64),
}

/// Reads a request path such as `/thumb/42`. Anything else is `None`, which
/// the protocol answers with 404.
pub fn parse(path: &str) -> Option<Route> {
    let mut parts = path.strip_prefix('/')?.split('/');
    let (kind, id) = (parts.next()?, parts.next()?);
    if parts.next().is_some() || id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    let id = id.parse().ok()?;
    match kind {
        "thumb" => Some(Route::Thumb(id)),
        "image" => Some(Route::Image(id)),
        _ => None,
    }
}

/// The cached thumbnail's file name for screenshot `id` as it was when read
/// (`modified`, Unix milliseconds). Naming it by both means a changed file,
/// or a new file that got a deleted screenshot's id, never shows an old
/// picture: it simply has no thumbnail yet.
pub fn thumbnail_name(id: i64, modified: i64) -> String {
    format!("{id}-{modified}.jpg")
}

/// The screenshot id and file version a thumbnail was made for, read back
/// from its name, or `None` for a file that isn't one of ours.
pub fn thumbnail_owner(file_name: &str) -> Option<(i64, i64)> {
    let (id, modified) = file_name.strip_suffix(".jpg")?.split_once('-')?;
    let digits = |text: &str| !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    if !digits(id) || !digits(modified) {
        return None;
    }
    Some((id.parse().ok()?, modified.parse().ok()?))
}

/// The `Content-Type` for an image file, from its extension.
pub fn content_type(path: &std::path::Path) -> &'static str {
    let extension = path
        .extension()
        .map(|extension| extension.to_ascii_lowercase());
    match extension.as_ref().and_then(|extension| extension.to_str()) {
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("bmp") => "image/bmp",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("tif" | "tiff") => "image/tiff",
        _ => "application/octet-stream",
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    #[test]
    fn thumb_and_image_urls_carry_an_id() {
        assert_eq!(parse("/thumb/42"), Some(Route::Thumb(42)));
        assert_eq!(parse("/image/7"), Some(Route::Image(7)));
    }

    #[test]
    fn anything_else_is_not_a_route() {
        for path in [
            "",
            "/",
            "/thumb",
            "/thumb/",
            "/thumb/abc",
            "/thumb/-1",
            "/thumb/+1",
            "/thumb/1.jpg",
            "/thumb/1/extra",
            "/thumb//1",
            "/other/1",
            "thumb/1",
            "/THUMB/1",
            "/image/99999999999999999999",
        ] {
            assert_eq!(parse(path), None, "{path:?}");
        }
    }

    #[test]
    fn a_path_in_the_url_is_never_a_route() {
        for path in [
            "/image/..%5C..%5Cwindows%5Cwin.ini",
            "/image/../../Windows/win.ini",
            "/image/C:\\Windows\\win.ini",
            "/image/C%3A%5CWindows",
            "/thumb/1/../2",
        ] {
            assert_eq!(parse(path), None, "{path:?}");
        }
    }

    #[test]
    fn a_thumbnail_is_named_by_its_screenshot_and_that_file_version() {
        assert_eq!(
            thumbnail_name(42, 1_700_000_000_123),
            "42-1700000000123.jpg"
        );
    }

    #[test]
    fn a_reused_id_never_finds_the_old_screenshots_thumbnail() {
        // SQLite hands a deleted row's id to the next new row; the new file
        // has another modified time, so it gets another thumbnail.
        assert_ne!(thumbnail_name(7, 1000), thumbnail_name(7, 2000));
    }

    #[test]
    fn thumbnail_names_are_read_back_for_pruning() {
        assert_eq!(
            thumbnail_owner("42-1700000000123.jpg"),
            Some((42, 1_700_000_000_123))
        );
        for name in [
            "42.jpg",
            "42-abc.jpg",
            "x-1.jpg",
            "42-1.png",
            "42-1-2.jpg",
            "",
        ] {
            assert_eq!(thumbnail_owner(name), None, "{name:?}");
        }
    }

    #[test]
    fn images_are_served_with_their_own_type() {
        assert_eq!(content_type(Path::new(r"C:\a\Shot.PNG")), "image/png");
        assert_eq!(content_type(Path::new("a.jpeg")), "image/jpeg");
        assert_eq!(content_type(Path::new("a.jpg")), "image/jpeg");
        assert_eq!(content_type(Path::new("a.webp")), "image/webp");
        assert_eq!(content_type(Path::new("a")), "application/octet-stream");
    }
}
