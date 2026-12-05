# ADR 001: Work sessions as an application-owned event log

Status: accepted (milestone 001), extended by milestone 002 (persistent work; storage details
in [PERSISTENCE.md](PERSISTENCE.md)) and milestone 003 (agent turns; contract in
[RUNTIME.md](RUNTIME.md)).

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
| Identity | `work/ids.rs` | Random `SessionId` (64-bit) and `ProjectUid` (128-bit), never a pid, list position or provider id. |
| Session | `work/session.rs`, `work/step.rs` | Metadata (project, creation time, saved or temporary), steps and their states. Derived `SessionStatus`. |
| Reducer | `work/reduce.rs` | `apply` (live) and `replay` (restore) validate each event against the log, then project it. The only way state changes. |
| Event contract | `work/event.rs`, `work/codec.rs` | Versioned (`EVENT_VERSION = 1`), append-only events; JSON Lines encoding and a decoder that classifies what it cannot read. |
| Output budget | `work/budget.rs` | What the log keeps of a step's output: the first and last 512 KiB, with one explicit gap. |
| Storage | `work/store/` | One JSON Lines file per session, a writer thread, restore and recovery. No GPUI. |
| Environment | `work/environment.rs` | Where a command runs and with what authority. Only `Local` exists: login shell `-l -c`, project folder, stdin closed, `TERM=dumb`, own process group. |
| Runtime | `work/runtime.rs`, `work/process_group.rs` | Starts a command, streams stdout and stderr, reports the OS exit, and cancels the whole process group. |
| Output | `work/output.rs` | Bounded, line-oriented projection: ANSI stripped, `\r` rewinds, stream-tagged. |
| Composer rules | `work/composer.rs` | Explicit Shell / Instruct classification. Prose is never a command. |
| Turns | `work/turn.rs`, `work/turn_event.rs`, `work/reduce_turn.rs`, `work/codec_turn.rs` | Agent turns as steps: requests, items, tool calls and their states, validated like commands (milestone 003). |
| Agent harness | `harness/` (no GPUI) | Turn loop, response handling, call validation, fixed authority policy, native tools confined to the project, context projection, journal, limits. |
| Provider | `harness/provider.rs`, `harness/anthropic/`, `harness/openai/` | Provider interface (streamed events, cancel, classified errors) and two adapters: the Anthropic Messages API and OpenAI (Responses for OpenAI itself, Chat Completions for compatible servers) (HTTP, SSE, assembly, retries). See PROVIDERS.md. |
| Evaluation | `harness/eval/` | `--agent-eval`: scripted scenarios, crash simulation, measurements, optional live run. |
| Presentation | `workspace/work/*`, `workspace/work_*.rs` | `WorkSurface` entity (sessions, persistence glue, recall, header and its menu, composer, turns, approvals, inspector, provider settings), project page, view switch, sidebar rows, palette history, settings. |

### Event contract v1

Every event carries `v`, `at` (ms since epoch), `type` and `step`.

| Type | Fields | Meaning |
| --- | --- | --- |
| `instruction.recorded` | `text`, `provider: null` | Natural-language text was recorded. Nothing ran. |
| `command.started` | `line`, `cwd`, `environment`, `origin`, `pid` | The OS started the process. |
| `command.spawn_failed` | `line`, `cwd`, `environment`, `origin`, `error` | Nothing was started. |
| `output` | `stream` (`stdout`/`stderr`), `text` | Text the process wrote (UTF-8, split on character boundaries). |
| `output.elided` | `bytes` | Output left out of the log, at the place it was left out: between the kept first 512 KiB and the kept last 512 KiB. |
| `cancel.requested` | | The user asked to stop it. This is not a result. |
| `command.exited` | `code`, `signal`, optional `forced` | The OS reported the end. `forced: true` means Foyer had to send SIGKILL to the process group. |
| `command.interrupted` | `reason` (`quit` / `unobserved`) | Foyer stopped observing the command before it ended. How it ended is unknown. (Added in milestone 002.) |

A command's lifecycle is `started` or `spawn_failed`, then any number of `output` events (with
at most one `output.elided`), an optional `cancel.requested`, then exactly one end: `exited` or
`interrupted`. The reducer rejects events that contradict this order. The displayed state is
derived: exit 0 is Succeeded, a non-zero code is Failed, a signal without a request is Killed,
and a signal or non-zero exit after a request is Cancelled. Exit 0 after a request is Succeeded
("Finished before the cancel took effect"), unless `forced` is set, in which case the cancel is
what ended the work and it is Cancelled. `interrupted` is Interrupted, never a result. Adding
event types or optional fields keeps v1. Changing or removing a field requires v2. **Copy log**
exports a session as JSON Lines with the same `session` header line its file starts with.

### Process lifecycle

- `process_group(0)` puts the shell and everything it starts in one group.
- Cancel sends SIGTERM to the group, then SIGKILL after 3 s if **any member of the group** is
  still alive (milestone 001 followed only the shell that leads the group; see the review in
  [PROGRESS.md](PROGRESS.md)). Signals go through the POSIX `kill` utility because application
  code forbids `unsafe`. Group membership is read with `ps`, and zombies do not count.
- After a cancel request, the exit is reported only once the group is empty (or after
  KILL_AFTER + 2 s), with `forced` recording whether SIGKILL was needed.
- The step stays *Running* (shown as *Stopping*) until the waiter thread reports the exit.
- Dropping a `Run` (quitting the app) kills the group. The step is recorded as
  `command.interrupted` (`quit`), because its exit was not observed.
- A pid read back from history is never signalled.
- Readers and the waiter use a bounded channel (256), so a flood of output applies
  back-pressure instead of growing memory. The UI applies at most 64 messages per update.
- A one-second repaint ticker exists only while a command runs. An idle work surface has no
  timers.

### Identity and separation

`SessionId` is allocated by Foyer, at random, and checked against every known session and file.
A session refers to its project by `ProjectUid` (saved in the configuration), never by the
workspace's per-run index. A PID is recorded per step as a fact and is never used as an
identity. Terminal sessions (`TermSession`) are unchanged and independent: switching views
never touches a PTY. **Run in terminal** starts a new terminal session through the existing
`launch_command` path.

## Consequences

- Providers plug in at the session layer (done in milestone 003). A turn appends events,
  and the commands it runs are ordinary command steps with `Origin` `agent` linked to their
  call. The workspace renders events and was not redesigned.
- A new environment (remote machine, container, VM) is a new `Environment` variant. The runtime
  and UI only use its interface.
- Inspectable things are an `Inspect` enum. Diffs, artifacts and previews will be new variants
  rendered by the same contextual panel.
- Work sessions are saved by appending their JSON Lines and restored by replaying them through
  the same validated reducer (milestone 002). Replay has no side effects.
- The agent appends its events through `WorkSession::apply` like the runtime does, and gets
  the same validation, storage and replay. Its loop runs off the UI thread with a mirror of
  the session, and only a durability barrier and approvals make it wait for the UI.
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
