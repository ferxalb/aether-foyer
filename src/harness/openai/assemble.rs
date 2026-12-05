//! What the transport needs from the code that turns a response's `data:` payloads into
//! [`StreamEvent`]s, so one HTTP path serves both APIs (Chat Completions chunks and Responses
//! events).

use super::chunks;
use crate::harness::provider::{ProviderError, StreamEvent};

pub trait Assemble {
    /// One `data:` payload; returns what it reports. An `Err` ends the response.
    fn take(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError>;
    /// The connection ended: complete if the response had finished, else it was cut off.
    fn end_of_stream(&mut self) -> Result<Vec<StreamEvent>, ProviderError>;
    /// Whether anything was reported to the caller (text or a tool call).
    fn reported(&self) -> bool;
}

impl Assemble for chunks::Assembler {
    fn take(&mut self, data: &str) -> Result<Vec<StreamEvent>, ProviderError> {
        chunks::Assembler::take(self, data)
    }

    fn end_of_stream(&mut self) -> Result<Vec<StreamEvent>, ProviderError> {
        chunks::Assembler::end_of_stream(self)
    }

    fn reported(&self) -> bool {
        self.reported
    }
}
