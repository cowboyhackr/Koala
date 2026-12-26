// Build reports from the recorded exchanges for one run. The model output
// stays separate from the list of changes supported by tool receipts.
use crate::{crawler, progress, store::*};
use serde_json::Value;
use std::fmt::Write;

pub(crate) fn clean(s: &str) -> String {
    s.split_whitespace()
        .map(|w| {
            if let Ok(mut url) = url::Url::parse(w)
                && matches!(url.scheme(), "http" | "https")
            {
                let _ = url.set_username("");
                let _ = url.set_password(None);
                url.set_query(None);
                url.set_fragment(None);
                return url.to_string();
            }
            w.to_owned()
        })
        .collect::<Vec<_>>()
        .join(" ")
        .replace(['|', '\n', '\r'], " ")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .chars()
        .take(480)
        .collect()
}
fn field(value: &Value) -> String {
    match value {
        Value::String(v) => clean(v),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => "—".into(),
    }
}
fn section(out: &mut String, name: &str, rows: &[(String, String)]) {
    if rows.is_empty() {
        return;
    }
    let _ = write!(out, "\n\n## {name}\n\n| Record | Details |\n| --- | --- |");
    for (k, v) in rows {
        let _ = write!(out, "\n| {k} | {v} |");
    }
}
// Some older agents copied their final read error into a second terminal
// event. Keep that record intact, but do not mistake it for a model failure.
pub(crate) fn source_interruption(c: &Chat) -> bool {
    if c.agent.is_empty() || c.error.is_empty() {
        return false;
    }
    let Some(i) = c.failure_index() else {
        return false;
    };
    let last = &c.events[i];
    if last.get("phase").is_some() || last.get("failure").is_some() {
        return false;
    }
    let tool = if last.get("action").is_some() {
        i
    } else {
        let Some(prior) = i.checked_sub(1) else {
            return false;
        };
        prior
    };
    tool >= c.checkpoint.first_event
        && last["firstEvent"]
            .as_u64()
            .is_none_or(|start| start <= tool as u64)
        && c.events[tool]["error"] == c.error
        && crate::tool_feedback::source_miss(&c.events[tool])
}

pub fn status(c: &Chat, live: bool) -> &'static str {
    if live {
        "Running"
    } else if c.agent_stop().is_some() {
        "Stopped"
    } else if source_interruption(c) {
        "Interrupted"
    } else if !c.error.is_empty() {
        "Failed"
    } else if c.messages.last().is_some_and(|m| m.role == "assistant") {
        "Complete"
    } else {
        "Interrupted"
    }
}
pub fn available(c: &Chat) -> bool {
    !c.agent.is_empty()
        && (!c.events.is_empty()
            || !c.error.is_empty()
            || c.messages.iter().any(|m| m.role == "assistant"))
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Document {
    #[serde(default)]
    revision: u8,
    run: String,
    agent: String,
    end: i64,
    events: usize,
    messages: usize,
    edits: usize,
    text: String,
}

pub fn finish(c: &mut Chat) {
    c.run_summary = None;
    if available(c) && !c.checkpoint.running {
        let text = markdown(c, false);
        // Derive oversized reports on demand instead of duplicating a large
        // history in every workspace save.
        if text.len() <= 1024 * 1024 {
            c.run_summary = Some(Box::new(Document {
                revision: 2,
                run: c.id.clone(),
                agent: c.agent.clone(),
                end: c.updated,
                events: c.events.len(),
                messages: c.messages.len(),
                edits: c.edits.len(),
                text,
            }));
        }
    }
}

pub fn document(c: &Chat) -> Option<std::borrow::Cow<'_, str>> {
    if c.checkpoint.running || !available(c) {
        return None;
    }
    Some(match c.run_summary.as_deref() {
        Some(d)
            if d.revision == 2
                && d.run == c.id
                && d.agent == c.agent
                && d.end == c.updated
                && d.events == c.events.len()
                && d.messages == c.messages.len()
                && d.edits == c.edits.len() =>
        {
            std::borrow::Cow::Borrowed(d.text.as_str())
        }
        _ => std::borrow::Cow::Owned(markdown(c, false)),
    })
}

