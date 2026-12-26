//! Keep the original event indexes without copying other messages, credentials,
//! reasoning, HTTP error bodies or arbitrary provider-selected fields.
use super::{Chat, Exchange, Record, encode};
use serde_json::{Value, json};

pub(super) fn put(v: &mut Value, path: &str, item: &Value) {
    let mut at = v;
    for key in path.trim_start_matches('/').split('/') {
        at = &mut at[key];
    }
    *at = item.clone();
}
fn record(value: Value, pointer: String) -> Option<Record> {
    value.pointer(&pointer)?;
    let mut text = String::new();
    let range = encode(&value, &pointer, 0, &mut text);
    (!range.is_empty()).then_some(Record {
        pointer,
        text,
        range,
    })
}
fn reason(v: &Value) -> bool {
    matches!(v.as_str(), Some("length" | "content_filter"))
}

pub(super) fn stream(c: &Chat, i: usize, m: &Exchange) -> Option<(String, Value)> {
    let j = m.stream?;
    let r = &c.events[j]["modelStream"];
    if r["omitted"].as_u64() != Some(0) || m.response.is_none() || m.request.is_none() {
        return None;
    }
    let source = c.events[i]["failure"]["source"].as_str()?;
    if !matches!(source, "done_reason" | "finish_reason" | "stream") {
        return None;
    }
    let (n, last) = crate::stream_record::last_event(r)?;
    let field = match source {
        "done_reason" if reason(&last["done_reason"]) => "/done_reason",
        "finish_reason" if reason(&last["choices"][0]["finish_reason"]) => {
            "/choices/0/finish_reason"
        }
        "stream"
            if last["done"] == false && c.events[i]["error"] == crate::engine::incomplete("") =>
        {
            "/done"
        }
        _ => return None,
    };
    Some((
        format!("/events/{j}/modelStream/events/{n}{field}"),
        last.pointer(field)?.clone(),
    ))
}

pub(super) fn marked(run: &Value) -> Option<(usize, &Value, bool)> {
    let entries = run["exchanges"].as_array()?;
    let explicit = run["failedDecisionIndex"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|&n| n < entries.len());
    let model = |e: &Value| matches!(e["kind"].as_str(), Some("Model" | "Goal assessment"));
    let n = explicit
        .or_else(|| entries.len().checked_sub(1).filter(|&i| model(&entries[i])))
        .or_else(|| {
            entries
                .iter()
                .rposition(|e| e["error"].is_string() || e["response"]["failure"].is_object())
        })
        .or_else(|| entries.iter().rposition(model))?;
    Some((n, &entries[n], explicit.is_some()))
}

