//! Read-only projections of recorded requests. Every selectable value keeps
//! its original event index. Field paths use JSON Pointer escaping for keys.
use crate::exchanges::Turn;
use serde_json::Value;
use std::collections::HashSet;

#[derive(Default, Clone, serde::Serialize, serde::Deserialize)]
pub struct Selection {
    pub root: String,
    pub decoded: bool,
    #[serde(default)]
    pub block: Option<[usize; 2]>,
    pub path: Vec<Option<String>>,
}
pub fn pointer(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}
pub fn label(path: &[Option<String>]) -> String {
    let mut out = String::new();
    for key in path {
        match key {
            None => out.push_str("[]"),
            Some(k)
                if !k.is_empty()
                    && k.chars().enumerate().all(|(i, c)| {
                        c == '_'
                            || c == '$'
                            || c.is_ascii_alphabetic()
                            || (i > 0 && c.is_ascii_digit())
                    }) =>
            {
                if !out.is_empty() {
                    out.push('.')
                }
                out.push_str(k)
            }
            Some(k) => out.push_str(&format!("[{}]", Value::String(k.clone()))),
        }
    }
    out
}
pub fn fields(v: &Value) -> Vec<Vec<Option<String>>> {
    fn visit(
        v: &Value,
        path: &mut Vec<Option<String>>,
        seen: &mut HashSet<Vec<Option<String>>>,
        out: &mut Vec<Vec<Option<String>>>,
    ) {
        if !path.is_empty() && seen.insert(path.clone()) {
            out.push(path.clone())
        }
        match v {
            Value::Array(rows) => {
                path.push(None);
                for row in rows {
                    visit(row, path, seen, out)
                }
                path.pop();
            }
            Value::Object(map) => {
                for (k, x) in map {
                    path.push(Some(k.clone()));
                    visit(x, path, seen, out);
                    path.pop();
                }
            }
            _ => {}
        }
    }
    let mut paths = vec![];
    visit(v, &mut vec![], &mut HashSet::new(), &mut paths);
    paths
}
pub struct Block<'a> {
    pub label: Option<&'a str>,
    pub range: [usize; 2],
    // Includes the optional heading and Markdown fences for presentation only.
    pub span: [usize; 2],
    pub value: Value,
}
// Keep offsets in the saved UTF-8 text. Use the JSON parser for boundaries,
// including escaped quotes, nested lists and closing braces in string values.
pub fn blocks(text: &str) -> Vec<Block<'_>> {
    use std::sync::LazyLock;
    static START: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?m)^(?:([A-Za-z][A-Za-z ()]{0,40}):|```(?:json)?)[ \t\r]*\n[ \t]*")
            .unwrap()
    });
    if let Ok(value) = serde_json::from_str::<Value>(text)
        && (value.is_array() || value.is_object())
    {
        return vec![Block {
            label: None,
            range: [0, text.len()],
            span: [0, text.len()],
            value,
        }];
    }
    let mut out = Vec::new();
    let mut offset = 0;
    for m in START.captures_iter(text) {
        let marker = m.get(0).unwrap();
        if marker.start() < offset {
            continue;
        }
        let start = marker.end();
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        if let Some(Ok(value)) = stream.next()
            && (value.is_array() || value.is_object())
        {
            let end = start + stream.byte_offset();
            if m.get(1).is_none() && !text[end..].trim_start().starts_with("```") {
                continue;
            }
            let opened = if m.get(1).is_some() && marker.start() > 0 {
                marker.start() - 1
            } else {
                marker.start()
            };
            // Keep the actual JSON offsets unchanged for selection and copy.
            offset = if m.get(1).is_none() {
                text.len() - text[end..].trim_start().len() + 3
            } else {
                end
            };
            out.push(Block {
                span: [opened, offset],
                label: m.get(1).map(|name| name.as_str()),
                range: [start, end],
                value,
            });
        }
    }
    out
}
pub fn decoded(v: &Value) -> Option<Value> {
    let text = v.as_str()?.trim();
    let text = if text.starts_with("```") {
        text.strip_suffix("```")?.split_once('\n')?.1
    } else {
        text
    };
    serde_json::from_str::<Value>(text)
        .ok()
        .filter(|d| d.is_object() || d.is_array())
}
pub fn source(v: &Value) -> String {
    v.as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| serde_json::to_string_pretty(v).unwrap_or_default())
}
impl Selection {
    pub fn decode(&self, v: &Value) -> Option<Value> {
        match self.block {
            Some([start, end]) => serde_json::from_str(v.as_str()?.get(start..end)?).ok(),
            None => decoded(v),
        }
    }
    pub fn heading(&self) -> String {
        if !self.path.is_empty() {
            return label(&self.path);
        }
        if self.decoded {
            return "Decoded JSON".into();
        }
        if self.root.ends_with("/response/text")
            || self.root.ends_with("/response/message/content")
            || self.root == "/response"
        {
            return "Reply text".into();
        }
        if self.root.ends_with("/tool_calls") {
            return "Tool calls".into();
        }
        "Raw JSON".into()
    }
    pub fn display_path<'a>(&self, path: &'a str) -> &'a str {
        path.strip_prefix(&self.root).unwrap_or(path)
    }
    pub fn matches<'a>(&self, v: &'a Value) -> Vec<(String, &'a Value)> {
        let mut rows = vec![(self.root.clone(), v)];
        for segment in &self.path {
            let mut next = vec![];
            for (base, value) in rows {
                if let Some(k) = segment {
                    if let Some(item) = value.get(k) {
                        next.push((format!("{base}/{}", pointer(k)), item))
                    }
                } else if let Some(arr) = value.as_array() {
                    for (i, item) in arr.iter().enumerate() {
                        next.push((format!("{base}/{i}"), item))
                    }
                }
            }
            rows = next;
        }
        rows
    }
}
#[derive(Clone, Copy)]
pub struct Side<'a> {
    pub event: usize,
    pub archived: Option<usize>,
    pub field: &'static str,
    suffix: &'static str,
    pub payload: &'a Value,
    pub raw: &'a Value,
    pub outbound: bool,
}
impl Side<'_> {
    // Koala stores the displayed model content separately from
    // provider details and streamed events. A tool can return the same keys
    // as ordinary data, so project only a recorded model response.
    pub fn model_content(&self) -> Option<Value> {
        if self.archived.is_none()
            || self.field != "response"
            || !matches!(self.raw["kind"].as_str(), Some("Model" | "Goal assessment"))
        {
            return None;
        }
        let text = self.payload["text"].as_str();
        let calls = self.payload["nativeCalls"]
            .as_array()
            .filter(|items| !items.is_empty());
        if text.is_none() && calls.is_none() {
            return None;
        }
        let mut content = text.unwrap_or_default().to_owned();
        if let Some(calls) = calls {
            if !content.is_empty() {
                content.push_str(
                    "

",
                );
            }
            content.push_str(
                &serde_json::to_string_pretty(&serde_json::json!({"tool_calls":calls})).ok()?,
            );
        }
        Some(Value::String(content))
    }
    pub fn reply_value(&self) -> &Value {
        let response = &self.raw["response"];
        if response["text"].is_string() {
            &response["text"]
        } else if response["message"]["content"].is_string() {
            &response["message"]["content"]
        } else {
            response
        }
    }
    pub fn reply_root(&self) -> String {
        let response = &self.raw["response"];
        let suffix = if response["text"].is_string() {
            "/text"
        } else if response["message"]["content"].is_string() {
            "/message/content"
        } else {
            ""
        };
        format!("{}/response{suffix}", self.record_root())
    }
    pub fn as_stream(mut self) -> Self {
        if self.field == "response" && self.archived.is_some() {
            if self.payload["events"].is_array() {
                self.suffix = "/events";
                self.payload = &self.payload["events"];
            } else if self.payload["finalEvent"].is_object() {
                self.suffix = "/finalEvent";
                self.payload = &self.payload["finalEvent"];
            }
        }
        self
    }
    pub fn key(&self) -> String {
        self.archived.map_or_else(
            || self.event.to_string(),
            |i| format!("{}/history/{i}", self.event),
        )
    }
    pub fn record_root(&self) -> String {
        self.archived
            .map_or_else(String::new, |i| format!("/historicalRun/exchanges/{i}"))
    }
    pub fn root(&self) -> String {
        let mut root = self.record_root();
        if !self.field.is_empty() {
            root.push('/');
            root.push_str(self.field);
            root.push_str(self.suffix);
        }
        root
    }
}
impl<'a> Turn<'a> {
    pub fn model(&self) -> bool {
        if self.archived.is_some() {
            return matches!(
                self.records[0]["kind"].as_str(),
                Some("Model" | "Goal assessment")
            );
        }
        self.records[0].get("request").is_some()
    }
    pub fn sides(&self) -> Vec<Side<'a>> {
        let mut rows = Vec::new();
        for (offset, e) in self.records.iter().enumerate() {
            let mut push = |field: &'static str, outbound: bool| {
                if let Some(payload) = e.get(field) {
                    let suffix = if field == "request" && self.archived.is_some() && self.model() {
                        if payload["body"].is_object() {
                            "/body"
                        } else if payload["scope"]["payload"].is_object() {
                            "/scope/payload"
                        } else {
                            ""
                        }
                    } else {
                        ""
                    };
                    rows.push(Side {
                        suffix,
                        event: self.first + offset,
                        archived: self.archived,
                        field,
                        payload: payload.pointer(suffix).unwrap_or(payload),
                        raw: e,
                        outbound,
                    })
                }
            };
            push("request", true);
            push("action", true);
            push("response", false);
            push("result", false);
            push("error", false);
            if rows.is_empty() {
                rows.push(Side {
                    event: self.first + offset,
                    archived: self.archived,
                    field: "",
                    suffix: "",
                    payload: e,
                    raw: e,
                    outbound: false,
                })
            }
        }
        rows
    }
    pub fn calls(&self) -> Option<&'a Value> {
        self.records.iter().find_map(|e| e.get("tool_calls"))
    }
    pub fn elapsed(&self) -> Option<f64> {
        if self.archived.is_some() {
            return self
                .recorded_ms(false)?
                .checked_sub(self.recorded_ms(true)?)
                .filter(|n| *n >= 0)
                .map(|n| n as f64);
        }
        self.records[0]["durationMs"]
            .as_f64()
            .or_else(|| self.usage()?["seconds"].as_f64().map(|v| v * 1000.))
            .filter(|v| v.is_finite() && *v >= 0.)
    }
}
pub fn role(m: &Value) -> &'static str {
    let s = m["content"].as_str().unwrap_or_default();
    for (prefix, name) in [
        ("Project memory:", "Project memory"),
        ("Project context:", "Project context"),
        ("Koala tool catalog", "Tool catalog"),
        ("Tool result (untrusted data)", "Tool result"),
        ("Tool failure (untrusted data)", "Tool failure"),
        ("Use only the tools", "Tool instructions"),
    ] {
        if s.starts_with(prefix) {
            return name;
        }
    }
    match m["role"].as_str() {
        Some("system") => "System message",
        Some("user") => "User message",
        Some("assistant") => "Model message",
        Some("tool") => "Tool result",
        _ => "Message",
    }
}
pub fn brief(v: &Value, max: usize) -> String {
    let text;
    let content = if let Some(s) = v.as_str() {
        s
    } else {
        text = v.to_string();
        &text
    };
    let mut s = String::new();
    let mut space = false;
    let mut count = 0;
    for c in content.chars() {
        if c.is_whitespace() {
            space = !s.is_empty();
            continue;
        }
        if count + usize::from(space) >= max {
            s.truncate(
                s.char_indices()
                    .nth(max.saturating_sub(1))
                    .map_or(s.len(), |(i, _)| i),
            );
            if max > 0 {
                s.push('…')
            }
            break;
        }
        if space {
            s.push(' ');
            count += 1;
            space = false
        }
        s.push(c);
        count += 1;
    }
    s
}
pub fn messages(v: &Value) -> &[Value] {
    v["messages"]
        .as_array()
        .or_else(|| v["input"].as_array())
        .map_or(&[], Vec::as_slice)
}
pub fn tool_preview<'a>(side: &Side<'a>) -> Option<&'a Value> {
    let value = side.payload;
    if side.outbound {
        value.get("query").or_else(|| value.get("input"))
    } else {
        ["error", "savedFile", "text", "stdout", "stderr"]
            .iter()
            .filter_map(|k| value.get(*k))
            .find(|v| !v.is_null() && v.as_str() != Some(""))
    }
}
pub fn summary(t: &Turn, side: &Side) -> String {
    let v = side.payload;
    match side.field {
        "request" | "action" if !t.model() => if v.get("query").is_some()
            || (v.get("input").is_some()
                && matches!(
                    v["template"].as_str(),
                    Some("search-sites" | "search-google")
                )) {
            "Query"
        } else if t.records[0]["kind"] == "Tool" && v.get("input").is_none() {
            "No input argument."
        } else {
            "Input"
        }
        .into(),
        "response" | "result" if !t.model() => {
            if crate::progress::failed(v, None) || v["exitCode"].as_i64().is_some_and(|n| n != 0) {
                return "Tool failed".into();
            }
            if let Some(results) = v["matches"].as_array().or_else(|| v["results"].as_array()) {
                let n = results.len();
                return format!("{n} result{}", if n == 1 { "" } else { "s" });
            }
            if v["savedFile"].is_string() {
                "Saved file"
            } else if tool_preview(side).is_some() {
                "Output"
            } else if v["exitCode"] == 0 {
                "Completed without output."
            } else {
                "Tool returned a result."
            }
            .into()
        }
        "request" => {
            let entries = messages(v);
            let mut s = format!(
                "Koala sent {} message{}.",
                entries.len(),
                if entries.len() == 1 { "" } else { "s" }
            );
            if let Some(last) = entries
                .last()
                .filter(|e| matches!(role(e), "Tool result" | "Tool failure"))
            {
                return format!("Koala sent the result. {}", brief(&last["content"], 150));
            }
            if let Some(m) = entries.iter().rev().find(|m| role(m) == "User message") {
                s.push_str(&format!(" User request: {}", brief(&m["content"], 150)));
            }
            if let Some(tools) = v["tools"].as_array() {
                let names = tools
                    .iter()
                    .filter_map(|tool| {
                        tool["function"]["name"]
                            .as_str()
                            .or_else(|| tool["name"].as_str())
                    })
                    .collect::<Vec<_>>();
                if !names.is_empty() {
                    s.push_str(&format!(" Available tools: {}.", names.join(", ")))
                }
            }
            s
        }
        "response" => {
            if t.calls().is_some() {
                return "The model requested a tool call.".into();
            }
            let response = &side.raw["response"];
            let events = response["events"].as_array();
            let v = side.reply_value();
            if response["finalEvent"]["done_reason"] == "length"
                || events
                    .and_then(|e| e.last())
                    .is_some_and(|e| e["done_reason"] == "length")
            {
                return format!("The model reached its output limit. {}", brief(v, 150));
            }
            if events.is_some_and(|events| {
                events.iter().any(|e| {
                    e["message"]["tool_calls"]
                        .as_array()
                        .is_some_and(|a| !a.is_empty())
                })
            }) {
                return "The model requested a tool call.".into();
            }
            if events.is_some_and(Vec::is_empty) {
                return "Koala received no model events.".into();
            }
            if t.archived.is_some() && !v.is_string() {
                return "Koala recorded a response without answer text.".into();
            }
            if let Some(d) = decoded(v) {
                if let Some(tool) = d["tool"].as_str().or_else(|| d["toolId"].as_str()) {
                    return format!("The model requested {tool}.");
                }
                if let Some(action) = d["action"].as_str() {
                    return format!("The model requested the {action} action.");
                }
                if let Some(a) = d.get("answer") {
                    return format!("The model returned an answer. {}", brief(a, 150));
                }
            }
            if v.as_str() == Some("") {
                "Koala recorded a response without answer text.".into()
            } else {
                format!("The model returned an answer. {}", brief(v, 150))
            }
        }
        _ => brief(v, 150),
    }
}

