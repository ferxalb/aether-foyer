//! Recording agents in the turn that started them. Only the turn's own loop owns the journal,
//! so agents (which run on their own threads) are recorded from there: after each batch of
//! tool calls, after an agent tool ran, and when the turn winds down.

use super::Scope;
use crate::harness::journal::Recorder;

/// Records every agent start and end not yet recorded. A no-op for any agent but the turn's own.
pub(crate) fn sync(scope: &Scope, rec: &mut Recorder) -> Result<(), String> {
    if !scope.is_root() {
        return Ok(());
    }
    for event in scope.tree.unjournaled(rec.step()) {
        rec.turn_event(event)?;
    }
    Ok(())
}
