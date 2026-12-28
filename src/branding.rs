//! Branding and default settings of "My Window", a modified version of RustDesk.
//!
//! The Windows service, registry keys, executable and folders are all built from the
//! application name, which the installer restricts to letters, digits, `-` and `_`. So the
//! internal name has no space, and only what people read uses `DISPLAY_NAME`.

use base::config::keys;
use hbb_common::config;

pub const APP_ID: &str = "MyWindow";
pub const DISPLAY_NAME: &str = "My Window";

/// Shortest permanent password accepted. It gives unattended access, so it must be strong.
pub const MIN_PERMANENT_PASSWORD_LEN: usize = 12;

/// Must run before anything reads `Config`, whose files are named after the application.
pub fn init() {
    *config::APP_NAME.write().unwrap() = APP_ID.to_owned();

    // Defaults only: whoever uses the PC can still change each of these.
    let mut settings = config::DEFAULT_SETTINGS.write().unwrap();
    for (key, value) in [
        (keys::OPTION_TEMPORARY_PASSWORD_LENGTH, "8"),
        // Less to capture, encode and send on slow PCs and networks.
        (keys::OPTION_ALLOW_REMOVE_WALLPAPER, "Y"),
    ] {
        settings.insert(key.to_owned(), value.to_owned());
    }
    drop(settings);

    // The bar that shows a session is running, see cm.tis, must not be hideable.
    config::OVERWRITE_SETTINGS
        .write()
        .unwrap()
        .insert("allow-hide-cm".to_owned(), "N".to_owned());

    // Accounts need RustDesk's paid server.
    config::HARD_SETTINGS
        .write()
        .unwrap()
        .insert("disable-account".to_owned(), "Y".to_owned());

    config::DEFAULT_DISPLAY_SETTINGS
        .write()
        .unwrap()
        .insert(keys::OPTION_VIEW_STYLE.to_owned(), "adaptive".to_owned());
}

/// An empty password clears the permanent password, so it is allowed.
pub fn is_permanent_password_acceptable(password: &str) -> bool {
    password.is_empty() || password.chars().count() >= MIN_PERMANENT_PASSWORD_LEN
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn permanent_password_length() {
        assert!(is_permanent_password_acceptable(""));
        assert!(!is_permanent_password_acceptable("elevenchars"));
        assert!(is_permanent_password_acceptable("twelve-chars"));
        // Counted in characters, not bytes.
        assert!(!is_permanent_password_acceptable("পাসওয়ার্ড"));
    }

    #[test]
    fn app_id_is_a_valid_install_name() {
        assert!(APP_ID.bytes().all(|b| b.is_ascii_alphanumeric()));
    }
}
