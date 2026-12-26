// Decode only history, organization and text. An import cannot select models,
// grant tools, attach credentials or schedule work.
use super::*;
use serde_json::Value;
use std::collections::HashSet;

// A display name from history cannot grant a tool or authorize a call.
pub(crate) fn historical_tools(item: &Value, events: &[Value]) -> Vec<(String, String)> {
    let mut names = Vec::<(String, String)>::new();
    let mut positions = HashMap::<String, usize>::new();
    let mut record = |tool: &Value| {
        let Some(id) = tool["id"]
            .as_str()
            .filter(|id| !id.is_empty() && id.len() <= 256 && !id.chars().any(char::is_control))
        else {
            return;
        };
        let label = tool["name"]
            .as_str()
            .map(str::trim)
            .filter(|s| !s.is_empty() && s.len() <= 320 && !s.chars().any(char::is_control));
        if let Some(&i) = positions.get(id) {
            if let Some(label) = label {
                names[i].1 = label.to_owned()
            }
        } else if names.len() < 512 {
            positions.insert(id.to_owned(), names.len());
            names.push((id.to_owned(), label.unwrap_or(id).to_owned()))
        }
    };
    for tool in item["usedTools"].as_array().into_iter().flatten() {
        record(tool)
    }
    for run in events
        .iter()
        .filter(|event| event["scope"] == "legacy")
        .filter_map(|event| event.get("historicalRun"))
    {
        for tool in run["usage"]["tools"].as_array().into_iter().flatten() {
            record(tool)
        }
        for entry in run["exchanges"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|v| v["kind"] == "Tool")
        {
            record(&entry["request"]);
        }
    }
    names
}
fn text(v: &Value) -> String {
    v.as_str().unwrap_or_default().to_owned()
}
// Only retain the fields displayed by the original disclosure. This data
// is never a credential, an authorized mailbox, or part of a model request.
pub(crate) fn mail_sources(v: &Value, project: &str) -> Option<MailSources> {
    let rows = v["messages"].as_array()?;
    let query = v["query"].as_str()?;
    if project.is_empty()
        || v["projectId"] != project
        || v["scope"] == "agent"
        || v.get("agentId").is_some()
        || rows.len() > 5
        || query.encode_utf16().count() > 2000
    {
        return None;
    }
    let field = |x: &Value, k: &str, limit: usize| {
        x[k].as_str()
            .unwrap_or_default()
            .chars()
            .take(limit)
            .collect::<String>()
    };
    let mut lines = vec![format!(
        "{} · {} · {}",
        field(v, "folder", 200),
        if query.is_empty() {
            "All messages"
        } else {
            query
        },
        field(v, "searchedAt", 40)
    )];
    for row in rows {
        if !row.is_object() {
            return None;
        }
        lines.push(format!(
            "{} — {} — {}",
            field(row, "subject", 500),
            field(row, "from", 500),
            field(row, "date", 100)
        ));
    }
    if rows.is_empty() {
        lines.push("No matching messages".into());
    }
    Some(MailSources {
        project: project.into(),
        lines,
    })
}
fn time_of(v: &Value) -> i64 {
    if let Some(n) = v.as_i64() {
        let seconds = if n > 10_000_000_000 { n / 1000 } else { n };
        return time::OffsetDateTime::from_unix_timestamp(seconds)
            .map_or(0, |t| t.unix_timestamp());
    }
    v.as_str()
        .and_then(|s| {
            time::OffsetDateTime::parse(s, &time::format_description::well_known::Rfc3339).ok()
        })
        .map_or(0, |t| t.unix_timestamp())
}
fn uid(v: &Value) -> Result<String> {
    let id = text(&v["id"]);
    if id.is_empty()
        || id.len() > 160
        || id == REFLECTION
        || !id
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"-_:.".contains(&c))
        || matches!(id.as_str(), "." | "..")
    {
        return Err("Invalid or reserved archive ID.".into());
    }
    Ok(id)
}
fn list<'a>(v: &'a Value, key: &str) -> Result<&'a [Value]> {
    v[key]
        .as_array()
        .map(Vec::as_slice)
        .ok_or_else(|| format!("Missing {key} in the history file."))
}
// CompressionStream encodes the model event array. Limit the entire
// selection, including detached archives, before accepting its contents.
fn expand_streams(event: &mut Value, remaining: &mut u64) -> Result<()> {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::Read;
    let Some(entries) = event
        .pointer_mut("/historicalRun/exchanges")
        .and_then(Value::as_array_mut)
    else {
        return Ok(());
    };
    for entry in entries {
        let Some(record) = entry.get_mut("response").and_then(Value::as_object_mut) else {
            continue;
        };
        let Some(encoded) = record
            .get("eventsGzip")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
        else {
            continue;
        };
        let error = "The saved model events could not be read.";
        if record.get("events").is_some_and(|v| !v.is_null()) {
            return Err("The saved model events have two sources.".into());
        }
        let bytes = STANDARD.decode(encoded).map_err(|_| error)?;
        let mut stream = flate2::read::MultiGzDecoder::new(bytes.as_slice()).take(*remaining + 1);
        let mut data = vec![];
        stream.read_to_end(&mut data).map_err(|_| error)?;
        *remaining = remaining
            .checked_sub(data.len() as u64)
            .ok_or("Expanded model events exceed the import limit of 128 MB.")?;
        let events: Value = serde_json::from_slice(&data).map_err(|_| error)?;
        if !events.is_array() {
            return Err(error.into());
        }
        record.remove("eventsGzip");
        record.insert("events".into(), events);
    }
    Ok(())
}

