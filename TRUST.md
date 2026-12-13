# Trust, permissions and privacy in Foyer

This guide covers the built-in agent in the upcoming v0.1.0 Public Preview. Earlier builds may behave differently.

**For an unfamiliar repository**, start with **Restricted · Ask**. If the project is confidential, check the model endpoint before sending the first prompt. Approval controls edits and commands. It does not require the agent to ask before reading project files or sending context to the model.

## What can the agent do?

| Action | Restricted · Ask | Trusted · Ask | Trusted · Auto |
| --- | --- | --- | --- |
| Read and search eligible project files | Allowed | Allowed | Allowed |
| Attach root instructions automatically | Off | On | On |
| Use built-in Git status and diff tools | Blocked | Allowed | Allowed |
| Edit an eligible file or run a command | Ask every time | Ask every time | Local rules may allow it |
| Request an exception to an enabled sandbox | Ask every time | Ask every time | Ask every time |

The trust setting applies to the whole agent tree. Sub-agents can propose edits or commands. The main agent must apply them under the current turn's rules.

### Grant or revoke trust

1. Click **Restricted · Ask** in the Work composer.
2. Check the folder and the saved approval mode. If Auto was enabled in another trusted project, it can take effect as soon as you trust this one.
3. Choose **Stay restricted** or **Trust project**. Use **Revoke trust** to return to restricted mode.

Trust belongs to the project ID and folder path in this window. It expires when you close the window. Replacing the contents of the same folder does not revoke trust. Revoke it before switching to unfamiliar code.

Changes apply to new turns, including queued instructions. Use **Stop** for an active turn. Revocation cannot recall information already sent. Start a new session if you want to leave earlier conversation and tool results out of context.

Trusted turns automatically include up to 16 KiB each from regular `AGENTS.md` and `CLAUDE.md` files at the project root. Restricted turns omit these automatic attachments. The agent can still read those files through ordinary file tools.

### What Auto allows

[Auto rules](src/harness/auto/) inspect paths and command text. For example, changes to `AGENTS.md` and recognized operations such as `git push` still ask. Rules cannot predict what a build script or dependency will do. **With the sandbox off, Auto can run project builds and tests with your account's permissions.**

## Where does code run?

Commands run on your machine. **Settings › General › Sandbox commands** defaults to on. The sandbox limits writes to the project, temporary folders and package caches. It hides selected credential stores and Foyer history. Other files outside the project may still be readable.

- **macOS** uses Seatbelt. **Linux** requires `bubblewrap` and permission to create user namespaces.
- **Windows** has no supported command sandbox yet. Foyer refuses sandboxed commands where isolation is unavailable. Disabling the sandbox affects subsequent commands across projects.
- **Network for sandboxed commands** defaults to on. Turning it off restricts network connections for those commands. Local sockets may still be available.
- **Terminals and external CLIs** run under their own permissions. Foyer's project trust and agent approval controls do not govern them.

## What leaves my computer?

| Activity | Destination and data |
| --- | --- |
| Built-in agent turn | The selected endpoint receives the prompt, project context, relevant session history, tool results and any included images. Project context can include the local folder path. |
| Delegation | Sub-agents may use a configured model route. A different endpoint requires separate consent. Review routes before sharing private code. |
| Approved commands and external CLIs | Network access depends on the command, sandbox settings and each CLI's configuration. |
| Update checks | Supported builds contact GitHub. Disable **Check for updates at startup** under **Settings › About**. |
| Optional usage features | Claude Code and Codex integrations can obtain account and usage information when enabled in **Settings › Agents**. |

A local model endpoint can keep inference on your computer. It does not disable other network activity. Check that the server itself runs locally and review any routes to remote providers.

## What stays on disk?

Foyer uses the system credential store for saved provider API keys. Endpoint URLs and model preferences are ordinary settings. Keep secrets out of URLs.

Saved Work sessions include instructions, tool activity, command output and results. Local history lives under `work/` in the configuration directory.

| Platform | Default configuration directory |
| --- | --- |
| macOS | `~/Library/Application Support/AETHER Foyer/` |
| Windows | `%APPDATA%\AETHER Foyer` |
| Linux | `$XDG_CONFIG_HOME/AETHER Foyer/` or `~/.config/AETHER Foyer/` |

`AETHER_CONFIG_DIR` overrides the default. In **Settings › General**, turn off **Save work sessions** to make new sessions temporary. Use **Delete all** to remove saved history. Neither action deletes backups, shell history or copies retained by providers.

### Can secrets still appear?

Yes. Built-in file tools and Git diffs exclude [common credential paths](src/harness/tools/sensitive.rs), including `.env.*`, `.ssh/` and `*.pem`. This also hides harmless examples such as `.env.example`. Renamed copies and shell commands can still expose sensitive content.

Foyer [masks recognizable secrets](src/work/redact.rs) in saved history and in user text, automatic instructions and tool results sent to models. The filter may miss unfamiliar formats or split values, and it can hide ordinary code. Images, original on-screen content and provider-generated blocks fall outside the outgoing text filter. Review screenshots and proposed changes carefully.

## Can I verify a download?

Follow the [Minisign verification instructions](docs/installation.md#verify-a-download) with a trusted copy of [foyer.pub](foyer.pub). A valid signature links a package to the signing key. Apple notarization and Windows Authenticode signing are still pending.

See [known limitations](KNOWN_ISSUES.md#work-sessions) or [report a vulnerability privately](SECURITY.md).
