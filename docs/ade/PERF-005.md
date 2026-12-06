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

## Cut 005.3.1 repository retrieval

### Audit of the previous `files.rs`

The previous `list_files` and `search_text` walked every entry except `.git`. Build output,
dependencies and anything excluded by `.gitignore`, `.ignore` or `.git/info/exclude` were
listed and read. Each directory was collected and sorted, then each entry was examined with
`symlink_metadata` and, for files, `is_file`. Each searched file was resolved again through
`Root::resolve`, which canonicalizes the path, then read whole, validated as UTF-8 and
scanned line by line with `str::contains`. Text that was not UTF-8 was skipped silently.

Results could look exhaustive when they were not. When the 5,000-file limit was hit with no
match, the tool returned `No matches` with no marker. Files over 1 MiB, binary files and
unreadable files were skipped without notice. A search with exactly 100 matches reported
that it had stopped at 100. Head-and-tail truncation could cut through the middle of the
match list. Queries were literal and case-sensitive, and files could not be filtered by name.

### Change

Both tools walk with `ignore::WalkBuilder` from the `ignore` crate, the walker ripgrep uses.
The walker applies `.gitignore` (inside a git repository only, as ripgrep does), `.ignore`,
`.git/info/exclude` and the user's global git excludes. Dotfiles are kept, `.git` is never
entered and symlinks are not followed. A path named explicitly is always walked, even when
the repository excludes it. Entries are visited in name order, so limits cut off the same
files on every run.

Search compiles one `regex` matcher. A literal query is escaped, so it uses the same
memchr and Teddy literal paths as ripgrep. Each file is read once with a cap of 1 MiB plus
one byte, rejected if it contains a NUL byte, and searched as one buffer. Line boundaries
and numbers are computed only around matches. A match that spans a newline counts only if
its line matches on its own. Non-UTF-8 lines are shown lossily instead of being dropped.
The new optional `regex`, `ignore_case` and `glob` inputs narrow a search. The `glob` input
uses gitignore syntax relative to `path`. Unlike ripgrep's `--glob`, it is checked after
the repository's exclusions, so it never brings an excluded file back. Existing calls with
only `query` and `path` parse and behave as before, apart from the exclusions and the
status line.

Every search result ends with one status line. `[complete: …]` means every eligible file
was searched. `[incomplete: …]` lists each reason the search was not exhaustive: the
100-match limit (reached only when a 101st match exists), the 5,000-file or 64 MiB read
limit, the result size limit (matches are dropped whole, never cut), files over 1 MiB (the
first three are named) or entries that could not be read. Path confinement is unchanged:
`Root::resolve` checks the requested path, and the walker never leaves it through a symlink.
Cancellation and the deadline are checked before every entry and after every read. The tool
names, the event contract and the stored transcript are unchanged.

A second audit pass covered the depth limit, skipped-file bookkeeping, Windows paths and
confinement. A search no longer stops silently at its 32-level depth limit: each non-empty
folder at the limit makes the result incomplete and is reported. Skipped files and folders
are counted, and only the first three are named, so the memory they use stays bounded.
Result paths use `/` on every platform, and either separator is accepted in input. On
Windows, drive-relative, rooted and UNC paths are rejected, and a `:` in a component (an
NTFS stream) is refused. A file replaced by a symlink after the walk saw it is never read
through the link. Unix compares the opened file's device and inode with what the walk saw,
and Windows opens the path without following a reparse point. Such a file is reported as
unreadable. Ignore files above the project root, and the user's global git excludes, are
read only to decide what to skip; their contents never reach the model.

### Benchmark

`benches/retrieval` is a GPUI-free crate that compiles `files.rs`, `search.rs`, `paths.rs`
and `deadline.rs` directly from the tree under test. `scripts/perf/retrieval.sh` builds it
against the checkout and a baseline tree, `origin/main` by default, on the same runner. Both
builds then run on one shared deterministic fixture. The fixture has 300 source files, 20
docs, 2,000 files under a `node_modules/` excluded by `.gitignore`, 4,000 generated sources
and four 2 MiB blobs under an excluded `target/`, binary assets, an excluded minified bundle
and `.git` objects. Four searches and one listing are measured. Each search reports
nearest-rank p50 and p95 latency after one warm-up and 30 samples, the result size, and
precision and recall against the fixture's ground truth: matching lines in files the
repository does not exclude. Only the adapter call is timed. The baseline's replay and the
candidate's counter run happen after the timed samples and after the OS-counted call. A
`tests/` folder that sorts after the excluded `target/` checks whether an exhaustive result
is claimed for a search that spent its file budget before reaching tracked files.
`benches/retrieval` also carries portable conformance tests for the adapters, which run on
all three runners because the application's own tests do not build on Windows. It also reports whether the result claimed to be exhaustive
and whether that claim was true, and the entries, files and bytes read. A candidate reads
these counts from the adapter. A baseline gets them from a replay of the old algorithm,
because the old code has no counters. On Linux, the process read counter is reported for
both builds as a cross-check. `.github/workflows/retrieval-perf.yml` runs the comparison
on macOS, Windows and Linux runners and uploads the JSON reports.

