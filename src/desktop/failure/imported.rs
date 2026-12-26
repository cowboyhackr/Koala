//! Imported failures are read-only. Only copy the selected failure.
use super::diagnostics::{imported, marked};
use serde_json::Value;
pub(super) const UNKNOWN: &str = "The model did not report a more specific reason.";

pub(super) fn time_limit(error: &Value) -> Option<&'static str> {
    let tail = error
        .as_str()?
        .strip_prefix("Run time limit reached after ")?;
    let number = tail
        .strip_suffix(" minute.")
        .or_else(|| tail.strip_suffix(" minutes."))?;
    (!number.is_empty() && number.bytes().all(|b| b.is_ascii_digit()))
        .then_some("Koala stopped this run at the configured time limit.")
}

pub(super) fn model(e: &Value) -> bool {
    matches!(e["kind"].as_str(), Some("Model" | "Goal assessment"))
}

fn provider(response: &Value) -> Option<&'static str> {
    let old;
    let info = if !response["modelError"].is_null() {
        &response["modelError"]
    } else {
        if response["status"].as_u64()? < 400 {
            return None;
        }
        let text = response["raw"].as_str()?;
        if text.len() > 65536 {
            return None;
        }
        old = serde_json::from_str::<Value>(text).ok()?;
        &old["modelError"]
    };
    if info["status"] != 500 {
        return None;
    }
    let body = &info["body"];
    let detail = body["error"]["message"]
        .as_str()
        .or_else(|| body["error"].as_str())
        .or_else(|| body["message"].as_str())
        .or_else(|| info["raw"].as_str())
        .or_else(|| body.as_str())
        .unwrap_or("");
    Some(crate::engine::provider_reason(500, detail))
}
pub(super) fn reason(run: &Value) -> &str {
    let error = &run["error"];
    if let Some(s) = time_limit(error) {
        return s;
    }
    let Some((_, e, _)) = marked(run) else {
        return UNKNOWN;
    };
    let response = &e["response"];
    if let Some(s) = response["failure"]["reason"]
        .as_str()
        .filter(|s| !s.is_empty())
    {
        return s;
    }
    if !model(e) {
        return UNKNOWN;
    }
    let frames = response["events"]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default();
    let last = if !response["finalEvent"].is_null() {
        Some(&response["finalEvent"])
    } else {
        frames.iter().rfind(|f| f["done"] == true)
    };
    match last.and_then(|f| f["done_reason"].as_str()) {
        Some("length") => "The model reached its output token limit (done_reason: length).",
        Some("content_filter") => {
            "The model server stopped the response with its content filter (done_reason: content_filter)."
        }
        _ if last.is_none()
            && !frames.is_empty()
            && error.as_str().is_some_and(|s| {
                s.contains("did not complete") || s.contains("stopped before")
            }) =>
        {
            "The saved stream has no completion event. The server did not report why it stopped."
        }
        _ => provider(response).unwrap_or(UNKNOWN),
    }
}
fn timestamp(ms: i64) -> Option<String> {
    let t = time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).ok()?;
    Some(format!(
        "{}T{:02}:{:02}:{:02}.{:03}Z",
        t.date(),
        t.hour(),
        t.minute(),
        t.second(),
        ms.rem_euclid(1000)
    ))
}

