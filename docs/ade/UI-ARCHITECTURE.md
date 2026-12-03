# Work surface UI architecture (milestone 004)

How the work surface turns a session into frames, and what each frame does. The session
reducer (`crate::work`) remains the only authority; everything here is derived from it and
can be thrown away and rebuilt.

## Layers

```text
WorkSession (records, steps, turns)          authoritative, append-only (unchanged)
      │  records()[seen..]  (each record read once)
      ▼
Timeline (per session, src/workspace/work/timeline)
  rows: Vec<Row { key: RowKey, rev }>        derived presentation records
  spans: step → (index in session, row count)
  docs:  (step, request, item) → markdown::Doc
  list:  gpui::ListState                     measured heights, scroll anchor, follow mode
      │  splice / remeasure_items (only what changed)
      ▼
gpui::list → render_row(ix) → row_content(key)   visible rows + 600 px overdraw only
      │
      ▼
kit components (Markdown block, CodeBlock, DiffView) and existing step/turn/call pieces
```

## Row identity

`RowKey` uses the session's own identifiers, never positions in a list:

| Key | Drawn |
| --- | --- |
| `StepHead(step)` | command or instruction line, state, explanation |
| `StepOutput(step, chunk)` | 50 output lines of the shown output (collapsed tail or expanded) |
| `StepActions(step)` | Cancel, Show less, Inspect output, Run in terminal, Run as command |
| `TurnHead(step)` | the request and the turn's live state |
| `TurnBlock { step, request, item, block, part }` | one Markdown block; `part` splits a code block every 60 lines |
| `TurnCall(step, call)` | a tool call line, its approval, its command's output preview |
| `TurnGroup(step, first)` | an activity line folding two or more successive routine calls (read-only, run by policy, succeeded); its calls follow only while it is open |
| `TurnFailure(step, request)` | a failed model request |
| `TurnEnd(step)` | ending note and usage footer |

`rev` is a cheap fingerprint of what can change a row's height (state, line counts, block
length). Model text only grows, so length is enough for text blocks.

## Invalidation

`Timeline::sync` runs at the start of the log's render:

1. Read `records()[seen..]`; each record names its step. An agent's command step maps to its
   turn (the call row previews that command's output). Expanding or collapsing output adds
   the step explicitly (`invalidate`).
2. For each touched step, in session order, derive its rows and compare with the old ones:
   the common prefix and suffix are kept; a middle with the same keys is `remeasure_items`
   (scroll anchor kept); anything else is a `splice` of exactly that range.
3. Text scale or font family changes call `list.remeasure()` (proportional anchor).

A streamed token therefore costs: one record read, one turn's rows derived (a few rows), the
last Markdown block parsed again, one row remeasured or one row inserted, and drawing the rows
that are visible. History is not walked.

## Scrolling

`ListAlignment::Bottom` keeps a short log beside the composer. `FollowMode::Tail` follows new
rows only while the reader is at the end; scrolling up stops following, and returning to the
end resumes it. While not following, a **Latest ↓** control appears (fades in with the motion
token); it scrolls to the end and follows again. Submitting work also follows. Each session's
`ListState` keeps its own place; up to 8 recent sessions are kept, and an evicted one is rebuilt
from the session when shown again (opening at its end).

## Frames and threads

- The list materializes only visible rows plus overdraw. Elements are built on the UI thread,
  as GPUI requires; nothing GPUI is moved to another thread.
- Records arrive from runtime threads through bounded channels and are applied in batches of
  up to 64 (unchanged). Many notifications between two frames produce one frame: GPUI draws
  dirty windows once per display refresh. Row derivation happens per frame, not per batch.
- Approvals, ends and errors are records like any other: applied immediately, never delayed by
  presentation.
- Idle: no timer exists unless a command or turn runs (the existing one-second elapsed-time
  ticker). The "Latest" fade runs once and stops; the counters create no timers.

## Bounds

| What | Bound |
| --- | --- |
| Rows materialized per frame | viewport + 600 px overdraw (about 40-60 rows at 1280×800) |
| Output lines per row | 50; a step shows at most 400 (expanded) |
| Code lines per row | 60 |
| Markdown blocks per text item | 4,000; paragraph blocks split at 4,000 characters; list depth 6 |
| Sessions with kept presentation | 8 (least recently shown is dropped) |
| Inspector | `uniform_list`; copies only its visible range from the output buffer |

## Components (`src/workspace/work/kit`)

`src/ui` stays the generated gpuicn set. ADE pieces compose it and the theme tokens:

- `markdown_view`: headings, paragraphs, list items, quotes, rules and code as native styled
  text runs (`StyledText::with_runs`): strong, emphasis and inline code (mono, literal features,
  muted background). Links are shown as text with their address; nothing in model output is
  clickable or executable.
- `code_block`: literal mono lines on the muted surface, language label, Copy (whole block).
- `diff_view`: the exact unified-diff preview with old/new line numbers and tinted
  added/removed lines. Used by approvals and the call inspector. It never re-derives the diff,
  so the approval still authorizes exactly the displayed text.
- `activity_group`: the folded line ("4 reads", names, Show/Hide). Opening state lives in the
  session's `Timeline`, keyed by the group's first call, so it survives new records. Edits,
  commands, failures and anything awaiting approval are never folded.
- `motion`: one critically damped spring for controls that appear.

Existing pieces were split, not rewritten: `steps.rs` (head, output chunk, actions),
`turn_view.rs` (head, call row, failure, end), `approval.rs`, `inspector.rs`.

## Instrumentation

`frame_stats` (opt-in, development only) counts rows rendered, rows derived, records read and
Markdown bytes parsed, per thread. With the environment variable described in CLAUDE.md it
prints one line per work-surface frame with the CPU time from the surface's render to its last
paint callback (render + layout + prepaint + paint of the surface). That excludes GPU
submission and presentation, which GPUI does not expose to the application.
