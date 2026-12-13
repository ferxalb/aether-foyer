//! What Foyer last observed, independent of any terminal: it outlives the sessions that
//! produced it. Plain data, no GPUI, no I/O except reading status files in [`UsageStore::poll`].

use std::{collections::HashMap, path::Path};

use super::{
    ClaudeAccount, ClaudeSession, CodexUsage, LaunchMode,
    claude::{self, Report},
    codex_rpc::CodexError,
};

/// Closed-session snapshots kept for display.
const MAX_SESSIONS: usize = 16;

#[derive(Default)]
pub struct UsageStore {
    pub claude_account: Option<ClaudeAccount>,
    pub codex: Option<CodexUsage>,
    /// Last Codex failure and when it happened; the last good snapshot is kept beside it.
    pub codex_error: Option<(String, u64)>,
    pub codex_busy: bool,
    sessions: Vec<(String, ClaudeSession)>,
    modes: HashMap<String, LaunchMode>,
    stamps: HashMap<String, claude::Stamp>,
}

impl UsageStore {
    pub fn note_launch(&mut self, launch_id: &str, mode: LaunchMode) {
        self.modes.insert(launch_id.to_string(), mode);
    }

    pub fn mode(&self, launch_id: &str) -> Option<LaunchMode> {
        self.modes.get(launch_id).copied()
    }

    pub fn session(&self, launch_id: &str) -> Option<&ClaudeSession> {
        self.sessions
            .iter()
            .find(|(id, _)| id == launch_id)
            .map(|(_, s)| s)
    }

    /// Newest first.
    pub fn sessions(&self) -> impl Iterator<Item = (&str, &ClaudeSession)> {
        self.sessions.iter().map(|(id, s)| (id.as_str(), s))
    }

    /// Folds one status line report in. Returns whether anything visible changed.
    pub fn ingest(&mut self, launch_id: &str, report: Report) -> bool {
        let mut changed = false;
        match self.sessions.iter().position(|(id, _)| id == launch_id) {
            Some(i) if self.sessions[i].1.at_ms > report.session.at_ms => {}
            Some(i) => {
                changed |= self.sessions[i].1 != report.session;
                self.sessions[i].1 = report.session.clone();
            }
            None => {
                self.sessions
                    .push((launch_id.to_string(), report.session.clone()));
                changed = true;
            }
        }
        self.sessions.sort_by(|a, b| b.1.at_ms.cmp(&a.1.at_ms));
        self.sessions.truncate(MAX_SESSIONS);
        // Quotas belong to the account: the newest report wins; reports without them never
        // clear what an earlier one said (that would turn "unknown" into "nothing").
        if let Some(quotas) = report.account.filter(|q| !q.is_empty()) {
            let newer = self
                .claude_account
                .as_ref()
                .is_none_or(|a| report.session.at_ms >= a.at_ms);
            let fresh = ClaudeAccount {
                quotas,
                at_ms: report.session.at_ms,
                version: report.session.version,
            };
            if newer && self.claude_account.as_ref() != Some(&fresh) {
                self.claude_account = Some(fresh);
                changed = true;
            }
        }
        changed
    }

    /// Reads the status files of `ids` that changed since last time (stat before read).
    pub fn poll(&mut self, base: &Path, ids: &[&str]) -> bool {
        self.stamps.retain(|k, _| ids.contains(&k.as_str()));
        let mut changed = false;
        for id in ids {
            if let Some((stamp, report)) =
                claude::read_changed(base, id, self.stamps.get(*id).copied())
            {
                self.stamps.insert((*id).to_string(), stamp);
                changed |= self.ingest(id, report);
            }
        }
        changed
    }

    pub fn codex_stale(&self, now_ms: u64) -> bool {
        self.codex
            .as_ref()
            .is_none_or(|c| now_ms.saturating_sub(c.at_ms) > super::CODEX_STALE_MS)
    }

    pub fn finish_codex(&mut self, result: Result<CodexUsage, CodexError>, now_ms: u64) {
        self.codex_busy = false;
        match result {
            Ok(usage) => {
                self.codex = Some(usage);
                self.codex_error = None;
            }
            Err(error) => self.codex_error = Some((error.to_string(), now_ms)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::usage::Quota;

    fn quota(id: &str, used: f64) -> Quota {
        Quota {
            id: id.into(),
            label: id.into(),
            used_percent: used,
            window_mins: None,
            resets_at: Some(10),
            detail: None,
        }
    }

    fn report(at: u64, quotas: Option<Vec<Quota>>, model: &str) -> Report {
        Report {
            session: ClaudeSession {
                model: Some(model.into()),
                effort: None,
                context: None,
                cost: None,
                version: None,
                at_ms: at,
            },
            account: quotas,
        }
    }

    #[test]
    fn account_takes_the_newest_report_and_never_sums() {
        let mut s = UsageStore::default();
        s.ingest(
            "a",
            report(100, Some(vec![quota("five_hour", 20.0)]), "Opus"),
        );
        s.ingest(
            "b",
            report(200, Some(vec![quota("five_hour", 30.0)]), "Sonnet"),
        );
        s.ingest(
            "a",
            report(150, Some(vec![quota("five_hour", 25.0)]), "Opus"),
        );
        let acct = s.claude_account.as_ref().unwrap();
        assert_eq!(
            (acct.quotas.len(), acct.quotas[0].used_percent, acct.at_ms),
            (1, 30.0, 200)
        );
        assert_eq!(s.sessions().count(), 2);
    }

    #[test]
    fn reports_without_quotas_keep_the_last_known_ones() {
        let mut s = UsageStore::default();
        s.ingest(
            "a",
            report(100, Some(vec![quota("five_hour", 20.0)]), "Opus"),
        );
        s.ingest("a", report(300, None, "Opus"));
        s.ingest("a", report(400, Some(vec![]), "Opus"));
        assert_eq!(s.claude_account.as_ref().unwrap().at_ms, 100);
        assert_eq!(s.session("a").unwrap().at_ms, 400);
    }

    #[test]
    fn codex_failure_keeps_the_last_snapshot() {
        let mut s = UsageStore::default();
        assert!(s.codex_stale(1));
        let ok = CodexUsage {
            plan: None,
            sign_in: None,
            buckets: vec![],
            reset_credits: None,
            at_ms: 1000,
            version: None,
        };
        s.finish_codex(Ok(ok), 1000);
        assert!(!s.codex_stale(1000 + 60_000));
        assert!(s.codex_stale(1000 + super::super::CODEX_STALE_MS + 1));
        s.finish_codex(Err(CodexError::Timeout), 2000);
        assert!(s.codex.is_some() && s.codex_error.is_some());
        assert!(!s.codex_busy);
    }
}
