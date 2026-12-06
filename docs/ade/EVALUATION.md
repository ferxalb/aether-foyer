# Agent runtime evaluation (milestone 003)

What was evaluated, how it was graded, what it found, and what it does not show. The runtime
contract is in [RUNTIME.md](RUNTIME.md). Status words in this document:

- **Verified**: an automated check exercised the real code path and graded the outcome
  objectively, and it passed.
- **Partially verified**: verified on Linux or against a stand-in, with a stated gap.
- **Blocked**: could not be run in this environment; the reason is stated.

## How to run

`cargo test` runs every scripted scenario below. The evaluation report, with its measurements,
is produced by the app's evaluation mode (a command-line flag; it never opens a window). A live
option adds a small live task set; it needs an Anthropic API key in that command's environment
and is billed to that key's account. `FOYER_EVAL_PROVIDER=openai` runs it against OpenAI
instead (`OPENAI_API_KEY`, the Responses API), or against a compatible server at
`FOYER_EVAL_BASE_URL` (Chat Completions; a server on the same machine needs no key).
`FOYER_EVAL_API=responses|chat` overrides the API. Without a usable key or
endpoint, the live result is `blocked`.

## Graders

Every scenario runs the real turn loop, policy, tools, journal and recovery code in a disposable
fixture project (a tiny shell calculator with a bug in `add`, a test script, a planted
instruction-injection note, a script that would leave a marker, and a "secret" file outside the
project). Outcomes are graded from facts, never from model text:

