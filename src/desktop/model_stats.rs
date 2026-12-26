use super::{Context, Desktop, View, engine};
use serde_json::Value;
use std::{
    collections::VecDeque,
    sync::Mutex,
    time::{Duration, Instant},
};

fn canonical(name: &str) -> String {
    if name
        .rsplit('/')
        .next()
        .is_some_and(|part| part.contains(':'))
    {
        name.to_string()
    } else {
        format!("{name}:latest")
    }
}
pub fn loaded(models: &Value, name: &str) -> Value {
    let key = canonical(name);
    models
        .as_array()
        .into_iter()
        .flatten()
        .find(|m| {
            ["name", "model"]
                .iter()
                .any(|k| m[*k].as_str().is_some_and(|s| canonical(s) == key))
        })
        .cloned()
        .unwrap_or_default()
}

#[derive(Default)]
struct Rates(VecDeque<((String, String), Measurement)>);
#[derive(Clone, Copy)]
struct Measurement {
    speed: f64,
    finished: i64,
}
impl Rates {
    fn record(&mut self, server: &str, model: &str, response: &Value) {
        if response["done"] != true
            || !response["error"].is_null()
            || !(response["done_reason"].is_null()
                || matches!(
                    response["done_reason"].as_str(),
                    Some("stop" | "tool_calls")
                ))
        {
            return;
        }
        let key = (server.to_owned(), canonical(model));
        self.0.retain(|(k, _)| *k != key);
        if let (Some(tokens), Some(ns)) = (
            response["eval_count"].as_u64(),
            response["eval_duration"].as_u64().filter(|n| *n != 0),
        ) {
            self.0.push_front((
                key,
                Measurement {
                    speed: tokens as f64 * 1e9 / ns as f64,
                    finished: crate::store::now(),
                },
            ));
            self.0.truncate(100);
        }
    }
    fn lookup(&self, server: &str, model: &str) -> Option<Measurement> {
        let key = (server.to_owned(), canonical(model));
        self.0.iter().find(|(k, _)| *k == key).map(|(_, v)| *v)
    }
}
// The shared streaming and single-response clients record numbers only.
// The cache is bounded and never written to the profile.
static RATES: Mutex<Rates> = Mutex::new(Rates(VecDeque::new()));
pub fn record(server: &str, model: &str, response: &Value) {
    if let Ok(mut rates) = RATES.lock() {
        rates.record(server, model, response);
    }
}
pub fn count(tokens: u64) -> String {
    format!("{} tokens", group_count(tokens))
}
fn group_count(n: u64) -> String {
    let text = n.to_string();
    let mut shown = String::new();
    for (i, c) in text.chars().enumerate() {
        if i > 0 && (text.len() - i).is_multiple_of(3) {
            shown.push(',');
        }
        shown.push(c);
    }
    shown
}
pub fn number(value: f64, unit: &str) -> String {
    format!("{} {unit}", format!("{value:.1}").trim_end_matches(".0"))
}

