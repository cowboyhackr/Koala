//! Display-only labels from Koala. A historical path is never
//! resolved against the current filesystem or a replacement connection.
use crate::{changes::Saved, exchanges::instant};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Resources {
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub changes: Vec<Saved>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub boundary: Option<[usize; 2]>,
    pub connections: Vec<(String, String, String)>,
    pub paths: Vec<(String, String, String)>,
}
fn field(v: &Value, limit: usize) -> Option<&str> {
    v.as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= limit && !s.chars().any(char::is_control))
}
impl Resources {
    pub fn empty(&self) -> bool {
        self.connections.is_empty() && self.paths.is_empty()
    }
    pub fn collect(item: &Value, events: &[Value]) -> Self {
        let mut out = Self::default();
        let mut keys = HashMap::<(String, String), usize>::new();
        let mut paths = std::collections::HashSet::new();
        let mut connection = |kind: &str, id: &str, name: &str| {
            if id.is_empty() {
                return;
            }
            let key = (kind.to_owned(), id.to_owned());
            if let Some(i) = keys.get(&key) {
                if !name.is_empty() && name != id {
                    out.connections[*i].2 = name.to_owned();
                }
            } else if keys.len() < 512 {
                keys.insert(key, out.connections.len());
                out.connections.push((
                    kind.to_owned(),
                    id.to_owned(),
                    if name.is_empty() { id } else { name }.to_owned(),
                ));
            }
        };
        let mut path = |id: &str, workspace: &str, v: &Value| {
            if out.paths.len() >= 512 {
                return;
            }
            if let Some(s) = field(v, 4096) {
                let key = (id.to_owned(), workspace.to_owned(), s.to_owned());
                if paths.insert(key.clone()) {
                    out.paths.push(key);
                }
            }
        };
        let runs = events
            .iter()
            .filter(|e| e["scope"] == "legacy")
            .filter_map(|e| e.get("historicalRun"));
        for (record, root) in std::iter::once((item, true)).chain(runs.map(|r| (r, false))) {
            let usage = if root { record } else { &record["usage"] };
            for x in usage[if root {
                "usedConnections"
            } else {
                "connections"
            }]
            .as_array()
            .into_iter()
            .flatten()
            {
                connection(
                    field(&x["kind"], 32).unwrap_or("project"),
                    field(&x["id"], 256).unwrap_or(""),
                    field(&x["name"], 320).unwrap_or(""),
                );
            }
            for x in usage[if root { "usedPaths" } else { "paths" }]
                .as_array()
                .into_iter()
                .flatten()
            {
                path(
                    field(&x["connectionId"], 256).unwrap_or(""),
                    field(&x["workspaceId"], 256).unwrap_or(""),
                    &x["path"],
                );
            }
            if root {
                continue;
            }
            for x in record["exchanges"].as_array().into_iter().flatten() {
                let kind = match x["kind"].as_str() {
                    Some("Tool") => "project",
                    Some("File list" | "File read" | "File write") => "files",
                    Some("Email search" | "Email read") => "account",
                    _ => continue,
                };
                let req = &x["request"];
                let result = &x["response"];
                let input = &req["input"];
                let id = [
                    &input["connectionId"],
                    &req["connectionId"],
                    &req["endpointId"],
                ]
                .into_iter()
                .find_map(|v| field(v, 256))
                .unwrap_or("");
                let label = ["mailbox", "endpointPath", "connectionName"]
                    .iter()
                    .find_map(|k| field(&req[*k], 320))
                    .unwrap_or("");
                connection(kind, id, label);
                if kind == "files" {
                    for v in [&req["endpointPath"], &req["path"], &result["path"]] {
                        path(id, "", v);
                    }
                } else if kind == "project" {
                    let w = field(&input["workspaceId"], 256)
                        .or_else(|| field(&result["workspaceId"], 256))
                        .unwrap_or("");
                    path(id, w, &input["path"]);
                    for v in input["paths"].as_array().into_iter().flatten() {
                        path(id, w, v);
                    }
                    for v in [
                        &req["cwd"],
                        &result["cwd"],
                        &result["path"],
                        &result["repositoryRoot"],
                        &result["savedFile"],
                        &result["chatFile"],
                    ] {
                        path(id, w, v);
                    }
                }
            }
        }
        out
    }
}

