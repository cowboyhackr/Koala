mod diagnostics;
mod imported;
use crate::store::{Chat, Message};
use serde_json::Value;
use time::{OffsetDateTime, format_description::well_known::Rfc3339};

// Keep the worker's stop flag for prompt cancellation. Only the desktop
// knows why it was set. Preserve the first cause if shutdown follows a stop.
#[derive(Clone, Copy)]
pub(super) enum StopCause {
    Control,
    Shutdown,
    Access,
    Save,
    Page,
}
impl StopCause {
    pub(super) fn record(self) -> Value {
        let (source, reason) = match self {
            Self::Control => ("stop_control", "The Stop control ended the run."),
            Self::Shutdown => ("shutdown", "Koala closed during the run."),
            Self::Access => ("scope_change", "Access changed during the run."),
            Self::Save => (
                "checkpoint_save",
                "Koala could not save the run checkpoint.",
            ),
            Self::Page => ("page_change", "The saved page changed during review."),
        };
        serde_json::json!({"source":source,"reason":reason})
    }
}

impl crate::Pending {
    pub(super) fn cancel(&self, cause: StopCause) {
        if !self.stop.load(std::sync::atomic::Ordering::Acquire) {
            self.stop_cause.set(Some(cause));
            self.stop.store(true, std::sync::atomic::Ordering::Release);
        }
    }
}
const UNKNOWN_STOP: &str = "Koala received a stop signal. This run did not record its source.";

#[derive(Default)]
struct Exchange {
    request: Option<usize>,
    response: Option<usize>,
    tool: Option<usize>,
    stream: Option<usize>,
}

impl Chat {
    pub(super) fn failure_index(&self) -> Option<usize> {
        if self.error.is_empty() {
            return None;
        }
        self.events
            .len()
            .checked_sub(1)
            .filter(|&i| self.events[i]["error"] == self.error)
    }
    pub(super) fn saved_failure_index(&self, m: &Message) -> Option<usize> {
        let [first, end] = m.event_range?;
        let i = end.checked_sub(1)?;
        if !m.incomplete || m.saved_error.is_empty() || first > i {
            return None;
        }
        let event = self.events.get(i)?;
        if event["historicalRun"].is_object()
            && (first != i
                || event["scope"] != "legacy"
                || event["historicalRun"]["status"] != "failed")
        {
            return None;
        }
        (self.error_at(i)? == m.saved_error).then_some(i)
    }

    fn owns_event(&self, e: &Value) -> bool {
        for (key, expected) in [
            ("chat", self.id.as_str()),
            ("agent", self.agent.as_str()),
            ("project", self.project.as_str()),
            (
                "scope",
                if self.agent.is_empty() {
                    "project"
                } else {
                    "agent"
                },
            ),
        ] {
            if !e[key].is_null() && e[key] != expected {
                return false;
            }
        }
        true
    }
    fn turn_start(&self, index: usize) -> usize {
        let mut start = 0;
        for [a, b] in self.messages.iter().filter_map(|m| m.event_range) {
            if b <= index {
                start = start.max(b);
            } else if a <= index {
                start = start.max(a);
            }
        }
        start
    }
    // Requests may contain prompts, credentials or prior mail. Only use the
    // model name. Stop at the first action, request, retry or turn boundary.
    fn exchange_at_failure(&self, index: usize) -> Exchange {
        let mut result = Exchange::default();
        let Some(error) = self.events.get(index) else {
            return result;
        };
        if error.get("phase").is_some() {
            return result;
        }
        let start = self
            .turn_start(index)
            .max(error["firstEvent"].as_u64().unwrap_or_default() as usize);
        for i in (start..=index).rev() {
            let e = &self.events[i];
            if !self.owns_event(e) {
                return Exchange::default();
            }
            if i != index && (e.get("error").is_some() || e.get("retry").is_some()) {
                break;
            }
            if e.get("action").is_some() {
                if result.response.is_none() {
                    result.tool = Some(i);
                }
                break;
            }
            if e["modelStream"].is_object() {
                if result.stream.is_some() || result.response.is_none() {
                    break;
                }
                result.stream = Some(i);
            }
            if e.get("response").is_some() {
                if result.response.is_some() {
                    break;
                }
                result.response = Some(i);
            }
            if e.get("request").is_some() {
                result.request = Some(i);
                break;
            }
        }
        result
    }
    pub(super) fn response_label(&self, index: usize) -> String {
        let Some(text) = self.events.get(index).and_then(|e| e["response"].as_str()) else {
            return String::new();
        };
        // Request ordinals belong to one run. A saved error can carry the
        // boundary even when no assistant message was committed.
        let mut start = self.turn_start(index);
        if let Some(i) = self.failure_index()
            && self.exchange_at_failure(i).response == Some(index)
            && let Some(first) = self.events[i]["firstEvent"]
                .as_u64()
                .and_then(|v| usize::try_from(v).ok())
        {
            start = start.max(first);
        }
        let mut parts = Vec::new();
        let Some(events) = self.events.get(start..index) else {
            return String::new();
        };
        let mut requests = events.iter().enumerate().filter(|(_, e)| {
            e["request"].is_object() && e.get("snapshotOf").is_none() && self.owns_event(e)
        });
        if let Some((n, e)) = requests.next_back()
            && events[n + 1..].iter().all(|v| {
                ["response", "error", "action", "retry", "historicalRun"]
                    .iter()
                    .all(|k| v.get(*k).is_none())
            })
            && self.events[start + n..=index]
                .iter()
                .all(|v| self.owns_event(v))
        {
            let r = &e["request"];
            if let Some(model) = r["model"]
                .as_str()
                .or_else(|| r["body"]["model"].as_str())
                .filter(|s| !s.is_empty())
            {
                parts.push(model.to_owned());
            }
            parts.push(format!("Model turn {}", requests.count() + 1));
        }
        if text.is_empty() {
            parts.push("Empty response".into());
        }
        parts.join(" · ")
    }