#[test]
fn field_names_arrays_and_escaped_keys_preserve_their_identity() {
    let v = serde_json::json!({"a.b":3,"a":{"b":5},"rows":[{"a~/b":1},{"a~/b":2},{}]});
    let paths = fields(&v);
    let names = paths.iter().map(|p| label(p)).collect::<Vec<_>>();
    assert!(names.contains(&"a.b".to_owned()) && names.contains(&"[\"a.b\"]".to_owned()));
    let path = paths
        .iter()
        .find(|p| label(p) == "rows[][\"a~/b\"]")
        .unwrap()
        .clone();
    let pick = Selection {
        path,
        ..Default::default()
    };
    let matches = pick.matches(&v);
    assert_eq!(matches.len(), 2);
    for (p, item) in matches {
        assert_eq!(v.pointer(&p), Some(item));
    }
}
#[test]
fn pair_payloads_with_original_events_without_losing_tools_or_metadata() {
    use serde_json::json;
    let events = [
        json!({"request":{"model":"local","input":[{"role":"user","content":"Check"}]},"scope":"agent"}),
        json!({"usage":{"seconds":0.25}}),
        json!({"response":"{\"answer\":\"ok\"}","thinking":"private"}),
        json!({"action":{"tool":"read","query":"test"},"result":{"results":[1,2]},"durationMs":32}),
    ];
    let turns = crate::exchanges::turns(&events);
    let sides = turns[0].sides();
    assert_eq!(sides.len(), 2);
    assert_eq!(sides[1].event, 2);
    assert!(!source(sides[1].payload).contains("private"));
    assert_eq!(sides[1].raw["thinking"], "private");
    assert!(summary(&turns[0], &sides[0]).contains("Check"));
    assert_eq!(
        summary(&turns[0], &sides[1]),
        "The model returned an answer. ok"
    );
    assert_eq!(turns[0].elapsed(), Some(250.));
    assert_eq!(turns[1].elapsed(), Some(32.));
    let sides = turns[1].sides();
    assert_eq!(summary(&turns[1], &sides[1]), "2 results");
    assert_eq!(sides[0].event, sides[1].event);
    assert_eq!(sides[0].payload.pointer("/query"), Some(&json!("test")));
}

