# Foyer as an Agentic Development Environment: design direction

Status: milestone 004 (native UI and rendering), on milestones 001-003. This document
describes what is built and the rules it follows. Planned work is labeled as planned.

## Product position

Foyer is a native environment for doing computational work: instructing, executing, inspecting,
intervening and verifying, without moving between applications. The unit of interaction is the
**work session**, not a terminal process or a chat thread. A work session holds what was asked,
what ran, what came out and how it ended. The terminal remains fully available. It is one
capability inside the environment, not the frame around it.

Foyer is not a terminal emulator with an AI sidebar, a wrapper around Claude Code or Codex, an
editor clone or a chat application. It does not pretend that a model provider is connected, and
it never shows invented model activity: a fixture is labeled as one wherever it appears.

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
7. **Work belongs to the user and outlives the app.** Sessions are saved on this computer and
   come back after a restart, a crash or an update, exactly as recorded. Saving is the quiet
   default, so it gets no badge. Only the exceptions are stated: a temporary session, a failed
   save, unreadable records, truncated output, an interruption.

## Surfaces

| Surface | What it is | Where |
| --- | --- | --- |
| Navigation | Projects; under the selected project, its six most recently active sessions with a running (filled), failed (red), interrupted (amber ring) or finished (hollow) mark, and no mark when only instructions were recorded. **All n sessions…** opens the palette. | Sidebar |
| History | Every session of the selected project, with its state, under **Work history** in the command palette; **New temporary work session** is there too. | Palette |
| View switch | `Work` / `Terminals n` segmented control beside the project name. Shortcut: ⌘J on macOS, Ctrl+Shift+J elsewhere. | Main header |
| Work surface | Session header (title, an exception note when there is one, New session, and a **More** menu with Copy log and Delete or Close), the step log and the composer. | Main pane (default) |
| Step | `$` command or `›` instruction, the real state on the right, an output tail, then actions: Cancel, Inspect output, Run in terminal, Run as command. Interrupted steps and truncated output each get one explanatory line. | Step log |
| Composer | Shell / Agent mode, a multi-line input (Enter sends, Shift+Enter starts a line, up to six lines), the model in Agent mode, Run / Send / Record or Stop, and a line stating the authority or what is missing. ↑ and ↓ recall earlier commands (or instructions) of the project. | Bottom of the work surface |
| Agent turn | The request, then the model's text as native Markdown (headings, paragraphs, lists, quotes, inline code, code blocks with Copy) and one line per tool call (what, where, state) in the order produced; two or more successive read-only calls that Foyer ran by policy and that succeeded fold into one activity line ("4 reads", their names, Show/Hide); an approval opens inline under its call, an edit as a numbered diff; failures and the end reason in place; a quiet usage footer when the provider reports usage. | Step log |
| Inspector | For a tool call: what it is, who authorized it (or why it did not run), its input, what was shown for approval, and the result sent to the model. For a command: process facts (command, folder, environment, origin, PID, exit, forced kill, interruption, duration, line counts, kept versus omitted history) and the complete kept output, virtualized. Esc closes it. | Right of the work surface, on request |
| Settings | **Save work sessions** switch with its privacy statement, and **Delete all…** (two clicks). **Model provider**: the API key (saved only in the system credential store), what is sent and who pays, and the reasoning effort. | Settings › General, Settings › Agents |
| Terminals | The existing tabs, splits, launcher, agents and inspector. | Main pane, `Terminals` view |

### Typography and color

Geist is used for the interface. OpenMono (1.001, Regular and Bold, bundled) is used for code,
commands, paths, output, diffs and the terminal grid, through the `--font-mono` theme token;
Geist Mono stays bundled, and setting the token back switches every mono surface at once.
Contextual alternates and ligatures are disabled wherever mono text is drawn, so `--`, `=>`,
`!=` and `===` show exactly what was typed and every character keeps its cell. Both faces
advance 600/1000 em per cell (7.8 px at 13 px). Sizes come from `theme.text(..)`, spacing from
`theme.space(..)` and colors from theme tokens. The light, dark and system themes work without
per-screen overrides.

Model text is presentation data. Markdown is drawn as styled text only: a link shows its text
and address, never a control. Inline code has the muted background; code blocks sit on the
muted surface with their language and a Copy button.

### Layout

The step log is capped at a readable measure (960 px) and centered, so wide windows add margin
instead of longer lines. It is virtualized: only what is on screen (plus a margin) is built, so
a session with ten thousand steps costs a frame what a short one does. A short log sits next to
the composer. A long one follows new output only while the reader is at its end; scrolling up
to read earlier work stops following, and a **Latest ↓** control brings the reader back. Each
recent session reopens where the reader left it. In compact windows, the project path truncates
before the name, the view switch or the palette hint. The inspector is a fixed-width column and
appears only while open.