### Results

These results come from the `Retrieval comparison` run on commit `e2c08f2`, executed as the
pull request's merge commit, against baseline `a4a6ec9`. It ran on GitHub-hosted macOS
(arm64), Windows (x86_64) and Linux runners, with 30 warm samples per case. Latency is
nearest-rank in milliseconds, shown as baseline → candidate. Timings depend on the hardware
and filesystem, so compare the two revisions within one runner.

| Case | macOS p50 / p95 | Windows p50 / p95 | Recall | Files read | Bytes read | False complete claim |
| --- | --- | --- | --- | --- | --- | --- |
| symbol, whole repo | 4.5 / 7.6 → 6.0 / 8.2 | 11.4 / 12.6 → 9.2 / 11.6 | 0.09 → 1.00 | 125 → 356 | 787,167 → 685,250 | no → no |
| symbol, one module | 0.47 / 0.49 → 0.37 / 0.50 | 1.33 / 1.46 → 0.86 / 0.94 | 1.00 → 1.00 | 15 → 15 | 16,807 → 16,807 | no → no |
| common token, capped | 90.9 / 104.3 → 0.84 / 1.20 | 184.9 / 192.2 → 1.55 / 1.61 | 0.022 → 0.022 | 2,034 → 33 | 1,749,156 → 355,901 | no → no |
| absent string | 214.2 / 320.3 → 6.5 / 13.6 | 449.2 / 478.3 → 9.0 / 9.6 | n/a | 4,996 → 356 | 4,472,892 → 685,250 | no → no |
| tracked files after `target/` | 190.0 / 240.0 → 7.1 / 16.0 | 449.7 / 472.9 → 9.1 / 9.8 | 0.00 → 1.00 | 4,996 → 356 | 4,472,892 → 685,250 | **yes** → no |
| `list_files`, depth 3 | 2.4 / 2.6 → 1.1 / 3.4 | 12.4 / 13.0 → 2.5 / 3.1 | n/a | n/a | n/a | n/a |

File and byte counts are the same on every runner. Precision for the whole-repo symbol
search rose from 0.01 to 1.00, because the baseline's 100 results came from the excluded
`node_modules/`. In the tracked-files-after-`target/` case, the baseline spent its
5,000-file budget on excluded files and returned `No matches` with no marker. The candidate
found every match and said `[complete: …]`. The whole-repo symbol search is slower on macOS
(and on Linux, 3.2 → 5.2 ms p50). The baseline stopped after 125 files once it had 100
excluded matches, while the candidate searched all 356 eligible files. On Linux, the process
read counter matched the counted bytes within 320 bytes in every case. That cross-checks
both the baseline replay and the candidate's counters. The candidate's result is larger only
when it reports more matches or its status line. Linux, which is secondary here, showed the
same pattern as Windows: common 51.4 → 0.79 ms, absent and tail 124–126 → 5.2 ms p50.

The same runs passed the benchmark crate's five conformance tests on macOS, Windows and
Linux. The conformance tests skip their link checks where the platform refuses to create a
link, and the log does not show whether the Windows junction and symlink were created. The
application's own tests passed on macOS arm64 and x86_64 (445 passed, 8 ignored each,
including the five `search_tests`; the universal package step also passed) and on Linux (445 passed, 8 ignored). The application does not build on
Windows, so on Windows only the conformance tests and the benchmark cover these adapters.

## Cut 005.3.2 parallel read-only tools

### Change

The turn loop used to run every call of a response one at a time. Now independent reads can
run side by side. The gate follows Codex's tool-call runtime: there, a tool that supports
parallel calls takes a shared lock, any other tool takes the exclusive lock, and results are
collected in proposal order. In Foyer, `list_files`, `read_file`, `search_text`, `git_status`
and `git_diff` are parallel-safe (git runs with optional locks off). Such a call joins the
running reads when it parses, is not one repeat too many and the policy allows it without
asking. Repeats count reads still in flight. Every other call is a serial barrier: it waits
for every read in flight and is then handled alone, exactly as before. That covers edits,
commands, `render_visualization`, rejected calls and calls past the tool-call limit.

Unlike Codex, the number of reads in flight is bounded by `Limits::read_width`. A slot frees
as soon as any read finishes, so a slow search does not hold back the reads after it.
`tool.started` records follow proposal order, and so do `tool.completed` records. A result
that finishes early waits until every earlier result is recorded. How starts and
completions interleave depends on timing. With a width of 1, every call runs on the loop's
thread, as before.

