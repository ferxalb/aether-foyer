# CLAUDE.md

This file provides guidance to Claude Code (claude.ai/code) when working with code in this repository.

## What this is

"AETHER Foyer" (crate `aether-foyer`): a native, project-first desktop shell in pure Rust on GPUI + gpuicn components. The current version is v0.0.1, the first release, distributed as a universal macOS binary. It includes an integrated terminal: real PTYs (`portable-pty`) feeding the `alacritty_terminal` VT engine, drawn with GPUI. Deliberately out of scope for now: a custom VT parser, agent SDK integration, command blocks, databases, daemons, web runtime, custom renderer. Keep it that way unless asked.

## Commands

```sh
cargo build --release          # shipped binary (thin LTO, strip, panic=abort)
cargo run --release
cargo test                     # use debug; see below
cargo test config              # single module; or: cargo test workspace::tests::state_persists_and_restores
AETHER_DEMO=1 cargo run --release   # sample projects, never touches the real config
```

- `cargo test --release` fails 15 generated `src/ui` tests (gpui only records `debug_bounds` selectors with `debug_assertions`). Known, unverified against pinned GPUI source; see `KNOWN_ISSUES.md`. Don't "fix" by editing assertions.
- Release builds are slow (full GPUI dependency rebuild when profile settings change); avoid needless profile experiments.
- Inspection env vars: `AETHER_DEMO=palette|settings|appearance|new|remove|menu|folder|terminal` opens that surface at startup; `AETHER_TIMING=1` prints first-frame time; `AETHER_CONFIG_DIR` relocates the config.
- `AETHER_TERMINAL_TIMING=1` logs cumulative PTY-to-GPUI canvas throughput and paint CPU time per output frame. Run a finite output workload in a visible terminal; elapsed time includes UI scheduling, grid snapshot, shaping and scene construction, but excludes GPU presentation. The core benchmark remains PTY/VT only. Timing is disabled by default and creates no timers.
- Recorded warm-start performance: 353 ms p50 to first presented frame, 0.0–0.1% idle CPU and ~32 MB footprint (see README methodology). These are development measurements, not a fresh v0.0.1 benchmark. Tracked agent sessions use polling; idle measurements exclude them.

## Architecture

