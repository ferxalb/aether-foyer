//! The Responses API (`POST /responses`): OpenAI's current API, and the one its newest models
//! are built for. Foyer's canonical transcript is translated at this edge (`wire`), the request
//! is built by `request`, and the event stream is assembled by `events`. HTTP, retries and
//! cancellation are shared with Chat Completions (`super::transport`).
//!
//! What it adds over Chat Completions: reasoning models keep their reasoning across tool
//! calls even with `store: false` (the provider stores nothing; the reasoning comes back
//! encrypted and is replayed), and each output item announces its own end.

pub mod events;
pub mod request;
mod summary;
pub mod wire;

#[cfg(test)]
mod events_tests;
