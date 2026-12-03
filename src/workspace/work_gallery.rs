//! Fixtures for `AETHER_DEMO=gallery|history|stream|workempty` (visual checks only; demo mode
//! never saves). `gallery` shows one of every timeline component; `workempty` a new session; `history` a 10,000-item synthetic
//! session; `stream` a long, deliberately paced scripted answer after a 200-item history, so
//! incremental streaming is visible. Everything shown is labeled as a fixture.

use std::sync::Arc;

use super::*;
use crate::harness::fixture_repo::FixtureRepo;
use crate::harness::scripted::{Scripted, paced};
use crate::work::{synthetic, synthetic_gallery};

const PROVIDER: &str = "Paced fixture · no model";

impl Workspace {
    pub(super) fn demo_work(&mut self, mode: &str, window: &mut Window, cx: &mut Context<Self>) {
        let units = match mode {
            "history" => 10_000,
            "stream" => 200,
            _ => 0,
        };
        if mode == "stream" {
            let Ok(repo) = FixtureRepo::create(&std::env::temp_dir(), "demo-stream") else {
                return;
            };
            self.add_project("stream-fixture".into(), Some(repo.root.clone()), cx);
            let reply = paced(&stream_text(), 12, Duration::from_millis(50));
            let provider = Arc::new(Scripted::new(vec![reply]));
            self.work.update(cx, |w, _| w.use_fixture_provider(provider, PROVIDER));
        } else {
            self.add_project(format!("{mode}-fixture").into(), None, cx);
        }
        let work = self.work.clone();
        let gallery = mode == "gallery";
        let stream = mode == "stream";
        cx.spawn_in(window, async move |_, cx| {
            cx.background_executor().timer(Duration::from_millis(300)).await;
            work.update_in(cx, |w, window, cx| {
                w.fill_fixture(|s| {
                    if gallery {
                        synthetic_gallery::gallery(s, crate::work::now_ms());
                    }
                    synthetic::fill(s, units, crate::work::now_ms());
                }, cx);
                if stream {
                    w.send_text("Explain the fixture project's layout in detail", window, cx);
                }
            })
            .ok();
        })
        .detach();
    }
}

/// A long Markdown answer: headings, lists, paragraphs and an 80-line code block.
fn stream_text() -> String {
    let mut text = String::from("## Layout (paced fixture answer)\n\nThis answer is streamed by a scripted fixture, a few words at a time, so incremental drawing is visible. ");
    for section in 1..=4 {
        text.push_str(&format!("\n\n### Part {section}\n\n"));
        text.push_str("- `lib/math.sh` holds the helpers\n- `test.sh` checks them with `=>` and `!=` kept literal\n\n");
        text.push_str(&"Each paragraph grows while the earlier ones stay as they were drawn. ".repeat(4));
    }
    text.push_str("\n\n```sh\n");
    for i in 1..=80 {
        text.push_str(&format!("echo \"line {i}: $(( {i} + 1 ))\"\n"));
    }
    text.push_str("```\n\nDone: the code block above is 80 lines, drawn as two rows.\n");
    text
}
