# ADE progress

Read this file first when resuming the work. Design: [DESIGN.md](DESIGN.md). Session
abstraction: [ARCHITECTURE.md](ARCHITECTURE.md). Storage contract:
[PERSISTENCE.md](PERSISTENCE.md). Agent runtime: [RUNTIME.md](RUNTIME.md), evaluation:
[EVALUATION.md](EVALUATION.md). Work surface UI: [UI-ARCHITECTURE.md](UI-ARCHITECTURE.md),
[RESEARCH-004.md](RESEARCH-004.md), [PERF-004.md](PERF-004.md). Acceptance:
[acceptance-004.json](acceptance-004.json) (milestone 004), [acceptance-003.json](acceptance-003.json)
(milestone 003), [acceptance.json](acceptance.json) (002) and
[acceptance-001.json](acceptance-001.json).

## Milestone 004: native UI and rendering architecture

Branch `claude/zen-turing-eami1a` from `main` at `339791c`; draft PR #7. The session reducer,
harness, execution authority, persistence, terminal engine, GPUI and the design system are
unchanged. Only presentation changed.

| Area | State |
| --- | --- |
| Virtualized timeline (`gpui::list`, stable row keys, splice/remeasure, tail follow, Latest) | Implemented; GPUI tests with real clicks and wheel |
| Incremental presentation (records read once, one turn re-derived per streamed chunk) | Implemented; counters asserted in tests |
| Native Markdown, code blocks, diff view, activity group, motion token | Implemented in `src/workspace/work/kit` |
| OpenMono (v1.001, checksums, OFL; reversible via `--font-mono`) | Implemented; terminal and code captured |
| Performance before/after (simulated frames, same VM) | Measured, PERF-004.md |
| Real-app frame counters (release, Xvfb, CPU only) | Measured, PERF-004.md |
| Presented-frame timing, 120 Hz, macOS GPU | **Not measured** (no display hardware; GPUI exposes no presentation time) |
| macOS GUI | Not verified (no macOS GUI session) |

### Decisions

- Use GPUI's own `list` (measured heights, logical anchor, `FollowMode::Tail`) rather than an
  entity per row or a second renderer.
- Rows are derived presentation records keyed by session ids. They never write the session.
- No extra coalescer: GPUI already draws once per refresh. The real app shows at most 3 records
  per frame after the first.
- Small bounded Markdown parser: links become text, and nothing from the model is clickable.
- The diff view draws the exact approval preview text, so approval still binds to what is shown.
- Step actions stay visible (not on hover), for keyboard and pointer parity.
- Activity groups fold only successful read-only calls run by policy.

### Evidence

- `cargo test` (debug, Linux): **320 passed**, 0 failed, 6 ignored (the perf scenarios).
- Benchmarks (PERF-004.md): at 10,000 items, warm redraw went from 2,858 to 2.19 ms p50. A
  streamed chunk after 1,000 items went from 297 to 1.86 ms p50. Typing went from 606 to
  2.99 ms p50. All are simulated frames.
- Visual capture (`scripts/visual/capture_ui.sh`, release binary, Xvfb): empty session,
  gallery dark/light, activity group expanded/collapsed, inspector open/closed, compact
  dark/light, a 10,000-item history with a rapid-scroll recording, the paced stream
  (recording, typing and scrolling away while it streams), the real diff approval, and the
  OpenMono terminal. Before/after: the baseline binary's approval capture
  (`capture_agent.sh`).

### Limitations

No pointer text selection in the timeline. No syntax highlighting. No Markdown tables. The
sidebar is not collapsed automatically in compact windows (`root.rs` is frozen). The terminal
drops combining marks (pre-existing). The builds were not verified on macOS GUI hardware.

### CI

The latest results are on the pull request. Linux CI, Installer integrity and Visual capture
passed on `8ab5e15`. A macOS universal CI dispatch stayed queued (no runner was assigned).

### Repository note: build output in the branch history (merge with squash only)

Two commits on this branch tracked a scratch Cargo target directory (`target-base/`, the
baseline build used for same-VM benchmarks): `76655f3` with 5,477 files (about 2.09 GB) and
`1664514` with 8,643 files (about 3.63 GB), 6,048 distinct objects in total. `881c0ee` removed
it from the tree; the final tree tracks no build output.

- **Review.** The files are compiler output: fingerprints, dependency info, `rlib`/`rmeta`,
  build-script output and the baseline binary. A scan for private keys, tokens, API keys, the
  release-key secret name, credentials and personal email found nothing. They do contain
  paths of the disposable build container, the compiler version and host triple, and example
  paths copied from dependency sources. No user, host or account identity was found.
- **Squash-merge required.** A merge commit or rebase would bring these objects into `main`.
  Squash-merging creates one new commit from the final tree, and `main` never references them.
- **What squashing does not remove.** The objects stay published. The branch, GitHub's
  `refs/pull/7/head` and any existing clones or forks still reach them. Deleting the branch
  after merging does not remove the pull request ref. Removing them for good needs a history
  rewrite (a force-push, not done here) and then GitHub Support to purge pull request refs and
  cached views. Anyone who already fetched them keeps a copy. Ordinary clones of `main`
  never download them.
