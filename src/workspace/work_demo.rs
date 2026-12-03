//! Fixtures for `AETHER_DEMO=agent|agentapproval`: an agent turn answered by the scripted
//! provider in a disposable copy of the evaluation fixture project. No model, network or key
//! is involved; the provider is labeled as a scripted fixture everywhere it is named, and turns
//! record it as their model. `agent` shows a finished read-only turn, `agentapproval` stops at
//! an edit waiting for approval; after Allow once it reports the result, and a follow-up
//! question gets an answer built on the earlier turn (the visual capture's recorded flow).

use std::sync::Arc;

use serde_json::json;

use super::*;
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::scripted::{Reply, Scripted, answer, tools};

const PROVIDER: &str = "Scripted fixture · no model";

fn replies(approval: bool) -> Vec<Reply> {
    let look = tools(
        "I'll read the library and its test before changing anything.",
        &[
            ("demo-1", "list_files", json!({})),
            ("demo-2", "read_file", json!({"path": "lib/math.sh"})),
        ],
    );
    let next = if approval {
        tools(
            "`add` subtracts its arguments. The fix is one operator in lib/math.sh.",
            &[(
                "demo-3",
                "edit_file",
                json!({"path": "lib/math.sh", "old_text": "$1 - $2", "new_text": "$1 + $2"}),
            )],
        )
    } else {
        answer(
            "`add` in lib/math.sh subtracts instead of adding: `$(( $1 - $2 ))` should be \
             `$(( $1 + $2 ))`. Ask me to fix it and I will propose the edit for your approval.",
        )
    };
    let mut all = vec![look, next];
    if approval {
        all.push(answer(
            "Applied: `add` now returns `$(( $1 + $2 ))`. Run `sh test.sh` to confirm.",
        ));
        all.push(answer(
            "In the previous turn I changed one line of lib/math.sh, after you allowed it. \
             Nothing else in the project was modified.",
        ));
    }
    all
}

impl Workspace {
    pub(super) fn demo_agent(
        &mut self,
        approval: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Ok(repo) = FixtureRepo::create(&std::env::temp_dir(), "demo") else {
            return;
        };
        self.add_project("fixture-project".into(), Some(repo.root.clone()), cx);
        let provider = Arc::new(Scripted::new(replies(approval)));
        self.work
            .update(cx, |w, _| w.use_fixture_provider(provider, PROVIDER));
        let work = self.work.clone();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            work.update_in(cx, |w, window, cx| {
                w.send_text("Why does the add test fail?", window, cx)
            })
            .ok();
        })
        .detach();
    }
}

impl Workspace {
    pub(super) fn demo_universal(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Ok(repo) = FixtureRepo::create(&std::env::temp_dir(), "universal") else {
            return;
        };
        self.add_project(
            "estimate · scripted fixture".into(),
            Some(repo.root.clone()),
            cx,
        );
        let provider = Arc::new(Scripted::new(vec![
            tools(
                "## Explore the weekly estimate\n\nAdjust hours or rate to see the estimate change. This is a scripted fixture.",
                &[(
                    "visual-1",
                    "render_visualization",
                    crate::work::universal::fixture(),
                )],
            ),
            answer("The estimate is hours × hourly rate. Changes stay in this session."),
        ]));
        self.work
            .update(cx, |w, _| w.use_fixture_provider(provider, PROVIDER));
        let work = self.work.clone();
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(400))
                .await;
            work.update_in(cx, |w, window, cx| {
                w.send_text("Help me explore a weekly project estimate", window, cx)
            })
            .ok();
        })
        .detach();
    }
}