pub fn counts(c: &Chat) -> (usize, usize, usize) {
    let mut totals = (0, 0, 0);
    for e in &c.events {
        if e.get("request").is_some() {
            totals.0 += 1;
        }
        if e["action"]["tool"].is_string() {
            totals.1 += 1;
            if progress::failed(&e["result"], e["error"].as_str())
                && (c.agent.is_empty() || !crate::tool_feedback::source_miss(e))
            {
                totals.2 += 1;
            }
        }
    }
    totals
}

pub(crate) struct Listing {
    record: String,
    imported: bool,
    connection: String,
    pub path: String,
    items: Vec<(String, bool)>,
    seen: std::collections::HashSet<String>,
    next: Option<u64>,
    broken: bool,
}
impl Listing {
    pub fn incomplete(&self) -> bool {
        self.broken || self.next.is_some()
    }
    pub fn text(&self) -> String {
        if self.items.is_empty() {
            return if self.incomplete() {
                "No entries recorded"
            } else {
                "Empty directory"
            }
            .to_owned();
        }
        self.items
            .iter()
            .map(|(n, d)| if *d { format!("{n}/") } else { n.clone() })
            .collect::<Vec<_>>()
            .join("\n")
    }
    fn add(&mut self, entry: &Value) {
        let pair = entry[0].as_str().zip(entry[1].as_bool()).or_else(|| {
            let name = entry["name"].as_str().or_else(|| entry["path"].as_str())?;
            let dir = match entry["kind"].as_str().or_else(|| entry["type"].as_str())? {
                "folder" | "directory" => true,
                "file" => false,
                _ => return None,
            };
            Some((name, dir))
        });
        if let Some((name, dir)) =
            pair.filter(|(n, _)| !n.is_empty() && !n.chars().any(char::is_control))
        {
            if self.seen.insert(name.to_string()) {
                self.items.push((name.to_string(), dir));
            }
        } else {
            self.broken = true
        }
    }
}
// The original file connector used opaque forward offsets, not item counts.
// Reassemble only exchanges from one saved run. These names are display
// data, never paths to resolve against an active project or connection.
fn imported_listings(run: &Value, index: usize, all: &mut Vec<Listing>) {
    use std::collections::HashMap;
    let Some(entries) = run["exchanges"].as_array() else {
        return;
    };
    let mut by_id = HashMap::new();
    let mut continuations = HashMap::new();
    for (n, e) in entries
        .iter()
        .enumerate()
        .filter(|(_, e)| e["kind"] == "File list")
    {
        let q = &e["request"];
        let page = &e["response"];
        let endpoint = q["endpointId"].as_str().unwrap_or_default();
        let root = q["endpointPath"].as_str().unwrap_or_default();
        let folder = q["path"].as_str().unwrap_or_default();
        let id = q["listingId"].as_str().filter(|s| !s.is_empty());
        let offset = q["offset"].as_u64().unwrap_or_default();
        let scope = (endpoint, root, folder);
        let prior = if let Some(key) = id {
            by_id.get(&(scope, key)).copied()
        } else if offset != 0 && !endpoint.is_empty() {
            continuations.remove(&(scope, offset))
        } else {
            None
        };
        let i = prior.unwrap_or_else(|| {
            let mut path = [root, folder]
                .into_iter()
                .filter(|s| !s.is_empty())
                .collect::<Vec<_>>()
                .join("/");
            if path.is_empty() {
                path = "Selected endpoint".into();
            }
            all.push(Listing {
                record: format!("{}.{}", index + 1, n + 1),
                imported: true,
                connection: endpoint.to_owned(),
                path,
                items: vec![],
                seen: Default::default(),
                next: Some(0),
                broken: false,
            });
            all.len() - 1
        });
        let item = &mut all[i];
        item.broken |= item.next != Some(offset)
            || endpoint.is_empty()
            || q.get("offset").is_some_and(|v| !v.is_u64())
            || e["error"].as_str().is_some_and(|s| !s.is_empty())
            || page["incomplete"] == true
            || page["truncated"] == true;
        if let Some(rows) = page["entries"].as_array() {
            for row in rows {
                if let (Some(name), Some(path), Some(kind @ ("folder" | "file" | "directory"))) = (
                    row["name"].as_str(),
                    row["path"].as_str(),
                    row["kind"].as_str(),
                ) && !name.is_empty()
                    && !path.is_empty()
                    && !name.chars().chain(path.chars()).any(char::is_control)
                {
                    if item.seen.insert(path.into()) {
                        item.items.push((name.to_owned(), kind != "file"));
                    }
                } else {
                    item.broken = true;
                }
            }
        } else {
            item.broken = true;
        }
        item.next = page["next"].as_u64().filter(|next| *next > offset);
        item.broken |= item.next.is_none() && page.get("next") != Some(&Value::Null);
        if let Some(key) = id {
            by_id.insert((scope, key), i);
        } else if let Some(next) = item.next {
            continuations.insert((scope, next), i);
        }
    }
}
pub(crate) fn listings(c: &Chat) -> Vec<Listing> {
    let mut all: Vec<Listing> = vec![];
    for (index, event) in c.events.iter().enumerate() {
        if let Some(run) = event.get("historicalRun") {
            imported_listings(run, index, &mut all);
            continue;
        }
        let action = &event["action"];
        if !crate::project_files::listing(action) {
            continue;
        }
        let result = &event["result"];
        let connection = action["connection"].as_str().unwrap_or_default();
        let path = action["path"]
            .as_str()
            .filter(|s| !matches!(*s, "." | ""))
            .unwrap_or("Selected endpoint");
        let offset = action["offset"].as_u64().unwrap_or_default();
        let prev = all.iter().rposition(|prior| {
            offset != 0
                && !prior.imported
                && prior.connection == connection
                && prior.path == path
                && prior.next == Some(offset)
        });
        let i = prev.unwrap_or_else(|| {
            all.push(Listing {
                record: (index + 1).to_string(),
                imported: false,
                connection: connection.into(),
                path: path.into(),
                items: vec![],
                seen: Default::default(),
                next: None,
                broken: offset != 0,
            });
            all.len() - 1
        });
        let listing = &mut all[i];
        let start = listing.items.len();
        listing.broken |= progress::failed(result, event["error"].as_str())
            || result["incomplete"] == true
            || result["truncated"] == true;
        if let Some(entries) = result["entries"].as_array() {
            for entry in entries {
                listing.add(entry);
            }
        } else if let Some(pages) = result["directoryPages"].as_array() {
            for page in pages {
                for entry in page["entries"].as_array().into_iter().flatten() {
                    listing.add(entry);
                }
            }
        } else {
            listing.broken = true;
        }
        let next = result.get("next_offset").unwrap_or(&result["next"]);
        listing.next = next.as_u64();
        let added = (listing.items.len() - start) as u64;
        listing.broken |= !next.is_null()
            && listing
                .next
                .is_none_or(|n| n <= offset || n != offset.saturating_add(added))
            || result["entryCount"].as_u64().is_some_and(|n| n != added);
    }
    all
}

