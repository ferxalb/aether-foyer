<h1 align="center"><img src="docs/media/banner.svg" alt="AETHER Foyer" width="100%"></h1>

<p align="center"><strong>See what your coding agent read, what it changed, and which tests actually ran.</strong></p>

<p align="center">
  <a href="https://github.com/ferxalb/aether-foyer/releases">Downloads</a> ·
  <a href="#try-foyer">Quick start</a> ·
  <a href="TRUST.md">Permissions and privacy</a> ·
  <a href="#build-from-source">Build from source</a> ·
  <a href="KNOWN_ISSUES.md">Known issues</a>
</p>

Foyer is a native desktop workspace for coding agents and terminals, built with Rust and [GPUI](https://www.gpui.rs). Each project has its own **Work** sessions. A session keeps your instructions, the built-in agent's tool calls, proposed diffs, approvals, command output and exit codes together.

[![Foyer showing the one-line fix for a failing addition test, with Allow once and Decline controls](docs/media/approval.jpg)](docs/media/foyer-demo.mp4)

[Watch the 16-second walkthrough](docs/media/foyer-demo.mp4) · [Inspect the tool input](docs/media/inspect.jpg)

*Captured in Foyer v0.0.6 on macOS with a scripted agent and a disposable project.*

Suppose the app closes halfway through a test run. Reopen the saved session to see the last recorded output. If Foyer never received the exit code, it marks the outcome as unknown. Restoring the session never reruns the command.

## Install

**Public Preview target · v0.1.0.** This README describes the upcoming release. Check [GitHub Releases](https://github.com/ferxalb/aether-foyer/releases) for currently available builds. Older versions may lack the protections described here.

| Platform | Preview download | Updates |
| --- | --- | --- |
| macOS 12+, Apple silicon and Intel | Universal `.dmg` | Settings › About |
| Windows x86_64 | Per-user `-setup.exe` or portable `.zip` | [Settings › About](docs/installation.md#windows) for supported copies |
| Linux x86_64 | Portable `.tar.gz` built on Ubuntu 24.04 | Manual |
| Linux ARM64 | [Build with Cargo](docs/installation.md#with-cargo) | Rebuild |

**Before opening a download**, [verify the package with Minisign](docs/installation.md#verify-a-download). macOS builds lack Apple Developer ID signing and notarization. Windows builds lack Authenticode signing. Both systems may display warnings. See the [installation guide](docs/installation.md) for requirements and verification commands.

## Try Foyer

Choose **Explore Foyer** on the welcome screen. It creates a small local project with a README, a shell script and a short architecture guide. You can reopen the welcome screen from **Settings › General**.

**Without an API key**, switch to **Terminals**, start a shell and read the sample with `cat README.md` or `Get-Content README.md` in PowerShell. You can also record instructions in **Work** without connecting a model.

**With a model**, open **Settings › Agents**. Connect Anthropic, OpenAI or an OpenAI-compatible endpoint such as Ollama, LM Studio, vLLM or llama.cpp. In **Work**, keep **Restricted · Ask** and try this on the sample project.

> Read hello.sh and docs/architecture.md. Propose a change to the greeting and show me how you would check it.

Review the diff, choose **Allow once** or **Decline**, and inspect the result in the session. Any command you approve runs on your computer. Hosted providers may bill your account.

## Approvals and sandbox

Each project starts in **Restricted · Ask**. The built-in agent can read and search project files and send results to the selected model. Edits and commands require individual approval. To enable automatic repository instructions, Git inspection and the Auto option, review the folder and approval preference before choosing **Trust project**.

**Auto** can edit files and run commands without prompting. Trust expires when the window closes. The Auto preference persists across trusted projects. [Read how trust, sandboxing and data sharing work](TRUST.md) before enabling it.

## Working with agents

- **Delegate a task.** Read-only sub-agents can share evidence and propose changes. The main agent applies proposals under the same approval rules as its own actions. Inspect the agent tree, budgets and task status in **Agents**.
- **Review results.** Expand tool calls, inspect numbered diffs and compare command output with the agent's conclusion. Responses can include interactive charts and controls that recalculate locally.
- **Use your existing tools.** Run Claude Code, Codex or Antigravity in split terminals with their own sign-in and permissions. Restoring a terminal layout starts fresh processes. The built-in agent's Work log does not capture external CLI conversations.

## Keyboard shortcuts

| Action | macOS | Windows / Linux |
| --- | --- | --- |
| Switch Work / Terminals | ⌘J | Ctrl+Shift+J |
| New Work session | ⇧⌘N | Ctrl+Shift+N |
| Approve once / decline | ⇧⌘Y / ⇧⌘X | Ctrl+Shift+Y / Ctrl+Shift+X |
| Stop the current turn | ⌘. | Ctrl+. |
| Split terminal right / below | ⌘D / ⇧⌘D | Ctrl+Shift+D / Ctrl+Alt+D |
| Maximize or restore pane | ⇧⌘Enter | Ctrl+Shift+Enter |

## Build from source

Use stable Rust with edition 2024 support. On Linux, install the [build dependencies](.github/workflows/linux.yml) first.

```sh
git clone https://github.com/ferxalb/aether-foyer.git
cd aether-foyer
cargo run --release --locked
```

Run `cargo test --locked` for the debug suite and `cargo bench --bench core` for terminal benchmarks. For headless use, see [Linux and remote development](docs/remote.md).

The [agent runtime](src/harness/) handles providers, tools and delegation. [Work sessions](src/work/) reconstruct state from recorded events. The [workspace](src/workspace/) presents that state alongside the [terminal](src/terminal/). See [Contributing](CONTRIBUTING.md) for development guidelines.

## Preview status and feedback

The maintainer has tested live providers manually. Automated agent tests use scripted responses and local servers. Windows and Linux desktop coverage is still incomplete. See [known issues](KNOWN_ISSUES.md) and the [changelog](CHANGELOG.md).

[Report a bug](https://github.com/ferxalb/aether-foyer/issues) with your version, OS, steps to reproduce and expected result. Remove private output and credentials first. For vulnerabilities, use [private reporting](SECURITY.md).

## License

[Apache License 2.0](LICENSE) · [Notices](NOTICE) · [Third-party licenses](THIRD_PARTY_NOTICES.md)
