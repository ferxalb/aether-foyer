# Known issues

Current scope: **v0.0.2**, including universal macOS binary distribution.

- The app has been tested on macOS; full Linux and Windows support remains unverified.
- Universal binary distribution starts at v0.0.2; the earlier ARM64-only v0.0.1 draft is not compatible with the new binary installer. Intel GUI behavior and the macOS 12 deployment target still require manual testing on the corresponding hardware/OS.
- macOS archives are not Apple Developer ID signed or notarized.
- Terminal processes and split layouts are not restored after quitting.

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, Sixel/image graphics and agent SDK integration are not implemented. See [README.md](README.md) for current features and [CHANGELOG.md](CHANGELOG.md) for release changes.

## 15 gpuicn component tests fail under `cargo test --release`

They pass under `cargo test` (debug). The failing tests are generated component tests
in `src/ui` (dialog, menu, popover, resizable, sidebar, tooltip) that query element
bounds with `debug_bounds` or depend on drawn rows.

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
