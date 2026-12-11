# Changelog

Notable changes to AETHER Foyer are recorded here, grouped by release.

## [Unreleased]

### Fixed

- **Terminal tabs.** Removed the extra gap between the window header and the terminal tab bar.

### Changed

- **Agent provider picker.** OpenAI and Anthropic use their brand marks. The composer shows the current credential status, and the picker lists which providers have saved keys.

- **Work opens directly to the agent composer.** The start screen offers agent prompts and a shortcut to agent settings. Run shell commands in Terminals. Existing work-session command history remains available.

- **v0.0.6 release preparation.** Updated the package and lockfile versions, the issue-report version prompt and known-issues scope, and drafted the v0.0.6 release notes. The release has not been published.

## [0.0.6] - 2026-12-09

### Added

- **Auto mode for agent approvals (`src/harness/auto/`, `authorized.rs`, `src/workspace/work/auto_switch.rs`).** A new Ask / Auto switch in the Agent composer (saved as `work_auto`, off by default). In Auto, fixed local rules answer the approval requests the policy would make. No extra model request is made, so it costs no tokens, and nothing the model or a tool result says can change the rules. Edits inside the project run, except edits to `.git/`, CI folders, `CLAUDE.md`/`AGENTS.md` and secrets files. Sandboxed commands run unless any part of the line pushes, publishes, reaches another machine, deletes recursively, rewrites git history, creates branches or tags, controls processes or the system, or runs code Foyer cannot inspect (for example `curl … | sh` or `bash -c`). With the sandbox off, only read-only commands and project checks run without asking. Those calls are recorded with the new `auto` authority (`tool.started`), and the inspector says so. Requests that still ask show why ("Auto mode asks: …"). Classifier unit tests (`harness::auto::tests`), loop tests (`harness::auto_loop_tests`) and a click test on the switch (`auto_switch::tests`) passed in the full debug test suite (836 passed, 8 ignored).
- **Leaving the sandbox on request (`run_command` `sandbox: false`).** When the sandbox blocked something a command needs, the model can ask to run it outside the sandbox. That always asks the user, also in auto mode. The approval says so once, on the command line (`in <folder> · outside the sandbox`), with no "Auto mode asks" line. The note below says the agent asked, without claiming the sandbox blocked it. A failed sandboxed command whose output looks blocked (`Operation not permitted`, `sandbox_apply`, `PermissionDenied`, …) now comes back with a note that explains the sandbox and this option (`src/work/sandbox/denial.rs`).
- **Unified attention for Work Surface approvals (`src/workspace/work/agent.rs`, `terminals.rs`, `term_attention.rs`).** Built-in agent turns awaiting approval now surface in the header Attention menu and the sidebar project attention badge alongside terminal needs-input and failed-exit alerts. Clicking a work-session attention entry switches directly to that project, opens the Work view, and selects the session (`focus_work_session`). Verified with GPUI interaction tests (`pending_approval_surfaces_in_workspace_attention_and_approves_by_shortcut`, `switcher_spans_projects_and_attention_navigates_from_settings`).
- **Keyboard shortcuts for agent approvals and global Command Palette fallback (`src/workspace/work/mod.rs`, `view.rs`, `approval.rs`, `src/workspace/init.rs`).** Added `ApproveCall` (`⌘⇧Y` on macOS, `Ctrl+Shift+Y` elsewhere) and `DeclineCall` (`⌘⇧X` / `Ctrl+Shift+X`) in `WorkSurface`, with a subtle shortcut hint beside the inline `Allow once` and `Decline` buttons (plain `Enter` in the composer still never approves). Added `⌘⇧P` (`Ctrl+Shift+P`) as a global `TogglePalette` binding so the Command Palette remains reachable by keyboard while a terminal has focus (`⌘K` clears the terminal). Verified with GPUI interaction tests (`workspace::root::work::agent_tests`, 4/4 passing).
- **Turn queueing in the work composer (`src/workspace/work/mod.rs`, `agent.rs`, `composer.rs`, `agent_tests.rs`).** Submitting an instruction while an agent turn is streaming or running tools (and not waiting on an approval) now queues it in memory (never written to disk), clears the composer, and displays a dismissible `Queued next` row with a `Clear` button. When the active turn finishes with `Outcome::Completed`, the queued instruction starts automatically; stopping or failing a turn clears the queue so nothing runs unexpectedly. The GPUI test (`instruction_submitted_while_streaming_queues_and_runs_after_turn_finishes`) passed in the full debug test suite (836 passed, 8 ignored).
- **Git branch badge in the project header (`src/workspace/git_branch.rs`, `root.rs`, `init.rs`, `render.rs`, `content.rs`).** Added a zero-subprocess, pure-Rust `.git/HEAD` reader running on the background executor (supporting regular repositories, nested subdirectories, detached HEAD short SHAs, and Git worktree `.git` files) and rendered a compact monospace branch pill in the project header for both Work and Terminals views. All four unit tests in `git_branch::tests` passed in the full debug test suite (836 passed, 8 ignored).
- **Kitty keyboard protocol modified-Enter support (`src/terminal/spawn.rs`, `src/terminal_view/keys.rs`, `tests.rs`).** Enabled `TermConfig::kitty_keyboard` and emitted CSI u sequences (`\x1b[13;{md}u`) for `Shift+Enter`, `Ctrl+Enter`, and `Alt+Enter` when the running program enables the Kitty keyboard protocol, keeping legacy `\r` / `\x1b\r` encoding unchanged in standard shells. Verified with `terminal_view::tests` (10/10 passing).

### Changed

- **Terminal rendering and workspace hot-path performance (`src/terminal_view.rs`, `paint.rs`, `input.rs`, `src/workspace/projects.rs`, `work_store.rs`, `work/mod.rs`, `src/work/store/load.rs`).**
  - Cached `literal_mono_features()` in a `OnceLock` instead of allocating a new `Arc<Vec<_>>` per text run per frame.
  - Trimmed trailing spaces from non-decorated terminal text runs before shaping, built `Run.text` in a single `String` allocation, and switched find-match highlighting in `snapshot()` to binary search (`partition_point`) over sorted matches.
  - Reduced `TerminalView::paste()` from three `cx.read_from_clipboard()` IPC calls to one.
  - Moved debounced `Config::save()` in `Workspace::persist_if_changed()` off the UI thread onto `background_executor()`, and skipped per-frame `Vec<KnownProject>` allocation in `Workspace::sync_work_projects()` when projects are unchanged.
  - Removed the unused `scan::holds_unmasked` full-history JSON-parse and regex pass during startup in `work::store::load`, cutting startup history parsing overhead roughly in half.
  - Verified with `terminal_view::tests` (10/10), `terminal_view::paint::marks_tests` (1/1), `work::store::` (15/15), and `restore_` (1/1).

### Fixed

- **Long agent turns no longer stop at Foyer's estimate (`src/harness/projector/fit.rs`, `context.rs`).** Foyer estimates context as bytes ÷ 3, which on code and JSON is often about twice what the provider counts. A single long turn was stopped at an estimated 150k tokens ("This turn needs about … tokens of context"), although its real prompt was well below that and below OpenAI's 100k compaction threshold, so the provider's own compaction never ran. Before stopping a turn, Foyer now runs two steps. First, it leaves out every earlier turn (with the usual note and digest) and scales the estimate by the ratio the provider reported for the turn's last request; if that fits, the request is sent. Otherwise, it replaces the tool results of the turn's oldest requests with a short note, eight requests at a time, and always keeps the last two whole. Calls and text are never removed, and the projection stays a pure function of the log. The window logic and the evaluator's `window_only` baseline are unchanged. Three tests in `projector::fit::tests` passed, and the full debug suite passed (839 passed, 0 failed, 8 ignored).
- **Turn-queue test fixed (`agent_tests.rs`).** `instruction_submitted_while_streaming_queues_and_runs_after_turn_finishes` built its slow reply with no completion event. So the first turn failed, and by design that dropped the queued instruction; the test then timed out waiting for the second turn. The test now uses `scripted::paced`, which ends with the completion. The code under test did not change. A full `cargo test --locked` run outside the sandbox reported 835 passed, 1 failed (this test) and 8 ignored before the fix. After it the run reported 836 passed, 0 failed and 8 ignored; that run includes the new auto mode tests.
- **Sandboxed commands can open pseudo-terminals.** The macOS sandbox profile now allows `/dev/ptmx`, so test suites that spawn PTYs no longer fail with `PermissionDenied` when an agent runs them. Nested sandboxes remain impossible under Seatbelt; those commands now get the `sandbox: false` hint above.
- **Removed periodic +8 ms input latency spike in `TerminalView` (`src/terminal_view.rs`).** The event-loop `batch` counter previously never reset across idle gaps, inserting an 8 ms sleep on every 32nd message even during slow interactive typing. It now drains bursts via `try_recv()` and resets on every `recv().await`.
- **DEC 2026 synchronized output handling in the PTY reader (`src/terminal/reader.rs`).** `read_loop` now checks `parser.sync_timeout().sync_timeout()`, suppressing `Msg::Wakeup` while a synchronized frame is actively buffering and calling `parser.stop_sync()` when a deadline has elapsed.

## [0.0.5] - 2026-12-08

### Added

