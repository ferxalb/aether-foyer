use super::*;

impl Workspace {
    pub(in crate::workspace::root) fn compute_attention(
        &self,
        cx: &gpui_kit::App,
    ) -> Vec<Attention> {
        let mut out = Vec::new();
        for t in &self.terminals {
            let reason = match t.view.read(cx).exited() {
                Some(exit) if exit.code != 0 && !t.exit_seen => Some(Reason::Failed(exit.code)),
                Some(_) => None,
                None => self
                    .reported(t)
                    .filter(|o| o.activity == Activity::NeedsInput)
                    .map(|o| Reason::NeedsInput(o.detail.clone())),
            };
            if let Some(reason) = reason {
                out.push(Attention {
                    session: t.id,
                    project: t.project,
                    reason,
                });
            }
        }
        out
    }

    pub(in crate::workspace::root) fn project_attention(&self, project: usize) -> usize {
        self.attention
            .iter()
            .filter(|a| a.project == project)
            .count()
    }

    /// Keeps the attention list and its menu current. Called from render; it only touches the
    /// menu when the list actually changed.

    pub(in crate::workspace::root) fn sync_attention(&mut self, cx: &mut Context<Self>) {
        // A failed exit the user is looking at counts as seen.
        if self.settings.is_none() {
            for id in self
                .selected
                .map(|p| self.visible_sessions(p))
                .unwrap_or_default()
            {
                if let Some(t) = self.terminals.iter_mut().find(|t| t.id == id) {
                    t.exit_seen |= t.view.read(cx).exited().is_some();
                }
            }
        }
        let now = self.compute_attention(cx);
        if now == self.attention {
            return;
        }
        let weak = cx.entity().downgrade();
        let items: Vec<MenuItem> = now
            .iter()
            .filter_map(|a| {
                let t = self.terminals.iter().find(|t| t.id == a.session)?;
                let project = self
                    .project(a.project)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                let (what, icon) = match &a.reason {
                    Reason::NeedsInput(detail) => (
                        match detail {
                            Some(d) => format!("Needs input: {d}"),
                            None => "Needs input".into(),
                        },
                        HugeIcon::BellRing,
                    ),
                    Reason::Failed(code) => {
                        (format!("Exited with code {code}"), HugeIcon::SquareTerminal)
                    }
                };
                let (weak, id) = (weak.clone(), a.session);
                Some(
                    MenuItem::new(("attention", id), self.session_label(t, cx))
                        .icon(icon)
                        .description(format!("{project} · {what}"))
                        .on_click(move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                            weak.update(cx, |t, cx| t.focus_session(id, cx)).ok();
                        }),
                )
            })
            .collect();
        self.attention = now;
        self.attention_menu
            .update(cx, |m, cx| m.set_items(items, cx));
    }

    // ---- menus ---------------------------------------------------------
}
