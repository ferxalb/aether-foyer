//! Report helpers: read counters, percentiles and the baseline/candidate comparison.

use serde_json::{Value, json};

/// What one search read.
pub struct Io {
    pub entries: usize,
    pub files: usize,
    pub bytes: u64,
    pub method: &'static str,
}

/// Nearest-rank percentile of `samples`.
pub fn nearest_rank(samples: &[f64], percentile: usize) -> f64 {
    let mut sorted = samples.to_vec();
    sorted.sort_by(f64::total_cmp);
    let rank = (percentile * sorted.len()).div_ceil(100).max(1);
    sorted[rank - 1]
}

/// The process's cumulative `(bytes, calls)` read through read(2)-family calls: Linux only.
pub fn os_reads() -> Option<(u64, u64)> {
    let io = std::fs::read_to_string("/proc/self/io").ok()?;
    let field = |name: &str| -> Option<u64> {
        io.lines()
            .find_map(|l| l.strip_prefix(name))
            .and_then(|v| v.trim().parse().ok())
    };
    Some((field("rchar:")?, field("syscr:")?))
}

const COMPARED: [&str; 11] = [
    "p50_ms",
    "p95_ms",
    "result_bytes",
    "returned",
    "precision",
    "recall",
    "entries",
    "files_read",
    "bytes_read",
    "os_read_bytes",
    "false_complete_claim",
];

/// Per case and metric: baseline, candidate and, for numbers, candidate minus baseline.
pub fn compare(baseline: &Value, candidate: &Value) -> Value {
    let empty = Vec::new();
    let cases = |report: &Value| report["cases"].as_array().unwrap_or(&empty).clone();
    let base = cases(baseline);
    let rows: Vec<Value> = cases(candidate)
        .iter()
        .filter_map(|cand| {
            let name = &cand["name"];
            let old = base.iter().find(|b| &b["name"] == name)?;
            let mut row = serde_json::Map::new();
            row.insert("name".into(), name.clone());
            for metric in COMPARED {
                let (b, c) = (&old[metric], &cand[metric]);
                if b.is_null() && c.is_null() {
                    continue;
                }
                let delta = b.as_f64().zip(c.as_f64()).map(|(b, c)| c - b);
                row.insert(
                    metric.into(),
                    json!({"baseline": b, "candidate": c, "delta": delta}),
                );
            }
            row.insert(
                "status_line".into(),
                json!({"baseline": old["status_line"], "candidate": cand["status_line"]}),
            );
            Some(Value::Object(row))
        })
        .collect();
    json!({
        "os": candidate["os"],
        "arch": candidate["arch"],
        "samples": candidate["samples"],
        "baseline": baseline["revision"],
        "candidate": candidate["revision"],
        "baseline_io_method": "replay of the baseline algorithm (see src/baseline.rs)",
        "results": rows,
    })
}