fn utc_stamp(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .and_then(|v| {
            v.format(&time::format_description::well_known::Rfc3339)
                .ok()
                .map(|s| s.replace('Z', ".000Z"))
        })
        .unwrap_or_else(|| "Not recorded".into())
}
pub fn markdown(c: &Chat, live: bool) -> String {
    let mut s = format!(
        "# Agent run summary\n\n{}\n\n| Field | Recorded value |\n| --- | --- |\n| Run | {} |\n| Status | {} |\n| Model | {} |",
        clean(&c.title),
        clean(&c.id),
        status(c, live).to_ascii_lowercase(),
        c.events
            .iter()
            .rev()
            .find_map(|e| e["request"]["model"].as_str())
            .map(clean)
            .unwrap_or_else(|| "Not recorded".into())
    );
    if let Some(t) = c
        .events
        .iter()
        .find_map(|e| e["time"].as_i64())
        .filter(|t| *t > 0 && *t < 253402300800)
    {
        let _ = write!(s, "\n| Started | {} |", utc_stamp(t));
    } else {
        s.push_str("\n| Started | Not recorded |");
    }
    if !live && c.updated > 0 && c.updated < 253402300800 {
        let _ = write!(s, "\n| Finished | {} |", utc_stamp(c.updated));
    } else {
        s.push_str("\n| Finished | Not recorded |");
    }
    if let Some(count) = c.matched_email_count {
        let _ = write!(s, "\n| Matching emails | {count} |");
    }
    if let Some(summary) = crate::research_report::summary(&c.events) {
        let _ = write!(s, "\n| Family tree | {summary} |");
    }
    let retry = if c.retry_of.is_empty() {
        "None".into()
    } else {
        clean(&c.retry_of)
    };
    let goal = c
        .events
        .iter()
        .skip(c.checkpoint.first_event)
        .rev()
        .find_map(|e| e.get("goalAssessment"))
        .filter(|g| g["met"].is_boolean())
        .map(|g| {
            format!(
                "{} · {}",
                if g["met"] == true { "Met" } else { "Not met" },
                field(&g["reason"])
            )
        })
        .unwrap_or_else(|| "Not recorded".into());
    if !c.checkpoint.goal.is_empty() {
        let _ = write!(s, "\n| Goal threshold | {} |", clean(&c.checkpoint.goal));
    }
    let inherited = match c.checkpoint.saved_operations {
        Some(n) => n.to_string(),
        None if c.retry_of.is_empty() => "0".into(),
        None => "Not recorded".into(),
    };
    let _ = write!(
        s,
        "\n| Retry of | {retry} |\n| Saved operations included | {inherited} |\n| Goal assessment | {goal} |"
    );
    let stopped = c.agent_stop();
    let interrupted = source_interruption(c) || stopped.is_some();
    if let Some(reason) = stopped {
        let _ = write!(s, "\n| Stop reason | {} |", clean(reason));
    } else if !c.error.is_empty() && !interrupted {
        let _ = write!(s, "\n\n## Run error\n\n{}", clean(&c.error));
    }
    let mut models = vec![];
    let mut operations = vec![];
    let mut saved = vec![];
    let mut sources = vec![];
    let mut checks = vec![];
    let mut errors = vec![];
    let mut unavailable = 0;
    let mut searches = vec![];
    let mut leads = vec![];
    let mut active = None;
    for (index, e) in c.events.iter().enumerate() {
        let n = (index + 1).to_string();
        if let Some(q) = e.get("request") {
            active = Some(models.len());
            models.push((n.clone(), field(&q["model"])));
        }
        if let Some(usage) = e.get("usage")
            && let Some(i) = active.take()
        {
            let time = usage["seconds"]
                .as_f64()
                .map_or_else(|| "—".into(), |n| format!("{n:.2} s"));
            let _ = write!(
                models[i].1,
                " · {time} · {} input · {} output",
                field(&usage["input"]),
                field(&usage["output"])
            );
            if let Some(fresh) = usage["fresh"].as_u64() {
                let _ = write!(models[i].1, " · {fresh} uncached");
            }
        }
        if let Some(goal) = e.get("goalAssessment") {
            checks.push((
                n.clone(),
                format!(
                    "Goal met · {} · {}",
                    field(&goal["met"]),
                    field(&goal["reason"])
                ),
            ));
        }
        if !c.agent.is_empty() && crate::tool_feedback::source_miss(e) {
            unavailable += 1;
            continue;
        }
        if interrupted && index + 1 == c.events.len() {
            continue;
        }
        if let Some(err) = e["error"].as_str().or_else(|| e["retry"].as_str()) {
            errors.push((n.clone(), clean(err)));
        }
        let a = &e["action"];
        let r = &e["result"];
        let Some(id) = a["tool"].as_str() else {
            continue;
        };
        let failed = progress::failed(r, e["error"].as_str());
        let title = clean(id);
        let mut line = title.clone();
        if let Some(conn) = a["connection"].as_str() {
            let _ = write!(line, " · {}", clean(conn));
        }
        if let Some(ms) = e["durationMs"].as_u64() {
            let _ = write!(line, " · {ms} ms");
        }
        if failed {
            line.push_str(" · Failed");
        }
        operations.push((n.clone(), line));
        if matches!(id, "search" | "search_engine" | "search_mail") || a["action"] == "search" {
            let result = if failed {
                "Failed".into()
            } else {
                r["results"].as_array().map_or_else(
                    || "Recorded".into(),
                    |items| format!("{} results", items.len()),
                )
            };
            searches.push((
                n.clone(),
                format!("{title} · {} · {result}", field(&a["query"])),
            ));
        }
        if failed {
            if e["error"].as_str().is_none() {
                errors.push((
                    n,
                    format!(
                        "{title} · {}",
                        r["error"]
                            .as_str()
                            .filter(|s| !s.is_empty())
                            .map(clean)
                            .unwrap_or_else(|| "Check the tool result".into())
                    ),
                ));
            }
            continue;
        }
        if ["nextOffset", "nextPageToken", "next"]
            .iter()
            .any(|k| !r[*k].is_null())
            || r["truncated"] == true
            || r["pageLimitReached"] == true
        {
            sources.push((n.clone(), "Coverage limit · More content remains".into()));
        }
        for page in crawler::pages(e) {
            sources.push((
                n.clone(),
                format!(
                    "{} · Version {}",
                    field(&page["url"]),
                    crawler::version_id(page)
                ),
            ));
        }
        for item in r["results"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["url"].is_string())
        {
            sources.push((
                n.clone(),
                format!("Search result · {}", field(&item["url"])),
            ));
            if leads.len() < 12
                && matches!(id, "search" | "search_engine")
                && let Some(hint) = crate::research_guide::leads::snippet(item)
                && let Some(url) = item["url"]
                    .as_str()
                    .and_then(|u| crate::services::public_url(u).ok())
            {
                let quote = clean(hint).replace(['[', ']', '`', '*', '_'], " ");
                let line = format!("{} · {quote}", url.host_str().unwrap_or_default());
                if !leads.iter().any(|(_, text)| text == &line) {
                    leads.push((n.clone(), line));
                }
            }
        }
        if let Some(page) = r["saved"]
            .as_str()
            .filter(|_| matches!(id, "save_page" | "local_preview" | "code"))
        {
            saved.push((n.clone(), format!("Workspace · {}", clean(page))));
        }
        if id == "save_page"
            && let Some(receipt) = r.get("repositoryDraft")
        {
            saved.push((
                n.clone(),
                format!(
                    "Repository draft · {} · {} · {}",
                    field(&receipt["workspaceId"]),
                    field(&receipt["path"]),
                    field(&receipt["version"])
                ),
            ));
        }
        if matches!(id, "code" | "project_files") && (r["draft"] == true || r["saved"] == true) {
            let action = if c.edits.iter().any(|edit| edit.event == index) {
                "File saved"
            } else {
                "Draft for review"
            };
            saved.push((n.clone(), format!("{action} · {}", field(&r["path"]))));
        }
        if r["template"] == crate::python_tools::MARKDOWN && r["status"] == 0 {
            for name in [r["savedFile"].as_str(), r["chatFile"].as_str()]
                .into_iter()
                .flatten()
                .filter_map(|s| std::path::Path::new(s).file_name()?.to_str())
                .filter(|s| s.ends_with(".md"))
                .collect::<std::collections::BTreeSet<_>>()
            {
                saved.push((n.clone(), format!("Markdown · {}", clean(name))));
            }
        }
        if r["folder"].is_string() {
            saved.push((
                n.clone(),
                format!("Program · {}", field(&r["program"]["filename"])),
            ));
        }
        if let Some(err) = r["folderError"].as_str() {
            errors.push((n.clone(), clean(err)));
        }
        if let Some(draft) = r.get("repositoryDraft")
            && let Some(name) = draft["savedFile"].as_str()
        {
            saved.push((
                n.clone(),
                format!(
                    "Saved in draft · {} · {}",
                    field(&draft["workspaceId"]),
                    clean(name)
                ),
            ));
        }
        if id == "repository_release" || r["passed"].is_boolean() {
            checks.push((
                n.clone(),
                format!(
                    "{title} · {} · {}",
                    field(&r["status"]),
                    field(&r["passed"])
                ),
            ));
        }
        if r["recorded"]["key"].is_string() {
            checks.push((
                n.clone(),
                format!(
                    "{} · {}",
                    field(&r["recorded"]["key"]),
                    field(&r["recorded"]["status"])
                ),
            ));
        }
        if matches!(id, "research_plan" | "save_finding" | "family")
            && (r["saved"] == true || r["id"].is_string())
        {
            saved.push((
                n,
                format!("{title} · {}", field(r.get("id").unwrap_or(&r["key"]))),
            ));
        }
    }
    for list in listings(c) {
        let n = list.items.len();
        sources.push((
            list.record.clone(),
            format!(
                "Directory · {} · {n} {}{}",
                clean(&list.path),
                if n == 1 { "entry" } else { "entries" },
                if list.incomplete() {
                    " · Incomplete"
                } else {
                    ""
                }
            ),
        ));
        for (name, dir) in list.items {
            sources.push((
                list.record.clone(),
                format!("{} · {}", if dir { "Folder" } else { "File" }, clean(&name)),
            ));
        }
    }
    crate::run_review::review(&mut s, c, live);
    section(&mut s, "Model requests", &models);
    crate::run_metrics::report(&mut s, &c.events);
    // A follow-up can replace the last message. Keep the earlier aggregate
    // output accessible without appending reconstructed mailbox contents.
    for m in c.messages.iter().take(c.messages.len().saturating_sub(1)) {
        if !m.incomplete
            && !m.content.trim().is_empty()
            && !crate::chat_turn::mail_exchanges(c, m).is_empty()
        {
            let _ = write!(s, "\n\n## Mail run summary\n\n{}", m.content);
        }
    }
    if let Some(answer) = c.messages.last().filter(|m| m.role == "assistant") {
        let _ = write!(s, "\n\n## Model output\n\n{}", answer.content);
    }
    section(&mut s, "Files and created items", &saved);
    section(&mut s, "Unverified search leads", &leads);
    section(&mut s, "Searches", &searches);
    section(&mut s, "Sources and returned items", &sources);
    let mut identities = std::collections::BTreeSet::new();
    for a in c.events.iter().filter_map(|e| e.get("action")) {
        for (kind, key) in [("Tool", "tool"), ("Connection", "connection")] {
            if let Some(name) = a[key].as_str().filter(|name| !name.is_empty()) {
                identities.insert((kind.to_string(), clean(name)));
            }
        }
    }
    section(
        &mut s,
        "Tools and connections",
        &identities.into_iter().collect::<Vec<_>>(),
    );
    if unavailable > 0 {
        let _ = write!(s, "\n\nSkipped source attempts: {unavailable}");
    }
    section(&mut s, "Operations", &operations);
    section(&mut s, "Checks and releases", &checks);
    section(&mut s, "Failures and retries", &errors);
    s
}

