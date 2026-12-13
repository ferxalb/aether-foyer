//! When and how long to wait before sending a request again, as the OpenAI SDKs do it
//! (`_base_client.py`: `_should_retry`, `_calculate_retry_timeout`, `_parse_retry_after_header`).
//!
//! * At most [`RetryPolicy::max_retries`] retries (SDK default 2), and only for a failure that
//!   happened before any output reached the caller.
//! * The server decides first: `x-should-retry: true|false` overrides the status.
//!   Otherwise 408, 409, 429 and 5xx retry, and so do connection failures and timeouts.
//! * `retry-after-ms`, then `retry-after` (seconds or an HTTP date), is honored up to two
//!   minutes; a longer wait is not retried at all.
//! * Without a usable hint: `min(0.5 s * 2^n, 8 s)`, shortened by a random 0-25%.

use std::time::Duration;

use crate::harness::provider::ProviderError;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RetryPolicy {
    pub max_retries: u32,
    pub initial: Duration,
    pub max_delay: Duration,
    /// The longest server-directed wait that is honored.
    pub max_retry_after: Duration,
}

impl Default for RetryPolicy {
    fn default() -> Self {
        Self {
            max_retries: 2,
            initial: Duration::from_millis(500),
            max_delay: Duration::from_secs(8),
            max_retry_after: Duration::from_secs(120),
        }
    }
}

/// What the response headers said about trying again.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Hints {
    /// Seconds (may be negative or not finite when the server sent nonsense).
    pub retry_after: Option<f64>,
    pub should_retry: Option<bool>,
}

impl Hints {
    pub fn parse(
        retry_after_ms: Option<&str>,
        retry_after: Option<&str>,
        should_retry: Option<&str>,
        now_unix: i64,
    ) -> Self {
        Self {
            retry_after: parse_retry_after(retry_after_ms, retry_after, now_unix),
            should_retry: match should_retry.map(str::trim) {
                Some("true") => Some(true),
                Some("false") => Some(false),
                _ => None,
            },
        }
    }
}

impl RetryPolicy {
    /// How long to wait before retry number `retries_taken + 1`, or `None` for no retry.
    /// `jitter` is in `0.0..=1.0` (a random draw; fixed in tests).
    pub fn plan(
        &self,
        error: &ProviderError,
        hints: &Hints,
        retries_taken: u32,
        jitter: f64,
    ) -> Option<Duration> {
        if error.partial || retries_taken >= self.max_retries {
            return None;
        }
        let limit = self.max_retry_after.as_secs_f64();
        let hinted = hints.retry_after.filter(|s| s.is_finite());
        if hinted.is_some_and(|s| s > limit) {
            return None;
        }
        let retry = hints.should_retry.unwrap_or_else(|| error.kind.transient());
        if !retry {
            return None;
        }
        if let Some(seconds) = hinted
            && seconds > 0.0
        {
            return Some(Duration::from_secs_f64(seconds));
        }
        let doubled = self.initial.as_secs_f64() * 2f64.powi(retries_taken.min(30) as i32);
        let seconds =
            doubled.min(self.max_delay.as_secs_f64()) * (1.0 - 0.25 * jitter.clamp(0.0, 1.0));
        Some(Duration::from_secs_f64(seconds.max(0.0)))
    }
}

