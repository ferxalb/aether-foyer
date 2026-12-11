//! Agent cancellation and periodic updates for elapsed time.

use std::time::Duration;

use gpui_kit::Context;

use super::WorkSurface;

impl WorkSurface {
    /// Stops the active agent in the visible session.
    pub(super) fn cancel_latest(&mut self, cx: &mut Context<Self>) {
        let Some(project) = self.context.as_ref().map(|c| c.id) else {
            return;
        };
        let Some(session) = self.current(project) else {
            return;
        };
        let id = session.id;
        self.stop_turn(id, cx);
    }

    pub(super) fn ensure_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let keep = this.update(cx, |this, cx| {
                    cx.notify();
                    let keep = !this.agents.active.is_empty();
                    if !keep {
                        this.ticker = None;
                    }
                    keep
                });
                if !matches!(keep, Ok(true)) {
                    break;
                }
            }
        }));
    }
}