#[test]
fn saved_operations_are_scoped_to_the_submitted_attempt() {
    let mut c = Chat {
        retry_of: "previous".into(),
        events: vec![serde_json::json!({"time":1700000000})],
        ..Default::default()
    };
    let report = markdown(&c, true);
    assert!(report.contains("| Saved operations included | Not recorded |"));
    assert!(report.contains("2023-11-14T22:13:20.000Z"));
    c.checkpoint.saved_operations = Some(2);
    let report = markdown(&c, true);
    assert!(report.contains("| Saved operations included | 2 |"));
}
#[test]
fn reports_distinguish_requests_drafts_and_receipts() {
    use serde_json::json;
    let mut c = Chat {
        agent: "agent".into(),
        title: "Review".into(),
        id: uuid::Uuid::new_v4().to_string(),
        error: "Stopped".into(),
        events: vec![
            json!({"request":{"model":"example","messages":[{"content":"private prompt"}]}}),
            json!({"usage":{"input":4,"output":2,"seconds":0.5}}),
            json!({"action":{"tool":"code","connection":"folder","content":"private file"},"result":{"draft":true,"path":"demo.txt"},"durationMs":21}),
            json!({"action":{"tool":"save_page","title":"Failed page"},"result":{"rejected":true}}),
            json!({"action":{"tool":"open_page"},"result":{"url":"https://name:password@example.org/page?privateQueryKey=sensitive#fragment","text":"private text"}}),
            json!({"action":{"tool":"save_page"},"result":{"saved":"Example"}}),
            json!({"action":{"tool":"run_progress"},"result":{"recorded":{"key":"quality","status":"blocked"}}}),
        ],
        ..Default::default()
    };
    assert!(available(&c));
    assert!(performance(&c, true).contains("4 input · 2 output"));
    assert!(!performance(&c, false).contains("4 input"));
    assert!(!progress::failed(
        &json!({"workspaceId":"example","status":"staged","passed":false}),
        None
    ));
    assert!(progress::failed(
        &json!({"workspaceId":"example","status":"failed","passed":false}),
        None
    ));
    let s = markdown(&c, false);
    assert!(s.contains(&c.id));
    assert_eq!(counts(&c), (1, 5, 1));
    for item in [
        "Failed",
        "Draft for review",
        "4 input",
        "2 output",
        "21 ms",
        "Workspace · Example",
        "quality · blocked",
        "https://example.org/page",
    ] {
        assert!(s.contains(item), "{item}");
    }
    for item in [
        "private",
        "password",
        "privateQueryKey",
        "sensitive",
        "fragment",
        "Failed page",
        "File saved",
        "Model output",
    ] {
        assert!(!s.contains(item), "{item}");
    }
    c.edits
        .push(crate::changes::Saved::capture(2, "before", "after", false));
    c.messages.push(Message::new("assistant", "Answer".into()));
    c.error.clear();
    let s = markdown(&c, false);
    assert!(s.contains("File saved") && !s.contains("Draft for review") && s.contains("Answer"));
    c.agent.clear();
    assert!(!available(&c));
}

