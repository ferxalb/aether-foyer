//! What a quota row says, decided without GPUI so every state is testable: current, stale
//! (observed a while ago) and expired (its reset time has passed; the value is void).

use super::{Quota, QuotaState, format};

#[derive(Clone, Debug, PartialEq)]
pub struct QuotaRow {
    pub title: String,
    /// Big figure: `40%`, or `—` when the value is no longer valid.
    pub value: String,
    pub caption: &'static str,
    /// Share of the bar that is filled (the part still left), 0..=1.
    pub fill: f32,
    pub chip: String,
    /// Where an even burn of the window would stand, as a share still left (time remaining
    /// over window length). Only from reported duration and reset; `None` otherwise.
    pub pace: Option<f32>,
    pub state: QuotaState,
    pub detail: Option<String>,
}

pub fn row(q: &Quota, observed_ms: u64, now_ms: u64, stale_ms: u64) -> QuotaRow {
    let state = q.state(observed_ms, now_ms, stale_ms);
    let seen = format::age(observed_ms, now_ms);
    let (value, caption, fill, chip) = match state {
        QuotaState::Expired => {
            let due = q.resets_at.map(|r| r * 1000).unwrap_or(now_ms);
            (
                "—".to_string(),
                "reset passed",
                0.0,
                format!("reset {} · awaiting new data", format::age(due, now_ms)),
            )
        }
        QuotaState::Current | QuotaState::Stale => {
            let reset = q
                .resets_at
                .map(|r| format::until(r, now_ms));
            let chip = match (state, reset) {
                (QuotaState::Stale, Some(r)) => format!("seen {seen} · {r}"),
                (QuotaState::Stale, None) => format!("seen {seen}"),
                (_, Some(r)) => r,
                (_, None) => "reset time not reported".into(),
            };
            let left = q.left_percent();
            (
                format!("{}%", left.round() as u32),
                "left",
                (left / 100.0) as f32,
                chip,
            )
        }
    };
    let pace = match (state, q.window_mins, q.resets_at) {
        (QuotaState::Expired, ..) => None,
        (_, Some(mins), Some(r)) if mins > 0 => {
            let left = r.saturating_sub(now_ms / 1000) as f64 / (mins * 60) as f64;
            Some(left.clamp(0.0, 1.0) as f32)
        }
        _ => None,
    };
    QuotaRow {
        pace,
        title: q.label.clone(),
        value,
        caption,
        fill,
        chip,
        state,
        detail: q.detail.clone(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn quota(used: f64, resets: Option<u64>) -> Quota {
        Quota {
            id: "x".into(),
            label: "Session".into(),
            used_percent: used,
            window_mins: Some(300),
            resets_at: resets,
            detail: None,
        }
    }

    #[test]
    fn current_rows_show_what_is_left_and_when_it_resets() {
        let r = row(&quota(60.0, Some(1000 + 960)), 990_000, 1_000_000, 60_000);
        assert_eq!(
            (r.value.as_str(), r.caption, r.chip.as_str()),
            ("40%", "left", "16m")
        );
        assert!((r.fill - 0.4).abs() < 1e-6);
        assert_eq!(r.state, QuotaState::Current);
        // 16 of 300 minutes remain, so an even burn would have 5% left.
        assert!((r.pace.unwrap() - 0.0533).abs() < 1e-3);
        assert_eq!(row(&quota(1.0, None), 0, 1, 9).pace, None);
    }

    #[test]
    fn stale_rows_say_how_old_they_are() {
        let r = row(&quota(60.0, Some(1000 + 7200)), 0, 1_000_000, 60_000);
        assert_eq!(r.state, QuotaState::Stale);
        assert_eq!(r.chip, "seen 16m ago · 2h 0m");
        assert_eq!(
            row(&quota(10.0, None), 0, 1_000_000, 60_000).chip,
            "seen 16m ago"
        );
    }

    #[test]
    fn expired_rows_never_invent_a_new_window() {
        let r = row(&quota(60.0, Some(940)), 0, 1_000_000, 60_000);
        assert_eq!(
            (r.value.as_str(), r.caption, r.fill),
            ("—", "reset passed", 0.0)
        );
        assert_eq!(r.chip, "reset 1m ago · awaiting new data");
        assert_eq!(r.state, QuotaState::Expired);
    }

    #[test]
    fn unknown_reset_is_said_plainly() {
        let r = row(&quota(25.0, None), 990_000, 1_000_000, 60_000);
        assert_eq!(r.chip, "reset time not reported");
        assert_eq!(r.value, "75%");
    }
}