- **Guard.** `.gitignore` ignores `/target-*/` (including `/target-base/`) and benchmark JSON
  lines. `scripts/check_tracked_artifacts.sh` fails if a commit tracks Cargo target
  directories, compiled artifacts or files over 5 MB; Linux CI runs it first.

## Milestone 003: native agent runtime

Implementation (event contract, Anthropic adapter, confined tools, turn loop, policy, context
projection, recovery, work-surface wiring, demos, evaluation harness) was done in
`9bd0c41`..`03cc1ad` and merged into `main` as `3ecbc0e` (PR #5). This session resumed from that
checkpoint on `claude/great-babbage-hzsf8c` and completed verification and delivery only. No
provider, subsystem or feature was added.

| Area | State |
| --- | --- |
| Turn loop, policy, tools, context, journal, recovery | Implemented and verified (scripted scenarios 1-17, C1, S1) |
| Anthropic Messages adapter | Implemented; verified against a loopback HTTP fixture only |
| OpenAI adapter: Responses API and Chat Completions (OpenAI and compatible servers) | Implemented against the official SDK's contract (PROVIDERS.md); unit and loopback-fixture tests written, **not yet run in CI**; no live server tried |
| Live inference | **Blocked**: no authorized API key; not sought elsewhere |
| Work-surface wiring (streaming, approvals, Stop, results, composer) | Verified by GPUI tests with real clicks and keys, and in the running app on Linux |
| Incremental updates | Verified: records reach only the work surface, in batches; the workspace is notified on status changes; records are appended, never rebuilt |
| Performance against `main` before 003 | Measured on one Linux VM (EVALUATION.md); provider latency blocked |
| macOS GUI | Not verified (no macOS GUI session); macOS CI runs tests and builds only |

### Completed in this session

- Evaluation scenario 17, context continuity across turns and a restart (`eval/continuity.rs`).
- GPUI test `turn_records_update_the_work_surface_without_rebuilding_the_workspace`
  (`work/incremental_tests.rs`). First run failed on two over-strict assumptions (one surface
  notification per record; a stable export header line); both were test assumptions, not
  product defects, and are documented in the test.
- `scripts/perf/compare.sh`: two builds, same display, alternating order.
- `scripts/visual/capture_agent_flow.sh`: recorded approval → result → follow-up → compact flow
  with an objective file check; the approval demo continues past Allow once. Both agent
  captures now run in the Visual capture workflow.
- Docs: EVALUATION.md (new), acceptance-003.json (new), README (Agent turns, preview),
  KNOWN_ISSUES.md (live path unverified, commands not sandboxed, unknown outcomes).

### Evidence

- `cargo test`: **303 passed**, 0 failed (Linux). Vendored VT parser: 55 passed.
- Agent evaluation (release build): 19/19 scripted scenarios pass; live: blocked.
- Visual captures run locally against the real binary: agent (01-03), agent flow (04-08 plus
  `flow.mp4`, file check PASS), persistence (01-11 plus the quit confirmation and `restart.mp4`).
- Performance (EVALUATION.md): no measurable change in first frame (119 → 118 ms p50) or idle
  CPU; +1.7 MiB resident, +2.9 MiB binary. Harness overhead 0.31 ms per request.
- Running app on Linux: screenshots 01-08 and `flow.mp4`.

### CI

Commits: `14ebae8` (head) and `a896626`. Code is identical between them; `14ebae8` changes only
the persistence capture script and KNOWN_ISSUES.md. Runs still in progress when this log was
written are marked as such. Check the pull request for their final state.

| Workflow | Commit | Result |
| --- | --- | --- |
| Linux CI (tests, VT parser, release build, version) | `a896626` | passed (run 46996021665) |
| Linux CI | `14ebae8` | **failed twice** (run 46997699264, attempts 1 and 2): `sessions_are_independent_real_terminals_scoped_to_projects` timed out waiting for PTY output; 302 other tests passed. The same Rust code passed on `a896626` and locally (303/303). The test was not changed by this milestone, and the cause is not established. It matches the intermittent timeout in KNOWN_ISSUES.md, but two consecutive failures mean it is more than rare. Open item 4 below |
| Installer integrity (push and pull request) | `14ebae8` | passed (runs 46997692993, 46997699476); also passed on `a896626` |
| macOS universal CI (native tests + release builds) | `a896626` | in progress (run 46996033802) |
| Visual capture | `a896626` | failed in the persistence capture: the script never answered the quit confirmation added in `eef7a3f` (also failed on `03cc1ad`). Fixed in `14ebae8` and the full capture passed locally |
| Visual capture | `14ebae8` | in progress (run 46997699347). It uploads `visual-review` with `agent/` and `agent-flow/` (screenshots and `flow.mp4`) |

### Remaining blockers

1. Live verification against the Anthropic API with an authorized key (run the live evaluation;
   record latency, caching and usage in EVALUATION.md).
2. macOS GUI pass by a person: approvals, Stop, compact layout, both themes.
4. Investigate the Linux CI timeout in `sessions_are_independent_real_terminals_scoped_to_projects`
   (failed twice on `14ebae8`, passed on identical code at `a896626`). Do not merge before it is
   understood or passes reliably.
3. Streaming as it arrives was seen only as finished text in screenshots (the fixture answers
   instantly); a live run would show it.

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
