//! Codex account observability: turns app-server `account/read` and `account/rateLimits/read`
//! results into [`CodexUsage`]. Buckets and window durations are whatever the server reports.

use serde_json::Value;

use super::{Bucket, CodexUsage, Quota, format::window_title};

fn text(v: Option<&Value>) -> Option<String> {
    v.and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| s.chars().take(80).collect())
}

/// `pro`, `self_serve_business_prolite` → `Pro`, `Self serve business prolite`.
fn pretty(raw: &str) -> String {
    let spaced = raw.replace('_', " ");
    let mut chars = spaced.chars();
    chars
        .next()
        .map(|c| c.to_uppercase().chain(chars).collect())
        .unwrap_or_default()
}

fn quota(bucket: &str, slot: &str, fallback: &str, w: &Value) -> Option<Quota> {
    let used = w
        .get("usedPercent")
        .and_then(Value::as_f64)
        .filter(|p| p.is_finite() && *p >= 0.0)?;
    let mins = w
        .get("windowDurationMins")
        .and_then(Value::as_u64)
        .filter(|m| *m > 0);
    Some(Quota {
        id: format!("{bucket}:{slot}"),
        label: window_title(mins, fallback),
        used_percent: used,
        window_mins: mins,
        resets_at: w.get("resetsAt").and_then(Value::as_u64).filter(|r| *r > 0),
        detail: None,
    })
}

fn credits(v: Option<&Value>) -> Option<String> {
    let c = v.filter(|c| c.is_object())?;
    if c.get("unlimited").and_then(Value::as_bool) == Some(true) {
        return Some("Unlimited credits".into());
    }
    match (
        c.get("hasCredits").and_then(Value::as_bool),
        text(c.get("balance")),
    ) {
        (Some(true), Some(balance)) => Some(format!("{balance} credits")),
        _ => None,
    }
}

fn bucket(fallback_id: &str, s: &Value) -> Option<Bucket> {
    let id = text(s.get("limitId")).unwrap_or_else(|| fallback_id.to_string());
    let name = text(s.get("limitName")).unwrap_or_else(|| {
        if id == "codex" {
            "Codex".into()
        } else {
            id.clone()
        }
    });
    let quotas: Vec<Quota> = ["primary", "secondary"]
        .iter()
        .filter_map(|slot| {
            let fallback = if *slot == "primary" {
                "Primary"
            } else {
                "Secondary"
            };
            s.get(*slot)
                .filter(|w| w.is_object())
                .and_then(|w| quota(&id, slot, fallback, w))
        })
        .collect();
    let credits = credits(s.get("credits"));
    let reached = text(s.get("rateLimitReachedType")).map(|r| pretty(&r));
    (!quotas.is_empty() || credits.is_some()).then_some(Bucket {
        id,
        name,
        quotas,
        credits,
        reached,
    })
}

/// Buckets of an `account/rateLimits/read` result: the multi-bucket view when present,
/// else the single backward-compatible one. `codex` comes first, the rest by id.
pub fn parse_buckets(result: &Value) -> Vec<Bucket> {
    let multi = result
        .get("rateLimitsByLimitId")
        .and_then(Value::as_object)
        .filter(|m| !m.is_empty());
    let mut out: Vec<Bucket> = match multi {
        Some(map) => map.iter().filter_map(|(id, s)| bucket(id, s)).collect(),
        None => result
            .get("rateLimits")
            .and_then(|s| bucket("codex", s))
            .into_iter()
            .collect(),
    };
    out.sort_by(|a, b| (a.id != "codex", &a.id).cmp(&(b.id != "codex", &b.id)));
    out
}