pub fn performance(c: &Chat, details: bool) -> String {
    let (requests, calls, failed) = counts(c);
    let seconds = c.messages.iter().map(|m| m.duration_ms as f64).sum::<f64>() / 1000.;
    let mut stats = vec![];
    if seconds > 0. {
        stats.push(format!("{seconds:.1} s"));
    }
    stats.extend([
        format!(
            "{requests} model request{}",
            if requests == 1 { "" } else { "s" }
        ),
        format!("{calls} tool call{}", if calls == 1 { "" } else { "s" }),
        format!("{failed} failed"),
    ]);
    let usage: Vec<_> = c.events.iter().filter_map(|e| e.get("usage")).collect();
    if usage.len() == requests && requests > 0 {
        let sum = |key: &str| usage.iter().map(|v| v[key].as_f64()).sum::<Option<f64>>();
        if details && let (Some(input), Some(output)) = (sum("input"), sum("output")) {
            stats.extend([format!("{input:.0} input"), format!("{output:.0} output")]);
        }
        if let (Some(input), Some(fresh)) = (sum("input"), sum("fresh"))
            && input > 0.
            && fresh <= input
        {
            stats.push(format!("{:.1}% cached", 100. * (input - fresh) / input));
        }
    }
    stats.join(" · ")
}