pub fn benchmark_values(report: &Value) -> [(&'static str, String); 6] {
    let amount = |key: &str, factor: f64, unit: &str| {
        report[key]
            .as_f64()
            .map(|v| number(v * factor, unit).trim().to_owned())
            .unwrap_or_else(|| "Not reported".to_owned())
    };
    [
        (
            "Tasks passed",
            format!(
                "{} / {}",
                report["passed"],
                report["samples"].as_array().map_or(0, Vec::len)
            ),
        ),
        (
            "Tool accuracy",
            format!("{} / {}", report["toolsCorrect"], report["toolCount"]),
        ),
        (
            "Est. tasks/hour",
            report["tasksPerHour"]
                .as_f64()
                .filter(|v| *v >= 0. && *v < u64::MAX as f64)
                .map(|v| group_count(v.round() as u64))
                .unwrap_or_else(|| "Not reported".into()),
        ),
        (
            "Total time",
            format!(
                "{:.2} s",
                report["elapsed"].as_f64().unwrap_or_default() / 1000.
            ),
        ),
        ("Output tokens/s", amount("tokensPerSecond", 1., "")),
        ("Model memory", amount("memoryBytes", 1. / 1048576., "MiB")),
    ]
}
#[derive(Default)]
pub struct Snapshot {
    key: Option<(String, String)>,
    sequence: u64,
    pending: bool,
    checked: Option<Instant>,
    value: Value,
    error: Option<String>,
}
impl Snapshot {
    fn finish(&mut self, ticket: u64, result: crate::store::Result<Value>) -> bool {
        if self.sequence != ticket {
            return false;
        }
        self.pending = false;
        self.checked = Some(Instant::now());
        match result {
            Ok(data) => {
                self.value = data;
                self.error = None;
            }
            Err(message) => {
                self.value = Value::Null;
                self.error = Some(message);
            }
        }
        true
    }
}
impl Desktop {
    pub fn stats_error(&self) -> Option<&str> {
        let key = self.stats_key()?;
        let s = &self.panel.stats;
        if s.key.as_ref() != Some(&key) {
            return None;
        }
        s.error.as_deref()
    }
    pub fn speed_time(&self) -> Option<String> {
        let (server, model) = self.stats_key()?;
        let s = &self.panel.stats;
        if s.error.is_some()
            || s.checked.is_none()
            || s.key.as_ref() != Some(&(server.clone(), model.clone()))
        {
            return None;
        }
        let rate = RATES.lock().ok()?.lookup(&server, &model)?;
        Some(format!(
            "Last completed response · {}",
            crate::views::stamp(rate.finished)
        ))
    }
    #[cfg(feature = "snapshots")]
    pub fn sample_stats_failure(&mut self) {
        let key = self.stats_key();
        self.panel.stats = Snapshot {
            key,
            ..Default::default()
        };
        self.panel.stats.finish(
            0,
            Err("Cannot connect to the model server. Check Settings.".into()),
        );
    }

    fn stats_key(&self) -> Option<(String, String)> {
        if self.view != View::Model || self.data.model.is_empty() {
            return None;
        }
        Some((self.data.selected_server().ok()?, self.data.model.clone()))
    }
    #[cfg(feature = "snapshots")]
    pub fn sample_stats(&mut self) {
        let (server, name) = self.stats_key().unwrap();
        record(
            &server,
            &name,
            &serde_json::json!({"done":true,"eval_duration":2000000000_u64,"eval_count":61}),
        );
        self.panel.stats = Snapshot {
            key: Some((server, name)),
            value: serde_json::json!({"size":8589934592_u64,"context_length":32768}),
            checked: Some(Instant::now()),
            ..Default::default()
        };
    }
    pub fn model_values(&self) -> [String; 3] {
        let Some((server, model)) = self.stats_key() else {
            return std::array::from_fn(|_| "No model selected".into());
        };
        let rate = RATES.lock().ok().and_then(|r| r.lookup(&server, &model));
        let snapshot = &self.panel.stats;
        let stats = &snapshot.value;
        if snapshot.key.as_ref() != Some(&(server, model)) || snapshot.checked.is_none() {
            return std::array::from_fn(|_| "Loading…".into());
        }
        if snapshot.error.is_some() {
            return std::array::from_fn(|_| "Unavailable".into());
        }
        let missing = if stats.is_null() {
            "Not loaded"
        } else {
            "Not reported"
        };
        let speed = rate
            .map(|v| number(v.speed, "tokens/s"))
            .unwrap_or_else(|| "No measurement".into());
        [
            stats["context_length"]
                .as_u64()
                .map(count)
                .unwrap_or_else(|| missing.into()),
            stats["size"]
                .as_u64()
                .map(|n| number(n as f64 / 1073741824., "GiB"))
                .unwrap_or_else(|| missing.into()),
            speed,
        ]
    }
    pub fn refresh_stats(&mut self, force: bool, cx: &mut Context<Self>) {
        let key = self.stats_key();
        let s = &mut self.panel.stats;
        if s.key != key {
            *s = Snapshot {
                key: key.clone(),
                sequence: s.sequence.wrapping_add(1),
                ..Default::default()
            };
        }
        let Some((server, model)) = key else {
            return;
        };
        if cfg!(any(test, feature = "snapshots"))
            || s.pending
            || !force
                && s.checked
                    .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return;
        }
        if !matches!(engine::endpoint(&server, false), Ok((_, false))) {
            s.finish(s.sequence, Ok(serde_json::json!({})));
            return;
        }
        s.pending = true;
        s.sequence = s.sequence.wrapping_add(1);
        let ticket = s.sequence;
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(engine::stats(&server, &model));
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |d, cx| {
                let s = &mut d.panel.stats;
                if s.finish(ticket, result) {
                    cx.notify();
                }
            });
        })
        .detach();
    }
}

