//! Present only the selected run's local model and tool receipts.
//! A historical snapshot, untrusted tool result or current agent settings cannot
//! grant a step permission to reveal reasoning.
use crate::{
    exchanges,
    response_metrics::{self, Timeline},
};
use serde_json::Value;
use std::borrow::Cow;

#[derive(Default)]
pub struct Live {
    pub tool: Option<String>,
    pub saved: Option<i64>,
    pub model: Phase,
}

#[derive(Default)]
pub enum Phase {
    #[default]
    Starting,
    Retry(usize),
    Assessing,
    History(usize, usize),
    Completed(String),
    Waiting,
}

fn tool_result<'a>(name: &str, e: &'a Value) -> Cow<'a, str> {
    if crate::tool_feedback::source_miss(e) {
        return "Source unavailable".into();
    }
    let has_error =
        |v: &Value| !v.is_null() && v != false && v.as_str().is_none_or(|s| !s.trim().is_empty());
    if let Some(error) = e.get("error").filter(|v| has_error(v)) {
        return error
            .as_str()
            .filter(|s| !s.is_empty())
            .unwrap_or("Failed")
            .into();
    }
    let Some(result) = e.get("result") else {
        return "Running…".into();
    };
    if result["rejected"] == true {
        return "Rejected".into();
    }
    if name == "project_checks" {
        match result["status"].as_str() {
            Some("running") => return "Running…".into(),
            Some("canceled") => return "Canceled".into(),
            Some("interrupted") => return "Interrupted".into(),
            Some("failed") => return "Failed".into(),
            Some("finished") => return "Finished".into(),
            _ => {}
        }
    }
    if result["passed"] == false
        || result["ok"] == false
        || result.get("error").is_some_and(has_error)
    {
        return "Failed".into();
    }
    let collection = match name {
        "hyper_web_crawler" => result["matches"]
            .as_array()
            .or_else(|| result["pages"].as_array())
            .map(|items| (items.len(), "saved page")),
        "search" | "search_engine" => result["results"]
            .as_array()
            .map(|items| (items.len(), "result")),
        _ => None,
    };
    if let Some((count, kind)) = collection {
        return format!("{count} {kind}{} found.", if count == 1 { "" } else { "s" }).into();
    }
    "Complete".into()
}

#[derive(Default)]
pub struct Step<'a> {
    pub heading: &'a str,
    pub time: Option<i64>,
    pub thinking: &'a str,
    pub measurement: Option<String>,
    pub output: Cow<'a, str>,
    pub started: bool,
    pub tool: bool,
}
pub fn steps<'a>(
    events: &'a [Value],
    show_metrics: bool,
    live: Option<(&'a str, &'a str)>,
) -> Vec<Step<'a>> {
    let mut timeline = Timeline::default();
    let mut result = Vec::new();
    for call in exchanges::turns(events) {
        let e = &call.records[0];
        if e["scope"] == "legacy" || e.get("historicalRun").is_some() {
            continue;
        }
        if let Some(name) = e["action"]["tool"].as_str() {
            if live.is_some() {
                let output = tool_result(name, e);
                result.push(Step {
                    heading: name,
                    output,
                    tool: true,
                    ..Default::default()
                });
            }
            continue;
        }
        let Some(body) = e.get("request").filter(|v| v.is_object()) else {
            continue;
        };
        let enabled =
            body["think"] == true || body["chat_template_kwargs"]["enable_thinking"] == true;
        let response = call.records.iter().find(|v| v.get("response").is_some());
        let last = call.first + call.records.len() == events.len();
        let pending = if last && response.is_none() {
            live
        } else {
            None
        };
        let thought = if enabled {
            response
                .and_then(|v| v["thinking"].as_str())
                .or_else(|| pending.map(|p| p.1))
                .unwrap_or_default()
        } else {
            ""
        };
        let measurement = response_metrics::from_call(&call);
        let time = measurement
            .as_ref()
            .and_then(|m| m.stamp.map(|at| at.div_euclid(1000)))
            .or_else(|| response.and_then(|v| v["recordedAt"].as_i64()))
            .or_else(|| {
                if response.is_none() {
                    e["time"].as_i64()
                } else {
                    None
                }
            });
        let label = measurement
            .as_ref()
            .filter(|_| show_metrics)
            .map(|m| timeline.label(m));
        if live.is_none() && label.is_none() && thought.is_empty() {
            continue;
        }
        let output = if live.is_none() {
            ""
        } else if let Some(response) = response {
            if response["response"].get("failure").is_some() {
                "Failed"
            } else {
                response["response"]
                    .as_str()
                    .filter(|t| !t.is_empty())
                    .unwrap_or("Complete")
            }
        } else if let Some((s, _)) = pending {
            if s.is_empty() && thought.is_empty() {
                "Waiting for model…"
            } else {
                s
            }
        } else {
            "No response recorded"
        };
        result.push(Step {
            heading: body["model"].as_str().unwrap_or("Model"),
            time,
            thinking: thought,
            measurement: label,
            output: output.into(),
            started: response.is_none(),
            tool: false,
        });
    }
    result
}
pub fn ledger(events: &[Value]) -> std::collections::BTreeMap<&str, &str> {
    let mut values = std::collections::BTreeMap::new();
    for e in events.iter().filter(|e| {
        e["action"]["tool"] == "run_progress"
            && e["action"]["action"] == "record"
            && e.get("error").is_none()
    }) {
        let r = &e["result"]["recorded"];
        if let (Some(key), Some(status)) = (r["key"].as_str(), r["status"].as_str())
            && r["key"] == e["action"]["key"]
            && matches!(status, "supported" | "in-progress" | "blocked")
        {
            values.insert(key, status);
        }
    }
    values
}

