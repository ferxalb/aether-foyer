# AETHER Foyer

**A fast, native desktop app that organizes your work around projects.**

Foyer is the front door: you keep a list of your projects in a sidebar, jump between them in a keystroke, and each one opens into its own clean workspace. It is a real desktop application, not a web page in disguise. It shows its first frame in roughly a third of a second, sits at about 0% CPU when idle and uses about 32 MB of memory. Measured numbers are in *Performance* below.

> **v0.5.** A Usage view (sidebar footer, ⌘⇧U, command palette) shows what Claude Code and Codex report about your account limits, with reset times and how fresh each value is. Both adapters are optional and read-only; see *Usage* below.
>
> **v0.4.** Terminals split into panes, horizontally or vertically, and every pane can search its scrollback. See *Split panes* below.
>
> **v0.2.** Each project now opens into an integrated terminal workspace: any number of independent shell, Claude Code and Codex sessions per project, as compact tabs, running on real system PTYs. Foyer is provider-independent. It starts your installed `claude` and `codex` unmodified through your login shell, so sign-in, permissions and usage limits are the ones you already have.

## Who it's for

People who juggle several projects and want one quiet, keyboard-friendly place to switch between them, without a heavy app slowing the machine down.

## What you can do

- **Keep a list of projects.** Create one by name, or open any folder on your computer with the native folder picker.
- **Switch instantly.** Click a project, search it from the sidebar, or press ⌘K and type part of its name.
- **Manage projects with a right-click.** Open, rename, reveal in Finder, copy the path, or remove it. Removing only takes it out of the list; your files are never touched.
- **Use the command palette (⌘K).** One search box for every action: new project, open folder, toggle the sidebar, settings, theme.
- **Make it yours.** Choose System, Light or Dark in Settings, resize or hide the sidebar, and choose whether project paths are shown.
- **Pick up where you left off.** Your projects, selection, preferences and window position are restored every time you launch.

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

On Windows and Linux, use Ctrl instead of ⌘. The sidebar also works with the arrow keys, Home and End.

## Split panes

Split a project's terminal with ⌘D (side by side) or ⇧⌘D (stacked), or right-click a terminal. Each pane is an independent terminal with its own focus; the unfocused ones are veiled slightly instead of framed, and there are no per-pane headers, so the terminals keep the room. Drag a divider (or use the keyboard) to resize.

- **Sessions never restart.** Moving a session between panes, hiding it with *Close pane*, maximizing a pane or showing it again only changes what is on screen; the process keeps running. Closing a *running* session still asks first.
- **Tabs still list every session.** Clicking a tab that is already visible focuses its pane; clicking a hidden one shows it in the focused pane. A tab's right-click menu can show a session to the right of, or below, the focused pane.
- **Find (⌘F)** opens a small bar in the pane's corner. It searches the whole scrollback (lower-case ignores case, a capital makes it exact), highlights matches and jumps between them with Enter / ⇧Enter. Esc returns to the terminal.
- A program that turns on mouse reporting (vim, htop) keeps its right clicks; use the tab menu, the palette or the shortcuts for pane actions there.

## Usage

Open **Usage** from the sidebar footer, ⌘⇧U or the palette. It shows account limits per provider, with a progress bar, the time to reset, the source and how old the observation is. Values past their reset time show as expired; nothing is ever estimated or summed.

- **Claude Code** (Settings › Agents › *Claude Code usage*, off by default). New Claude Code sessions started from Foyer report model, effort, context use, subscription limits and Claude Code's own cost estimate through a status line Foyer adds with `--settings`. If you, a project or your organization already set a status line, it is kept and nothing is collected. Context is a snapshot at the last report, not tokens used. Costs are estimates and are never added together.
- **Codex** (Settings › Agents › *Codex usage*, on by default but only acts when you refresh or open Usage with stale data). Foyer asks the installed Codex app-server (`account/read`, `account/rateLimits/read`) for your account limits and shuts it down. It uses Codex's existing sign-in, never reads credential files and never starts a model request.

Last known values survive closing terminals and restarts (`usage-cache.json`, next to the config).

## Performance

Measured on a desktop-class machine running macOS, release profile (thin LTO). Numbers vary with hardware. Reproduce the core numbers with `cargo bench --bench core`.

| Measure | Result |
| --- | --- |
| Launch to first presented frame (warm, 40 launches, p50 / p95 / p99) | 353 ms / 378 ms / 380 ms |
| Idle CPU | 0.0 to 0.1% (no timers or animation loops) |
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

Foyer stores one small text file with your project list, preferences and window position. It is saved safely (written to a temporary file, then swapped in), so a crash won't corrupt it. Nothing is sent anywhere; there is no account, network access or database.

- macOS: `~/Library/Application Support/AETHER Foyer/config`
- Linux: `~/.config/AETHER Foyer/config`
- Windows: `%APPDATA%\AETHER Foyer\config`

To reset Foyer, quit it and delete that file.

## Install and run

Foyer is built from source for now. You need the [Rust toolchain](https://rustup.rs).

```sh
git clone <this repository>
cd aether-terminal
cargo run --release
```

It has been built and tested on macOS. Linux and Windows paths exist in the code but have not been verified.

## What's not here yet

- Command blocks, saving split layouts between launches, regex search in scrollback, IME composition, the kitty keyboard protocol and Sixel/image graphics in the terminal
- Agent SDK integration (optional Claude Code activity tracking uses documented hooks only)
- Installable builds (`.app`, installers)

## For contributors

Foyer is pure Rust built on [GPUI](https://www.gpui.rs) with [gpuicn](https://karyalabs.dev/gpuicn/) UI components. No web runtime and no custom renderer.

```text
src/main.rs        entry point, window options, config loading
src/workspace.rs   the app shell: sidebar, workspace, settings, palette, dialogs, tests
src/panes.rs       the split-pane tree (pure data, unit tested)
src/config.rs      atomic plain-text configuration
src/ui/            gpuicn components (generated source you can edit)
assets/            Geist fonts and the theme (theme.css)
```

- Run tests with `cargo test`. Fifteen generated component tests fail in `--release` mode; see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
- Manage components with the `gpuicn` CLI (`gpuicn status`, `gpuicn add <component>`, `gpuicn theme set`).