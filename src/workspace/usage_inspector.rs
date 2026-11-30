//! The Claude Code part of the session inspector: hook activity (if tracked) and the
//! session-scoped metrics from the status line (if collected). Each says where it came from.

use super::term_project_view::{
    claude_report_facts, inspector_note, inspector_row, inspector_section,
};
use super::*;
use crate::usage::{LaunchMode, StatusMode, format};

impl Workspace {
    pub(in crate::workspace::root) fn claude_inspector_facts(
        &self,
        session: &TermSession,
        report: Option<&agent::Observed>,
        exited: bool,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        let mode = session
            .launch_id
            .as_deref()
            .and_then(|l| self.usage.store.mode(l));
        let hooks = match (report, session.launch_id.is_some(), mode) {
            (Some(report), ..) => claude_report_facts(report, exited, theme),
            (None, true, Some(LaunchMode { hooks: false, .. })) => div(),
            (None, true, _) => div()
                .child(inspector_section("Reported by Claude Code", theme))
                .child(inspector_note("Tracking is on. Nothing has been reported yet.", theme)),
            (None, false, _) => div()
                .child(inspector_section("Reported by Claude Code", theme))
                .child(inspector_note(
                    "Not tracked. Turn on “Track Claude Code sessions” or “Claude Code usage” in Settings › Agents; it applies to new sessions.",
                    theme,
                )),
        };
        hooks.child(self.claude_usage_facts(session, mode, exited, theme))
    }

    fn claude_usage_facts(
        &self,
        session: &TermSession,
        mode: Option<LaunchMode>,
        exited: bool,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        let status = mode.map(|m| m.status);
        let snapshot = session
            .launch_id
            .as_deref()
            .and_then(|l| self.usage.store.session(l));
        let (Some(s), Some(StatusMode::Active | StatusMode::Bridged(_))) = (snapshot, status) else {
            return match status {
                Some(StatusMode::Kept(origin)) => div()
                    .child(inspector_section("Usage", theme))
                    .child(inspector_note(
                        match origin {
                            crate::usage::claude_settings::Origin::Managed => {
                                "Your organization’s status line was kept, so no usage is reported."
                            }
                            _ => "Your own status line was kept, so no usage is reported.",
                        },
                        theme,
                    )),
                Some(StatusMode::Active | StatusMode::Bridged(_)) => {
                    div()
                        .child(inspector_section("Usage", theme))
                        .child(inspector_note(
                            "Waiting for Claude Code’s first status update.",
                            theme,
                        ))
                }
                _ => div(),
            };
        };
        let ctx = s.context.as_ref();
        let context = ctx.and_then(|c| {
            let used = c.used_percent.map(|p| format!("{}%", p.round() as u64))?;
            Some(match c.window_size {
                Some(w) => format!("{used} of {}", format::tokens(w)),
                None => used,
            })
        });
        div()
            .child(inspector_section(if exited { "Usage · last report" } else { "Usage" }, theme))
            .when_some(s.model.clone(), |el, m| el.child(inspector_row("Model", m, theme)))
            .when_some(s.effort.clone(), |el, e| el.child(inspector_row("Effort", e, theme)))
            .child(inspector_row("Context", context.unwrap_or_else(|| "Not reported".into()), theme))
            .when_some(ctx.and_then(|c| c.snapshot_tokens), |el, t| {
                el.child(inspector_row("Context tokens", format::tokens(t), theme))
            })
            .child(inspector_row(
                "Est. cost",
                s.cost.as_ref().map_or("Not reported".into(), |c| format::usd(c.usd)),
                theme,
            ))
            .child(inspector_row("Reported", format::age(s.at_ms, agent::now_ms()), theme))
            .child(inspector_note(
                "From Claude Code’s status line. Context is a snapshot at the last report, not tokens used. Cost is Claude Code’s estimate.",
                theme,
            ))
    }
}