    // Older versions recorded only the terminal flag. A partial reply is
    // diagnostic data, never the cause of cancellation or a completed answer.
    pub(crate) fn agent_stop(&self) -> Option<&str> {
        if self.agent.is_empty() || self.error != "Stopped." {
            return None;
        }
        let i = self.failure_index()?;
        let e = &self.events[i];
        if e.get("action").is_some()
            || e.get("phase").is_some()
            || e.get("historicalRun").is_some()
            || i < self.checkpoint.first_event
        {
            return None;
        }
        match e["failure"]["source"].as_str() {
            Some("stop_control" | "shutdown") => e["failure"]["reason"].as_str(),
            None if e.get("failure").is_none() && e["firstEvent"].is_u64() => Some(UNKNOWN_STOP),
            _ => None,
        }
    }

    pub(super) fn failed_response(&self) -> Option<usize> {
        let idx = self.exchange_at_failure(self.failure_index()?).response?;
        self.events[idx]["response"].is_string().then_some(idx)
    }

    fn failure_reason(&self, i: usize, response: Option<usize>) -> &str {
        let event = &self.events[i];
        imported::time_limit(&event["error"])
            .or_else(|| event["failure"]["reason"].as_str())
            .or_else(|| (event["error"] == "Stopped.").then_some(UNKNOWN_STOP))
            .or_else(|| self.events[response?]["response"]["failure"]["reason"].as_str())
            .unwrap_or(imported::UNKNOWN)
    }
    pub fn imported_reason(&self, i: usize) -> Option<&str> {
        let run = &self.events.get(i)?["historicalRun"];
        let error = run["error"].as_str()?;
        let why = imported::reason(run);
        (!error.is_empty() && error != why).then_some(why)
    }
    pub fn banner_reason(&self, i: usize) -> Option<&str> {
        let matched = self.exchange_at_failure(i);
        let reason = self.failure_reason(i, matched.response);
        (matched.tool.is_none()
            && self.events[i]["error"] != reason
            && self.events[i].get("phase").is_none())
        .then_some(reason)
    }
    pub(super) fn error_at(&self, i: usize) -> Option<&str> {
        let e = self.events.get(i)?;
        e["error"]
            .as_str()
            .or_else(|| e["historicalRun"]["error"].as_str())
    }
    pub(super) fn error_copy(&self, index: Option<usize>, message: &str) -> String {
        let mut lines = vec!["Koala error".to_owned(), format!("Error: {message}")];
        let Some(i) = index.filter(|&i| self.error_at(i) == Some(message)) else {
            return lines.join("\n");
        };
        let event = &self.events[i];
        if event["historicalRun"].is_object() {
            imported::append(&event["historicalRun"], &mut lines);
            return lines.join("\n");
        }
        let matched = self.exchange_at_failure(i);
        let response = matched.response.map(|j| &self.events[j]["response"]);
        let reason = self.failure_reason(i, matched.response);
        lines.push(format!("Reason: {reason}"));
        if !self.agent.is_empty() && !self.id.is_empty() {
            lines.push(format!("Run: {}", self.id));
        }
        if let Some(j) = matched.request {
            let req = &self.events[j]["request"];
            if let Some(model) = req["model"]
                .as_str()
                .or_else(|| req["body"]["model"].as_str())
            {
                lines.push(format!("Model: {model}"));
            }
        }
        if let Some(at) = event["recordedAt"]
            .as_i64()
            .or_else(|| self.events[matched.response?]["recordedAt"].as_i64())
            .and_then(|at| OffsetDateTime::from_unix_timestamp(at).ok())
            .and_then(|t| t.format(&Rfc3339).ok())
        {
            lines.push(format!("Recorded at: {at}"));
        }
        lines.push(format!(
            "Error location: {}",
            diagnostics::stream(self, i, &matched)
                .map_or_else(|| self.failure_path(i, &matched), |(path, _)| path)
        ));
        if let Some(j) = matched.tool
            && let Some(tool) = self.events[j]["action"]["tool"].as_str()
        {
            lines.push(format!("Tool: {tool}"));
        }
        if let Some(j) = matched.response
            && let Some(text) = response.and_then(Value::as_str).filter(|t| !t.is_empty())
        {
            lines.push(format!("Response location: /events/{j}/response"));
            let label = if event["error"] == "Stopped."
                && matched
                    .stream
                    .is_some_and(|s| self.events[s]["usage"]["complete"] == false)
            {
                "Partial model response"
            } else {
                "Model response"
            };
            lines.push(format!("{label}:\n{text}"));
        }
        lines.join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn failed_response_label_counts_only_the_current_run() {
        let mut chat = Chat {
            id: "here".into(),
            error: "Invalid".into(),
            events: vec![
                json!({"request":{"model":"other"}}),
                json!({"response":"prior"}),
                json!({"request":{"model":"local"}}),
                json!({"response":"tool"}),
                json!({"action":{"tool":"read_file"}}),
                json!({"request":{"body":{"model":"local"}}}),
                json!({"usage":{"complete":true}}),
                json!({"response":""}),
                json!({"error":"Invalid","firstEvent":2}),
            ],
            ..Default::default()
        };
        assert_eq!(
            chat.response_label(7),
            "local · Model turn 2 · Empty response"
        );
        chat.events[8].as_object_mut().unwrap().remove("firstEvent");
        chat.messages.push(Message {
            event_range: Some([5, 9]),
            ..Default::default()
        });
        assert_eq!(
            chat.response_label(7),
            "local · Model turn 1 · Empty response"
        );
        chat.events[5]["chat"] = json!("other");
        assert_eq!(chat.response_label(7), "Empty response");
        chat.events[5] = json!({"retry":"unavailable"});
        assert_eq!(chat.response_label(7), "Empty response");
        assert!(chat.response_label(usize::MAX).is_empty());
    }

    #[test]
    fn copy_selects_the_recorded_turn_and_excludes_unrelated_fields() {
        let old = Message {
            incomplete: true,
            saved_error: "Invalid.".into(),
            event_range: Some([0, 3]),
            ..Default::default()
        };
        let mut c = Chat {
            id: "run".into(),
            agent: "a".into(),
            messages: vec![old],
            error: "Invalid.".into(),
            events: vec![
                json!({"request":{"body":{"model":"local","messages":["omit"]}},"agent":"a","scope":"agent"}),
                json!({"response":"partial","thinking":"omit"}),
                json!({"error":"Invalid.","failure":{"reason":"Stopped."},"recordedAt":1,"details":"omit"}),
                json!({"request":{"model":"new"}}),
                json!({"error":"Invalid."}),
            ],
            ..Default::default()
        };
        let n = c.saved_failure_index(&c.messages[0]);
        assert_eq!(n, Some(2));
        let report = c.error_copy(n, &c.error);
        for text in [
            "Error: Invalid.",
            "Reason: Stopped.",
            "Run: run",
            "Model: local",
            "Recorded at: 1970-01-01T00:00:01Z",
            "/events/2/failure/reason",
            "/events/1/response",
            "Model response:\npartial",
        ] {
            assert!(report.contains(text), "{report}");
        }
        assert!(!report.contains("omit"));
        let current = c.error_copy(c.failure_index(), &c.error);
        assert!(current.contains("Model: new") && !current.contains("partial"));
        assert!(c.failed_response().is_none());
        c.events[0]["agent"] = json!("other");
        assert!(!c.error_copy(n, &c.error).contains("partial"));
        c.messages[0].event_range = Some([2, 1]);
        assert_eq!(c.saved_failure_index(&c.messages[0]), None);
        assert_eq!(c.error_copy(n, "Other."), "Koala error\nError: Other.");
    }
    #[test]
    fn connector_and_later_turn_failures_never_copy_earlier_model_output() {
        let mut c = Chat {
            error: "Denied.".into(),
            events: vec![
                json!({"request":{"model":"first"}}),
                json!({"response":"omit"}),
                json!({"action":{"tool":"read_file","path":"omit"},"result":"omit"}),
                json!({"error":"Denied."}),
            ],
            ..Default::default()
        };
        let report = c.error_copy(c.failure_index(), &c.error);
        assert!(report.contains("Tool: read_file") && !report.contains("omit"));
        c.events.remove(2);
        c.events[2]["firstEvent"] = json!(2);
        assert!(c.failed_response().is_none());
        assert!(!c.error_copy(c.failure_index(), &c.error).contains("omit"));
        c.events[2] = json!({"error":"Denied.","phase":"mail delivery"});
        assert!(c.failed_response().is_none());
    }
}

pub(super) struct Record {
    pub pointer: String,
    pub text: String,
    pub range: std::ops::Range<usize>,
}

// Serialize only the recorded fields of this exchange. Track the selected
// value by its JSON path. The same text can occur elsewhere in the record.
fn encode(v: &Value, pointer: &str, depth: usize, text: &mut String) -> std::ops::Range<usize> {
    let start = text.len();
    let indent = "  ".repeat(depth);
    if let Some(parts) = pointer.strip_prefix('/')
        && let Some(items) = v.as_array()
    {
        let (key, rest) = parts.split_at(parts.find('/').unwrap_or(parts.len()));
        let index = key.parse::<usize>().ok();
        text.push('[');
        let mut target = 0..0;
        for (i, item) in items.iter().enumerate() {
            if i > 0 {
                text.push(',');
            }
            text.push_str(&format!("\n{indent}  "));
            if index == Some(i) {
                target = encode(item, rest, depth + 1, text);
            } else {
                encode(item, "", depth + 1, text);
            }
        }
        text.push_str(&format!("\n{indent}]"));
        return target;
    }
    if let Some(parts) = pointer.strip_prefix('/')
        && let Some(fields) = v.as_object()
    {
        let (key, rest) = parts.split_at(parts.find('/').unwrap_or(parts.len()));
        text.push('{');
        let mut target = 0..0;
        for (i, (name, item)) in fields.iter().enumerate() {
            if i > 0 {
                text.push(',');
            }
            text.push_str(&format!("\n{indent}  {}: ", Value::String(name.clone())));
            if name == key {
                target = encode(item, rest, depth + 1, text);
            } else {
                encode(item, "", depth + 1, text);
            }
        }
        text.push_str(&format!("\n{indent}}}"));
        return target;
    }
    text.push_str(
        &serde_json::to_string_pretty(v)
            .unwrap()
            .replace('\n', &format!("\n{indent}")),
    );
    start..text.len()
}

impl Chat {
    fn failure_path(&self, i: usize, matched: &Exchange) -> String {
        if self.events[i]["failure"]["reason"].is_string() {
            return format!("/events/{i}/failure/reason");
        }
        if self.events[i]["error"] == "Stopped." {
            return format!("/events/{i}/error");
        }
        if let Some(j) = matched.tool
            && self.events[j]["error"].is_string()
        {
            return format!("/events/{j}/error");
        }
        if let Some(j) = matched.response {
            let response = &self.events[j]["response"];
            if response["modelError"]["status"].is_number() {
                return format!("/events/{j}/response/modelError/status");
            }
            if response["failure"]["reason"].is_string() {
                return format!("/events/{j}/response/failure/reason");
            }
            if response.is_string() {
                return format!("/events/{j}/response");
            }
        }
        format!("/events/{i}/error")
    }