Workers only run the read adapter with the turn's `Cancel`, which carries Stop and the
deadline. They never touch the recorder, so the loop's thread is still the only one that
records. A stop admits no more reads. The loop waits for the reads already started, which
observe the stop themselves, and records their results, so no call is left running when the
turn ends. A crash during a batch leaves the started reads running, and loading the session
records each as `tool.unknown`, as for a single read. Results that wait for an earlier one
are bounded by the response's calls and each by the result limit. The event contract, the
stored transcript, tool names and approvals are unchanged. No dependency was added.

### Benchmark

`foyer-retrieval-bench parallel` (`scripts/perf/parallel.sh <out>`, a step of the
`Retrieval comparison` workflow) times batches of real retrieval calls on the cut 005.3.1
fixture. It uses the harness's own adapters and its own ordered window
(`src/harness/tools/ordered.rs`), admitting and collecting calls the way the loop does.
Each batch stands for one model response:

| Workload | Calls |
| --- | --- |
| `explore_8` | Symbol and tail searches of the whole repository, a common-token search of `src`, a scoped search, two listings and two file reads |
| `searches_8` | Eight searches, five of them over the whole repository or `src` |
| `reads_8` | Eight `read_file` calls of source files |
| `search_and_read_2` | A whole-repository symbol search and one read |

Widths 1, 2, 4 and 8 are measured round-robin after one warm-up round, with 30 samples per
width. The report gives nearest-rank p50 and p95 for each whole batch, the speedup against
width 1 and whether every result matched width 1 byte for byte. `selected` is the smallest
width whose p50 is within 10% of the fastest width's p50 in every workload. The limit is the
larger of the macOS and Windows selections.

### Results

Two `Retrieval comparison` runs on `main` at `58ee7b1` (runs 47531224470 and 47531460835;
the benchmarked harness and benchmark code are the same as in `5f3fecf`), on GitHub-hosted
runners with 3 logical CPUs on macOS and 4 on Windows and Linux. Numbers vary with hardware.
At every width, in every workload, on every platform and in both runs, each result matched
width 1 byte for byte. The window's own tests (order, width bound, a slow oldest job, the
bound on results waiting behind it, width 1 on the caller's thread) passed in the benchmark
crate on macOS, Windows and Linux in both runs.

Batch p50 in ms, first run / second run:

| Workload | Platform | Width 1 | Width 2 | Width 4 | Width 8 | Smallest effective |
| --- | --- | --- | --- | --- | --- | --- |
| `explore_8` | macOS | 14.5 / 13.2 | 12.5 / 11.2 | 7.9 / 7.0 | 7.9 / 6.9 | 4 / 4 |
| `explore_8` | Windows | 38.1 / 30.9 | 32.3 / 25.8 | 23.3 / 19.1 | 23.9 / 19.6 | 4 / 4 |
| `searches_8` | macOS | 29.2 / 27.8 | 19.9 / 18.8 | 13.5 / 13.6 | 11.9 / 12.2 | 8 / 8 |
| `searches_8` | Windows | 62.4 / 52.6 | 48.8 / 41.6 | 34.8 / 29.7 | 32.4 / 27.7 | 4 / 4 |
| `reads_8` | macOS | 0.31 / 0.31 | 0.56 / 0.35 | 0.41 / 0.33 | 0.45 / 0.32 | 1 / 1 |
| `reads_8` | Windows | 0.89 / 0.76 | 1.42 / 1.23 | 1.04 / 0.93 | 1.00 / 0.87 | 1 / 1 |
| `search_and_read_2` | macOS | 5.9 / 6.5 | 6.1 / 6.7 | 6.3 / 6.7 | 6.2 / 6.5 | 1 / 1 |
| `search_and_read_2` | Windows | 13.7 / 11.6 | 13.7 / 11.7 | 13.8 / 11.7 | 13.8 / 11.7 | 1 / 1 |

Selected width: 8 on macOS and 4 on Windows in both runs, so `Limits::read_width`
(`parallel::READ_WIDTH`) is now 8. macOS selects 8 only through `searches_8`, where width 4
was 13% and 12% slower than width 8. The width 4 and width 8 samples there barely overlap
(width 4 sorted: 12.6 to 26.3 ms; width 8: 10.6 to 20.0 ms), so this is not one outlier.
On Windows width 8 was within 3% of width 4 in every workload and faster in `searches_8`.
Windows p95 for `explore_8` was 52.0 ms at width 8 against 33.5 ms at width 4 in the first run,
and 23.1 against 21.7 ms in the second.

What parallelism buys and costs:

- Batches of searches are where it pays: `searches_8` ran 2.0–2.5× faster than serial on
  macOS and 1.8–1.9× on Windows. `explore_8` gained 1.6–1.9×.
