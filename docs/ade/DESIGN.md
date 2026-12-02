# Foyer as an Agentic Development Environment: design direction

Status: milestone 001 (the ADE foundation). This document describes what is built and the rules
it follows. Planned work is labeled as planned.

## Product position

Foyer is a native environment for doing computational work: instructing, executing, inspecting,
intervening and verifying, without moving between applications. The unit of interaction is the
**work session**, not a terminal process or a chat thread. A work session holds what was asked,
what ran, what came out and how it ended. The terminal remains fully available. It is one
capability inside the environment, not the frame around it.

Foyer is not a terminal emulator with an AI sidebar, a wrapper around Claude Code or Codex, an
editor clone or a chat application. It does not pretend that a model provider is connected.

## Principles

1. **Facts, not impressions.** Every state on screen comes from a real event: an exit code, a
   signal, a spawn error. Nothing is inferred or animated into existence. "Cancelled" appears only
   after the operating system reports the process ended.
2. **Explicit authority.** Shell commands run only when the user submits them in Shell mode or
   chooses an explicit action. Natural-language text is never handed to a shell. The composer
   always states where a command will run (`Local · <folder> · no terminal input`).
3. **Progressive disclosure.** A step shows its command, its result and the last lines of output,
   where errors usually are. Longer output expands inline. The inspector shows everything kept,
   with process facts, and opens only on request.
4. **Keyboard first.** The composer has the keyboard whenever the work surface is visible. Clicks
   on the log, step actions, leaving Settings and closing the inspector all return it there.
5. **Quiet structure.** Flat surfaces, hairline separators, no cards, no headline, no marketing
   copy. Color carries meaning only: green for success, red for failure, amber for stopping. The
   standard-error mark is a gutter line, not red text, because many tools write progress to
   stderr.
6. **The terminal stays whole.** Tabs, splits, agents, find and restore are unchanged and one
   shortcut away.

## Surfaces

| Surface | What it is | Where |
| --- | --- | --- |
| Navigation | Projects; under the selected project, its work sessions (newest first) with a running (filled), failed (red) or finished (hollow) mark. | Sidebar |
| View switch | `Work` / `Terminals n` segmented control beside the project name. Shortcut: ⌘J on macOS, Ctrl+Shift+J elsewhere. | Main header |
| Work surface | Session header (title, Copy log, Close, New session), the step log and the composer. | Main pane (default) |
| Step | `$` command or `›` instruction, the real state on the right, an output tail, then actions: Cancel, Inspect output, Run in terminal, Run as command. | Step log |
| Composer | Shell / Instruct mode, a single input, Run or Record, and a line stating execution authority or the missing provider. | Bottom of the work surface |
| Inspector | Process facts (command, folder, environment, origin, PID, exit, duration, line counts) and the complete kept output, virtualized. Esc closes it. | Right of the work surface, on request |
| Terminals | The existing tabs, splits, launcher, agents and inspector. | Main pane, `Terminals` view |

### Typography and color

Geist is used for the interface. Geist Mono is used for commands, paths and output, with
contextual alternates and ligatures disabled so `--`, `=>` and `!=` show exactly what was typed.
The same setting now applies to the terminal grid, where ligatures had joined characters across
cells. Sizes come from `theme.text(..)`, spacing from `theme.space(..)` and colors from theme
tokens. The light, dark and system themes work without per-screen overrides.

### Layout

The step log is capped at a readable measure (960 px) and centered, so wide windows add margin
instead of longer lines. A short log sits next to the composer, and a long one scrolls and
follows new output while it is at the bottom. In compact windows, the project path truncates
before the name, the view switch or the palette hint. The inspector is a fixed-width column and
appears only while open.

### Motion

No new motion. Running a command happens tens of times a day, and the state change is shown by
text and a static mark. Animation there would be decoration, so the existing reduced-motion
behavior is unaffected.

## The composer and providers

The composer has two explicit modes: **Shell** (the default) and **Instruct** (⌘/ on macOS,
Ctrl+/ elsewhere).

- Shell: the text is a command line for the user's login shell, run in the project folder.
- Instruct: the text is recorded as an `instruction.recorded` event with no provider and is
  shown as **Not sent**, with the reason. `Run as command` is the explicit way to run it anyway.
  A leading `$ ` is the visible escape that runs the rest as a command.

When a provider (Génesis or another) is integrated, Instruct mode is where its requests start.
Commands it proposes will carry their own origin and require approval (see
[ARCHITECTURE.md](ARCHITECTURE.md)).

## Out of scope for this milestone

Persistence of work sessions across restarts, model providers, structured agent integration,
diffs, artifacts, browser previews, remote environments, interactive input for work-surface
commands and command history recall in the composer.
