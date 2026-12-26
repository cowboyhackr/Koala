//! A list decision covers every remaining page of one authorized directory.
//! Freeze sorted names once. A page offset can only advance in this snapshot.
//! No file contents are read. Inspector pages stay out of the model request.
use crate::store::{Connection, Result, Scope};
use serde_json::{Value, json};
use std::time::Instant;

const LIMIT: usize = 512_000;
const PAGE: usize = 100;

#[derive(Default)]
pub(super) struct Trace {
    pub patched: Option<Value>,
    pub browser_events: Option<Value>,
    pub confirmations: Vec<Value>,
    pub mail_reads: Vec<Value>,
    pages: Vec<Value>,
}
impl Trace {
    pub fn record(&mut self, mut event: Value) -> Value {
        if !self.confirmations.is_empty() {
            event["confirmations"] = Value::Array(std::mem::take(&mut self.confirmations));
        }
        if let Some(events) = self.browser_events.take() {
            event["browserCheckEvents"] = events;
        }
        if !self.mail_reads.is_empty() {
            event["mailReads"] = Value::Array(std::mem::take(&mut self.mail_reads));
        }
        if !self.pages.is_empty() {
            if !event["result"].is_object() {
                event["result"] = json!({"incomplete":true});
            }
            event["result"]["directoryPages"] = Value::Array(std::mem::take(&mut self.pages));
        }
        event
    }
}

fn page_bytes(prior: usize, page: &Value) -> Result<usize> {
    let total = prior.saturating_add(page.to_string().len());
    if total > LIMIT {
        return Err("The directory listing exceeds 512 KB. Choose a smaller folder.".into());
    }
    Ok(total)
}

