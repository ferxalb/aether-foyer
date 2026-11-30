//! The Usage view: provider sections with account quotas, then per-session context and cost.
//! Quotas, context snapshots and estimated costs are separate blocks and never added up.

use super::usage_cards::{bucket_label, caption, note_card, quota_card};
use super::*;
use gpui_kit::MouseButton;
use crate::usage::{self, Bucket, CLAUDE_STALE_MS, CODEX_STALE_MS, Quota, format, present};

impl Workspace {
    /// The Usage overlay: a scrim over the whole window and an inset panel (header, then the
    /// provider sections). Clicking the scrim, the close button or Esc leaves it.
    pub(super) fn render_usage(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::AnyElement {
        let theme = UiTheme::read(cx).clone();
        let now = agent::now_ms();
        let header = self.usage_header(&theme, window, cx);
        let page = div()
            .w_full()
            .px(px(24.))
            .py(px(22.))
            .flex()
            .flex_col()
            .gap(px(28.))
            .child(self.codex_section(&theme, now, cx))
            .child(self.claude_section(&theme, now, cx));
        let panel = div()
            .absolute()
            .top(px(44.))
            .left(px(40.))
            .right(px(40.))
            .bottom(px(40.))
            .flex()
            .flex_col()
            .rounded(px(16.))
            .border_1()
            .border_color(theme.colors.border)
            .bg(theme.colors.background)
            .text_color(theme.colors.foreground)
            .overflow_hidden()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(header)
            .child(
                div()
                    .id("usage-scroll")
                    .flex_1()
                    .overflow_y_scroll()
                    .child(page),
            );
        div()
            .id("usage-overlay")
            .absolute()
            .top_0()
            .left_0()
            .right_0()
            .bottom_0()
            .bg(gpui_kit::black().opacity(0.55))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| this.close_usage(window, cx)),
            )
            .child(panel)
            .into_any_element()
    }

    fn usage_header(
        &self,
        theme: &UiTheme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let busy = self.usage.store.codex_busy;
        let refresh = self.icon_button(
            "usage-refresh",
            HugeIcon::RefreshCw,
            if busy {
                "Refreshing Codex usage…"
            } else {
                "Refresh Codex usage"
            },
            |this, _, cx| this.refresh_codex(cx),
            window,
            cx,
        );
        let close = self.icon_button(
            "usage-close",
            HugeIcon::X,
            "Close Usage (Esc)",
            |this, window, cx| this.close_usage(window, cx),
            window,
            cx,
        );
        div()
            .flex_none()
            .h(px(46.))
            .px(px(20.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(theme.colors.border)
            .child(
                div()
                    .text_size(theme.text(14.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Usage"),
            )
            .child(div().flex_1())
            .child(
                div()
                    .p(px(2.))
                    .rounded(px(8.))
                    .bg(theme.colors.muted.opacity(0.6))
                    .child(
                        div()
                            .px(px(10.))
                            .py(px(3.))
                            .rounded(px(6.))
                            .bg(theme.colors.background)
                            .text_size(theme.text(13.))
                            .font_weight(FontWeight::MEDIUM)
                            .child("Limits"),
                    ),
            )
            .child(refresh.debug_selector(|| "usage-refresh".into()))
            .child(close.debug_selector(|| "usage-close".into()))
    }

    fn provider_header(
        &self,
        icon: HugeIcon,
        name: &'static str,
        meta: String,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        let tint = crate::icons::icon_color(icon, theme.mode, theme.colors.foreground);
        div()
            .flex()
            .items_center()
            .gap(px(8.))
            .child(hugeicon(icon).size(px(16.)).text_color(tint))
            .child(
                div()
                    .text_size(theme.text(14.))
                    .font_weight(FontWeight::MEDIUM)
                    .child(name),
            )
            .child(div().flex_1())
            .child(
                div()
                    .truncate()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child(meta),
            )
    }

    fn quota_cards(
        &self,
        quotas: &[Quota],
        observed_ms: u64,
        stale_ms: u64,
        now: u64,
        tint: gpui_kit::Rgba,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        let mut list = div().flex().flex_col().gap(px(8.));
        for quota in quotas {
            list = list.child(quota_card(
                &present::row(quota, observed_ms, now, stale_ms),
                tint,
                theme,
            ));
        }
        list
    }

    // ---- Codex -----------------------------------------------------------

    fn codex_section(&self, theme: &UiTheme, now: u64, cx: &mut Context<Self>) -> gpui_kit::Div {
        let store = &self.usage.store;
        let meta = match &store.codex {
            Some(c) => {
                let mut parts: Vec<String> = c.plan.iter().cloned().collect();
                parts.push(format!("Updated {}", format::age(c.at_ms, now)));
                parts.push(
                    c.version
                        .clone()
                        .map_or("Codex app-server".into(), |v| format!("{v} app-server")),
                );
                parts.join(" · ")
            }
            None => String::new(),
        };
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.provider_header(HugeIcon::Codex, "Codex", meta, theme));
        if let Some(codex) = &store.codex {
            section = section.child(self.codex_buckets(codex, now, theme));
        }
        section.children(self.codex_status(theme, cx))
    }

    fn codex_buckets(&self, codex: &usage::CodexUsage, now: u64, theme: &UiTheme) -> gpui_kit::Div {
        let named = codex.buckets.len() > 1;
        let mut list = div().flex().flex_col().gap(px(8.));
        for bucket in &codex.buckets {
            list = list.child(self.codex_bucket(bucket, named, codex.at_ms, now, theme));
        }
        if codex.buckets.is_empty() {
            list = list.child(note_card(
                "Codex reported no quota windows for this account.",
                theme,
            ));
        }
        match codex.reset_credits {
            Some(n) if n > 0 => list.child(caption(
                format!(
                    "{n} reset credit{} available",
                    if n == 1 { "" } else { "s" }
                ),
                theme,
            )),
            _ => list,
        }
    }

    fn codex_bucket(
        &self,
        b: &Bucket,
        named: bool,
        at: u64,
        now: u64,
        theme: &UiTheme,
    ) -> gpui_kit::Div {
        let mut out = div().flex().flex_col().gap(px(8.));
        if named {
            out = out.child(bucket_label(b.name.clone(), theme));
        }
        out = out.child(self.quota_cards(&b.quotas, at, CODEX_STALE_MS, now, codex_tint(theme), theme));
        for line in b
            .reached
            .iter()
            .map(|r| format!("Limit reached: {r}"))
            .chain(b.credits.clone())
        {
            out = out.child(caption(line, theme));
        }
        out
    }

    /// Setup, progress and error lines for Codex. Errors sit beside the last good snapshot.
    fn codex_status(&self, theme: &UiTheme, cx: &mut Context<Self>) -> Vec<gpui_kit::Div> {
        let store = &self.usage.store;
        let mut out = Vec::new();
        if !self.usage.codex {
            out.push(self.setting_hint(
                "Codex usage is off. Turn it on in Settings › Agents to read account limits from the installed Codex.",
                theme,
                cx,
            ));
        } else if store.codex_busy {
            out.push(note_card("Reading limits from Codex…", theme));
        } else if let Some((error, at)) = &store.codex_error {
            let shown = if store.codex.is_some() {
                "showing the last known values"
            } else {
                "no data yet"
            };
            out.push(note_card(
                format!(
                    "{error} ({shown}; tried {})",
                    format::age(*at, agent::now_ms())
                ),
                theme,
            ));
        } else if store.codex.is_none() {
            out.push(note_card(
                "Not read yet. Use refresh to ask Codex for your account limits.",
                theme,
            ));
        }
        out
    }

    // ---- Claude Code -------------------------------------------------------

    fn claude_section(&self, theme: &UiTheme, now: u64, cx: &mut Context<Self>) -> gpui_kit::Div {
        let store = &self.usage.store;
        let meta = store.claude_account.as_ref().map_or(String::new(), |a| {
            format!(
                "Updated {} · Claude Code status line",
                format::age(a.at_ms, now)
            )
        });
        let mut section = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(self.provider_header(HugeIcon::Claude, "Claude Code", meta, theme));
        match &store.claude_account {
            Some(a) => {
                section =
                    section.child(self.quota_cards(
                    &a.quotas,
                    a.at_ms,
                    CLAUDE_STALE_MS,
                    now,
                    claude_tint(),
                    theme,
                ))
            }
            None => section = section.child(self.claude_empty(theme, cx)),
        }
        section.child(self.claude_sessions(theme, now, cx))
    }

    fn claude_empty(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        if self.usage.claude {
            note_card(
                "No limits reported yet. Claude Code reports them after its first reply in a session started from Foyer. Only subscription plans report limits, and a status line of your own (user, project or organization) is kept, so nothing is collected from sessions that use one.",
                theme,
            )
        } else {
            self.setting_hint(
                "Not collecting. Turn on “Claude Code usage” in Settings › Agents; it applies to new Claude Code sessions.",
                theme,
                cx,
            )
        }
    }

    fn setting_hint(
        &self,
        text: &'static str,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        note_card(text, theme).child(
            div().mt(px(8.)).child(
                Button::new(text)
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Open Agent settings")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.usage.open = false;
                        this.settings = Some(Section::Agents);
                        cx.notify();
                    })),
            ),
        )
    }

    /// One row per tracked session: context snapshot and Claude Code's own cost estimate.
    fn claude_sessions(&self, theme: &UiTheme, now: u64, cx: &mut Context<Self>) -> gpui_kit::Div {
        let mut rows: Vec<gpui_kit::Div> = Vec::new();
        for (launch, s) in self.usage.store.sessions().take(6) {
            let name = self
                .terminals
                .iter()
                .find(|t| t.launch_id.as_deref() == Some(launch))
                .map_or("Closed session".into(), |t| self.session_label(t, cx));
            rows.push(session_row(name, s, now, theme));
        }
        if rows.is_empty() {
            return div();
        }
        let mut block = div()
            .flex()
            .flex_col()
            .mt(px(8.))
            .child(bucket_label("Sessions", theme));
        for row in rows {
            block = block.child(row);
        }
        block.child(caption(
            "Context is the window at each session’s last report, not tokens used. Costs are Claude Code’s estimates and are never added together.",
            theme,
        ))
    }
}

