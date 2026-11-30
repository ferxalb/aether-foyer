# Changelog

Notable changes to AETHER Foyer are recorded here, grouped by release.

## [0.0.2] - 2026-11-29

### Changed

- macOS distribution is a single universal app with native Apple silicon and Intel slices, built and tested on their respective GitHub runners.
- End-user installation, updates and rollback download precompiled binaries using macOS tools, with an embedded release key and SSH-signed checksum manifest. No Python, Rust, Git or Xcode is required by users.
- Universal archives contain only the app, with ad-hoc bundle signing and checks for external runtime libraries. Developer ID signing and notarization remain unavailable.
- Source builds remain an optional contributor workflow. Compilation is performed in GitHub Actions, not on the maintainer workstation.

## [0.0.1] - 2026-11-29

First public release.

### Added

- Project management with folder selection, search, command palette and keyboard shortcuts.
- Integrated terminal tabs for shell, Claude Code and Codex sessions.
- Horizontal and vertical split panes with resizing, navigation and maximization.
- Terminal scrollback search, selection, copy and paste.
- System, light and dark themes, with saved projects, preferences and window position.
- Optional Claude Code activity tracking and usage reporting, plus Codex account-limit reporting.
- Source installer with signed-release verification, atomic updates, integrity checks and rollback.
- Foyer branding and a workflow that builds macOS app archives and prepares draft releases.
