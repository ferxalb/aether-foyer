# Known issues

The limitations below apply to the **v0.1.0 Public Preview**.

- Linux and Windows builds and unit tests run in CI, but full desktop behavior on Linux and Windows remains unverified.
- Intel GUI behavior and the macOS 12 deployment target still require manual testing on the corresponding hardware/OS.
- macOS archives and `.dmg` installers are not Apple Developer ID signed or notarized; Windows installers are not Authenticode signed.
- Terminal processes stop on quit. Saved tabs and split layouts restart fresh processes on explicit restore; scrollback and agent conversations are not restored.

## First-run welcome

- The welcome screen and suggested first actions are covered by automated unit and GPUI click-through tests (`welcome_tests.rs`, `suggest_tests.rs`, `onboarding.rs`), but visual checks on Windows and Linux desktops and screen-reader verification remain open.
- The welcome reports whether Claude Code, Codex and Antigravity are installed and whether a built-in model provider is configured. It does not test whether CLI agents are signed in, and "Connect an agent" opens Settings › Agents instead of running a live network check.
- Agent detection runs in the background after the window opens. Until the scan completes, launchers say "Detecting…" instead of reporting an agent as missing.

## Work sessions

- Saved work history masks recognizable secrets on a best-effort basis; it is not a general
  secret vault. Avoid entering sensitive material in commands or output. Deleting removes local
  files but cannot remove copies in backups or file-system snapshots.
- All saved sessions are read into memory at start. A very large history costs memory and
  start-up reading time (in the background). The composer's unsent text is kept per project
  while Foyer runs but is deliberately never written to disk, because unsent text is not masked.
- After a cancel, Foyer stops a process group only while it is watching the command. Background
  processes that a command started and that outlive its normal exit are not stopped.
- On Linux under a virtual display without a window manager, Ctrl+Q was ignored during visual
  checks after the window had been resized and its theme changed from the command palette,
  until the window was focused again. The cause has not been established. (Ctrl+Q now asks
  before quitting while sessions are running; earlier it could quit without asking.)
- Commands in the work surface run without a terminal: stdin is closed, and programs that need a
  TTY behave as they would in a pipe. Aliases and functions defined only in interactive shell
  startup files are not available. Use a terminal session for these.
- The maintainer has tested live providers manually. Automated tests use scripted providers
  and local servers. Streaming, prompt caching, usage reporting and error handling can vary
  between providers and models.
- Trust applies to the built-in agent in one window. It is tied to the project ID and folder
  path. Replacing content at the same path does not revoke trust. Revoking trust does not
  stop active turns, erase history or remove data already sent. Restricted turns omit earlier
  repository instruction attachments, but previous conversation and tool results can still
  contain that text. File tools can also read instruction files explicitly. Shell commands,
  terminals and external CLIs may access Git and project files independently.
- **Auto** is a saved, app-wide choice for new turns in trusted projects. Its rules inspect paths and
  command text. They cannot predict everything a script does. Even with the sandbox off,
  Auto may run builds and tests without asking. Use **Ask** for unfamiliar projects.
- **Sandbox commands** (Settings › General) defaults to on. It limits writes to the project,
  temporary folders and package caches and hides selected credential stores and Foyer history.
  Other files outside the project may still be readable. macOS uses the deprecated Seatbelt
  interface. Linux requires `bubblewrap`. Where unavailable, including Windows, sandboxed
  commands are refused. With the sandbox enabled, a request to run outside it always asks.
- **Network for sandboxed commands** defaults to on, so commands can transmit data they read.
  Turning it off restricts network connections. Local sockets may remain accessible.
  This setting does not cover model requests, external CLIs or unsandboxed commands.
- The built-in agent filters [credential paths](src/harness/tools/sensitive.rs) by name.
  This can exclude harmless examples and public certificates. It cannot identify renamed
  copies or restrict what a shell command reads. Git status may still report file names.
- Saved history masks recognizable secrets (token formats, private key blocks, passwords in
  URLs, values of secret-named variables and flags) before writing. Masking is best effort: a
  secret with no telltale name or shape is saved as is. A secret that a read boundary splits
  across two output chunks has its later part masked, but the characters before the split
  (at most the tail of one line) are already saved.
  The built-in agent also masks recognizable secrets in user text, repository instructions
  and tool results in the model transcript. This can change code shown to the model. Review
  proposed edits carefully. Images, original on-screen content and provider-generated blocks
  are outside this filter. Sessions saved before masking existed are left unchanged; **Settings › General › Delete
  all** removes the local history, but cannot remove copies in backups or file-system snapshots.
- If Foyer stops while an approved edit or command is running, its outcome is recorded as
  unknown. Restoring the session never retries it. A new turn can propose the same action
  again, and Auto may authorize it without prompting.

## Work timeline and typography

- Markdown in model responses supports headings, paragraphs, lists, quotes, rules, GFM tables,
  inline code, emphasis, strikethrough, syntax-highlighted fenced code blocks, and clickable
  external links (`http://`, `https://`, `mailto:`). Images and raw HTML are shown as plain
  text, unsafe link schemes are never clickable, and an unclosed emphasis or code marker shows
  as typed until it closes.
- OpenMono has no CJK glyphs; those characters come from the system's fallback font, as with
  Geist Mono before. Italic terminal text uses the regular face.
- The timeline's frame measurements were taken with software rendering on a virtual display.
  Display refresh rates, GPU cost and presentation latency on macOS have not been measured.

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, Sixel/image graphics, and agent SDK integration are not implemented. See [README.md](README.md) for current features and [CHANGELOG.md](CHANGELOG.md) for release changes.

## Intermittent session-output timeout in Linux CI

During v0.0.2 runtime validation, one run of the independent-sessions test timed
out waiting for session output. A rerun of the same commit passed. The cause has
not been identified. The test now waits until each shell runs a probe command before
sending input (input sent while a shell starts can be dropped), which removes one
plausible race; until it has run cleanly in CI over time, this is not confirmed as the cause.

Automated suites do not replace manual testing of long-running agent sessions,
clipboard permission actions and switching between projects and panes before release.

## GUI tests need debug instrumentation

GUI interaction tests that query element bounds with `debug_bounds` or depend on
drawn rows fail under the release profile while passing under `cargo test` (debug).
CI runs the debug test suite and builds release binaries separately.

Cause (checked against the pinned `gpui-pre 0.3.12` source): `debug_selector` is
compiled to a no-op unless GPUI itself is built with `debug_assertions` and its
`test-support` feature, and `debug_bounds` then returns `None`. Release builds
record no selectors, so the assertions see no bounds. This is a test-instrumentation
limitation, not an application defect.

Run tests with `cargo test --locked`.
