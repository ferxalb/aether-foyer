# Work-session persistence (milestones 002 and 003)

Status: implemented. This document is the contract for how Foyer stores work sessions, what it
guarantees, and what it does not. Code: `src/work/store/` (no GPUI), `src/work/codec.rs`,
`src/work/reduce.rs`, `src/work/budget.rs`, and the workspace glue in
`src/workspace/work/persist.rs`.

## Decision: JSON Lines, one file per session

The event contract (v1) was already a sequence of versioned JSON objects, and **Copy log**
already exported it as JSON Lines. Storing exactly that keeps one format for export, storage
and replay, needs no new dependency, and keeps the files readable with ordinary tools.

SQLite was considered and not adopted. Nothing in this milestone needs queries, cross-session
transactions or concurrent writers: each session is appended by one writer and read whole on
start. A database would add a native dependency, a second schema to migrate, and binary files
that are harder to inspect or recover by hand. Revisit it if history needs search across
sessions or lazy loading of very large histories (see Limits).

## Layout

The store sits beside the configuration file, in a `work` folder:

| Path | Content | Written |
| --- | --- | --- |
| `work/sessions/<16 hex>.jsonl` | One session: a header line, then its events | Appended |
| `work/state.json` | The session each project shows | Replaced atomically (temp file + rename) |

The first line of a session file is its header:

```json
{"v":1,"type":"session","session":"3f2a…","created":1796234545541,
 "project":{"id":"eb9f…","name":"demo-project","path":"/path/to/project"}}
```

Every later line is one event of the v1 contract (see [ARCHITECTURE.md](ARCHITECTURE.md)).

## Identity

- **Sessions** get a random 64-bit id, checked against every session in memory and every
  session file found on disk, including unreadable ones. Ids are never reused after a restart,
  unlike the counter used in milestone 001. Before appending to an existing file for the first
  time, the writer checks that its header names the same session (id and creation time). A
  collision or an unreadable header therefore never mixes two histories: the session is reported
  as not saved instead.
- **Steps** are numbered per session. After a restore, new steps continue after the highest
  restored id.
- **Projects** get a random 128-bit uid stored in the configuration as
  `project_uid=<index>\t<uid>`. It is a separate line, so older builds ignore it and still read
  the project list. A session binds to the project with its uid. If no project has that uid (an
  older build rewrote the configuration, or the project was removed and added again), it binds to
  the single project with the same folder. If neither matches, the session stays on disk
  unchanged and reappears when a matching project exists. Renaming and reordering projects do not
  affect history.

## Write policy and durability

- Disk work never runs on the UI thread. Restoring runs on the background executor. All writes
  go through a single writer thread fed by a channel.
- After each batch of events is applied (at most 64 runtime messages per UI update), the
  session's new records are handed to the writer thread, which appends them in order.
- **Correction (milestone 003).** Milestone 002 said that if Foyer crashes, nothing already
  applied is lost. That overstated it. Records are in the operating system's file cache only
  once the writer has written them. Records still queued for the writer (normally for
  milliseconds, longer if the disk is slow) are lost if the process dies. They are never
  partially applied: a cut-off last line is classified and skipped on restore.