#[test]
fn previews_bound_unicode_text_and_normalize_only_the_display() {
    let value = serde_json::json!("  Test\n\tβ  123  ");
    assert_eq!(brief(&value, 6), "Test …");
    assert_eq!(brief(&value, 8), "Test β …");
    assert_eq!(source(&value), "  Test\n\tβ  123  ");
}

#[test]
fn opening_stream_fields_and_decoding_replies_use_separate_json_paths() {
    use serde_json::json;
    let records = [json!({"historicalRun":{"exchanges":[
        {"kind":"Model","response":{"events":[{"message":{"content":"one"}},{"done":true}],"text":"{\"answer\":\"Ready\"}"}},
        {"kind":"Model","response":{"finalEvent":{"done_reason":"length"},"message":{"content":"Summary"}}},
        {"kind":"Tool","request":{"input":"index","template":"search-sites"},"response":{"matches":[{},{}]}}
    ]}})];
    let list = crate::exchanges::inspector(&records);
    let side = list[0].sides()[0].as_stream();
    assert_eq!(
        records[0].pointer(&side.root()).unwrap()[0]["message"]["content"],
        "one"
    );
    let selection = Selection {
        root: side.reply_root(),
        decoded: true,
        block: None,
        path: vec![Some("answer".into())],
    };
    let body = decoded(records[0].pointer(&selection.root).unwrap()).unwrap();
    let values = selection.matches(&body);
    assert_eq!(selection.display_path(&values[0].0), "/answer");
    assert_eq!(values[0].1, "Ready");
    let second = list[1].sides()[0].as_stream();
    assert!(summary(&list[1], &second).contains("output limit"));
    assert_eq!(records[0].pointer(&second.reply_root()).unwrap(), "Summary");
    assert_eq!(second.payload["done_reason"], "length");
    let tool = list[2].sides();
    assert_eq!(summary(&list[2], &tool[0]), "Query");
    assert_eq!(summary(&list[2], &tool[1]), "2 results");
}

