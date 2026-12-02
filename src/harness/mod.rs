//! The agent harness (milestone 003): providers, context, tools, policy and the turn loop.
//! Nothing here depends on GPUI; the workspace drives it from a background thread and the
//! evaluation runner drives it directly.

pub mod anthropic;
pub mod provider;
pub mod tools;
