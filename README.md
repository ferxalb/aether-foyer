<p align="center">
  <img src="assets/brand/foyer.png" width="112" alt="AETHER Foyer app icon" />
</p>

<h1 align="center">AETHER Foyer</h1>

<p align="center"><strong>Your projects, terminals, and coding agents. One workspace.</strong></p>

<p align="center">
  <a href="#installation">Install</a> ·
  <a href="#getting-started">Get started</a> ·
  <a href="#keyboard-shortcuts">Keyboard shortcuts</a> ·
  <a href="https://github.com/ferxalb/aether-foyer/releases">Releases</a> ·
  <a href="https://github.com/ferxalb/aether-foyer/issues">Report an issue</a>
</p>

Foyer is a native desktop app for working across projects without losing track of your terminals. Open a folder, start a shell or coding agent, and arrange your sessions in tabs and split panes. Switch projects from the sidebar or press **⌘K** to jump straight to the one you need.

It works with your shell and your existing **Claude Code** and **Codex** installations. No Foyer account required.

## What you can do

- **Keep projects organized.** Open folders, search by name, and switch projects from your keyboard.
- **Work side by side.** Arrange terminals in tabs or horizontal and vertical splits. Drag dividers to adjust the space.
- **Bring your coding agents.** Run Claude Code or Codex in your project folder with their existing sign-in and permissions.
- **Find terminal output.** Press **⌘F** to search your scrollback and jump between matches.
- **Check usage limits.** Open **Usage** to see provider-reported account limits and reset times.
- **Make it yours.** Choose a light, dark, or system theme and adjust the sidebar and preferences.
- **Save your layout.** Keep your project list and preferences, then restore saved tabs and split layouts when you return.

> Quitting Foyer stops its terminal processes. Restoring a workspace starts new processes; it does not recover previous terminal output or agent conversations.

## Installation