#[test]
fn uses_only_measured_generation_for_the_selected_server_and_model() {
    use serde_json::json;
    let mut rates = Rates::default();
    let name = "registry:8000/models/small";
    let event = json!({"done":true,"eval_count":25,"eval_duration":2000000000_u64});
    rates.record("local", name, &event);
    assert_eq!(
        rates
            .lookup("local", &format!("{name}:latest"))
            .map(|r| r.speed),
        Some(12.5)
    );
    assert_eq!(rates.lookup("other", name).map(|r| r.speed), None);
    assert_eq!(rates.lookup("local", "small").map(|r| r.speed), None);
    rates.record("local", name, &json!({"done":false}));
    rates.record(
        "local",
        name,
        &json!({"done":true,"done_reason":"cancelled","eval_count":2,"eval_duration":800}),
    );
    assert_eq!(rates.lookup("local", name).map(|r| r.speed), Some(12.5));
    rates.record(
        "local",
        name,
        &json!({"done":true,"eval_count":50,"eval_duration":0}),
    );
    assert_eq!(rates.lookup("local", name).map(|r| r.speed), None);
    assert_eq!(
        loaded(
            &json!([{"name":"sample:latest","context_length":8192}]),
            "sample"
        )["context_length"],
        8192
    );
    assert_eq!(count(131072), "131,072 tokens");
}

#[cfg(all(test, feature = "snapshots"))]
#[gpui::test]
fn model_statistics_do_not_show_stale_speeds_or_failure_after_switch(
    cx: &mut crate::TestAppContext,
) {
    let (app, cx) = cx.add_window_view(Desktop::new);
    app.update_in(cx, |d, _, cx| {
        d.data.model = "stats-demo".into();
        d.go(View::Model);
        d.sample_stats();
        assert_eq!(
            d.model_values(),
            ["32,768 tokens", "8 GiB", "30.5 tokens/s"]
        );
        assert!(d.speed_time().is_some());
        let ticket = d.panel.stats.sequence;
        assert!(d.panel.stats.finish(ticket, Err("Unavailable.".into())));
        assert_eq!(d.model_values(), ["Unavailable"; 3]);
        assert_eq!(d.stats_error(), Some("Unavailable."));
        assert!(d.speed_time().is_none());
        d.data.model = "other-stats-demo".into();
        d.refresh_stats(false, cx);
        assert!(!d.panel.stats.finish(ticket, Err("Late failure.".into())));
        assert_eq!(d.stats_error(), None);
        assert_eq!(d.model_values(), ["Loading…"; 3]);
        let new = d.panel.stats.sequence;
        assert!(d.panel.stats.finish(new, Ok(Value::Null)));
        assert_eq!(
            d.model_values(),
            ["Not loaded", "Not loaded", "No measurement"]
        );
        assert!(d.speed_time().is_none());
        assert!(d.panel.stats.finish(new, Ok(serde_json::json!({}))));
        assert_eq!(
            d.model_values(),
            ["Not reported", "Not reported", "No measurement"]
        );
    });
}
