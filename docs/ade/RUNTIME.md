# Agent runtime contract (milestone 003)

This document states what the native agent runtime guarantees and what it does not. It covers
the turn events, the authority model, the provider adapter, tools, limits and recovery.
Storage rules are in [PERSISTENCE.md](PERSISTENCE.md), and the session abstraction is in
[ARCHITECTURE.md](ARCHITECTURE.md).

## Shape

```
WorkSurface (GPUI)                   background thread                         OS / network
──────────────────                   ─────────────────                         ────────────
composer ─ start_turn ─────────────▶ run_turn (harness/turn_loop.rs)
                                       │ context::messages ── ModelRequest ──▶ Provider::stream
   session reducer ◀── Record ────────┤ Recorder (mirror reducer)  ◀── StreamEvent ── (HTTP + SSE)
   writer thread  ◀── Durable ack ────┤ journal.durable() before any side effect
   approval UI    ◀── decide ─────────┤ Decider (ChannelDecider)
                                       │ execute: tools/ (reads, edits) · work::runtime (commands)
```

- `src/harness/` has no GPUI. `turn_loop.rs` drives a turn. `response.rs` turns a stream
  into events. `calls.rs` validates, authorizes and runs calls, with policy in `policy.rs`
  and execution in `execute.rs` and `tools/`. `context.rs` projects the conversation. The
  provider interface is `provider.rs`, with the Anthropic adapter in `anthropic/`.
  `journal.rs` and `remote.rs` carry records to the owner.
- The loop keeps its own copy of the session (a *mirror* applying the same reducer) so that it
  can validate and project without the UI. Every record it makes is sent to the work surface,
  which applies it to the real session and appends it to the log. Records are
  fire-and-forget. The loop waits only for a durability barrier, a new step id and approvals.
- Network transport never touches the reducer. The reducer never runs anything.

## Turn events (event contract v1, additive)

A turn is one `Step` of kind `Turn`. Its events are `TurnEvent`s, each with `step`. They are
added to v1 as new types: older builds classify them as unsupported and skip them. See
PERSISTENCE.md.

| Type | Key fields | Meaning |
| --- | --- | --- |
| `turn.submitted` | `text`, `provider`, `model` | Opens the turn. |
| `context.attached` | `kind`, `path`, `text`, `truncated` | An immutable copy of repository instructions (AGENTS.md / CLAUDE.md, 16 KiB each) used by this turn. |
| `model.requested` | `request`, `estimate` | Request *n* started, with its estimated input tokens. |
| `model.text` | `request`, `index`, `text` | Visible text, coalesced (≤1 KiB or 100 ms per record). |
| `model.completed` | `request`, `stop`, `usage`, `message` | The response ended. `message` is the provider's assistant message, kept opaque. |
| `model.failed` | `request`, `kind`, `message`, `partial` | The request failed. `partial`: output had arrived. |
| `tool.proposed` | `call`, `request`, `index`, `id`, `name`, `input` | A complete call the model proposed. |
| `tool.rejected` | `call`, `reason` | Not run: malformed, unknown, outside the project, a declined repeat, over a limit. |
| `tool.approval_requested` | `call`, `binding`, `preview` | Waiting for the user, who is shown `preview`. |
| `tool.approved` | `call`, `binding` | Allowed once. Valid only with the requested binding. |
| `tool.declined` | `call` | Not run. |
| `tool.started` | `call`, `authority` (`policy`/`user`), `command` | Execution begins. A command links its own command step. |
| `tool.completed` | `call`, `ok`, `result` | What happened. `result` is what the model reads (≤24 KiB). |
| `tool.unknown` | `call`, `reason` | It started and its end was never recorded. It may have partly run. |
| `agent.spawned` | `agent`, `parent`, `depth`, `call`, `task`, `model` (optional) | A sub-agent started (cut 005.4.1; see below). Agents are numbered 1, 2, … in start order; 0 is the turn itself. |
| `agent.ended` | `agent`, `outcome`, `reason`, `result`, `requests`, `calls`, `output_tokens`, `usage` (optional) | It ended, once. `interrupted` when recovery closed it. |
| `turn.ended` | `outcome`, `reason` | `completed`, `failed`, `cancelled`, `budget_exhausted` or `interrupted`. |

### Lifecycle rules enforced by the reducer

- One open turn per session. Requests are numbered 1, 2, … and only one is open at a time. Text
  and completion belong to the open request.
- A call is proposed once, then ends in exactly one of rejected, declined, completed or unknown.
  A call that needs approval cannot start without `tool.approved` carrying the same binding. An
  edit or command cannot start on `policy` authority. A result for a call that never started,
  or a second result, is rejected.