#[test]
fn imported_drafts_and_accounts_keep_distinct_labels_without_live_grants() {
    use serde_json::json;
    let records = vec![
        json!({"scope":"legacy","historicalRun":{"usage":{"connections":[{"id":"team","name":"Project folder"}],"paths":[{"connectionId":"team","path":"index.md","workspaceId":"first"}]},"exchanges":[
            {"kind":"Tool","request":{"input":{"connectionId":"team","workspaceId":"other","path":"index.md"}},"response":{"path":"index.md"}},
            {"kind":"Email search","request":{"connectionId":"team","mailbox":"Inbox"}},
            {"kind":"File read","request":{"endpointId":"docs","endpointPath":"notes","path":"notes"}}
        ]}}),
        json!({"scope":"project","historicalRun":{"usage":{"paths":[{"path":"ignored"}]}}}),
    ];
    let out = super::archive_resources::Resources::collect(&Value::Null, &records);
    assert_eq!(out.connections.len(), 3);
    assert_eq!(out.connections[0].2, "Project folder");
    assert_eq!(out.paths.len(), 3);
    assert_ne!(out.paths[0].1, out.paths[1].1);
}

// The path index is local to the frozen imported list. It can never be used
// to open a live connection or select a tool event in the new workspace.
impl Resources {
    pub fn restore_markers(&mut self, item: &Value, events: &[Value], messages: usize) {
        if self.paths.is_empty() {
            return;
        }
        let runs = || {
            events
                .iter()
                .filter(|e| e["scope"] == "legacy")
                .filter_map(|e| e.get("historicalRun"))
        };
        let start = instant(&item["currentResourceRunStartedAt"]).or_else(|| {
            runs()
                .filter(|r| r["usage"].is_object() || r["exchanges"].is_array())
                .filter_map(|r| instant(&r["startedAt"]))
                .max()
        });
        let indices: HashMap<_, _> = self
            .paths
            .iter()
            .enumerate()
            .map(|(i, (c, w, p))| ((c.as_str(), w.as_str(), p.as_str()), i))
            .collect();
        let mut seen = std::collections::HashSet::new();
        let mut record = |key: (&str, &str, &str),
                          begin: &Value,
                          end: &Value,
                          diff: &Value,
                          exchange: Option<&Value>| {
            let Some(&n) = indices.get(&key) else {
                return;
            };
            let Some(finish) = instant(end) else {
                return;
            };
            let began = instant(begin);
            if self.changes.len() >= 64
                || !(1..=253402300799999).contains(&finish)
                || start.is_some_and(|min| began.is_none_or(|t| t < min))
                || began.is_some_and(|t| t > finish)
                || seen.contains(&(n, began, finish))
            {
                return;
            }
            if let Some(mut saved) = import_change(diff, exchange) {
                seen.insert((n, began, finish));
                saved.event = n;
                saved.time = finish / 1000;
                self.changes.push(saved);
            }
        };
        for paths in std::iter::once(&item["usedPaths"]).chain(runs().map(|r| &r["usage"]["paths"]))
        {
            for x in paths.as_array().into_iter().flatten() {
                let key = (
                    x["connectionId"].as_str().unwrap_or(""),
                    x["workspaceId"].as_str().unwrap_or(""),
                    x["path"].as_str().unwrap_or(""),
                );
                for d in x["changes"].as_array().into_iter().flatten() {
                    record(key, &d["operationStartedAt"], &d["changedAt"], d, None);
                }
            }
        }
        for x in runs().filter_map(|r| r["exchanges"].as_array()).flatten() {
            let req = &x["request"];
            let input = &req["input"];
            let res = &x["response"];
            let legacy = x["kind"] == "File write";
            if !legacy
                && !(x["kind"] == "Tool"
                    && req["id"] == "builtin-project-files"
                    && matches!(input["action"].as_str(), Some("patch" | "create")))
            {
                continue;
            }
            if !res.is_object()
                || [&x["error"], &res["error"]]
                    .iter()
                    .any(|e| !e.is_null() && e.as_str() != Some("") && e.as_bool() != Some(false))
                || res["status"] == "failed"
                || res["status"].as_u64().is_some_and(|s| s >= 400)
                || res.get("fileChange").is_some_and(Value::is_null)
            {
                continue;
            }
            fn first(values: [&Value; 3]) -> &str {
                values.into_iter().find_map(Value::as_str).unwrap_or("")
            }
            let id = first([
                &input["connectionId"],
                &req["connectionId"],
                &req["endpointId"],
            ]);
            let workspace = if legacy {
                ""
            } else {
                first([&input["workspaceId"], &res["workspaceId"], &Value::Null])
            };
            let path = first([&res["path"], &input["path"], &req["path"]]);
            let path = if legacy && path.is_empty() {
                req["endpointPath"].as_str().unwrap_or("")
            } else {
                path
            };
            record(
                (id, workspace, path),
                &x["startedAt"],
                &x["finishedAt"],
                &res["fileChange"],
                Some(x),
            );
        }
        self.changes.sort_by_key(|s| s.time);
        if !self.changes.is_empty() {
            self.boundary = Some([messages, events.len()]);
        }
    }
}
pub(super) fn import_change(diff: &Value, exchange: Option<&Value>) -> Option<Saved> {
    if diff.is_null() {
        let x = exchange?;
        let input = &x["request"]["input"];
        let result = &x["response"];
        if x["kind"] == "File write" && !result["version"].is_null() {
            return Some(Saved::capture(0, "", "", false));
        }
        if input["action"] != result["action"] {
            return None;
        }
        fn bounded(v: &Value) -> Option<&str> {
            v.as_str().filter(|s| s.len() <= 24000)
        }
        match input["action"].as_str()? {
            "create" => Some(Saved::capture(0, "", bounded(&input["text"])?, true)),
            "patch"
                if !result["version"].is_null()
                    && result["version"] != result["previousVersion"] =>
            {
                let (old, new) = (bounded(&input["find"])?, bounded(&input["replace"])?);
                if old == new {
                    return None;
                }
                let mut change = Saved::capture(0, old, new, false);
                // The exchange saved fragments. Their absolute line numbers are unknown.
                change.starts.clear();
                for (_, number, _) in &mut change.lines {
                    *number = 0;
                }
                Some(change)
            }
            _ => None,
        }
    } else {
        let mut change = Saved::capture(
            0,
            "",
            "",
            match diff["status"].as_str()? {
                "A" => true,
                "M" => false,
                _ => return None,
            },
        );
        let mut budget = 24000;
        change.truncated = diff["truncated"] == true;
        let number = |v: &Value| {
            v.as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .filter(|n| *n > 0)
        };
        let mut patch = crate::changes::RecordedPatch {
            start: number(&diff["oldStart"]).zip(number(&diff["newStart"])),
            ..Default::default()
        };
        for row in diff["lines"].as_array().into_iter().flatten() {
            let added = match row["type"].as_str()? {
                "added" => true,
                "removed" => false,
                "context" => false,
                _ => return None,
            };
            let raw = row["text"].as_str()?;
            if raw.len() + 1 > budget || change.lines.len() + patch.context.len() >= 200 {
                change.truncated = true;
                break;
            }
            let mut text = raw.to_owned();
            if row["noNewline"] != true {
                text.push('\n');
            }
            budget -= text.len();
            if row["type"] == "context" {
                patch.context.push((
                    change.lines.len(),
                    number(&row["oldLine"]).unwrap_or_default(),
                    number(&row["newLine"]).unwrap_or_default(),
                    text,
                ));
                continue;
            }
            let line = row[if added { "newLine" } else { "oldLine" }]
                .as_u64()
                .unwrap_or_default();
            change.lines.push((added, line.try_into().ok()?, text));
            if added {
                change.added += 1;
            } else {
                change.removed += 1;
            }
        }
        if change.truncated {
            let count = |name: &str| {
                number(&diff[name])
                    .filter(|v| *v <= u32::MAX as usize)
                    .unwrap_or(0)
            };
            change.added = count("added").max(change.added);
            change.removed = count("removed").max(change.removed);
        }
        change.patch = Some(patch);
        Some(change)
    }
}

