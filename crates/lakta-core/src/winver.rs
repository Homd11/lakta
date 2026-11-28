//! Naming the Windows version from its build number.
//!
//! The registry's `ProductName` still says "Windows 10" on Windows 11, so
//! the build number is the only reliable signal.

/// "Windows 11" for build 22000 and later, "Windows 10" otherwise.
pub fn windows_product_name(build: u32) -> &'static str {
    if is_windows_11(build) {
        "Windows 11"
    } else {
        "Windows 10"
    }
}

fn is_windows_11(build: u32) -> bool {
    build >= 22000
}

/// Whether Win+Shift+S saves snips to the Screenshots folder by default.
///
/// On Windows 10 it only copies them to the clipboard.
pub fn snipping_tool_saves_files(build: u32) -> bool {
    is_windows_11(build)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn build_22000_and_later_is_windows_11() {
        assert_eq!(windows_product_name(22000), "Windows 11");
        assert_eq!(windows_product_name(26300), "Windows 11");
    }

    #[test]
    fn earlier_builds_are_windows_10() {
        assert_eq!(windows_product_name(19045), "Windows 10");
    }

    #[test]
    fn only_windows_11_snips_save_files() {
        assert!(snipping_tool_saves_files(22621));
        assert!(!snipping_tool_saves_files(19045));
    }
}