### Motion

One motion token: a critically damped spring (no overshoot, about 0.23 s), used only for a
control that appears (**Latest ↓**). It runs once, stops requesting frames when settled, and is
static under Reduced Motion. Streamed text, output, rows and history never animate: running work
happens tens of times a day, and its state is shown by text and a static mark.

## The composer and the agent

The composer has two explicit modes: **Shell** (the default) and **Agent** (⌘/ on macOS,
Ctrl+/ elsewhere).

- Shell: the text is a command line for the user's login shell, run in the project folder.
- Agent, with a provider set up and a project folder: the text starts an agent turn. The note
  under the input says who it goes to and the rule (`Anthropic API · <model> · reads run, edits
  and commands ask first · Local · <folder>`). While the turn runs, the button is **Stop** and
  the text typed next stays in the composer.
- Agent without a provider, or without a folder: the text is recorded as **Not sent**, and the
  note says which is missing. `Run as command` runs it on purpose. A leading `$ ` is the visible
  escape that runs the rest as a command in either mode.

## Agent turns (milestone 003)

- **Observable activity only.** The log shows the model's visible text, each tool call as one
  line (`Read lib/math.sh`, `$ sh test.sh`, `Edit lib/math.sh`) with its real state (Done,
  Failed, Needs your approval, Declined, Not run, Outcome unknown), and the command's output
  tail. Private reasoning is never shown as progress. The turn's status is text at the right
  (Waiting for the model, Responding, Waiting for you, Running a tool, Finished, Stopped,
  Stopped at a limit, Interrupted).
- **Approvals in place.** An edit shows its exact diff and "Writes this change once, only if
  the file is still exactly as shown". A command shows itself, the folder and the timeout, and
  "Runs once in a sandbox: it can write only in the project and temporary folders and cannot read your credentials." (or, with the sandbox off, "…with your permissions on this machine. The sandbox is off.") There are two
  buttons, **Allow once** and **Decline**. Enter in the composer never answers an approval, so
  a habit cannot approve anything.
- **Stop** ends the model request at once and stops the turn's running commands (their whole
  process group). Text already received stays.
- **Failures in place.** A failed request says so in red, a limit in amber, and *Outcome
  unknown* explains that a call started but its end was not seen.
- **Usage** is a quiet footer (`3 request(s) · 12.4k input · 9.8k from cache · 1.1k output ·
  model`). Values the provider did not report are left out, never shown as zero.
- **Header.** Copy log and Delete moved into a **More** menu. The header keeps the title,
  history exceptions and New session.

Decided against: chat bubbles, cards, avatars, a typing indicator, a separate "agent panel",
showing partial tool input while it streams, and an "always allow" control.

## Persistent work (milestone 002)

- **Restore.** Sessions, steps, output (within the budget), instructions, timestamps and the
  session each project shows come back on start. Restoring happens in the background, and the
  window does not wait for it.
- **Interrupted work.** A command that was running when Foyer quit or crashed shows
  **Interrupted** in amber, with one line saying which (quit, or stopped unexpectedly), that
  how it ended is unknown, and that it was not run again. It never shows Running, a result or
  Cancelled without evidence. Nothing restarts by itself. ↑ or **Run in terminal** runs it
  again on purpose.
- **Deleting.** **Delete** in the session header turns into an inline question ("Delete its
  commands, output and instructions from this computer?") with **Keep** and a destructive
  **Delete**. No modal and no undo, and the wording says so. Temporary sessions say **Close**.
- **Temporary sessions.** From the palette. The header says **Temporary · not saved** next to
  the title, and nothing else changes: same surface, same keyboard.
- **Truncation.** A step whose output exceeded the history budget says how much was kept and
  how much was not. After a restart, the gap is marked in place: `… 3.4 MB of output not kept …`.
- **Command recall.** ↑ from an empty composer recalls the newest earlier command, ↑ again goes
  further back, and ↓ returns to the empty composer. It never replaces text being written and
  never runs anything by itself. The placeholder mentions it (`Run a command · ↑ for earlier
  ones`).

Decided against: a history panel (the sidebar and palette already navigate), a "saved" badge
on every session (saving is the default), and a modal for deletion (the inline question keeps
context and is one click away from Keep).

## Out of scope for this milestone

Other providers, multi-agent work, model routing, MCP, artifacts and browser previews, remote
environments, interactive input for work-surface commands, renaming sessions, and searching
inside history.