#[test]
fn imported_change_markers_require_successful_writes_in_the_same_run_and_draft() {
    use serde_json::json;
    let write = |w: &str, t: u64| {
        json!({"kind":"Tool","startedAt":t,"finishedAt":t+1,
 "request":{"id":"builtin-project-files","input":{"action":"patch","find":"first","replace":"second","path":"file.md","connectionId":"conn","workspaceId":w}},
 "response":{"action":"patch","version":"new","previousVersion":"old"}})
    };
    let mut failed = write("denied", 202);
    failed["error"] = json!("denied");
    let mut missing = write("missing", 203);
    missing["finishedAt"] = Value::Null;
    let mut unchanged = write("same", 204);
    unchanged["response"]["fileChange"] = Value::Null;
    let mut read = write("current", 205);
    read["request"]["input"]["action"] = json!("read");
    let events = vec![json!({"scope":"legacy","historicalRun":{"startedAt":200,
 "exchanges":[write("inherited",150),write("current",201),failed,missing,unchanged,read]}})];
    let mut resources = Resources::collect(&Value::Null, &events);
    resources.restore_markers(&Value::Null, &events, 1);
    assert_eq!(resources.changes.len(), 1);
    let change = &resources.changes[0];
    assert_eq!(resources.paths[change.event].1, "current");
    assert_eq!(change.lines[0], (false, 0, "first".into()));
    assert_eq!(change.lines[1], (true, 0, "second".into()));
    assert_eq!(resources.boundary, Some([1, 1]));
}