- `src/main.rs` loads `Config`, builds `WindowOptions` from saved bounds (sanity-clamped), and calls `ui::app::run` with `Workspace::new`.
- `src/workspace.rs` holds nearly everything: one `Workspace` view owns projects, search/name inputs, the command palette (`CommandState`), two `DialogHandle`s (palette, and one reusable modal switched by the `Modal` enum: Create/Rename/Remove), sidebar state, and the settings page (`Option<Section>` swaps the sidebar and main pane). Each project owns its right-click `MenuState` entity (rebuilt in `build_menu`; handlers use a `WeakEntity<Workspace>` because `MenuItem::on_click` only receives `&mut App`).
- `src/config.rs`: dependency-free `key=value` file, atomic write (temp + rename). Persistence is driven from `render` via `persist_if_changed`: it compares `snapshot()` to `last_config` and schedules a debounced save; `on_app_quit` saves synchronously. Window bounds arrive through `observe_window_bounds`. Demo mode sets `config_path = None`.
- `src/terminal.rs` (no GPUI): `Core` = one PTY + one `alacritty_terminal::Term` behind a mutex, a reader thread (PTY → VT) and a waiter thread (exit status). The UI is woken through an `async_channel`; `Wakeup` is coalesced until the view paints (`take_dirty`), so idle and hidden sessions cost nothing (no timers). Answers to terminal queries (`Event::PtyWrite`) go straight back to the PTY. `agent_command` runs agent CLIs unmodified via `$SHELL -l -i -c 'exec "$0" "$@"'`.
- `src/terminal_view.rs`: `TerminalView` entity. Paints from a `canvas` (backgrounds merged per row, text runs pinned to the cell grid with `force_width`), resizes the PTY from the canvas bounds, maps keys (`key_bytes`), mouse reports, wheel, selection and paste. ⌘-chords never reach the process; Tab/Shift-Tab are bound to `SendTab`/`SendBackTab` in the `Terminal` key context because the global gpuicn `tab` binding would otherwise steal them.
- `src/workspace/terminals.rs`: sessions per project (`TermSession`), tabs, launch/restart/close. `src/agent.rs` is now only detection plus the *optional* Claude Code hook tracking; a session has a `launch_id` only when tracking was on, and tabs show status only from real hook data (never a guessed state).
- Sessions (`src/workspace/terminals.rs`): process facts (PTY state, pid, exit code) and provider-reported activity (Claude hooks only) are kept apart in every surface, including the inspector. Hook logs are refreshed incrementally for *tracked sessions of all projects* (`agent::refresh_tracked`, stat-before-read); the poll timer exists only while a tracked process runs (1.5 s busy, 5 s idle) and works with Settings open. `sync_attention`/`sync_new_menu` run from `render` and touch their menus only when their inputs changed. Closing a live session and removing a project with live processes both confirm (`request_close_session`, `request_remove_project`); `close_session` is the unconditional path. Tracking setup failure never blocks an agent launch.
- Split panes: `src/panes.rs` (no GPUI) is a binary tree of leaves, each showing one session id; `Workspace::layouts` holds one only while a project is split (none = the single-terminal layout, so that path is unchanged). Invariants: a session is in at most one pane; the focused pane always shows `active[project]`; a layout with one pane is dropped (`collapse_if_single`). Panes never own sessions, so moving, hiding (`close_pane`) and maximizing never touch a PTY; `close_session`/`drop_sessions_of` remain the only things that kill. `src/workspace/splits.rs` has the operations, rendering (nested `ui::resizable::Resizable`; each split measures its extent in a canvas so pixel drags become ratios) and the pane context menu (not offered while the program has mouse reporting on). Tabs call `select_session`, which focuses the pane showing the session or puts it in the focused pane; new sessions launched while split do the same unless `pending_split` is set (`split_new`). Terminal find lives in `TerminalView` (`FindState`, floating bar, `Core::search`/`reveal`); `Find` is bound to ⌘F in the `Terminal` key context, so the project search moved to ⌘⇧F. Moving focus into the find `Input` means keys bubble through the terminal's own `on_key_down`; it ignores them unless the terminal's handle itself is focused. `AETHER_DEMO=split|splitmenu|splitfind|splitzoom` show the layouts.
- Usage Observatory: `src/usage/` (no GPUI) holds the model (`mod.rs`: `Quota`, `QuotaState`, account vs session types), Claude status line parsing and `--statusline` mode (`claude.rs`; payload stored per launch as `sessions/<id>.status.json`, read with stat-before-read through `refresh_sessions`), existing-`statusLine` detection and the per-launch settings file (`claude_settings.rs`; never replaces a user/project/managed status line, no `refreshInterval`), the read-only Codex app-server client (`codex_rpc.rs`: only `initialize`, `initialized`, `account/read`, `account/rateLimits/read`; always killed and reaped) and parser (`codex.rs`), `store.rs` (last known snapshots, independent of terminals), `cache.rs` (`usage-cache.json`) and `present.rs` (what a quota row says: current/stale/expired). Workspace side is `src/workspace/usage_*.rs` (state hook `Workspace::usage`, launch settings, view, inspector section, settings switches, demo). Account quotas are never summed; unreported values are `None`, never zero. Opt-ins: `usage_claude` (default off) and `usage_codex`. `AETHER_DEMO=usage|usagestale` show fixtures and never start a helper. Tests use stand-in `claude`/`codex` scripts only.
- Work sessions (ADE milestone 001; see `docs/ade/`): `src/work/` (no GPUI) holds the versioned event contract (`event.rs`), the session reducer (`session.rs`, `apply` is the only mutation), bounded output (`output.rs`), the `Local` environment (`environment.rs`: login shell `-l -c`, stdin null, own process group) and the runtime (`runtime.rs`: readers + waiter, bounded channel, cancel = TERM then KILL to the group via `/bin/sh kill`, since `unsafe` is forbidden). `src/workspace/work/` is the `WorkSurface` entity (one per window, owns all work state; `Workspace` has only the `work` field) and `src/workspace/work_page.rs` the hooks: project page with Work/Terminals views (`ProjectPage` key context, `ToggleWorkTerminal` ⌘J / ctrl-shift-j, `NewWorkSession`), header switch, sidebar rows, palette, `work_visible`/`focus_work`/`release_hidden_composer`. `select_session` switches a project to its terminals; `visible_terminal(cx)` returns `None` while the work surface shows. Instructions are never executed (no provider). Tests: `src/workspace/work/tests.rs` (real clicks/keys, real `/bin/sh`).
- `src/workspace.rs` is now a 4-line shim; the old god-file lives in `src/workspace/root.rs`. Treat `root.rs` and `terminals.rs` as frozen.
- `src/ui/` is **generated gpuicn v0.13.8 source** (editable, but prefer `gpuicn status|diff|add <component>`). Don't restyle it ad hoc; compose these components. `#[allow(unused_imports, dead_code)]` is applied to `mod ui` only, so warnings in your own code still show.

