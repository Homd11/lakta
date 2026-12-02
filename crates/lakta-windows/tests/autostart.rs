//! The autostart value, against the real registry. It uses a value name of
//! its own, so a real "Start with Windows" choice is never touched, and it
//! removes what it adds.

#![allow(clippy::unwrap_used, clippy::expect_used)] // test code may panic

use std::path::Path;

use lakta_windows::autostart;

/// Removes the value when the test ends, even by a failed assertion.
struct Cleanup(String);

impl Drop for Cleanup {
    fn drop(&mut self) {
        let _ = autostart::set_named(&self.0, false, Path::new("x"));
    }
}

#[test]
fn the_value_is_added_with_the_quoted_exe_and_removed_again() {
    let name = format!("LaktaTest{}", std::process::id());
    let _cleanup = Cleanup(name.clone());
    let exe = Path::new(r"C:\Program Files\Lakta\lakta-app.exe");
    assert_eq!(autostart::command_of(&name).unwrap(), None);

    autostart::set_named(&name, true, exe).unwrap();
    assert_eq!(
        autostart::command_of(&name).unwrap().as_deref(),
        Some(r#""C:\Program Files\Lakta\lakta-app.exe""#)
    );
    // Setting it twice just replaces the data.
    autostart::set_named(&name, true, exe).unwrap();

    autostart::set_named(&name, false, exe).unwrap();
    assert_eq!(autostart::command_of(&name).unwrap(), None);
    // Removing what is not there is not an error.
    autostart::set_named(&name, false, exe).unwrap();
}

#[test]
fn lakta_is_not_started_with_windows_by_this_test() {
    // Only reads: whatever the user chose is left as it was.
    assert!(autostart::is_enabled().is_ok());
}
