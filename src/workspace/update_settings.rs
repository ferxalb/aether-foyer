//! Settings › About: the updater. One row says where updating stands and offers the single
//! next action; two switches and an optional restore row follow.

use super::update_state::Status;
use super::*;

type Row<'a> = &'a dyn Fn(SharedString, SharedString, gpui_kit::AnyElement) -> gpui_kit::Div;

const CHECK_NOTE: &str = "Foyer asks GitHub for the latest release information, sending nothing about you or your projects. \
Updates are downloaded only when you choose, verified against a key built into Foyer, and used the next time you open it. \
Running sessions are never interrupted.";

impl Workspace {
    pub(in crate::workspace::root) fn update_settings(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        if !self.updates.enabled() {
            return div();
        }
        let mut page = div().child(self.update_status_row(row, cx));
        page = page
            .child(row(
                "Check for updates at startup".into(),
                "Looks for a newer version when Foyer opens. Nothing is installed without your click.".into(),
                Switch::new("update-auto")
                    .aria_label("Check for updates at startup")
                    .checked(self.updates.auto)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.updates.auto = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ))
            .child(row(
                "Include release candidates".into(),
                "Offers preview versions (-rc) before they are released. A stable release always replaces its candidates.".into(),
                Switch::new("update-rc")
                    .aria_label("Include release candidates")
                    .checked(self.updates.rc)
                    .on_change(cx.listener(|this, value: &bool, _, cx| {
                        this.updates.rc = *value;
                        cx.notify();
                    }))
                    .into_any_element(),
            ));
        if let Some(previous) = self.updates.previous {
            page = page.child(row(
                "Previous version".into(),
                format!("Foyer {previous} is kept after an update. Restoring applies the next time you open Foyer.").into(),
                Button::new("update-restore")
                    .variant(ButtonVariant::Outline)
                    .size(ButtonSize::Sm)
                    .label("Restore")
                    .disabled(self.updates.busy())
                    .on_click(cx.listener(|this, _, _, cx| this.restore_previous_version(cx)))
                    .into_any_element(),
            ));
        }
        page
    }

    fn update_status_row(&mut self, row: Row, cx: &mut Context<Self>) -> gpui_kit::Div {
        let (text, action) = match self.updates.status.clone() {
            Status::Idle | Status::UpToDate | Status::Skipped(_) | Status::Failed(_) | Status::Unsupported(_) => {
                (self.idle_text(), self.update_button("update-check", "Check for updates", false, cx, |t, cx| t.start_update_check(true, cx)))
            }
            Status::Checking => ("Checking for updates…".to_string(), self.update_button("update-check", "Checking…", true, cx, |_, _| {})),
            Status::Available(release) => {
                let mut text = format!("Foyer {} is available.", release.version);
                if !release.notes.trim().is_empty() {
                    text.push(' ');
                    text.push_str(&release.notes.chars().take(400).collect::<String>());
                }
                (text, self.update_button("update-install", "Download and install", false, cx, |t, cx| t.start_update_install(cx)))
            }
            Status::Downloading { received, total } => {
                let text = match total {
                    Some(total) if total > 0 => format!("Downloading… {}%", received * 100 / total),
                    _ => format!("Downloading… {:.1} MB", received as f64 / 1_048_576.0),
                };
                (text, self.update_button("update-cancel", "Cancel", false, cx, |t, cx| t.cancel_update(cx)))
            }
            Status::Installing => ("Verifying and installing…".to_string(), self.update_button("update-install", "Installing…", true, cx, |_, _| {})),
            Status::Ready(version) => (
                format!("Foyer {version} is installed. Quit and reopen Foyer to use it; your running sessions were not touched."),
                self.update_button("update-check", "Check for updates", true, cx, |_, _| {}),
            ),
        };
        row("Updates".into(), format!("{text} {CHECK_NOTE}").into(), action)
    }

    fn idle_text(&self) -> String {
        match &self.updates.status {
            Status::UpToDate => format!("Foyer {} is up to date.", self.updates.current),
            Status::Skipped(v) => format!("Foyer {v} is a release candidate; turn on release candidates to install it."),
            Status::Failed(reason) | Status::Unsupported(reason) => reason.clone(),
            _ => format!("Foyer {} is installed.", self.updates.current),
        }
    }

    fn update_button(
        &self,
        id: &'static str,
        label: &'static str,
        disabled: bool,
        cx: &mut Context<Self>,
        on_click: impl Fn(&mut Workspace, &mut Context<Workspace>) + 'static,
    ) -> gpui_kit::AnyElement {
        let primary = id == "update-install";
        div()
            .debug_selector(move || id.into())
            .child(
                Button::new(id)
                    .variant(if primary { ButtonVariant::Default } else { ButtonVariant::Outline })
                    .size(ButtonSize::Sm)
                    .label(label)
                    .disabled(disabled)
                    .on_click(cx.listener(move |this, _, _, cx| on_click(this, cx))),
            )
            .into_any_element()
    }
}
