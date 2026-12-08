<p align="center">
  <img src="assets/brand/foyer.png" width="112" alt="AETHER Foyer app icon" />
</p>

<h1 align="center">AETHER Foyer</h1>

<p align="center"><strong>A native agentic development environment.<br/>Instruct, execute, inspect and verify in one place, while you stay in control.</strong></p>

<p align="center">
  <a href="https://github.com/ferxalb/aether-foyer/releases/latest"><strong>Download</strong></a> ·
  <a href="#what-makes-foyer-different">Why Foyer</a> ·
  <a href="#capabilities">Capabilities</a> ·
  <a href="#choose-your-setup">Choose your setup</a> ·
  <a href="#install">Install</a> ·
  <a href="#keyboard-shortcuts">Shortcuts</a>
</p>

Foyer is where software work happens: your projects, a built-in agent runtime, teams of agents, real terminals and the coding agents you already use, in one fast native app. It is written in Rust and drawn on the GPU, with no Electron and no web view.

In Foyer you work in **work sessions**, not in a chat thread or a terminal scrollback. A work session records what you asked, what the agent read and proposed, what ran, what it printed and how it ended. These are facts from real events, saved on your computer, and they survive quits and crashes. Terminals are still fully available. They are one capability inside the environment, not the frame around it.

Foyer is not a terminal with an AI sidebar, a wrapper around another agent, or a chat app.

---

## What makes Foyer different

**A real agent runtime, not a wrapper.** Foyer runs its own agent loop against Anthropic, OpenAI or any OpenAI-compatible server, including local models through Ollama, LM Studio, vLLM or llama.cpp. You pick the provider, the model and the reasoning effort for each session.

**Agents that delegate.** For larger tasks, the agent can start a tree of sub-agents. They share a task board and a pool of evidence, send each other messages and propose changes. A single budget covers the whole tree: requests, tool calls, tokens, depth and concurrency. The **Agents** panel shows where each agent sits in the tree, its model, task and status, with a **Stop** button for each one.

**You hold the authority.** The agent can read and search your project on its own. Every file edit and every command waits for your approval, one at a time, and you see the exact diff or command before you decide. Sub-agents are read-only, and their proposals reach you only through the main agent. Nothing can turn approvals off.

**Nothing is guessed, nothing runs twice.** Every state on screen comes from a real event, such as an exit code, a signal or a provider response. If Foyer stops in the middle of a turn, the session reopens marked **Interrupted**, and no action runs again without a new approval.

**Built for long sessions.** The context sent to the model keeps the same prefix from one request to the next, so the provider's prompt cache can reuse it. Each model's reasoning is replayed only to the model that produced it, and token usage is tracked for each turn and each agent.

**Native speed.** Foyer starts in about a third of a second and uses about 32 MB of memory and almost no CPU while idle. In long sessions it draws only what is on screen. These are development measurements on a desktop-class machine, and your numbers will vary with hardware.

---

## Capabilities

### Agent runtime

- **Providers:** Anthropic and OpenAI (Responses API) are built in. Add any OpenAI Chat Completions endpoint, such as Ollama, LM Studio, vLLM, llama.cpp, OpenRouter or Azure. Each endpoint keeps its own model, reasoning setting and API format.
- **Tools the agent can use:** list, read and search files, and check `git status` and `git diff`. With your approval, it can also edit files and run commands.
- **Repository search:** walks your project with ripgrep's file walker and follows `.gitignore` and other ignore files. Supports regular expressions, globs, case-insensitive matching and surrounding context lines. Every result says whether it is complete, and if it isn't, why not.
- **Parallel reads:** independent reads in one model response run side by side, up to eight at a time. Results are recorded in a fixed order. In benchmarks, eight searches ran about 2× faster than one after another.
- **Images:** paste or drop PNG, JPEG, GIF or WebP files into the composer. Image files are checked by their contents, stored once on your computer and verified again before they are sent.
- **Limits that hold:** every turn has bounds on requests, tool calls, tokens and time. **Stop** works at any moment, and every turn records why it ended.