    pub fn failure_record(&self, i: usize) -> Option<Record> {
        use serde_json::json;
        let event = self.events.get(i)?;
        if event["historicalRun"].is_object() {
            return diagnostics::imported(&event["historicalRun"]);
        }
        event["error"].as_str()?;
        let matched = self.exchange_at_failure(i);
        let mut value = json!({"events":{}});
        let pointer = if let Some((path, field)) = diagnostics::stream(self, i, &matched) {
            if let Some(request) = matched.request {
                value["events"][request.to_string()] = json!({});
            }
            diagnostics::put(&mut value, &path, &field);
            path
        } else {
            self.failure_path(i, &matched)
        };
        for j in [matched.request, matched.response, matched.tool, Some(i)]
            .into_iter()
            .flatten()
        {
            let e = &self.events[j];
            let entry = &mut value["events"][j.to_string()];
            for path in [
                "/error",
                "/failure/reason",
                "/failure/source",
                "/recordedAt",
                "/phase",
                "/request/model",
                "/request/body/model",
                "/action/tool",
                "/response/modelError/status",
                "/response/failure/reason",
            ] {
                // A malformed provider can return an object where a status,
                // model name or reason is expected. Never copy nested data.
                if let Some(field) = e.pointer(path).filter(|v| v.is_string() || v.is_number()) {
                    let mut current = &mut *entry;
                    for key in path[1..].split('/') {
                        current = &mut current[key];
                    }
                    *current = field.clone();
                }
            }
            if e["response"].is_string() {
                entry["response"] = e["response"].clone();
            }
        }
        let mut text = String::new();
        let range = encode(&value, &pointer, 0, &mut text);
        (!range.is_empty()).then_some(Record {
            pointer,
            text,
            range,
        })
    }
}

#[test]
fn highlighted_value_follows_the_recorded_pointer_with_escaped_and_repeated_text() {
    let reply = "Repeated \"line\"\n✓";
    let c = Chat {
        events: vec![
            serde_json::json!({"request":{"model":reply,"messages":["omit"]}}),
            serde_json::json!({"response":reply,"thinking":"omit"}),
            serde_json::json!({"error":reply}),
        ],
        ..Default::default()
    };
    let r = c.failure_record(2).unwrap();
    assert_eq!(r.pointer, "/events/1/response");
    let v = serde_json::from_str::<Value>(&r.text).unwrap();
    assert_eq!(v.pointer(&r.pointer).unwrap(), reply);
    assert_eq!(
        &r.text[r.range.clone()],
        serde_json::to_string(reply).unwrap()
    );
    assert!(r.text[..r.range.start].contains("\"response\":"));
    assert!(!r.text.contains("omit"));
}

#[test]
fn legacy_stop_identifies_the_terminal_event_and_preserves_the_partial_reply() {
    use serde_json::json;
    let mut c = Chat {
        agent: "research".into(),
        id: "trial".into(),
        error: "Stopped.".into(),
        events: vec![
            json!({"request":{"model":"selected"}}),
            json!({"contextDelivery":{}}),
            json!({"usage":{"complete":false},"modelStream":{"count":2}}),
            json!({"response":"Incomplete text"}),
            json!({"error":"Stopped.","firstEvent":0}),
        ],
        ..Default::default()
    };
    let original = c.events.clone();
    let copy = c.error_copy(Some(4), &c.error);
    assert!(copy.contains(UNKNOWN_STOP) && copy.contains("Partial model response"));
    assert_eq!(c.failure_record(4).unwrap().pointer, "/events/4/error");
    assert_eq!(crate::run_report::status(&c, false), "Stopped");
    crate::run_report::finish(&mut c);
    let text = crate::run_report::document(&c).unwrap();
    assert!(
        text.contains(UNKNOWN_STOP)
            && !text.contains("Run error")
            && !text.contains("Failures and retries")
    );
    assert_eq!(c.events, original);
    for cause in [StopCause::Save, StopCause::Page, StopCause::Access] {
        c.events[4]["failure"] = cause.record();
        assert_eq!(crate::run_report::status(&c, false), "Failed");
        assert_eq!(c.banner_reason(4), cause.record()["reason"].as_str());
    }
    c.events[4]["failure"] = StopCause::Shutdown.record();
    assert_eq!(crate::run_report::status(&c, false), "Stopped");
    c.agent.clear();
    assert!(c.agent_stop().is_none());
}
