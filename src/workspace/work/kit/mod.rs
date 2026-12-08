//! ADE components of the work surface, composed from `crate::ui` and the theme tokens: Markdown
//! blocks, code blocks and diffs. `src/ui` stays the generated gpuicn set; these are the
//! work-surface pieces built on it (see docs/ade/UI-ARCHITECTURE.md).

pub(super) mod activity_group;
pub(super) mod code_block;
pub(super) mod diff_view;
pub(super) mod markdown_view;
pub(super) mod motion;
pub(super) mod selectable_rich_text;
