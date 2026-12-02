//! Work sessions: Foyer's application-owned unit of work, free of GPUI.
//!
//! A work session is identified by Foyer, not by a PTY, a process id or a provider's session
//! id. It holds an append-only log of versioned [`event::Event`]s; everything shown about a
//! session (step states, output, status) is a projection of that log (see [`session`]).
//!
//! Layers, each in its own module:
//! * [`event`]: the small, versioned event contract and its JSON encoding;
//! * [`session`]: identity, metadata and the reducer that applies events to steps;
//! * [`output`]: bounded, line-oriented output projection (ANSI stripped);
//! * [`environment`]: where a command runs and with what authority (only the local machine);
//! * [`runtime`]: starts a command in an environment, streams its output, reports its real
//!   exit and cancels its whole process group;
//! * [`composer`]: tells shell commands apart from natural-language instructions.
//!
//! Model providers are deliberately absent: an instruction is recorded as an
//! `instruction.recorded` event with no provider, and is never executed.

pub mod composer;
pub mod environment;
pub mod event;
pub mod output;
pub mod runtime;
pub mod session;

pub use event::{Event, Origin, Stream};
pub use session::{SessionStatus, StepKind, StepState, WorkSession};

/// Milliseconds since the Unix epoch (wall clock, for display and the log).
pub fn now_ms() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_millis() as u64)
        .unwrap_or(0)
}
