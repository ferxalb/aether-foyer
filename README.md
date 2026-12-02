# AETHER Foyer

<img src="assets/brand/foyer.png" width="96" alt="Foyer logo: an open doorway and terminal prompt" />

**A fast, native desktop app that organizes your work around projects.**

Foyer is the front door: you keep a list of your projects in a sidebar, jump between them in a keystroke, and each one opens into its own clean workspace. It is a real desktop application, not a web page in disguise. It shows its first frame in roughly a third of a second, sits at about 0% CPU when idle and uses about 32 MB of memory. Measured numbers are in *Performance* below.

**Latest stable version: v0.0.1.** This version includes project management, integrated terminal tabs, split panes, scrollback search and optional Claude Code/Codex integrations. Distributed as a universal macOS app; see the [changelog](CHANGELOG.md).

**Release candidate: v0.0.2-rc.1.** This preview focuses on long-running agent sessions: bounded runtime buffers, non-modal input feedback, permission for remote clipboard writes and a fix for uppercase input with Shift. Install it by explicit version using the [RC instructions](docs/installation.md#release-candidates); the default installer stays on stable releases. See the [changelog](CHANGELOG.md) and [known issues](KNOWN_ISSUES.md).

Foyer starts your installed `claude` and `codex` through your login shell, preserving their existing sign-in, permissions and usage limits.

## Who it's for

People who juggle several projects and want one quiet, keyboard-friendly place to switch between them, without a heavy app slowing the machine down.

## What you can do

- **Keep a list of projects.** Create one by name, or open any folder on your computer with the native folder picker.
- **Switch instantly.** Click a project, search it from the sidebar, or press ⌘K and type part of its name.
- **Manage projects with a right-click.** Open, rename, reveal in Finder, copy the path, or remove it. Removing only takes it out of the list; your files are never touched.
- **Use the command palette (⌘K).** One search box for every action: new project, open folder, toggle the sidebar, settings, theme.
- **Make it yours.** Choose System, Light or Dark in Settings, resize or hide the sidebar, and choose whether project paths are shown.
- **Pick up where you left off.** Your projects, selection, preferences and window position are restored every time you launch. Each project also offers to restore its saved terminal tabs, names, order and split layout. Review the commands before starting fresh processes.

## A quick tour

1. Launch Foyer. With no projects yet you see a clean empty workspace.
2. Press **⌘N** (or the **+** in the sidebar) and name your project, or press **⌘O** to open an existing folder.
3. Your project appears in the sidebar and opens in the main area.
4. Press **⌘K** any time to run a command or jump to another project.
5. Press **⌘,** for Settings, and **Esc** to go back.

## Keyboard shortcuts

| Shortcut | Action |
| --- | --- |
| ⌘K | Command palette |
| ⌘N | New project |
| ⌘O | Open folder |
| ⌘B | Show or hide the sidebar |
| ⌘F | Find in the focused terminal's scrollback (⌘G / ⇧⌘G for next / previous) |
| ⇧⌘F | Search projects |
| ⌘D / ⇧⌘D | Split the focused pane right / down with a new shell |
| ⌃⌘ + arrows | Move focus to the neighboring pane |
| ⌃⇧⌘ + arrows | Move the focused session into the neighboring pane (swaps places) |
| ⌃⌥⌘ + arrows | Resize: move the nearest divider |
| ⌘] / ⌘[ | Next / previous pane |
| ⇧⌘↩ | Maximize the focused pane, or restore |
| ⌥⌘W | Close the pane (its session keeps running as a tab) |
| ⌘, | Settings |
| Esc | Close a dialog, palette or menu; leave Settings |

On Windows and Linux, the intended primary modifier is Ctrl instead of ⌘; these platforms remain unverified. The sidebar also works with the arrow keys, Home and End.

## Split panes

Split a project's terminal with ⌘D (side by side) or ⇧⌘D (stacked), or right-click a terminal. Each pane is an independent terminal with its own focus; the unfocused ones are veiled slightly instead of framed, and there are no per-pane headers, so the terminals keep the room. Drag a divider (or use the keyboard) to resize.

- **Sessions never restart.** Moving a session between panes, hiding it with *Close pane*, maximizing a pane or showing it again only changes what is on screen; the process keeps running. Closing a *running* session still asks first.
- **Tabs still list every session.** Clicking a tab that is already visible focuses its pane; clicking a hidden one shows it in the focused pane. A tab's right-click menu can show a session to the right of, or below, the focused pane.
- **Find (⌘F)** opens a small bar in the pane's corner. It searches the whole scrollback (lower-case ignores case, a capital makes it exact), highlights matches and jumps between them with Enter / ⇧Enter. Esc returns to the terminal.
- A program that turns on mouse reporting (vim, htop) keeps its right clicks; use the tab menu, the palette or the shortcuts for pane actions there.

## Usage

Open **Usage** from the sidebar footer, ⌘⇧U or the palette. It shows account limits per provider, with a progress bar, the time to reset, the source and how old the observation is. Values past their reset time show as expired. Account limits come from provider reports and are never summed; session costs are provider estimates.

- **Claude Code** (Settings › Agents › *Claude Code usage*, off by default). New Claude Code sessions started from Foyer report model, effort, context use, subscription limits and Claude Code's own cost estimate through a status line Foyer adds with `--settings`. If you, a project or your organization already set a status line, it is kept and nothing is collected. Context is a snapshot at the last report, not tokens used. Costs are estimates and are never added together.
- **Codex** (Settings › Agents › *Codex usage*, on by default but only acts when you refresh or open Usage with stale data). Foyer asks the installed Codex app-server (`account/read`, `account/rateLimits/read`) for your account limits and shuts it down. It uses Codex's existing sign-in, never reads credential files and never starts a model request.

Last known values survive closing terminals and restarts (`usage-cache.json`, next to the config).

## Performance

Previously measured on a desktop-class machine running macOS, release profile (thin LTO). These are development measurements, not a new benchmark of the final v0.0.1 build. Numbers vary with hardware. Reproduce the core numbers with `cargo bench --bench core`.

| Measure | Result |
| --- | --- |
| Launch to first presented frame (warm, 40 launches, p50 / p95 / p99) | 353 ms / 378 ms / 380 ms |
| Idle CPU | 0.0 to 0.1% (no tracked agents running) |
| Memory | 32 MB footprint (`top`), 69 MB RSS (`ps`) |
| Binary | 15.4 MiB, stripped |
| Keystroke to parsed output and UI wakeup (PTY echo, p50 / p99) | 14 µs / 18 µs |
| `Core::write` on the UI thread (p50 / p99) | 0.1 µs / 0.6 µs |
| 4 MiB paste into a child that is not reading | 2 ms, UI never blocks |
| Walking a 200x50 grid under the VT lock (p50) | 23 µs |
| Scrollback find, 10,000 lines (p50 / p99) | 3.6 ms / 4.0 ms (was 17.3 ms / 63.8 ms) |
| PTY + VT throughput (`cat` of a 32 MiB file) | 53 MB/s |

What these do and do not say:

- The core numbers cover everything Foyer controls between a key press and a repaint request. They stop before GPUI draws the frame and before the display scans out, so they are not end-to-end input latency, and no desktop app on a 60 Hz display can show a first frame in under 1 ms. The honest target is "work per event stays far below one 16.6 ms frame", which the table shows.
- Startup was profiled. The native menu bar cost about 100 ms inside the operating system, so Foyer now installs it right after the first frame is on screen (before: 472 / 500 / 529 ms). What remains is mostly window and graphics setup in the platform. The earlier 180 to 230 ms baseline is not met on this metric.
- Startup method: warm launches only (a cold start was not measured), 40 launches alternated with the previous build on an idle desktop-class machine, timed from process start to the first frame being presented, release profile. Key-to-screen latency was not measured.

## Your data

Foyer stores your project list, preferences and window position in a local text configuration file, replaced atomically on save. Optional usage integrations also save a local cache; Claude Code tracking and usage can create session logs, status snapshots and integration settings beside the config. Prompts and tool inputs are not recorded in the activity logs.

In v0.0.2-rc.1, a session must be allowed before it can write to your clipboard; that choice lasts only for that session. Clipboard requests never pause the running agent. Oversized or queued input that cannot be accepted is reported in the session.

Foyer has no separate account or database. Agent sessions use the installed providers' clients and may access their services. The binary installer accesses GitHub to discover and download releases and verifies them with the embedded public signing key.

- macOS: `~/Library/Application Support/AETHER Foyer/config`
- Linux: `~/.config/AETHER Foyer/config`
- Windows: `%APPDATA%\AETHER Foyer\config`

To reset preferences and projects, quit Foyer and delete the config file. To also clear usage and activity data, remove its containing Foyer configuration directory. Running terminal processes stop when you quit. Saved tabs and split layouts can be restored from the project launcher; this starts fresh processes in the project folder. Previous scrollback, shell directory changes and agent conversations are not restored. Custom command text is saved only while Remember custom commands is enabled. Use “Forget saved sessions” to discard a saved workspace.

## Install and run

macOS distribution uses a **universal app for Apple silicon and Intel**, with no Python, Rust, Git or Xcode required by users. Installation and updates download signed, precompiled release archives.

Install the latest published universal release:

```sh
curl -fsSL https://raw.githubusercontent.com/ferxalb/aether-foyer/main/scripts/install.sh | sh
```

The same command installs a first time and updates later, always to the latest published release. Use `-s -- status` or `-s -- rollback` for inspection or recovery. The [installation and release guide](docs/installation.md) explains the release requirements, verification and installation paths.

For source development, clone this repository and run it with the [Rust toolchain](https://rustup.rs):

```sh
cargo run --release
```

Builds and compilation tests for distribution run in GitHub Actions. Linux builds and unit tests run in CI; its full desktop behavior remains unverified. Windows remains unverified. Both are outside the current binary release pipeline.

## What's not here yet

- Command blocks, regex search in scrollback, IME composition, the kitty keyboard protocol and Sixel/image graphics in the terminal
- Agent SDK integration (optional Claude Code activity tracking uses documented hooks only)
- Apple Developer ID signing and notarization, Windows installation and an in-app updater

## For contributors

Foyer is pure Rust built on [GPUI](https://www.gpui.rs) with [gpuicn](https://karyalabs.dev/gpuicn/) UI components. No web runtime and no custom renderer.

```text
src/main.rs        entry point, window options, config loading
src/workspace.rs   app shell; feature modules live in src/workspace/
src/panes.rs       the split-pane tree (pure data, unit tested)
src/config.rs      atomic plain-text configuration
src/ui/            gpuicn components (generated source you can edit)
assets/            Geist fonts and the theme (theme.css)
```

- Run tests with `cargo test`. GUI tests rely on debug instrumentation; see [KNOWN_ISSUES.md](KNOWN_ISSUES.md) for release-profile limitations.
- Manage generated components with the gpuicn CLI.
