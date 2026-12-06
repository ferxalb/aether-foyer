//! The OpenAI adapter, over HTTP with server-sent events, for OpenAI and for every server that
//! speaks its dialect (Ollama, LM Studio, vLLM, llama.cpp, OpenRouter, Azure's `/openai/v1`,
//! ...). Two APIs share one transport: the Responses API (`responses`, what OpenAI's newest
//! models are built for and the default for OpenAI itself) and Chat Completions (the default
//! for every other server). Behavior follows the official OpenAI SDK (request fields, streaming
//! events, usage, error classes, retry rules); where compatible servers deviate it reads
//! leniently and says so in the module that does.
//!
//! Layout, one responsibility each:
//! * [`config`]: endpoint rules, credentials, and the per-server [`config::Dialect`];
//! * `wire`, `request`, `chunks`: Chat Completions (transcript to messages, body and headers,
//!   the streamed response assembled into [`crate::harness::provider::StreamEvent`]s);
//! * `responses`: the same three for the Responses API; `assemble` is what the transport
//!   needs from either;
//! * `errors`, `retry`: error classes and the SDK's retry rules;
//! * `transport`: the blocking HTTP request, cancellation and the reader thread.
//!
//! Authentication is the documented `Authorization: Bearer` header with a key the user
//! provides (or none, for a server on this computer); Foyer never reads credentials of other
//! applications. Not part of this adapter: audio and images, `n > 1`, structured outputs and
//! server-side tools: Foyer sends plain function tools only.

mod assemble;
mod cache;
mod chunks;
pub mod config;
mod errors;
#[cfg_attr(not(test), allow(dead_code))] // Used by tests and the evaluation fixtures.
pub mod fixture;
pub mod request;
pub mod responses;
mod retry;
mod transport;
mod wire;

#[cfg(test)]
mod chunks_tests;
#[cfg(test)]
mod image_tests;
#[cfg(test)]
mod compaction_tests;
#[cfg(test)]
mod responses_tests;
#[cfg(test)]
mod tests;

#[cfg(test)]
pub use config::Dialect;
pub use config::{Api, OpenAiConfig};
pub use transport::OpenAi;
