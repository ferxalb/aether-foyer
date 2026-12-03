# Milestone 004 performance report

Before/after measurements of the work surface. Baseline: `main` at `339791c`. Candidate: this
branch. Both builds ran on the same Linux VM, one after the other (never at the same time),
in the release profile, using the same benchmark file (`src/workspace/work/perf_tests.rs`,
copied into the baseline tree with the synthetic fixtures it needs). Numbers vary with
hardware; compare the ratios, not the absolute values.

## What the frames are

| Label | Meaning | Used here |
| --- | --- | --- |
| **simulated** | GPUI's test platform: the real render, layout, prepaint and paint of the whole window into a scene. Nothing is rasterized, submitted to a GPU or presented. | All benchmark tables |
| **submitted** | A frame handed to the GPU by a real window | Not measured: GPUI does not expose submission time to the application |
| **presented** | A frame on screen | Not measured. Xvfb with software Vulkan is not a display; no 120 Hz claim is made |

The window is 1280×800. Each warm sample forces a full window refresh, so it is an upper
bound for a frame in which nothing changed.

## Results (milliseconds, simulated)

| Scenario | Items | Baseline p50 / p95 / p99 | Candidate p50 / p95 / p99 |
| --- | ---: | --- | --- |
| Open a session (cold, 1 sample) | 100 | 16.6 | 2.26 |
| | 1,000 | 243 | 2.30 |
| | 10,000 | 2,669 | 3.71 |
| Redraw (warm, 30 samples) | 100 | 14.6 / 15.8 / — | 2.03 / 2.20 / 2.46 |
| | 1,000 | 241 / 286 / 311 | 2.06 / 2.13 / 2.16 |
| | 10,000 | 2,858 / 2,994 / 3,207 | 2.19 / 2.45 / 3.60 |
| One streamed chunk per frame after 1,000 items (300 samples) | 1,000 | 297 / 343 / 372 | 1.86 / 2.32 / 2.95 |
| Typing in the composer after 1,000 items (50 samples) | 1,000 | 606 / 696 / 899 | 2.99 / 3.31 / 4.51 |
| One command with 100,000 output lines (warm, 20 samples) | 100,000 | 4.35 / 4.69 / 4.85 | 1.74 / 2.00 / 2.24 |
| Output inspector open (1 sample) | 100,000 | 10.0 | 3.28 |
| Output inspector redraw (20 samples) | 100,000 | 9.14 / 9.65 / 9.76 | 2.98 / 3.21 / 3.64 |

The baseline's frame cost grows with the length of the history; the candidate's does not.
The candidate builds 44 rows on the first frame and about 15 per frame after that (450 over
30 warm frames), whatever the history length. The baseline has no row counter.

Typing is input handling plus one frame. In the baseline, every keystroke redrew the whole
history.

## Model-only scenario

Starting an agent turn copies the earlier turns of the session (`agent::start_turn`). This
milestone did not change it. 20 samples each:

| Earlier turns | Baseline p50 / p95 | Candidate p50 / p95 |
| ---: | --- | --- |
| 100 | 0.08 / 0.22 | 0.13 / 0.16 |
| 1,000 | 1.07 / 1.67 | 0.72 / 1.31 |
| 10,000 | 9.25 / 17.9 | 8.52 / 13.0 |

The two builds are the same within noise. The copy happens once per turn, not once per frame.

## Real application (release build, Xvfb, CPU only)

The running application has opt-in frame counters, described in CLAUDE.md. They log the CPU
time from the work surface's render to its last paint callback, plus rows and records, for
each frame. These are not presented frames: Xvfb uses software Vulkan, and GPU submission and
presentation are excluded. The paced fixture stream (200-item history, then a scripted
answer) gives:

| | Value |
| --- | --- |
| First frame (200 items, 803 records read, 851 rows derived once) | 17.3 ms |
| Following frames (232) p50 / p95 / p99 / max | 2.4 / 3.4 / 5.7 / 6.2 ms |
| Records read per frame after the first | at most 3 |
| Rows derived per frame after the first | at most 23 (one turn) |
| Rows drawn per frame | at most 32 |
| Markdown bytes parsed per frame | at most 2,408 (the open block) |

The capture script writes these lines to `stream-ui-frames.txt` in the visual artifact.

## Reproducing

```sh
cargo test --release perf_ -- --ignored --nocapture --test-threads 1
```

Run the same command in a checkout of the baseline after copying the benchmark file into it,
on the same machine and one after the other.
