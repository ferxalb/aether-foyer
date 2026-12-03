//! What `perf_tests` reads besides time. The baseline copy of this file returns `None`.

use gpui_kit::VisualTestContext;

/// Timeline rows materialized (rendered) since the last call, when the build counts them.
pub(super) fn rows(_cx: &mut VisualTestContext) -> Option<u64> {
    None
}
