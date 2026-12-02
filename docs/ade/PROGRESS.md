# ADE progress

Read this file first when resuming the work. Design: [DESIGN.md](DESIGN.md). Session
abstraction: [ARCHITECTURE.md](ARCHITECTURE.md). Storage contract:
[PERSISTENCE.md](PERSISTENCE.md). Acceptance: [acceptance.json](acceptance.json) (milestone 002)
and [acceptance-001.json](acceptance-001.json).

## Milestone 002: persistent work

Branch `claude/wonderful-hamilton-zs9xv6` from `main` at `ec142ce` (PR #3 was already merged
when this milestone started; its fixes are therefore in this branch, not in PR #3). Draft PR #4.

| Area | State |
| --- | --- |
| Review of milestone 001 (four findings) | All four confirmed and fixed, with regression tests |
| Stable ids (`work/ids.rs`, `project_uid` in config) | Done |
| Validated reducer (`work/reduce.rs`), codec with classified decoding (`work/codec.rs`) | Done |
| Output budget, first and last 512 KiB plus a positioned gap (`work/budget.rs`) | Done |
| JSONL store: writer thread, restore, recovery, state (`work/store/`) | Done |
| Interrupted outcome (`command.interrupted`: quit / unobserved) | Done |
| Workspace: restore, selection, delete, temporary, settings, history palette, recall | Done |
| Visual capture across restarts (`scripts/visual/capture_persistence.sh`) | Done, also run by the Visual capture workflow |
| macOS GUI verification | Not done: no macOS GUI session is available to this environment |
| Provider integration | Not started, by design (next milestone) |

### Review findings (phase 1)

1. **Process-group cancellation: confirmed.** Two new runtime tests failed on the unchanged
   runtime. When the shell died on SIGTERM and its child ignored it, the exit was reported as
   `signal 15` (shown *Cancelled*) while the child ran and no SIGKILL was ever sent. When the
   shell trapped TERM and exited 0, the step showed *Succeeded / Finished before the cancel took
   effect* with a survivor. Cause: escalation and the exit report followed the leader's exit.
   Fix: both follow group membership (`process_group::alive`, zombie-aware), and
   `ExitFacts::forced` records a needed SIGKILL (exit 0 + forced after a request is
   *Cancelled*). Not changed: background processes left after a normal exit are not killed
   (documented).
2. **Project identity: confirmed.** `WorkSession.project` was the workspace's per-run index.
   Replaced by `ProjectUid` stored in the configuration on its own line, which older builds
   ignore. Sessions also store the project's name and folder, and bind by folder when the uid is
   unknown.
3. **Bounded output: confirmed.** The log kept the first 1 MiB per step, and `output.elided`
   was appended at exit and ignored by the reducer, so after a restore the step would have
   silently lost both its end and the truncation. Now the first and last 512 KiB are kept,
   with one `output.elided` in place. Replay shows a marker and the step states the sizes.
4. **Instruction-only sessions: confirmed.** They derived `SessionStatus::Done` and showed the
   hollow "finished" mark. New `Recorded` status, with no mark.

### Decisions

- JSON Lines, one append-only file per session; no new dependency (SQLite rationale in
  PERSISTENCE.md).
- Files are never rewritten. Recovery skips, counts and preserves. A cut-off line is terminated
  before the next append.
- Recovery writes `command.interrupted {reason: "unobserved"}` once, so the stored log, not a
  load-time guess, carries the fact. A quit writes `reason: "quit"`.
- Saving is the default and is not announced. Only exceptions get text.
- Delete is an inline confirmation, not a modal. Delete all takes two clicks in Settings.
- Recall starts only from an empty composer, so it never replaces typed text.
- `Workspace` gained one settings flag (`save_work_history`) beside the other settings flags.
  `Project` gained `uid`. Everything else is in new modules.

### Evidence

- `cargo test`: **254 passed** (213 at the milestone 001 baseline, plus 41 new), three
  consecutive runs on Linux with no failures. Milestone 001's session and event tests were
  adapted to the new API (`apply` returns a `Result`, sessions take a `ProjectRef`, the JSON
  tests moved to `codec_tests.rs`) with the same assertions. VT
  parser: 55 passed. Release build succeeds and `--version` matches.
- New GPUI tests restart Foyer over the same configuration folder through the app's quit path,
  with typed commands, real keys, clicks and the palette (see acceptance.json for names).
- Clippy: no findings in the new or changed work modules (one pre-existing finding remains in
  `config.rs`). rustfmt applied to new and changed files, except `root.rs`, which only received
  thin hooks.
- The real binary on Linux (Xvfb, software Vulkan, real X11 input), in a throwaway home folder:
  history before quit, a running command, the quit, the relaunch (selection restored, the
  command *Interrupted*, never re-run), history in the palette, recall, a temporary session, a
  SIGKILL crash and relaunch (*Interrupted*, unknown outcome), the light theme and a compact
  window, plus a 42 s recording. The milestone 001 capture was rerun for regressions.
- Observed and not fixed (pre-existing, also with terminal sessions only): on Linux under Xvfb,
  Ctrl+Q quit without the confirmation dialog. The quit path still recorded running work as
  interrupted.
- CI: see below.

### CI

Commits on this branch: `9bf1925` (code), `9c7166c` (docs, capture script), `1267d7d`
(progress log, capture script fix, CLAUDE.md).

| Workflow | Commit | Result |
| --- | --- | --- |
| Linux CI (tests, VT parser, release build, version) | `1267d7d` | passed (run 46940228605); also passed on `9c7166c` |
| Visual capture (milestone 001 scenario + restart scenario) | `1267d7d` | passed (run 46940228620); artifact `visual-review` holds `persistence/` with 11 screenshots and `restart.mp4`, checked by download |
| Installer integrity (pull request) | `1267d7d` | passed on macos-15 and macos-15-intel (run 46940228814) |
| Installer integrity (push) | `1267d7d` | the macos-15 job got no runner and was cancelled after 15 minutes in the queue; re-run requested. The Intel job passed |
| macOS universal CI (native tests + release builds) | `9c7166c` | passed on arm64 and x86_64 (run 46938628019). Differs from `1267d7d` only in docs and the capture script |

CI on macOS runs the test suite and builds; it is not a GUI check.

### Remaining blockers and next steps

1. macOS GUI pass by a person (Apple silicon and Intel): restart, interrupted states, recall,
   delete confirmation, both themes.
2. Lazy loading of large histories (headers first), if history size warrants it.
3. First model provider behind `Origin::Provider`, appending through `WorkSession::apply`
   (milestone 003).

## Milestone 001: ADE foundation (summary)

Work-session core, work surface, composer, inspector, local runtime, Work/Terminals switch and
the visual capture workflow. Merged in PR #3 as `ec142ce`. Its acceptance record is
[acceptance-001.json](acceptance-001.json).