## Public docs rules (mandatory)

`README.md`, `KNOWN_ISSUES.md` and any other file a user or visitor reads are public.

- **Never put machine or personal details in them**: CPU/RAM/disk model, OS or toolchain versions, hostnames, usernames, home-directory paths, emails, or anything that identifies the author's machine. Describe benchmark results generically ("a desktop-class machine") and say numbers vary with hardware.
- **Never put debug/inspection env vars or raw dev commands in them** (`AETHER_DEMO`, `AETHER_TIMING`, `AETHER_CONFIG_DIR`, `target/release/...` paths). Those live only in this file. Public docs may show `cargo build --release`, `cargo run --release`, `cargo test`, `cargo bench --bench core` and the production installation, update, rollback and public-key verification commands documented in `docs/installation.md`. Keep raw development-only commands here.
- Before finishing any docs edit, grep the public files for the above and remove hits.

## Modularity rules (mandatory)

Every feature, integration and fix is built as small modules, components and sections. Never as more lines in a file that is already big.

- **Size limits.** A source file stays under ~400 lines (tests included), a function under ~60, a `render_*` function under ~80. If a change would push a file past that, split it first, in the same change.
- **`src/workspace.rs` and `src/workspace/terminals.rs` are frozen.** They are already too large. Do not add new features, menus, dialogs, render code or tests to them. New code goes in a new file under `src/workspace/<feature>.rs`. Touching the big files is limited to a thin hook: one field, one `mod` line, or one call into the new module. When you work in them, move code out rather than adding to it.
- **One responsibility per module.** State and rules that need no GPUI (like `panes.rs`, `terminal.rs`) are separate from rendering and from menus. Menus, dialogs, the palette, settings sections and tab/pane rendering are each their own module or component, never inlined into a god-view.
- **Tests live beside the code they test**: `src/workspace/<feature>/tests.rs` or `#[cfg(test)]` in the feature's own file. Shared helpers (`open`, `draw`, `launch`, `script`) go in `src/workspace/test_support.rs`. Do not append tests to `workspace.rs`.
- **State is owned where it is used.** Do not put a new field on `Workspace` for something one component owns. Give the component or entity its own state. Never share one entity (a menu, a dialog) across several rendered copies; each copy gets its own.
- **Compose, don't copy.** Reuse the `src/ui` components and existing helpers before writing new ones. Two similar blocks become one function.
- **Plan before code.** For anything larger than a small fix, say which files you will create or change and why, and keep each diff reviewable. A change that adds more than ~200 lines to one file is wrong. Split it.
- **Test the real path.** A test must go through the same input the user uses (mouse clicks on real element bounds for menus and buttons, not only keyboard or direct method calls). A feature is not done because a simulated shortcut passes.

## Shared design system (mandatory)

- **Use the global theme as the source of truth.** Define shared visual tokens in `assets/theme.css` and consume them through `UiTheme`. GPUI imports supported CSS variables; it does not apply browser CSS selectors. When a new token is needed, wire it into the theme importer and verify it is consumed.
- **Compose shared components.** Use `src/ui` components and their standard sizes and variants for buttons, navigation, inputs and other controls. Do not independently restyle each instance or force compact sizes to make a screen fit.
- **Keep spacing consistent.** Derive padding, margins and gaps from `theme.space(...)` and the global `--spacing` token. Give navigation rows and footer actions clear separation. Put repeated layout rules in the shared component or a reusable layout helper, rather than copying pixel values across screens.
- **Fix consistency at the shared source.** Changes to common colors, typography, radii, control sizes and interaction states belong in the theme or shared component. Screen-specific layout is allowed when the content requires it, but must use the same tokens. Document any necessary fixed-pixel exception beside the code.
- **Verify shared changes across consumers.** Check affected navigation, settings and project views, including light/dark themes and keyboard focus. Preserve accessibility and existing interaction behavior when adjusting visual defaults.

## Gotchas learned the hard way

