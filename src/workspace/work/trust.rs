//! Trust belongs to one open workspace and project folder. It never comes from
//! repository content, restored history, or the global Auto preference.
use std::{collections::HashMap, path::PathBuf};

use gpui_kit::{Context, InteractiveElement as _, ParentElement as _, Styled as _, div};

use super::{ProjectContext, WorkSurface};
use crate::ui::{
    button::{Button, ButtonSize, ButtonVariant},
    theme::UiTheme,
};

#[derive(Default)]
pub(super) struct Trust {
    granted: HashMap<usize, PathBuf>,
    pub(super) reviewing: bool,
}

impl Trust {
    pub(super) fn allows(&self, context: &ProjectContext) -> bool {
        context
            .folder
            .as_ref()
            .is_some_and(|folder| self.granted.get(&context.id) == Some(folder))
    }

    pub(super) fn retain(&mut self, projects: &[super::KnownProject]) {
        self.granted.retain(|id, path| {
            projects
                .iter()
                .any(|p| p.id == *id && p.path.as_ref() == Some(path))
        });
    }
}

impl WorkSurface {
    pub(super) fn trust_control(
        &self,
        context: &ProjectContext,
        cx: &mut Context<Self>,
    ) -> gpui_kit::Div {
        let trusted = self.trust.allows(context);
        let current = context.clone();
        div().debug_selector(|| "work-trust".into()).child(
            Button::new("work-trust-toggle")
                .variant(ButtonVariant::Ghost)
                .size(ButtonSize::Xs)
                .label(if trusted {
                    "Revoke trust"
                } else {
                    "Restricted · Ask"
                })
                .aria_label(if trusted {
                    "Revoke project trust"
                } else {
                    "Review project trust"
                })
                .on_click(cx.listener(move |this, _, _, cx| {
                    if this.context.as_ref() != Some(&current) {
                        return;
                    }
                    if this.trust.allows(&current) {
                        this.trust.granted.remove(&current.id);
                        this.trust.reviewing = false;
                    } else {
                        this.trust.reviewing = !this.trust.reviewing;
                    }
                    cx.notify();
                })),
        )
    }

    pub(super) fn trust_review(
        &self,
        context: &ProjectContext,
        theme: &UiTheme,
        cx: &mut Context<Self>,
    ) -> Option<gpui_kit::Div> {
        if !self.trust.reviewing {
            return None;
        }
        let folder = context.folder.clone()?;
        let current = context.clone();
        let mode = if crate::harness::auto::enabled() {
            "Auto is on. Edits and commands may run without asking."
        } else {
            "Ask is on. You can enable Auto after trusting."
        };
        Some(div().flex().flex_col().gap(theme.space(1.)).text_size(theme.text(12.))
            .child(format!("Trust {} for this window?", folder.display()))
            .child(format!("New agent turns can load AGENTS.md and CLAUDE.md and inspect Git. {mode} Terminals use separate permissions."))
            .child(div().flex().items_center().gap(theme.space(2.))
                .child(Button::new("work-trust-cancel").size(ButtonSize::Xs).variant(ButtonVariant::Ghost)
                    .label("Stay restricted").on_click(cx.listener(|this, _, _, cx| {
                        this.trust.reviewing = false;
                        cx.notify();
                    })))
                .child(div().debug_selector(|| "work-trust-confirm".into()).child(
                    Button::new("work-trust-grant").size(ButtonSize::Xs).label("Trust project")
                    .on_click(cx.listener(move |this, _, _, cx| {
                        if this.trust.reviewing && this.context.as_ref() == Some(&current) {
                            this.trust.granted.insert(current.id, folder.clone());
                            this.trust.reviewing = false;
                            cx.notify();
                        }
                    }))
                ))))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trust_never_follows_another_project_or_a_changed_folder() {
        let mut trust = Trust::default();
        let mut context = ProjectContext {
            id: 1,
            name: "one".into(),
            folder: Some("first".into()),
            shell: "sh".into(),
        };
        trust.granted.insert(1, "first".into());
        assert!(trust.allows(&context));
        context.id = 2;
        assert!(!trust.allows(&context));
        context.id = 1;
        context.folder = Some("second".into());
        assert!(!trust.allows(&context));
        trust.retain(&[]);
        context.folder = Some("first".into());
        assert!(!trust.allows(&context));
    }
}
