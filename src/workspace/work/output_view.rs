//! Command output and the small formatters the step log and the inspector share: output lines
//! (stderr marked in the gutter), the saved-history truncation note, interruption wording,
//! sizes and durations.

use gpui_kit::{ParentElement as _, Styled as _, div, px};

use super::view::mono;
use crate::ui::theme::UiTheme;
use crate::work::Interruption;
use crate::work::Stream;
use crate::work::output::Line;
use crate::work::session::Step;

/// Output lines in mono. Standard error is marked in the gutter, not recolored: many tools
/// write progress there, so red text would overstate failures.
pub(super) fn output_block(lines: &[Line], theme: &UiTheme) -> gpui_kit::Div {
    let text = lines
        .iter()
        .map(|line| {
            if let Some(bytes) = line.elided {
                format!("… {} of output not kept …", format_bytes(bytes))
            } else if line.stream == Stream::Stderr {
                format!("│ {}", line.text)
            } else {
                format!("  {}", line.text)
            }
        })
        .collect::<Vec<_>>()
        .join("\n");
    mono(div(), theme)
        .py(theme.space(1.))
        .text_size(theme.text(13.))
        .text_color(theme.colors.foreground)
        .child(gpui_kit::base::SelectableText::new("command-output", text))
}

/// States that the saved history keeps only part of a long output (see `work::budget`).
pub(super) fn truncation_note(step: &Step, theme: &UiTheme) -> Option<gpui_kit::Div> {
    (step.elided_bytes > 0).then(|| {
        div()
            .ml(px(24.))
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(format!(
                "History keeps the first and last {} of this output; {} in between was not kept.",
                format_bytes(crate::work::budget::LOG_TAIL_BYTES),
                format_bytes(step.elided_bytes),
            ))
    })
}

/// Why a step was interrupted, and what that does and does not mean.
pub(super) fn interruption_text(reason: Interruption) -> &'static str {
    match reason {
        Interruption::Quit => {
            "Foyer quit while this was running. It stopped the command's processes but did not \
             see them end. It was not run again."
        }
        Interruption::Unobserved => {
            "Foyer stopped unexpectedly while this was running, so how it ended is unknown. \
             It was not run again, and its processes were not signalled."
        }
    }
}

/// "1.4 MB" style sizes for output counts.
pub(super) fn format_bytes(bytes: u64) -> String {
    match bytes {
        0..=1023 => format!("{bytes} bytes"),
        1024..=1_048_575 => format!("{:.0} KB", bytes as f64 / 1024.),
        _ => format!("{:.1} MB", bytes as f64 / 1_048_576.),
    }
}

pub(super) fn output_line(line: &Line, index: usize, theme: &UiTheme) -> gpui_kit::Div {
    if let Some(bytes) = line.elided {
        // Where the saved log leaves output out (see `work::budget`).
        return div()
            .min_h(px(17.))
            .pl(theme.space(3.))
            .italic()
            .child(format!("… {} of output not kept …", format_bytes(bytes)));
    }
    let stderr = line.stream == Stream::Stderr;
    div()
        .flex()
        .min_h(px(17.))
        .child(div().w(px(2.)).flex_none().bg(if stderr {
            theme.colors.destructive.opacity(0.7)
        } else {
            theme.colors.border
        }))
        .child(
            div()
                .pl(theme.space(3.))
                .min_w_0()
                .whitespace_nowrap()
                .overflow_hidden()
                .child(gpui_kit::base::SelectableText::new(
                    ("output-line", index),
                    if line.text.is_empty() {
                        " ".to_string()
                    } else {
                        line.text.clone()
                    },
                )),
        )
}

pub(super) fn format_duration(ms: u64) -> String {
    match ms {
        0..=999 => format!("{ms} ms"),
        1_000..=59_999 => format!("{:.1} s", ms as f64 / 1000.),
        _ => format!("{}m {:02}s", ms / 60_000, (ms % 60_000) / 1000),
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn durations_read_naturally() {
        assert_eq!(super::format_duration(12), "12 ms");
        assert_eq!(super::format_duration(4_210), "4.2 s");
        assert_eq!(super::format_duration(125_000), "2m 05s");
        assert_eq!(super::format_bytes(512 * 1024), "512 KB");
        assert_eq!(super::format_bytes(5 * 1_048_576 / 2), "2.5 MB");
    }
}
