//! The Anthropic Messages API adapter (raw HTTP with server-sent events; there is no official
//! Rust SDK). Authentication is the documented `x-api-key` header with a key the user
//! provides; Foyer never reads credentials of other applications.

mod assemble;
mod errors;
pub mod request;
pub mod sse;
mod transport;

pub mod fixture;
#[cfg(test)]
mod compaction_tests;
#[cfg(test)]
mod tests;

pub use request::{AnthropicConfig, ApiKey};
pub use transport::Anthropic;