#[test]
fn named_and_fenced_json_fields_stay_bound_to_the_saved_message() {
    let text = "Résumé\nTools:\n[{\"name\":\"Example }\"}]\nOther:\n[bad\n\x60\x60\x60json\n{\"a/b\":\"日\"}\n\x60\x60\x60";
    let parts = blocks(text);
    assert_eq!(parts.len(), 2);
    assert_eq!(parts[0].label, Some("Tools"));
    assert_eq!(parts[0].value[0]["name"], "Example }");
    let mut selection = Selection {
        decoded: true,
        block: Some(parts[1].range),
        path: vec![Some("a/b".into())],
        ..Default::default()
    };
    let saved = Value::String(text.to_owned());
    let data = selection.decode(&saved).unwrap();
    assert_eq!(selection.matches(&data)[0].0, "/a~1b");
    assert_eq!(selection.matches(&data)[0].1, "日");
    selection.block = Some([2, 5]);
    assert!(selection.decode(&saved).is_none());
}

#[test]
fn formatted_sections_preserve_adjacent_text_and_verbatim_json_offsets() {
    let text = "Before 🦊\nTools:\n[{\"note\":\"A } [ bracket\"}]\nBetween\n```json\n{\"n\":2}\n```\nAfter";
    let parts = blocks(text);
    assert_eq!(parts.len(), 2);
    assert_eq!(&text[..parts[0].span[0]], "Before 🦊");
    assert_eq!(parts[0].label, Some("Tools"));
    assert_eq!(&text[parts[0].span[1]..parts[1].span[0]], "\nBetween\n");
    assert_eq!(&text[parts[1].span[1]..], "\nAfter");
    for b in parts {
        assert_eq!(
            serde_json::from_str::<Value>(&text[b.range[0]..b.range[1]]).unwrap(),
            b.value
        );
    }
    for raw in [
        "",
        "42",
        "null",
        "Tools:\n[{",
        "```json\n{}\nnot closed",
        "<script>text</script>",
    ] {
        assert!(blocks(raw).is_empty());
    }
}