#[test]
fn saved_file_pages_stay_in_their_run_and_use_recorded_offsets() {
    use serde_json::json;
    let page = |id: &str, offset: u64, next: Option<u64>, name: &str| {
        json!({
            "kind":"File list","request":{"endpointId":"inbox","endpointPath":"Files","path":"docs","offset":offset,"listingId":id},
            "response":{"entries":[{"name":name,"kind":"folder","path":name}],"next":next}
        })
    };
    let mut error = page("bad", 0, None, "first");
    error["error"] = json!("Interrupted");
    let mut missing = page("missing", 0, None, "last");
    missing["response"].as_object_mut().unwrap().remove("next");
    let c = Chat {
        events: vec![
            json!({"historicalRun":{"exchanges":[page("a",0,Some(100),"one"),page("b",0,Some(100),"two"),
           page("a",100,Some(200),"one"),page("a",200,None,"three"),page("",0,Some(30),"old"),
           page("",30,None,"older"),error,missing]}}),
            json!({"historicalRun":{"exchanges":[page("b",100,None,"stray"), page("",30,None,"later")]}}),
        ],
        ..Default::default()
    };
    let result = listings(&c);
    assert_eq!(result.len(), 7);
    assert_eq!(result[0].path, "Files/docs");
    assert_eq!(result[0].text(), "one/\nthree/");
    assert_eq!(result[2].text(), "old/\nolder/");
    assert_eq!(
        result.iter().map(Listing::incomplete).collect::<Vec<_>>(),
        [false, true, false, true, true, true, true]
    );
    assert_eq!(counts(&c), (0, 0, 0));
}