/// Plan and sign-in kind from `account/read`. The e-mail address is deliberately dropped.
pub fn parse_account(result: &Value) -> (Option<String>, Option<String>) {
    let Some(account) = result.get("account").filter(|a| a.is_object()) else {
        return (None, None);
    };
    let kind = text(account.get("type")).map(|t| match t.as_str() {
        "chatgpt" => "ChatGPT".to_string(),
        "apiKey" => "API key".to_string(),
        other => pretty(other),
    });
    (text(account.get("planType")).map(|p| pretty(&p)), kind)
}

pub fn assemble(
    account: &Value,
    limits: &Value,
    version: Option<String>,
    at_ms: u64,
) -> CodexUsage {
    let (plan, sign_in) = parse_account(account);
    CodexUsage {
        plan,
        sign_in,
        buckets: parse_buckets(limits),
        reset_credits: limits
            .pointer("/rateLimitResetCredits/availableCount")
            .and_then(Value::as_u64),
        at_ms,
        version,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn limits() -> Value {
        json!({
          "rateLimits": {"limitId":"codex","primary":{"usedPercent":60,"windowDurationMins":300,"resetsAt":2000},
                          "secondary":{"usedPercent":11,"windowDurationMins":10080,"resetsAt":900000}},
          "rateLimitsByLimitId": {
            "codex_bengalfox": {"limitId":"codex_bengalfox","limitName":"GPT-5.3-Codex-Spark",
                 "primary":{"usedPercent":3,"windowDurationMins":720,"resetsAt":3000},"secondary":null},
            "codex": {"limitId":"codex","limitName":null,
                 "primary":{"usedPercent":60,"windowDurationMins":300,"resetsAt":2000},
                 "secondary":{"usedPercent":11,"windowDurationMins":10080,"resetsAt":900000},
                 "credits":{"hasCredits":true,"unlimited":false,"balance":"12"},"rateLimitReachedType":null}},
          "rateLimitResetCredits": {"availableCount": 2, "credits": null}
        })
    }

    #[test]
    fn dynamic_buckets_and_windows() {
        let u = assemble(
            &json!({"account":{"type":"chatgpt","email":"a@b.c","planType":"prolite"},"requiresOpenaiAuth":true}),
            &limits(),
            Some("codex-cli 0.172.0".into()),
            7,
        );
        assert_eq!(
            (u.plan.as_deref(), u.sign_in.as_deref()),
            (Some("Prolite"), Some("ChatGPT"))
        );
        assert_eq!(u.reset_credits, Some(2));
        assert_eq!(u.buckets.len(), 2);
        let main = &u.buckets[0];
        assert_eq!((main.id.as_str(), main.name.as_str()), ("codex", "Codex"));
        assert_eq!(main.quotas[0].label, "Session");
        assert_eq!(main.quotas[1].label, "Weekly");
        assert_eq!(main.credits.as_deref(), Some("12 credits"));
        let spark = &u.buckets[1];
        assert_eq!(spark.name, "GPT-5.3-Codex-Spark");
        assert_eq!(spark.quotas.len(), 1, "a null window is simply absent");
        assert_eq!(spark.quotas[0].label, "12-hour");
        assert_eq!(spark.quotas[0].window_mins, Some(720));
    }

    #[test]
    fn single_bucket_fallback_and_missing_durations() {
        let r = json!({"rateLimits":{"primary":{"usedPercent":5,"windowDurationMins":null,"resetsAt":null}}});
        let b = parse_buckets(&r);
        assert_eq!(b.len(), 1);
        assert_eq!(b[0].quotas[0].label, "Primary");
        assert_eq!(b[0].quotas[0].resets_at, None, "no reset is invented");
        assert!(parse_buckets(&json!({"rateLimits":{"primary":null,"secondary":null}})).is_empty());
    }

    #[test]
    fn signed_out_or_api_key_accounts() {
        assert_eq!(
            parse_account(&json!({"account":null,"requiresOpenaiAuth":true})),
            (None, None)
        );
        assert_eq!(
            parse_account(&json!({"account":{"type":"apiKey"}})),
            (None, Some("API key".into()))
        );
    }
}