Download the installer for your system from the [latest release](https://github.com/ferxalb/aether-foyer/releases/latest). You don't need Rust, Python, Git, or Xcode to use Foyer.

### macOS

One universal app runs on **Apple silicon and Intel Macs**.

1. Download `foyer-<version>-macos-universal.dmg` and open it.
2. Drag **Foyer** onto **Applications**, then open it from there.

The app is **not yet Apple Developer ID signed or notarized**, so macOS asks for confirmation the first time: Control-click Foyer and choose **Open**, or allow it under **System Settings › Privacy & Security**. See the [installation guide](docs/installation.md) for details.

### Windows

1. Download `foyer-<version>-windows-x86_64-setup.exe` and run it.
2. Open **Foyer** from the Start menu.

It installs for your user only and needs no administrator access, under `%LOCALAPPDATA%\Programs\Foyer`. The installer is **not yet Authenticode signed**, so Windows SmartScreen may warn; choose **More info › Run anyway**. A portable `.zip` with the same executable is also published. Windows support remains unverified; check the [known issues](KNOWN_ISSUES.md).

### Linux

Linux builds and unit tests run in CI, but full desktop behavior remains unverified. You can [install with cargo](#with-cargo). To run on a cloud VM, container or remote machine without a display or GPU, see [Run Foyer on Linux, in the cloud or remotely](docs/remote.md). Check the [known issues](KNOWN_ISSUES.md) before building from source.

### With cargo

If you have a Rust toolchain (1.85 or newer), build and install the command-line binary:

```sh
cargo install --git https://github.com/ferxalb/aether-foyer --locked aether-foyer
```

Then run `aether-foyer`. On Linux, install the graphics and windowing libraries listed in the [remote guide](docs/remote.md) first. This installs a plain executable, not a macOS app bundle, and Foyer does not update it from inside the app: run the same command with `--force` to update. `--locked` is required, because the build relies on the pinned dependency versions and patched copies kept in this repository. Foyer is not published on crates.io for that reason.

## Getting started

1. **Open a project.** Press **⌘O** and choose an existing folder. You can also press **⌘N** or click **+** in the sidebar to add a project by name.
2. **Run a command.** The project opens on its work surface. Type a command and press **Enter** to see its output and result.
3. **Open a terminal or agent.** Switch to **Terminals** (**⌘J**) and select **Terminal**, **Claude Code**, or **Codex**. Coding agents must already be installed and configured on your computer.
4. **Add another terminal.** Click **+** in the tab bar to open another shell or agent session.
5. **Split your workspace.** Press **⌘D** to open a pane on the right, or **⇧⌘D** to open one below.
6. **Switch projects.** Click a project in the sidebar, or press **⌘K** and type its name.

## Work sessions

Each project opens on a work surface. Type a command, press **Enter**, and it runs in the
project folder through your login shell. Each command becomes a step that shows its real result
(success, exit code, signal or cancellation), how long it took and the last lines of its output.

- Click **Inspect output** for everything a command printed, along with its folder, process ID,
  exit status and duration. Press **Esc** to close it.
- Press **⌘.** or click **Cancel** to stop a running command and everything it started.
- Commands here have no terminal, so they cannot prompt for input. Use **Run in terminal**, or
  switch to **Terminals** with **⌘J**, for interactive programs and coding agents.
- **Instruct** mode (**⌘/**) sends what you write to the agent once a model provider is set up
  (below). Without one, instructions are recorded in the session and never sent.
- Start another session with **⇧⌘N**. Recent sessions appear under the project in the sidebar,
  and every session is in the command palette under **Work history**.
- Press **↑** in an empty composer to recall earlier commands. Nothing runs until you press
  **Enter**.

### Agent turns (preview)

Foyer has its own agent runtime. Choose a provider in **Settings › Agents**: Anthropic, or
OpenAI (through its Responses API) and any server that speaks the OpenAI Chat Completions API
(Ollama, LM Studio, vLLM, OpenRouter and others, by endpoint and model id). Save your API key there (it is kept in your
system credential store, never in Foyer's files; a server on your own computer needs none),
switch the composer to **Instruct**, and ask. Requests are billed to that key's account.

- The answer streams into the session. The agent can list, read and search files and look at
  `git status` and `git diff` inside the project on its own.
- Every file edit and every command needs your approval, one call at a time. The approval shows
  the exact diff, or the command with its folder and timeout. Click **Allow once** or
  **Decline**; pressing Enter in the composer never approves. Nothing can turn approvals off.
- Commands the agent runs are not sandboxed. They run in the project folder with your user's
  permissions, like the commands you type.
- **Stop** ends a turn at any point. Turns are limited in requests, tool calls, tokens and time,
  and say why they ended.
- Turns are saved with the session. If Foyer quits or stops during a turn, the turn is shown as
  **Interrupted**, and an action that had started is marked as having an unknown outcome. Nothing
  is run again without a new approval.

This is a preview: the runtime is tested against a scripted provider and a local test server,
and has not yet been verified against the live API. See
[docs/ade/RUNTIME.md](docs/ade/RUNTIME.md) and [docs/ade/EVALUATION.md](docs/ade/EVALUATION.md).

### Saved history

Work sessions are saved on this computer and restored when Foyer starts again, including
their commands, output, instructions and times, and the session each project showed. History
is stored in Foyer's settings folder, readable only by your user account, and is never sent
anywhere. Foyer does not redact it, so output that contains secrets is saved as printed.

- A command that was running when Foyer quit or stopped unexpectedly is shown as
  **Interrupted**. Foyer does not guess how it ended and never runs it again by itself.
- Very long output is kept in part: the first and last 512 KB of each command. The step says
  how much was left out.
- **New temporary work session** (command palette) is never saved. To save nothing, turn off
  **Save work sessions** in Settings › General.
- **Delete** in a session's header removes its history from this computer. Settings ›
  General › **Delete all…** removes all of it. Removing a project keeps its history, which
  returns if you add the same folder again.

See [docs/ade/PERSISTENCE.md](docs/ade/PERSISTENCE.md) for storage limits and recovery.

## Terminals and split panes

Each project has its own sessions. Keep an agent working in one pane while you run commands in another.

- Click a tab to show or focus its session.
- Drag a divider to give a pane more room.
- Press **⇧⌘Enter** to maximize the focused pane. Press it again to restore your layout.
- **Close a pane** with **⌥⌘W** to hide its view while keeping the session available as a tab. Closing a session ends its process; Foyer asks for confirmation if it is still running.
- Press **⌘F** to search the focused terminal's scrollback. Use **Enter** and **⇧Enter** to move between matches, then **Esc** to return to the terminal.

Programs with mouse reporting, such as Vim or htop, keep their right-click behavior. Use keyboard shortcuts, the command palette, or the tab menu for pane actions while those programs are running.

## Claude Code and Codex

Foyer launches your installed `claude` and `codex` commands through your login shell. They keep their existing authentication, permissions, and usage limits. Each provider may require its own account or subscription.

If an agent is unavailable, check that its command works in your usual terminal. Then open **Settings → Agents** and click **Re-detect**.

### Activity and usage limits

Open **Usage** at the bottom of the sidebar or press **⇧⌘U**. It shows provider-reported account limits, reset times, and how recently the data was updated.

- **Claude Code:** enable **Claude Code usage** in **Settings → Agents** to collect reports from new sessions. This is off by default. An existing status line can prevent collection; review the integration options on that screen. **Track Claude Code sessions** is a separate option that shows activity on session tabs.
- **Codex:** usage lookup is enabled by default, but only runs when you refresh or open Usage with stale data. It uses your existing Codex sign-in and does not start a model request.

Displayed costs are provider estimates. Account limits are shown separately for each provider and are never added together across sessions.

## Make it yours

Press **⌘,** to open **Settings**. Change your theme under **Appearance**, review keyboard shortcuts, and choose whether to display project paths or remember custom commands.

Press **⌘B** to hide or show the sidebar. Drag its edge to change its width.

## Keyboard shortcuts

On macOS: **⌘** = Command, **⇧** = Shift, **⌃** = Control, and **⌥** = Option.

| Action | Shortcut |
| --- | --- |
| Open the command palette or find a project | ⌘K |
| Switch between work and terminals | ⌘J |
| New work session | ⇧⌘N |
| Composer: switch Shell / Instruct mode | ⌘/ |
| Cancel the running command | ⌘. |
| Add a project | ⌘N |
| Open a folder | ⌘O |
| Show or hide the sidebar | ⌘B |
| Search projects in the sidebar | ⇧⌘F |
| Find text in the terminal | ⌘F |
| Next / previous search match | ⌘G / ⇧⌘G |
| Split right / below | ⌘D / ⇧⌘D |
| Next / previous pane | ⌘] / ⌘[ |
| Focus a neighboring pane | ⌃⌘ + arrow |
| Swap the session with a neighboring pane | ⌃⇧⌘ + arrow |
| Move the nearest divider | ⌃⌥⌘ + arrow |
| Maximize or restore a pane | ⇧⌘Enter |
| Close a pane and keep its session | ⌥⌘W |
| View usage | ⇧⌘U |
| Open settings | ⌘, |
| Dismiss a menu or dialog; leave settings | Esc |

## Update or roll back

Open **Settings › About** and choose **Check for updates**, then **Download and install**. Foyer verifies the signed update, keeps the previous version, and starts the new one the next time you open it. Running sessions are not touched, but quitting Foyer stops its terminal processes, so finish your work first. **Restore** in the same place goes back to the previous version. Enable **Include release candidates** to see previews.

See the [installation guide](docs/installation.md) for how updates are verified and what to do if one fails.

## FAQ

**Do I need Claude Code or Codex?**

No. You can use Foyer with shell terminals alone. Each coding agent is optional and installed separately.

**Does removing a project delete its files?**

No. It removes the project from Foyer's list. Your files stay on disk. Right-click a project to rename it, reveal it in Finder, or copy its path.

**What gets saved when I quit?**

Your project list, selection, preferences, and window position. You can also restore saved tabs, names, order, and split layouts from the project launcher. Review commands before restoring: they run as new processes in the project folder. Previous shell directory changes, terminal output, and agent conversations are not restored.

**Where is my data stored?**

On macOS, configuration is stored locally at `~/Library/Application Support/AETHER Foyer/config`. Optional integrations may save a usage cache, activity logs, and integration files alongside it. Activity logs do not include prompts or tool inputs. Agent sessions connect to their providers' services.

**How do I discard a saved workspace?**

Use **Forget saved sessions**. Custom command text is saved only while **Remember custom commands** is enabled.

**What isn't supported yet?**

Command blocks, regex scrollback search, IME composition, the kitty keyboard protocol, and Sixel/image graphics in the terminal. See [KNOWN_ISSUES.md](KNOWN_ISSUES.md) for platform and testing limitations.

**How do I report a bug?**

[Open an issue](https://github.com/ferxalb/aether-foyer/issues) with your Foyer version, macOS version, chip type, steps to reproduce, and expected behavior. Before attaching screenshots, check them for credentials or private terminal content.

## Contributing

Foyer is written in Rust and built on [GPUI](https://www.gpui.rs). To work on the code, you'll need a Rust toolchain supporting edition 2024 and your platform's development dependencies.

```sh
git clone https://github.com/ferxalb/aether-foyer.git
cd aether-foyer
cargo run --release
```

Run tests with `cargo test`. UI tests rely on debug instrumentation; check [KNOWN_ISSUES.md](KNOWN_ISSUES.md) before running tests in the release profile.

| Path | Contents |
| --- | --- |
| `src/workspace/` | Projects, sessions, settings, and app screens |
| `src/panes.rs` | Split-pane layout |
| `src/config.rs` | Configuration persistence |
| `src/ui/` | UI components |
| `assets/` | Fonts, icons, and theme |
| `scripts/` | Installation and distribution tooling |

See the [changelog](CHANGELOG.md) and [distribution guide](docs/installation.md) for release details. Run core benchmarks with `cargo bench --bench core`; historical development measurements do not guarantee performance on every machine or release.