#[test]
fn saved_run_documents_follow_the_run_and_stay_out_of_requests() {
    use crate::vault::Vault;
    use serde_json::json;
    let dir = tempfile::tempdir().unwrap();
    let open = || Profile::open_with(dir.path().into(), |_| Vault::from_key(&[11; 32])).unwrap();
    let (profile, mut data) = open();
    let agent = Agent {
        name: "Check".into(),
        instructions: "Read records".into(),
        ..Default::default()
    };
    let mut c = Chat {
        agent: agent.id.clone(),
        id: "one".into(),
        title: "Research".into(),
        messages: vec![
            Message::new("user", "Check".into()),
            Message::new("assistant", "Reviewed".into()),
        ],
        events: vec![
            json!({"action":{"tool":"doc"},"result":{"status":0,"template":crate::python_tools::MARKDOWN,"savedFile":"private-dir/notes.md","chatFile":"notes.md"}}),
            json!({"action":{"tool":"project_files"},"result":{"repositoryDraft":{"savedFile":"review.md","workspaceId":"batch"}}}),
        ],
        ..Default::default()
    };
    data.agents.push(agent.into());
    finish(&mut c);
    let stored = document(&c).unwrap().into_owned();
    assert_eq!(stored.matches("Markdown · notes.md").count(), 1);
    assert!(stored.contains("Saved in draft · batch · review.md"));
    assert!(!stored.contains("private-dir"));
    data.chats.push(c);
    profile.save(&data).unwrap();
    drop(profile);
    assert!(
        !std::fs::read(dir.path().join("workspace.json"))
            .unwrap()
            .windows(8)
            .any(|s| s == b"notes.md")
    );
    let (_profile, mut data) = open();
    let mut c = data.chats.remove(0);
    assert!(matches!(document(&c), Some(std::borrow::Cow::Borrowed(_))));
    assert_eq!(document(&c).unwrap(), stored);
    let exported = dir.path().join("Run summary.md");
    create_private(&exported, stored.as_bytes()).unwrap();
    assert!(create_private(&exported, b"replacement").is_err());
    assert_eq!(std::fs::read_to_string(exported).unwrap(), stored);
    c.messages.push(Message::new("user", "Next".into()));
    assert!(
        !data
            .request(&c)
            .unwrap()
            .to_string()
            .contains("Files and created items")
    );
    c.checkpoint.running = true;
    assert!(document(&c).is_none());
    c.checkpoint.running = false;
    c.messages
        .push(Message::new("assistant", "Second answer".into()));
    assert!(document(&c).unwrap().contains("Second answer"));
    finish(&mut c);
    assert!(matches!(document(&c), Some(std::borrow::Cow::Borrowed(_))));
    c.id = "other".into();
    assert!(matches!(document(&c), Some(std::borrow::Cow::Owned(_))));
    c.run_summary = None;
    assert!(document(&c).unwrap().contains("Second answer"));
    c.agent.clear();
    finish(&mut c);
    assert!(document(&c).is_none());
}

