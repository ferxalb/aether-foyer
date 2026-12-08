# Known issues

The limitations below apply to **v0.0.4** and current `[Unreleased]` changes on `main`.

- Linux and Windows builds and unit tests run in CI, but full desktop behavior on Linux and Windows remains unverified.
- Intel GUI behavior and the macOS 12 deployment target still require manual testing on the corresponding hardware/OS.
- macOS archives and `.dmg` installers are not Apple Developer ID signed or notarized; Windows installers are not Authenticode signed.
- Terminal processes stop on quit. Saved tabs and split layouts restart fresh processes on explicit restore; scrollback and agent conversations are not restored.

## First-run welcome

- The welcome screen and suggested first actions are covered by automated unit and GPUI click-through tests (`welcome_tests.rs`, `suggest_tests.rs`, `onboarding.rs`), but visual checks on Windows and Linux desktops and screen-reader verification remain open.
- The welcome reports whether Claude Code, Codex and Antigravity are installed and whether a built-in model provider is configured. It does not test whether CLI agents are signed in, and "Connect an agent" opens Settings › Agents instead of running a live network check.
- Agent detection runs in the background after the window opens. In the first moments of a launch the agent launchers can briefly show an agent as detecting or missing until the scan completes.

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
- Built-in agent turns (Anthropic Messages API, OpenAI Responses / Chat Completions, and
  OpenAI-compatible endpoints) are primarily verified in CI with scripted providers and local
  test servers; live streaming, prompt caching, usage reporting and error handling against
  remote production endpoints depend on manual `--live` runs.
- Approved commands run in a sandbox (Settings › General › Sandbox commands, on by default):
  they can write only in the project folder, temporary folders and package caches, and cannot
  read credential stores or Foyer's saved history. This is a guard against accidents and
  prompt-injected commands, not a hardened boundary: network access is open unless you turn
  off "Network for sandboxed commands" (then a command can still send out anything it can
  read), reads outside the hidden folders are allowed, and
  macOS Seatbelt is a deprecated interface. macOS and Linux (with `bubblewrap` installed) are
  supported; elsewhere commands are refused until the sandbox is turned off.
- Saved history masks recognizable secrets (token formats, private key blocks, passwords in
  URLs, values of secret-named variables and flags) before writing. Masking is best effort: a
  secret with no telltale name or shape, or split across two output chunks, is saved as is.
  What is on screen during a session, what is sent to the model and image attachments are not
  masked. Sessions saved before masking existed are left unchanged; Foyer says so at startup
  and Delete all removes them.
- If Foyer stops while an approved edit or command is running, its outcome is recorded as
  unknown. Foyer guarantees it is not repeated without a new approval, not that it ran exactly
  once.

## Work timeline and typography

- Markdown in model responses supports headings, paragraphs, lists, quotes, rules, GFM tables,
  inline code, emphasis, strikethrough, syntax-highlighted fenced code blocks, and clickable
  external links (`http://`, `https://`, `mailto:`). Images and raw HTML are shown as plain
  text, unsafe link schemes are never clickable, and an unclosed emphasis or code marker shows
  as typed until it closes.
- OpenMono has no CJK glyphs; those characters come from the system's fallback font, as with
  Geist Mono before. Italic terminal text uses the regular face.
- The terminal does not draw combining marks (for example the accent in "é" typed as "e" plus
  U+0301); the base character is shown alone. This predates OpenMono, which has the glyph.
- The timeline's frame measurements were taken with software rendering on a virtual display.
  Display refresh rates, GPU cost and presentation latency on macOS have not been measured.

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, Sixel/image graphics, and agent SDK integration are not implemented. See [README.md](README.md) for current features and [CHANGELOG.md](CHANGELOG.md) for release changes.

## Intermittent session-output timeout in Linux CI

During v0.0.2 runtime validation, one run of the independent-sessions test timed
out waiting for session output. A rerun of the same commit passed. The cause has
not been identified; a passing retry does not establish that it is fixed.

Automated suites do not replace manual testing of long-running agent sessions,
clipboard permission actions and switching between projects and panes before release.

## GUI tests need debug instrumentation

GUI interaction tests that query element bounds with `debug_bounds` or depend on
drawn rows fail under the release profile while passing under `cargo test` (debug).
CI runs the debug test suite and builds release binaries separately.

Suspected cause (not yet verified against the pinned GPUI source): `gpui-pre 0.3.12`
documents `debug_bounds` as returning `None` in builds without `debug_assertions`,
and gpui, gpui-base and gpui-component gate selector recording on
`debug_assertions` or their `inspector` feature. Release builds have both off, so
the assertions see no bounds. This looks like a test-instrumentation limitation,
not an application defect.

Run tests with `cargo test --locked`.
