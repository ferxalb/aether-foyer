//! Usage Observatory core (no GPUI): what providers *report* about quotas, context and cost.
//!
//! Three things are kept apart everywhere: account quotas ([`Quota`], shared by every session
//! of an account and never summed), session context snapshots and estimated costs
//! (per session, see [`claude`]). A value that was not reported is `None`, never zero.

pub mod cache;
pub mod claude;
pub mod claude_settings;
pub mod codex;
pub mod codex_rpc;
pub mod format;
pub mod present;
pub mod store;

/// An observation older than this is shown as stale (Claude Code only reports on events).
pub const CLAUDE_STALE_MS: u64 = 15 * 60 * 1000;
/// Codex is queried on demand; older than this and opening Usage refreshes it.
pub const CODEX_STALE_MS: u64 = 5 * 60 * 1000;

/// One account quota window as the provider reported it.
#[derive(Clone, Debug, PartialEq)]
pub struct Quota {
    pub id: String,
    pub label: String,
    /// Percent used as reported; may exceed 100 for spend limits.
    pub used_percent: f64,
    pub window_mins: Option<u64>,
    /// Unix seconds, exactly as reported.
    pub resets_at: Option<u64>,
    /// Extra reported detail, e.g. dollars used of a spend limit.
    pub detail: Option<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum QuotaState {
    Current,
    /// Observed a while ago; the reset has not passed, so the value may still hold.
    Stale,
    /// The reported reset time has passed: the window rolled over and this value is void.
    Expired,
}

impl Quota {
    pub fn left_percent(&self) -> f64 {
        (100.0 - self.used_percent).clamp(0.0, 100.0)
    }

    pub fn state(&self, observed_ms: u64, now_ms: u64, stale_ms: u64) -> QuotaState {
        if self
            .resets_at
            .is_some_and(|r| r.saturating_mul(1000) <= now_ms)
        {
            QuotaState::Expired
        } else if now_ms.saturating_sub(observed_ms) > stale_ms {
            QuotaState::Stale
        } else {
            QuotaState::Current
        }
    }
}

/// One bucket of Codex quotas (`codex`, or a model-specific meter).
#[derive(Clone, Debug, PartialEq)]
pub struct Bucket {
    pub id: String,
    pub name: String,
    pub quotas: Vec<Quota>,
    /// Reported credits balance, when the account has one.
    pub credits: Option<String>,
    /// Reported reason a limit was reached.
    pub reached: Option<String>,
}

/// Account-level Codex observation from the app-server.
#[derive(Clone, Debug, PartialEq)]
pub struct CodexUsage {
    pub plan: Option<String>,
    pub sign_in: Option<String>,
    pub buckets: Vec<Bucket>,
    pub reset_credits: Option<u64>,
    pub at_ms: u64,
    /// e.g. `codex-cli 0.172.0`.
    pub version: Option<String>,
}

/// Account quota windows reported by Claude Code's status line.
#[derive(Clone, Debug, PartialEq)]
pub struct ClaudeAccount {
    pub quotas: Vec<Quota>,
    pub at_ms: u64,
    pub version: Option<String>,
}

/// Context window state at the last report: a snapshot, not tokens consumed over the session.
#[derive(Clone, Debug, PartialEq)]
pub struct Context {
    pub used_percent: Option<f64>,
    pub window_size: Option<u64>,
    /// Input tokens of the latest response (input + cache), when a response exists.
    pub snapshot_tokens: Option<u64>,
}

/// Cost as Claude Code estimates it (list price unless the user overrides pricing).
#[derive(Clone, Debug, PartialEq)]
pub struct Cost {
    pub usd: f64,
    pub duration_ms: Option<u64>,
    pub lines_added: Option<u64>,
    pub lines_removed: Option<u64>,
}

/// What one tracked Claude Code session last reported.
#[derive(Clone, Debug, PartialEq)]
pub struct ClaudeSession {
    pub model: Option<String>,
    pub effort: Option<String>,
    pub context: Option<Context>,
    pub cost: Option<Cost>,
    pub version: Option<String>,
    pub at_ms: u64,
}

/// What the status line did for a launch (shown in the inspector).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatusMode {
    Off,
    Active,
    /// An existing status line (user, project or managed) was left alone.
    Kept(claude_settings::Origin),
    /// The user's status line is kept and fed through Foyer's bridge (with their consent).
    Bridged(claude_settings::Origin),
}

/// How a Claude Code launch was set up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LaunchMode {
    pub hooks: bool,
    pub status: StatusMode,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn q(used: f64, resets: Option<u64>) -> Quota {
        Quota {
            id: "x".into(),
            label: "x".into(),
            used_percent: used,
            window_mins: Some(300),
            resets_at: resets,
            detail: None,
        }
    }

    #[test]
    fn expired_once_reset_passed_and_stale_by_age() {
        let quota = q(40.0, Some(1_000));
        assert_eq!(quota.state(950_000, 999_000, 60_000), QuotaState::Current);
        assert_eq!(quota.state(0, 1_000_000, 60_000), QuotaState::Expired);
        assert_eq!(quota.state(0, 500_000, 60_000), QuotaState::Stale);
        assert_eq!(q(1.0, None).state(0, 500_000, 60_000), QuotaState::Stale);
    }

    #[test]
    fn left_percent_is_clamped() {
        assert_eq!(q(130.0, None).left_percent(), 0.0);
        assert_eq!(q(40.0, None).left_percent(), 60.0);
    }
}
