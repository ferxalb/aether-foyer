//! Plain-text formatting of durations and window names for the Usage surfaces.

/// `2h 17m`, `6d 14h`, `45m`, `<1m` for the time until `resets_at` (unix seconds).
pub fn until(resets_at: u64, now_ms: u64) -> String {
    let secs = resets_at.saturating_sub(now_ms / 1000);
    span(secs)
}

fn span(secs: u64) -> String {
    let (d, h, m) = (secs / 86_400, secs % 86_400 / 3600, secs % 3600 / 60);
    match (d, h, m) {
        (0, 0, 0) => "<1m".into(),
        (0, 0, m) => format!("{m}m"),
        (0, h, m) => format!("{h}h {m}m"),
        (d, h, _) => format!("{d}d {h}h"),
    }
}

/// `just now`, `3m ago`, `2h ago`, `4d ago`.
pub fn age(observed_ms: u64, now_ms: u64) -> String {
    let secs = now_ms.saturating_sub(observed_ms) / 1000;
    match secs {
        0..=9 => "just now".into(),
        10..=59 => format!("{secs}s ago"),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// Name for a quota window from its reported duration; unnamed windows stay generic.
pub fn window_title(mins: Option<u64>, fallback: &str) -> String {
    match mins {
        Some(300) => "Session".into(),
        Some(10_080) => "Weekly".into(),
        Some(1_440) => "Daily".into(),
        Some(m) if m >= 43_200 && m % 1_440 == 0 && m / 1_440 <= 31 => "Monthly".into(),
        Some(m) if m > 0 && m % 1_440 == 0 => format!("{}-day", m / 1_440),
        Some(m) if m > 0 && m % 60 == 0 => format!("{}-hour", m / 60),
        Some(m) if m > 0 => format!("{m}-minute"),
        _ => fallback.into(),
    }
}

/// `$1.23`, with more places for sub-cent amounts.
pub fn usd(amount: f64) -> String {
    if amount > 0.0 && amount < 0.01 {
        format!("${amount:.4}")
    } else {
        format!("${amount:.2}")
    }
}

/// `12.3k`, `1.2M` for token counts.
pub fn tokens(n: u64) -> String {
    match n {
        0..=999 => n.to_string(),
        1_000..=999_999 => format!("{:.1}k", n as f64 / 1e3),
        _ => format!("{:.1}M", n as f64 / 1e6),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spans_and_ages() {
        assert_eq!(until(1000 + 8220, 1_000_000), "2h 17m");
        assert_eq!(until(1000 + 6 * 86_400 + 14 * 3600, 1_000_000), "6d 14h");
        assert_eq!(until(1000 + 30, 1_000_000), "<1m");
        assert_eq!(age(0, 125_000), "2m ago");
    }

    #[test]
    fn titles_follow_the_reported_duration() {
        assert_eq!(window_title(Some(300), "Primary"), "Session");
        assert_eq!(window_title(Some(10_080), "Secondary"), "Weekly");
        assert_eq!(window_title(Some(720), "x"), "12-hour");
        assert_eq!(window_title(Some(2_880), "x"), "2-day");
        assert_eq!(window_title(None, "Primary"), "Primary");
        assert_eq!(usd(0.01234), "$0.01");
        assert_eq!(usd(0.004), "$0.0040");
        assert_eq!(tokens(15_500), "15.5k");
    }
}
