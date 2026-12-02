# Known issues

Latest stable release: **v0.0.1**. Release candidate: **v0.0.2-rc.1**. The limitations below still apply.

- Linux builds and unit tests run in CI, but full desktop behavior remains unverified. Windows remains unverified.
- Intel GUI behavior and the macOS 12 deployment target still require manual testing on the corresponding hardware/OS.
- macOS archives are not Apple Developer ID signed or notarized.
- Terminal processes stop on quit. Saved tabs and split layouts restart fresh processes on explicit restore; scrollback and agent conversations are not restored.

## Work sessions

- Work sessions are kept in memory only and are lost when Foyer quits.
- Commands in the work surface run without a terminal: stdin is closed, and programs that need a
  TTY behave as they would in a pipe. Aliases and functions defined only in interactive shell
  startup files are not available. Use a terminal session for these.
- No model provider is integrated. Instructions are recorded, not sent.
- The work surface was verified by running the app on Linux under a virtual display with
  software rendering. Its look and behavior on macOS have not been visually verified.

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, Sixel/image graphics and agent SDK integration are not implemented. See [README.md](README.md) for current features and [CHANGELOG.md](CHANGELOG.md) for release changes.

## Intermittent session-output timeout in Linux CI

During v0.0.2 runtime validation, one run of the independent-sessions test timed
out waiting for session output. A rerun of the same commit passed. The cause has
not been identified; a passing retry does not establish that it is fixed.

The runtime candidate passed the complete application and parser suites on
macOS ARM64 and Intel, and passed Linux on retry. This does not replace manual
testing of long-running agent sessions, clipboard permission actions and
switching between projects and panes before release.

## GUI tests need debug instrumentation

In v0.0.1, 15 generated component tests were reported to fail under the release
profile while passing under `cargo test` (debug). These tests query element bounds
with `debug_bounds` or depend on drawn rows. The v0.0.2 candidate also adds notice
interaction tests that use debug selectors; the release-profile failure count has
not been remeasured. CI runs the debug test suite and builds release binaries
separately.

Suspected cause (not yet verified against the pinned GPUI source): `gpui-pre 0.3.12`
documents `debug_bounds` as returning `None` in builds without `debug_assertions`,
and gpui, gpui-base and gpui-component gate selector recording on
`debug_assertions` or their `inspector` feature. Release builds have both off, so
the assertions see no bounds. This looks like a test-instrumentation limitation,
not an application defect.

Tried without success: enabling the `inspector` feature for dev builds, and
`debug-assertions = true` under `[profile.bench]`. Both were removed. Which
profile `cargo test --release` actually uses was not confirmed.

Run tests with `cargo test`.
