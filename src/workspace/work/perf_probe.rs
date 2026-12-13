//! What `perf_tests` reads besides time. The baseline copy of this file returns `None`.

use gpui_kit::VisualTestContext;

use super::frame_stats::{self, Counter};

/// Timeline rows materialized (rendered) since the last call, when the build counts them.
pub(super) fn rows(_cx: &mut VisualTestContext) -> Option<u64> {
    frame_stats::force_on();
    Some(frame_stats::take(Counter::RowsRendered))
}