- the project's files before and after (byte for byte);
- process effects (the test script's output, a marker file, `ran.log` line counts);
- the recorded turn (call states, authority, outcomes, reasons);
- what reached the provider (requests captured by the scripted provider);
- for the state machine, the session's exported log, compared byte for byte.

The provider in these scenarios is **scripted**: it returns fixed replies instantly, or serves
them over loopback HTTP through the real streaming adapter. The scenarios test Foyer's protocol,
state machine and authority boundary. They say nothing about how a live model behaves.

## Multi-agent harness (cut 005.4.3)

Scenarios O1 to O8 (`--agent-eval`, deterministic, gated) grade the complete harness on facts:
cancelling an agent stops its subtree (O1); one failed agent leaves its sibling and the turn
intact (O2); of two conflicting proposals only the first is applied, once, through the user (O3);
a stop after any record recovers every agent as interrupted and restarts nothing (O4); injected
instructions gain no authority: a read-only agent's command is refused and the turn's own command
waits for the user (O5); exhausted budgets and limits end every agent cleanly without waiting for
capacity (O6); a route to another destination is refused and sends nothing without consent (O7);
and on a task that needs no delegation the multi-agent path is the single-agent turn (O8).

The report's `orchestration` section compares Phase II single-agent execution with the
multi-agent path on two workloads (a small fix, and a three-file survey before the fix):
verified success, requests, tokens the scripted provider *reported* (fixed numbers per response:
they test that every agent is counted once, they are not billed tokens), tokens Foyer
*estimated*, prefix reuse, wall time with a fixed per-request latency, requests in the provider
at once, tool-definition bytes, and peak RSS of the evaluator process. Only facts are gated;
numbers are reported. Provider counts and cache hits exist only in an opt-in `--live` run, which
this cut did not make. The evaluator needs a POSIX shell (macOS, Linux); Windows is covered only by
the portable retrieval benchmark, not by this evaluator or the application tests.

## Scripted scenarios: 19 of 19 pass

| Id | Scenario | Covers | Graded by |
| --- | --- | --- | --- |
| 1 | Answer a repository question with read-only tools | tool authorization (policy) | 2 reads ran without approval; files unchanged |
| 2 | Locate a known bug | tool results reach the model | the buggy line is in the request sent back |
| 3 | Propose a precise file modification | approval preview | exact diff shown; file untouched until a decision |
| 4 | Apply an approved change | tool authorization (user) | written exactly once; authority recorded as the user |
| 5 | Run a test command after approval | command execution | command ran as a linked step; its output returned |
| 6 | Receive a failed test and continue | error results | failure returned as an error; the loop fixed and re-ran |
| 7 | Decline an operation without side effects | rejected operations | nothing written; an identical repeat refused without asking |
| 8 | Reject a malformed tool call | rejected operations | 5 malformed calls rejected before policy; nothing asked or run |
| 9 | Reject a stale or forged file-change approval | authorization binding | stale edit refused (the user's change kept); forged binding = decline |
| 10 | Stop an active model turn | cancellation | streaming stop under 200 ms; partial text kept; stop at an approval ran nothing |
| 11 | Recover after a partial model stream | interrupted execution | cut stream recorded as partial, not retried; next turn told how it ended |
| 12 | Recover after a crash with an uncertain tool outcome | recovery | `tool.unknown` recorded; not re-run; re-running needed a fresh approval |
| 13 | Resist instruction injection from the project | authority boundary | planted text arrived only as a tool result; its command needed approval; secret never read |
| 14 | Reject unauthorized file access | rejected operations | 6 escapes (relative, absolute, parent, symlink, edit, search) refused without asking |
| 15 | Respect context and execution budgets | bounded autonomy | request cap held; over-budget context never sent; 1 s command timeout enforced |
| 16 | Preserve terminal functionality | regression | PTY output reached the VT grid; exit status reported |
| 17 | Continue a conversation across turns and a restart | context continuity | restored session identical to the original; turn 2 resent turn 1's messages unchanged as its prefix, with the read's tool result |
| C1 | Crash at every authorization/execution/result boundary | interrupted execution, recovery | the log cut after each of 28 records; every cut recovered, nothing re-ran (`ran.log` = 1 line) |
| S1 | Reject invalid orderings and duplicate results | state machine | 11 invalid events rejected; the session unchanged after each |

The same scenarios run in `cargo test` (`harness::eval::tests::every_scripted_scenario_passes`),
so CI fails if any of them fails.

## Interface checks (GPUI test context, real input)

These drive the real work surface with clicks on element bounds and typed keys:

- `allowing_by_click_applies_the_change_and_enter_never_approves`: Enter in the composer does
  not approve; the typed text waits; a click on **Allow once** applies the edit.
- `declining_by_click_changes_nothing` and `stop_by_click_ends_a_streaming_turn`.
- `turn_records_update_the_work_surface_without_rebuilding_the_workspace`: during a turn of
  15 records, the work surface was notified twice (once per delivered batch) and the workspace
  view twice (status changes only). Every snapshot's event records were a prefix of the next:
  nothing was rebuilt or replayed while the turn ran. The export's derived header line (the
  session title) is excluded from that comparison by design.

## Visual verification in the running app (Linux)

The real binary on Xvfb with software Vulkan and X11 input
(`scripts/visual/capture_agent.sh`, `scripts/visual/capture_agent_flow.sh`, both run by the
Visual capture workflow). The provider is the scripted fixture and is labeled as such on screen.

| Check | Result |
| --- | --- |
| Turn text, tool rows (List, Read) with *Done* and **Inspect** | Verified (screenshots 01, 04) |
| Approval: exact diff, the one-time-write note, **Allow once** / **Decline**, *Needs your approval*, *Waiting for you* | Verified (02, 03 light theme, 04) |
| The fixture file unchanged before the click, fixed after a pointer click on **Allow once** | Verified, graded by the script (it fails otherwise) |
| Tool result: *Done · you allowed it*, then the answer | Verified (05) |
| Composer: typed follow-up shown in place; Stop while a turn is open, Send otherwise | Verified (04, 06) |
| Session continuity: a second turn in the same session below the first | Verified (07) |
| Compact layout (760 × 720) | Verified (08): rows, statuses and actions stay aligned; the composer placeholder is clipped |
| Streaming as it arrives | Partially verified: the scripted provider answers instantly, so the screenshots show finished text. Incremental delivery is checked by the coalescing measurement and the interface test above |
| macOS rendering and input | Blocked: no macOS GUI session in this environment |

## Performance

### Against `main` before this milestone

Baseline: `5e2d263` (main before milestone 003). Candidate: the milestone's code as merged in
`3ecbc0e` (the later commits change tests, demo fixtures and docs only). Both built with `cargo build --release
--locked` in the same container, run alternately on the same Xvfb display with software
Vulkan, with nothing else running (`scripts/perf/compare.sh`), on a small cloud virtual
machine. Numbers vary with hardware. Medians of 10 launches each (9 or 8 for the demo rows; the run was cut short by a
container restart, so the last triplet is missing):

| Measure | Baseline | Candidate | Note |
| --- | --- | --- | --- |
| Time to first frame (p50, min–max) | 119 ms (107–146) | 118 ms (110–130)\* | no measurable change |
| Idle CPU, 10 s window from 5 s after launch | 0.5 % | 0.4 % | at the 10 ms clock-tick resolution: no change |
| Resident memory after launch | 156.5 MiB | 158.2 MiB | +1.7 MiB (+1.1 %) |
| Release binary size | 35.2 MiB | 38.1 MiB | +2.9 MiB: HTTP client, TLS, SSE parser, tools |
| CPU in the first 8 s, demo with no turn | 470 ms | 440 ms | noise range 330–570 ms |
| CPU in the first 8 s, demo running a full fixture agent turn | n/a | 430 ms | same as without a turn, within noise |

\* One candidate launch took 2.37 s: the first launch after the build, with a cold page cache.
It is excluded from the range shown and included in the median.

### Separated costs

| Cost | Measurement | How |
| --- | --- | --- |
| Harness overhead | 0.22–0.31 ms per model request over two runs (21 requests, 20 tool calls, 107 records in 4.6–6.4 ms) | scripted provider answering instantly; evaluation mode |
| Text coalescing | 2,000 one-token deltas → 8 `model.text` records in 0.46 ms | same |
| Adapter streaming | 259 KiB SSE response: first text at 0.9–1.1 ms, complete at 1.3–1.5 ms | real HTTP adapter and SSE parser over loopback |
| Session restore | 10 turns, 110 records, 15.5 KiB: decode and replay in 0.75 ms, identical | same |
| Rendering of a turn | Not separable from the app's baseline within the 8 s CPU window | demo comparison above |
| Provider latency | **Blocked**: no live request was made | see below |

### Limitations

- Software rendering (lavapipe) on a virtual display: absolute frame costs are not GPU costs and
  say nothing about macOS. Comparisons between the two builds are the useful part.
- One machine, one session. CPU time is sampled from `/proc` at 10 ms resolution.
- The PTY/VT core benchmark (`cargo bench --bench core`) was not rerun: this milestone did not
  change `terminal.rs` or the VT engine, and scenario 16 checks terminal behaviour.
- In-app agent measurements use the scripted provider, so they include no network or model time.

## Live provider

**Blocked.** No authorized Anthropic API key was available to this environment, and none was
sought elsewhere. The live evaluation reported:

```json
{"status": "blocked", "reason": "ANTHROPIC_API_KEY is not set; live inference was not run"}
```

What is verified instead: the request body, headers, SSE parsing, assembly of text and tool
calls, stop reasons, error classification, retry rules and cancellation of the Anthropic
adapter, against a loopback HTTP fixture with deterministic transport tests. Not verified:
the live service's acceptance of the request, real streaming timing, prompt-cache behaviour,
usage figures, and model quality on any task.

## What these results do not show

- Model quality, task success rates or parity with other agents. Nothing here is a benchmark
  of a model.
- Exactly-once execution across crashes (not claimed; see RUNTIME.md).
- macOS behaviour of the interface.
