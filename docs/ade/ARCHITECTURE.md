# ADR 001: Work sessions as an application-owned event log

Status: accepted (milestone 001).

## Context

Before this milestone, the only unit of work in Foyer was a terminal session: one PTY process
rendered by `TerminalView`. Its identity was tied to a process, its state was whatever the VT
grid showed, and success or failure was visible only as a process exit. An ADE needs a unit that:

- outlives any single process and is not identified by a PID, PTY or provider session id;
- records what happened as structured, replayable facts;
- separates execution (where and how something runs) from presentation;
- can accept a model provider later without redesigning the workspace.

## Decision

Introduce **work sessions** in a GPUI-free module, `src/work/`, and a presentation layer,
`src/workspace/work/`, that only reads them.

| Concern | Module | Responsibility |
| --- | --- | --- |
| Session | `work/session.rs` | `SessionId` (Foyer's own), metadata, steps, and `apply(event)`, the only way state changes. Derived `SessionStatus`. |
| Event contract | `work/event.rs` | Versioned (`EVENT_VERSION = 1`), append-only events with a JSON encoding. |
| Environment | `work/environment.rs` | Where a command runs and with what authority. Only `Local` exists: login shell `-l -c`, project folder, stdin closed, `TERM=dumb`, own process group. |
| Runtime | `work/runtime.rs` | Starts a command, streams stdout and stderr, reports the OS exit, and cancels the whole process group. |
| Output | `work/output.rs` | Bounded, line-oriented projection: ANSI stripped, `\r` rewinds, stream-tagged. |
| Composer rules | `work/composer.rs` | Explicit Shell / Instruct classification. Prose is never a command. |
| Presentation | `workspace/work/*`, `workspace/work_page.rs` | `WorkSurface` entity (state, render, composer, inspector), project page, view switch, sidebar rows, palette entries. |
| Provider | none yet | The seam is the `instruction.recorded` event (with `"provider": null`) and `Origin`. |

### Event contract v1

Every event carries `v`, `at` (ms since epoch), `type` and `step`.

| Type | Fields | Meaning |
| --- | --- | --- |
| `instruction.recorded` | `text`, `provider: null` | Natural-language text was recorded. Nothing ran. |
| `command.started` | `line`, `cwd`, `environment`, `origin`, `pid` | The OS started the process. |
| `command.spawn_failed` | `line`, `cwd`, `environment`, `origin`, `error` | Nothing was started. |
| `output` | `stream` (`stdout`/`stderr`), `text` | Text the process wrote (UTF-8, split on character boundaries). |
| `output.elided` | `bytes` | Output beyond the 1 MiB per-step log budget, counted rather than kept. |
| `cancel.requested` | | The user asked to stop it. This is not a result. |
| `command.exited` | `code`, `signal` | The OS reported the end. |

A command's lifecycle is `started` or `spawn_failed`, then any number of `output` events, an
optional `cancel.requested`, then exactly one `exited`. The displayed state is derived:
exit 0 is Succeeded, a non-zero code is Failed, a signal without a request is Killed, and a
signal or non-zero exit after a request is Cancelled. Exit 0 after a request is Succeeded, shown
with "Finished before the cancel took effect." Adding event types or optional fields keeps v1.
Changing or removing a field requires v2. **Copy log** exports a session as JSON Lines with a
`session` header.

### Process lifecycle

- `process_group(0)` puts the shell and everything it starts in one group.
- Cancel sends SIGTERM to the group, then SIGKILL after 3 s if it is still running. Signals go
  through the POSIX `kill` utility because application code forbids `unsafe`.
- The step stays *Running* (shown as *Stopping*) until the waiter thread reports the exit.
- Dropping a `Run` (closing the app) kills the group.
- Readers and the waiter use a bounded channel (256), so a flood of output applies
  back-pressure instead of growing memory. The UI applies at most 64 messages per update.
- A one-second repaint ticker exists only while a command runs. An idle work surface has no
  timers.

### Identity and separation

`SessionId` is allocated by Foyer. A PID is recorded per step as a fact and is never used as an
identity. Terminal sessions (`TermSession`) are unchanged and independent: switching views
never touches a PTY. **Run in terminal** starts a new terminal session through the existing
`launch_command` path.

## Consequences

- Providers plug in at the session layer. A provider will append events: instructions sent,
  responses, and proposed commands with a new `Origin` that requires approval. The workspace
  renders events and does not need redesigning.
- A new environment (remote machine, container, VM) is a new `Environment` variant. The runtime
  and UI only use its interface.
- Inspectable things are an `Inspect` enum. Diffs, artifacts and previews will be new variants
  rendered by the same contextual panel.
- Work sessions are in memory only in this milestone. Because the log is the source of truth,
  persistence is appending the JSON Lines to disk and replaying them through `apply`.
- Commands in the work surface cannot read stdin and are not interactive. Interactive programs
  and coding agents belong in terminals, and the UI says so.
- They run in a non-interactive login shell, so aliases and functions defined only in
  interactive startup files (such as `.zshrc`) are not available there. They are available in
  terminals.

## Alternatives considered

- **Run work-surface commands in a PTY and render the VT grid.** This was rejected for this
  milestone. A PTY merges stdout and stderr, and the result would be screen state rather than
  events, which would weaken the event contract. Commands that need a TTY already have a
  one-click path into a real terminal.
- **Detect shell commands in prose automatically.** This was rejected because it could execute
  text the user did not mean as a command.
