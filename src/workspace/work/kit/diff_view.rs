//! A unified diff as a native surface: old and new line numbers from the hunk headers, a sign
//! column, and added or removed lines tinted. It draws the exact preview text an approval binds
//! to; it never re-derives or reformats the change.

use gpui_kit::{IntoElement as _, ParentElement as _, Styled as _, div, px};

use super::super::view::mono;
use crate::ui::theme::UiTheme;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Header,
    Hunk,
    Added,
    Removed,
    Context,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DiffLine<'a> {
    pub kind: Kind,
    pub old: Option<u32>,
    pub new: Option<u32>,
    pub text: &'a str,
}

/// Classifies and numbers each line of a unified diff.
pub fn lines(diff: &str) -> Vec<DiffLine<'_>> {
    let (mut old, mut new) = (0u32, 0u32);
    diff.lines()
        .map(|text| {
            let kind = if text.starts_with("+++") || text.starts_with("---") {
                Kind::Header
            } else if text.starts_with("@@") {
                if let Some((o, n)) = hunk_starts(text) {
                    (old, new) = (o, n);
                }
                Kind::Hunk
            } else if text.starts_with('+') {
                Kind::Added
            } else if text.starts_with('-') {
                Kind::Removed
            } else {
                Kind::Context
            };
            let (o, n) = match kind {
                Kind::Added => (None, Some(new)),
                Kind::Removed => (Some(old), None),
                Kind::Context => (Some(old), Some(new)),
                _ => (None, None),
            };
            match kind {
                Kind::Added => new += 1,
                Kind::Removed => old += 1,
                Kind::Context => (old, new) = (old + 1, new + 1),
                _ => {}
            }
            DiffLine { kind, old: o, new: n, text }
        })
        .collect()
}

/// `@@ -12,3 +12,4 @@` -> (12, 12).
fn hunk_starts(line: &str) -> Option<(u32, u32)> {
    let mut parts = line.split_whitespace().skip(1);
    let num = |p: &str| p[1..].split(',').next()?.parse().ok();
    Some((num(parts.next()?)?, num(parts.next()?)?))
}

/// At most `limit` lines of `diff`, plus a note naming how many more there are.
pub(in super::super) fn diff_view(diff: &str, limit: usize, theme: &UiTheme) -> gpui_kit::Div {
    let all = lines(diff);
    let c = &theme.colors;
    let number = |n: Option<u32>| {
        div()
            .w(px(32.))
            .flex_none()
            .text_right()
            .pr(theme.space(1.))
            .text_color(c.muted_foreground)
            .child(n.map(|n| n.to_string()).unwrap_or_default())
    };
    let mut body = mono(div(), theme).flex().flex_col().text_size(theme.text(12.)).line_height(theme.text(18.));
    for line in all.iter().take(limit) {
        let (tint, color) = match line.kind {
            Kind::Added => (Some(c.success.opacity(0.12)), c.foreground),
            Kind::Removed => (Some(c.destructive.opacity(0.12)), c.foreground),
            Kind::Header | Kind::Hunk => (None, c.muted_foreground),
            Kind::Context => (None, c.foreground),
        };
        let mut row = div().flex().text_color(color);
        if let Some(tint) = tint {
            row = row.bg(tint);
        }
        body = body.child(
            row.child(number(line.old))
                .child(number(line.new))
                .child(
                    div()
                        .pl(theme.space(2.))
                        .min_w_0()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .child(if line.text.is_empty() { " ".to_string() } else { line.text.to_string() }),
                ),
        );
    }
    let more = (all.len() > limit).then(|| {
        div()
            .pt(theme.space(1.))
            .text_size(theme.text(12.))
            .text_color(c.muted_foreground)
            .child(format!("{} more lines: Inspect shows the whole change.", all.len() - limit))
    });
    div().flex().flex_col().child(body.into_any_element()).children(more)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_follow_the_hunk_headers() {
        let diff = "--- a/lib/math.sh\n+++ b/lib/math.sh\n@@ -3,2 +3,2 @@\n add() {\n-  echo $(( $1 - $2 ))\n+  echo $(( $1 + $2 ))\n";
        let got: Vec<_> = lines(diff).iter().map(|l| (l.kind, l.old, l.new)).collect();
        assert_eq!(
            got,
            vec![
                (Kind::Header, None, None),
                (Kind::Header, None, None),
                (Kind::Hunk, None, None),
                (Kind::Context, Some(3), Some(3)),
                (Kind::Removed, Some(4), None),
                (Kind::Added, None, Some(4)),
            ]
        );
    }
}
