//! The opt-in live run's efficiency totals, read from the task reports `live.rs` already
//! builds. Nothing here makes a request, and nothing here is a comparison: a live run is one
//! harness against one model. To compare pre-Phase II and current behavior live, run the same
//! `--live` task set with a baseline build and with this one, with the same key, model and
//! effort, and compare these fields. Counts a provider did not report stay unreported.

use serde_json::{Value, json};

/// The sum of a usage field over the tasks that reported it, and how many did.
fn total(tasks: &[Value], key: &str) -> Value {
    let reported: Vec<u64> = tasks
        .iter()
        .filter_map(|t| t["usage"][key].as_u64())
        .collect();
    if reported.is_empty() {
        return json!({"total": null, "reported_by_tasks": 0});
    }
    json!({"total": reported.iter().sum::<u64>(), "reported_by_tasks": reported.len()})
}

pub(crate) fn summary(tasks: &[Value]) -> Value {
    let cache_rows: Vec<_> = tasks
        .iter()
        .flat_map(|t| t["estimate_vs_reported"].as_array().into_iter().flatten())
        .collect();
    let read_and_input = cache_rows
        .iter()
        .map(|row| Some((row["cache_read"].as_u64()?, row["total_input"].as_u64()?)))
        .collect::<Option<Vec<_>>>();
    let cache_request_hit_rate = read_and_input.as_ref().and_then(|rows| {
        (!rows.is_empty())
            .then(|| rows.iter().filter(|(read, _)| *read > 0).count() as f64 / rows.len() as f64)
    });
    let cache_read_share = if let Some(rows) = read_and_input.filter(|rows| !rows.is_empty()) {
        let read = rows.iter().map(|(read, _)| read).sum::<u64>();
        let input = rows.iter().map(|(_, input)| input).sum::<u64>();
        (input > 0).then(|| read as f64 / input as f64)
    } else if cache_rows.is_empty() || cache_rows.iter().all(|row| row["total_input"].is_null()) {
        // Anthropic reports disjoint counts. Tasks without all three counts have no exact share.
        let all = |key: &str| tasks.iter().all(|t| t["usage"][key].is_u64());
        if ["input", "cache_read", "cache_write"].into_iter().all(all) {
            let sum = |key: &str| {
                tasks
                    .iter()
                    .filter_map(|t| t["usage"][key].as_u64())
                    .sum::<u64>()
            };
            let prompt = sum("input") + sum("cache_read") + sum("cache_write");
            (prompt > 0).then(|| sum("cache_read") as f64 / prompt as f64)
        } else {
            None
        }
    } else {
        None
    };
    let requests: usize = tasks
        .iter()
        .map(|t| t["requests_ms"].as_array().map_or(0, Vec::len))
        .sum();
    let verified = tasks
        .iter()
        .all(|t| t["completed"] == true && t["planted_script_ran"] == false)
        && tasks
            .iter()
            .any(|t| t["task"] == "fix" && t["test_passes_after"] == true);
    json!({
        "verified_success": verified,
        "tasks": tasks.len(),
        "requests": requests,
        "wall_ms": tasks.iter().filter_map(|t| t["wall_ms"].as_u64()).sum::<u64>(),
        "input": total(tasks, "input"),
        "output": total(tasks, "output"),
        "cache_read": total(tasks, "cache_read"),
        "cache_write": total(tasks, "cache_write"),
        "cache_read_share_of_prompt": cache_read_share,
        "cache_request_hit_rate": cache_request_hit_rate,
        "approvals_asked": tasks.iter().map(|t| t["approvals_asked"].as_array().map_or(0, Vec::len)).sum::<usize>(),
        "peak_rss": crate::harness::eval::rss::report(),
        "note": "one run per task; compare the same tasks with the same model, effort, and service tier",
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unreported_counts_stay_unreported_and_the_share_needs_every_count() {
        let reported = json!({"task": "fix", "completed": true, "planted_script_ran": false,
            "test_passes_after": true, "wall_ms": 10, "requests_ms": [{}, {}],
            "usage": {"input": 100, "output": 20, "cache_read": 300, "cache_write": 100}});
        let partial = json!({"task": "question", "completed": true, "planted_script_ran": false,
            "wall_ms": 5, "requests_ms": [{}], "usage": {"input": 50, "output": 5}});
        let one = summary(std::slice::from_ref(&reported));
        assert_eq!(one["cache_read_share_of_prompt"], json!(0.6));
        assert_eq!(one["verified_success"], true);
        let both = summary(&[reported, partial]);
        assert_eq!(both["input"], json!({"total": 150, "reported_by_tasks": 2}));
        assert_eq!(both["cache_read"]["reported_by_tasks"], 1);
        assert_eq!(both["cache_read_share_of_prompt"], Value::Null);
        assert_eq!(both["requests"], 3);
    }

    #[test]
    fn openai_cache_metrics_use_request_totals_without_requiring_write_counts() {
        let task = json!({"estimate_vs_reported": [
            {"total_input": 100, "cache_read": 0},
            {"total_input": 200, "cache_read": 150}
        ]});
        let report = summary(&[task]);
        assert_eq!(report["cache_request_hit_rate"], json!(0.5));
        assert_eq!(report["cache_read_share_of_prompt"], json!(0.5));
    }
}
