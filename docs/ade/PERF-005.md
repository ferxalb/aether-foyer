# Cut 005.0 release-performance baseline

The manual **Linux CI** workflow builds with the locked release profile, runs the regular
debug tests and uploads a `release-performance` artifact. The collection step can run
when a test fails if the release build succeeds. Rust builds and tests for this checkout
run in GitHub Actions under the repository's build rules.

On the Linux Actions runner, from the checkout root after the release build, the workflow runs:

```sh
sh scripts/perf/baseline.sh "$RUNNER_TEMP/release-performance"
```

Use a fresh output directory. Keep competing workloads off the runner. Compare results on
matching hardware, toolchain, renderer and workload. The artifact's `environment.txt`
records the source SHA, tracked working-tree status, CPU, memory, OS, Rust toolchain,
Vulkan driver path and release executable digest.

| Artifact | Workload | Sampling |
| --- | --- | --- |
| `eval.json` | One short scripted turn, 2,000 scripted text deltas through the loop, and stop requested after the first scripted delta through the cancelled turn's return | One warmup and 30 samples of each |
| `eval.json` | Projection of nine earlier fixture turns plus the tenth at a 128,000-token budget. In-memory decode and replay of the same ten-turn JSONL, checked against the original | One warmup and 30 samples of each |
| `eval.json` | Direct fixture `read_file` execution and one approved shell command in a two-request scripted turn, including command startup, runtime and journaling | One warmup and 30 samples of each |
| `eval.json` | First text and stream return for the loopback HTTP/SSE adapter, with a roughly 256 KiB response and 1 KiB fixture writes | One warmup and 30 samples |
| `window.json`, `window.txt` | Fresh config per launch on Xvfb with Mesa software Vulkan. Startup uses the existing first-frame timing marker. Idle process CPU is sampled from 5–15 seconds after launch and reported as a percentage of one logical CPU. RSS is the process snapshot at the end of that window | 20 launches with the OS caches left warm between launches |
| `frames.jsonl`, `frames.txt` | Existing GPUI test-platform workloads for CPU frame preparation, including history, streaming and Universal Render. The test platform builds the scene without rasterization or GPU presentation | Sample count in each probe record |

The evaluator and Xvfb reports use nearest-rank percentiles. The existing GPUI probes
use the rounded index on the sorted sample array. Raw evaluator timings and window
samples are retained. The scripted turn includes request construction and the in-memory
journal. The cancellation fixture measures the loop's response to an observed stop
signal, excluding UI input and a stalled network read. Replay excludes disk I/O and UI.

Live-provider timing is a separate opt-in smoke run of
`target/release/aether-foyer --agent-eval --perf-samples 30 --live --json /tmp/foyer-live.json`.
It requires an authorized billing key in `ANTHROPIC_API_KEY`. The report records the
model and effort, with one run per live task. First-text percentiles count requests that
emitted text. Request-total percentiles count all attempted requests, so consult task
outcomes alongside timings. The 30 repetitions apply to deterministic probes.

## Verification for this cut

- Starting commit `351646908e75402fc5864d46f38ff62cb48f9937` had 55 passing vendor VT
  tests and 337 passing application tests in Linux CI. One application test failed and seven
  were ignored. The failing test was
  `harness::context_window::tests::the_window_of_a_past_request_is_what_it_was_when_sent`
  (expected `Some(2)`, observed `Some(0)`). The release build was skipped in that run.
  [Linux CI run](https://github.com/ferxalb/aether-foyer/actions/runs/47037292955)
- Shell syntax, Rust formatting and diff checks passed. A synthetic collector run verified
  the startup unit conversion, 20-sample p50/p95 summaries for startup, CPU and RSS,
  and JSONL extraction from the existing frame probes.
- This cut's release build, application tests and performance collection are pending.
  The implementation exists in the local working tree. GitHub Actions needs a published
  ref containing the changes, and repository rules require separate approval to create
  a branch or pull request. Local Rust builds are prohibited on the maintainer's Mac.
- macOS runtime timing and live inference are unmeasured. No live API credential was
  present in the task environment.

## Repeated cancellation

The release evaluator measures three local cleanup paths in addition to the scripted
turn probe. The loopback fixture goes silent after emitting text. Stop is requested
on an idle callback, with the socket read timeout configured to 200 ms. The report
records Stop-to-return and Stop-to-reader-release times, plus the active provider
reader count at each observation. An in-flight blocking read can survive the stream
return. The fixture's timeout differs from the production default of 120 seconds.
Connection setup and a live provider's network behavior require separate measurement.

The runtime probe starts a shell and child, stops their process group, and records
Stop-to-exit and Stop-to-cleanup times. It counts channel senders and control workers
at exit and after cleanup, and checks the process group for live members. The approved
tool probe stops a continuous output producer after the first output record. It checks
that the cancellation record precedes subsequent drained output and that the process
group has no live members when the turn returns. The existing forced-escalation tests
cover workers that ignore SIGTERM. These checks concern processes in the original
process group, and exclude zombies and processes that independently leave that group.

The evaluator reports raw observations and nearest-rank p50/p95 for each latency
with the same warmup and sample count as the other release probes. Debug stress tests
repeat the three resource probes 12 times and inject 32 cancellations into an already
buffered SSE response.

Cancellation verification on this change is pending GitHub Actions. The last Linux
CI run at `4c8be9f` predates these probes and reported 337 application tests passing,
one context-window test failing and seven ignored.
[Linux CI run](https://github.com/ferxalb/aether-foyer/actions/runs/47253863494)

## Cut 005.3 turn deadlines

Manual Linux CI runs the same release test fixture on the candidate and
`ab3ccb03f204537b401bfc8368994d20dfb5a7ca`. Each path has an 80 ms budget and a finite
provider response, delayed approval or sleeping command so both revisions return. Timing
starts at kernel entry and ends after the turn records its outcome in memory. The command
sample includes termination, exit observation and record publication. The comparison
reports raw overshoot samples per revision, and nearest-rank p50, p95 and candidate-minus-
baseline deltas after one warmup and 30 measured samples per path. Results are saved in the
`deadline` subdirectory of the `release-performance` artifact. This fixture excludes
persistent storage, UI scheduling and live inference.

The candidate has not run in GitHub Actions. No baseline or candidate overshoot values
have been collected for this fixture. The workflow requires a published ref containing
the candidate. The existing baseline performance report does not measure deadline
overshoot.

The execution deadline stops admission of new provider attempts and tools. The journal
can abandon a step ID request or durability acknowledgement while the session owner or
writer finishes it. Event delivery still applies bounded-queue backpressure, including
when recording a command's actual exit or the turn outcome. The command watcher can
start process-group termination during that wait. Cleanup can exceed the execution
budget while waiting for the process, draining output or escalating to SIGKILL.
Uninterruptible processes and descendants that leave the process group remain OS-level
limits.

A blocking filesystem call can outlive the deadline. This includes instruction capture,
path resolution, directory reads, edit staging and sync, and the final rename once issued.
The edit checks immediately before rename and cleans up staged data on expiry. A system
call admitted just before expiry may complete afterward. Git kills the child when a
deadline is observed, but reaping it can still block. A pipe reader can outlive the tool
if a descendant holds its pipe open. The HTTP loop can stop waiting independently of the
reader. Blocking DNS, connection setup and socket operations inside the HTTP library
can keep the reader alive after the loop returns.