pub(super) fn append(run: &Value, lines: &mut Vec<String>) {
    lines.push(format!("Reason: {}", reason(run)));
    let (_, e, explicit) = marked(run).unwrap_or((0, &Value::Null, false));
    for (label, values) in [
        ("Run", [&run["id"], &run["runId"], &Value::Null]),
        (
            "Model",
            [
                &run["model"],
                &e["request"]["body"]["model"],
                &e["request"]["model"],
            ],
        ),
    ] {
        if let Some(value) = values
            .iter()
            .filter_map(|v| v.as_str())
            .find(|s| !s.is_empty())
        {
            lines.push(format!("{label}: {value}"));
        }
    }
    if let Some(at) = crate::exchanges::instant(&run["finishedAt"])
        .or_else(|| crate::exchanges::instant(&e["response"]["receivedAt"]))
        .and_then(timestamp)
    {
        lines.push(format!("Recorded at: {at}"));
    }
    if let Some(r) = imported(run) {
        lines.push(format!("Error location: {}", r.pointer));
    }
    let failed = explicit
        || e["error"].as_str().is_some_and(|s| !s.is_empty())
        || e["response"]["failure"].is_object();
    if model(e)
        && failed
        && let Some(text) = e["response"]["text"].as_str().filter(|s| !s.is_empty())
    {
        lines.push(format!("Model response:\n{text}"));
    } else if e["kind"] == "Tool"
        && let Some(id) = e["request"]["id"].as_str()
    {
        lines.push(format!("Tool: {id}"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{exchanges, store::Chat};
    use serde_json::json;
    #[test]
    fn selected_model_error_copy_excludes_private_inputs_and_other_replies() {
        let run = json!({"id":"run-id","model":"selected-model","error":"Repeated call","failedDecisionIndex":1,"finishedAt":1000,"instructions":"PRIVATE","exchanges":[
            {"kind":"Model","response":{"text":"PRIVATE"}},
            {"kind":"Model","request":{"body":{"messages":["PRIVATE"]}},"response":{"text":"{\"toolId\":\"files\"}","thinking":"PRIVATE","failure":{"reason":"Use the saved result."}}},
            {"kind":"Model","response":{"text":"PRIVATE"}}
        ]});
        let mut c = Chat {
            events: vec![json!({"historicalRun":run})],
            ..Default::default()
        };
        assert_eq!(
            c.error_copy(Some(0), "Repeated call"),
            "Koala error\nError: Repeated call\nReason: Use the saved result.\nRun: run-id\nModel: selected-model\nRecorded at: 1970-01-01T00:00:01.000Z\nError location: /exchanges/1/response/text\nModel response:\n{\"toolId\":\"files\"}"
        );
        assert_eq!(c.events[0]["historicalRun"], run);
        c.events[0]["historicalRun"]["exchanges"][1] = json!({"kind":"Tool","request":{"id":"read","params":"PRIVATE"},"response":{"text":"PRIVATE"},"error":"Failed"});
        let copied = c.error_copy(Some(0), "Repeated call");
        assert!(copied.ends_with("Tool: read"));
        assert!(!copied.contains("PRIVATE"));
        assert!(!c.failure_record(0).unwrap().text.contains("PRIVATE"));
    }
    #[test]
    fn reasons_come_from_the_selected_exchange_and_hide_error_bodies() {
        let mut c = Chat {
            events: vec![
                json!({"historicalRun":{"error":"The model did not complete the tool request.","exchanges":[
                    {"kind":"Model","error":"Earlier","response":{"text":"PRIVATE"}},
                    {"kind":"Tool","request":{"id":"read"}},
                    {"kind":"Goal assessment","request":{"body":{"model":"local"}},"response":{"receivedAt":"2026-01-02T00:01:02.003Z","events":[{"done":false},{"done":true,"done_reason":"length"}]}}
                ]}}),
            ],
            ..Default::default()
        };
        let copy = |c: &Chat| c.error_copy(Some(0), c.error_at(0).unwrap());
        let text = copy(&c);
        assert!(text.contains("output token limit"));
        assert!(text.contains("Model: local\nRecorded at: 2026-01-02T00:01:02.003Z"));
        assert!(!text.contains("PRIVATE"));
        c.events[0]["historicalRun"]["exchanges"][2]["response"]["events"]
            .as_array_mut()
            .unwrap()
            .pop();
        assert!(
            c.imported_reason(0)
                .unwrap()
                .contains("no completion event")
        );
        let provider = json!({"status":500,"body":{"error":{"message":"out_of_memory PRIVATE"}}});
        for response in [
            json!({"modelError":provider}),
            json!({"status":502,"raw":json!({"modelError":provider}).to_string()}),
        ] {
            c.events[0]["historicalRun"]["exchanges"][2]["response"] = response;
            let text = copy(&c);
            assert!(text.contains("ran out of memory") && !text.contains("PRIVATE"));
        }
    }
    #[test]
    fn time_limit_overrides_generic_reason_and_empty_run_is_not_a_turn() {
        let message = "Run time limit reached after 1 minute.";
        let c = Chat {
            events: vec![
                json!({"historicalRun":{"error":message,"exchanges":[]}}),
                json!({"error":message,"failure":{"reason":UNKNOWN}}),
            ],
            ..Default::default()
        };
        for i in 0..2 {
            assert!(
                c.error_copy(Some(i), message)
                    .contains("configured time limit")
            );
        }
        assert!(time_limit(&json!("Run time limit reached after 2 minutes.")).is_some());
        assert!(time_limit(&json!("Run time limit reached after a pause.")).is_none());
        let items = exchanges::inspector(&c.events[..1]);
        assert_eq!(exchanges::totals(&items), "0 turns   0 tokens");
        assert!(items[0].archive_without_exchanges());
    }
}