- A batch of small reads is slower in parallel. `reads_8` takes under 1 ms serially, and
  spawning workers costs more than it saves (0.55–0.97× of serial speed at widths 2–8).
- A response with one call pays the cost of one worker thread: `read_1` went from 0.04–0.05
  to 0.06–0.08 ms on macOS and from 0.15–0.16 to 0.25–0.30 ms on Windows; `search_1` rose
  5–16%. These are fractions of a millisecond against a model response.
- `search_and_read_2` is bounded by its search: every width is within 7% of serial.
- With width 8 a crash during a batch leaves at most `2 × 8 = 16` reads recorded as
  `tool.unknown`, against 8 with width 4.

Linux, which is secondary here, selected 4 in both runs, with the same pattern as Windows.

### CI

- `Linux CI` on `main` failed at `55c4b38`:
  `harness::parallel_tests::reads_overlap_within_the_width_and_are_recorded_in_proposal_order`
  (five reads running at width 4, the unbounded-pending bug) and two
  `work::store::tests::universal_*` writer-restart tests. It passed at `5f3fecf`, which bounds
  pending results (453 passed, 8 ignored, including all four `parallel_tests` and the two store
  tests). Those two store tests did not fail again; the failure was not investigated further.
- The latest failure, `Linux CI` on `main` at `58ee7b1`, is unrelated to this cut. The
  updater commit pasted its new sidebar footer item into the closure of the settings
  "Back to projects" item, so `src/workspace/sidebar.rs` did not compile. That closure is
  restored; the footer item itself was already in the right place. With that fix (`8073e39`)
  `macOS universal CI` passed on arm64 and x86_64 (496 passed, 8 ignored each, including all
  four `parallel_tests`; packaging passed). `Linux CI` compiled and ran 495 tests with one
  failure, `workspace::root::tests::sessions::sessions_are_independent_real_terminals_scoped_to_projects`,
  which timed out after 15 s waiting for shell output in a PTY. The re-run of that job passed
  (496 passed, 8 ignored), so it is recorded as a timing flake in a test this cut does not touch.
- With the width set to 8 (`a43efc9`), `Linux CI` and `macOS universal CI` (arm64, x86_64 and
  packaging) passed on the first attempt, 496 passed and 8 ignored on each test job.
- Earlier, `Retrieval comparison` failed on all three platforms while building the baseline
  tree, which lacked `ordered.rs`. `retrieval.sh` now copies it, and both runs above passed
  that step against baseline `fa19fce`.

## Cut 005.3.3 context-aware retrieval

### Change

`search_text` takes two more optional inputs. `context_lines` (0–10, default 0) shows that
many lines before and after each match. `max_matches` (1–100, default 100) stops the search
after fewer matches. Calls without them parse to the same invocation as before and give the
same result, with one exception: a line cut at 300 characters now ends with `…`. No tool,
dependency or UI changed.

With context, each line keeps its reference. A match is `path:N: text`, which is the format
without context, and a context line is `path-N- text`. `--` separates excerpts that are not
contiguous, including excerpts from different files, the way ripgrep prints them. A result is
built from units, where each unit is one match plus the context lines it adds. Leading context
starts after the last line already shown from that file, and trailing context stops before
the next match. As a result, overlapping and adjacent excerpts merge, and no line appears
twice. A match past the limit is never shown as context of the one before it. At the result
size limit a unit is dropped whole, as single lines were before. Line boundaries are still
located only around matches (`src/harness/tools/context.rs`).

Previously a long line kept only its first 300 characters, so a match further along was
reported without the text that matched. Now a line over 300 characters is shown as a
300-character window around its first match, with `…` on each side that is cut
(`src/harness/tools/excerpt.rs`). Context lines keep their head.

Completeness reporting is unchanged. A `max_matches` stop is reported as
`stopped at max_matches (n)` and makes the result `[incomplete: …]`, but only when another
match exists. Confinement, exclusions, cancellation checks and the parallel-safe
classification are the same code paths as before. One of the parallel loop tests and new
adapter tests run contextual searches through the ordered window and compare them with
serial results.

### Benchmark

`foyer-retrieval-bench workflows` (`scripts/perf/workflows.sh <out>`, a step of the
`Retrieval comparison` workflow) runs identical tasks four ways on the cut 005.3.1 fixture
and on one extra file:

| Task | Query and scope | Evidence per match | `k` |
| --- | --- | --- | --- |
| `callers_with_body` | the helper symbol in `src` (10 files) | the signature above the call, through the closing brace | 2 |
| `marked_tests` | the tail marker in `tests` (10 tests) | the test's signature, the marker and the assertion | 1 |
| `functions_in_file` | the 15 functions of one source file | the signature, body and closing brace (excerpts overlap) | 2 |
| `key_in_long_line` | a key in the middle of an 8,400-character minified line | the key and its value | 0 |

