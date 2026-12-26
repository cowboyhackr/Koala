// Derive the local transcript from this turn's receipts. Never send code,
// private source details or an expanded answer back as conversation history.
use crate::store::{Chat, Message};
use serde_json::Value;
use std::{borrow::Cow, fmt::Write};

fn literal(raw: &str) -> String {
    let mut result = String::new();
    for ch in raw.chars() {
        if "\\\x60*_[]<>|~".contains(ch) {
            result.push('\\');
        }
        result.push(if ch.is_control() { ' ' } else { ch });
    }
    result
}
fn value(v: &Value) -> String {
    match v {
        Value::String(t) => literal(t),
        Value::Null => "none".into(),
        _ => literal(&v.to_string()),
    }
}
fn label(title: &Value, link: &Value) -> String {
    let title = value(title);
    let Some(url) = link
        .as_str()
        .and_then(|s| crate::services::public_url(s).ok())
    else {
        return title;
    };
    format!("[{title}](<{}>)", url.as_str())
}
pub const PAGE: usize = 40;
fn coverage(out: &mut String, rows: &[Value], range: std::ops::Range<usize>) -> usize {
    let mut total = 0usize;
    if rows.is_empty() {
        return 0;
    }
    out.push_str("\n\n### Source checks\n");
    for r in rows {
        let _ = write!(
            out,
            "\n- {} — {}",
            label(&r["source"], &r["url"]),
            value(&r["status"])
        );
        if let Some(error) = r["error"].as_str() {
            let _ = write!(out, " · {}", literal(error));
            continue;
        }
        let changes = r["changes"]
            .as_array()
            .map(Vec::as_slice)
            .unwrap_or_default();
        let _ = write!(out, " ({} records", value(&r["records"]));
        if let Some(sample) = r["sampled"].as_u64() {
            let _ = write!(out, ", {sample} sampled");
        } else if !changes.is_empty() {
            let _ = write!(
                out,
                ", {} {}",
                changes.len(),
                if changes.len() == 1 {
                    "update"
                } else {
                    "updates"
                }
            );
        }
        out.push(')');
        let first = range.start.saturating_sub(total);
        let last = range.end.saturating_sub(total).min(changes.len());
        total += changes.len();
        for change in changes.get(first..last).unwrap_or_default() {
            let _ = write!(
                out,
                "\n  - {} · {}",
                value(&change["kind"]),
                label(&change["title"], &change["url"])
            );
            for key in ["id", "date"] {
                if let Some(text) = change[key].as_str().filter(|s| !s.is_empty()) {
                    let _ = write!(out, " · {}", literal(text));
                }
            }
            for (k, item) in change["fields"].as_object().into_iter().flatten() {
                let _ = write!(out, " · {}: ", literal(k));
                if item.get("from").is_some() && item.get("to").is_some() {
                    let _ = write!(out, "{} → {}", value(&item["from"]), value(&item["to"]));
                } else {
                    out.push_str(&value(item))
                }
            }
            if let Some(detail) = change["excerpt"].as_str().filter(|s| !s.is_empty()) {
                let _ = write!(out, " · {}", literal(detail));
            }
        }
    }
    total
}
impl Chat {
    pub fn displayed_answer<'a>(&self, m: &'a Message) -> Cow<'a, str> {
        self.answer_page(m, 0..usize::MAX).0
    }
    pub fn answer_page<'a>(
        &self,
        m: &'a Message,
        range: std::ops::Range<usize>,
    ) -> (Cow<'a, str>, usize) {
        let mut answer = Cow::Borrowed(m.content.as_str());
        if m.role != "assistant" || m.incomplete {
            return (answer, 0);
        }
        let Some(events) = m.event_range.and_then(|[a, b]| self.events.get(a..b)) else {
            return (answer, 0);
        };
        let mut checks = None;
        let mut programs = Vec::new();
        for event in crate::crawler::scoped_records(self, events, false) {
            if !event["error"].is_null() {
                continue;
            }
            let result = &event["result"];
            match event["action"]["tool"].as_str() {
                Some("read_sources") => checks = result["sources"].as_array(),
                Some("code")
                    if result["program"].is_object()
                        && crate::fabrication::generated_path(event).is_some() =>
                {
                    programs.push(&result["program"])
                }
                _ => {}
            }
        }
        let total = checks.map_or(0, |rows| coverage(answer.to_mut(), rows, range));
        for p in programs {
            let Some(source) = p["source"].as_str() else {
                continue;
            };
            let out = answer.to_mut();
            out.push_str("\n\n**Saved source**\n\n");
            for line in source.lines() {
                let _ = writeln!(out, "    {line}");
            }
            if let Some(instructions) = p["runInstructions"]
                .as_str()
                .or_else(|| p["instructionsError"].as_str())
            {
                let _ = write!(out, "\n**Run from the source folder**\n\n{instructions}");
            }
        }
        (answer, total)
    }
}

