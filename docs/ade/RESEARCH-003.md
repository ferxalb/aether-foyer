# Research notes for milestone 003 (native agent runtime)

These notes record what was read, what it changed in the design, and what was rejected.
They are references, not endorsements. No code, prompt text or visual design was copied from
any of these projects.

## Sources read

Retrieved during this milestone. Claims below are the sources' own claims unless stated.

| Source | Used for |
| --- | --- |
| Anthropic, *Managed Agents* (anthropic.com/engineering/managed-agents) | Session log vs. harness vs. sandbox separation; recovery by reloading the log; credentials kept away from generated code |
| Anthropic, *Effective context engineering for AI agents* | Small, high-signal context; non-overlapping tools; just-in-time retrieval; clearing old tool results |
| Anthropic, *Effective harnesses for long-running agents* | Progress notes, verification before claiming success, incremental work |
| Anthropic, *Demystifying evals for AI agents* | Task / trial / grader / outcome vocabulary; grade outcomes, not paths; isolated trials; pass@k vs. pass^k |
| Anthropic, *Claude Code auto mode* | Tiered authority (read-only runs, everything else reviewed); tool output excluded from authorization decisions; denials return to the agent as tool results; escalate after repeated denials |
| Anthropic Messages API documentation (via the bundled Claude API reference) | Request shape, streaming events, tool use and results, `eager_input_streaming`, stop reasons, errors, automatic prompt caching, `output_config.effort`, `anthropic-version` |
| OpenAI, *Unrolling the Codex agent loop* | Append-only prompt with a stable prefix for caching; every call answered by its output item; stateless requests; compaction |
| Zed, *Zed Agent* docs | Thread panel, tool permissions and profiles (high-level only) |
| Google DeepMind, *AlphaEvolve* blog | Automatic verification as the basis for trusting agent output |
| Terminal-Bench (tbench.ai) | Benchmark context only (see limitations) |
| Factory, *Terminal-Bench* post (factory.com/news/terminal-bench) | Minimal tools with simple schemas; short default timeouts. Vendor-reported results |

### Listed in the brief but not inspected

These could not be retrieved from this environment (HTTP 503 from GitHub, redirects that were
not followed) or were not reached in the time available. No repository revision was inspected,
so none is recorded, and nothing below depends on them:

`github.com/openai/codex` (including `codex-rs/app-server`), *Unlocking the Codex harness*,
*Harness engineering*, the OpenAI frontend-prompt guide, `google-gemini/gemini-cli`,
`google-deepmind/alphaevolve`, Antigravity, `earendil-works/pi`, `anomalyco/opencode`,
`justrach/codegraff`, Factory *Frontier harness*, the Harbor hub, Anthropic *Harness design for
long-running apps*, and the Opus 5.5 prompting guide.

## Principles adopted

1. **The log is the source of truth; the context window is a projection of it.** (Managed
   Agents; context engineering.) Turn events are appended to the existing per-session JSON
   Lines log through the same validated reducer as commands. What the model sees is rebuilt
   from recorded `Turn` data each request (`harness/context.rs`), never from the UI. The
   provider's own assistant message is kept opaque, so continuing a conversation sends back
   exactly what the model produced.
2. **The model proposes, Foyer validates, the user authorizes, the adapter executes.** (Auto
   mode's tiers, narrowed.) Reads inside the project run on Foyer's authority. Every edit and
   every command asks, once per call. There is no classifier and no "allow all", because a
   classifier would be a second model whose misses are side effects. Tool output never
   reaches the policy: it decides on the proposed call and the project root only.
3. **Approvals bind to what was shown.** A SHA-256 binding covers session, turn, call, tool,
   exact input, environment, root and (for edits) the file's content when the diff was made.
   An approval of anything else is a decline. A stale file is not written.
4. **Every call gets an answer.** (Codex loop; Messages API tool-use rules.) Rejected,
   declined, unknown and not-run calls all produce a `tool_result`, so the conversation is
   always valid to continue, including after a crash.
5. **Append-only requests for caching.** (Codex; Messages API caching.) Tools and system are
   identical across a turn's requests and messages are only appended. Automatic caching
   (`cache_control` at the top level) is used. The cache read count is shown when the API
   reports it.
6. **Never repeat side effects automatically.** (Managed Agents' recovery, inverted for local
   execution.) Recovery reloads the log, marks what started but did not finish as *outcome
   unknown*, and tells the model on the next turn. It never re-runs. Re-running needs a new
   proposal and a new approval.
7. **Grade outcomes with code, in isolated fixtures.** (Evals article; AlphaEvolve.) Each
   evaluation scenario creates its own disposable project and is graded on files, process
   effects and the recorded turn.
8. **Bounded autonomy.** (Auto mode's escalation; context engineering.) Request, call,
   output-token, context, wall-clock, decline and repeat limits end a turn with a stated
   reason instead of looping.

## Alternatives rejected

- **An agent SDK or a CLI agent as the runtime.** The brief asks for a native runtime. It would
  also have put authority decisions in another process.
- **A daemon, a database or a sandbox service.** The existing JSON Lines store and the local
  environment cover the requirements. Process groups are lifecycle controls, not a sandbox,
  and the UI says commands are not sandboxed.
- **An "auto" or "allow all" mode, or remembered approvals.** Excluded by the brief, and each
  would let model output stand in for user authority.
- **A model-based safety classifier.** Not needed with per-call approval, and its error rate
  would become a side-effect rate.
- **Streaming partial tool input to the UI as it arrives.** `eager_input_streaming` is enabled
  so large inputs arrive sooner, but a call is recorded and shown only once complete.
- **Retrying after output has started.** That would duplicate text and could duplicate
  proposals. Only failures before any output are retried.
- **MCP, plugins, subagents, routing.** Non-goals for this milestone.

## Limitations of this research

- No other harness's source was read, so no comparison of implementations is claimed.
- Benchmark figures (Terminal-Bench, Factory) are context, not targets. Factory's results are
  vendor-reported, and leaderboard entries use different harnesses, models and budgets.
  Foyer has not been run on any public benchmark, and nothing here claims parity or
  superiority.
- The live API contract was taken from documentation. A live request was not made in this
  environment (no API key was available); see EVALUATION.md.