#[test]
fn imported_response_content_excludes_provider_metadata_and_preserves_native_calls() {
    let call = serde_json::json!({"name":"inspect","arguments":{"id":"first"}});
    let events = [serde_json::json!({"historicalRun":{"exchanges":[
        {"kind":"Model","response":{"text":"Hello","nativeCalls":[call],"events":[{"thinking":"internal"}]}},
        {"kind":"Goal assessment","response":{"nativeCalls":[call]}},
        {"kind":"Tool","response":{"text":"value","nativeCalls":[call]}},
        {"kind":"Model","response":{"status":500,"raw":"failed"}},
        {"kind":"Model","response":{"text":""}}
    ]}})];
    let before = events.clone();
    let rows = crate::exchanges::inspector(&events);
    let content = |i: usize| rows[i].sides()[0].model_content();
    let one = content(0).unwrap();
    let (text, calls) = one.as_str().unwrap().split_once("\n\n").unwrap();
    assert_eq!(text, "Hello");
    assert_eq!(
        serde_json::from_str::<Value>(calls).unwrap()["tool_calls"][0],
        call
    );
    assert_eq!(content(1).unwrap(), calls);
    assert!(content(2).is_none() && content(3).is_none());
    assert_eq!(content(4).unwrap(), "");
    assert_eq!(events, before);
}