### Multi-agent orchestration

- The agent can start read-only sub-agents for parts of a task, then check on them, wait for them or cancel them.
- **Coordination:** a shared task board with single-owner claims and dependencies that can't loop. Shared evidence records who added it and is marked stale when the cited lines change. Messages between agents are size-limited.
- **Safe proposals:** a sub-agent can propose an edit or a command, but only the main agent can apply it, through the same approval you see for any other change. If the file has changed since the proposal, the proposal is refused.
- **Model routes:** send sub-agents to cheaper models. A route to another server needs your explicit consent for that exact endpoint.
- **Visibility:** the Agents panel is rebuilt from the session log, so it looks the same after a restart. A task that an agent reports as done is labeled **unverified** until the main agent confirms it.

### Universal Render

Models can answer with **interactive visualizations** right in the session: charts, metrics, headings, text and number controls in rows and columns. When you move a control, the values that depend on it update on your computer without another model request. Visualizations and the values you set are saved with the session. Controls can never run commands or edit files.

### Work sessions

- **Shell mode:** type a command and press Enter. It runs in the project folder through your login shell, and the result appears as a step with its exit code, signal or cancellation, its duration and the last lines of its output.
- **Agent mode** (**⌘/**): write an instruction for the agent. Responses stream in as formatted text with code blocks you can copy. Proposed edits appear as numbered diffs.
- **Inspect output** shows everything a command printed, along with its process details. **⌘.** cancels a command and everything it started.
- **Run in terminal** runs a finished command again in a real terminal, for programs that need input.
- **History** is saved on your computer and readable only by your user account. Very long output keeps its first and last 512 KB. Sessions can be archived, restored or deleted, and **temporary sessions** are never saved.

### Terminals and the coding agents you already use

- Full PTY terminals with tabs, horizontal and vertical splits, a maximize mode and scrollback search (**⌘F**).
- Runs your installed **Claude Code** (`claude`), **Codex** (`codex`) and **Antigravity** (`agy`) CLIs in the project folder without changing them. They keep their own sign-in, permissions and limits.
- **Usage limits** (**⇧⌘U**) shows the account limits and reset times that Claude Code and Codex report. Claude Code sessions can also show their live activity on their tabs.
- Saved tabs and split layouts can be restored. They start as new processes.

### Projects

- Open folders as projects. Each project has its own work sessions, terminals and agents.
- Switch projects from the sidebar or with **⌘K**, and search the sidebar with **⇧⌘F**.
- Light, dark and system themes, a resizable sidebar and the OpenMono typeface for code.

### Signed updates and rollback

Foyer updates itself from **Settings › About**. Before anything is unpacked, it checks the download against a signing key built into the app. The new version starts the next time you open Foyer, and running sessions are never interrupted. The previous version is kept, so **Restore** goes back to it. Updates never install an older version.

---

## Choose your setup

Foyer installs the same way whatever you plan to do with it. What changes is what else you need on your computer.

| I want to… | Install Foyer, plus… |
| --- | --- |
| Use the **built-in agent** and multi-agent orchestration | An API key for Anthropic or OpenAI, or a local server (Ollama, LM Studio, vLLM, llama.cpp) that needs no key. Requests are billed to that key's account. |
| Run fully **local models** | A local OpenAI-compatible server. Nothing leaves your computer. |
| Run **Claude Code**, **Codex** or **Antigravity** inside Foyer | That CLI, installed and signed in. Check that it works in your usual terminal first. |
| See **usage limits** | Claude Code or Codex, with usage turned on in **Settings › Agents**. |
| Use work sessions, terminals and projects | Nothing else. |
| Get **updates inside the app** | The macOS disk image or the Windows installer. Copies installed with cargo are updated with cargo. |

### Platform support

| Platform | How to install | Status |
| --- | --- | --- |
| **macOS 12+**, Apple silicon and Intel | `.dmg` disk image | Primary platform. One universal app for both chips. |
| **Windows**, x86_64 | `-setup.exe` installer or portable `.zip` | New. Built and tested in CI, but the desktop app has not been fully checked. |
| **Linux**, x86_64 and aarch64 | Build with cargo | Built and tested in CI. The desktop app has not been fully checked. |

---

## Install

Get the file for your system from the **[latest release](https://github.com/ferxalb/aether-foyer/releases/latest)**. You don't need Rust, Git or Xcode.

### macOS

1. Download **`foyer-<version>-macos-universal.dmg`** and open it.
2. Drag **Foyer** onto **Applications**.
3. Open Foyer from Applications.

<details>
<summary><strong>macOS says Foyer "cannot be opened"</strong></summary>

Foyer is not yet signed with an Apple Developer ID or notarized, so macOS asks before the first launch. Control-click **Foyer** in Applications and choose **Open**, or go to **System Settings › Privacy & Security** and click **Open Anyway**. You only need to do this once.
</details>

### Windows

1. Download **`foyer-<version>-windows-x86_64-setup.exe`** and run it.
2. Open **Foyer** from the Start menu.

The installer is for your user account only and doesn't need administrator rights. It installs into `%LOCALAPPDATA%\Programs\Foyer`, and you can uninstall it from **Installed apps**. Your settings and projects stay when you uninstall. If you'd rather not install anything, download the portable `foyer-<version>-windows-x86_64.zip`.

<details>
<summary><strong>Windows SmartScreen shows a warning</strong></summary>

The installer is not yet Authenticode signed. Choose **More info › Run anyway**.
</details>

### Linux and other systems: build with cargo

You need Rust 1.85 or newer. On Linux, also install the graphics and windowing libraries listed in the [Linux and remote guide](docs/remote.md).

```sh
cargo install --git https://github.com/ferxalb/aether-foyer --locked aether-foyer
aether-foyer
```

Keep `--locked` in the command. The build depends on pinned versions and patched crates kept in this repository. For the same reason, Foyer is not published on crates.io. A cargo install gives you a plain executable, not an app bundle, and it doesn't update from inside the app. To update, run the same command again with `--force`.

To run Foyer on a cloud VM, in a container or on a machine without a display, see [Run Foyer on Linux, in the cloud or remotely](docs/remote.md).

More detail, including what each release file is for: [installation guide](docs/installation.md).

---

## Your first five minutes

The first time Foyer opens it shows a short welcome: **Open a project**, **Connect an agent** (it takes you to Settings › Agents) or **Explore Foyer**, which creates a small sample folder in Foyer's data folder so you can try it without your own code. You can skip it, and bring it back from **Settings › General** or the command palette. Nothing is sent anywhere while you look around, and an existing installation is never sent through it after an update.

1. **Add a project.** Press **⌘O** and choose a folder.
2. **Connect a model.** Open **Settings › Agents** (**⌘,**), choose Anthropic, OpenAI or a local server, and add your key if it needs one. Keys are kept in your system's credential store.
3. **Give it a task.** Press **⌘/** to switch the composer to **Agent** mode, describe what you want, and press Enter. Watch it read and search, then approve or decline each change it proposes.
4. **Run something yourself.** Press **⌘/** again to switch back to **Shell** mode, then run your tests and see the result as a step.
5. **Open a terminal or another agent.** Press **⌘J** for **Terminals**, then start a shell, Claude Code, Codex or Antigravity. Press **⌘D** to split.

On Windows and Linux, use **Ctrl** where these instructions say **⌘**.

---

## Keyboard shortcuts

On Windows and Linux, use **Ctrl** where this table shows **⌘**.

<details>
<summary><strong>Show all shortcuts</strong></summary>

| Action | Shortcut |
| --- | --- |
| Command palette / find a project | ⌘K |
| Switch between work and terminals | ⌘J |
| New work session | ⇧⌘N |
| Composer: switch Shell / Agent mode | ⌘/ |
| Cancel the running command | ⌘. |
| Add a project | ⌘N |
| Open a folder | ⌘O |
| Show or hide the sidebar | ⌘B |
| Search projects in the sidebar | ⇧⌘F |
| Find text in the terminal | ⌘F |
| Next / previous match | ⌘G / ⇧⌘G |
| Split right / below | ⌘D / ⇧⌘D |
| Next / previous pane | ⌘] / ⌘[ |
| Focus a neighboring pane | ⌃⌘ + arrow |
| Swap with a neighboring pane | ⌃⇧⌘ + arrow |
| Move the nearest divider | ⌃⌥⌘ + arrow |
| Maximize or restore a pane | ⇧⌘Enter |
| Close a pane, keep its session | ⌥⌘W |
| Usage | ⇧⌘U |
| Settings | ⌘, |
| Close a menu or dialog, or leave Settings | Esc |

</details>

---

## Privacy and your data

- **Local first.** Projects, preferences, work history, attachments and the usage cache are stored in Foyer's settings folder and readable only by your user account. On macOS, that folder is `~/Library/Application Support/AETHER Foyer/`.
- **No account and no telemetry.** The agent talks only to the providers you configure, and a local server keeps everything on your computer. Apart from those, Foyer's only network request is the update check, which you can turn off with **Check for updates at startup** in **Settings › About**.
- **API keys** are stored in your system's credential store, never in Foyer's files.
- **History is not redacted.** Commands and output are saved as printed. Use a temporary session for sensitive work.

---

## Project status

Foyer is young and moving fast. The agent runtime, orchestration and provider adapters are covered by automated tests and an evaluation suite that uses scripted providers and local test servers. They have not yet been checked against the live provider APIs. Approved commands run in a sandbox that limits where they can write and which credentials they can read (it is not a hardened boundary; see Known issues), and saved history masks recognizable secrets on a best-effort basis. See [Known issues](KNOWN_ISSUES.md) for the full list, and the [changelog](CHANGELOG.md) for what is new.

---

## FAQ

**Is Foyer a terminal?**
It includes full terminals, but its center is the work session: a durable, inspectable record of commands, agent turns, approvals and results.

**Do I need an API key?**
Only for the built-in agent with a hosted provider. A local model server needs no key. Work sessions, terminals and the agent CLIs you already use don't need one.

**Can I use Claude Code or Codex instead of the built-in agent?**
Yes. Foyer runs them unchanged in your project's terminals, and you can use both side by side.

**How do I report a bug?**
[Open an issue](https://github.com/ferxalb/aether-foyer/issues) and include your Foyer version, operating system, steps to reproduce the problem and what you expected to happen. Check screenshots for credentials and private terminal output before you attach them.

---

## Build from source

Foyer is written in Rust on [GPUI](https://www.gpui.rs). You need a Rust toolchain that supports edition 2024 (1.85 or newer).

```sh
git clone https://github.com/ferxalb/aether-foyer.git
cd aether-foyer
cargo run --release
```

Run the tests with `cargo test` and the core benchmarks with `cargo bench --bench core`. Read [Known issues](KNOWN_ISSUES.md) before running tests in release mode.

| Path | Contents |
| --- | --- |
| `src/harness/` | Agent runtime, providers, tools and orchestration |
| `src/work/` | Work sessions, the event log and persistence |
| `src/workspace/` | Projects, the work surface, settings and app screens |
| `src/terminal/`, `src/terminal_view/`, `src/panes.rs` | Terminal engine and split-pane layout |
| `src/update/` | Signed in-app updater |
| `src/ui/` | UI components |
| `docs/ade/` | Design, runtime contract, evaluation and performance notes |

See the [installation guide](docs/installation.md) for how releases are built and signed.

## License

Foyer is licensed under the [Apache License, Version 2.0](LICENSE). See [NOTICE](NOTICE) and [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) for attribution, vendored code, bundled font and icon licenses, and dependency notices.
