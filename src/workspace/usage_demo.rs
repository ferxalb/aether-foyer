//! Fixtures for `AETHER_DEMO=usage|usagestale`. Nothing is read from or written to disk and no
//! helper process is started; the numbers are made up.

use super::*;
use crate::usage::{
    Bucket, ClaudeSession, CodexUsage, Context as Ctx, Cost, Quota, claude::Report,
};

fn quota(id: &str, label: &str, used: f64, mins: Option<u64>, resets_in_s: i64, now: u64) -> Quota {
    Quota {
        id: id.into(),
        label: label.into(),
        used_percent: used,
        window_mins: mins,
        resets_at: Some((now / 1000).saturating_add_signed(resets_in_s)),
        detail: None,
    }
}

impl Workspace {
    /// `old` backdates every observation by 40 minutes to show the stale and expired states.
    pub(super) fn demo_usage(&mut self, old: bool, window: &mut Window, cx: &mut Context<Self>) {
        let now = agent::now_ms();
        let seen = |mins: u64| now - mins * 60_000 - if old { 40 * 60_000 } else { 0 };
        let u = &mut self.usage;
        u.demo = true;
        u.claude = true;
        let store = &mut u.store;
        store.codex = Some(CodexUsage {
            plan: Some("Pro".into()),
            sign_in: Some("ChatGPT".into()),
            reset_credits: Some(2),
            at_ms: seen(1),
            version: Some("codex-cli 0.172.0".into()),
            buckets: vec![
                Bucket {
                    id: "codex".into(),
                    name: "Codex".into(),
                    quotas: vec![
                        quota("codex:primary", "Session", 60.0, Some(300), 16 * 60, now),
                        quota(
                            "codex:secondary",
                            "Weekly",
                            11.0,
                            Some(10_080),
                            6 * 86_400 + 14 * 3600,
                            now,
                        ),
                    ],
                    credits: None,
                    reached: None,
                },
                Bucket {
                    id: "codex_spark".into(),
                    name: "GPT-5.3-Codex-Spark".into(),
                    quotas: vec![quota(
                        "spark:primary",
                        "12-hour",
                        3.0,
                        Some(720),
                        if old { -600 } else { 5 * 3600 },
                        now,
                    )],
                    credits: None,
                    reached: None,
                },
            ],
        });
        let report = Report {
            session: ClaudeSession {
                model: Some("Opus".into()),
                effort: Some("high".into()),
                context: Some(Ctx {
                    used_percent: Some(18.0),
                    window_size: Some(200_000),
                    snapshot_tokens: Some(36_400),
                }),
                cost: Some(Cost {
                    usd: 0.42,
                    duration_ms: Some(900_000),
                    lines_added: Some(120),
                    lines_removed: Some(8),
                }),
                version: Some("2.1.90".into()),
                at_ms: seen(3),
            },
            account: Some(vec![
                quota(
                    "five_hour",
                    "Session",
                    42.0,
                    Some(300),
                    2 * 3600 + 17 * 60,
                    now,
                ),
                quota(
                    "seven_day",
                    "Weekly",
                    73.0,
                    Some(10_080),
                    3 * 86_400 + 3600,
                    now,
                ),
            ]),
        };
        store.ingest("demo-1", report);
        self.open_usage(window, cx);
    }
}