- **⌘K clears the terminal; pasting images and files into sessions works.** In a terminal pane ⌘K (Ctrl-K elsewhere) now wipes the screen and scrollback and sends Ctrl-L so the program redraws (`ClearTerminal`, bound in the `Terminal` key context, so it replaces the command palette shortcut only while a terminal has focus; the palette stays on the sidebar and menus). Pasting with ⌘V when the clipboard has no text used to do nothing: copied files now paste as shell-quoted paths, and an image is saved to an owner-only temporary file (`aether-foyer-paste/` under the temp folder) whose quoted path is pasted, which agent CLIs such as Claude Code attach as an image (an earlier attempt that only sent Ctrl-V did not work). Files and images win over the clipboard text entry (a copied file also carries its name). Dropping files or images onto a terminal pane now pastes their quoted paths too (`on_drop`; panes had no drop handling before). When the clipboard holds nothing readable, a notice now says so instead of failing silently. `cargo check` passes; not run on screen and no tests were added yet.
- **Ambient dither, opt-in (Settings › Appearance › Ambient dither).** A faint, fine Bayer-dithered texture over the whole work surface of a new session's empty Work page, off by default. It is a Rust port of the five light patterns (`horizon`, `glow`, `aurora`, `waves`, `clouds`) of the web dither component: value-noise fields, a mip-chain bloom, 8x8 Bayer thresholding and a single colour fading from 35% to full opacity, tinted with the theme's `primary` colour at a low maximum opacity (34% on dark, 24% on light; `Params::strength`), so it follows light and dark and stays below the text color. `src/dither/` has no GPUI (`field.rs`, `noise.rs`, `bayer.rs`, `raster.rs`; the one new direct dependency is `image` 0.25, the same version GPUI already links, so `Cargo.lock` only gains an edge from the root package). The picture is a still image rendered once on the background executor per window size (rounded up to 128 px, at most 2560 x 1600), pattern and theme, one dot per logical pixel, then painted 1:1 and unscaled (`ObjectFit::None`) as the first child of the work surface, anchored bottom-left, so everything else draws over it (`work/ambient.rs`, one `ambient` field on `WorkSurface`). The page color fades in over the top (240 px) and side (200 px) edges, so the cropped picture never shows a hard boundary. Nothing animates and there are no timers, so idle cost is unchanged; it is never drawn behind a session that has steps, and the picture is freed when the switch is turned off. **Settings › Appearance** has the switch and, while on, a pattern picker (`dither_settings.rs`); the choice is saved as `dither` and `dither_pattern` in the configuration file (an unknown pattern keeps the default). Not yet built, run or looked at: only `rustfmt` was checked locally (builds and tests run in GitHub Actions). Unit tests (`src/dither/tests.rs`, `ambient_tests.rs`, `dither_tests.rs`) and the click-through test of the switch were written but not run, and strength (0.34 / 0.24), bias (0.85), intensity (0.55) and the one-pixel dot are untuned until seen on screen. The picture is built on the background executor as a ready `RenderImage` (BGRA, straight from the renderer, no PNG round trip; an earlier version handed GPUI a PNG, which it decoded again, after a delay, every time the page came back from Settings), rows are rendered on up to 8 threads, brightness is raised to the 1.4 power and weighted towards the bottom edge (`Params::bias`) so there is empty space and the top, where the text is, stays quiet. A first design (a 360 px band, coarse 2 px dots, full opacity) looked harsh and covered only part of the window, so it was replaced; the larger picture takes noticeably longer to render on first show and after a resize (the previous one stays until the new one lands). The palette patterns (`sunset`, `planet` and others with their own colours) and the noise-lattice ones (`ridgeline`, `contour`, `dunes`) are not ported.
- **Community and security files for the public repository.** Added `SECURITY.md` (private reporting through GitHub, scope and supported versions), `CONTRIBUTING.md`, `CODE_OF_CONDUCT.md`, a pull request template, bug report and feature request issue forms (blank issues off, with a link to private vulnerability reporting), `CODEOWNERS` covering the updater, workflows, release scripts, sandbox and redaction, and a Dependabot config for GitHub Actions only (Cargo is left out because GPUI is pinned and patched). Docs and templates only; nothing was built or run. The repository's private vulnerability reporting must be enabled in its settings for the reporting link to work.
- **Sandbox for approved commands, and masking of secrets in saved history.** Commands run from the work surface and by the agent after approval ran with the user's full permissions, and history stored their text and output verbatim.
  - **Sandbox** (`src/work/sandbox.rs`, `environment.rs`): `Environment::for_project` wraps each command in macOS Seatbelt (`sandbox-exec`) or Linux `bwrap`. Writes are limited to the project folder, temporary folders and package caches (a project that is the home folder or `/` is never writable as a whole); reads and writes are denied for SSH, cloud, registry and agent-login stores, keychains and Foyer's own configuration and history folder. Paths are passed as separate arguments or `-D` parameters, never as profile text. Network stays open. Where no sandbox exists (Windows, Linux without `bwrap`) the command is refused and the message names the setting; it never runs unconfined silently. Events record `environment: "sandbox"`. **Settings › General › Sandbox commands** (config key `work_sandbox`, default on) turns it off; the approval card and the agent's system prompt say which mode applies. Plain `Environment::local` stays unconfined, so existing tests are unaffected.
  - **Redaction** (`src/work/redact.rs`, applied in `codec::encode`): known token formats, private key blocks, passwords in URLs, `Authorization` values and values of secret-named assignments or flags are masked in every string written to history. Best effort; secrets split across output chunks or without a telltale shape are not caught, and the live screen is not masked (both in `KNOWN_ISSUES.md`).
  - **Network switch** (`Policy::network`, config key `work_network`, default on): **Settings › General › Network for sandboxed commands** closes IP connections for confined commands (Seatbelt `network-outbound`/`inbound`/`bind` rules, `bwrap --unshare-net`; local sockets keep working), so what a command can read cannot be sent out. Package installs and fetches then fail.
  - **Saved history written before masking** (`work/store/scan.rs`, `redact::changes`): on load, sessions with text that masking would change are counted and a notice says so and points to Delete all. Files are never rewritten. Claude hook logs now mask the message before clipping it (`agent::event_line`). Image attachments are not text and are not masked.
  - Unit tests were written (`redact::tests`, `sandbox/tests.rs`, including a macOS test that a confined command cannot write outside the project or read a hidden folder); run locally in debug on macOS: the redaction tests and the four sandbox tests pass, including the real check that a confined command gets "Operation not permitted" writing outside the project and reading a hidden folder. The network test runs a real `curl` against a local server (connects with the network on, fails with it off). The full debug suite passes (799). Linux `bwrap`, Windows and the settings switches were not run or looked at on screen.
- **Work timeline Markdown tables, strikethrough, clickable links, and zero-dependency syntax highlighting.**
  - **GFM pipe tables & strikethrough** (`src/work/markdown.rs`, `src/work/markdown_tests.rs`, `src/workspace/work/timeline/rows.rs`, `src/workspace/work/kit/markdown_view.rs`): Added `Block::Table` with per-column alignment (`Left`, `Center`, `Right`), escaped pipes (`\|`), bounded dimensions (`MAX_TABLE_COLS = 32`, `MAX_TABLE_ROWS = 200`), and incremental streaming re-parsing, rendered as native bordered tables with muted headers, subtle zebra striping, and selectable rich-text cells. Added inline `~~strikethrough~~` (`Span::Strike`).
  - **Safe clickable links** (`src/work/markdown.rs`, `src/workspace/work/kit/selectable_rich_text.rs`): Parsed `[label](url)` and bare `http://` / `https://` URLs into `Span::Link`, validated through `safe_url` (`http://`, `https://`, `mailto:` only; whitespace, control characters, and unsafe schemes such as `javascript:` or `file://` stay plain text). Clicking a link opens it via `App::open_url` with pointer cursor feedback, while dragging across a link selects text without opening it.
  - **Zero-dependency syntax highlighter** (`src/work/highlight.rs`, `src/workspace/work/kit/code_block.rs`): Added a bounded, linear-time, UTF-8-safe tokenizer (no new crates) covering Rust, TypeScript/JavaScript, Python, Shell/Bash/Zsh, JSON/JSONC, TOML, YAML, SQL, Go, C/C++/Java/Kotlin/Swift/Zig/C#, HTML/XML/SVG, CSS/SCSS, and Diff, with tuned light and dark token palettes, bordered code cards, and selectable code chunks alongside the Copy button.
- **First-run welcome and contextual first actions.** A first launch (no configuration file yet) opens a welcome in place of the empty window: "Make yourself at home.", with **Open a project**, **Connect an agent** (Settings › Agents, where keys go to the system credential store) and **Explore Foyer**, a sample project of plain files created in Foyer's own folder (`onboarding::create_sample`, never overwrites edits; nothing is simulated, whatever is run there really runs). It lists which of Claude Code, Codex and Antigravity are installed, found in the background, and says no agent is needed. Folders are checked before opening (missing, a file, unreadable) with a message that says what to do, and a cancelled dialog changes nothing. The state is saved as `onboarding=pending|skipped|done`: a configuration written before this key (or unreadable) loads as done, so updating never interrupts an existing user; leaving to Settings keeps it resumable; opening any project finishes it. **Settings › General › Show welcome** and the palette's "Show welcome" bring it back. A new session now offers suggestions that only fill the composer (inspect, check status, recent history; instructions appear only when a provider is set up) and run nothing until Enter, so approvals are unchanged. No connectivity check was added: no repository content or network request is involved. The welcome is one quiet column (mark, headline, one ruled list of the three entries with the Open shortcut, the agent list, a way out) that scrolls in a short window and uses only theme tokens. Agent presence is `Detecting`, `Installed` or `Not found`, and "Not found" is only said after a search finished; searches take a ticket (`onboarding::Scan`) so an older result that finishes late never replaces a newer one; a second click while a folder check or the sample is in progress is ignored; opening the sample twice or a folder that is already a project selects it instead of adding a duplicate. Code: `src/onboarding.rs` (no GPUI), `src/workspace/welcome.rs` (state), `welcome_view.rs` (layout), `src/workspace/work/suggest.rs`. Unit and click-through tests were written (`welcome_tests.rs`, `suggest_tests.rs`, `onboarding.rs`); the code passes `cargo check --tests`, but the tests have not been run and the screens have not been looked at.
- **Apache-2.0 open-source licensing and third-party notices.** Added [LICENSE](LICENSE) (`Copyright 2026 ferxalb`), [NOTICE](NOTICE) (including branding/trademark exclusions for `assets/brand/`), [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) (covering vendored `gpui-pre-apple` and `vte`, `gpuicn` v0.13.8 under MIT, Geist/GeistMono and OpenMono under SIL OFL 1.1, Hugeicons under MIT, `MPL-2.0` dependencies with version-specific source locations, and transitive Cargo crates), `license = "Apache-2.0"` in `Cargo.toml` and `benches/retrieval/Cargo.toml`, and a License section in `README.md`.