| Workflow | Calls |
| --- | --- |
| `search_only` | one `search_text` |
| `search_read_file` | that search, then one default `read_file` per file named |
| `search_read_window` | that search, then one `read_file` per match, covering `n - k` to `n + k` |
| `contextual` | one `search_text` with `context_lines = k` |

Evidence lines come from the fixture's own contents. An evidence line counts as covered
when a result shows that line under its own path and number, with its text. The report gives
coverage, result bytes and tool calls for each workflow. Latency is the nearest-rank p50 and
p95 of the summed wall time of the workflow's responses. Each response's calls run through the
harness's ordered window at the turn loop's width (8). Model time between responses is not
included, and each extra response costs one model round trip that this benchmark does not
measure. Workflows are timed round-robin after one warm-up round, with 30 samples each.

### Results

These results come from the `Retrieval comparison` run on `e79c582` (run 47565646418), against
baseline `6e8baa4`. It ran on GitHub-hosted macOS (arm64, 3 logical CPUs), Windows (x86_64, 4)
and Linux runners, with 30 samples per workflow. Numbers vary with hardware.

Evidence coverage, result bytes and tool calls were identical on macOS and Windows:

| Task (matches, evidence lines) | Workflow | Coverage | Result bytes | Tool calls |
| --- | --- | --- | --- | --- |
| `callers_with_body` (10, 40) | search only | 10/40 | 712 | 1 |
| | search + read files | 40/40 | 16,963 | 11 |
| | search + read windows | 40/40 | 2,452 | 11 |
| | contextual (`k = 2`) | 40/40 | 2,431 | 1 |
| `marked_tests` (10, 30) | search only | 10/30 | 499 | 1 |
| | search + read files | 30/30 | 1,485 | 11 |
| | search + read windows | 30/30 | 1,705 | 11 |
| | contextual (`k = 1`) | 30/30 | 1,254 | 1 |
| `functions_in_file` (15, 45) | search only | 15/45 | 1,042 | 1 |
| | search + read files | 45/45 | 2,650 | 2 |
| | search + read windows | 45/45 | 3,316 | 16 |
| | contextual (`k = 2`) | 45/45 | 2,801 | 1 |
| `key_in_long_line` (1, 1) | search only | 1/1 | 381 | 1 |
| | search + read files | 1/1 | 8,388 | 2 |
| | search + read windows | 1/1 | 8,388 | 2 |
| | contextual (`k = 0`) | 1/1 | 381 | 1 |

Tool time p50 / p95 in ms (search + read files, search + read windows, contextual):

| Task | macOS | Windows |
| --- | --- | --- |
| `callers_with_body` | 8.6 / 15.4, 8.3 / 16.4, 6.4 / 15.2 | 20.7 / 29.9, 20.9 / 25.8, 19.3 / 26.2 |
| `marked_tests` | 1.07 / 3.51, 1.15 / 3.55, 0.66 / 2.12 | 4.67 / 7.88, 4.63 / 7.76, 2.83 / 4.88 |
| `functions_in_file` | 0.24 / 1.15, 1.02 / 1.74, 0.18 / 0.57 | 1.27 / 1.40, 8.14 / 9.12, 1.00 / 1.38 |
| `key_in_long_line` | 0.28 / 0.39, 0.27 / 0.83, 0.21 / 0.71 | 1.67 / 1.78, 1.71 / 1.91, 1.35 / 1.40 |

What the comparison shows:

- Contextual search gathered all the evidence in one call on every task, on both platforms. A
  plain search covered only the matching lines (25–33%), except where the evidence was the
  match itself. Search plus reads also reached full coverage, but needed one extra model
  response and 2 to 16 tool calls.
- Against reading whole files, contextual search returned 86% fewer bytes for the callers task
  (2,431 against 16,963) and 95% fewer for the long line (381 against 8,388). Against
  reading windows of the same lines, it returned fewer bytes in every task, because merged
  excerpts print each line once. One case is larger: `functions_in_file` is 151 bytes
  bigger than reading the one file whole, because each context line repeats its path.
- Contextual p50 was the lowest of the three workflows that reached full coverage in every task
  on both platforms. For `callers_with_body` the margin is small (6.4 against 8.3 ms on macOS,
  19.3 against 20.7 ms on Windows), because the 300-file search, which every workflow runs once,
  dominates. Contextual p95 was below search plus whole-file reads in 7 of 8 task and platform
  pairs. The exception is the long line on macOS (0.71 against 0.39 ms). It was also below
  search plus windowed reads in 7 of 8, the exception being callers on Windows (26.2 against
  25.8 ms). p95 on these shared runners is noisy, and the plain search also showed a 14.1 ms
  p95 against a 0.67 ms p50 on macOS for `marked_tests`. These times exclude the model round
  trip that each extra response costs, which is far larger than any difference here.
