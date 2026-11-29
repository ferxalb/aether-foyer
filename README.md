# AETHER Foyer

**A fast, native desktop app that organizes your work around projects.**

Foyer is the front door: you keep a list of your projects in a sidebar, jump between them in a keystroke, and each one opens into its own clean workspace. It is a real desktop application, not a web page in disguise. It starts in about a fifth of a second, sits at roughly 0% CPU when idle and uses about 30 MB of memory.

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
| ⌘F | Search projects |
| ⌘, | Settings |
| Esc | Close a dialog, palette or menu; leave Settings |

On Windows and Linux, use Ctrl instead of ⌘. The sidebar also works with the arrow keys, Home and End.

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

- Command blocks, split panes, search in scrollback, IME composition, the kitty keyboard protocol and Sixel/image graphics in the terminal
- Agent SDK integration (optional Claude Code activity tracking uses documented hooks only)
- Installable builds (`.app`, installers)

## For contributors

Foyer is pure Rust built on [GPUI](https://www.gpui.rs) with [gpuicn](https://karyalabs.dev/gpuicn/) UI components. No web runtime and no custom renderer.

```text
src/main.rs        entry point, window options, config loading
src/workspace.rs   the app shell: sidebar, workspace, settings, palette, dialogs, tests
src/config.rs      atomic plain-text configuration
src/ui/            gpuicn components (generated source you can edit)
assets/            Geist fonts and the theme (theme.css)
```

- Run tests with `cargo test`. Fifteen generated component tests fail in `--release` mode; see [KNOWN_ISSUES.md](KNOWN_ISSUES.md).
- Manage components with the `gpuicn` CLI (`gpuicn status`, `gpuicn add <component>`, `gpuicn theme set`).
- `AETHER_DEMO=1` launches with sample projects and never touches your real config. It also accepts `palette`, `settings`, `appearance`, `new`, `remove`, `menu` or `folder` to open that screen at startup. `AETHER_TIMING=1` prints the time to first frame.
- `AETHER_CONFIG_DIR` points Foyer at a different config directory.
