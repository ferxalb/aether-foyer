# Repository Guidelines

## Project Structure

AETHER Foyer is a Rust 2024 desktop app built with GPUI. The entry point is `src/main.rs`. Project screens, settings, and session UI live in `src/workspace/`. Terminal PTY and VT logic lives in `src/terminal.rs` and `src/terminal/`, with rendering in `src/terminal_view/`. Agent tools and providers live in `src/harness/`, while work-session state and persistence live in `src/work/`. Shared UI components live in `src/ui/`. Fonts, icons, and theme tokens live in `assets/`. See `benches/` for benchmarks and `scripts/` for installation, release, and visual checks.

## Build, Test, and Development

Use stable Rust with edition 2024 support and the platform dependencies listed in the CI workflows.

- `cargo run --release` builds and launches the desktop app.
- `cargo build --release --locked` builds the release binary using the checked-in lockfile.
- `cargo test --locked` runs the debug test suite. Pass a filter, as in `cargo test --locked config`, to focus on one area.
- `cargo bench --bench core` measures core terminal operations without GPUI.

## Coding Style

Use four-space indentation and rustfmt conventions. Use `snake_case` for modules and functions and `UpperCamelCase` for types. Keep GPUI-independent logic separate from rendering. Put new workspace features in focused modules and keep changes to `src/workspace/root.rs` and `src/workspace/terminals.rs` to thin hooks. Compose existing `src/ui/` components and use `UiTheme` with tokens from `assets/theme.css`.

## Testing

Keep Rust tests beside the code in `tests.rs`, `*_tests.rs`, or inline `#[cfg(test)]` modules. Name tests for the behavior they verify, such as `state_persists_and_restores`. Exercise real clicks or key events in GPUI interaction tests. Run UI tests in debug mode because selector bounds rely on debug instrumentation. See `KNOWN_ISSUES.md` for release-profile limitations.

## Commits and Pull Requests

Use a short, descriptive subject. Recent history uses both scoped subjects such as `feat(update): implement core updater logic` and imperative summaries. Describe the change and verification in the PR, link related issues when available, and attach screenshots or recordings for visual changes. Keep build artifacts out of Git and record notable changes under `[Unreleased]` in `CHANGELOG.md`.