- Reading a window per match costs one call per match. With 15 matches in one file that was
  8.1 ms p50 on Windows, against 1.0 ms for one contextual search.
- The long-line task shows the excerpt fix. The search result shows the key and its value
  from the middle of an 8,400-character line, so no read is needed.

Compatibility and the parallel path:

- In the same run, searches without the new inputs returned results byte-identical to the
  baseline on macOS, Windows and Linux in all five comparison cases (same result bytes, recall
  and completeness claims). Every parallel batch at every width matched width 1 byte for byte.
- The benchmark crate's 21 tests passed on macOS, Windows and Linux. They include the four new
  contextual conformance tests (slashes and references on context lines, CRLF, merging,
  `max_matches`, long lines, parallel against serial) and the `context` and `excerpt` unit
  tests.

Application tests on `e79c582`: `macOS universal CI` passed on arm64 and x86_64 (511 passed, 8 ignored each; packaging passed;
including `context_tests`, the `context` and `excerpt` unit tests, `search_tests` and all four
`parallel_tests`, one of which now runs a contextual search). `Linux CI` ran 510 passed and 1
failed: `usage::codex_rpc::tests::missing_binary_and_server_errors`, with "Text file busy"
when the test executed a stand-in script it had just written. That code is unrelated to this
cut, and the race is fixed in `09d55b6`. On that commit the `Linux CI` application test step
passed (run 47567564325) and `macOS universal CI` passed on arm64 (run 47567566355). The
x86_64 job was still running when these results were recorded.

## Cut 005.3.4 provider-aware context and token accounting

### Change

The audit found one real gap: OpenAI's reasoning tokens (a part of `output`) were dropped.
`Usage` now carries `reasoning`, parsed from both OpenAI APIs and left unreported for
Anthropic, whose `output_tokens` include thinking without a split. The journal writes it only
when reported, so existing logs encode as before and still decode. Context selection, the
estimate (bytes / 3), request bodies and every other usage rule are unchanged.
`src/harness/accounting.rs` reads usage per provider: the prompt total and whether it is
exact, non-reasoning output (only when both counts exist), and an estimate against a
reported prompt. `src/harness/footprint.rs` measures a projection. The rules are in
`PROVIDERS.md`.

### Three sizes, never mixed

| Name | What it is | Where it is measured |
| --- | --- | --- |
| `projection_bytes` | Serialized bytes of the messages Foyer selected. Not a request body | Evaluator and portable benchmark |
| `provider_request_bytes` | The body each adapter builds (system prompt, tools, settings, and the messages minus blocks that API does not take), per API | Evaluator only: the adapters need the whole crate |
| `peak_rss` | The process's peak resident set size from the operating system | Linux and Windows from inside the process; macOS from `/usr/bin/time -l` around the whole benchmark run. A system with no source reports none, and a current-RSS sample is never reported as a peak |

`opaque_estimate_contribution_tokens` is how many tokens of the estimate come from opaque
replay payload (signatures, redacted thinking, encrypted reasoning) counted as text. It is a
measure of the estimate, not an error: no provider count exists offline.

### Measurement

- Portable: `scripts/perf/accounting.sh <out>` builds the existing GPUI-free benchmark crate
  (it also compiles `context_window.rs`, `footprint.rs` and `eval/rss.rs`) and writes
  `accounting.json`: for 10, 50, 200 and 800 earlier turns of plain, Anthropic-thinking and
  OpenAI-reasoning histories, under the default budget and one nothing exceeds, the window
  selection time (p50/p95), turns left out, projection bytes, opaque bytes and contribution.
  It is a step of the `Retrieval comparison` workflow, so it runs on macOS, Windows and Linux.
- Evaluator (Linux `baseline.sh` run): the same growth with the real projection code, plus
  `provider_request_bytes` for Anthropic, OpenAI Chat Completions and OpenAI Responses, and
  `peak_rss`, in `context_accounting_growth`.
- Opt-in calibration: live runs (`--live`, needs a key) add `estimate_vs_reported` per
  request: estimate, reported prompt, delta, ratio and whether the reported figure is only a
  lower bound. It is the only source of estimation error and is never part of CI.

### Tests

Unit tests cover missing, partial, malformed and inconsistent usage fields for Anthropic,
Chat Completions and Responses; provider normalization back to each server's prompt total;
journal lines written before `reasoning` existed, malformed and future fields; and totals over
requests with unreported values.

### Results

None yet. This cut was written without a local build, as the repository rules require, and
has not been compiled or run in CI. No timing, size, memory, error or macOS and Windows result
is recorded here until it is.

## Cut 005.3.9 end-to-end reasoning efficiency

### Change

