//! Per-response measurements for the transcript. No estimates from message text.
use crate::{
    exchanges::{self, Turn, instant},
    store::{Chat, Message},
};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Clone, Serialize, Deserialize)]
pub struct Measurement {
    pub(crate) stamp: Option<i64>,
    completed: Option<i64>,
    rate: Option<f64>,
    average: bool,
    has_previous: bool,
    gap: Option<u64>,
}

pub fn saved(value: &Value) -> Option<Vec<Measurement>> {
    Some(
        value
            .as_array()?
            .iter()
            .filter(|m| m.is_object())
            .map(|m| Measurement {
                stamp: instant(&m["timestamp"]),
                completed: instant(&m["completedAt"]),
                rate: m["tokensPerSecond"].as_f64().filter(|r| *r >= 0.),
                average: m["average"] == true,
                has_previous: m["hasPrevious"] == true,
                gap: m["sinceLastResponseMs"].as_u64(),
            })
            .collect(),
    )
}

pub(crate) fn from_call(t: &Turn<'_>) -> Option<Measurement> {
    if !t.model() {
        return None;
    }
    if t.records.iter().any(|v| v["usage"]["complete"] == false) {
        return None;
    }
    let usage = t.usage();
    let usage = usage.as_deref().unwrap_or(&Value::Null);
    let mut completed = instant(&usage["completedAt"]);
    let mut generation = usage["generationMs"].as_f64();
    let mut server_time = None;
    if t.archived.is_some() {
        let r = &t.records[0]["response"];
        let last = r.get("finalEvent").filter(|v| v.is_object()).or_else(|| {
            r["events"]
                .as_array()?
                .iter()
                .rev()
                .find(|v| v["done"] == true)
        });
        if !last.is_some_and(|e| e["done"] == true)
            && !(instant(&r["receivedAt"]).is_some()
                && r["text"].as_str().is_some_and(|s| !s.is_empty()))
        {
            return None;
        }
        completed = t.recorded_ms(false);
        generation = last
            .and_then(|e| e["eval_duration"].as_f64())
            .map(|v| v / 1_000_000.);
        server_time = last.and_then(|e| instant(&e["created_at"]));
    } else {
        let response = t
            .records
            .iter()
            .find(|v| v.get("response").is_some() && v["response"]["failure"].is_null())?;
        completed = completed.or_else(|| response["recordedAt"].as_i64()?.checked_mul(1000));
    }
    let generation = generation.filter(|v| *v > 0.);
    let duration = generation.or_else(|| t.elapsed()).filter(|v| *v > 0.);
    let rate = usage["output"]
        .as_u64()
        .zip(duration)
        .map(|(n, ms)| n as f64 * 1000. / ms)
        .filter(|v| v.is_finite());
    Some(Measurement {
        stamp: completed.or(server_time),
        completed,
        rate,
        average: generation.is_none(),
        has_previous: false,
        gap: None,
    })
}

pub fn speed(n: f64) -> String {
    let s = format!("{n:.1}");
    s.strip_suffix(".0").unwrap_or(&s).to_owned()
}
fn duration(ms: u64) -> String {
    match ms {
        0..1000 => format!("{ms} ms"),
        1000..10000 => format!("{:.2} s", ms as f64 / 1000.),
        10000..60000 => format!("{:.1} s", ms as f64 / 1000.),
        _ => format!("{} min {} s", ms / 60000, ms / 1000 % 60),
    }
}

#[derive(Default)]
pub struct Timeline {
    previous: Option<i64>,
    seen: bool,
}
impl Timeline {
    pub(crate) fn label(&mut self, m: &Measurement) -> String {
        let stamp = m
            .stamp
            .map(|v| crate::agent_overview::response_time(v.div_euclid(1000)))
            .unwrap_or_else(|| "Time not recorded".to_owned());
        let rate = m
            .rate
            .map(|v| {
                format!(
                    "{} tokens/s{}",
                    speed(v),
                    if m.average { " avg" } else { "" }
                )
            })
            .unwrap_or_else(|| "Tokens/s unavailable".into());
        let interval = if m.has_previous {
            m.gap
        } else {
            self.previous
                .zip(m.completed)
                .and_then(|(a, b)| (b >= a).then(|| b.abs_diff(a)))
        };
        let gap = if !self.seen && !m.has_previous {
            "No previous response".to_string()
        } else if let Some(ms) = interval {
            format!("Since last response: {}", duration(ms))
        } else {
            "Since last response unavailable".to_string()
        };
        self.previous = m.completed;
        self.seen = true;
        format!("{stamp} · {rate} · {gap}")
    }
    pub fn rows(&mut self, chat: &Chat, m: &Message) -> Vec<String> {
        let rows: Vec<_> = if let Some(saved) = &m.response_metrics {
            saved.iter().map(|v| self.label(v)).collect()
        } else {
            m.event_range
                .and_then(|[a, b]| chat.events.get(a..b))
                .map(|events| {
                    exchanges::inspector(events)
                        .iter()
                        .filter_map(from_call)
                        .map(|v| self.label(&v))
                        .collect()
                })
                .unwrap_or_default()
        };
        if rows.is_empty() && !m.incomplete {
            self.previous = None;
            self.seen = true
        }
        rows
    }
}

#[test]
fn separate_completion_clock_from_generation_and_tools() {
    use serde_json::json;
    let mut chat = Chat {
        events: vec![
            json!({"request":{}}),
            json!({"usage":{"output":4,"seconds":2.0,"generationMs":500,"completedAt":1001}}),
            json!({"response":"first"}),
            json!({"action":{"tool":"search"},"result":{"output":300}}),
            json!({"request":{}}),
            json!({"usage":{"output":10,"seconds":2.0,"completedAt":2401}}),
            json!({"response":"second"}),
            json!({"request":{}}),
        ],
        ..Default::default()
    };
    let mut message = Message {
        event_range: Some([0, 8]),
        ..Default::default()
    };
    let mut timeline = Timeline::default();
    let rows = timeline.rows(&chat, &message);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].ends_with("8 tokens/s · No previous response"));
    assert!(rows[1].ends_with("5 tokens/s avg · Since last response: 1.40 s"));
    chat.events.push(json!({"historicalRun":{"exchanges":[
        {"kind":"Model","startedAt":2501,"finishedAt":2701,"response":{"finalEvent":{"done":true,"eval_count":3,"eval_duration":100000000}}},
        {"kind":"Goal assessment","startedAt":2701,"finishedAt":2651,"response":{"finalEvent":{"done":true,"eval_count":20}}},
        {"kind":"Model","response":{"events":[{"done":false}]}}
    ]}}));
    message.event_range = Some([8, 9]);
    let rows = timeline.rows(&chat, &message);
    assert_eq!(rows.len(), 2);
    assert!(rows[0].ends_with("30 tokens/s · Since last response: 300 ms"));
    assert!(rows[1].ends_with("Tokens/s unavailable · Since last response unavailable"));
    message.event_range = Some([9, 2]);
    assert!(timeline.rows(&chat, &message).is_empty());
}

#[test]
fn metrics_switch_changes_only_display_preferences() {
    let mut store = crate::store::Store::default();
    store.new_chat("a".into(), String::new());
    store.chats[0].options = Some([true, false, true, false]);
    store.new_chat(String::new(), "b".into());
    store.set_metrics(true);
    assert_eq!(store.current_options(), [false, false, false, true]);
    assert_eq!(store.chats[1].options, Some([true, false, true, true]));
    store.set_metrics(false);
    assert_eq!(store.chats[1].options, Some([true, false, true, false]));
}
