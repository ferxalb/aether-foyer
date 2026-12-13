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
                    work_session: None,
                    project: t.project,
                    reason,
                });
            }
        }
        for (project, work_session, title, detail) in self.work.read(cx).pending_approvals() {
            out.push(Attention {
                session: 0,
                work_session: Some(work_session),
                project,
                reason: Reason::NeedsApproval { title, detail },
            });
        }
        out
    }

    pub(in crate::workspace::root) fn focus_work_session(
        &mut self,
        project: usize,
        session: crate::work::ids::SessionId,
        cx: &mut Context<Self>,
    ) {
        self.settings = None;
        self.usage.open = false;
        self.selected = Some(project);
        self.work.update(cx, |work, cx| {
            work.show_terminals(project, false);
            work.select(project, session, cx);
        });
        self.focus_terminal = true;
        cx.notify();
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
                let project = self
                    .project(a.project)
                    .map(|p| p.name.clone())
                    .unwrap_or_default();
                if let Some(sid) = a.work_session {
                    let Reason::NeedsApproval { title, detail } = &a.reason else {
                        return None;
                    };
                    let (weak, project_id) = (weak.clone(), a.project);
                    return Some(
                        MenuItem::new(("attention-work", sid.0 as usize), title.clone())
                            .icon(HugeIcon::BellRing)
                            .description(format!("{project} · Approval needed: {detail}"))
                            .on_click(move |_: &_, _: &mut Window, cx: &mut gpui_kit::App| {
                                weak.update(cx, |t, cx| t.focus_work_session(project_id, sid, cx))
                                    .ok();
                            }),
                    );
                }
                let t = self.terminals.iter().find(|t| t.id == a.session)?;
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
                    Reason::NeedsApproval { .. } => return None,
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