fn matching_run(events: &[Value], last: &Value) -> Option<usize> {
    let sent = crate::exchanges::instant(&last["sentAt"])?;
    events.iter().rposition(|e| {
        let run = &e["historicalRun"];
        let Some(entries) = run["exchanges"].as_array().filter(|v| !v.is_empty()) else {
            return false;
        };
        let snapshot = &run["lastRequest"];
        (crate::exchanges::instant(&snapshot["sentAt"]) == Some(sent)
            && snapshot["payload"] == last["payload"])
            || entries.iter().any(|entry| {
                let req = &entry["request"];
                entry["kind"] == "Model"
                    && crate::exchanges::instant(&req["sentAt"]) == Some(sent)
                    && (req["body"] == last["payload"]
                        || req["scope"]["payload"] == last["payload"])
            })
    })
}
fn saved_answer<'a>(messages: &'a [Value], last: &Value) -> Option<&'a str> {
    let (answer, prefix) = messages.split_last()?;
    if answer["role"] != "assistant" || answer["failed"] == true || answer["pending"] == true {
        return None;
    }
    let body = &last["payload"];
    let mut turns = body["messages"]
        .as_array()
        .or_else(|| body["input"].as_array())?
        .iter()
        .filter(|m| m["role"] == "user" || m["role"] == "assistant")
        .peekable();
    turns.peek()?;
    let mut prefix = prefix
        .iter()
        .filter(|m| m["failed"] != true && m["pending"] != true);
    for m in turns {
        let saved = prefix.next()?;
        if m["role"] != saved["role"] || m["content"] != saved["content"] {
            return None;
        }
    }
    if prefix.next().is_some() {
        return None;
    }
    answer["content"].as_str().filter(|t| !t.is_empty())
}
// Link a failed reply only to an unambiguous recording of its own turn.
// Do not restore the archived request as an executable retry.
fn matches_failed_turn(
    event: &Value,
    chat: &str,
    project: &str,
    question: &Value,
    reply: &Message,
) -> bool {
    let run = &event["historicalRun"];
    if event["scope"] != "legacy"
        || run["status"] != "failed"
        || reply.saved_error.is_empty()
        || run["error"] != reply.saved_error
        || question["role"] != "user"
        || question["pending"] == true
        || question["failed"] == true
        || !question["content"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty())
    {
        return false;
    }
    let within_scope = |v: &Value| {
        v.get("projectId").is_none_or(|id| id == project)
            && v.get("chatId").is_none_or(|id| id == chat)
    };
    let Some(entries) = run["exchanges"].as_array() else {
        return false;
    };
    if event.get("project").is_some_and(|p| p != project)
        || !within_scope(run)
        || !within_scope(&run["lastRequest"])
        || !entries
            .iter()
            .all(|e| within_scope(&e["request"]) && within_scope(&e["request"]["scope"]))
    {
        return false;
    }
    let Some(first) = entries.iter().find(|e| e["kind"] == "Model") else {
        return false;
    };
    let request = &first["request"];
    let body = &request["body"];
    let turns = body["messages"]
        .as_array()
        .or_else(|| body["input"].as_array());
    if request["projectId"] != project && request["scope"]["projectId"] != project {
        return false;
    }
    if !turns
        .and_then(|rows| rows.iter().rfind(|v| v["role"] == "user"))
        .is_some_and(|last| last["content"] == question["content"])
    {
        return false;
    }
    reply.content.is_empty()
        || entries
            .iter()
            .rfind(|e| e["kind"] == "Model")
            .is_some_and(|last| last["response"]["text"] == reply.content)
}

