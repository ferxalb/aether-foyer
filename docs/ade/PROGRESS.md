# ADE milestone 001: progress

Read this file first when resuming the work. Design: [DESIGN.md](DESIGN.md). Session
abstraction: [ARCHITECTURE.md](ARCHITECTURE.md). Acceptance status:
[acceptance.json](acceptance.json).

## Status

Implemented and verified on Linux (build, tests, and the running app on a virtual display). The
macOS build and tests run through the existing macOS CI. macOS look and behavior have not been
checked by a person.

| Area | State |
| --- | --- |
| Work-session core (`src/work/`) | Done: event contract v1, reducer, output buffer, local environment, runtime with group cancel |
| Work surface (`src/workspace/work/`) | Done: session header, step log, composer, inspector |
| Workspace integration (`work_page.rs` + thin hooks) | Done: default Work view, Work/Terminals switch, sidebar rows, palette, focus |
| Terminal ligature fix | Done (observed on Linux; the fix applies everywhere) |
| Visual capture script and workflow | Done: `scripts/visual/capture.sh`, `.github/workflows/visual.yml` |
| Persistence of work sessions | Not started |
| Provider integration | Not started, by design |

## Baseline (before this work)

- Commit `f5c04f3`, version `0.0.2-rc.1`.
- `cargo test`: 177 passed. VT parser: 55 passed. Debug build: 1 existing warning (`key_bytes`).
- `cargo fmt --check` already reported differences in 84 files. That count is unchanged, and
  new files are formatted.
- Clippy already reported warnings in existing modules. New modules add none.

## Evidence

- `cargo test`: **213 passed** (36 new), run three consecutive times on Linux with no failures.
- VT parser: 55 passed. Release build: succeeds, `--version` matches.
- The app was driven by real X11 keystrokes and clicks. Captured states: empty work surface, real
  `git` and `cargo test` runs, failure with exit code, running and cancelled commands, an
  unsent instruction, the inspector, the terminals launcher, tabs and splits, the light theme, a
  compact window, and the keyboard returning after Settings.
- The review found and fixed: terminal ligatures joining characters; Esc not leaving Settings
  while the composer had focus; clicks on the log dropping keyboard focus; a blank band in
  overflowing logs; header clipping in narrow windows.
- CI on the branch, all passing: Linux CI (tests and release build), Visual capture (the
  screenshots artifact), Installer integrity, and macOS universal CI. The macOS run covered
  native tests and release builds on Apple silicon and Intel, plus universal packaging and
  installer tooling checks. It ran on a commit that differs from the final one only in docs.
  Its packaging job first waited for a runner until it was cancelled; the re-run passed.

## How to resume

```sh
cargo test                       # full suite
cargo test work                  # work-session core and work surface tests
cargo run --release
```

Visual verification on Linux is described in `CLAUDE.md` (development only). In CI, run the
**Visual capture** workflow and download the `visual-review` artifact.

## Decisions

- Work-surface commands use pipes, not a PTY. Stdout and stderr stay separate, and the log is
  made of events rather than screen state. Interactive work goes to **Run in terminal**.
- The composer mode is explicit. Natural language is never classified as a shell command.
- The step log is in memory. The JSON Lines export exists so persistence can be added as a
  replay through `apply`.
- No new motion: running commands is high-frequency, and static state text communicates it.
- Shortcuts: ⌘J for the Work/Terminals view, ⇧⌘N for a new session, ⌘/ for the composer mode,
  ⌘. to cancel. Linux and Windows use Ctrl+Shift+J and Ctrl+Shift+N. Ctrl-J alone belongs to
  the shell.

## Known issues

See [KNOWN_ISSUES.md](../../KNOWN_ISSUES.md#work-sessions).

## Next

1. Persist work sessions: append each event as JSON Lines under the config directory and
   replay them on launch. Mark steps that were running at quit as interrupted, from an explicit
   event, never inferred.
2. Add the first provider behind `Origin::Provider`: instructions are sent, responses become
   events, and proposed commands wait for per-command approval in the step.
3. Command history recall in the composer (Up/Down).
4. A macOS visual pass by a person on Apple silicon and Intel.
