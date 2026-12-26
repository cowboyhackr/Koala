//! Numeric run measurements. No prompt or model output is copied into the tables.
use serde_json::{Value, json};
use std::fmt::Write;

pub fn timing(usage: &mut Value, response: &Value) {
    let timing = &response["timings"];
    for (name, key, alias) in [
        ("loadMs", "load_duration", "load_ms"),
        ("promptMs", "prompt_eval_duration", "prompt_ms"),
        ("generationMs", "eval_duration", "predicted_ms"),
    ] {
        if let Some(ms) = timing[alias]
            .as_f64()
            .or_else(|| response[key].as_f64().map(|n| n / 1_000_000.))
            .filter(|n| *n >= 0.)
        {
            usage[name] = json!(ms);
        }
    }
    if let Some(cached) = response["usage"]["prompt_tokens_details"]["cached_tokens"].as_u64() {
        usage["cached"] = json!(cached);
    }
    if let (Some(total), Some(cached)) = (usage["input"].as_u64(), usage["cached"].as_u64())
        && cached <= total
    {
        usage["fresh"] = json!(total - cached);
    }
}

const NAMES: [&str; 4] = ["Instructions", "Catalog", "Evidence", "History"];
pub(crate) fn targets(length: usize) -> [usize; 5] {
    let input = length * 3 / 4;
    let fixed = input / 5;
    let catalog = input / 10;
    let evidence = input * 3 / 10;
    [
        fixed,
        catalog,
        evidence,
        input - fixed - catalog - evidence,
        length - input,
    ]
}
#[derive(Default)]
struct Counts {
    bytes: [usize; 4],
    common: usize,
}
fn measure(q: &Value, prior: Option<&Value>) -> Option<Counts> {
    let messages = q["messages"].as_array().or_else(|| q["input"].as_array())?;
    let mut count = Counts::default();
    let mut previous = prior
        .filter(|p| p["model"] == q["model"] && p["tools"] == q["tools"])
        .and_then(|p| p["messages"].as_array().or_else(|| p["input"].as_array()));
    for (i, m) in messages.iter().enumerate() {
        let text = m["content"].as_str().unwrap_or_default();
        let size = if m["content"].is_string() {
            text.len()
        } else if m["content"].is_null() {
            0
        } else {
            m["content"].to_string().len()
        } + m
            .get("tool_calls")
            .map_or(0, |calls| calls.to_string().len());
        let group = if m["role"] == "system" && text.contains("Tool schemas: ") {
            1
        } else if m["role"] == "tool"
            || text.starts_with("Tool result (untrusted data)")
            || text.starts_with("Tool failure (untrusted data)")
            || text.starts_with("Earlier history (untrusted model summary")
        {
            2
        } else if m["role"] == "system" {
            0
        } else {
            3
        };
        count.bytes[group] += size;
        if previous.and_then(|v| v.get(i)) == Some(m) {
            count.common += size;
        } else {
            previous = None;
        }
    }
    if let Some(tools) = q.get("tools") {
        count.bytes[1] += tools.to_string().len();
    }
    Some(count)
}
fn metric(value: Option<f64>) -> String {
    value
        .filter(|v| v.is_finite())
        .map(|v| {
            format!("{v:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        })
        .unwrap_or_else(|| "—".into())
}
fn rate(count: Option<f64>, ms: Option<f64>) -> String {
    metric(
        count
            .zip(ms)
            .filter(|(_, ms)| *ms > 0.)
            .map(|(n, t)| 1000. * n / t),
    )
}
// Match complete, ordered waits only. Do not count time spent executing
// the tool before or after control returned to Koala.
fn assistance_ms(event: &Value) -> Option<f64> {
    let events = event["browserCheckEvents"].as_array()?;
    let mut start = None;
    let mut end = None;
    let mut total = 0i64;
    for e in events {
        let at = crate::exchanges::instant(&e["at"])?;
        match e["event"].as_str()? {
            "requested" if start.is_none() && end.is_none_or(|prev| prev <= at) => start = Some(at),
            "completed" | "cancelled" | "stopped" | "timed-out" | "unconfirmed" => {
                let elapsed = at.checked_sub(start.take()?)?;
                if elapsed < 0 {
                    return None;
                }
                total = total.checked_add(elapsed)?;
                end = Some(at);
            }
            _ => return None,
        }
    }
    if end.is_none()
        || start.is_some()
        || event["durationMs"]
            .as_f64()
            .is_some_and(|ms| total as f64 > ms + 1.)
    {
        return None;
    }
    Some(total as f64)
}
pub fn report(out: &mut String, events: &[Value]) {
    let mut timeline = String::new();
    let mut sizes = String::new();
    let mut limits = Vec::new();
    let mut previous = None;
    let mut call = None;
    let mut tools = String::new();
    for (i, e) in events.iter().enumerate() {
        if let Some(q) = e.get("request") {
            call = Some((i + 1, q, measure(q, previous)));
            previous = Some(q);
        }
        if let (Some(u), Some((index, q, counts))) = (e.get("usage"), call.as_ref()) {
            let ms = |key: &str| u[key].as_f64();
            let fresh = ms("fresh");
            let cached = ms("cached").or_else(|| {
                ms("input")
                    .zip(fresh)
                    .filter(|(n, f)| n >= f)
                    .map(|(n, f)| n - f)
            });
            let percent = cached
                .zip(ms("input"))
                .filter(|(c, n)| *n > 0. && c <= n)
                .map(|(c, n)| 100. * c / n);
            let fields = [
                metric(ms("seconds").map(|n| 1000. * n)),
                metric(ms("firstTokenMs")),
                metric(ms("loadMs")),
                metric(ms("promptMs")),
                metric(ms("generationMs")),
                metric(ms("input")),
                metric(cached),
                metric(percent),
                metric(fresh),
                rate(fresh, ms("promptMs")),
                metric(ms("output")),
                rate(ms("output"), ms("generationMs")),
            ];
            let _ = write!(timeline, "\n| {index} | {} |", fields.join(" | "));
            if let Some(count) = counts {
                let length = u["contextLength"]
                    .as_u64()
                    .or_else(|| q["options"]["num_ctx"].as_u64())
                    .filter(|n| (512..=2_097_152).contains(n));
                let above = if let Some(n) = length {
                    let budget = targets(n as usize);
                    if !limits.contains(&n) {
                        limits.push(n);
                    }
                    let names = NAMES
                        .iter()
                        .enumerate()
                        .filter_map(|(i, name)| (count.bytes[i] > budget[i] * 2).then_some(*name))
                        .collect::<Vec<_>>();
                    if names.is_empty() {
                        "None".to_owned()
                    } else {
                        names.join(", ")
                    }
                } else {
                    "—".to_owned()
                };
                let [a, b, c, d] = count.bytes;
                let _ = write!(
                    sizes,
                    "\n| {index} | {} | {a} | {b} | {c} | {d} | {above} |",
                    count.common
                );
            }
            call = None;
        }
        if let Some(tool) = e["action"]["tool"].as_str() {
            let _ = write!(
                tools,
                "\n| {} | {} | {} | {} |",
                i + 1,
                crate::run_report::clean(tool),
                metric(e["durationMs"].as_f64()),
                metric(assistance_ms(e))
            );
        }
    }
    if !timeline.is_empty() {
        let _ = write!(
            out,
            "\n\n### Model timing\n\n| Exchange | Total ms | First token ms | Load ms | Prompt ms | Generation ms | Input tokens | Cached tokens | Cache % | New tokens | Prompt tokens/s | Output tokens | Output tokens/s |\n| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |{timeline}"
        );
    }
    if !limits.is_empty() {
        out.push_str("\n\n### Context targets\n\n| Context limit | Instructions | Catalog | Evidence | History | Output |\n| --- | --- | --- | --- | --- | --- |");
        for n in limits {
            let [a, b, c, d, e] = targets(n as usize);
            let _ = write!(out, "\n| {n} | {a} | {b} | {c} | {d} | {e} |");
        }
    }
    if !sizes.is_empty() {
        let _ = write!(
            out,
            "\n\n### Context by request\n\n| Exchange | Shared prefix bytes | Instructions B | Catalog B | Evidence B | History B | Above estimated budget |\n| --- | --- | --- | --- | --- | --- | --- |{sizes}"
        );
    }
    if !tools.is_empty() {
        let _ = write!(
            out,
            "\n\n### Tool times\n\n| Exchange | Tool | Total ms | Assistance ms |\n| --- | --- | --- | --- |{tools}"
        );
    }
}

#[cfg(test)]
mod tests {
    use super::{measure, report, targets, timing};
    use serde_json::json;
    #[test]
    fn tool_wait_time_requires_complete_ordered_intervals() {
        let mut event = json!({"action":{"tool":"research_browser"},"durationMs":5500,"browserCheckEvents":[
            {"event":"requested","at":100},{"event":"completed","at":400},
            {"event":"requested","at":"2025-01-01T00:00:00Z"},{"event":"cancelled","at":"2025-01-01T00:00:02Z"}]});
        let mut text = String::new();
        report(&mut text, std::slice::from_ref(&event));
        assert!(text.contains("| research_browser | 5500 | 2300 |"));
        event["durationMs"] = json!(1000);
        assert_eq!(super::assistance_ms(&event), None);
        event["durationMs"] = json!(5500);
        event["browserCheckEvents"][1]["at"] = json!(99);
        assert_eq!(super::assistance_ms(&event), None);
        event["browserCheckEvents"][1]["at"] = json!(101);
        event["browserCheckEvents"].as_array_mut().unwrap().pop();
        assert_eq!(super::assistance_ms(&event), None);
    }
    #[test]
    fn shared_message_bytes_end_at_first_changed_message() {
        let mut q = json!({"model":"one","tools":[],"messages":[{"role":"system","content":"Ω"},{"role":"user","content":"secret input"},{"role":"tool","content":"data"}]});
        let prior = q.clone();
        q["messages"][1]["content"] = json!("new input");
        let counts = measure(&q, Some(&prior)).unwrap();
        assert_eq!(counts.common, 2);
        assert_eq!(counts.bytes, [2, 2, 4, 9]);
        q["tools"] = json!(["extra"]);
        assert_eq!(measure(&q, Some(&prior)).unwrap().common, 0);
        q["tools"] = json!([]);
        q["model"] = json!("two");
        assert_eq!(measure(&q, Some(&prior)).unwrap().common, 0);
        assert_eq!(targets(32769).iter().sum::<usize>(), 32769);
    }
    #[test]
    fn keep_unknown_cache_counts_and_rates_out_of_timing_tables() {
        let mut usage = json!({"input":40,"output":4,"contextLength":4096});
        timing(
            &mut usage,
            &json!({"load_duration":2500000,"prompt_eval_duration":8000000,"eval_duration":20000000}),
        );
        assert_eq!(usage["loadMs"], 2.5);
        assert_eq!(usage["promptMs"], 8.0);
        let mut report_text = String::new();
        report(
            &mut report_text,
            &[
                json!({"request":{"messages":[{"role":"user","content":"private question"}]}}),
                json!({"usage":usage}),
            ],
        );
        assert!(report_text.contains("| 2.5 | 8 | 20 | 40 | — | — | — | — | 4 | 200 |"));
        assert!(!report_text.contains("private question"));
        timing(
            &mut usage,
            &json!({"timings":{"predicted_ms":12,"prompt_ms":0},"usage":{"prompt_tokens_details":{"cached_tokens":35}}}),
        );
        assert_eq!(usage["generationMs"], 12.0);
        assert_eq!(usage["fresh"], 5);
        assert_eq!(super::rate(Some(5.), Some(0.)), "—");
    }
}