#[test]
fn public_read_misses_are_diagnostics_not_run_errors() {
    use serde_json::json;
    let err = "The site did not return a document. Check the source URL.";
    let mut c = Chat {
        agent: "research".into(),
        error: err.into(),
        messages: vec![Message::new("user", "Review sources".into())],
        events: vec![json!({"action":{"tool":"search_engine","engine":"Example"},"error":err}); 13],
        ..Default::default()
    };
    c.events.push(json!({"firstEvent":0,"error":err}));
    let raw = c.events.clone();
    finish(&mut c);
    let cached = c.run_summary.as_mut().unwrap();
    cached.revision = 0;
    cached.text = err.into();
    let report = document(&c).unwrap();
    assert_eq!(status(&c, false), "Interrupted");
    assert!(report.contains("Skipped source attempts: 13"));
    assert!(
        !report.contains(err)
            && !report.contains("Run error")
            && !report.contains("Failures and retries")
    );
    assert_eq!(counts(&c).2, 0);
    assert_eq!(raw, c.events);
    c.events[13]["firstEvent"] = json!(13);
    assert_eq!(status(&c, false), "Failed");
    c.events.pop();
    c.events[12]["action"]["tool"] = json!("save_page");
    assert_eq!(status(&c, false), "Failed");
    c.events[12]["action"]["tool"] = json!("search_engine");
    c.error = "Tool not authorized.".into();
    c.events[12]["error"] = json!(c.error);
    assert_eq!(status(&c, false), "Failed");
    assert!(markdown(&c, false).contains(&c.error));
    assert_eq!(counts(&c).2, 1);
    c.events.pop();
    c.error.clear();
    c.events
        .push(json!({"action":{"tool":"research"},"result":{"records":[]}}));
    c.messages
        .push(Message::new("assistant", "Reviewed local records.".into()));
    finish(&mut c);
    assert_eq!(status(&c, false), "Complete");
    let report = document(&c).unwrap();
    assert!(report.contains("Reviewed local records.") && !report.contains(err));
}