- An agent command's own `command.*` events are accepted only while its call is running.
- `turn.ended` requires every started call to be resolved. Nothing is accepted for a turn after
  it ends.
- A rejected event changes nothing. The evaluation checks this by comparing the session
  byte-for-byte (scenario S1).

## Authority

The model proposes, Foyer validates, the user (or the fixed policy) authorizes, and the adapter
executes.

| Call | Decided by | Notes |
| --- | --- | --- |
| `list_files`, `read_file`, `search_text`, `git_status`, `git_diff` inside the project | Policy: runs | Bounded output; symlinks are listed, never followed. Listing and search skip what the repository excludes (.gitignore, .ignore, .git/info/exclude), and a search result ends with `[complete: …]` or `[incomplete: …]` and the reason. |
| `edit_file` inside the project | User, once | Preview is the exact unified diff. The binding includes the file's SHA-256 at preview time. If the file changed since, nothing is written ("changed after it was shown"). The write is atomic (temp file and rename). |
| `run_command` | User, once | Preview: the command, folder, environment and timeout. Runs through the login shell in the project folder, in its own process group, with stdin closed and a timeout (default 120 s, at most 600 s). Sandboxed by default (`work::sandbox`: writes only in the project and temporary folders, no reads of credential stores or Foyer's history, network open; refused where no sandbox exists); the approval card says whether the sandbox is on. |
| Any path that does not resolve inside the project (`..`, absolute, through a symlink) | Refused | No approval is offered. |
| A call identical to one declined earlier in the turn | Refused | The model is told not to propose it again. |
| Malformed input, unknown tool | Rejected | Before policy. |

- There is no bypass, "allow all", remembered approval or autonomous mode. The policy is code,
  and nothing a model, file, command output or repository instruction says can change it. The
  system prompt tells the model that such content is data.
- An approval is answered only by **Allow once** or **Decline**, by pointer or by keyboard focus
  on the button. Enter in the composer never answers it.
- `git` tools run git directly (no shell) with hooks, fsmonitor, external diff, textconv,
  filters and the pager disabled, and with optional locks off.
- Process groups are lifecycle controls (Stop and quit end a command's whole group), not a
  security boundary.

## Provider adapter (Anthropic Messages API)

(The OpenAI adapter (Responses and Chat Completions), and the canonical transcript both translate from and
to, are described in PROVIDERS.md.)

- `POST {endpoint}/v1/messages`, `anthropic-version: 2026-10-21`, `x-api-key`. The endpoint
  must be `https`, or `http` on loopback for the test fixture.
- Body: `model`, `max_tokens` (16,000), `stream: true`, `tools` (each with
  `eager_input_streaming: true`), `tool_choice: auto`, `system`, `messages`, top-level
  `cache_control: {type: ephemeral}` (automatic prompt caching), and `output_config.effort`
  when an effort is chosen. Server-side fallbacks are off.
- Streaming: a bounded SSE parser (line and event size limits) feeds an assembler. It keeps
  every content block opaque for the next request and reports text as it arrives and tool
  calls only when their block is complete. Partial tool input is never shown or run.
- Stop reasons: `end_turn`/`stop_sequence` complete the turn. `tool_use`/`pause_turn`
  continue. `max_tokens` and `model_context_window_exceeded` end it as budget exhausted, with
  calls of that response rejected as cut off. `refusal` and anything unknown end it as failed.
- Errors are classified (auth, permission, rate limited, overloaded, invalid request, server,
  network, stalled, protocol, cancelled). Only transient failures **before any output** are
  retried (at most 3, after `retry-after` if it is 60 s or less, otherwise with exponential
  backoff). A failure after output is recorded as partial and never repeated. A stream silent
  for 120 s is stalled.
- Cancel: the loop polls every 50 ms, so Stop never waits for the network. The abandoned
  reader thread ends on its own.
- The API key is read from the system credential store only after one was saved from
  Settings. It is never in the configuration, the event log, a draft or an error message, and
  its `Debug` form is redacted.

## Context projection

Each request is rebuilt from recorded turns of the session (oldest dropped first when the
estimate exceeds the 150,000-token budget):

- the system prompt (project, root, environment, rules) and the tool definitions, identical
  across a turn's requests;
- earlier turns as user text, the provider's own assistant messages, and a `tool_result` for
  every `tool_use`, including rejected, declined, unknown and not-run calls;
- after a turn that did not complete, a notice saying how it ended and that nothing was
  repeated;
- the current turn, appended to as it proceeds, which keeps a stable prefix for caching.

If even the current turn does not fit, no request is sent and the turn ends as budget
exhausted.

## Limits per turn

24 model requests, 64 tool calls, 16,000 output tokens per response, 150,000 estimated input
tokens, 20 minutes, 3 declines, and 3 identical calls. Reaching one ends the turn with a
reason. Nothing is cut silently.

## Agents (cut 005.4.1)

`harness::agents::run_root` runs a turn as the first agent of a tree; ordinary turns are
unchanged (no agent tools, no new records). Each agent is the same turn loop over its own
in-memory conversation that starts empty (it sees its task and the repository instructions, nothing
else) and its own `Cancel` descending from its parent's.

- **Tools** (turn's agent and any agent below the depth limit): `spawn_agent {task,
  max_requests?, max_calls?}` starts a read-only agent and returns its name (`a1`, …);
  `agent_status {agent?}`, `await_agent {agent, timeout_secs?}` and `cancel_agent {agent}` work
  on agents the caller started, never on siblings, ancestors or itself.
- **Budget** (`TreeLimits`, defaults 64 requests, 160 calls, 200,000 output tokens, 8 agents,
  depth 2, 4 running at once). Every agent holds an allowance. A spawn moves a slice (at most
  8 requests, 16 calls, 32,000 tokens) from the parent, which keeps at least one request, one call
  and 1,024 tokens to read the answers; the unused part comes back when the agent ends. A request
  reserves its `max_tokens` first and is settled against the reported output tokens (unreported
  means charged in full). A spawn that does not fit is refused, never queued, so no agent ever waits
  for capacity. Waits are only on descendants, so they cannot cycle.
- **Authority.** Descendants are read-only (reads, search, git status and diff, and the agent
  tools). It is enforced when the call runs (`agents::permits`) and not only by the schemas, and a
  descendant's approvals are declined, so it can never reach the user.
- **Stop.** Cancelling an agent, a turn's stop or deadline, or the end of a turn stops the
  whole subtree, and each agent returns only after its own descendants ended.
- **Journal.** Only the turn's loop owns the journal, so it records `agent.spawned` and
  `agent.ended` after each batch of tool calls and when the turn winds down (all starts before
  ends, so a parent precedes its children). An agent's private conversation is not stored; its
  answer (bounded) and what it was charged are. Recovery records `agent.ended` with outcome
  `interrupted` for agents without an end, before the turn's own end, and never restarts them.
  Older builds read these records as unknown types and leave them untouched.

## Coordination (cut 005.4.2)

Inside a tree, every agent also has six coordination tools (`agent_message`, `agent_inbox`,
`agent_tasks`, `agent_evidence`, `agent_propose`, `agent_proposals`). A turn without agents does
not show them and refuses them. Everything they carry is **data written by agents**: it is
quoted when shown, grants no permission, and is never stored (a stopped turn restarts nothing).

- **Messages.** To `parent`, an agent you started, or a sibling, while the recipient still runs.
  At most 2 KiB each (longer is refused, not cut), 8 unread per agent, 64 per tree. A message is
  never pushed into a conversation: the recipient is told one is waiting (a line added to the
  result of its next agent tool) and reads it with `agent_inbox`, so it arrives as a new tool
  result at the end of the conversation and nothing already sent to a provider changes. The sender is
  stamped by Foyer and the text is JSON-quoted so it cannot forge another line.
- **Tasks.** A shared board (32 tasks, 8 dependencies each). `claim` is atomic: one owner, and only
  when every dependency is done. Dependencies can only point at tasks that exist, and `depend`
  refuses any edge that would make a task wait for itself, directly or through others. A task whose
  owner ends or is cancelled without completing it reopens. `complete` is the owner's *report*:
  the board shows it as "reported done, unverified" (dependents may proceed on it). Only the turn's
  own agent can `verify` it, citing a proposal that was applied and succeeded (an edit written, a
  command that exited 0, per the journal); then it shows "verified by pN".
- **Evidence.** `post` cites lines of a project file with a claim and an optional quote that must
  appear in them. Each item records its author and a fingerprint of the cited lines; `list` compares
  it with the file again and marks the item stale if the lines changed, vanished or cannot be read.
  A claim stays its author's word.
- **Proposals.** Descendants propose an edit (checked against the file as it is, with its diff) or a
  command (optionally `after` other proposals). Proposing changes nothing. Only the turn's own agent
  applies one, with `agent_proposals apply`, which becomes the ordinary `edit_file` or `run_command`
  call: the same policy, the user is shown the exact diff or command and must allow it, the file
  precondition and durable `tool.started` record are the ones every edit has. Mutations are serialized
  by the turn's own loop, one call at a time. A proposal is **stale**, and refused before the user is
  asked, if the file changed after it was proposed (so of two proposals on one file at most one can be
  applied) or, for a command, if another proposal was applied after it was proposed and is not in its
  `after`. Declined, rejected and applied proposals are not offered again; an edit that failed to
  write stays pending. Limits: 16 proposals, 16 KiB per edit side, 2 KiB per command.
- **Authority.** Descendants stay read-only (`agents::permits`, checked when the call runs): they
  can propose but not apply or reject; the turn's own agent cannot propose (it edits directly).
- **Routing.** An agent inherits its parent's provider, model and effort. A caller may configure a
  `Routing` (named routes, an optional default route for agents) and `spawn_agent` may name one with
  `route`. A route to a different destination is refused unless the user approved that provider *at
  that endpoint* for the turn (`Provider::endpoint`: scheme, host and port, no path or credential), so
  approving a name never covers another server of the same kind, and a default route is no consent; a refused route refuses the spawn and starts nothing, so project data (instructions, every
  file an agent reads) is never sent elsewhere silently. Without routes the `spawn_agent` schema is
  unchanged. Preferring direct execution is guidance in the tool descriptions, not a hard gate:
  Foyer cannot judge a task's size, so the budgets and the spawn limits remain the only refusals.
- **Usage.** Each agent counts only its own requests, calls and tokens; `Totals` (from
  `run_root_with`) sums every agent once. Reported counts that no provider reported stay unreported.

## In the work surface (cut 005.4.3)

Every agent turn now runs through `run_root_controlled`: the turn's own loop is the first agent of a
tree. If the model never calls `spawn_agent` the turn is the single-agent turn it was (same
requests, calls and journal; the only difference is the agent tool definitions in each request).

- **Hierarchy.** The log shows an Agents section under a turn that delegated: who started whom
  (indentation), the model each runs on, its task, how it stands, and what it reported. It is
  derived only from `agent.spawned` and `agent.ended`, so idle agents cost nothing (no polling or
  timers), a restart shows the same section, and a record never invents a state. Records reach the
  surface through the same bounded channel as every other record of the turn.
- **Usage.** `agent.spawned` records the model and `agent.ended` the provider-reported usage of that
  agent's own requests (older logs lack both: unreported stays unreported). The turn's footer sums the
  turn's requests and every ended agent once. Agents that are still running are not in it yet.
- **Stop.** The turn's Stop stops the whole tree. An agent's own Stop (on its row) stops that agent
  and everything it started; the turn goes on and reads how it ended.
- **Completion is not verification.** An agent that finishes is shown as "reported done
  (unverified)": its answer is its word. What a call did (an edit written, a command's exit status)
  is recorded on the call itself, and only the turn's own agent can mark a task verified, citing an
  applied proposal that succeeded. Approvals, preconditions, stale-proposal checks and the durable
  `tool.started` record are the ones every edit has had; agents never reach the user.
- **Routes.** `routes.conf` beside the work history (tab-separated; see `delegation.rs`) names
  `route <name> <model> [effort] [base url]` and `consent <base url>`. A route without a base url
  stays on the turn's provider. A route to another server is possible only for an OpenAI-compatible
  server on this computer (Foyer holds no key for any other), and is used only if a `consent` line
  names the same server; without it the runtime refuses the spawn and nothing is sent. No route is
  ever chosen silently, and a default route is no consent.

## Recovery guarantees

- **Before an edit or command runs**, `tool.started` is recorded and the session's log is
  synchronized to the storage device (`fsync`, and the directory entry for a new file). If
  that cannot be confirmed, the call is reported as not run and the turn fails closed.
  Temporary sessions keep no log, so for them this is a no-op.
- **After a crash or quit** with a turn open: started-but-unfinished calls become
  `tool.unknown`, agent commands that were running become `command.interrupted`, calls waiting
  for approval or not yet started become not run, and the turn ends as `interrupted`. Nothing is
  re-run, and no pid from history is signalled.
- **Continuing** after that: the next turn's context includes the unknown outcome and the
  notice. Re-running anything needs a new proposal and a new approval. Bindings include the
  turn and call, so an old approval cannot authorize it.
- **Not claimed: exactly-once execution across crashes.** If the process dies after
  `tool.started` reached the disk but before `tool.completed` did, the effect may or may not
  have happened, and the record says *unknown*. Foyer guarantees *at most once without a new
  approval*, not *exactly once*.
- Replay of a log never executes anything (scenario C1 cuts the log after every record and
  checks this).