### Changed

- **Local checking rule.** `CLAUDE.md` now lets the agent run `cargo check`, `cargo clippy` and format checks without asking, so errors such as a missing import are caught before work is reported done. Builds, runs, tests, benches and packaging still need explicit authorization.
- **Roomier window header and content on macOS 26.** The header band is now 44 px (`window_chrome.rs`) with the window controls centered in it through `traffic_light_position`; the left inset is still read from AppKit's zoom button frame. The shared header (`chrome.rs`) has 16 px right padding and 8 px between items, the Work / Terminals switch uses the new shorter `TabsSize::Xs` (`ui/tabs.rs`, `work_page.rs`) so it floats inside the band, and the main pane starts 24 px below the header (`content.rs`). The corner radius stays the system's (no `NSToolbar`). Checked visually on macOS 26; builds and tests run in GitHub Actions.
- **Redesigned first-run onboarding (`src/workspace/welcome_view.rs`, `src/workspace/work/mod.rs`, `src/workspace/welcome_tests.rs`).** Upgraded the welcome screen into a structured 520 px column with brand mark and version badge, descriptive action rows (**Open a project** with shortcut, **Connect an agent** with live `Ready` / `Set up` status pill, and **Explore Foyer**), an **Environment readiness** card showing live built-in agent runtime status (`WorkSurface::provider_summary`) and local CLI presence (Claude Code, Codex, Antigravity) with a **Re-scan** action, an inline `System` / `Light` / `Dark` appearance switcher, and footer keyboard hints (`Palette`, `Settings`). Verified with GPUI click-through tests (`welcome_tests.rs`, 7/7 passing).
- **Updated `KNOWN_ISSUES.md` to v0.0.4+ (`[Unreleased]`).** Replaced the outdated v0.0.2 header and removed resolved or obsolete entries (unselectable timeline text, non-clickable links, missing tables and syntax highlighting, Anthropic-only provider wording, and unrun welcome tests).
- **Agent detection no longer blocks the window.** Looking for `claude`, `codex` and `agy` walked every `PATH` entry on the UI thread while the window was being built, and again on each press of the launcher's re-detect button. It now runs on the background executor right after construction; startup fills only empty slots (a path already known is never replaced) and the manual re-scan replaces the result. Not measured: the walk is a few dozen `stat` calls on a local disk, so the gain shows only on slow or network-mounted `PATH` entries. Checked only with `cargo check --tests`; the tests were not run.
- **New app icon.** `assets/brand/foyer-icon.svg` is the new source artwork (two nested ivory thresholds on a graphite tile) and `foyer.png` its master. `Foyer.icns` is regenerated from it with all ten iconset sizes (16 to 1024 px). The tile sits on the standard macOS icon grid (824 px body with a 100 px margin on a 1024 px canvas) inside a continuous-corner mask, with no shadow baked in, so it fits the icon shape macOS 15 and macOS 26 and later expect. Not yet checked in the Dock of a packaged build.
- **Distribution packages include license and notice files.** Updated `scripts/release/package.sh`, `package_dmg.sh`, `package_linux.sh`, `package_windows.sh`, `package_windows_installer.sh`, and `scripts/release/windows/foyer.nsi` to bundle `LICENSE`, `NOTICE`, `THIRD_PARTY_NOTICES.md`, and font/icon license texts (`Geist-OFL.txt`, `OpenMono-OFL.txt`, `Hugeicons-LICENSE.md`). Extended `scripts/tests/package_test.sh`, `scripts/tests/windows_installer_test.sh`, `scripts/tests/harness.sh`, and `.github/workflows/windows.yml` to verify those files.
- **README redesigned for people installing Foyer.** It now opens with an overview of features, a "Choose your setup" table that says what else each feature needs (agent CLIs, an API key or local server, usage opt-ins, in-app updates) and a platform support table. Install steps follow for each platform, with first-launch warnings in collapsible sections, then a five-minute walkthrough, features grouped by area, updates and rollback, a privacy section, collapsible shortcuts, a FAQ and a short build-from-source section. It now presents Foyer as an agentic development environment built around work sessions, leading with the built-in agent runtime, multi-agent orchestration, the approval model, crash-safe history, repository search with parallel reads, Universal Render and long-session context handling, with terminals and external agent CLIs (Claude Code, Codex, Antigravity) as one capability among several. It covers image attachments, local models, a project status section and the composer mode under its in-app name, **Agent**. Emoji are not used. Docs only; no code changes.

### Fixed

- **Build breaks in CI fixed (Linux test build and Windows check).** The terminal paint module declared its test module `marks_tests` at a path Rust could not find, because `paint.rs` is loaded with `#[path]`; it now points at `paint/marks_tests.rs`. Saving a pasted image used Unix-only file modes (`os::unix`, `.mode(...)`) without a `cfg`, so the Windows build failed; it now uses owner-only modes on Unix and the plain file calls elsewhere. An unused import in the work persistence module was removed. The keyboard test in the session suite still expected ⌘K to open the palette in a focused terminal; it now checks that ⌘K clears instead. `cargo check --tests` passes on macOS; the Windows CI run passed. The welcome test's "Show welcome" click landed below the 1080 px test window (the General page scrolls and that row is last), so the test now scrolls the settings page to its end first. The welcome's appearance-picker test failed once in Linux CI on a click that never reached its button (the same cause, the picker sits below the scroll edge there); it now scrolls first too. Run locally, all 7 welcome tests pass. Run locally in debug, the welcome, ambient and keyboard tests pass (9 of 9). The ambient dither switch is process-wide, and every workspace opened by a test rewrote it from its configuration, so a concurrent test could switch the picture off while it was rendering. The switch is now restored once at startup (`main.rs`, not on each window), and the two tests that change it hold a shared test lock (`dither::switch_lock`). The picture itself is unchanged. Run locally in debug, the dither, ambient, welcome and keyboard tests pass (11 of 11); the full suite was not run locally; the Linux and Windows CI runs for this change both pass.
- **Removed the startup notice about saved sessions written before secrets were masked.** It was noise. Those sessions are still left unchanged and Settings › General › Delete all still removes them. Static edit only; nothing was built or run.
- **Stability fixes for v0.0.5 (written and statically reviewed; builds and tests run in GitHub Actions, so none is claimed to pass yet).**
  - **Secrets split across output chunks** (`src/work/redact/carry.rs`, `src/workspace/work/persist_carry.rs`): saved output keeps per-step, per-stream masking context (the unfinished last line and whether a private key block is open), so the part that completes a secret cut by a read boundary is masked. Characters before the cut that were already saved are not rewritten.
  - **Terminal combining marks** (`src/terminal_view/paint.rs`): zero-width characters stored with a cell (the accent in "e" + U+0301) are now drawn with their base character.
  - **Work header in narrow windows** (`src/workspace/work/header.rs`): the session title keeps a 96 px minimum, and the history note is capped, so the title no longer shrinks to a few characters.
  - **Agent detection at launch** (`src/onboarding.rs`, launcher, New menu, split menu, Settings › Agents): while the first search runs, agents show "Detecting…" instead of "Not found", and the New menu rebuilds when the search starts and ends.
  - **Output gap marker** (`src/work/output.rs`): when restored output exceeds the 10,000-line display limit, the "not kept" marker at the front is no longer the first line dropped.
  - **Independent-sessions test** (`src/workspace/test_support.rs`): waits for each shell to run a probe before sending input, removing a startup race. This is not confirmed as the cause of the one intermittent CI timeout.
  - `KNOWN_ISSUES.md` updated for the above; the release-profile test limitation is now documented with its cause, checked against the pinned GPUI source.
