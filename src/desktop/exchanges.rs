//! A turn borrows consecutive events. Preserve original indexes for drill-down and copy.
use serde_json::Value;
use std::ops::Range;
mod history;
pub(crate) use history::instant;

pub struct Turn<'a> {
    pub first: usize,
    pub archived: Option<usize>,
    pub depth: usize,
    pub before_ms: Option<i64>,
    pub start_ms: Option<i64>,
    pub longest: f64,
    pub finish: Option<(i64, i64)>,
    pub records: &'a [Value],
}
pub fn turns(events: &[Value]) -> Vec<Turn<'_>> {
    let mut result = vec![];
    let mut i = 0;
    while i < events.len() {
        let start = i;
        i += 1;
        if events[start].get("request").is_some() {
            if events.get(i).is_some_and(|v| {
                v.get("usage").is_some()
                    && v.get("response").is_none()
                    && v.get("request").is_none()
            }) {
                i += 1;
            }
            if events
                .get(i)
                .is_some_and(|v| v.get("response").is_some() && v.get("request").is_none())
            {
                i += 1;
                if events.get(i).is_some_and(|v| v.get("tool_calls").is_some()) {
                    i += 1;
                }
            }
        }
        result.push(Turn {
            first: start,
            archived: None,
            depth: 0,
            before_ms: None,
            start_ms: None,
            longest: 0.,
            finish: None,
            records: &events[start..i],
        });
    }
    result
}
// Only the inspector projects imported exchanges. They must not become live
// requests, tool results, permissions, or a source of workload statistics.
pub fn inspector(events: &[Value]) -> Vec<Turn<'_>> {
    let mut rows = vec![];
    for group in turns(events) {
        // The context inspector still needs the exact snapshot. If it is also
        // in a saved run, present the model call only once in this view.
        if group.records[0]["snapshotOf"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .and_then(|n| events.get(..group.first)?.get(n))
            .is_some_and(|v| {
                v.pointer("/historicalRun/exchanges")
                    .and_then(Value::as_array)
                    .is_some_and(|a| !a.is_empty())
            })
        {
            continue;
        }
        let Some(list) = group.records[0]
            .pointer("/historicalRun/exchanges")
            .and_then(Value::as_array)
            .filter(|v| !v.is_empty())
        else {
            rows.push(group);
            continue;
        };
        let mut ends: Vec<(usize, Option<i64>)> = vec![];
        let first = rows.len();
        let run_start = history::instant(&group.records[0]["historicalRun"]["startedAt"]);
        let mut previous = run_start;
        for (i, entry) in list.iter().enumerate() {
            while ends.last().is_some_and(|(end, _)| *end <= i) {
                previous = ends.pop().and_then(|(_, finish)| finish);
            }
            let mut row = Turn {
                first: group.first,
                archived: Some(i),
                depth: ends.len(),
                records: std::slice::from_ref(entry),
                before_ms: None,
                start_ms: run_start,
                longest: 0.,
                finish: None,
            };
            let started = row.recorded_ms(true);
            let finished = row.recorded_ms(false);
            row.before_ms = started
                .zip(previous)
                .and_then(|(s, p)| s.checked_sub(p))
                .filter(|d| *d >= 0);
            rows.push(row);
            previous = finished;
            if let Some(count) = entry["nestedExchanges"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
                && let Some(end) = (i + 1).checked_add(count)
                && end <= ends.last().map_or(list.len(), |item| item.0)
                && ends.len() < 6
            {
                ends.push((end, finished));
                previous = started;
            }
        }
        let last = ends.first().map_or(previous, |(_, end)| *end);
        let finished = history::instant(&group.records[0]["historicalRun"]["finishedAt"]);
        if run_start.is_some()
            && let Some((end, prior)) = finished.zip(last)
            && let Some(ms) = end.checked_sub(prior).filter(|n| *n >= 0)
        {
            rows.last_mut().unwrap().finish = Some((end, ms));
        }
        let section = &mut rows[first..];
        let longest = section
            .iter()
            .flat_map(|t| {
                [
                    t.before_ms.map(|d| d as f64),
                    t.elapsed(),
                    t.finish.map(|(_, d)| d as f64),
                ]
            })
            .flatten()
            .fold(0., f64::max);
        for t in section {
            t.longest = longest;
        }
    }
    rows
}
impl Turn<'_> {
    pub fn key(&self) -> String {
        self.archived.map_or_else(
            || self.first.to_string(),
            |i| format!("{}/history/{i}", self.first),
        )
    }
    pub fn title(&self) -> String {
        let e = &self.records[0];
        if self.archived.is_some()
            && let Some(kind) = e["kind"].as_str()
        {
            return if kind == "Tool" {
                format!(
                    "Tool: {}",
                    e["request"]["name"].as_str().unwrap_or("Unknown")
                )
            } else {
                kind.to_owned()
            };
        }
        if let Some(report) = e.get("designReview") {
            let stage = if report["stage"] == "layout" {
                "Website layout"
            } else {
                "Design review"
            };
            let status = report["status"].as_str().unwrap_or("unknown");
            return format!("{stage} · {status}");
        }
        if e["browserTrigger"] == true {
            return "Run requested from browser".into();
        }
        if e["delivery"] == "Talk2Machine" {
            return match e["receipt"]["status"].as_str() {
                Some("Sent") => "Email reply sent",
                Some("Denied") => "Email reply denied",
                Some("Unconfirmed") => "Email delivery unconfirmed",
                _ => "Email delivery",
            }
            .into();
        }
        if e.get("request").is_some() {
            format!(
                "Model: {}",
                e["request"]["model"].as_str().unwrap_or("Unknown")
            )
        } else if let Some(action) = e.get("action") {
            format!("Tool: {}", action["tool"].as_str().unwrap_or("Unknown"))
        } else {
            for (k, title) in [
                ("error", "Error"),
                ("retry", "Retry"),
                ("response", "Response"),
                ("delivery", "Delivery"),
                ("tool_calls", "Tool call"),
                ("usage", "Tokens"),
            ] {
                if e.get(k).is_some() {
                    return title.into();
                }
            }
            "Record".into()
        }
    }
    pub fn excerpt(&self, q: &str) -> Option<(String, Range<usize>)> {
        if q.is_empty() {
            return None;
        }
        for event in self.records {
            // The encoded stream is storage, not searchable response text.
            // Keep the request, assembled response and usage searchable without
            // expanding every model trace on each keystroke.
            let projected;
            let event = if event["modelStream"]["eventsGzip"].is_string() {
                projected = Value::Object(
                    event
                        .as_object()?
                        .iter()
                        .filter(|(k, _)| *k != "modelStream")
                        .map(|(k, v)| (k.clone(), v.clone()))
                        .collect(),
                );
                &projected
            } else {
                event
            };
            let json = serde_json::to_string_pretty(event).ok()?;
            if let Some(hit) = excerpt(&json, q).or_else(|| decoded(event, q)) {
                return Some(hit);
            }
        }
        None
    }
}
pub(super) fn decoded(e: &Value, q: &str) -> Option<(String, Range<usize>)> {
    match e {
        Value::String(s) => excerpt(s, q),
        Value::Array(v) => v.iter().find_map(|v| decoded(v, q)),
        Value::Object(o) => o
            .iter()
            .find_map(|(k, v)| excerpt(k, q).or_else(|| decoded(v, q))),
        _ => None,
    }
}
pub(super) fn excerpt(text: &str, q: &str) -> Option<(String, Range<usize>)> {
    let i = text.find(q)?;
    let end = i + q.len();
    let start = text[..i].char_indices().rev().nth(41).map_or(0, |(i, _)| i);
    let last = text[end..]
        .char_indices()
        .nth(60)
        .map_or(text.len(), |(i, _)| end + i);
    let mut s = String::new();
    if start > 0 {
        s.push('…');
    }
    let a = s.len() + i - start;
    s.push_str(&text[start..last]);
    if last < text.len() {
        s.push('…');
    }
    Some((s, a..a + q.len()))
}
impl Turn<'_> {
    pub fn archive_without_exchanges(&self) -> bool {
        self.archived.is_none()
            && self
                .records
                .first()
                .is_some_and(|e| e["historicalRun"].is_object())
    }
}
pub fn totals(turns: &[Turn<'_>]) -> String {
    let mut count = 0;
    let mut total = 0u64;
    let mut any = false;
    let mut missing = false;
    for turn in turns {
        if turn.archive_without_exchanges() {
            continue;
        }
        count += 1;
        let mut found = false;
        if let Some(usage) = turn.usage() {
            found = true;
            for field in ["input", "output"] {
                if let Some(n) = usage[field].as_u64() {
                    any = true;
                    total = total.saturating_add(n)
                } else {
                    missing = true
                }
            }
        }
        missing |= !found && turn.model();
    }
    let tokens = if !any && missing {
        "Tokens not recorded".into()
    } else {
        let mut n = total.to_string();
        for i in (1..n.len())
            .rev()
            .filter(|i| (n.len() - i).is_multiple_of(3))
            .collect::<Vec<_>>()
        {
            n.insert(i, ',');
        }
        format!(
            "{n} token{}{}",
            if total == 1 { "" } else { "s" },
            if missing { " (partial)" } else { "" }
        )
    };
    format!(
        "{} turn{}   {tokens}",
        count,
        if count == 1 { "" } else { "s" }
    )
}

#[test]
fn partial_measurements_keep_their_original_turn_and_raw_index() {
    use serde_json::json;
    let events = [
        json!({"request":{"model":"local"}}),
        json!({"usage":{"input":1200,"output":8}}),
        json!({"response":"yes"}),
        json!({"tool_calls":[{}]}),
        json!({"action":{"tool":"calculate"}}),
        json!({"request":{}}),
        json!({"retry":"failed"}),
    ];
    let t = turns(&events);
    assert_eq!(totals(&t), "4 turns   1,208 tokens (partial)");
    assert_eq!(t[1].first, 4);
    assert_eq!(t[1].title(), "Tool: calculate");
    assert_eq!(t[0].records.len(), 4);
    assert_eq!(totals(&t[2..]), "2 turns   Tokens not recorded");
}
#[test]
fn search_includes_unexpanded_keys_quotes_and_unicode_values() {
    let events = [
        serde_json::json!({"request":{"nested":[{"quoted \"key\"":format!("{}\n検索 \"a\" {}","é".repeat(70),"λ".repeat(90))}]}}),
    ];
    let t = turns(&events);
    for q in ["quoted \"key\"", "\n検索 \"a\"", "nested", "検索"] {
        let (text, span) = t[0].excerpt(q).unwrap();
        assert_eq!(&text[span], q);
    }
    assert!(t[0].excerpt("missing").is_none());
    let trace =
        [serde_json::json!({"usage":{"output":47},"modelStream":{"eventsGzip":"encoded-data"}})];
    let t = turns(&trace);
    assert!(t[0].excerpt("encoded-data").is_none());
    assert!(t[0].excerpt("47").is_some());
}

// Only decode complete newline escapes for display. Copy and search always use the source.
pub fn display(source: String, expanded: bool) -> String {
    if !expanded || !source.contains('\\') {
        return source;
    }
    let mut out = String::with_capacity(source.len());
    let mut input = source.chars();
    while let Some(c) = input.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match input.next() {
            Some('r') => {
                if input.as_str().starts_with("\\n") {
                    input.next();
                    input.next();
                }
                out.push('\n');
            }
            Some('n') => out.push('\n'),
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
            None => out.push('\\'),
        }
    }
    out
}
#[test]
fn raw_display_keeps_paths_code_and_source_unchanged() {
    let source = r#"["c:\\new\\repo","end\r\nnext\rline\ntext","\\n","\""]"#;
    let shown = display(source.to_owned(), true);
    assert!(shown.contains(r#"c:\\new\\repo"#));
    assert!(shown.contains("end\nnext\nline\ntext"));
    assert!(shown.contains(r#""\\n","\"""#));
    assert_eq!(display(source.into(), false), source);
}

#[test]
fn imported_exchanges_keep_their_paths_and_never_cross_a_run_boundary() {
    use serde_json::json;
    let events = [
        json!({"scope":"legacy","historicalRun":{"exchanges":[
            {"kind":"Tool","request":{"name":"Review"},"nestedExchanges":2,"response":{"result":"done"}},
            {"kind":"Tool","request":{"name":"Check"},"nestedExchanges":1,"response":{"result":"complete"}},
            {"kind":"Model","request":{"model":"local"},"response":{"text":"Find this phrase"}},
            {"kind":"Tool","request":{"name":"Another"},"nestedExchanges":u64::MAX},
            {"kind":"Model","request":{"model":"local"},"response":{"text":"other"}}
        ]}}),
        json!({"scope":"legacy","historicalRun":{"exchanges":[{"kind":"Model","request":{"model":"local"},"response":"different"}]}}),
        json!({"request":{"model":"current"}}),
        json!({"response":"answer"}),
    ];
    assert_eq!(turns(&events).len(), 3);
    let list = inspector(&events);
    assert_eq!(
        list.iter().map(|t| t.depth).collect::<Vec<_>>(),
        [0, 1, 2, 0, 0, 0, 0]
    );
    assert_eq!(list[1].title(), "Tool: Check");
    assert!(!list[1].model());
    assert!(list[2].model());
    assert_eq!(
        list.iter()
            .filter(|t| t.excerpt("phrase").is_some())
            .count(),
        1
    );
    assert_ne!(list[2].key(), list[4].key());
    assert_ne!(list[2].key(), list[5].key());
    for t in &list {
        for side in t.sides() {
            assert_eq!(events[side.event].pointer(&side.root()), Some(side.payload));
            assert_eq!(
                events[side.event].pointer(&side.record_root()),
                Some(side.raw)
            );
        }
    }
    assert_eq!(list.last().unwrap().records.len(), 2);
}
