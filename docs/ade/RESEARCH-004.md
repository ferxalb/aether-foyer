# Research for milestone 004: native UI and rendering

What was inspected before changing the work surface, what applies to Foyer, and what was
rejected. Revisions are the ones read; anything described as a roadmap is labeled as such.

## Inspected revisions

| Source | Revision | What was read |
| --- | --- | --- |
| Foyer | `339791c` (merge of PR #6, implementation `66ff7c8`) | `src/workspace/work/*`, `src/terminal_view/*`, `src/ui/{app,theme,app_theme}.rs`, `src/work/{output,session,step,turn}.rs`, `vendor/gpui-pre-apple/PATCHED.md`, CLAUDE.md, `docs/ade/*` |
| Pinned GPUI | `gpui-pre 0.3.12` (crates.io, the version Foyer builds) | `elements/list.rs`, `elements/uniform_list.rs`, `elements/animation.rs`, `spring.rs`, `view.rs` (`AnyView::cached`), `bench.rs`, `profiler.rs`, `app.rs` (`reduce_motion`) |
| gpui-kit | `0.10.0` | `src/lib.rs` (engine selection) |
| Zed GPUI | `main` as published (blog "videogame", `crates/gpui`, `.agents/skills/gpui-bench/SKILL.md`) | benchmark methodology |
| Rune | `dc55e616eab6fbc9512af17c9af13e5d7292e9fd` (branch `dev`) | `ARCHITECTURE.md`, `PLAN.md`, `research/01-gpui-zed-warp.md`, `research/16-research-agent-generative-ui.md`, `crates/rune-kit/src/{markdown,diff,containers/table,headless}`, `crates/rune-motion` |
| OpenCode Rune | `e5642086e1575a66c1242628839ab58501d3b4b8` (branch `dev`) | README, `ARCHITECTURE.md` |
| OpenMono | tag `v1.001` (commit `3eeaab3`), repository head `cef5e35` | README, FONTLOG, OFL, release archive |
| gpuicn | `aa7cc899a61bf5077f7d4c6895751e7cdc896d40` | component sources Foyer's `src/ui` was generated from |
| gpui-fast | `0.1.17` (crates.io) | present in the lock file as an optional engine of gpui-kit (`feature = "gpui-fast"`); not enabled |

## Findings in Foyer (profiling hypotheses, then measurements)

Measured with `src/workspace/work/perf_tests.rs` on one Linux VM, release profile, GPUI test
platform (CPU frame preparation of the whole window; nothing rasterized or presented). Numbers
are in [PERF-004.md](PERF-004.md).

1. **`render_log` built every step.** Confirmed: a frame's cost grew linearly with history,
   241 ms p50 at 1,000 items and 2.86 s at 10,000.
2. **`render_turn` walked every request and item.** Confirmed as part of 1.
3. **`output_block` built one element per supplied line.** Confirmed, and bounded only by the
   collapsed (10) or expanded (400) limit, per step, per frame.
4. **The incremental tests counted entity notifications, not work.** Confirmed. New counters
   (`frame_stats`) count rows materialized, rows derived, records read and Markdown bytes
   parsed, and tests assert on them.
5. **Rendering did state work.** `WorkSurface::render` syncs the draft and the session menu and
   defers focus. These stay: each is a cheap equality check, and the focus deferral is required
   (dialogs grab focus while mounting; see CLAUDE.md). Row derivation runs in render too, but
   reads only records not yet seen.
6. **Starting a turn clones earlier turns.** Confirmed and measured (model only, p50 on the
   candidate): 0.13 ms for 100 earlier turns, 0.72 ms for 1,000, 8.5 ms for 10,000; the
   baseline is the same within noise. Once per turn, not per frame, so the harness was not
   changed.
7. **Found while profiling, not in the list:** `OutputBuffer::len`, `is_empty` and `tail`
   cloned every kept line (up to 10,000) on each call, and several calls ran per step per frame.
   The output inspector also copied all kept lines into a new vector every frame.

## Pinned GPUI capabilities used

- `list` + `ListState`: variable-height virtualization over a `SumTree` of measured heights,
  `splice` / `remeasure_items` for precise invalidation, a logical scroll anchor (item, offset)
  that survives changes above the viewport, `ListAlignment::Bottom` and `FollowMode::Tail`
  (follows only while at the end, re-engages when the reader returns). Available in 0.3.12.
- `uniform_list` for the inspector (fixed line height).
- `spring.rs`: analytic damped springs and `sampled_easing`; the animation element respects
  `App::reduce_motion` and stops requesting frames when finished.
- Not used: `AnyView::cached` (rows are drawn by the list only when visible; a cached view per
  row would add an entity per row for no measured gain), `bench-support` (`#[gpui::bench]`,
  `BenchAppContext`): present in 0.3.12 behind a feature that gpui-kit does not expose, and the
  Zed methodology forbids `test-support` in benchmark graphs. Foyer's bench therefore uses the
  test platform and says so: it measures CPU frame preparation, not presentation.

## Rune and OpenCode Rune

Rune is its own engine (retained layout over Taffy, its own GPU renderer, `rune-motion`),
not GPUI. Its kit is a reference for behavior, not code to import.

- **Markdown** (`rune-kit/src/markdown/cache.rs`, `stream.rs`): parsed documents are cached
  by source; a stream regrows its parse from its last block; unclosed spans at the tail are
  completed for display. Applied: Foyer's `Doc::update` reparses only from the last block
  (append-only text). Not applied: tail completion (an unclosed `**` shows as typed until it
  closes), tables, images, autolinks, bidi.
- **Virtual rows** (`containers/table`, `table/window.rs`): only on-screen rows are built, with
  overscan and spacers. Foyer gets the same from GPUI's `list` with measured heights.
- **Diff** (`rune-kit/src/diff`): Myers diff, word pairs, a view with gutters. Foyer already has
  the exact unified diff the approval binds to; it draws that text and never re-diffs.
- **Motion** (`rune-motion`): springs in SwiftUI's duration/bounce form, retargeting that keeps
  velocity, a render thread that advances tracks without running views. That two-thread design
  is a roadmap item in `PLAN.md` §3; `ARCHITECTURE.md` states today's Rune is single-threaded.
  Applied: a critically damped spring, used once. Rejected: an animation store or display link.
- **Generative UI** (`research/16`): catalogs, constrained decoding, two lanes (trusted app code
  vs. generated surfaces). Applied as a rule only: model text is presentation data and never
  becomes an action.
- **OpenCode Rune**: a full rewrite of a desktop agent app on Rune; useful as an interaction
  reference (session timeline, diff review). Its identity is not copied.

## Rejected alternatives

| Alternative | Why not |
| --- | --- |
| Import Rune or Rune Kit | A second UI framework and renderer. |
| Switch gpui-kit to `gpui-fast` | Experimental engine; replacing GPUI is out of scope and unneeded for the measured problem. |
| An entity per historical row or per line | More memory and coordination; the list already renders only visible rows. |
| A second, timer-driven coalescer for streamed text | GPUI already draws at most once per frame no matter how many notifications arrive; measured in the real app (records per frame in PERF-004). The pump keeps its existing batching. |
| A full CommonMark parser crate | Not needed for the narrow slice; a small bounded parser is reviewable and has no link or HTML lane. |
| Syntax highlighting | No compatible highlighter in the dependency set; tree-sitter grammars are a large addition. Deferred. |
| Programming ligatures in the terminal | They join cells; `calt`/`liga` stay off everywhere Foyer draws mono text. |
| Animating streamed text, rows or history | Cost without information; Rune's own research says motion comes from the catalog, not the content. |
