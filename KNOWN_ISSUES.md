# Known issues

The limitations below apply to **v0.0.2**.

- Linux builds and unit tests run in CI, but full desktop behavior remains unverified. Windows remains unverified.
- Intel GUI behavior and the macOS 12 deployment target still require manual testing on the corresponding hardware/OS.
- macOS archives are not Apple Developer ID signed or notarized.
- Terminal processes stop on quit. Saved tabs and split layouts restart fresh processes on explicit restore; scrollback and agent conversations are not restored.

## First-run welcome

- The welcome screen and the suggested first actions in a new session were written and compile,
  but their tests have not been run, and the screens have not been checked by eye on macOS,
  Windows or Linux. Keyboard navigation and screen-reader labels on the welcome are untested.
- The welcome reports whether Claude Code, Codex and Antigravity are installed. It does not
  test whether they are signed in, and "Connect an agent" opens Settings › Agents instead of
  running a guided connection check there.
- Agent detection now runs in the background after the window opens. In the first moments of a
  launch the agent launchers can still show an agent as missing.

## Work sessions

- Saved work history is not redacted: commands and their output are stored as printed. Use a
  temporary session for sensitive work. Deleting removes files but cannot remove copies in
  backups or file-system snapshots.
- All saved sessions are read into memory at start. A very large history costs memory and
  start-up reading time (in the background). The composer's unsent text is not saved.
- On restore, a step whose kept output is longer than the display's 10,000 lines does not show
  the "not kept" marker inside the output; the step and the inspector still state the omitted
  size.
- After a cancel, Foyer stops a process group only while it is watching the command. Background
  processes that a command started and that outlive its normal exit are not stopped.
- In narrow windows, the session title is shortened first and can shrink to a few characters
  beside the header actions.
- On Linux under a virtual display without a window manager, Ctrl+Q was ignored during visual
  checks after the window had been resized and its theme changed from the command palette,
  until the window was focused again. The cause has not been established. (Ctrl+Q now asks
  before quitting while sessions are running; earlier it could quit without asking.)
- Commands in the work surface run without a terminal: stdin is closed, and programs that need a
  TTY behave as they would in a pipe. Aliases and functions defined only in interactive shell
  startup files are not available. Use a terminal session for these.
- Agent turns (Anthropic Messages API) have been verified only with a scripted provider and a
  local test server. No request to the live API has been made from this project's test
  environments, so live streaming, prompt caching, usage reporting and error handling against
  the real service are unverified.
- Commands an agent runs after approval are not sandboxed. Process groups end them on Stop and
  quit; they do not confine them.
- If Foyer stops while an approved edit or command is running, its outcome is recorded as
  unknown. Foyer guarantees it is not repeated without a new approval, not that it ran exactly
  once.
- The work surface, including agent turns and approvals, was verified by running the app on
  Linux under a virtual display with software rendering. Its look and behavior on macOS have
  not been visually verified.

## Work timeline and typography

- Text in the work timeline cannot be selected with the pointer. Code blocks have a Copy
  button, the session's More menu copies the log, and the inspector copies a command's output.
- Markdown in model responses covers headings, paragraphs, lists, quotes, rules, inline code,
  emphasis and fenced code. Tables, images and nested block quotes are shown as plain text.
  Code is not syntax-highlighted. An unclosed emphasis or code marker shows as typed until it
  closes.
- Links in model responses are shown as text with their address and cannot be opened.
- OpenMono has no CJK glyphs; those characters come from the system's fallback font, as with
  Geist Mono before. Italic terminal text uses the regular face.
- The terminal does not draw combining marks (for example the accent in "é" typed as "e" plus
  U+0301); the base character is shown alone. This predates OpenMono, which has the glyph.
- The timeline's frame measurements were taken with software rendering on a virtual display.
  Display refresh rates, GPU cost and presentation latency on macOS have not been measured.

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, Sixel/image graphics, agent SDK integration and model providers other than Anthropic are not implemented. See [README.md](README.md) for current features and [CHANGELOG.md](CHANGELOG.md) for release changes.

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
