use super::*;

impl Workspace {
    /// Re-reads the hook logs of tracked sessions, every project at once, whatever is on screen.
    /// Only logs whose size or time changed are read (see `agent::refresh_tracked`).
    pub(in crate::workspace::root) fn refresh_sessions(&mut self, cx: &mut Context<Self>) {
        self.poll_usage(cx);
        let Some(base) = self.data_dir() else { return };
        let ids: Vec<&str> = self
            .terminals
            .iter()
            .filter_map(|t| t.launch_id.as_deref())
            .collect();
        if ids.is_empty() {
            if !self.observed.is_empty() {
                self.observed.clear();
                self.stamps.clear();
                cx.notify();
            }
            return;
        }
        let loaded = agent::refresh_tracked(&base, &ids, &self.observed, &mut self.stamps);
        if loaded != self.observed {
            self.observed = loaded;
            cx.notify();
        }
    }

    pub(in crate::workspace::root) fn tracked_running(&self, cx: &gpui_kit::App) -> bool {
        self.terminals
            .iter()
            .any(|t| t.launch_id.is_some() && t.view.read(cx).exited().is_none())
    }

    /// Quick while an agent is doing something or has said nothing yet, slow once all are idle.

    pub(in crate::workspace::root) fn poll_interval(&self, cx: &gpui_kit::App) -> Duration {
        let busy = self.terminals.iter().any(|t| {
            t.launch_id.is_some()
                && t.view.read(cx).exited().is_none()
                && self
                    .reported(t)
                    .is_none_or(|o| !matches!(o.activity, Activity::Idle | Activity::Ended))
        });
        Duration::from_millis(if busy { 1500 } else { 5000 })
    }

    /// Polls hook logs while any tracked session is running, in any project and even with
    /// Settings open, so attention is never missed. With none running there is no timer at all.

    pub(in crate::workspace::root) fn ensure_polling(&mut self, cx: &mut Context<Self>) {
        if self.poll_task.is_some() || !self.tracked_running(cx) {
            return;
        }
        self.poll_task = Some(cx.spawn(async move |this, cx| {
            loop {
                let wait = this
                    .update(cx, |t, cx| t.poll_interval(cx))
                    .unwrap_or(Duration::from_secs(5));
                cx.background_executor().timer(wait).await;
                let keep = this
                    .update(cx, |t, cx| {
                        t.refresh_sessions(cx);
                        let keep = t.tracked_running(cx);
                        if !keep {
                            t.poll_task = None;
                        }
                        keep
                    })
                    .unwrap_or(false);
                if !keep {
                    break;
                }
            }
        }));
    }

    // ---- attention -----------------------------------------------------
}
