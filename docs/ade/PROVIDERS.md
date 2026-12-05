# Model providers: the OpenAI adapter

Foyer talks to two provider families through one interface (`harness/provider.rs`): the
Anthropic Messages API (`harness/anthropic/`) and OpenAI (`harness/openai/`). OpenAI has two
APIs behind one transport:

* **Responses** (`openai/responses/`), OpenAI's current API and the default for
  `api.openai.com`. Its newest models are built for it, and it is the only one that gives a
  reasoning model its own reasoning back after a tool call without the provider storing the
  conversation (below).
* **Chat Completions** (`openai/` itself), the default for every other server (Ollama, LM
  Studio, vLLM, llama.cpp, OpenRouter, Azure's `/openai/v1`, and others), because that is the
  API they implement. Any endpoint can be switched to either one in Settings.

The turn loop, policy, tools, journal and persistence do not know which one answers.

**Status.** Written against the official OpenAI Python SDK (request fields, streaming event
and usage types, error classes, retry rules) and the Responses API reference; the request items, events, usage and error codes were checked field by field against the SDK's published types (`openai-python`, `types/responses`). Verified by unit tests and a loopback HTTP
fixture only; those tests have not yet been run in CI, and nothing has been tried against a
live OpenAI or compatible server.

## Where the seam is

```
turn_loop ── ModelRequest ──► Provider::stream ──► StreamEvent… (Completed | Failed)
                                   │
                  ┌────────────────┴────────────────┐
           anthropic/ (Messages)        openai/ ─┬─ responses/ (Responses)
                                                 └─ chunks, wire, request (Chat)
                                          one transport: HTTP, SSE, retries, cancel
```

Foyer keeps **one canonical transcript** for every provider: messages with a `role` and
content blocks (`text`, `tool_use`, `tool_result`; `thinking` is Anthropic's). It is what the
journal stores and what `context.rs` projects. Each adapter translates at its edge, so a
session can move between providers mid-conversation and the stored history never changes:

* **Outbound, Chat** (`openai/wire.rs`): system prompt first; a user message's text blocks become
  one user message and each `tool_result` its own `role: tool` message, placed first (they
  must directly follow the assistant message that asked); assistant text joins into
  `content` (`""`, not null, beside tool calls), `tool_use` becomes `tool_calls` with the
  input as a JSON string. Blocks that belong to another provider (`thinking`,
  `redacted_thinking`, anything unknown) are left out.
* **Outbound, Responses** (`openai/responses/wire.rs`): the system prompt is `instructions`;
  user text is a `user` message and each `tool_result` a `function_call_output` item (first);
  assistant text is an assistant `message` item (the SDK's `EasyInputMessage`, string content), each `tool_use` a `function_call` item, in the
  order they were produced. No item ids are sent: nothing is stored to refer to.
* **Inbound** (`openai/chunks.rs` and `openai/responses/events.rs`): the stream becomes `StreamEvent`s and one canonical
  assistant message. Stop reasons use Foyer's vocabulary (below).

The translation is a pure function of the messages, so a request is the previous one plus
appended messages: byte-identical prefix, which OpenAI's automatic prompt cache keys on.

## Request (Chat Completions)

The Responses request follows this section; the rest of the page names the API where they differ.

`POST {base_url}/chat/completions`, `Authorization: Bearer <key>`, `Accept:
text/event-stream`, optional `OpenAI-Organization` / `OpenAI-Project`, a neutral `User-Agent`
(`aether-foyer/<version>`; none of the SDK's platform telemetry headers).

| Field | Sent | Note |
| --- | --- | --- |
| `model`, `messages`, `stream: true` | always | |
| `max_completion_tokens` / `max_tokens` | by dialect | OpenAI documents the first (and its reasoning models reject `max_tokens`); most servers read the second |
| `stream_options.include_usage` | by dialect (on) | the final usage chunk |
| `tools` (`type: function`), `tool_choice: auto` | when tools exist | plain function tools only; no `strict`, no server-side tools |
| `reasoning_effort` | OpenAI dialect, a documented value | `none minimal low medium high xhigh max`; nothing else is ever sent |
| `store: false` | OpenAI dialect | the provider keeps no copy of the conversation |

Not used (either API): audio or image parts, `n > 1`, structured outputs, predicted
outputs, `parallel_tool_calls` (left at the API's default; the loop decides itself which calls
run side by side: only independent reads, see cut 005.3.2 in `PERF-005.md`).

## Request (Responses)

`POST {base_url}/responses`, same headers.

| Field | Sent | Note |
| --- | --- | --- |
| `model`, `instructions`, `input`, `stream: true` | always | |
| `max_output_tokens` | always | |
| `tools` | when tools exist | flat function tools with **`strict: false`**: the Responses API defaults `strict` to true, which demands a closed schema Foyer's tools do not have |
| `tool_choice: auto` | when tools exist | |
| `reasoning: {effort}` | OpenAI dialect, a documented value | nothing else is ever sent |
| `store: false`, `include: ["reasoning.encrypted_content"]` | OpenAI dialect | the provider keeps no copy; reasoning comes back encrypted |

### Reasoning across tool calls

A reasoning model that calls a tool continues better if it gets its own reasoning back. With
`store: false` the provider cannot look it up, so the finished `reasoning` item (with its
`encrypted_content`) is kept in the transcript as an `openai_reasoning` block and replayed,
unchanged, ahead of the item it belongs to. Only items that carry both an `id` (the API requires it when an item is sent back) and `encrypted_content` are kept;
reasoning is never shown. Anthropic's adapter leaves these blocks out, and this adapter leaves
out Anthropic's `thinking` blocks, so a session can move between providers. A reasoning item
that nothing follows would be rejected by the API and is not sent. A server on the Chat
Completions API neither sends nor needs them.

## Dialects

One adapter, a few switches (`openai/config.rs`). The preset is chosen from the host:
`api.openai.com` gets the OpenAI dialect, anything else the conservative core.

| | OpenAI | Compatible |
| --- | --- | --- |
| output limit field | `max_completion_tokens` (Chat) / `max_output_tokens` (Responses) | `max_tokens` (Chat) / `max_output_tokens` (Responses) |
| `reasoning_effort` | yes | no |
| `store: false` | yes | no |
| `stream_options.include_usage` | yes | yes (switchable) |
| auth | `Bearer` | `Bearer`, or none |

## Streaming and assembly

* **Responses events.** Each output item announces its own end (`response.output_item.done`
  carries the finished item), so a tool call is reported the moment its item is complete,
  with arguments parsed strictly; the item is authoritative over the deltas. Text and
  refusals stream as `response.output_text.delta` / `response.refusal.delta`.
  `response.completed` and `response.incomplete` (`max_output_tokens`, `content_filter`) end
  the response and carry the usage; `response.failed` and `error` end it with the server's
  error. A server that sends only the final object, or a plain JSON body, is read the same
  way; a body whose status is `cancelled`, `queued` or `in_progress` is an error. Unknown event and item types are ignored.
* The rest of this section describes Chat Completions.
* SSE is parsed by the existing bounded parser (line and event size limits, any chunking, any
  UTF-8 split). `data: [DONE]` ends the stream.
* Only choice 0 is read. `delta.content` (and a `refusal`, which the user should see) is
  reported as it arrives. `reasoning_content`/`reasoning` fields are never shown or replayed.
* **A tool call is reported only when the response says it is finished**
  (`finish_reason`, or `[DONE]`), in the order the calls started, with arguments parsed
  strictly. Chat Completions has no per-call end marker and a server may interleave parallel
  calls, so an earlier report could hand out a partial call. Nothing runs before the response
  completes in any case. An unparseable input is reported as an error and sent back as `{}`.
* Block indexes are dense, in arrival order (text block first); late text joins the first
  text block.
* Lenient reading of server deviations, each covered by a test: calls with a missing or
  reused `index` (a new `id` starts a new call); a missing `id` (one is made up, unique in
  the process, because ids must be unique within a turn); `finish_reason: "stop"` beside tool
  calls; no `finish_reason` before `[DONE]`, or no `[DONE]` after one; `arguments` as an
  object; a whole `message` instead of a `delta`, and a plain JSON body from a server that
  ignored `stream`.
* Limits: 8 MiB of tool input per call, 128 calls per response, 32 MiB for a non-streamed
  body.

### Stop reasons

| `finish_reason` | Foyer's | Effect |
| --- | --- | --- |
| `stop`, `eos`, `end_turn`, `stop_sequence` | `end_turn` (or `tool_use` if calls exist) | turn completes / continues |
| `tool_calls`, `function_call`, `tool_use` | `tool_use` (or `end_turn` if there is no call) | calls run after approval |
| `length`, `max_tokens` | `max_tokens` | budget exhausted; calls of that response are rejected as cut off |
| `content_filter`, `refusal` | `refusal` | failed |
| anything else | passed through | failed as unexpected |

### Usage

Foyer keeps `input` as the **uncached** prompt tokens for every provider. OpenAI's
`prompt_tokens` (Responses: `input_tokens`) includes cached ones, so `input = prompt_tokens − cached − cache_write`
(never negative), `cache_read = prompt_tokens_details.cached_tokens` (or DeepSeek's
`prompt_cache_hit_tokens`), `cache_write = prompt_tokens_details.cache_write_tokens`,
`output = completion_tokens` / `output_tokens` (reasoning tokens included, as billed). Responses reports the same two under `input_tokens_details` (`cached_tokens`, `cache_write_tokens`). A value the server did
not report stays unreported; it is never shown as zero.

`reasoning` (OpenAI: `completion_tokens_details.reasoning_tokens` /
`output_tokens_details.reasoning_tokens`) is a part of `output`, never added to it. Anthropic
bills thinking inside `output_tokens` and reports no separate count, so `reasoning` stays
unreported there and the visible part of the output is unknown, not equal to `output`. It is
written to the journal only when reported, so existing logs are unchanged and still decode.

`src/harness/accounting.rs` reads these back per provider. Anthropic's prompt is
`input + cache_read + cache_write`, exact only when both cache counts were reported (else a
lower bound). OpenAI's is the same sum, which restores `prompt_tokens`, and is exact whenever
`input` was reported. Estimates (`request.started` `estimate`, bytes / 3) steer which turns a
request carries and are only ever compared with reported counts, never mixed into them.

## Errors and retries

Statuses follow the SDK's classes (400/422/404 invalid request, 401 auth, 403/402
permission, 408 stalled, 409/5xx server, 429 rate limited, 529 overloaded). The body is read
in OpenAI's envelope (`{"error": {message, type, param, code}}`) and in the shapes compatible
servers use (`{"message"}`, `{"detail"}`, a bare string, plain text; never an HTML page). A
429 that is an exhausted quota (`insufficient_quota`) is a permission problem and is not
retried. A credential a server echoes in a message is removed.

Retries copy the SDK (`_should_retry`, `_calculate_retry_timeout`):

* at most 2 retries, and only before any output reached the loop (afterwards the failure is
  reported as partial and never repeated);
* `x-should-retry: true|false` decides first; otherwise 408, 409, 429, 5xx, connection
  failures and timeouts retry;
* `retry-after-ms`, then `retry-after` (seconds, fractions, or an HTTP date), is honored up
  to 120 s; a longer wait is reported, not slept through;
* otherwise `min(0.5 s · 2ⁿ, 8 s)`, shortened by a random 0–25 %.

Waiting respects the turn's budget and Stop.

## Endpoint and credential safety

* The endpoint is a base URL with its version path, as the SDKs take it
  (`https://api.openai.com/v1`); `/chat/completions` is appended (and removed if pasted).
* Userinfo, query, fragment, whitespace, non-ASCII, `.`/`..`/empty path segments and bad ports
  are refused outright, not interpreted (`http://127.0.0.1:80@evil.test` has the host
  `evil.test`).
* Keys travel only over `https`, or to a server on this computer (`localhost`, `127.0.0.1`,
  `[::1]`), which needs no key. Plain http to another host is possible only when
  `allow_plain_http` is set and no key is sent. Redirects are never followed. Environment
  proxies are used only for https.
* The key lives in the system credential store, under the **endpoint URL**, so each endpoint
  has its own. It is never in `agent.conf`, the history, a log or an error; `Debug` is
  redacted. Extra headers and organization/project ids are validated against header
  injection.

## In the app

Settings › Agents › **Provider** switches the family. For OpenAI & compatible, **Endpoint** and
**API** (Responses or Chat Completions; unset, it follows the endpoint) and **Model** (free
text, because a local server serves whatever was pulled) appear above the key and the effort. Each family remembers its own model and effort. `agent.conf` gains `provider`,
`base_url`, `api`, `openai.model`, `openai.effort` and `key_url` lines; existing files keep working
(`key_saved=1` still means the Anthropic key). Recorded turns name `openai` or
`openai-compatible` as their provider.

## Evaluation

The live evaluation can target this adapter (`--agent-eval --live` with the provider and API
chosen in the command's environment; see EVALUATION.md). It is blocked without a key and was not run.

## Not covered

Image and audio input; showing reasoning summaries; `previous_response_id` and stored
conversations (Foyer replays its own transcript); the Responses API's server-side tools
(web search, file search, code interpreter); `prompt_cache_key`; id normalization for servers with stricter tool-call id rules than OpenAI;
`n > 1`; per-model capability discovery (the model list is OpenAI's fixed list or the one id
the user typed).