fn session_row(
    name: SharedString,
    s: &usage::ClaudeSession,
    now: u64,
    theme: &UiTheme,
) -> gpui_kit::Div {
    let model = [s.model.clone(), s.effort.clone()]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · ");
    let context = s.context.as_ref().and_then(|c| {
        let used = c.used_percent.map(|p| format!("{}%", p.round() as u64))?;
        Some(match c.window_size {
            Some(w) => format!("{used} of {}", format::tokens(w)),
            None => used,
        })
    });
    let cell = |text: String, w: f32| {
        div()
            .w(px(w))
            .flex_none()
            .truncate()
            .text_size(theme.text(12.))
            .text_color(theme.colors.muted_foreground)
            .child(text)
    };
    div()
        .flex()
        .items_center()
        .gap(px(12.))
        .py(px(8.))
        .border_b_1()
        .border_color(theme.colors.border)
        .child(
            div()
                .flex_1()
                .min_w_0()
                .child(div().truncate().text_size(theme.text(13.)).child(name))
                .child(
                    div()
                        .truncate()
                        .text_size(theme.text(11.))
                        .text_color(theme.colors.muted_foreground)
                        .child(model),
                ),
        )
        .child(cell(
            context.map_or("Context —".into(), |c| format!("Context {c}")),
            150.,
        ))
        .child(cell(
            s.cost.as_ref().map_or("Est. —".into(), |c| {
                format!("Est. {}", format::usd(c.usd))
            }),
            84.,
        ))
        .child(cell(format::age(s.at_ms, now), 70.))
}

/// Bar fills: neutral for Codex, Claude's brand color (as a tint over the panel) for Claude Code.
fn codex_tint(theme: &UiTheme) -> gpui_kit::Rgba {
    theme.colors.foreground.opacity(0.3)
}

fn claude_tint() -> gpui_kit::Rgba {
    gpui_kit::rgb(0xd97757).opacity(0.3)
}