- `fsync` (`sync_data`) follows the end of each step (`command.exited`, `command.interrupted`, a
  failed start, a recorded instruction, `turn.ended`), each deletion (directory sync) and the
  state file. Creating a session file also syncs its directory (milestone 003; before that a
  new file's directory entry was not synced). If the operating system crashes or power is
  lost, history can lose records written since the last of those.
- **Before an agent edits a file or runs a command** (milestone 003), Foyer waits until
  `tool.started` and everything before it are on the storage device. If that cannot be
  confirmed, the call is not run. A crash can therefore never leave a side effect with no
  record that it might have happened. See [RUNTIME.md](RUNTIME.md).
- Quitting records running commands as interrupted, then waits up to 2 seconds for queued
  writes.
- If a write fails, the session is marked **Not saved: \<reason\>** in its header. Foyer stops
  writing that session, because a file with a gap would replay differently from what happened.
  The session keeps working in memory. Other sessions are unaffected.

## Storage limits

| Limit | Value | What happens past it |
| --- | --- | --- |
| Output kept per step | first 512 KiB + last 512 KiB | The middle is counted and recorded as one `output.elided` event at the place it was left out |
| Line length read back | 8 MiB | The line is skipped and kept on disk |
| Steps per session, sessions, total size | none | History is kept until deleted |

While a command runs, the kept end lives in memory and is written when the step ends. If Foyer
stops unexpectedly, the saved log has the beginning of the output, and the step is restored as
interrupted. The live view can show more lines than were kept (its own limit is 10,000 lines).
After a restart, the view shows exactly what the log kept, with a marker:
`… 3.4 MB of output not kept …`. The step and the inspector state the kept and omitted sizes.

All saved sessions are read into memory when Foyer starts, in the background. Very large
histories cost memory and start-up I/O. Lazy loading is future work.

## Recovery

Loading only reads. It never rewrites, truncates or deletes a file.

| Found on disk | Result |
| --- | --- |
| A last line cut off mid-write | Skipped and counted. Before the next append, Foyer ends the line with a newline, so the fragment stays a separate record and does not corrupt the next one |
| A line that is not JSON | Skipped, counted, kept |
| `v` newer than this build (or `0`) | Skipped, counted, kept |
| An unknown `type` in v1 (added by a newer build) | Skipped, counted, kept |
| A known type with a missing or invalid field | Skipped, counted, kept |
| An event that contradicts the log (output for a step that never started, a second end) | Rejected by the reducer, counted, kept |
| A file without a valid header for its name | Not loaded, left untouched, its id reserved, and a note says how many files could not be read |

A session with skipped records says so in its header (*N saved records could not be shown*).

## Lifecycle across shutdown and crashes

Replay rebuilds state through the same validated reducer as live events. It never starts,
signals or re-runs anything.

| Situation | Recorded | Shown |
| --- | --- | --- |
| The process exited | `command.exited` (code, signal, `forced`) | Succeeded / Exit n / Signal n |
| The user asked to stop it | `cancel.requested` | Stopping (still running) |
| It ended after that request, whole process group gone | `command.exited` after the request | Cancelled |
| SIGTERM was not enough | `command.exited` with `"forced": true` | Cancelled, "some of its processes ignored the stop request and were killed" |
| Foyer quit while it ran | `command.interrupted` `reason: "quit"` (Foyer sent SIGKILL to the group and did not see the exit) | Interrupted |
| Foyer crashed, was killed, or the end record was lost | `command.interrupted` `reason: "unobserved"`, written on the next start | Interrupted, "how it ended is unknown" |

Agent turns (milestone 003) follow the same rule. On restore, or when Foyer quits during a
turn, an open turn is closed. Calls that started but whose end was not recorded become
`tool.unknown`, the agent's running commands become `command.interrupted`, calls waiting for
approval become not run, and the turn ends as `interrupted`. Nothing is re-run, and the next
turn tells the model what is unknown (see [RUNTIME.md](RUNTIME.md)).

On restore, a step that was running is never shown as running, succeeded, failed or
cancelled. Its recorded pid is shown as a fact but never signalled, because it may now belong to
another process. Interrupted commands are not restarted automatically. **Run in terminal** and
re-typing them (↑ recalls them) are the explicit ways to run them again.

## Schema evolution

- New event types and new optional fields are added within v1. Readers skip and preserve
  what they do not know. Milestone 002 added `command.interrupted`, the optional
  `forced` field of `command.exited`, and the position rule for `output.elided` this way.
  Milestone 003 added the `turn.*`, `context.*`, `model.*` and `tool.*` types, and the origin
  value `"agent"` (with `turn` and `call`) on `command.started`. A milestone 002 build skips
  those records, and the output of the agent's commands with them, and keeps the file intact.
- Changing the meaning of a field, or removing one, requires `v: 2`. Older builds skip v2
  records and keep them. A v2 reader must keep reading v1.
- Files are never migrated in place. A future migration should write new files and leave the
  old ones until it is verified.

## Privacy, retention and deletion

Work history can contain secrets, credentials, proprietary code and personal data, because it
stores commands, their output and instructions verbatim.

- **Location and permissions.** History is stored in the per-user configuration folder. The
  `work` and `sessions` folders are created owner-only (0700) and files owner-only (0600).
  Existing ones with wider permissions are tightened on the next write.
- **What leaves the computer.** Foyer does not upload or sync history. An agent turn
  (milestone 003, only after you save an API key) sends that turn's request to the Anthropic
  Messages API: your instruction, the project's AGENTS.md or CLAUDE.md, earlier turns of the
  same session, and what the agent reads or runs in the project. Shell commands and
  instructions recorded without a provider are never sent.
- **No credentials as metadata.** Session metadata is the session id, its creation time and
  the project's uid, name and folder. Steps record the command line, folder, environment name
  (`local`), origin and pid. Turns record the provider name and model. Environment
  variables, tokens and provider credentials are not recorded. The API key lives only in the
  system credential store (Keychain on macOS, the Secret Service on Linux). It is never in
  the configuration, history, drafts or error text. Model and effort preferences are in
  `work/agent.conf`.
- **No redaction.** Foyer does not detect or mask secrets. Whatever a command prints, or what
  you type, is stored as is. Use a temporary session for sensitive work.
- **Temporary sessions.** *New temporary work session* (command palette) creates a session that
  is never written to disk. Its header says **Temporary · not saved**. Turning off **Save work
  sessions** (Settings › General) makes every new session temporary. Existing history is kept
  until deleted. A temporary session's agent turns are not written anywhere either. Foyer
  keeps no provider cache, auxiliary log or recovery record of them, and composer drafts are
  held in memory only. The provider may still retain requests under its own policy.
- **Retention.** History is kept until you delete it. There is no automatic expiry.
- **Deleting a session.** **Delete** in the session header asks once, inline, then removes
  that session's file from disk. There is no undo. A session with a running command cannot be
  deleted until the command ends. Temporary sessions show **Close** instead.
- **Deleting everything.** Settings › General › **Delete all…** (two clicks) removes every
  session file and the state file. Sessions with a running command stay open as unsaved
  sessions.
- **Removing a project** deletes no history. Its history stays on disk and returns if the same
  folder is added again. Delete it explicitly if it should go.
- **Deletion limits.** Deleting removes the file. It does not overwrite the disk blocks, so
  copies can remain in file-system snapshots, backups (such as Time Machine) or on the storage
  device until they are reused.
- **Review artifacts.** The visual capture scripts run in a throwaway home folder with a sample
  project, so screenshots and recordings contain no personal history, paths or credentials.