#[test]
fn supplements_require_success_and_the_recorded_message_scope() {
    use serde_json::json;
    let mut c = Chat {
        project: "book".into(),
        ..Default::default()
    };
    c.events = vec![
        json!({"scope":"project","project":"book","request":{}}),
        json!({"action":{"tool":"read_sources"},"result":{"sources":[{"source":"Library","status":"Changed","records":3,"url":"https://example.org/","changes":[{"title":"Index","kind":"Changed","fields":{"edition":{"from":"I","to":"II"}}}]},{"source":"Missing","status":"Access failed","error":"Unavailable"}]}}),
        json!({"action":{"tool":"code"},"result":{"folder":crate::store::id(),"program":{"language":"Rust","filename":"main.rs","source":"fn main() {\n    // sample\n}","runInstructions":"Run rustc."}}}),
        json!({"action":{"tool":"code"},"result":{"folderError":"Full","program":{"language":"Rust","source":"Unsaved"}}}),
        json!({"action":{"tool":"read_sources"},"result":{"sources":[{"source":"Later"}]}}),
    ];
    let mut m = Message::new("assistant", "Finished".into());
    m.event_range = Some([0, 4]);
    let text = c.displayed_answer(&m);
    for part in [
        "Library",
        "I → II",
        "Unavailable",
        "Saved source",
        "    fn main()",
        "Run rustc.",
    ] {
        assert!(text.contains(part), "{text}")
    }
    assert!(!text.contains("Later") && !text.contains("Unsaved"));
    assert_eq!(m.content, "Finished");
    c.project = "new".into();
    assert_eq!(c.displayed_answer(&m), "Finished");
    c.agent = "different".into();
    assert_eq!(c.displayed_answer(&m), "Finished");
    c.events[0] = json!({"scope":"agent","agent":"different","request":{}});
    assert!(c.displayed_answer(&m).contains("Run rustc."));
    c.events[2]["agent"] = json!("elsewhere");
    assert!(!c.displayed_answer(&m).contains("Run rustc."));
    c.events[1]["scope"] = json!("legacy");
    assert_eq!(c.displayed_answer(&m), "Finished");
    m.incomplete = true;
    assert_eq!(c.displayed_answer(&m), "Finished");
}

#[test]
fn source_pages_cross_providers_without_truncating_copy() {
    use serde_json::json;
    let mut c = Chat {
        project: "one".into(),
        ..Default::default()
    };
    let items = (0..PAGE)
        .map(|n| json!({"kind":"Changed","title":format!("item{n}")}))
        .collect::<Vec<_>>();
    c.events = vec![
        json!({"scope":"project","project":"one","request":{}}),
        json!({"action":{"tool":"read_sources"},"result":{"sources":[{"source":"A","changes":items},{"source":"B","changes":[{"title":"last record"}]}]}}),
    ];
    let mut m = Message::new("assistant", "Done".into());
    m.event_range = Some([0, 2]);
    let (first, count) = c.answer_page(&m, 0..PAGE);
    assert_eq!(count, PAGE + 1);
    assert!(first.contains("item0") && !first.contains("last record"));
    let (last, _) = c.answer_page(&m, PAGE..PAGE * 2);
    assert!(!last.contains("item0") && last.contains("last record"));
    let copy = c.displayed_answer(&m);
    assert!(copy.contains("item0") && copy.contains("last record"));
}