fn source(response: &Value, explicit: bool, error: &str) -> Option<String> {
    let frames = response["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    // Allow only completion fields, not arbitrary JSON pointers in imported data.
    if let Some(path) = response["failure"]["source"].as_str()
        && matches!(
            path,
            "/finalEvent/done_reason" | "/choices/0/finish_reason" | "/done_reason"
        )
        && response.pointer(path).is_some_and(reason)
    {
        return Some(path.into());
    }
    if reason(&response["finalEvent"]["done_reason"]) {
        return Some("/finalEvent/done_reason".into());
    }
    let done = frames.iter().rposition(|v| v["done"] == true);
    if response["finalEvent"].is_null()
        && let Some(n) = done
        && reason(&frames[n]["done_reason"])
    {
        return Some(format!("/events/{n}/done_reason"));
    }
    if let Some(n) = frames
        .iter()
        .rposition(|v| reason(&v["choices"][0]["finish_reason"]))
    {
        return Some(format!("/events/{n}/choices/0/finish_reason"));
    }
    if response["modelError"]["status"].is_number() {
        return Some("/modelError/status".into());
    }
    if explicit && response["text"].is_string() {
        return Some("/text".into());
    }
    if response["failure"]["reason"].is_string() {
        return Some("/failure/reason".into());
    }
    if done.is_none()
        && response["finalEvent"].is_null()
        && frames.last().is_some_and(|v| v["done"] == false)
        && (error.contains("did not complete") || error.contains("stopped before"))
    {
        return Some(format!("/events/{}/done", frames.len() - 1));
    }
    None
}
pub(super) fn imported(run: &Value) -> Option<Record> {
    let error = run["error"].as_str().filter(|s| !s.is_empty())?;
    let mut out = json!({"error":error});
    let Some((n, e, explicit)) = marked(run) else {
        return record(out, "/error".into());
    };
    let root = format!("/exchanges/{n}");
    for path in [
        "/kind",
        "/request/model",
        "/request/body/model",
        "/response/failure/reason",
        "/error",
    ] {
        if let Some(value) = e.pointer(path).filter(|v| v.is_string()) {
            put(&mut out, &format!("{root}{path}"), value);
        }
    }
    let response = &e["response"];
    if let Some(path) = source(response, explicit && super::imported::model(e), error) {
        let pointer = format!("{root}/response{path}");
        put(&mut out, &pointer, response.pointer(&path)?);
        // Retain the original array shape when every entry is represented.
        // For longer or sparse records, preserve the selected index as a key.
        let exchange = &mut out["exchanges"][n.to_string()];
        if path.starts_with("/events/")
            && let Some(events) = response["events"]
                .as_array()
                .filter(|rows| rows.len() <= 64)
        {
            let selected = &mut exchange["response"]["events"];
            let rows = events
                .iter()
                .enumerate()
                .map(|(i, frame)| {
                    let mut value = json!({});
                    for name in frame.as_object().into_iter().flat_map(|obj| obj.keys()) {
                        if name == "done" && frame[name].is_boolean() {
                            value[name] = frame[name].clone();
                        } else if let Some(item) =
                            selected.get(i.to_string()).and_then(|e| e.get(name))
                        {
                            value[name] = item.clone();
                        }
                    }
                    value
                })
                .collect();
            *selected = Value::Array(rows);
        }
        if run["exchanges"].as_array().is_some_and(|a| a.len() == 1) {
            let item = exchange.take();
            out["exchanges"] = Value::Array(vec![item]);
        }
        return record(out, pointer);
    }
    let location = if e["error"].is_string() {
        format!("{root}/error")
    } else {
        "/error".into()
    };
    record(out, location)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn check(record: Record, suffix: &str, expected: &Value) {
        let v: Value = serde_json::from_str(&record.text).unwrap();
        assert!(record.pointer.ends_with(suffix), "{}", record.pointer);
        assert_eq!(v.pointer(&record.pointer), Some(expected));
        assert_eq!(&record.text[record.range], expected.to_string());
        assert!(!record.text.contains("secret"));
    }
    #[test]
    fn highlight_completion_in_this_turn_only_even_when_compressed() {
        for native in [true, false] {
            let mut frames = crate::stream_record::Recorder::default();
            let (field, frame, suffix) = if native {
                (
                    "done_reason",
                    json!({"done":true,"done_reason":"length","thinking":"secret"}),
                    "/done_reason",
                )
            } else {
                (
                    "finish_reason",
                    json!({"choices":[{"finish_reason":"length","delta":{"reasoning":"secret"}}]}),
                    "/choices/0/finish_reason",
                )
            };
            for _ in 0..17 {
                frames.record(
                    &json!({"done":false,"choices":[],"thinking":"secret"}),
                    !native,
                );
            }
            frames.record(&frame, !native);
            let mut c = Chat {
                events: vec![
                    json!({"request":{"model":"one","messages":["secret"]}}),
                    json!({"modelStream":frames.finish()}),
                    json!({"response":"partial"}),
                    json!({"error":"limit","failure":{"source":field,"reason":"stopped"}}),
                ],
                ..Default::default()
            };
            let location = format!("/events/1/modelStream/events/17{suffix}");
            check(c.failure_record(3).unwrap(), &location, &json!("length"));
            assert!(c.error_copy(Some(3), "limit").contains(&location));
            c.events[1]["modelStream"]["omitted"] = json!(1);
            check(
                c.failure_record(3).unwrap(),
                "/failure/reason",
                &json!("stopped"),
            );
            c.events[1]["modelStream"]["omitted"] = json!(0);
            c.events[3]["firstEvent"] = json!(2);
            check(
                c.failure_record(3).unwrap(),
                "/failure/reason",
                &json!("stopped"),
            );
        }
    }
    #[test]
    fn imported_errors_use_explicit_exchange_then_last_model_and_only_safe_fields() {
        let mut c = Chat {
            events: vec![
                json!({"historicalRun":{"error":"stopped before completion","failedDecisionIndex":0,"exchanges":[
                    {"kind":"Model","request":{"body":{"messages":["secret"]}},"response":{"text":"bad decision","failure":{"source":"/hidden"},"hidden":"secret"}},
                    {"kind":"Model","response":{"events":[{"done":false,"message":"secret"},{"done":true,"done_reason":"content_filter"}]}}
                ]}}),
            ],
            ..Default::default()
        };
        check(
            c.failure_record(0).unwrap(),
            "/exchanges/0/response/text",
            &json!("bad decision"),
        );
        c.events[0]["historicalRun"]["failedDecisionIndex"] = json!(20);
        check(
            c.failure_record(0).unwrap(),
            "/exchanges/1/response/events/1/done_reason",
            &json!("content_filter"),
        );
        c.events[0]["historicalRun"]["exchanges"][1]["response"]["events"]
            .as_array_mut()
            .unwrap()
            .pop();
        check(
            c.failure_record(0).unwrap(),
            "/events/0/done",
            &json!(false),
        );
        c.events[0]["historicalRun"]["exchanges"][1]["response"] =
            json!({"modelError":{"body":{"error":"secret"},"status":500}});
        check(
            c.failure_record(0).unwrap(),
            "/modelError/status",
            &json!(500),
        );
        assert!(
            !c.error_copy(Some(0), "stopped before completion")
                .contains("secret")
        );
    }
}