pub(super) fn collect(
    scope: &Scope,
    connections: &[Connection],
    action: &Value,
    trace: &mut Trace,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let unified = action["tool"] == "project_files";
    if action.as_object().is_none_or(|o| {
        o.keys().any(|k| {
            !(matches!(k.as_str(), "tool" | "connection" | "path" | "offset")
                || unified && matches!(k.as_str(), "action" | "limit"))
        })
    }) {
        return Err("Invalid directory listing arguments.".into());
    }
    let page_size = match action.get("limit") {
        None => PAGE,
        Some(n) => n
            .as_u64()
            .filter(|n| (1..=24000).contains(n))
            .ok_or("Invalid directory page limit.")?
            .min(PAGE as u64) as usize,
    };
    let path = match action.get("path") {
        None => ".",
        Some(v) => v.as_str().ok_or("Use a relative directory path.")?,
    };
    let mut offset = match action.get("offset") {
        None => 0,
        Some(v) => v
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("Invalid page offset.")?,
    };
    let start = offset;
    let id = action["connection"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Select a folder connection.")?;
    let folder = || {
        connections
            .iter()
            .find(|c| c.id == id && scope.connections.contains(&c.id))
            .ok_or_else(|| "Connection not authorized.".to_string())
    };
    check()?;
    let mut since = Instant::now();
    let entries: Vec<_> = if let Some(root) = &scope.grants.reflection {
        if id != crate::REFLECTION || std::path::Path::new(&folder()?.folder) != root {
            return Err("Select the Reflection root.".into());
        }
        crate::reflection::modules(root, path)?
    } else {
        folder()?.list(path)?
    };
    if offset > entries.len() {
        return Err("Invalid page offset.".into());
    }
    let mut bytes = 0;
    loop {
        if offset != start {
            check()?;
        }
        if scope.grants.reflection.is_none() {
            let grant = folder()?;
            grant.checked(path, true)?;
            if let Some(file) = grant.project_path.as_deref().filter(|s| *s != ".") {
                grant.checked(file, false)?;
            }
        }
        let end = offset.saturating_add(page_size).min(entries.len());
        let next = (end < entries.len()).then_some(end);
        let mut page = json!({"offset":offset,"entries":entries[offset..end],"next_offset":next});
        bytes = page_bytes(bytes, &page)?;
        page["durationMs"] = json!(since.elapsed().as_millis());
        trace.pages.push(page);
        let Some(after) = next else { break };
        offset = after;
        since = Instant::now();
    }
    Ok(
        json!({"entries":entries[start..],"entryCount":entries.len()-start,"next_offset":null,"next":null}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Chat, id};
    use std::fs;
    #[test]
    fn grants_apply_on_every_page_and_on_cancel() {
        let root = std::env::temp_dir().join(id());
        fs::create_dir_all(root.join("docs")).unwrap();
        fs::write(root.join("other"), "private").unwrap();
        for i in 0..102 {
            fs::write(root.join(format!("docs/{i:03}")), "unused").unwrap();
        }
        let folder = Connection {
            id: "local".into(),
            folder: root.to_string_lossy().into(),
            readable: vec!["docs".into()],
            ..Default::default()
        };
        let scope = Scope {
            connections: vec!["local".into()],
            tools: vec!["list_files".into()],
            ..Default::default()
        };
        let list = json!({"tool":"list_files","connection":"local"});
        let rows = super::super::tool(&scope, std::slice::from_ref(&folder), &list, "")
            .unwrap()
            .0;
        assert_eq!(rows["entries"], json!([["docs", true]]));
        let mut action = list.clone();
        action["path"] = json!("docs");
        let mut trace = Trace::default();
        let mut calls = 0;
        let result = collect(
            &scope,
            std::slice::from_ref(&folder),
            &action,
            &mut trace,
            || {
                calls += 1;
                if calls == 2 {
                    return Err("Stopped.".into());
                }
                Ok(())
            },
        );
        assert_eq!(result.unwrap_err(), "Stopped.");
        let event = trace.record(json!({"action":action,"error":"Stopped."}));
        let report = crate::run_report::markdown(
            &Chat {
                events: vec![event],
                ..Default::default()
            },
            false,
        );
        assert!(
            report.contains("100 entries · Incomplete")
                && report.contains("File · 099")
                && !report.contains("File · 100")
        );
        action["offset"] = json!(100);
        let rest = super::super::tool(&scope, std::slice::from_ref(&folder), &action, "")
            .unwrap()
            .0;
        assert_eq!(rest["entryCount"], 2);
        assert_eq!(rest["entries"][1][0], "101");
        for bad in [json!(103), json!(-1), json!("0"), json!(0.5), json!(true)] {
            action["offset"] = bad;
            assert!(
                super::super::tool(&scope, std::slice::from_ref(&folder), &action, "").is_err()
            );
        }
        for bad in [json!("../"), json!("other"), json!(null), json!(1)] {
            action = list.clone();
            action["path"] = bad;
            assert!(
                super::super::tool(&scope, std::slice::from_ref(&folder), &action, "").is_err()
            );
        }
        let mut single = folder;
        single.project_path = Some("docs/001".into());
        let leaf = super::super::tool(&scope, &[single], &list, "").unwrap().0;
        assert_eq!(leaf["entries"], json!([["docs/001", false]]));
        fs::remove_dir_all(root).unwrap();
    }
    #[test]
    fn reports_handle_historical_entries_and_partial_offsets() {
        let c = Chat {
            events: vec![
                json!({"action":{"tool":"list_files","path":"directory"},"result":{"entries":[["older",true],["paper.txt",false]],"next_offset":100}}),
                json!({"action":{"tool":"list_files"},"result":{"entries":[{"name":"a.txt","kind":"file"}],"entryCount":1}}),
            ],
            ..Default::default()
        };
        let s = crate::run_report::markdown(&c, false);
        assert!(
            s.contains("Folder · older")
                && s.contains("File · paper.txt")
                && s.contains("File · a.txt")
        );
        assert_eq!(s.matches("Incomplete").count(), 1);
    }
}

#[test]
fn page_limit_counts_encoded_bytes_before_including_another_page() {
    let page = json!({"entries":[["記録",false]],"offset":0,"next_offset":1});
    let n = page.to_string().len();
    assert_eq!(page_bytes(LIMIT - n, &page), Ok(LIMIT));
    assert!(page_bytes(LIMIT - n + 1, &page).is_err());
}
#[test]
fn legacy_pages_only_continue_the_matching_folder_at_the_expected_offset() {
    use crate::{run_report::listings, store::Chat};
    let mut chat = Chat::default();
    let page = |connection: &str, offset: usize, next: Option<usize>, name: &str| json!({"action":{"tool":"list_files","connection":connection,"path":"docs","offset":offset},"result":{"entries":[[name,false]],"next_offset":next}});
    chat.events = vec![
        page("a", 0, Some(1), "first"),
        page("b", 1, None, "other"),
        page("a", 1, None, "second"),
        page("a", 3, None, "gap"),
    ];
    let lists = listings(&chat);
    assert_eq!(lists.len(), 3);
    assert!(!lists[0].incomplete());
    assert_eq!(lists[0].text(), "first\nsecond");
    assert!(lists[1].incomplete() && lists[2].incomplete());
}