- **Untracked terminals no longer inherit another launch's tracking variables.** A Foyer terminal started from inside a Foyer-launched agent inherited `AETHER_FOYER_LAUNCH` and `AETHER_FOYER_DIR`, so a session with tracking off carried the outer launch's id (and the test `agents_run_unmodified_and_tracking_is_optional` failed whenever run from such a terminal). `terminal::spawn` now removes both before applying the launch's own variables. Verified by that test passing locally.
- **Work timeline text can now be selected and copied with the pointer.** Added `SelectableRichText` (`src/workspace/work/kit/selectable_rich_text.rs`) registered with the window's `TextSelectionLayer` and monotonic `document_order`, and wired selectable text across headings, paragraphs, block quotes, list items, table cells, syntax-highlighted code blocks, user turn prompts (`src/workspace/work/turn_view.rs`), command step headers (`src/workspace/work/steps.rs`), and tool error previews. Verified with real pointer drag-selection and link-click GPUI tests (`selectable_rich_text::tests`, `timeline::tests`, `work::markdown::tests`, `work::highlight::tests`).
- **First CI run of the welcome, and what it found.** Linux CI ran 779 tests: the welcome click-through failed on one (the Settings "Show welcome" button had no test handle: fixed) and the agent-evaluation baseline step could not build its reference commit (the same workflow step on this branch's base is only run by manual dispatch; not caused by this change). The first captures showed the agent rows without icons (brand icons were drawn without a color; they now use the shared `icon_element`), the welcome's "Back to projects" button inset from the column (now aligned) and the theme switch from the palette having no effect while the welcome showed: a hidden project composer could keep the keyboard, so global shortcuts went nowhere. The welcome now takes focus when it appears and returns it to the project view when it goes. Not re-run since these fixes.
- **Release checks for first launch.** `scripts/visual/capture_firstrun.sh` (run by the `Visual capture` workflow) launches the real binary on a virtual display with no configuration and with a configuration from before onboarding existed, captures both, and fails unless the first is saved as `onboarding=pending` with no project and the second as `onboarding=done` with its project intact. `capture_ui.sh` also captures the welcome in dark, light and a compact window. Neither has run yet.
- **Native window corners and controls on macOS.** The window controls (close, minimize, zoom) were moved by hand to a fixed spot 9 pt from the corner, which did not match the corner radius macOS draws. The window keeps AppKit's own title bar, so the corner radius is the system's for a window without a toolbar. The controls are centered in a 44 px header band, and the sidebar and main headers take that height and their left inset (from the zoom button's frame) from the native title bar instead of the fixed 40 px height and 80 px inset. The new `crates/native-titlebar` measures it from AppKit (`contentLayoutRect` and the zoom button's frame). Windows, Linux, full screen and test windows keep the previous fixed values. No toolbar was added: on macOS 26 a toolbar's glass layer takes the clicks meant for the header buttons beneath it. The `Cargo install` workflow now also runs when `crates/**` changes. Not yet built or checked on screen on macOS 15 or 26.
- Two flaky tests that blocked the v0.0.4 release run: the two universal-edit restart tests in `work::store` shared one temp folder (`universal`), so they overwrote each other when run in parallel (the tree test now uses its own); and the cancellation transport probe relied on a 200 ms stall against a 400 ms hold, which a loaded runner could miss before any text arrived (now 800 ms against 3 s; what it measures, the cancel latency after the idle event, is unchanged). Not yet re-run in CI.

## [0.0.4] - 2026-12-06

### Added

- Windows CI workflow (`windows.yml`): `cargo check`, tests, a release build and a `--version` check on `windows-latest`, to list what still assumes Unix. Windows is not supported yet and the workflow has not been run. The planned release format is a signed portable zip.
- Antigravity CLI (`agy`) is a third native agent beside Claude Code and Codex. Foyer detects it, lists it in the new-session menus, palette, project launcher, split menus and Settings, and runs it unmodified through the login shell. It reports no activity or usage to Foyer. It uses the Antigravity brand icon, drawn with its original colors on light and dark themes (other brand icons stay tinted). The mark is a flat-gradient SVG with no blur filters, so it renders quickly. Not yet built or tested in CI.
- Image attachments for agent turns. In Agent mode the composer takes images by pasting (⌘V with an image or image files on the clipboard), dropping files on it, or the Attach button; they show as removable chips with name, size and dimensions. Only PNG, JPEG, GIF and WebP are accepted, decided from the file's bytes (never its extension or clipboard type), at most 8 images, 5 MB each and 20 MB per message, no duplicates, regular files only. The session log records an `image.attached` event with the SHA-256 and metadata, never the bytes; the image itself is stored once, owner-only, in `work/attachments/<sha256>` and re-hashed on every read, so an edited, truncated or missing file is reported to the model as unavailable instead of being sent. Requests send the 8 most recent images as base64 `image` blocks (Anthropic) or `image_url` / `input_image` parts (OpenAI Chat Completions and Responses), before the instruction; older ones are replaced by a note, and each image is charged a fixed 1,600 estimated tokens against the context budget. Images never go to sub-agents or across projects, and a provider receives them only if it declares `accepts_images`; with no agent set up, no folder or an unsupported provider, Send keeps the text and images and says why. The turn row lists what was attached. Contract in `docs/ade/ATTACHMENTS.md`. Unit tests were added for validation, the store, the event codec and reducer, the projection, both OpenAI adapters and the loop with a scripted provider; they have not been run locally (builds run in CI).

- Windows port, second step (written without a local build; nothing below has run in CI yet):
  - **Shells.** `ShellKind` (POSIX, PowerShell, `cmd`, other) now decides flags in one place (`src/terminal/commands.rs`). Without `$SHELL`, Windows opens `pwsh` if installed, else Windows PowerShell, else `cmd.exe`. Terminal tabs, custom commands, work-session commands and the Claude status-line forwarder use the right flags per family (`-NoLogo`, `-Command`, `/D /C`). Agent CLIs launch directly under non-POSIX shells; `.ps1` shims run through a PowerShell host with `-File`.
  - **Processes.** `src/work/process_group.rs` cancels with `taskkill /PID <pid> /T` (`/F` for the forced step) and checks liveness with `tasklist`, with no `unsafe`; helper and work commands start without a console window. Limit: on Windows liveness is that of the leader, so a descendant that outlives it is not noticed.
  - **Paths.** New `src/home.rs`: `%USERPROFILE%` on Windows, `$HOME` elsewhere, used by the config folder, working-directory fallbacks, path display and the Claude settings folder. Agent detection moved to `src/agent_search.rs` and also looks in npm's `%APPDATA%\npm` and `%LOCALAPPDATA%\Programs`, trying `.exe`, `.cmd`, `.bat` and `.ps1` (never the extensionless POSIX shim beside a `.cmd`).
  - **Tests.** Tests and evaluator scenarios that hard-coded `/bin/sh` use `terminal::posix_sh()` (`/bin/sh`, or Git for Windows' `sh` on Windows). Stand-in agent scripts get a `.cmd` shim on Windows. Tests that rely on Unix-only behavior may still fail there; the Windows CI run will say which.
  - **Packaging.** `scripts/release/package_windows.sh` builds `foyer-vX.Y.Z-windows-<arch>.zip` (exe and README). The `Release` workflow builds and uploads it from a Windows job and `sign_update.sh` signs it with minisign and adds a `windows-x86_64` entry to `latest.json` when the zip is present (covered by `scripts/tests/sign_update_test.sh`). The Windows CI workflow also packages it, without signing or publishing. Authenticode signing needs a code-signing certificate that the maintainer must supply.
  - **In-app updater on Windows** (written without a local build; not yet run in CI). The updater now replaces `aether-foyer.exe` as well as `Foyer.app`. `update::install` decides which one is running (`running_install()`; a development build under a checkout's `target` folder is refused). `update::extract_zip` unpacks the verified zip with the same rules as the tar extractor: regular files and folders only, no links, no absolute or `..` paths, bounded entries and size counted from the bytes actually written, files created without overwriting; it also refuses `\`, `:` (drive letters, alternate data streams), names ending in a dot or space and reserved device names. `update::exe` checks the staged program (a plain PE file that answers `--version` with the announced version, run once with a 10 s limit before the swap). `update::swap` is the shared two-rename switch with undo, so the installed file is never left missing; Windows can rename a running `.exe` but not overwrite it, so the new version starts at the next launch, and the previous one is kept for Restore as on macOS. The download keeps the archive format of the published URL (`.zip` or `.tar.gz`). Limit: the retained copy lives in the app's data folder, so an install on another drive cannot update (the first rename fails before anything changes and the error is shown). Tests: fake-file tests that run on every OS (zip rules, truncated and foreign archives, bad executable, links, failed swap with rollback, restore), one Windows-only test that swaps a really running program, and a fixture test that signs a fake update zip with temporary minisign keys and checks a wrong key, a tampered, a truncated and an empty archive before installing the good one. They are wired into the Windows and Linux CI workflows and have not run yet.

### Changed

- **First-install downloads.** Releases now include a macOS `.dmg` (the same ad-hoc signed universal app, with an Applications shortcut; `scripts/release/package_dmg.sh`) and a per-user Windows installer, `foyer-<tag>-windows-x86_64-setup.exe` (NSIS, installs under `%LOCALAPPDATA%\Programs\Foyer` without administrator rights, with a Start menu entry, an Installed apps entry and an uninstaller that leaves settings and projects alone; `scripts/release/package_windows_installer.sh` and `scripts/release/windows/foyer.nsi`). The `.tar.gz` and `.zip` stay as the in-app updater's archives. Neither installer is Developer ID or Authenticode signed. Tests were written but have not run in CI yet: the disk image is built, verified, mounted and run in the macOS package job and checked again from the published release; the Windows installer is silently installed, run, reinstalled and uninstalled on a Windows runner before publishing and again from the published release (`scripts/tests/windows_installer_test.sh`, `published_dmg.sh`, `published_setup.sh`; the manual `Published installers` workflow reruns them).
- **Install with cargo.** `cargo install --git https://github.com/ferxalb/aether-foyer --locked aether-foyer` is now a documented install route (the package declares `rust-version = "1.85"`, a description and the repository). It cannot go on crates.io because the build depends on the vendored patches, which only apply when this repository is the build root. The in-app updater recognises a cargo-installed binary (its root holds cargo's `.crates.toml` or `.crates2.json`) and says to update with cargo instead of replacing it. A `Cargo install` workflow installs from a checkout on macOS, Linux and Windows and runs the result; it has not run yet. Documented in the README and `docs/installation.md`.
- **Release notes.** The `Release` workflow now writes the notes itself (`scripts/release/notes.sh`): a hand-written intro from `docs/releases/<tag>.md`, the commits since the previous release (work lands on `main` without pull requests, so GitHub's generated notes would be empty) and a comparison link. Dry run only: not yet exercised in the workflow.
- **Removed the legacy installer.** Deleted `scripts/install.sh` (the `curl | sh` installer with its install, update, status and rollback commands), `scripts/release/sign.sh`, the SSH-signed `SHA256SUMS` / `SHA256SUMS.sig` release files, their helpers in `scripts/release/lib.sh`, the old installer and signing tests, and the `Legacy` bundle guard in the updater. The release workflow no longer needs the `FOYER_RELEASE_SIGNING_KEY` secrets. Installs made with the old shell installer are now updated in place by the in-app updater like any other copy, instead of being refused. README and `docs/installation.md` describe the disk image, the Windows installer and in-app updates.

### Fixed

- First Windows CI run: the only non-test compile error was a Unix-only symlink in an evaluator scenario, now gated with `cfg(unix)`. Unix-only tests (symlink confinement, file modes, the macOS bundle and archive tests under `src/update`) are compiled only on Unix. Verified in CI: the app now checks, builds in release and reports its version on Windows; `cargo test` there passes 635 tests and fails 76, all that spawn `/bin/sh`, PTYs or process groups (terminal, work runtime, workspace session tests), so shell and process support is the next port.
- Removed three compiler warnings in the agent harness: an unused `Capability` re-export (tests now import it from its module) and a private `Measured` type exposed by the orchestration comparison. No behavior change. Not yet built or tested in CI.

## [0.0.3] - 2026-12-06

### Changed

- OpenAI Responses reuses agent instructions on GPT-6.2. Work history records reported cache-write token counts by lifetime.

- Occasional dialogs open with a short fade and rise. System Reduce Motion removes the rise, and the command palette and project switcher open immediately.

- Project rows collapse and expand their work sessions. Session context menus can archive or delete history, and archived sessions can be reopened and restored from the history palette.

- OpenAI and Anthropic are built into the Agent provider picker. Agents settings configure additional OpenAI-compatible endpoints.

- Agents settings show the active model and the models available for the current endpoint.
  Compatible endpoints keep their own model selection, reasoning preference, and API format.

- The Agent model menu lists the current OpenAI and Claude flagships and retains custom model IDs for each endpoint.

- The Agent composer shows readable model names and lets you select reasoning effort from the model menu.

- The Agent composer footer shows the provider and keyboard shortcuts on one line.
  The model remains visible in the selector, and setup messages can still wrap.

- **End-to-end reasoning efficiency (cut 005.3.9).** The evaluator
  (`--agent-eval --json`) gains an `efficiency` section that compares a reconstructed baseline
  with the current harness on deterministic fixtures: a long coding task through the real loop
  (test, locate, edit, test, with a planted injection note), a 72-turn session under a budget
  with native compaction simulated, and session recovery (live and restored sessions must project
  to the same bytes). It reports verified success, estimated prompt tokens, the byte-identical
  prefix a provider cache could reuse and how often it broke, harness latency, peak RSS where the
  process can read it, and whether the user's authority held and the journal's facts about declined,
  failed and unobserved actions stayed visible. Scenario `E1` gates correctness only (`correctness_gates` in the report):
  both profiles verify the task, authority holds, the current projection keeps every recorded fact and
  a restored session projects like the live one. Requests, tokens, prefix breaks and latency are
  `efficiency_metrics`: reported, never gated. The reconstructed baseline is NOT the pre-Phase II binary: it is
  the current build with Phase II features switched off where a switch exists (serial reads, plain search plus a `read_file` window, and the new `Projector::window_only`,
  which leaves out the journal digest and native compaction). A portable
  `efficiency` subcommand in `benches/retrieval` and `scripts/perf/efficiency.sh` turn the
  retrieval workflows into 120-turn sessions under the real window selection and run on macOS,
  Windows and Linux; the `Retrieval comparison` workflow runs it and adds an evaluator job on macOS
  and Linux. `--live` adds an `efficiency` summary (usage totals, cache read share, verification);
  provider token counts and cache hits come only from there. Production code changes only by
  `Projector::window_only`, which the application never calls. Built and run only in GitHub Actions (nothing locally):
  the `Retrieval comparison` run on `b6236c1` passed on macOS, Windows and Linux (portable benchmark)
  and on macOS and Linux (evaluator, scenario `E1` 5 of 5 gates), and Linux CI passed on the next
  commit. On the fixtures the current harness sent fewer estimated tokens and kept a more stable
  prefix than the reconstructed baseline (72-turn session: 287,384 against 449,469 estimated tokens,
  4 against 13 prefix breaks, 4 of 4 recorded facts visible against 0). Estimated tokens are not
  billed tokens, and no live run was made. See `docs/ade/PERF-005.md`.

- **Native compaction (cut 005.3.7, not yet built or run).** Foyer now asks the providers'
  documented server-side compaction to run, and uses its result. Anthropic: the
  `compact_20260112` edit (trigger 100,000 input tokens, never below the documented 50,000,
  beta `compact-2026-01-12`, joined with other betas); the response's `compaction` block,
  summary delivered in one `compaction_delta`, is recorded exactly as received and sent back
  verbatim with the edit. OpenAI (Responses API on OpenAI's own endpoint only): `context_management`
  with a `compaction` entry (threshold 100,000); the `compaction` item is kept whole (empty
  ones are not) as an `openai_compaction` block and replayed in the place it was produced. It
  is requested only for the models listed as supporting it (Anthropic's 5-series, Mythos and
  Opus/Sonnet 4.6+ ids; `claude-haiku-4-5` is left out because the documentation disagrees
  with itself; OpenAI `gpt-6` and later) and `AnthropicConfig::compaction` /
  `OpenAiConfig::compaction` (`None`) turn it off. The projection treats the latest compaction
  as covering everything before its response, but only for the provider and model that wrote
  it: the opening of that turn and the response onward are sent, earlier turns are not and do
  not count against the budget. Another model, an empty compaction (`content: null`), or a
  session that still exceeds the budget fall back to the window selection, unchanged. The
  journal is never rewritten; the projection is derived from it, live and restored, and
  messages after the compaction keep their signed or encrypted reasoning untouched. Anthropic's
  compaction run is accounted apart: `Usage` gains `compaction_input` / `compaction_output`,
  read from the `compaction` entries of `usage.iterations` (the documentation shows the list
  only in a non-streaming response, so both `message_start` and `message_delta` are read and
  the latest report wins), journaled only when reported, summed per turn, and never added to
  the prompt or output counts or to the estimate comparison (`accounting::compaction_tokens`).
  OpenAI documents no separate compaction usage, so none is reported. The edit and beta header
  are also sent whenever a request carries a compaction block, even with compaction turned
  off, as the documentation requires; the API compacts at its own default trigger (150,000
  input tokens) when none is sent, so the edit then carries a trigger of 10,000,000 that no
  context window reaches. Every `compaction` iteration of a report counts once; the same
  cumulative report arriving in `message_start` and `message_delta` is not added twice, and a
  later report that lists fewer entries does not lower it. OpenAI
  items are replayed in the order produced, the digest after the results that follow the
  compaction, and Anthropic's `tool_result` blocks stay first in their message with the digest
  after them. Verified against the documentation: the request parameters, the `compaction`
  block and `compaction_delta` (`delta.content`), the response-start placement, pruning
  before the latest compaction, and `usage.iterations` entries. Not shown raw by the
  documentation, so unconfirmed: the SSE JSON of a compaction block, the exact fields of
  OpenAI's `compaction` item beyond `encrypted_content` (the item is kept whole), and which
  OpenAI models support it (only `gpt-6` and later are asked). OpenAI's `configuration_update`
  item is only emitted for conversations that contain one, which Foyer never sends. The
  standalone `/responses/compact` endpoint is not used. New tests:
  `compaction_tests.rs` (projection, fallbacks, in-turn compaction, restore) and adapter tests
  beside each provider. Not compiled or run locally (CI only).

- **Evidence-aware context retention (cut 005.3.8, not yet built or run).** When the window
  leaves earlier turns out, the omission note now also carries a bounded digest
  (`src/harness/retention.rs`, at most 1,800 bytes) of what those turns' recorded journal
  established: the user's constraint sentences (lines with words such as must, never, only,
  avoid), actions the user declined or Foyer did not allow, failures and unknown outcomes that
  no later identical call fixed (with the end of the failing output), applied file edits, and
  commands that succeeded. It is derived deterministically from the turns, with no extra model
  call, memory store, dependency or stored data, so a restored session retains exactly what the
  live one did, and it depends only on which turns are left out, so it is stable while the
  window stays put. With a native compaction (cut 005.3.7) the same digest, built from the journal for what the compaction covered, follows the provider's summary and says the journal wins where they disagree. Each line names its turn and call. Constraint lines are keyword candidates, labelled as such, and nothing in Foyer reads them as authority. The digest sits in the note's own block; kept messages and the signed or
  encrypted reasoning in them are replayed exactly as before, and reasoning is never quoted.
  The window reserves the digest's worst case only when a session has something to retain, so
  sessions without such facts select the same windows as before. New tests
  (`retention_tests.rs`) cover each kind of fact, fixed failures dropping out, the bound and
  the budget, identical replay of kept blocks, and restore/request stability. Not compiled or
  run locally (CI only).

- **Context-aware retrieval (cut 005.3.3).** `search_text` accepts optional `context_lines`
  (0–10) and `max_matches` (1–100). Context lines keep their path and line number
  (`path-N- text`), overlapping or adjacent excerpts merge, `--` separates excerpts that are
  not contiguous, and a match past `max_matches` is reported as `[incomplete: …]` and is never
  shown as context. A line over 300 characters is shown around its match, with `…` where it is
  cut; before, a match past the first 300 characters was not shown. Calls without the new
  inputs give the same results as before, except that a cut line now ends with `…`.
  Confinement, exclusions, cancellation and parallel execution use the same paths as before.
  No tools, dependencies or UI were added. A contextual search was added to the parallel loop
  test. In the `Retrieval comparison` run on `e79c582` against `6e8baa4`, searches without the
  new inputs gave byte-identical results on macOS, Windows and Linux, and every parallel width
  matched serial. On identical tasks, one contextual search covered all of the evidence on
  macOS and Windows, against 25–33% for a plain search. Search plus reads also covered it, but
  took 2–16 tool calls and one more model response. Against reading whole files, the
  contextual result was 86% smaller for function bodies around ten call sites and 95% smaller
  for a key inside an 8,400-character line. It was 151 bytes larger for one file's 15
  overlapping functions. Contextual tool time had the lowest p50 of the full-coverage
  workflows on every task. Details are in `docs/ade/PERF-005.md`. Application tests on
  `e79c582`: macOS arm64 and x86_64 passed (511 passed, 8 ignored each, and packaging passed), including the 15 new contextual,
  context and excerpt tests and all parallel and search tests). Linux ran 510 passed and 1
  failed, the unrelated ETXTBSY flake fixed below; the contextual and parallel tests passed
  there. On `09d55b6`, with that fix, the Linux application test step and macOS arm64 CI
  passed; macOS x86_64 was still running when this was recorded.

- **Provider-native reasoning continuity (cut 005.3.6).** Anthropic's
  signed `thinking` / `redacted_thinking` blocks and OpenAI's encrypted reasoning items were
  already logged exactly as received and replayed within a turn; whether a later request could
  replay them depended only on the context window. A request now replays preserved reasoning
  (`src/harness/replay.rs`) only to the provider and model that produced it, taken from the
  turn's recorded `provider` and `model`, so it survives tool cycles and a restore from the log
  but is left out when the session continues with another model or provider. Anthropic thinking
  also stays bound to the context window as before. OpenAI documents that newer models drop
  reasoning items that follow a prefix change, so for `gpt-6.2` and later on OpenAI's own API
  (`Origin::prefix_bound`) an item is replayed only while the context window is the one it was
  produced in, like thinking; earlier OpenAI models, and compatible servers, keep their items
  across a window move. Changes of reasoning effort or tools between turns are also prefix
  changes for those models; the log does not record them per turn, so they are not detected. Only the incompatible blocks are removed from the projection: visible
  text, tool calls and results, the log, approvals and the journal format are unchanged, and a
  restored session projects exactly like the live one. The projection cache re-renders the
  earlier turns when the asking provider or model changes. The conversation stand-in used by
  tests now binds signatures to the model. New tests (`reasoning_*_tests.rs`) cover tool
  cycles, restore, model and provider switches in both directions, window moves and the model
  ids that are prefix-bound. The first version of these tests passed in GitHub Actions (551
  passed); the prefix-bound rule and its test have not been run yet.

- **Cache-aware incremental context projection (cut 005.3.5).** The
  earlier turns of a session are complete, so a turn's model requests now share one
  `Projector` (`src/harness/projector.rs`): each earlier turn's messages and sizes are derived
  once, and the rendered earlier messages are reused byte for byte until the context window
  moves (or the budget or fixed estimate changes). Each request rebuilds only the current
  turn and measures only the messages that changed, so a provider sees the same prefix on
  consecutive requests and thinking blocks bound to it stay valid. Window selection
  (`context_window.rs`) uses prefix sums and a binary search instead of a scan per call,
  with the same results. Journal replay, reasoning blocks and provider adapters are
  unchanged, and `context::messages` keeps its signature as the one-shot form. New tests
  compare the incremental and one-shot projections, the estimate, prefix stability and when
  the earlier turns are re-rendered, and check the search against the old scan. One of them
  failed in GitHub Actions because its turn outgrew its fixed budget by the 40th request; it
  now runs 20 requests (not yet re-run). Three unrelated tests (universal-render store restore twice, one
  terminal output wait) failed once in the same run and passed in the next.

- **Repository workflow rule.** `CLAUDE.md` now forbids creating branches outright (no approval overrides it) and keeps pull requests behind explicit per-action approval.

- **Provider-aware token accounting (cut 005.3.4, not yet built or run).** `Usage` gains
  `reasoning`, the part of `output` that OpenAI reports as reasoning tokens (Chat Completions
  and Responses); Anthropic leaves it unreported. It is journaled only when reported, so
  existing logs encode as before and still decode. `src/harness/accounting.rs` reads usage per
  provider (exact or lower-bound prompt total, non-reasoning output only when both counts
  exist, estimate against reported) and `footprint.rs` measures projections. Projection bytes,
  provider request bytes (built by each adapter) and peak RSS (from the operating system,
  absent where a process cannot read it) are reported apart; the opaque payload's share of the
  estimate is the opaque estimate contribution. New `scripts/perf/accounting.sh` adds a
  portable growth benchmark (10 to 800 turns) to the `Retrieval comparison` workflow for
  macOS, Windows and Linux, and the evaluator reports the same with real adapters; estimate
  against reported stays an opt-in `--live` calibration. Tests cover missing, malformed and
  inconsistent usage, journal compatibility and provider normalization. Context selection,
  the estimate and requests are unchanged. Nothing was compiled or run locally (repository
  rule), so no CI result, measurement or macOS and Windows validation exists yet. See
  `docs/ade/PERF-005.md` and `docs/ade/PROVIDERS.md`.

- **In-app updater.** Foyer checks for updates in Settings › About and can install a signed
  macOS bundle in place. The previous version is retained for restoration and the
  update takes effect on the next launch. Release CI signs the universal archive
  with Minisign and publishes it with `latest.json`. The opt-in release-candidate
  channel checks recent GitHub prereleases. The shell installer retains its SSH signature
  and checksum assets for existing installations.

- **Parallel read-only tools (cut 005.3.2).** Independent reads in one model response
  (`list_files`, `read_file`, `search_text`, `git_status`, `git_diff`) can run side by side,
  up to a bounded width. The gating and ordered result collection follow Codex. Results are
  recorded in proposal order by the loop's thread alone. Edits, commands and every other call
  wait for the reads in flight, then run alone as before. Stop, the turn deadline, approvals,
  repeat limits (counting reads in flight) and crash recovery are unchanged. A read starts
  only while fewer than twice the width are started and not yet recorded, so results waiting
  behind a slow read are bounded (`Window::make_room` replaces `wait_for_room`); Linux CI
  passed with that fix, including all four `parallel_tests`. `scripts/perf/retrieval.sh`
  copies `ordered.rs` into a baseline tree that lacks it. The default width is now 8, the
  larger of the smallest effective widths measured in two `Retrieval comparison` runs on
  GitHub-hosted runners (8 on macOS, 4 on Windows, both runs). Results matched serial byte for
  byte at every width on macOS, Windows and Linux, and the window's tests passed on all three.
  Eight searches in one response ran 2.0–2.5× faster than serial on macOS and 1.8–1.9× on
  Windows; a batch of small reads, or a single call, costs a fraction of a millisecond more.
  Linux and macOS CI (arm64, x86_64) passed with width 8.
  Details are in `docs/ade/PERF-005.md`.

- **Repository retrieval (cut 005.3.1).** `list_files` and `search_text` now walk the
  project with the `ignore` crate (ripgrep's walker). They skip what the repository excludes
  (`.gitignore` inside a git repository, `.ignore`, `.git/info/exclude` and global git
  excludes), keep dotfiles, never enter `.git` and never follow a symlink. A path named
  explicitly is still searched. Search reads each file once and runs one `regex` matcher over
  its bytes. It no longer canonicalizes every file or scans line by line, and non-UTF-8 text
  is searched. `search_text` accepts optional `regex`, `ignore_case` and `glob` inputs;
  existing calls stay valid. Every search result ends with `[complete: …]` or
  `[incomplete: …]` and the reason: match, file, byte or result size limit, files over 1 MiB,
  folders past the 32-level depth limit, or unreadable entries. Skipped entries are counted,
  and only the first three are named. Result paths use `/` on every platform. On Windows,
  drive-relative, rooted and UNC paths and NTFS streams (`name:stream`) are refused. A file
  replaced by a symlink after the walk is not read through it. Cancellation, tool names and
  the event contract are unchanged. Tests pass on macOS arm64, macOS x86_64 and Linux. Portable adapter
  tests pass on macOS, Windows and Linux. In the benchmark against `a4a6ec9`, an absent-string
  search fell from 214 to 6.5 ms p50 on macOS and from 449 to 9.0 ms on Windows. Bytes read
  fell from 4.47 MB to 0.69 MB. A search whose matches lay past the old file limit went from a
  false `No matches` to full recall. Numbers are in `docs/ade/PERF-005.md`.

- `agent.conf` gains optional `provider`, `base_url`, `api`, `openai.model`, `openai.effort`
  and `key_url` lines for the OpenAI-compatible provider; existing files read as before. The
  Anthropic fixture server now records each request path, and the Anthropic request leaves
  out the OpenAI adapter's reasoning blocks from a shared transcript.

- Agent turns share a monotonic time budget across provider streaming and retries,
  approvals, tool execution and journal acknowledgements. A deadline reports budget
  exhaustion separately from Stop. Late approval or durability replies cannot start an
  action, and an expired edit cannot commit a staged file.

- Universal Render now supports version 2 interfaces composed from flat, ID-referenced
  rows and columns, headings, text, charts and bound number controls. Prominent metrics and
  bounded sums of state values or products support a clear total and stage breakdown.
  Version 1 visualizations remain compatible with saved sessions. Each bounded section
  reuses timeline virtualization, and local edits update only sections with dependent values.
- Repository guidance now requires separate, explicit user approval before creating a branch
  or pull request, or reopening a closed pull request. Every run that changes the repository
  must record its notable changes in this Unreleased section before finishing.
- Refined the work layout with a narrower sidebar, a single contextual header and
  top-aligned content at a comfortable reading width.
- Unified the multiline composer with its mode and execution controls.
- Improved command output readability and text selection, with compact layouts for
  smaller windows and the output inspector.

### Added

- **Production integration of agent orchestration (cut 005.4.3).** Agent turns in the Work
  surface now run as the first agent of a tree (`run_root_controlled`); a turn whose model never
  delegates is the single-agent turn it was. A turn that delegates shows an Agents section in the log:
  hierarchy, model, task, standing, reported result and a Stop button per running agent (stops that
  agent and what it started; the turn goes on). It is derived from the journal, so idle agents are
  never polled and a restart shows the same section. `agent.spawned` records the model and
  `agent.ended` the provider-reported usage (both optional on read, event contract version 1); the
  turn's footer sums the turn and every ended agent once. An agent that finishes is shown as
  "reported done (unverified)"; approvals, preconditions, stale-proposal checks and the durable
  record are unchanged. `routes.conf` names cheaper model routes; a route to another server needs a
  `consent` line and is limited to OpenAI-compatible servers on this computer. The evaluator gains
  scenarios O1 to O8 (recursive cancellation, partial failure, conflicting proposals, recovery at every
  record, injection, exhaustion, destination consent, no-delegation equivalence) and an
  `orchestration` report section comparing Phase II single-agent execution with the multi-agent
  path (verified success, requests, reported and estimated tokens separately, prefix reuse, latency,
  concurrency, peak RSS); gates are facts, efficiency numbers are reported, never gated. No live run
  was made, so no provider token counts or cache hits are claimed. See `docs/ade/RUNTIME.md` and
  `docs/ade/EVALUATION.md`. Built and run only in GitHub Actions. Results on the final commit:
  Linux CI 692 of 692 application tests (two reruns were needed for unrelated flakes in
  terminal and writer-restart tests, which also failed on a commit before this cut; the agent
  concurrency test now asserts a floor of three, since the turn's own next request may overlap);
  the macOS workflow (arm64 and Intel tests and builds, universal package) passed; the evaluator passed 28 of 28 scenarios, O1 to O8
  included, and all five comparison gates, on macOS and Linux (including native agent
  cancellation, authority, recovery at 19 cut points and aggregate usage: 11 requests and
  11,000 reported input tokens for the delegated survey, each agent counted once). Two
  defects of the new evaluator were fixed on the way (instructions missing in the tree runner,
  duplicate call ids in O6). Findings, on fixtures only: agent tool definitions add about 4.9 KB to
  every request, and on the three-file survey delegation cost more than it saved (11 requests, 7,639
  estimated tokens and 216 ms against 4, 2,640 and 154 ms on Linux, with a 30 ms scripted latency per
  request), so the harness does not choose delegation for small tasks. Not covered: Windows has only the portable retrieval benchmark (it
  passed); peak RSS was 117 MB on Linux and is unavailable in-process on macOS; no live run.

- **Adaptive agent orchestration (cut 005.4.2).** Agents in a tree can now coordinate
  (`harness::agents`, only inside `run_root`/`run_root_with`; a turn without agents is unchanged
  and refuses the new tools). Six coordination tools: bounded messages (2 KiB, 8 unread per agent,
  64 per tree) delivered as quoted, untrusted tool results appended to the reader's conversation, so
  no earlier context is rewritten; a task board with atomic single-owner claims, dependencies that
  can never form a cycle, and tasks that reopen when their owner ends or is cancelled; shared
  evidence that records its author, verifies its quote and is marked stale when the cited lines
  change; and structured edit and command proposals from descendants. Proposals change nothing: only
  the turn's own agent applies one, as the ordinary `edit_file` or `run_command` call with the same
  user approval, file precondition and durable journal record, one at a time, and a stale proposal
  (file changed, or another proposal applied first) is refused before the user is asked. Descendants
  stay read-only. Agents inherit their parent's provider, model and effort; a caller can configure
  named routes, and a route to another destination is refused unless the user approved that provider at that
  exact endpoint for the turn (approving a name never covers another server of the same kind).
  A task's `complete` is only a report, shown as unverified; the turn's own agent can verify it
  against a proposal that was applied and succeeded. Usage is summed once per agent (`Totals`). Tests cover coordination, conflicting proposals,
  dependency cycles, bounded messaging, authority, cancellation, recovery after a stop at every record,
  routing and usage. The Linux CI run passed with them (685 application tests). The depth-limit test now checks
  that the agent-management tools, not the coordination tools, are withheld at the limit.

- **Recursive agent runtime (cut 005.4.1).** The turn loop can now run as a tree of agents
  (`harness::agents`, started with `run_root`; off for every existing turn, and not wired into the
  workspace). An agent is the same loop over a private, empty conversation with its own
  cancellation. The turn's agent has four typed tools: `spawn_agent` (read-only sub-agent on one
  task, returns at once), `agent_status`, `await_agent` and `cancel_agent`, which only reach agents
  the caller started. One shared budget covers the whole tree: model requests, tool calls, output
  tokens (each request reserves its maximum before it is sent; a response that reports no tokens is
  charged in full), agents started, depth and concurrency. Starting an agent moves a slice out of its
  parent's allowance, and the unused part returns when it ends. Nothing waits for capacity: a start that
  does not fit is refused with the reason, so nested agents cannot deadlock. Descendants are
  read-only: their schemas omit edits, commands and visualizations, and the call is refused again
  when it runs, whatever the model proposes; they never reach the user. Cancelling or expiring an
  agent, or ending its turn, stops its whole subtree, and no agent outlives its turn. The turn
  records `agent.spawned` and `agent.ended` (parent, depth, spawning call, task, outcome, bounded
  answer, charged usage) in the existing event contract version 1; restoring a session records
  `interrupted` for agents that never ended and restarts nothing. Functional tests cover recursion,
  isolation, real concurrency, exhaustion of every budget, cancellation, deadlines, provider failures,
  authority and recovery after a stop at every record. Observing a running agent (`agent_status`, or an
  `await_agent` that times out) draws on a tree-wide limit (24), so polling cannot be unbounded by
  varying the input; collecting an agent that has ended is free. The Linux CI run passed with the new agent tests (632 application tests).

- `foyer-retrieval-bench workflows` and `scripts/perf/workflows.sh`: run identical
  evidence-gathering tasks as search-only, search + `read_file` (whole file or a window per
  match) and contextual search. The report gives evidence coverage, result bytes, tool calls
  and tool latency, and runs as a step of the `Retrieval comparison` workflow. Portable
  contextual conformance tests run in the benchmark crate; its 21 tests passed on macOS,
  Windows and Linux.

- `foyer-retrieval-bench parallel` and `scripts/perf/parallel.sh`: time batches of real
  retrieval calls at concurrency widths 1, 2, 4 and 8, check that results match width 1, and
  report the smallest effective width. It includes one-call batches to show the per-call
  overhead. Runs as a step of the `Retrieval comparison` workflow, which currently fails
  before this step.

- A GPUI-free retrieval benchmark (`benches/retrieval`, `scripts/perf/retrieval.sh`) and a
  `Retrieval comparison` workflow for macOS, Windows and Linux. It compares `search_text` and
  `list_files` with a baseline revision on one shared fixture: p50/p95 latency, result size,
  precision and recall, whether a result's claim of completeness was true, and the files and
  bytes read. Only the adapter call is timed. The benchmark crate also runs portable
  conformance tests for the adapters on all three platforms.

- **OpenAI and OpenAI-compatible providers.** Agent turns can go to OpenAI, through its
  Responses API (reasoning models keep their reasoning across tool calls with `store: false`,
  replayed encrypted), or to any server that speaks the Chat Completions API (Ollama, LM
  Studio, vLLM, OpenRouter and others; the API is selectable per endpoint), chosen
  in Settings › Agents with an endpoint, a model id and an optional key (a server on this
  computer needs none; keys are saved per endpoint in the system credential store and sent
  only over https or to this computer). The adapter (`harness/openai/`) follows the official
  OpenAI SDK: request fields, streamed chunks and usage, error classes, and its retry rules
  (`x-should-retry`, `retry-after-ms`/`retry-after`, bounded exponential backoff with jitter).
  Tool calls are reported only once complete, servers' common deviations are read leniently,
  and the stored transcript stays provider-neutral, so a session can switch providers.
  The Responses request items, stream events, usage and error codes were checked field by
  field against the OpenAI SDK's published types. Design and limits: `docs/ade/PROVIDERS.md`. Written without a compiler available: its unit
  and loopback-fixture tests are pending the CI run, and no live server was tried.
- The optional live evaluation can target OpenAI or a compatible server.

- Linux cloud and remote support: a headless launcher (virtual display, software Vulkan
  fallback, optional loopback-only VNC), a container recipe, Linux tarball packaging with a
  SHA-256 file (unsigned, never published), and `docs/remote.md`. Shell syntax is checked in
  Linux CI. Not yet built or run; verification is pending the CI run.

- Deadline and race fixtures for buffered responses, retries, approvals, journal
  acknowledgements, edits and command cleanup. The Linux performance workflow can compare
  deadline overshoot with the prior kernel.

- Release-performance measurement tooling for the scripted kernel, context projection,
  streaming, cancellation, tools and session replay. The Linux CI baseline collects
  p50/p95 and sample counts alongside Xvfb startup, idle CPU, RSS, GPUI frame preparation
  and build provenance. The opt-in live evaluator reports provider request percentiles.

- A native interactive frame-budget analyzer fixture with a dominant total frame-time metric,
  stage breakdown, budget bar and stage chart. Draw-call and per-call cost controls update the
  analysis locally. On macOS, real control clicks were visually verified to change the total
  from 13.60 ms to 15.20 ms and then 18.00 ms, with matching visualization updates.
- Regression coverage for invalid component graphs, bounded chart samples, deterministic
  ordering, session restoration and locally reactive controls in a long virtualized history.
  A CI comparison workflow measures baseline and candidate CPU frame preparation on the same
  runner, including version 1 and version 2 visualization workloads; results remain pending.
- **Universal Render.** Models can produce interactive visualizations directly in the native
  work timeline. Number controls update dependent values and bars locally, without another
  model request. Visualizations and edited values restore with the session, and controls stay
  usable after the turn ends. The bounded component catalog preserves execution approvals;
  controls cannot invoke commands or file edits. Rendering reuses the existing virtualized
  timeline and updates only dependent rows.
- **Faster work timeline.** Long work sessions stay responsive: only what is on screen is drawn,
  and new output updates only the step it belongs to. While you read earlier work, new output
  no longer moves the view; **Latest ↓** returns to the end. Each recent session reopens where
  you left it. Model answers are shown as formatted text with code blocks (with Copy), and edits
  waiting for approval as a numbered diff. Code, commands, paths and the terminal use the
  OpenMono typeface, with ligatures off.
- **Work sessions.** Projects open on a native work surface. Run shell commands from a
  keyboard-first composer and see each one as a step with its real result: exit code, signal,
  cancellation or a failed start, plus duration and a tail of its output. Standard error is
  marked in the gutter. Longer output expands inline or opens in an inspector with the full
  kept output and process facts.
- Cancellation stops the command's whole process group, escalating from terminate to kill. A
  command is shown as cancelled only after it has really exited.
- An explicit **Shell / Instruct** composer mode. No model provider is configured, so
  instructions are recorded but never sent or run. **Run as command** is the explicit way to run
  one.
- **Run in terminal** re-runs a finished command in a real terminal session. A Work / Terminals
  switch beside the project name (⌘J) keeps existing tabs, splits and agents one step away.
- Work sessions in the sidebar under the selected project, marked running, failed or finished.
  **New session** (⇧⌘N), **Close**, and **Copy log**, which exports the session's versioned
  event log as JSON Lines.
- **Saved work history.** Work sessions are saved on this computer as versioned JSON Lines
  and restored on start, with their commands, output, instructions, timestamps and the
  selected session. Disk work runs off the UI thread. Damaged, incomplete, newer or
  contradictory records are skipped, counted and preserved, never rewritten.
- Commands running when Foyer quits or crashes are restored as **Interrupted**, with the reason,
  and are never re-run or signalled from history.
- **New temporary work session**, a **Save work sessions** setting, per-session **Delete** with
  an inline confirmation, and **Delete all…**. History files are readable only by the owner.
- Command recall with ↑/↓ in the composer, and every session of a project under **Work
  history** in the command palette.
- Projects have a stable identity in the configuration, so history follows a project through
  renames and reordering. Older builds can still read the file.
- A visual capture workflow runs the app on Linux under a virtual display and saves screenshots
  of pull requests for review. These screenshots do not verify how the app looks or behaves on
  macOS.

### Fixed

- Tests that run stand-in `claude`/`codex` scripts no longer fail intermittently on Linux with
  "Text file busy" (ETXTBSY). That happened when another test thread forked while the test
  process still held the new script open for writing. Scripts are now made executable by a
  short-lived `cp` child (`src/test_script.rs`), so the test process never writes the
  executable itself. Seen once as `usage::codex_rpc::tests::missing_binary_and_server_errors`
  in Linux CI on `e79c582`.
- The crate compiles again: the updater change had pasted its pending-update sidebar item into
  the settings "Back to projects" handler in `src/workspace/sidebar.rs`, which failed Linux CI
  on `main`. The handler is restored. With the fix, macOS CI passed on arm64 and x86_64 and
  Linux CI passed (496 passed, 8 ignored each), Linux after re-running one PTY session test
  that had timed out.
- `search_text` no longer reports `No matches` when it stopped at its file limit, or says it
  stopped at 100 matches when there were exactly 100. It also no longer skips files over
  1 MiB without saying so, or cuts its match list in the middle.
- Anthropic endpoint validation no longer accepts a URL whose real host differs from a loopback-looking prefix (for example `http://127.0.0.1:80@host`), so the API key cannot be sent over plain HTTP to a remote host. The provider HTTP agent now also refuses redirects and, for non-loopback endpoints, anything but HTTPS. Covered by new unit cases in `request.rs`; not yet compiled or run (Rust builds and tests run in GitHub Actions).

- The Universal Render performance fixture now completes visualization tools before
  sampling and checks that both contract versions materialize and apply control edits.

- Corrected the historical context-window regression fixture and covered the exact
  token boundaries for retaining history, omitting turns, and exceeding the budget.

- Stopping an Anthropic stream suppresses later buffered events. Command tools check
  cancellation and time limits even while output remains queued. Release measurements
  now record cancellation latency and the resources still active at return and after cleanup.

- Live Anthropic evaluation now requires every fixture task to complete before reporting
  a pass.

- Long agent sessions no longer replay reasoning that the model provider would reject. When
  a session outgrows its context budget, earlier turns are now left out several at a time
  rather than one per turn, and reasoning recorded before the change is not sent again; the
  rest of each response stays. This keeps the conversation valid within a turn, across
  turns and after a restored session, and keeps the prompt cache warm between those
  changes. Regression tests check every request against a stand-in for the provider's
  conversation check; they have not yet run in CI.
- Corrected the visual interaction capture script's outdated **Allow once** click position.
  The script still checks that the fixture file changes only after approval; the full capture
  rerun has not yet been verified.
- Version 2 visualization validation rejects unknown references, duplicate IDs, cycles,
  shared children, unreachable nodes and excessive tree depth or section size before rendering.
- Cancelling a command now stops its whole process group even when the shell exits first and a
  child ignores the stop request. Previously, the step could show Cancelled, or "finished before
  the cancel took effect", while a child kept running.
- A session holding only unsent instructions no longer shows the "finished" mark.
- Truncated command output keeps its end (where errors usually are) as well as its beginning,
  and the truncation survives in the exported log.

- Monospace text in the terminal no longer joins characters into ligatures. `--`, `=>` and
  `!=` now render as typed and stay aligned to the cell grid. This was observed on Linux. The
  fix disables the font features on every platform.
- Leaving Settings with Esc returns the keyboard to the visible terminal or composer.
- The project header truncates a long project path in narrow windows instead of clipping the
  command palette hint.

## [0.0.2] - 2026-12-05

Universal macOS release with a signed in-app updater for standalone copies of Foyer.
Existing shell-managed copies can upgrade with the shell installer.

## [0.0.2-rc.1] - 2026-12-01

First release candidate for v0.0.2, focused on long-running agent sessions.
Opt in with an explicit version; the default installer continues to select stable releases.

### Added

- Signed release-candidate distribution, explicit RC installation and rollback, with numeric RC ordering and upgrades to the corresponding stable release. RCs are marked as prereleases and are not selected by the default stable update command.

- Linux continuous integration that builds the app and runs the test suite on every pull request.
- Session-local permission for remote clipboard writes, with non-modal Allow and Ignore actions. The choice lasts for that session, and keyboard focus returns to it after either action.
- Visible feedback when input cannot be queued or a paste exceeds the input limit.

### Fixed

- Shift-letter events in agent sessions now produce uppercase ASCII even when the platform omits the resolved text or sends an unshifted letter. Layout-provided Unicode and shifted symbols are preserved, with tests that dispatch the raw key event through a live session.

- A busy or hidden agent session can no longer accumulate an unlimited UI event queue. Pending titles and clipboard requests are replaced by their latest values, repeated titles and bells are coalesced, query backlog is bounded, and process-exit notifications have a reserved slot.
- Event delivery never waits for UI queue capacity while the VT state is locked. The UI yields between event batches during bursts.
- The input queue now enforces its 8 MiB byte limit even when empty, including bytes in flight. Excess input is rejected as a whole, and small writes share queue storage.
- The pinned VT parser now limits an OSC buffer to 2 MiB, discards oversized commands completely and resumes parsing after their terminator. Remote clipboard text is limited separately to 1 MiB.
- Application source now forbids unsafe Rust; dependencies remain outside that restriction.
- A session-restart test now waits separately for process exit and final PTY output, which arrive on independent threads.

- Keyboard shortcut hints, tooltips and the Shortcuts settings now show Ctrl-based keys on Linux instead of macOS ⌘ symbols.
- The fallback shell now prefers bash on Linux, and uses the system command interpreter on Windows without passing it a POSIX-only login flag.
- The UI test suite now passes on Linux: tests use each platform's real key bindings instead of macOS-only chords.

### Validation

- The runtime foundation in commit [`8c7dde7`](https://github.com/ferxalb/aether-foyer/commit/8c7dde715cd0c39158176935b325d4c8738393d9) passed 175 application tests and 55 VT parser tests on Linux, macOS ARM64 and macOS Intel, plus release builds and universal macOS packaging and installer-tooling checks.
- One Linux CI attempt timed out waiting for output in the independent-sessions test. The same commit passed on retry; the cause remains unidentified and is tracked in [Known issues](KNOWN_ISSUES.md).
- No new startup, memory-footprint or input-to-screen benchmark accompanies these changes. Existing performance figures remain historical measurements.
- These changes add no session expiry or automatic process restart. Quitting Foyer still stops running processes.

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
