//! Display text for the app's primary-modifier shortcuts.
//!
//! The bindings themselves use `m!()` (⌘ on macOS, Ctrl elsewhere); these constants are what the
//! UI shows next to them, so a hint never advertises a key that is not bound on this platform.

macro_rules! mac_or {
    ($mac:expr, $other:expr) => {
        if cfg!(target_os = "macos") {
            $mac
        } else {
            $other
        }
    };
}

pub const PALETTE: &str = mac_or!("⌘K", "Ctrl+K");
pub const NEW_PROJECT: &str = mac_or!("⌘N", "Ctrl+N");
pub const OPEN_FOLDER: &str = mac_or!("⌘O", "Ctrl+O");
pub const SIDEBAR: &str = mac_or!("⌘B", "Ctrl+B");
pub const SEARCH_PROJECTS: &str = mac_or!("⌘F", "Ctrl+F");
pub const SETTINGS: &str = mac_or!("⌘,", "Ctrl+,");
pub const USAGE: &str = mac_or!("⌘⇧U", "Ctrl+Shift+U");

pub const TOGGLE_SIDEBAR_TIP: &str = mac_or!("Toggle sidebar (⌘B)", "Toggle sidebar (Ctrl+B)");
pub const SHOW_SIDEBAR_TIP: &str = mac_or!("Show sidebar (⌘B)", "Show sidebar (Ctrl+B)");
pub const NEW_PROJECT_TIP: &str = mac_or!("New project (⌘N)", "New project (Ctrl+N)");

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hints_match_the_platform_modifier() {
        let all = [
            PALETTE,
            NEW_PROJECT,
            OPEN_FOLDER,
            SIDEBAR,
            SEARCH_PROJECTS,
            SETTINGS,
            USAGE,
            TOGGLE_SIDEBAR_TIP,
            SHOW_SIDEBAR_TIP,
            NEW_PROJECT_TIP,
        ];
        for hint in all {
            assert_eq!(hint.contains('⌘'), cfg!(target_os = "macos"), "{hint}");
            assert_eq!(hint.contains("Ctrl"), !cfg!(target_os = "macos"), "{hint}");
        }
    }
}