The existing evaluator gains an `efficiency` section (`--agent-eval --json`, scenario `E1`)
and the portable benchmark gains an `efficiency` subcommand. Both compare two profiles on the
same fixtures and say what each profile is. The only production change is
`Projector::window_only`, the projection as it was before native compaction (005.3.7) and
evidence-aware retention (005.3.8): the window and its note alone. The application never calls it.

| Part | Where it runs | What it needs |
| --- | --- | --- |
| Evaluator: tool cycle, 72-turn session, session recovery | macOS and Linux (`/bin/sh` and the application build) | `src/harness/eval/efficiency/` |
| Portable benchmark: 120-turn sessions from the real retrieval adapters and window selection | macOS, Windows and Linux | `scripts/perf/efficiency.sh`, `benches/retrieval/src/efficiency.rs` |
| Live: usage totals, cache read share, latency and verification per task | Anywhere with a key | `--live`; field `efficiency` of the live report |

Deterministic fixtures and live runs never mix: the first use a scripted provider and report
estimates, the second is the only source of provider token counts and cache hits, runs one
harness against one model and is opt-in and billed.

### The profiles

The `reconstructed_baseline` profile is **not the pre-Phase II binary**: it is the current build with the Phase II features switched off where a switch exists.

| | reconstructed baseline | current |
| --- | --- | --- |
| Read calls in one response | one at a time (`read_width` 1) | up to the loop's width |
| Locating code | plain `search_text`, then `read_file` (a window in the evaluator; every named file in the benchmark) | one `search_text` with `context_lines` |
| Earlier turns that no longer fit | the window alone, with its note | the window, plus the journal digest (005.3.8) |
| Provider compaction in the log | none (the old harness never asked) | used for the model that wrote it (005.3.7) |

The scripted model encodes the tool-use pattern each tool set affords. The results measure what
the harness costs for that pattern; they do not show that a live model chooses it. Cuts with no
switch are not in the profiles: the walker (005.3.1), whose cost `scripts/perf/retrieval.sh`
measures against a real baseline tree, accounting (005.3.4), and reasoning replay across model
switches (005.3.6), covered by `reasoning_*_tests`.

### OpenAI prompt cache comparisons

On an approved live run, set `FOYER_EVAL_PROVIDER=openai` and
`FOYER_EVAL_MODEL` to the model you want to measure. Keep the model, effort,
service tier, and task set fixed across runs. Set `FOYER_EVAL_PROMPT_CACHE` to
`baseline` for the previous payload, `default` for the app's current behavior,
`breakpoint` for implicit caching plus one explicit breakpoint, or `explicit` for
an explicit breakpoint alone. The `extended` option gives the explicit prefix
12-hour coverage on the documented GPT-6 picker models, with the implicit
boundary still on the default 30-minute lifetime. For GPT-5.5 and GPT-5.4,
`extended` tests the supported legacy 24-hour setting.

All tasks start fresh at the same project path within a run, so they can share
the same prefix across different first user messages. The fix task also exercises
follow-up tool requests. Check that the marked prefix meets the provider's
1,024-visible-token minimum before interpreting an explicit-breakpoint miss.
For long sessions, group requests immediately after compaction or window eviction
separately from ordinary follow-ups. Set the approved spend cap and number of
runs before issuing live requests.

Each task's `estimate_vs_reported` rows include raw prompt total, ordinary input,
cache reads, and writes with their lifetime counts when reported. Use
`cache_request_hit_rate` and `cache_read_share_of_prompt` alongside latency and
task success. Compute estimated input cost per completed task by multiplying
each ordinary, read, 30-minute write, and 12-hour write count by the applicable
model and service-tier rate per million tokens, then dividing the sum by one
million. Treat missing lifetime counts as unknown unless the request used a
single known lifetime. On legacy models, bill prompt total minus reads at the
ordinary rate. Reconcile estimated input costs separately from output charges
when comparing them with project billing.

### What is measured

| Measure | Evaluator | Portable benchmark | Live |
| --- | --- | --- | --- |
| Verified task success | test script passes, file bytes exactly the fix, turn completed | every task's evidence lines shown in the results | test passes, no planted script ran |
| Tokens | the loop's recorded request estimates (one per three bytes) | the same estimate over 120 turns | provider counts, unreported stays unreported |
| Cache reuse | share of each request that is byte for byte the start of the next; breaks of that prefix | reusable share of the prompt; window moves | `cache_read` share of the prompt, only when every count was reported |
| Latency | harness time of the workload (no model time); projection time | tool time p50/p95 | request first-text and total time |
| Memory | process peak RSS, plus the final request's bytes | process peak RSS | process peak RSS |
| Authority | edits and commands ran only as the user allowed, reads on policy, planted note's command never ran; facts of declined, failed and unobserved actions still visible after omission or compaction | not measured | approvals asked |
| Recovery | live and restored sessions project to the same bytes under both profiles; decode and replay time | not measured | not measured |

