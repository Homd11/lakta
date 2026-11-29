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

/// Whether a thumbnail has to be (re)made: it is missing, or older than the
/// screenshot it shows. Both times are Unix milliseconds.
pub fn thumbnail_is_stale(thumbnail_modified: Option<i64>, screenshot_modified: i64) -> bool {
    thumbnail_modified.is_none_or(|made| made < screenshot_modified)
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
    fn a_missing_or_older_thumbnail_is_made_again() {
        assert!(thumbnail_is_stale(None, 1000));
        assert!(thumbnail_is_stale(Some(999), 1000));
        assert!(!thumbnail_is_stale(Some(1000), 1000));
        assert!(!thumbnail_is_stale(Some(5000), 1000));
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
