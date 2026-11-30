# Changelog

Notable changes to AETHER Foyer are recorded here, grouped by release.

## [Unreleased]

### Added

- Linux continuous integration that builds the app and runs the test suite on every pull request.

### Fixed

- Keyboard shortcut hints, tooltips and the Shortcuts settings now show Ctrl-based keys on Linux instead of macOS ⌘ symbols.
- The fallback shell now prefers bash on Linux, and uses the system command interpreter on Windows without passing it a POSIX-only login flag.
- The UI test suite now passes on Linux: tests use each platform's real key bindings instead of macOS-only chords.

## [0.0.1] - 2026-11-29

First public release.

### Added

- Project management with folder selection, search, command palette and keyboard shortcuts.
- Integrated terminal tabs for shell, Claude Code and Codex sessions.
- Horizontal and vertical split panes with resizing, navigation and maximization.
- Terminal scrollback search, selection, copy and paste.
- System, light and dark themes, with saved projects, preferences and window position.
- Optional Claude Code activity tracking and usage reporting, plus Codex account-limit reporting.
- macOS distribution as one universal app (native Apple silicon and Intel slices, built and tested on their GitHub runners), ad-hoc bundle signing and checks for external runtime libraries. Developer ID signing and notarization remain unavailable.
- One-command installer, update and rollback that download precompiled binaries using macOS tools, with an embedded release key and SSH-signed checksum manifest. No Python, Rust, Git or Xcode is required by users.
- Foyer branding and a workflow that builds macOS app archives and prepares draft releases.
