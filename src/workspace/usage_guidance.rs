//! What the Claude Code section says when it has no data: which of the two ways of collecting
//! applies to this user (Foyer's own status line, or forwarding their custom one) and the one
//! thing they need to do. Detection reads settings files only; nothing is written.

use super::usage_cards::note_card;
use super::*;
use crate::usage::claude_settings::{self, Origin};

/// Where the user stands, decided from their settings.
#[derive(Clone, Debug, PartialEq)]
enum Setup {
    /// No status line of their own: Foyer adds its own.
    Plain,
    /// Organization-managed: never touched, so nothing can be collected.
    Managed,
    /// Their own command, not forwarded yet (needs consent).
    NeedsConsent(Origin),
    /// Their own command and consent given: new sessions are bridged.
    Forwarding(Origin),
    /// Their status line is not a shell command, so it cannot be forwarded.
    Unsupported(Origin),
}

fn classify(found: Option<(Origin, serde_json::Value)>, consent: bool) -> Setup {
    match found {
        None => Setup::Plain,
        Some((Origin::Managed, _)) => Setup::Managed,
        Some((origin, v)) if !claude_settings::bridgeable(origin, &v) => Setup::Unsupported(origin),
        Some((origin, _)) if consent => Setup::Forwarding(origin),
        Some((origin, _)) => Setup::NeedsConsent(origin),
    }
}

const NEW_SESSION: &str = "Start a new Claude Code session from Foyer and send a message; limits appear after its first reply. Sessions that were already open never report. Only subscription plans (Pro, Max) report limits.";

impl Workspace {
    pub(super) fn claude_empty(&self, theme: &UiTheme, cx: &mut Context<Self>) -> gpui_kit::Div {
        if !self.usage.claude {
            return self.setting_hint(
                "Not collecting. Turn on “Claude Code usage” in Settings › Agents; it applies to new Claude Code sessions.",
                theme,
                cx,
            );
        }
        let cwd = self
            .selected
            .and_then(|id| self.project(id))
            .and_then(|p| p.path.clone())
            .or_else(|| std::env::var_os("HOME").map(PathBuf::from))
            .unwrap_or_default();
        let found = claude_settings::find_status_line(
            &cwd,
            self.usage.user_dir.as_deref(),
            &self.usage.managed_dir,
        );
        match classify(found, self.usage.bridge) {
            Setup::Plain => note_card(format!("No limits reported yet. {NEW_SESSION}"), theme),
            Setup::Forwarding(origin) => note_card(
                format!(
                    "Forwarding is on: your status line from {} runs unchanged through Foyer. {NEW_SESSION}",
                    origin.label()
                ),
                theme,
            ),
            Setup::Managed => note_card(
                "Your organization sets the Claude Code status line. Foyer never changes managed settings, so usage cannot be collected here.",
                theme,
            ),
            Setup::Unsupported(origin) => note_card(
                format!(
                    "Your status line in {} is not a shell command, so Foyer cannot forward it and leaves it as it is.",
                    origin.label()
                ),
                theme,
            ),
            Setup::NeedsConsent(origin) => self.consent_card(origin, theme, cx),
        }
    }

    /// Explains the trade-off and offers the single switch that fixes it.
    fn consent_card(
        &self,
        origin: Origin,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        note_card(
            format!(
                "You have your own status line in {}, so Foyer keeps it and collects nothing. To see limits here, allow Foyer to forward it: for new Claude Code sessions, a small bridge records the usage data and passes Claude Code’s input to your command unchanged. Your command, its output and your settings files are not modified.",
                origin.label()
            ),
            theme,
        )
        .child(
            div().mt(px(10.)).flex().items_center().gap(px(10.)).child(
                Button::new("usage-allow-forwarding")
                    .size(ButtonSize::Sm)
                    .label("Forward my status line")
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.usage.bridge = true;
                        cx.notify();
                    })),
            ).child(
                div()
                    .text_size(theme.text(12.))
                    .text_color(theme.colors.muted_foreground)
                    .child("Applies to new sessions. You can turn it off in Settings › Agents."),
            ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn each_setup_gets_its_own_guidance() {
        let cmd = json!({"type": "command", "command": "x.sh"});
        assert_eq!(classify(None, false), Setup::Plain);
        assert_eq!(
            classify(Some((Origin::User, cmd.clone())), false),
            Setup::NeedsConsent(Origin::User)
        );
        assert_eq!(
            classify(Some((Origin::User, cmd.clone())), true),
            Setup::Forwarding(Origin::User)
        );
        assert_eq!(
            classify(Some((Origin::Managed, cmd.clone())), true),
            Setup::Managed
        );
        assert_eq!(
            classify(Some((Origin::Project, json!({"type": "static"}))), true),
            Setup::Unsupported(Origin::Project)
        );
    }
}