fn bind_recordings(chat: &mut Chat, messages: &[Value]) {
    use crate::exchanges::instant;
    chat.events
        .sort_by_cached_key(|e| instant(&e["historicalRun"]["finishedAt"]));
    for (i, m) in chat.messages.iter_mut().enumerate() {
        let failed = messages[i]["failed"] == true;
        if m.role != "assistant"
            || messages[i]["pending"] == true
            || (!failed && m.content.is_empty())
        {
            continue;
        }
        let Some(created) = instant(&messages[i]["createdAt"]) else {
            continue;
        };
        let next = messages
            .get(i + 1)
            .map_or(Some(i64::MAX), |n| instant(&n["createdAt"]));
        let Some(end) = next else { continue };
        let mut candidates = chat.events.iter().enumerate().filter_map(|(index, event)| {
            let r = &event["historicalRun"];
            let finished = instant(&r["finishedAt"])?;
            if !(created..=end).contains(&finished) {
                return None;
            }
            if failed {
                let question = messages.get(i.checked_sub(1)?)?;
                let start = instant(&r["startedAt"])?;
                if start > finished
                    || instant(&question["createdAt"])? > created
                    || finished == end
                    || !matches_failed_turn(event, &chat.id, &chat.project, question, m)
                {
                    return None;
                }
                return Some((index, 0));
            }
            if r["status"] != "completed" {
                return None;
            }
            let answer = r["text"].as_str().or_else(|| {
                r["exchanges"]
                    .as_array()?
                    .iter()
                    .rev()
                    .find(|e| e["kind"] == "Model")?["response"]["text"]
                    .as_str()
            })?;
            let start = instant(&r["startedAt"])?;
            (answer == m.content && start <= finished)
                .then_some((index, finished.abs_diff(created.min(start))))
        });
        if let Some((index, elapsed)) = candidates.next()
            && candidates.next().is_none()
        {
            m.event_range = Some([index, index + 1]);
            if !failed && messages[i]["elapsedMs"].as_u64().is_none() {
                m.duration_ms = elapsed
            }
        }
    }
}
pub struct History {
    pub projects: Vec<Project>,
    pub chats: Vec<Chat>,
    sections: Vec<Value>,
    inactive: String,
}
impl History {
    #[cfg(any(test, feature = "snapshots"))]
    fn parse(bytes: &[u8]) -> Result<Self> {
        Self::read(bytes, &HashMap::new())
    }
    fn read(bytes: &[u8], archives: &HashMap<String, Value>) -> Result<Self> {
        let v: Value = serde_json::from_slice(bytes)
            .map_err(|_| "Select a Koala workspace JSON file.")?;
        let mut sections = vec![];
        let mut section_ids = HashSet::new();
        for item in v["sections"].as_array().into_iter().flatten() {
            let key = uid(item)?;
            if !section_ids.insert(key.clone()) {
                return Err("Repeated section ID.".into());
            }
            sections.push(
                json!({"id":key,"name":text(&item["name"]),"collapsed":item["collapsed"]==true}),
            );
        }
        let mut projects = vec![];
        let mut ids = HashSet::new();
        for item in list(&v, "projects")? {
            let key = uid(item)?;
            let name = text(&item["name"]);
            let section = text(&item["sectionId"]);
            if !ids.insert(key.clone())
                || name.trim().is_empty()
                || (!section.is_empty() && !section_ids.contains(&section))
            {
                return Err("Invalid project or section in archive.".into());
            }
            projects.push(Project {
                id: key,
                name,
                legacy_section: section,
                context: text(&item["context"]),
                memory: text(&item["memory"]),
                folded: item["collapsed"] == true,
                code: item["area"] == "code",
                ..Default::default()
            });
        }
        // An explicit project order takes precedence. Older workspaces only saved
        // section order. Missing sections belong just before the unfiled group.
        let mut positions = HashMap::new();
        for (index, id) in v["projectOrder"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .enumerate()
        {
            positions.entry(id).or_insert(index);
        }
        let mut seen = HashSet::new();
        let mut ordered = Vec::new();
        for entry in v["sectionOrder"].as_array().into_iter().flatten() {
            let id = if entry.is_null() {
                ""
            } else if let Some(id) = entry.as_str().filter(|id| section_ids.contains(*id)) {
                id
            } else {
                continue;
            };
            if seen.insert(id) {
                ordered.push(id)
            }
        }
        let root = ordered
            .iter()
            .position(|&s| s.is_empty())
            .unwrap_or(ordered.len());
        ordered.splice(
            root..root,
            sections
                .iter()
                .filter_map(|s| s["id"].as_str())
                .filter(|s| !seen.contains(s)),
        );
        let groups: HashMap<_, _> = ordered
            .into_iter()
            .enumerate()
            .map(|(n, id)| (id, n))
            .collect();
        projects.sort_by_key(|p| match positions.get(p.id.as_str()) {
            Some(&n) => (false, n),
            None => (
                true,
                groups
                    .get(p.legacy_section.as_str())
                    .copied()
                    .unwrap_or(usize::MAX),
            ),
        });
        let mut chats = vec![];
        let mut remaining = 128 * 1024 * 1024;
        let mut all = ids.clone();
        for item in list(&v, "chats")? {
            let key = uid(item)?;
            let project = text(&item["projectId"]);
            if !all.insert(key.clone()) || !ids.contains(&project) {
                return Err("Duplicate chat ID or missing project.".into());
            }

            let mut c = Chat {
                id: key,
                title: text(&item["title"]),
                project,
                draft: text(&item["draft"]),
                updated: time_of(&item["updatedAt"]).max(time_of(&item["createdAt"])),
                archived: item["userArchived"]
                    .as_bool()
                    .unwrap_or(item["archived"] == true),
                options: ["toolsDisabled", "think", "showThinking"]
                    .iter()
                    .any(|k| item[*k].is_boolean())
                    .then(|| {
                        [
                            item["toolsDisabled"] == true,
                            item["think"] == true,
                            item["showThinking"] == true,
                            v["showMetrics"] == true,
                        ]
                    }),
                ..Default::default()
            };
            // Old reports stored their display date as a title suffix. Only
            // split an identified report, never an ordinary chat or a run ID.
            if item["createdAt"].is_null()
                && item["agentRunId"].as_str().is_some_and(|id| !id.is_empty())
                && let Some((title, date)) = c.title.rsplit_once(" · ")
                && !title.is_empty()
                && date.bytes().any(|b| b.is_ascii_digit())
            {
                c.legacy_run_date = date.to_owned();
                c.title = title.to_owned();
            }
            if c.title.is_empty() {
                c.title = "Imported chat".into();
            }
            for m in list(item, "messages")? {
                let role = text(&m["role"]);
                if !matches!(role.as_str(), "assistant" | "user") || !m["content"].is_string() {
                    return Err("Unexpected message in chat history.".into());
                }
                let time = time_of(&m["createdAt"]);
                c.updated = c.updated.max(time);
                c.messages.push(Message {
                    mail_sources: mail_sources(&m["emailResults"], &c.project),
                    response_metrics: crate::response_metrics::saved(&m["responseMetrics"]),
                    output_tokens: m["outputTokens"]
                        .as_u64()
                        .filter(|n| *n <= 9_007_199_254_740_991),
                    saved_error: if role == "assistant" && m["failed"] == true {
                        text(&m["error"])
                    } else {
                        String::new()
                    },
                    model: m["model"]
                        .as_str()
                        .unwrap_or_default()
                        .trim()
                        .chars()
                        .take(256)
                        .collect(),
                    from_browser: false,
                    incomplete: m["pending"] == true || m["failed"] == true,
                    event_range: None,
                    role,
                    content: text(&m["content"]),
                    reasoning: text(&m["thinking"]),
                    duration_ms: m["elapsedMs"].as_u64().unwrap_or_default(),
                    time,
                });
            }
            let start = match item.get("contextStartIndex") {
                None => 0,
                Some(index) => index.as_u64().ok_or("Invalid history boundary.")? as usize,
            };
            if start > c.messages.len() {
                return Err("Invalid history boundary.".into());
            }
            let last = &item["lastRequest"];
            c.updated = c.updated.max(time_of(&last["sentAt"]));
            let shared = last["memory"]
                .as_str()
                .is_some_and(|s| !s.trim().is_empty())
                || last["sharedMemory"] == true;
            let recorded = v["contextScopeVersion"] == 1
                && last["scope"] == "project"
                && last["projectId"].as_str().is_some_and(|s| !s.is_empty())
                && last["payload"].is_object()
                && !shared
                && last.get("chatId").is_none_or(|id| id == &c.id);
            let isolated = v["contextScopeVersion"] == 1
                && (last.is_null() || recorded && last["projectId"] == c.project);
            c.context_start = Some(if isolated { start } else { c.messages.len() });
            if c.context_start != Some(0) {
                c.context_reason = Some(
                    if !isolated || item["contextStartReason"] == "Isolation update" {
                        HistoryBoundary::Isolation
                    } else {
                        HistoryBoundary::Move
                    },
                );
            }
            let archive = &item["toolArchive"];
            if !archive.is_null() {
                let k = archive["id"]
                    .as_str()
                    .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                    .ok_or("Invalid history reference.")?;
                let file = archives
                    .get(k)
                    .ok_or("Include the referenced tool archive in the file selection.")?;
                let mut rows = list(file, "chats")?
                    .iter()
                    .filter(|r| r["id"] == c.id && r["projectId"] == archive["projectId"]);
                let runs = list(rows.next().ok_or("Missing archived chat.")?, "runs")?;
                if file["version"] != 1
                    || rows.next().is_some()
                    || runs.is_empty()
                    || archive["count"] != runs.len()
                    || !archive["projectId"].is_string()
                {
                    return Err("Tool history does not match this chat.".into());
                }
                if let Some(run) = runs.last() {
                    c.updated = c.updated.max(time_of(&run["finishedAt"]));
                }
                for run in runs {
                    c.events.push(json!({"historicalRun":run,"scope":"legacy","project":archive["projectId"]}));
                }
            }
            for source in ["toolRuns", "requestRuns"] {
                if !item[source].is_null() {
                    let runs = list(item, source)?;
                    if source == "toolRuns"
                        && let Some(run) = runs.last()
                    {
                        c.updated = c.updated.max(time_of(&run["finishedAt"]));
                    }
                    for run in runs {
                        c.events.push(json!({"historicalRun":run,"scope":"legacy"}));
                    }
                }
            }
            c.historical_tools = historical_tools(item, &c.events);
            c.historical_resources = crate::archive_resources::Resources::collect(item, &c.events);
            let messages = list(item, "messages")?;
            for event in &mut c.events {
                expand_streams(event, &mut remaining)?;
            }
            bind_recordings(&mut c, messages);
            if last.is_object() {
                let mut before_isolation = false;
                let request = if let Some(payload) = last.get("payload") {
                    payload.clone()
                } else if let Some(count) = last["messageCount"]
                    .as_u64()
                    .filter(|n| *n <= c.messages.len() as u64)
                {
                    before_isolation = last.get("scope").is_none();
                    // Old exports saved a boundary into the original transcript. Rebuild only
                    // that historical view, with no current draft, settings, tools or memory.
                    let mut messages = vec![];
                    if let Some(text) = last["memory"]
                        .as_str()
                        .map(str::trim)
                        .filter(|s| !s.is_empty())
                    {
                        messages.push(json!({"role":"system","content":format!("The user saved this memory for use across chats:\n\n{text}")}));
                    }
                    for m in list(item, "messages")?
                        .iter()
                        .take(count as usize)
                        .filter(|m| {
                            m["pending"] != true
                                && m["failed"] != true
                                && m["content"].as_str().is_some_and(|s| !s.trim().is_empty())
                        })
                    {
                        messages.push(json!({"role":m["role"],"content":m["content"]}));
                    }
                    json!({"messages":messages,"model":last["model"],"stream":true,"think":false})
                } else {
                    last.clone()
                };
                c.events.push(json!({"request":request,"scope":if recorded{"project"}else{"legacy"},"project":last["projectId"],"projectName":last["projectName"],"projectPath":last["projectPath"],"history":last["history"],"sharedMemory":shared,"beforeIsolation":before_isolation,"time":time_of(&last["sentAt"])}));
                if last["payload"].is_object()
                    && let Some(index) = matching_run(&c.events, last)
                {
                    c.events.last_mut().unwrap()["snapshotOf"] = json!(index);
                } else if recorded
                    && last["projectId"] == c.project
                    && let Some(answer) = saved_answer(&messages[start..], last)
                {
                    c.events.push(
                        json!({"response":answer,"source":"Saved chat answer","scope":"legacy"}),
                    );
                }
            }
            c.historical_resources
                .restore_markers(item, &c.events, c.messages.len());
            chats.push(c);
        }
        let inactive = v["legacyMemory"]
            .as_str()
            .or_else(|| v["memory"].as_str())
            .unwrap_or_default()
            .to_owned();
        Ok(Self {
            projects,
            chats,
            sections,
            inactive,
        })
    }
    fn merge(&self, s: &Store) -> Result<Store> {
        let mut occupied = HashSet::new();
        for key in s
            .chats
            .iter()
            .map(|c| &c.id)
            .chain(s.projects.iter().map(|p| &p.id))
            .chain(s.agents.iter().map(|a| &a.id))
            .chain(s.pages.iter().flat_map(|p| [&p.owner, &p.id]))
            .chain(s.ext.families.keys())
            .chain(s.ext.mail.iter().map(|m| &m.project))
        {
            occupied.insert(key);
        }
        if self
            .projects
            .iter()
            .map(|p| &p.id)
            .chain(self.chats.iter().map(|c| &c.id))
            .any(|key| occupied.contains(key))
        {
            return Err("A project or chat ID is already in use. Nothing was imported.".into());
        }
        let mut next = s.clone();
        for section in self.sections.iter().cloned() {
            if let Some(old) = next
                .ext
                .legacy_sections
                .iter()
                .find(|v| v["id"] == section["id"])
            {
                if *old != section {
                    return Err("Conflicting historical section.".into());
                }
            } else {
                next.ext.legacy_sections.push(section)
            }
        }
        if !self.inactive.is_empty() && self.inactive != next.ext.legacy_memory {
            if !next.ext.legacy_memory.is_empty() {
                next.ext.legacy_memory.push_str("\n\n")
            }
            next.ext.legacy_memory.push_str(&self.inactive)
        }
        next.projects.extend_from_slice(&self.projects);
        next.chats.extend_from_slice(&self.chats);
        Ok(next)
    }
}

impl Desktop {
    pub fn choose_history(&mut self, cx: &mut Context<Self>) {
        let picker = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some("Import Koala JSON".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = picker.await else {
                return;
            };
            if paths.is_empty() {
                return;
            }
            let data = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read;
                    let mut remaining = 128 * 1024 * 1024;
                    let mut main = None;
                    let mut archives = HashMap::new();
                    for path in paths {
                        let mut bytes = vec![];
                        let file =
                            std::fs::File::open(&path).map_err(|_| "Choose a readable file.")?;
                        if !file.metadata().is_ok_and(|m| m.is_file())
                            || file.take(remaining + 1).read_to_end(&mut bytes).is_err()
                            || bytes.len() as u64 > remaining
                        {
                            return Err("Select history files totaling up to 128 MB.".into());
                        }
                        remaining -= bytes.len() as u64;
                        let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("");
                        let data: Value = serde_json::from_slice(&bytes)
                            .map_err(|_| "Select valid workspace and tool history JSON files.")?;
                        if data["projects"].is_array() {
                            if main.replace(bytes).is_some() {
                                return Err("Select one workspace file.".into());
                            }
                        } else if stem.len() != 32
                            || archives.insert(stem.to_owned(), data).is_some()
                        {
                            return Err("Check the selected history files.".into());
                        }
                    }
                    History::read(&main.ok_or("Select a workspace file.")?, &archives)
                })
                .await;
            let _ = this.update(cx, |s, cx| {
                if s.view != View::History || s.modal.is_some() || s.panel.overlay.is_some() {
                    return;
                }
                match data {
                    Err(e) => s.error = e,
                    Ok(history) => {
                        s.panel.import = Some(history);
                        s.dispatch(panels::show(panels::Layer::ImportHistory, "history"), cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn accept_history(&mut self) -> Result<()> {
        if self.panel.overlay != Some(panels::Layer::ImportHistory) {
            return Err("Choose a history file.".into());
        }
        let h = self.panel.import.as_ref().ok_or("No file selected.")?;
        let next = h.merge(&self.data)?;
        self.profile
            .as_ref()
            .ok_or("Workspace unavailable.")?
            .save(&next)?;
        self.data = next;
        self.panel.import = None;
        self.form.remove("filter");
        Ok(())
    }
}
#[cfg(any(test, feature = "snapshots"))]
pub fn sample() -> History {
    History::parse(&serde_json::to_vec(&json!({
 "sections":[{"id":"section-a","name":"Collection"}],
 "projects":[{"id":"proj-a","name":"Writing","sectionId":"section-a","context":"Outline","memory":"Private note","toolIds":["code"],"connectionIds":["folder"]},{"id":"proj-b","name":"Source review","area":"code"}],
 "memory":"shared archive",
 "chats":[{"id":"chat-a","title":"Chapter one","projectId":"proj-a","messages":[{"role":"user","content":"Historical prompt"},{"role":"assistant","content":"Previous response","createdAt":"2025-03-01T00:00:00Z"}],"lastRequest":{"projectId":"proj-a","payload":{"model":"sample"}},"toolRuns":[{"status":"complete"}]}]
 })).unwrap()).unwrap()
}
#[::core::prelude::v1::test]
fn archive_restore_preserves_organization_and_never_restores_grants() {
    let existing = Store::default();
    let mut restored = sample().merge(&existing).unwrap();
    assert_eq!(restored.projects[0].legacy_section, "section-a");
    assert!(restored.projects[1].code);
    assert!(restored.projects[0].tools.is_empty() && restored.projects[0].connections.is_empty());
    assert!(sample().merge(&restored).is_err());
    assert_eq!(restored.chats[0].events.len(), 2);
    assert_eq!(restored.chats[0].events[1]["scope"], "legacy");
    assert_eq!(restored.chats[0].messages[1].time, 1740787200);
    restored.chats[0]
        .messages
        .push(Message::new("user", "Current prompt".into()));
    let text = restored.request(&restored.chats[0]).unwrap().to_string();
    assert!(
        text.contains("Private note")
            && text.contains("Outline")
            && text.contains("Current prompt")
    );
    assert!(!text.contains("shared archive") && !text.contains("Historical prompt"));
    assert_eq!(restored.ext.legacy_memory, "shared archive");
    assert!(
        History::parse(br#"{"projects":[],"chats":[{"id":"c","projectId":"lost","messages":[]}]}"#)
            .is_err()
    );
}

#[::core::prelude::v1::test]
fn detached_archives_require_explicit_files_and_exact_chat_bindings() {
    let file = "a".repeat(32);
    let data=json!({"projects":[{"id":"p","name":"Demo"}],"chats":[{"id":"c","projectId":"p","messages":[],"toolArchive":{"id":file,"count":1,"projectId":"before"}}]}).to_string();
    let mut files = HashMap::new();
    assert!(History::read(data.as_bytes(), &files).is_err());
    for project in ["wrong", "before"] {
        files.insert(file.clone(),json!({"version":1,"chats":[{"id":"c","projectId":project,"runs":[{"action":{"tool":"code"}}]}]}));
        let result = History::read(data.as_bytes(), &files);
        if project == "wrong" {
            assert!(result.is_err());
        } else {
            let restored = result.unwrap();
            let event = &restored.chats[0].events[0];
            assert_eq!(event["project"], "before");
            assert_eq!(event["scope"], "legacy");
            assert!(event.get("action").is_none());
        }
    }
}

#[::core::prelude::v1::test]
fn imported_request_scope_requires_an_explicit_bound_snapshot() {
    let mut input = json!({"contextScopeVersion":1,"projects":[{"id":"p","name":"Studio"}],"chats":[{"id":"one","projectId":"p","messages":[{"role":"user","content":"Earlier"},{"role":"assistant","content":"Later"}],"lastRequest":{"projectId":"p","chatId":"one","projectPath":"Studio","scope":"project","payload":{"input":[{"role":"user","content":"Earlier"}]}}}]});
    let decode = |input: &Value| {
        History::parse(input.to_string().as_bytes())
            .unwrap()
            .chats
            .remove(0)
    };
    let saved = decode(&input);
    assert_eq!(saved.events[0]["scope"], "project");
    assert_eq!(saved.events[0]["projectPath"], "Studio");
    assert_eq!(saved.events[0]["request"]["input"][0]["content"], "Earlier");
    assert_eq!(saved.active_history().len(), 2);
    let mut moved = saved.clone();
    moved.move_to("different");
    assert_eq!(moved.history_label(), "Project move");
    assert!(moved.active_history().is_empty());
    let mut moved_archive = input.clone();
    moved_archive["chats"][0]["contextStartIndex"] = json!(1);
    moved_archive["chats"][0]["contextStartReason"] = json!("Project move");
    assert_eq!(decode(&moved_archive).history_label(), "Project move");
    for (key, value) in [
        ("chatId", json!("different")),
        ("projectId", json!("other")),
        ("memory", json!("archive")),
    ] {
        let mut altered = input.clone();
        altered["chats"][0]["lastRequest"][key] = value;
        let chat = decode(&altered);
        assert!(chat.active_history().is_empty());
        if key != "projectId" {
            assert_eq!(chat.events[0]["scope"], "legacy");
        }
    }
    input["chats"][0]["lastRequest"] =
        json!({"model":"previous","memory":"archive","messageCount":1});
    let legacy = decode(&input);
    let record = &legacy.events[0];
    assert_eq!(record["scope"], "legacy");
    assert_eq!(record["sharedMemory"], true);
    assert_eq!(record["beforeIsolation"], true);
    assert_eq!(legacy.history_label(), "Isolation update");
    assert_eq!(record["request"]["messages"][1]["content"], "Earlier");
    assert!(!record.to_string().contains("Later"));
    assert!(legacy.active_history().is_empty());
}

#[::core::prelude::v1::test]
fn regular_and_tool_history_keep_their_order_and_bind_only_exact_answers() {
    let last = json!({"scope":"project","projectId":"a","sentAt":2300,"payload":{"messages":[{"role":"user","content":"Find a record"}]}});
    let mut input = json!({"contextScopeVersion":1,"projects":[{"id":"a","name":"Project"}],"chats":[{
        "id":"c","projectId":"a","messages":[{"role":"user","content":"Find a record","createdAt":2100},{"role":"assistant","content":"Ready","createdAt":2200}],
        "lastRequest":last,
        "toolRuns":[{"status":"completed","startedAt":4500,"finishedAt":5500,"text":"Different","exchanges":[{"kind":"Tool","request":{"name":"Review"}}]}],
        "requestRuns":[{"status":"completed","startedAt":2100,"finishedAt":4100,"exchanges":[{"kind":"Model","request":{"body":last["payload"],"sentAt":2300},"response":{"text":"Ready","finalEvent":{"eval_count":20,"prompt_eval_count":4}}}]}]
    }]});
    let read = |v: &Value| {
        History::parse(v.to_string().as_bytes())
            .unwrap()
            .chats
            .remove(0)
    };
    let chat = read(&input);
    assert_eq!(chat.events.len(), 3);
    assert_eq!(chat.events[0]["scope"], "legacy");
    assert_eq!(chat.events[1]["historicalRun"]["text"], "Different");
    assert_eq!(chat.events[2]["request"], last["payload"]);
    assert_eq!(chat.events[2]["scope"], "project");
    assert_eq!(crate::exchanges::inspector(&chat.events).len(), 2);
    assert_eq!(
        chat.timing(&chat.messages[1], false),
        "Answered in 2 s · 10 tokens/s avg"
    );
    input["chats"][0]["requestRuns"] = json!([]);
    let fallback = read(&input);
    assert_eq!(fallback.events[2]["response"], "Ready");
    assert!(fallback.messages[1].event_range.is_none());
    input["chats"][0]["messages"][0]["content"] = json!("Different");
    assert_eq!(read(&input).events.len(), 2);
}

#[::core::prelude::v1::test]
fn imported_streams_are_bounded_and_failed_text_stays_out_of_project_requests() {
    use base64::{Engine, engine::general_purpose::STANDARD};
    use std::io::Write;
    let raw = br#"[{"done":true,"eval_count":50,"prompt_eval_count":22}]"#;
    let mut writer = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    writer.write_all(raw).unwrap();
    let encoded = STANDARD.encode(writer.finish().unwrap());
    let run = json!({"exchanges":[{"kind":"Model","request":{"body":{"model":"local"}},"response":{"eventsGzip":encoded}}]});
    let input = json!({"contextScopeVersion":1,"projects":[{"id":"p","name":"Project"}],"chats":[{"id":"one","projectId":"p","messages":[
        {"role":"user","content":"Earlier"},
        {"role":"assistant","content":"Partial","pending":true},
        {"role":"assistant","content":"Failed","failed":true,"error":"Stored error"},
        {"role":"user","content":"Current"}
    ],"requestRuns":[run]}]});
    let store = History::parse(input.to_string().as_bytes())
        .unwrap()
        .merge(&Store::default())
        .unwrap();
    let c = &store.chats[0];
    assert_eq!(c.messages.len(), 4);
    let body = store.request(c).unwrap().to_string();
    assert!(body.contains("Earlier") && body.contains("Current"));
    assert!(!body.contains("Partial") && !body.contains("Failed"));
    assert_eq!(c.messages[2].saved_error, "Stored error");
    assert!(!body.contains("Stored error"));
    let list = crate::exchanges::inspector(&c.events);
    assert_eq!(crate::exchanges::totals(&list), "1 turn   72 tokens");
    let original = json!({"historicalRun":run});
    let mut remaining = raw.len() as u64;
    expand_streams(&mut original.clone(), &mut remaining).unwrap();
    assert_eq!(remaining, 0);
    assert!(expand_streams(&mut original.clone(), &mut remaining).is_err());
    let mut corrupt = original.clone();
    corrupt["historicalRun"]["exchanges"][0]["response"]["eventsGzip"] = json!("invalid");
    assert!(expand_streams(&mut corrupt, &mut 1024).is_err());
}

#[::core::prelude::v1::test]
fn imported_mail_details_are_display_only_and_bound_to_the_owning_project() {
    let source = json!({"projectId":"p","folder":"Inbox","query":"Plans","searchedAt":"Nov 14","messages":[{"subject":"Draft","from":"Team","date":"Nov 13","body":"Private body","id":"private-key"}]});
    let input = json!({"contextScopeVersion":1,"projects":[{"id":"p","name":"Studio"}],"chats":[{"id":"one","projectId":"p","messages":[{"role":"user","content":"Earlier","emailResults":source},{"role":"assistant","content":"Later","model":"saved-model"}]}]});
    let mut s = History::parse(input.to_string().as_bytes())
        .unwrap()
        .merge(&Store::default())
        .unwrap();
    s.model = "local".into();
    let c = &s.chats[0];
    let lines = c.messages[0].sources_in("p").unwrap();
    assert_eq!(lines, ["Inbox · Plans · Nov 14", "Draft — Team — Nov 13"]);
    assert_eq!(c.run_model(&c.messages[1]), Some("saved-model"));
    assert!(!serde_json::to_string(c).unwrap().contains("Private body"));
    let payload = s.request(c).unwrap().to_string();
    assert!(
        payload.contains("Earlier")
            && !payload.contains("Plans")
            && !payload.contains("saved-model")
    );
    let mut moved = c.clone();
    moved.move_to("q");
    assert!(moved.messages[0].sources_in(&moved.project).is_none());
    assert!(mail_sources(&source, "q").is_none());
    let mut wrong = source.clone();
    wrong["scope"] = json!("agent");
    assert!(mail_sources(&wrong, "p").is_none());
    let mut many = source;
    many["messages"] = json!(vec![json!({}); 6]);
    assert!(mail_sources(&many, "p").is_none());
}

#[::core::prelude::v1::test]
fn import_archive_state_chat_choices_and_saved_response_measurements() {
    let source = json!({"showMetrics":true,"projects":[{"id":"p","name":"Studio"}],"chats":[{"id":"c","projectId":"p","userArchived":true,"toolsDisabled":true,"showThinking":true,"messages":[
    {"role":"assistant","content":"Brief","outputTokens":3,"elapsedMs":500,"responseMetrics":[{"completedAt":2100,"timestamp":2100,"tokensPerSecond":7.5,"average":true,"unknown":"omit"}]}
    ]},{"id":"legacy","projectId":"p","archived":true,"messages":[]}]});
    let store = History::parse(source.to_string().as_bytes())
        .unwrap()
        .merge(&Store::default())
        .unwrap();
    assert!(store.chats.iter().all(|c| c.archived));
    let chat = &store.chats[0];
    assert_eq!(chat.options, Some([true, false, true, true]));
    let m = &chat.messages[0];
    let labels = crate::response_metrics::Timeline::default().rows(chat, m);
    assert_eq!(labels.len(), 1);
    assert!(labels[0].ends_with("7.5 tokens/s avg · No previous response"));
    assert_eq!(chat.timing(m, false), "Answered in 0.5 s · 6 tokens/s avg");
    assert!(!serde_json::to_string(m).unwrap().contains("omit"));
}

#[cfg(all(test, feature = "snapshots"))]
mod tool_history_checks {
    use super::{Desktop, History, Modal, Store, TestAppContext, View, json};
    #[gpui::test]
    fn historical_changes_are_read_only_and_expire_on_the_next_turn(cx: &mut TestAppContext) {
        let data = json!({"projects":[{"id":"p","name":"Test"}],
        "chats":[{"projectId":"p","id":"c","messages":[],"usedPaths":[{
            "connectionId":"old","workspaceId":"draft","path":"page.md",
            "changes":[{"key":"change","status":"M","operationStartedAt":2000,"changedAt":2100,
            "oldStart":11,"newStart":11,
            "lines":[{"type":"context","oldLine":11,"newLine":11,"text":"Private heading"},
            {"type":"removed","oldLine":12,"text":"Private old fragment"},
            {"type":"added","newLine":12,"text":"Private new fragment","noNewline":true}]}]
        }]}]});
        let workspace = History::parse(&serde_json::to_vec(&data).unwrap())
            .unwrap()
            .merge(&Store::default())
            .unwrap();
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            d.data = serde_json::from_value(json!(workspace)).unwrap();
            d.data.current = "c".into();
            d.data.project = "p".into();
            d.go(View::Chat);
            let c = d.data.chat().unwrap();
            let edits = d.file_markers(c, crate::changes::FileRef::Archive(0));
            assert_eq!(edits.len(), 1);
            assert_eq!(edits[0].lines[1], (true, 12, "Private new fragment".into()));
            let patch = edits[0].patch.as_ref().unwrap();
            assert_eq!(patch.start, Some((11, 11)));
            assert_eq!(patch.context, [(0, 11, 11, "Private heading\n".to_owned())]);
            assert!(!d.data.request(c).unwrap().to_string().contains("Private"));
            assert!(c.events.is_empty() && d.data.connections.is_empty());
            assert!(d.reveal_target(0).is_err());
            let patch = &mut d.data.chats[0].historical_resources.changes[0];
            patch
                .lines
                .extend((13..75).map(|n| (true, n, format!("Row {n}\n"))));
            d.focus_field("#file-changes/archive/0");
            assert!(d.panel.file_preview.open.is_some());
            cx.notify();
        });
        cx.run_until_parked();
        app.update_in(cx, |_, _, cx| cx.notify());
        cx.run_until_parked();
        cx.simulate_keystrokes("pagedown");
        cx.run_until_parked();
        app.update_in(cx, |d, _, _| {
            assert!(d.panel.file_preview.scroll.offset().y < gpui::px(0.));
            assert_eq!(d.history.offset().y, gpui::px(0.));
        });
        cx.simulate_keystrokes("home");
        cx.run_until_parked();
        app.update_in(cx, |d, _, _| {
            assert_eq!(d.panel.file_preview.scroll.offset().y, gpui::px(0.))
        });
        cx.simulate_keystrokes("escape");
        app.update_in(cx, |d, _, _| {
            assert!(d.panel.file_preview.open.is_none());
            assert_eq!(d.editor.key, "#file-changes/archive/0");
            d.data.chats[0]
                .messages
                .push(crate::Message::new("user", "Next".into()));
            d.focus_field("#file-changes/archive/0");
            assert!(d.panel.file_preview.open.is_none());
        });
    }
    #[gpui::test]
    fn used_tool_history_can_reopen_settings_but_never_restores_permissions(
        cx: &mut TestAppContext,
    ) {
        let data = json!({"projects":[{"id":"p","name":"Imported"}],"chats":[{"id":"c","projectId":"p","title":"Example","messages":[],"usedConnections":[{"id":"archive","name":"Archive folder"}],"usedPaths":[{"connectionId":"archive","path":"notes/old.txt"},{"connectionId":"archive","path":"notes/old.txt"},{"path":"invalid\nvalue"}],"usedTools":[{"id":"builtin-search-google","name":"Old search name"},{"id":"missing","name":"Deleted command"}],"toolRuns":[{"usage":{"tools":[{"id":"builtin-search-google"}]},"exchanges":[{"kind":"Tool","request":{"id":"builtin-read-sources","name":"Read Sources"}}]}]}]});
        let workspace = History::parse(&serde_json::to_vec(&data).unwrap())
            .unwrap()
            .merge(&Store::default())
            .unwrap();
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            d.data = serde_json::from_value(json!(workspace)).unwrap();
            d.data.current = "c".into();
            d.data.project = "p".into();
            d.go(View::Chat);
            let c = d.data.chat().unwrap();
            assert_eq!(c.historical_tools.len(), 3);
            assert_eq!(c.historical_resources.connections[0].2, "Archive folder");
            assert_eq!(c.historical_resources.paths.len(), 1);
            assert_eq!(c.historical_resources.paths[0].2, "notes/old.txt");
            assert!(d.data.scoped(c).unwrap().connections.is_empty());
            assert!(
                !d.data
                    .request(c)
                    .unwrap()
                    .to_string()
                    .contains("notes/old.txt")
            );
            assert_eq!(c.historical_tools[0].1, "Old search name");
            assert!(d.data.scoped(c).unwrap().tools.is_empty());
            assert!(
                !d.data
                    .request(c)
                    .unwrap()
                    .to_string()
                    .contains("Deleted command")
            );
            d.focus_field("#used-tool/search");
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("enter");
        cx.update(|_, cx| {
            let d = app.read(cx);
            assert_eq!(d.modal, Some(Modal::Tool));
            assert_eq!(d.editing, "search");
            assert_eq!(d.get("name"), "Search Google");
        });
        cx.simulate_keystrokes("escape");
        cx.update(|_, cx| assert_eq!(app.read(cx).editor.key, "#used-tool/search"));
        cx.simulate_keystrokes("tab enter");
        cx.update(|_, cx| {
            let d = app.read(cx);
            assert!(d.modal.is_none());
            assert_eq!(
                d.panel.missing_tool.as_ref().map(|(_, id)| id.as_str()),
                Some("missing")
            );
        });
    }
}

#[::core::prelude::v1::test]
fn only_historical_tool_exchanges_restore_labels() {
    let event = json!({"scope":"legacy","historicalRun":{"exchanges":[{"kind":"Tool","request":{"id":"saved","name":"Recorded","input":"private"}},{"kind":"Model","request":{"id":"ignored"}}]}});
    assert_eq!(
        historical_tools(&Value::Null, &[event.clone(), event]),
        [("saved".into(), "Recorded".into())]
    );
}

#[::core::prelude::v1::test]
fn partial_orders_and_duplicate_names_do_not_move_chat_bindings() {
    let mut data = json!({
      "sections":[{"id":"archive","name":"Archive"},{"id":"field","name":"Field"},{"id":"extra","name":"Unfiled projects"}],
      "projectOrder":["unknown","code","book","code"],
      "sectionOrder":["field","missing",null,"archive","field"],
      "projects":[
        {"id":"old","sectionId":"archive","name":"Café","memory":"Archive notes"},
        {"id":"free","name":"CAFÉ"},
        {"id":"code","area":"code","name":"café"},
        {"id":"fieldnotes","sectionId":"field","name":"Café"},
        {"id":"book","sectionId":"archive","name":"Book"},
        {"id":"other","sectionId":"extra","name":"Other"}
      ],
      "chats":[{"id":"prior","projectId":"old","userArchived":true,"messages":[]},
      {"id":"active","projectId":"fieldnotes","messages":[]}]
    });
    let import = |v: &Value| {
        History::parse(v.to_string().as_bytes())
            .unwrap()
            .merge(&Store::default())
            .unwrap()
    };
    let s = import(&data);
    let order = |s: &Store| s.projects.iter().map(|p| p.id.clone()).collect::<Vec<_>>();
    assert_eq!(
        order(&s),
        ["code", "book", "fieldnotes", "other", "free", "old"]
    );
    assert!(s.chats[0].archived);
    assert_eq!(s.chats[0].project, "old");
    let c = &s.chats[1];
    let labels = s.project_labels();
    assert_eq!(s.activity_owner(c, &labels), "Chats · Café (Field)");
    assert_eq!(s.project_choices(true)[0].1, "Code · café");
    assert_eq!(s.project_choices(true)[1].1, "Book");
    let (selected, choices) = s.chat_destinations(c);
    assert_eq!(selected, "fieldnotes");
    assert_eq!(choices[1].1, "Café (Field)");
    assert_eq!(choices[3].1, "CAFÉ (Unfiled projects (default))");
    assert_eq!(choices[4].1, "Café (Archive)");
    assert!(!choices.iter().any(|(id, _)| id == "code"));
    let book = &s.projects[1];
    assert!(s.check_project_name(book, "CAFÉ").is_err());
    assert!(s.check_project_name(book, "Other").is_ok());
    assert!(s.check_project_name(book, &"📗".repeat(30)).is_ok());
    assert!(s.check_project_name(book, &"📗".repeat(31)).is_err());
    assert_eq!(
        s.request_snapshot(c).unwrap()["projectPath"],
        "Field / Café"
    );
    assert_eq!(s.projects[2].name, "Café");
    assert!(s.projects[2].memory.is_empty());
    data["projectOrder"] = Value::Null;
    data["sectionOrder"] = Value::Null;
    assert_eq!(
        order(&import(&data)),
        ["old", "book", "fieldnotes", "other", "free", "code"]
    );
}

#[::core::prelude::v1::test]
fn historical_report_dates_do_not_turn_imported_chats_into_agent_runs() {
    let v = json!({"projects":[{"id":"notes","name":"Notes"}],"chats":[
        {"id":"one","projectId":"notes","title":"Report · Dec 2, 2024","agentRunId":"old","messages":[]},
        {"id":"two","projectId":"notes","title":"Draft · 2","messages":[]},
        {"id":"three","projectId":"notes","title":"Draft · 2","createdAt":1700000000000_i64,"agentRunId":"past","messages":[],"lastRequest":{"sentAt":1700000100000_i64},"toolRuns":[{"finishedAt":1700000200000_i64}]},
        {"id":"four","projectId":"notes","messages":[],"createdAt":i64::MAX,"lastRequest":{"sentAt":"2025-03-01T00:00:00Z"}}
    ]});
    let s = History::parse(v.to_string().as_bytes())
        .unwrap()
        .merge(&Store::default())
        .unwrap();
    let chats: Vec<Chat> = serde_json::from_slice(&serde_json::to_vec(&s.chats).unwrap()).unwrap();
    assert_eq!(chats[0].title, "Report");
    assert_eq!(chats[0].date_label(), "Dec 2, 2024");
    assert!(chats.iter().all(|c| c.agent.is_empty()));
    assert_eq!(chats[1].title, "Draft · 2");
    assert_eq!(chats[1].date_label(), "Date unavailable");
    assert_eq!(chats[2].title, "Draft · 2");
    assert_eq!(chats[2].updated, 1700000200);
    assert_eq!(chats[3].updated, 1740787200);
}

#[::core::prelude::v1::test]
fn imported_error_link_requires_one_matching_failed_request_and_no_new_grants() {
    let event = json!({"status":"failed","error":"Interrupted","startedAt":100,"finishedAt":150,
        "exchanges":[{"kind":"Model","request":{"projectId":"p","body":{"model":"local",
        "messages":[{"role":"system","content":"omit"},{"role":"user","content":"Question"}]}},
        "response":{"text":"Partial","failure":{"reason":"Generation stopped."}}}]});
    let load = |runs: Vec<Value>, partial: &str| {
        let input = json!({"contextScopeVersion":1,"projects":[{"id":"p","name":"Project"}],"chats":[
            {"id":"one","projectId":"p","messages":[
                {"role":"user","content":"Question","createdAt":101},
                {"role":"assistant","content":partial,"failed":true,"error":"Interrupted","createdAt":102},
                {"role":"user","content":"Follow-up","createdAt":170}
            ],"requestRuns":runs}]});
        let store = History::parse(input.to_string().as_bytes())
            .unwrap()
            .merge(&Store::default())
            .unwrap();
        let body = store.request(&store.chats[0]).unwrap().to_string();
        assert!(
            !body.contains("omit") && !body.contains("Partial") && !body.contains("Interrupted")
        );
        serde_json::from_value::<Chat>(serde_json::to_value(&store.chats[0]).unwrap()).unwrap()
    };
    for partial in ["", "Partial"] {
        let c = load(vec![event.clone()], partial);
        let i = c.saved_failure_index(&c.messages[1]);
        assert_eq!(i, Some(0));
        assert!(c.failure_record(0).is_some());
        let copy = c.error_copy(i, "Interrupted");
        assert!(copy.contains("Generation stopped.") && !copy.contains("omit"));
        assert!(c.failure_index().is_none() && c.failed_question().is_none());
    }
    let duplicate = load(vec![event.clone(), event.clone()], "Partial");
    assert!(
        duplicate
            .saved_failure_index(&duplicate.messages[1])
            .is_none()
    );
    for (path, value) in [
        ("/finishedAt", json!(170)),
        ("/status", json!("completed")),
        ("/error", json!("Other")),
        ("/exchanges/0/request/projectId", json!("other")),
        (
            "/exchanges/0/request/body/messages/1/content",
            json!("Other"),
        ),
        ("/exchanges/0/response/text", json!("Different")),
    ] {
        let mut wrong = event.clone();
        *wrong.pointer_mut(path).unwrap() = value;
        let c = load(vec![wrong], "Partial");
        assert!(c.messages[1].event_range.is_none(), "{path}");
    }
}
