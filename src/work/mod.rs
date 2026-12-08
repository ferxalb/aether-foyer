//! Work sessions: Foyer's application-owned unit of work, free of GPUI.
//!
//! A work session is identified by Foyer, not by a PTY, a process id or a provider's session
//! id. It holds an append-only log of versioned [`event::Event`]s; everything shown about a
//! session (step states, output, status) is a projection of that log (see [`session`]).
//!
//! Layers, each in its own module:
//! * [`event`]: the small, versioned event contract; [`codec`]: its JSON Lines encoding;
//! * [`ids`]: stable, random session and project identifiers;
//! * [`session`] and [`step`]: identity, metadata, steps; [`reduce`]: the validated reducer
//!   that applies events (live or replayed) to steps;
//! * [`budget`]: how much output the log keeps; [`output`]: bounded, line-oriented display
//!   projection (ANSI stripped);
//! * [`store`]: durable JSON Lines storage, restore and recovery;
//! * [`environment`]: where a command runs and with what authority (only the local machine);
//! * [`runtime`]: starts a command in an environment, streams its output, reports its real
//!   exit and cancels its whole process group ([`process_group`]);
//! * [`composer`]: tells shell commands apart from natural-language instructions.
//!
//! Model providers are deliberately absent: an instruction is recorded as an
//! `instruction.recorded` event with no provider, and is never executed.

pub mod blobs;
pub mod budget;
pub mod codec;
mod codec_turn;
pub mod composer;
pub mod environment;
pub mod event;
pub mod highlight;
pub mod ids;
pub mod image;
pub mod markdown;
pub mod output;
pub mod process_group;
pub mod reduce;
mod reduce_agent;
mod reduce_turn;
pub mod redact;
pub mod runtime;
pub mod sandbox;
pub mod session;
pub mod step;
pub mod synthetic;
pub mod synthetic_gallery;
pub mod store;
pub mod turn;
pub mod universal;
#[cfg(test)]
mod image_event_tests;
#[cfg(test)]
mod reduce_agent_tests;
#[cfg(test)]
mod turn_codec_tests;
pub mod turn_event;
#[cfg(test)]
mod turn_tests;
#[cfg(test)]
mod usage_tests;

pub use event::{Event, Interruption, Origin, Stream};
pub use session::{SessionStatus, WorkSession};

/// Milliseconds since the Unix epoch (wall clock, for display and the log).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