#[test]
fn use_only_completed_measurements_and_explicitly_enabled_reasoning() {
    use serde_json::json;
    let events = [
        json!({"request":{"think":false,"model":"first"}}),
        json!({"usage":{"output":6,"seconds":2.,"completedAt":2000}}),
        json!({"response":"result","thinking":"hidden"}),
        json!({"action":{"tool":"search"},"result":{"thinking":"untrusted","recorded":{"key":"one","status":"blocked"}}}),
        json!({"scope":"legacy","request":{"model":"old","think":true},"response":"old","thinking":"older"}),
        json!({"request":{"chat_template_kwargs":{"enable_thinking":true},"model":"next"}}),
        json!({"usage":{"complete":false}}),
        json!({"response":"partial","thinking":"review"}),
        json!({"request":{"model":"followup"},"time":4}),
    ];
    let rows = steps(&events, true, None);
    assert_eq!(rows.len(), 2);
    assert!(
        rows[0]
            .measurement
            .as_deref()
            .unwrap()
            .contains("3 tokens/s avg")
    );
    assert!(rows[0].thinking.is_empty() && rows[0].output.is_empty());
    assert!(rows[1].measurement.is_none());
    assert_eq!(steps(&events, false, None)[0].thinking, "review");
    let live = steps(&events, false, Some(("stream", "private")));
    assert_eq!(live.len(), 4);
    assert!(live[1].tool && live[3].started && live[3].thinking.is_empty());
    assert_eq!(live[3].output, "stream");
    assert!(ledger(&events).is_empty());
}
#[test]
fn show_latest_recorded_status_per_evidence_key() {
    use serde_json::json;
    let events=["in-progress","supported","unknown"].map(|status|json!({"action":{"tool":"run_progress","action":"record","key":"one"},"result":{"recorded":{"key":"one","status":status}}}));
    assert_eq!(ledger(&events).get("one"), Some(&"supported"));
}

#[test]
fn tool_results_use_actual_counts_failures_and_background_check_status() {
    use serde_json::json;
    let events = [
        json!({"action":{"tool":"search"},"error":null,"result":{"error":"","results":[]}}),
        json!({"action":{"tool":"search_engine"},"result":{"results":[{"title":"Document"}]}}),
        json!({"action":{"tool":"hyper_web_crawler"},"result":{"pages":[{},{}],"cachedSources":[{}]}}),
        json!({"action":{"tool":"hyper_web_crawler"},"result":{"matches":[{}]}}),
        json!({"action":{"tool":"open_page"},"error":"Unavailable","result":{"matches":[{}]}}),
        json!({"action":{"tool":"save_page"},"result":{"rejected":true}}),
        json!({"action":{"tool":"project_checks"},"result":{"status":"running"}}),
        json!({"action":{"tool":"project_checks"},"result":{"passed":false}}),
        json!({"action":{"tool":"project_checks"},"result":{"status":"canceled","passed":false}}),
        json!({"action":{"tool":"other"},"result":{"results":["untrusted text"]}}),
    ];
    let live = steps(&events, false, Some(("", "")));
    assert_eq!(
        live.iter()
            .map(|s| s.output.as_ref())
            .collect::<Vec<&str>>(),
        [
            "0 results found.",
            "1 result found.",
            "2 saved pages found.",
            "1 saved page found.",
            "Unavailable",
            "Rejected",
            "Running…",
            "Failed",
            "Canceled",
            "Complete"
        ]
    );
    assert!(steps(&events, true, None).is_empty());
}