- Dialogs and menus give focus back to nothing on close, which silently kills global shortcuts. `focus_back` (via `Dialog::on_open_change`) re-focuses the root `focus` handle; keep that wiring when touching dialogs.
- Dialogs grab focus while mounting, so moving focus into their field must happen after the first rendered frame (`focus_modal_field` / `focus_palette_field` flags consumed in `render`), not in the open call.
- Key bindings use `cmd-` on macOS and `ctrl-` elsewhere (`m!()` macro); `secondary-` is not valid in `KeyBinding::new` (it panics at startup) but is valid for `Kbd`/`CommandItem::shortcut`.
- `ui::button::Button` is not the base button the `tooltip` helper expects; icon buttons with tooltips use `style_button(gpui_kit::base::Button::new(..), ..)` (see `icon_button`).
- `Workspace` tests (`src/workspace.rs`) use GPUI's test context (`simulate_keystrokes`, `simulate_input`, mouse events) because OS-level keystroke automation is blocked in this environment; extend them rather than relying on manual launches for keyboard/focus behavior.
- `src/ui/radio_group.rs` is installed only because `field.rs`'s generated tests import it; don't remove it.
- **Text/icons/menus missing while backgrounds still draw = Metal sprite cap, not a UI bug.** Stock `gpui-pre-apple 0.3.12` reads sprite/quad arrays from `constant` buffers; past ~512 monochrome sprites (64 KB) in one frame the rest are dropped silently (text cut mid-string, button labels and popups blank, layout still correct). Fixed by the vendored `vendor/gpui-pre-apple` + `[patch.crates-io]` in `Cargo.toml` (`device const`; see its `PATCHED.md`). Never remove the patch or restyle components to "fix" blank text; to diagnose, count `scene.monochrome_sprites` per frame. Re-check on any GPUI/gpui-pre bump.
- Workspace tests that spawn PTYs call `cx.executor().allow_parking()` (see `open` in `src/workspace.rs`), otherwise the GPUI test scheduler rejects wakeups from the PTY threads as non-deterministic. They use `/bin/sh` through `Workspace::shell` and tiny scripts standing in for `claude`/`codex`; never launch the real agents in tests (paid requests).
- `alacritty_terminal`/`portable-pty` have no GPUI dependency and resolve beside the pinned `gpui-pre 0.3.12`. Do **not** add `gpui-terminal` (it depends on crates.io `gpui`, a second runtime).
- The macOS menu bar only exists if the app calls `cx.set_menus` (`install_menus` in `workspace.rs`); without it ⌘Q and the Edit menu don't work. Keep `Quit` wired there.

## Visual verification on Linux (dev only)

GPUI renders on a headless Linux VM through Xvfb plus Mesa lavapipe (software Vulkan; `apt-get install xvfb mesa-vulkan-drivers xdotool imagemagick` plus the libraries in `.github/workflows/linux.yml`). `sh scripts/visual/capture.sh target/debug/aether-foyer <out>` launches the real binary with a temporary `AETHER_CONFIG_DIR` pointing a project at this checkout, types and clicks with xdotool, and writes screenshots; the `Visual capture` workflow uploads them as the `visual-review` artifact. X11 keystroke automation works there, unlike on the maintainer's Mac. Linux screenshots never establish macOS behavior.

## Build execution

- Do not run local builds or tests that compile code on the maintainer's machine. Use GitHub Actions for Rust builds/tests and the macOS packaging/installer integration tests. Local syntax checks and static inspection are permitted.

## Release integrity (mandatory)

- End-user macOS distribution uses `scripts/install.sh` and the universal app from `scripts/release/package.sh`. Preserve artifact SSH verification with the embedded key before extraction, version checks, complete staged activation and retained rollback builds. `scripts/release/sign.sh` runs in CI and never uploads or publishes. Release tooling is POSIX `sh` only: do not reintroduce Python or other runtimes.
- Never bypass release verification, silently rotate the trusted key, downgrade through update, overwrite an unmanaged installation, stop user sessions, or remove rollback builds as part of installation.
- Before releasing distribution changes, run installer tests in GitHub Actions with temporary SSH keys and signed universal fixture archives, including invalid or missing signatures, failed activation, concurrent installs and rollback integrity. Never use the production signing key or real installation directory for tests.
- Releases are produced only by the `Release` workflow when a version tag is pushed. It signs with the release key held in the Actions secret `FOYER_RELEASE_SIGNING_KEY` (the key pinned in `install.sh`) and creates the release with archive, manifest and signature together. Never commit key material, never replace published assets, never move tags, and do not create or publish releases by hand.