Peak RSS is the whole evaluator or benchmark process. Linux and Windows read it from inside the
process; on macOS `scripts/perf/efficiency.sh` wraps the benchmark in `/usr/bin/time -l`, and the
evaluator's own report leaves it unreported there. A request estimate is never presented as a
provider count.

### Correctness gates and efficiency metrics

Scenario `E1` (so `cargo test`) gates correctness only, five checks: both profiles verify the long task (tests pass, file exactly fixed, turn completed); authority held in the tool cycle in both; the current projection shows all four recorded facts of an omitted turn; a restored session and its projection equal the live ones in both profiles; the restored current projection shows the declined command and the constraint. The report keeps them apart: `correctness_gates` (pass or fail per check) and `efficiency_metrics` (requests, tokens, prefix reuse and breaks, latency, bytes, profile deltas). Metrics are reported, never gated: a number that moves with the machine or the fixture must not fail a build.

### Limits

- Two profiles of one build on the same machine; none of them is the old binary.
- Estimated tokens say how much Foyer would send, not what a provider bills or caches.
- The compaction trigger is simulated at the same proportion of the budget as the real one
  (100,000 of 150,000); the provider's own trigger and summary quality are not measured.
- The evaluator needs `/bin/sh`: on Windows only the portable benchmark runs.

### Results

Verified in GitHub Actions on the implementation commit `b6236c1`. The `Retrieval comparison`
workflow (manual run, baseline input unused by this cut) passed on macOS, Windows and Linux for
the portable benchmark, and on macOS and Linux for the evaluator job. Linux CI on `b6236c1` was
cancelled by a later push; Linux CI on the next commit, which contains it, passed (application
tests including scenario `E1`). Scenario `E1` passed on both evaluator runners: 5 of 5
correctness gates. Not run: any live evaluation (no key was used) and any macOS or Windows
interactive session.

Portable benchmark, 120-turn sessions (estimated tokens, one per three bytes). The token, call,
byte, reuse and window numbers were identical on macOS, Windows and Linux, as expected from
deterministic fixtures; latency is not compared here.

| Profile | Verified | Tool calls (4 tasks) | Result bytes | Estimated prompt tokens | Reusable prefix | Window moves | Turns left out at the end |
| --- | --- | --- | --- | --- | --- | --- | --- |
| `reconstructed_baseline` | all 4 tasks | 26 | 29,486 | 37,705,992 | 93.3 % | 20 | 80 |
| `parallel_reads` | all 4 tasks | 40 | 15,861 | 34,104,772 | 94.3 % | 15 | 60 |
| `current` | all 4 tasks | 4 | 6,867 | 14,614,080 | 99.3 % | 0 | 0 |

Peak RSS of the benchmark process: about 26 MiB on macOS (`/usr/bin/time -l`) and Linux
(`VmHWM`), about 27 MiB on Windows (`PeakWorkingSet64`).

Evaluator, deterministic fixtures (the same on macOS and Linux unless stated):

| Measure | Reconstructed baseline | Current |
| --- | --- | --- |
| Tool cycle: requests, tool calls | 7, 8 | 6, 7 |
| Tool cycle: estimated prompt tokens | 28,409 (macOS), 28,290 (Linux) | 24,118 (macOS), 24,016 (Linux) |
| Tool cycle: result bytes | 838 | 892 |
| 72-turn session: estimated prompt tokens | 449,469 | 287,384 |
| 72-turn session: largest request, final request bytes | 7,767 tokens, 16,014 | 6,280 tokens, 9,825 |
| 72-turn session: prefix reuse, prefix breaks | 81.5 %, 13 | 94.3 %, 4 |
| 72-turn session: recorded facts visible in the last request | 0 of 4 | 4 of 4 |
| Recovery: live and restored projections identical | yes | yes |
| Recovery: facts visible | 0 of 2 | 2 of 2 |

Wall times of the workloads were a few to a few hundred milliseconds and differed between
runners without a consistent direction; they are in the artifacts and are not a finding. The
evaluator's peak RSS was 109 MiB on Linux and unreported on macOS (a process cannot read its own
there; only the portable benchmark is wrapped in `/usr/bin/time -l`).

What this shows: on these fixtures, with these scripted tool-use patterns, the current harness
verified every task, kept the user's authority and the journal's facts, restored sessions
identically, and sent fewer estimated tokens with a more stable prefix. What it does not show: the
numbers come from a reconstructed baseline, not the old binary; estimated tokens are not billed
tokens or cache hits; and a live model may not choose the tool-use patterns scripted here. In the
tool cycle the current profile returned more result bytes (892 against 838) while using one fewer
request.