/// `retry-after-ms` (milliseconds) is preferred, then `retry-after` as seconds (fractions are
/// accepted) or as an HTTP date.
pub fn parse_retry_after(ms: Option<&str>, seconds: Option<&str>, now_unix: i64) -> Option<f64> {
    for (value, divisor) in [(ms, 1000.0), (seconds, 1.0)] {
        if let Some(parsed) = value.and_then(|v| v.trim().parse::<f64>().ok()) {
            return Some(parsed / divisor);
        }
    }
    let date = http_date(seconds?.trim())?;
    Some((date - now_unix) as f64)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// An IMF-fixdate (`Wed, 21 Oct 2015 07:28:00 GMT`) as Unix seconds. The other two HTTP date
/// forms are obsolete and not produced by the API.
pub fn http_date(text: &str) -> Option<i64> {
    let (_, rest) = text.split_once(", ")?;
    let mut parts = rest.split(' ');
    let day: i64 = parts.next()?.parse().ok()?;
    let name = parts.next()?;
    let month = MONTHS.iter().position(|m| *m == name)? as i64 + 1;
    let year: i64 = parts.next()?.parse().ok()?;
    let mut clock = parts.next()?.split(':');
    let (h, m, s): (i64, i64, i64) = (
        clock.next()?.parse().ok()?,
        clock.next()?.parse().ok()?,
        clock.next()?.parse().ok()?,
    );
    if parts.next()? != "GMT" || !(1..=31).contains(&day) || h > 23 || m > 59 || s > 60 {
        return None;
    }
    Some(days_from_civil(year, month, day) * 86_400 + h * 3600 + m * 60 + s)
}

/// Days since 1970-01-01 (Howard Hinnant's algorithm).
fn days_from_civil(year: i64, month: i64, day: i64) -> i64 {
    let y = if month <= 2 { year - 1 } else { year };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let mp = (month + 9) % 12;
    let doy = (153 * mp + 2) / 5 + day - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// A random draw in `0.0..1.0` without a dependency: each `RandomState` is seeded randomly.
pub fn jitter() -> f64 {
    use std::hash::{BuildHasher, Hasher};
    let bits = std::collections::hash_map::RandomState::new()
        .build_hasher()
        .finish();
    (bits >> 11) as f64 / (1u64 << 53) as f64
}

pub fn unix_now() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::harness::provider::ErrorKind;

    fn error(kind: ErrorKind) -> ProviderError {
        ProviderError::new(kind, "x")
    }

    fn secs(d: Option<Duration>) -> Option<f64> {
        d.map(|d| d.as_secs_f64())
    }

    #[test]
    fn backoff_doubles_to_a_cap_and_jitter_only_shortens() {
        let policy = RetryPolicy {
            max_retries: 10,
            ..RetryPolicy::default()
        };
        let none = Hints::default();
        let e = error(ErrorKind::Server);
        let waits: Vec<f64> = (0..6)
            .map(|n| secs(policy.plan(&e, &none, n, 0.0)).unwrap())
            .collect();
        assert_eq!(waits, [0.5, 1.0, 2.0, 4.0, 8.0, 8.0]);
        assert_eq!(secs(policy.plan(&e, &none, 0, 1.0)), Some(0.375));
        assert_eq!(secs(policy.plan(&e, &none, 5, 1.0)), Some(6.0));
    }

    #[test]
    fn the_retry_budget_and_partial_output_end_retries() {
        let policy = RetryPolicy::default();
        let e = error(ErrorKind::RateLimited);
        assert!(policy.plan(&e, &Hints::default(), 1, 0.5).is_some());
        assert!(policy.plan(&e, &Hints::default(), 2, 0.5).is_none());
        let mut partial = e.clone();
        partial.partial = true;
        assert!(policy.plan(&partial, &Hints::default(), 0, 0.5).is_none());
        assert!(
            policy
                .plan(&error(ErrorKind::Auth), &Hints::default(), 0, 0.5)
                .is_none()
        );
        assert!(
            policy
                .plan(&error(ErrorKind::InvalidRequest), &Hints::default(), 0, 0.5)
                .is_none()
        );
    }

    #[test]
    fn the_server_decides_when_it_says_so() {
        let policy = RetryPolicy::default();
        let yes = Hints::parse(None, None, Some("true"), 0);
        let no = Hints::parse(None, None, Some("false"), 0);
        assert!(
            policy
                .plan(&error(ErrorKind::InvalidRequest), &yes, 0, 0.0)
                .is_some()
        );
        assert!(
            policy
                .plan(&error(ErrorKind::Server), &no, 0, 0.0)
                .is_none()
        );
        assert_eq!(
            Hints::parse(None, None, Some("maybe"), 0).should_retry,
            None
        );
    }

    #[test]
    fn retry_after_is_honored_up_to_two_minutes() {
        let policy = RetryPolicy::default();
        let e = error(ErrorKind::RateLimited);
        let wait = |ms, s| secs(policy.plan(&e, &Hints::parse(ms, s, None, 1000), 0, 0.0));
        assert_eq!(wait(None, Some("7")), Some(7.0));
        assert_eq!(wait(None, Some("1.5")), Some(1.5));
        assert_eq!(
            wait(Some("250"), Some("30")),
            Some(0.25),
            "milliseconds win"
        );
        assert_eq!(wait(None, Some("120")), Some(120.0));
        assert_eq!(wait(None, Some("121")), None, "too long: not retried");
        assert_eq!(wait(None, Some("0")), Some(0.5), "no usable hint: backoff");
        assert_eq!(wait(None, Some("-3")), Some(0.5));
        assert_eq!(wait(None, Some("soon")), Some(0.5));
        assert_eq!(
            wait(None, Some("Thu, 01 Jan 1970 00:16:50 GMT")),
            Some(10.0)
        );
        assert_eq!(
            wait(None, Some("Thu, 01 Jan 1970 00:00:00 GMT")),
            Some(0.5),
            "a past date"
        );
    }

    #[test]
    fn http_dates_are_read_exactly() {
        assert_eq!(http_date("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(
            http_date("Wed, 21 Oct 2015 07:28:00 GMT"),
            Some(1_445_412_480)
        );
        assert_eq!(
            http_date("Fri, 29 Feb 2008 12:00:00 GMT"),
            Some(1_204_286_400)
        );
        assert_eq!(http_date("Wed, 21 Oct 2015 07:28:00 PST"), None);
        assert_eq!(http_date("Wed, 21 Foo 2015 07:28:00 GMT"), None);
        assert_eq!(http_date("garbage"), None);
    }

    #[test]
    fn jitter_stays_in_range() {
        for _ in 0..1000 {
            let j = jitter();
            assert!((0.0..1.0).contains(&j));
        }
    }
}
