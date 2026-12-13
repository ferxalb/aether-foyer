//! Last known account observations, saved beside the config so Usage is not blank after a
//! restart. Ages are kept, so old values show as stale or expired rather than current.

use std::{fs, io::Read, path::Path};

use serde_json::{Value, json};

use super::{Bucket, ClaudeAccount, CodexUsage, Quota};

const MAX_BYTES: u64 = 256 * 1024;

fn quota_json(q: &Quota) -> Value {
    json!({"id": q.id, "label": q.label, "used": q.used_percent, "mins": q.window_mins, "resets": q.resets_at, "detail": q.detail})
}

fn quota_from(v: &Value) -> Option<Quota> {
    Some(Quota {
        id: v.get("id")?.as_str()?.into(),
        label: v.get("label")?.as_str()?.into(),
        used_percent: v.get("used")?.as_f64().filter(|u| u.is_finite())?,
        window_mins: v.get("mins").and_then(Value::as_u64),
        resets_at: v.get("resets").and_then(Value::as_u64),
        detail: v.get("detail").and_then(Value::as_str).map(Into::into),
    })
}

fn quotas_from(v: Option<&Value>) -> Vec<Quota> {
    v.and_then(Value::as_array)
        .map(|a| a.iter().filter_map(quota_from).collect())
        .unwrap_or_default()
}

fn str_of(v: &Value, k: &str) -> Option<String> {
    v.get(k).and_then(Value::as_str).map(Into::into)
}

fn bucket_from(v: &Value) -> Option<Bucket> {
    Some(Bucket {
        id: str_of(v, "id")?,
        name: str_of(v, "name")?,
        quotas: quotas_from(v.get("quotas")),
        credits: str_of(v, "credits"),
        reached: str_of(v, "reached"),
    })
}

pub fn to_json(claude: Option<&ClaudeAccount>, codex: Option<&CodexUsage>) -> String {
    let claude = claude.map(|a| json!({"at": a.at_ms, "version": a.version, "quotas": a.quotas.iter().map(quota_json).collect::<Vec<_>>()}));
    let codex = codex.map(|c| {
        let buckets: Vec<Value> = c.buckets.iter().map(|b| json!({"id": b.id, "name": b.name, "credits": b.credits, "reached": b.reached,
            "quotas": b.quotas.iter().map(quota_json).collect::<Vec<_>>()})).collect();
        json!({"at": c.at_ms, "plan": c.plan, "sign_in": c.sign_in, "version": c.version, "reset_credits": c.reset_credits, "buckets": buckets})
    });
    json!({"v": 1, "claude": claude, "codex": codex}).to_string()
}

pub fn from_json(text: &str) -> (Option<ClaudeAccount>, Option<CodexUsage>) {
    let Ok(root) = serde_json::from_str::<Value>(text) else {
        return (None, None);
    };
    let claude = root.get("claude").filter(|c| c.is_object()).and_then(|c| {
        Some(ClaudeAccount {
            quotas: quotas_from(c.get("quotas")),
            at_ms: c.get("at")?.as_u64()?,
            version: str_of(c, "version"),
        })
    });
    let codex = root.get("codex").filter(|c| c.is_object()).and_then(|c| {
        Some(CodexUsage {
            plan: str_of(c, "plan"),
            sign_in: str_of(c, "sign_in"),
            buckets: c
                .get("buckets")?
                .as_array()?
                .iter()
                .filter_map(bucket_from)
                .collect(),
            reset_credits: c.get("reset_credits").and_then(Value::as_u64),
            at_ms: c.get("at")?.as_u64()?,
            version: str_of(c, "version"),
        })
    });
    (claude.filter(|a| !a.quotas.is_empty()), codex)
}

pub fn path(dir: &Path) -> std::path::PathBuf {
    dir.join("usage-cache.json")
}

pub fn load(dir: &Path) -> (Option<ClaudeAccount>, Option<CodexUsage>) {
    let mut text = String::new();
    match fs::File::open(path(dir)).and_then(|f| f.take(MAX_BYTES).read_to_string(&mut text)) {
        Ok(_) => from_json(&text),
        Err(_) => (None, None),
    }
}

pub fn save(dir: &Path, claude: Option<&ClaudeAccount>, codex: Option<&CodexUsage>) {
    let target = path(dir);
    let tmp = target.with_extension("tmp");
    if fs::create_dir_all(dir).is_ok()
        && fs::write(&tmp, to_json(claude, codex)).is_ok()
        && fs::rename(&tmp, &target).is_err()
    {
        fs::remove_file(&tmp).ok();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_both_providers() {
        let q = Quota {
            id: "five_hour".into(),
            label: "Session".into(),
            used_percent: 23.5,
            window_mins: Some(300),
            resets_at: Some(99),
            detail: None,
        };
        let claude = ClaudeAccount {
            quotas: vec![q.clone()],
            at_ms: 5,
            version: Some("2.1".into()),
        };
        let codex = CodexUsage {
            plan: Some("Pro".into()),
            sign_in: Some("ChatGPT".into()),
            reset_credits: Some(2),
            at_ms: 7,
            version: None,
            buckets: vec![Bucket {
                id: "codex".into(),
                name: "Codex".into(),
                quotas: vec![q],
                credits: None,
                reached: None,
            }],
        };
        let (c, x) = from_json(&to_json(Some(&claude), Some(&codex)));
        assert_eq!((c, x), (Some(claude), Some(codex)));
        assert_eq!(from_json("{"), (None, None));
        assert_eq!(from_json(&to_json(None, None)), (None, None));
    }
}
