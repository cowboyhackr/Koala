//! Per-request references and read-only recovery. Never chooses an action.
mod sources;
use crate::store::{Result, Scope};
use serde_json::{Value, json};
pub(crate) use sources::source_miss;
use std::collections::{HashMap, HashSet};

#[derive(Default)]
pub struct Session {
    unavailable: sources::Sources,
    urls: Vec<String>,
    seen: HashSet<String>,
    ranges: HashMap<String, Vec<(u64, u64)>>,
    unchanged: u32,
    failures: HashSet<String>,
    challenged: HashSet<String>,
    saved_writes: HashSet<String>,
    blocked_replays: HashSet<String>,
}
fn observable(v: &mut Value) {
    match v {
        Value::Object(m) => {
            m.retain(|k, _| {
                !matches!(
                    k.as_str(),
                    "checked"
                        | "savedPage"
                        | "timestamp"
                        | "checkedAt"
                        | "startedAt"
                        | "finishedAt"
                        | "duration"
                        | "durationMs"
                        | "receivedAt"
                )
            });
            for value in m.values_mut() {
                observable(value)
            }
        }
        Value::Array(items) => {
            for v in items {
                observable(v)
            }
        }
        _ => {}
    }
}
pub fn tracks_evidence(a: &Value) -> bool {
    repeatable(a)
        || a["tool"] == "run_progress"
        || a["tool"] == "hyper_web_crawler" && a["action"] == "crawl"
}
pub fn repeatable(a: &Value) -> bool {
    match a["tool"].as_str().unwrap_or_default() {
        "search" | "search_engine" | "read_sources" | "open_page" | "document" | "webcrawler"
        | "census_reader" | "read_file" | "list_files" | "research" | "calculate" => true,
        "project_files" => matches!(a["action"].as_str(), Some("list" | "read" | "search")),
        "research_browser" => a["action"] != "assist",
        "research_plan" => matches!(
            a["action"].as_str(),
            Some("status" | "match" | "extract" | "cite")
        ),
        "hyper_web_crawler" => matches!(
            a["action"].as_str(),
            Some("search" | "read" | "passage" | "status")
        ),
        _ => false,
    }
}
impl Session {
    // A retry carries only equality keys. No paths, input text, grants or
    // prior tool output are recovered from them. Key order is immaterial.
    fn write_key(a: &Value) -> Option<String> {
        let kind = a["tool"].as_str()?;
        match kind {
            "project_files" | "code"
                if crate::project_files::editor(a)
                    && a["connection"].is_string()
                    && a["path"].is_string() => {}
            "repository_release"
                if matches!(a["action"].as_str(), Some("create" | "commit" | "page")) => {}
            "save_page" if a["workspaceId"].is_string() => {}
            _ => return None,
        }
        let mut normalized = a.clone();
        normalized.sort_all_objects();
        Some(crate::engine::version(&normalized.to_string()))
    }

    pub fn remember_write(&mut self, a: &Value, r: &Value, approved: bool) {
        if (approved
            || r["saved"] == true
            || r["repositoryDraft"].is_object()
            || (a["tool"] == "repository_release" && r["workspaceId"].is_string()))
            && !crate::progress::failed(r, None)
            && let Some(key) = Self::write_key(a)
        {
            self.saved_writes.insert(key);
        }
    }

    // None means ordinary validation should continue. Only the first
    // rejection can use another repair attempt.
    pub fn replay(&mut self, a: &Value) -> Option<bool> {
        if self.saved_writes.is_empty() {
            return None;
        }
        let key = Self::write_key(a)?;
        self.saved_writes
            .contains(&key)
            .then(|| self.blocked_replays.insert(key))
    }
    fn expand(&self, s: &str) -> Result<String> {
        let Some(id) = s.strip_prefix("page-") else {
            return Ok(s.into());
        };
        let i = id
            .parse::<usize>()
            .ok()
            .and_then(|i| i.checked_sub(1))
            .ok_or("Invalid page reference.")?;
        self.urls
            .get(i)
            .cloned()
            .ok_or_else(|| "Choose a page reference from this request.".into())
    }
    pub fn resolve_for(&self, scope: &Scope, a: &mut Value) -> Result<()> {
        // A provider already excluded for this run is a skipped request,
        // including when its original failure required verification.
        if matches!(a["tool"].as_str(), Some("search" | "search_engine")) {
            self.unavailable.check(a)?;
            self.resolve(a)?;
        } else {
            self.resolve(a)?;
            self.unavailable.check(a)?;
        }
        if let Some(def) = scope
            .grants
            .commands
            .iter()
            .find(|d| a["tool"] == d.id && d.template == crate::python_tools::MARKDOWN)
            && let Some(input) = a["input"].as_str()
        {
            let url = self.expand(input)?;
            crate::python_tools::check_download(scope, def, &url)?;
            a["input"] = json!(url);
        }
        Ok(())
    }
    pub fn resolve(&self, a: &mut Value) -> Result<()> {
        match a["tool"].as_str() {
            Some(
                "open_page" | "research_browser" | "document" | "census_reader" | "webcrawler",
            ) => {
                if let Some(url) = a["url"].as_str() {
                    a["url"] = json!(self.expand(url)?)
                }
            }
            Some("read_sources") => {
                if let Some(input) = a["input"].as_str() {
                    let urls = input
                        .lines()
                        .map(|s| self.expand(s.trim()))
                        .collect::<Result<Vec<_>>>()?;
                    a["input"] = json!(urls.join("\n"));
                }
            }
            Some("hyper_web_crawler") if a["action"] == "crawl" => {
                if let Some(urls) = a["urls"].as_array_mut() {
                    for url in urls {
                        if let Some(raw) = url.as_str() {
                            *url = json!(self.expand(raw)?)
                        }
                    }
                }
            }
            Some("search" | "search_engine") if self.challenged.contains(&provider(a)) => {
                return Err("This search provider needs manual verification.".into());
            }
            _ => {}
        }
        Ok(())
    }
    pub fn annotate(&mut self, a: &Value, result: &mut Value) {
        self.unavailable.observe(a, result);
        if matches!(a["tool"].as_str(), Some("search" | "search_engine"))
            && let Some(rows) = result["results"].as_array_mut()
        {
            for row in rows {
                if let Some(url) = row["url"].as_str() {
                    let slot = self.urls.iter().position(|s| s == url).unwrap_or_else(|| {
                        self.urls.push(url.to_owned());
                        self.urls.len() - 1
                    });
                    row["ref"] = json!(format!("page-{}", slot + 1));
                }
            }
        }
        if result["url"].is_string()
            && result["text"].is_string()
            && result["cached"] != true
            && matches!(
                a["tool"].as_str(),
                Some("open_page" | "document" | "census_reader" | "research_browser")
            )
            && (a["tool"] != "research_browser" || a["action"] == "capture")
        {
            result["versionId"] = json!(crate::crawler::version_id(result));
        }
    }
    // Offsets in Connection::read_page are Unicode character indices.
    // Keep a union of the covered intervals per file version and workspace.
    fn read_progress(&mut self, a: &Value, r: &Value) -> Option<bool> {
        let path = r["path"].as_str().or_else(|| a["path"].as_str())?;
        let path = path.trim_start_matches("./");
        let version = r["version"].as_str()?;
        let start = a.get("offset").map_or(Some(0), Value::as_u64)?;
        let end = start.checked_add(r["text"].as_str()?.chars().count() as u64)?;
        let key = crate::engine::version(
            &json!([a["connection"], a["workspaceId"], path, version]).to_string(),
        );
        let first = !self.ranges.contains_key(&key);
        let spans = self.ranges.entry(key).or_default();
        if end == start {
            return Some(first);
        }
        let left = spans.partition_point(|&(_, b)| b < start);
        if spans
            .get(left)
            .is_some_and(|&(l, h)| l <= start && end <= h)
        {
            return Some(false);
        }
        let right = spans.partition_point(|&(l, _)| l <= end);
        let span = spans[left..right]
            .iter()
            .fold((start, end), |(l, h), &(x, y)| (l.min(x), h.max(y)));
        spans.splice(left..right, [span]);
        Some(true)
    }
    pub(super) fn remember(&mut self, a: &Value, r: &Value) {
        // Import comparison keys only. A retry starts without live page
        // references, permissions, receipts, challenges or failure counts.
        self.progress(a, r);
    }
    fn progress(&mut self, a: &Value, r: &Value) -> Option<bool> {
        if crate::progress::failed(r, None) {
            return None;
        }
        if a["tool"] == "hyper_web_crawler" && a["action"] == "crawl" {
            let mut fresh = false;
            let mut any = false;
            for field in ["pages", "cachedSources", "failures"] {
                for row in r[field].as_array().into_iter().flatten() {
                    let Some(url) = row["url"].as_str() else {
                        continue;
                    };
                    let key = if field == "failures" {
                        json!(["failure", url, row["error"], row["status"], row["reason"]])
                    } else {
                        json!(["source", url, row["versionId"]])
                    };
                    any = true;
                    fresh |= self.seen.insert(crate::engine::version(&key.to_string()));
                }
            }
            return Some(if any {
                fresh
            } else {
                self.seen.insert("empty-crawl".into())
            });
        }
        if a["tool"] == "run_progress" {
            // The clock, total call count and note wording change on every
            // inspection. Only the evidence, status and remaining work count.
            let entry = |v: &Value| {
                let mut calls: Vec<_> = v["calls"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64)
                    .collect();
                calls.sort_unstable();
                json!([v["key"], v["status"], calls])
            };
            let mut fresh = false;
            if let Some(ledger) = r["ledger"].as_object() {
                for v in ledger.values() {
                    fresh |= self
                        .seen
                        .insert(crate::engine::version(&entry(v).to_string()));
                }
                for receipt in r["receipts"].as_array().into_iter().flatten() {
                    let mut row = receipt.clone();
                    if let Some(m) = row.as_object_mut() {
                        m.remove("call");
                    }
                    fresh |= self.seen.insert(crate::engine::version(&row.to_string()));
                }
                fresh |= self.seen.insert(crate::engine::version(
                    &json!(["required", r["required"]]).to_string(),
                ));
            } else if let Some(v) = r.get("recorded") {
                fresh = self
                    .seen
                    .insert(crate::engine::version(&entry(v).to_string()));
            }
            return Some(fresh);
        }
        if !repeatable(a) {
            return None;
        }
        if (a["tool"] == "project_files" && a["action"] == "read" || a["tool"] == "read_file")
            && let Some(fresh) = self.read_progress(a, r)
        {
            return Some(fresh);
        }
        let mut data = if matches!(a["tool"].as_str(), Some("search" | "search_engine")) {
            let mut rows = r["results"].clone();
            for item in rows.as_array_mut().into_iter().flatten() {
                if let Some(m) = item.as_object_mut() {
                    m.remove("ref");
                    m.remove("id");
                }
            }
            json!([provider(a), rows])
        } else {
            json!([a, r])
        };
        observable(&mut data);
        Some(self.seen.insert(crate::engine::version(&data.to_string())))
    }
    pub fn observe(&mut self, a: &Value, r: &Value, threshold: u32, repairs: &mut u32) -> bool {
        match self.progress(a, r) {
            Some(true) => {
                self.unchanged = 0;
                self.failures.clear();
                *repairs = 0;
                false
            }
            Some(false) => {
                self.unchanged = self.unchanged.saturating_add(1);
                threshold > 0 && self.unchanged >= threshold
            }
            None => false,
        }
    }
    pub fn correction(&mut self, scope: &Scope, a: &Value, error: &str) -> bool {
        // A refused notebook operation has not committed any records. The
        // same model may correct its input within the saved repair budget.
        let rejected_evidence = scope.grants.citation_report
            && a["tool"] == "research_plan"
            && matches!(
                a["action"].as_str(),
                Some("kinship" | "link" | "finding" | "relationship" | "claim")
            );
        let rejected_edit = scope.grants.update_page.is_some()
            && crate::page_update::requested(a)
            && error == crate::page_update::INVALID;
        if (!repeatable(a) && !rejected_evidence && !rejected_edit && a["tool"] != "run_progress")
            || !scope.tools.iter().any(|k| k == &a["tool"])
            || matches!(error, "Stopped." | "Time limit reached." | "Window closed.")
        {
            return false;
        }
        if error.contains("verification")
            && matches!(a["tool"].as_str(), Some("search" | "search_engine"))
        {
            self.challenged.insert(provider(a));
        }
        self.failures.insert(crate::engine::version(&a.to_string()))
    }
}
fn provider(a: &Value) -> String {
    provider_key(
        a["tool"].as_str().unwrap_or_default(),
        a["engine"].as_str().unwrap_or_default(),
    )
}
fn provider_key(tool: &str, name: &str) -> String {
    format!("{}:{}", tool, name.trim().to_lowercase())
}

// Convert only the outgoing catalog reply. The inspector, evidence store,
// native calls and page references use the original provider result.
pub fn catalog_reply(id: &str, action: &Value, mut result: Value) -> Value {
    if let Some(fields) = result.as_object_mut() {
        if matches!(action["tool"].as_str(), Some("search" | "search_engine"))
            && let Some(mut rows) = fields.remove("results")
        {
            for row in rows.as_array_mut().into_iter().flatten() {
                if let Some(item) = row.as_object_mut()
                    && let Some(reference) = item.remove("ref")
                {
                    item.insert("id".into(), reference);
                }
            }
            fields.insert("matches".into(), rows);
        } else if action["tool"] == "hyper_web_crawler"
            && action["action"] == "status"
            && let Some(items) = fields.remove("items")
        {
            fields.insert("rows".into(), items);
        }
        fields.insert("toolId".into(), json!(id));
    }
    result
}
pub fn brief(a: &Value, r: &Value) -> Value {
    match a["tool"].as_str() {
        Some("search" | "search_engine") => {
            let mut v = r.clone();
            if let Some(rows) = v["results"].as_array_mut() {
                for row in rows {
                    if row["ref"].is_string()
                        && row["url"].as_str().is_some_and(|s| s.len() > 140)
                        && let Ok(url) = crate::services::public_url(row["url"].as_str().unwrap())
                    {
                        row["host"] = json!(url.host_str());
                        row.as_object_mut().unwrap().remove("url");
                    }
                }
            }
            v
        }
        Some("research_plan") if r["saved"] == true => {
            json!({"key":r["key"],"saved":true,"novel":r["novel"],"citation":r["citation"],"conflict":r["conflict"]})
        }
        _ => r.clone(),
    }
}

// Only the copy sent to the next model request is shortened. Keep keys,
// relationships and version references so cite(key) can retrieve the evidence.
pub(crate) fn compact_plan(a: &Value, r: &mut Value) {
    if a["tool"] != "research_plan" || !r["error"].is_null() {
        return;
    }
    if a["action"] == "status" && matches!(a["section"].as_str(), None | Some("records" | "graph"))
    {
        if let Some(rows) = r["records"].as_array_mut() {
            for row in rows {
                let Some(map) = row.as_object_mut() else {
                    continue;
                };
                let text = map
                    .get("name")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .or_else(|| map.get("text").and_then(Value::as_str))
                    .unwrap_or_default()
                    .chars()
                    .take(110)
                    .collect::<String>();
                map.retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "key"
                            | "action"
                            | "from"
                            | "to"
                            | "role"
                            | "versionId"
                            | "resolvedBy"
                            | "review"
                    )
                });
                map.insert("text".into(), json!(text));
            }
        }
    } else if a["action"] != "cite"
        && (r["saved"] == true || r["duplicate"] == true)
        && let Some(c) = r["citation"].as_object_mut()
    {
        c.retain(|k, _| {
            matches!(
                k.as_str(),
                "key" | "action" | "versionId" | "review" | "from" | "to" | "role"
            )
        });
    }
}

// Called only after the inspector, checkpoints and research store have the
// original result. Offsets use Unicode scalar values, as in crawler::segment.
pub fn compact(a: &Value, r: &mut Value, allowance: usize) {
    if !r["error"].is_null() {
        return;
    }
    let window = allowance.clamp(320, 1600);
    match a["tool"].as_str() {
        Some("search" | "search_engine") => {
            if let Some(rows) = r["results"].as_array_mut() {
                let limit = (window / rows.len().max(1)).min(100);
                for row in rows {
                    for field in ["description", "snippet"] {
                        if let Some(s) = row[field].as_str()
                            && s.chars().nth(limit).is_some()
                        {
                            row[field] =
                                json!(s.chars().take(limit).chain(['…']).collect::<String>());
                        }
                    }
                }
            }
        }
        Some("hyper_web_crawler") => {
            if let Some(pages) = r["pages"].as_array_mut() {
                let limit = (window / pages.len().max(1)).max(150);
                for page in pages {
                    if !page["versionId"].is_null()
                        && let Some(text) = page["excerpt"].as_str()
                    {
                        let n = text.chars().count().min(limit);
                        let longer = text.chars().nth(n).is_some()
                            || page["length"].as_u64().unwrap_or_default() > n as u64;
                        if longer {
                            page["excerpt"] = json!(text.chars().take(n).collect::<String>());
                            page["nextOffset"] = json!(n);
                            page["truncated"] = json!(true);
                        }
                    }
                }
            }
            if r["versionId"].is_null() {
                return;
            }
            let Some(text) = r["text"].as_str() else {
                return;
            };
            let length = text.chars().count();
            if length <= window {
                return;
            }
            let offset = r["offset"].as_u64().unwrap_or_default() as usize;
            if a["action"] == "passage" && r["found"] == true {
                let base = r["textOffset"].as_u64().unwrap_or_default() as usize;
                let size = a["query"]
                    .as_str()
                    .unwrap_or_default()
                    .trim()
                    .chars()
                    .count();
                let start = offset
                    .saturating_sub(base)
                    .saturating_sub(window.saturating_sub(size) / 2)
                    .min(length - window);
                r["text"] = json!(text.chars().skip(start).take(window).collect::<String>());
                r["textOffset"] = json!(base + start);
                // offset and nextOffset are match positions for passage search.
            } else if a["action"] == "read" {
                r["text"] = json!(text.chars().take(window).collect::<String>());
                r["nextOffset"] = json!(offset + window);
            } else {
                return;
            }
            r["truncated"] = json!(true);
        }
        _ => {}
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_research_preserves_review_keys_pagination_and_full_cite_answers() {
        let a = json!({"tool":"research_plan","action":"status","section":"graph"});
        let row = json!({"action":"relationship","key":"rel","from":"one","to":"two","role":"member_of","versionId":7,"quote":"Exact body","text":"λ".repeat(120)});
        let original = json!({"total":21,"records":[row],"nextOffset":10});
        let mut shown = brief(&a, &original);
        compact_plan(&a, &mut shown);
        assert_eq!(shown["nextOffset"], 10);
        assert_eq!(shown["records"][0]["text"], "λ".repeat(110));
        assert_eq!(shown["records"][0]["to"], "two");
        assert_eq!(shown["records"][0]["versionId"], 7);
        assert!(shown["records"][0].get("quote").is_none());
        assert_eq!(original["records"][0]["quote"], "Exact body");
        let mut conflicts = original.clone();
        compact_plan(
            &json!({"tool":"research_plan","action":"status","section":"conflicts"}),
            &mut conflicts,
        );
        assert_eq!(conflicts, original);
        let mut save = json!({"saved":true,"citation":row,"conflict":{"key":"other"}});
        let before = save.clone();
        compact_plan(&json!({"tool":"research_plan","action":"cite"}), &mut save);
        assert_eq!(save, before);
        compact_plan(
            &json!({"tool":"research_plan","action":"relationship"}),
            &mut save,
        );
        assert_eq!(save["conflict"], before["conflict"]);
        assert_eq!(save["citation"]["key"], "rel");
        assert!(save["citation"].get("quote").is_none());
    }
    #[test]
    fn catalog_search_preserves_links_and_returns_resolvable_match_ids() {
        for (key, id) in [
            ("search", "builtin-search-google"),
            ("search_engine", "builtin-search-engine"),
        ] {
            let mut session = Session::default();
            let url = format!("https://example.org/{}", "a".repeat(180));
            let action = json!({"tool":key,"query":"example"});
            let mut original = json!({"results":[{"title":"Example","url":url}],"next":20});
            session.annotate(&action, &mut original);
            let reply = catalog_reply(id, &action, original.clone());
            assert_eq!(reply["toolId"], id);
            assert_eq!(reply["next"], 20);
            assert_eq!(reply["matches"][0]["url"], url);
            assert_eq!(original["results"][0]["ref"], "page-1");
            assert!(reply.get("results").is_none());
            let mut open = json!({"tool":"open_page","url":reply["matches"][0]["id"]});
            session.resolve(&mut open).unwrap();
            assert_eq!(open["url"], url);
            assert_eq!(
                catalog_reply(id, &action, json!({"results":[]}))["matches"],
                json!([])
            );
            let error = catalog_reply(id, &action, json!({"error":"Cancelled."}));
            assert_eq!(error["error"], "Cancelled.");
            assert!(error.get("matches").is_none());
        }
    }
    #[test]
    fn references_do_not_authorize_an_address() {
        let mut session = Session::default();
        let url = "https://example.org/long/".to_string() + &"x".repeat(160);
        let mut result = json!({"results":[{"url":url,"title":"Article"}]});
        let action = json!({"tool":"search","query":"public"});
        session.annotate(&action, &mut result);
        let shown = brief(&action, &result);
        assert_eq!(shown["results"][0]["ref"], "page-1");
        assert!(shown["results"][0].get("url").is_none());
        assert_eq!(result["results"][0]["url"], url);
        let mut page = json!({"tool":"open_page","url":"page-1"});
        assert!(Session::default().resolve(&mut page).is_err());
        session.resolve(&mut page).unwrap();
        assert_eq!(page["url"], url);
        let scope = Scope {
            tools: vec!["open_page".into()],
            ..Default::default()
        };
        assert_eq!(
            crate::services::extra(&scope, &[], &page).unwrap_err(),
            "Source URL not authorized."
        );
        let mut paths = json!({"tool":"hyper_web_crawler","action":"crawl","urls":["page-1"]});
        session.resolve(&mut paths).unwrap();
        assert_eq!(paths["urls"][0], url);
    }
    #[test]
    fn only_fresh_read_decisions_can_recover() {
        let mut session = Session::default();
        let scope = Scope {
            tools: vec!["search".into(), "save_page".into()],
            ..Default::default()
        };
        let mut search = json!({"tool":"search","query":"public"});
        assert!(!session.correction(&scope, &json!({"tool":"save_page"}), "Error"));
        assert!(!session.correction(&scope, &json!({"tool":"open_page"}), "Error"));
        assert!(session.correction(&scope, &search, "Google requires verification."));
        assert!(!session.correction(&scope, &search, "Google requires verification."));
        search["query"] = json!("alternate");
        assert!(session.resolve(&mut search).is_err());
        let read = json!({"tool":"open_page","url":"https://example.org/"});
        assert!(!session.observe(&read, &json!({"text":"a","checked":1}), 1, &mut 0));
        assert!(!session.observe(&read, &json!({"text":"b","checked":2}), 1, &mut 0));
        assert!(session.observe(&read, &json!({"text":"a","checked":3}), 1, &mut 0));
    }
}

#[cfg(test)]
#[test]
fn adaptive_feedback_keeps_original_results_and_paging() {
    let url = "https://example.org/page";
    let a = json!({"tool":"search_engine"});
    let original = json!({"results":[{"url":url,"description":"é".repeat(212),"ref":"page-1","quote":"exact"}]});
    let mut shown = brief(&a, &original);
    compact(&a, &mut shown, 500);
    assert_eq!(
        shown["results"][0]["description"],
        format!("{}…", "é".repeat(100))
    );
    for k in ["url", "quote", "ref"] {
        assert_eq!(shown["results"][0][k], original["results"][0][k]);
    }
    assert_eq!(original["results"][0]["description"], "é".repeat(212));
    let mut result = json!({"pages":[{"versionId":23,"excerpt":"🚀".repeat(480),"url":url},{"versionId":24,"excerpt":"short"}]});
    let mut a = json!({"tool":"hyper_web_crawler","action":"crawl"});
    compact(&a, &mut result, 320);
    assert_eq!(result["pages"][0]["nextOffset"], 160);
    assert_eq!(result["pages"][0]["excerpt"], "🚀".repeat(160));
    assert!(result["pages"][1].get("nextOffset").is_none());
    a["action"] = json!("read");
    let mut text = json!({"offset":97,"versionId":2,"text":"é".repeat(800)});
    compact(&a, &mut text, 320);
    assert_eq!(text["nextOffset"], 417);
    let mut hit = json!({"versionId":2,"found":true,"offset":490,"textOffset":140,"text":format!("{}word{}","é".repeat(350),"ß".repeat(640)),"nextOffset":1620});
    a["action"] = json!("passage");
    a["query"] = json!("word");
    compact(&a, &mut hit, 320);
    assert_eq!(hit["textOffset"], 332);
    assert_eq!(hit["offset"], 490);
    assert_eq!(hit["nextOffset"], 1620);
    assert_eq!(
        hit["text"]
            .as_str()
            .unwrap()
            .chars()
            .skip(158)
            .take(4)
            .collect::<String>(),
        "word"
    );
}

#[test]
fn new_read_coverage_resets_repair_budget_without_counting_overlaps() {
    let mut f = Session::default();
    let mut budget = 2;
    let mut a =
        json!({"tool":"project_files","action":"read","connection":"a","path":"./one","offset":0});
    let mut r = json!({"version":"v1","text":"é🌿A"});
    assert!(!f.observe(&a, &r, 1, &mut budget));
    assert_eq!(budget, 0);
    budget = 1;
    a["offset"] = json!(2);
    a["path"] = json!("one");
    r["text"] = json!("A");
    assert!(f.observe(&a, &r, 1, &mut budget));
    assert_eq!(budget, 1);
    a["offset"] = json!(3);
    r["text"] = json!("BC");
    assert!(!f.observe(&a, &r, 1, &mut budget));
    assert_eq!(budget, 0);
    a["offset"] = json!(1);
    r["text"] = json!("🌿AB");
    assert!(f.observe(&a, &r, 1, &mut budget));
    for key in ["connection", "workspaceId", "path"] {
        a[key] = json!("another");
        assert!(!f.observe(&a, &r, 1, &mut budget));
    }
    r["version"] = json!("v2");
    assert!(!f.observe(&a, &r, 1, &mut budget));
    a["offset"] = json!(999);
    r["text"] = json!("");
    assert!(f.observe(&a, &r, 1, &mut budget));
}

#[test]
fn source_progress_ignores_regrouping_and_search_ref_changes() {
    let mut f = Session::default();
    let crawl = json!({"tool":"hyper_web_crawler","action":"crawl"});
    let p = json!({"url":"https://example.org/a","versionId":1});
    let q = json!({"url":"https://example.org/b","versionId":1});
    let mut budget = 0;
    assert!(!f.observe(&crawl, &json!({"pages":[p,q]}), 2, &mut budget));
    assert!(!f.observe(&crawl, &json!({"cachedSources":[q]}), 2, &mut budget));
    assert!(f.observe(&crawl, &json!({"pages":[p],"pending":3}), 2, &mut budget));
    budget = 1;
    assert!(!f.observe(
        &crawl,
        &json!({"pages":[{"url":p["url"],"versionId":2}]}),
        2,
        &mut budget
    ));
    assert_eq!(budget, 0);
    let search = json!({"tool":"search","query":"first"});
    assert!(!f.observe(
        &search,
        &json!({"results":[{"url":"https://example.org","ref":"page-1"}]}),
        1,
        &mut budget
    ));
    assert!(f.observe(
        &json!({"tool":"search","query":"second"}),
        &json!({"results":[{"url":"https://example.org","ref":"page-2"}]}),
        1,
        &mut budget
    ));
}

#[test]
fn ledger_rewording_and_receipt_counters_do_not_restore_repairs() {
    let mut f = Session::default();
    let mut budget = 0;
    let a = json!({"tool":"run_progress","action":"status"});
    let status = |n| json!({"ledger":{},"required":["verify"],"totalToolCalls":n,"receipts":[{"toolId":"calculate","call":n}]});
    assert!(!f.observe(&a, &status(2), 1, &mut budget));
    assert!(f.observe(&a, &status(7), 1, &mut budget));
    let record = json!({"tool":"run_progress","action":"record"});
    let note = |status: &str, word: &str, calls: [usize; 2]| json!({"recorded":{"key":"verify","status":status,"calls":calls,"note":word}});
    assert!(!f.observe(
        &record,
        &note("in-progress", "started", [2, 7]),
        1,
        &mut budget
    ));
    budget = 1;
    assert!(f.observe(
        &record,
        &note("in-progress", "changed text", [7, 2]),
        1,
        &mut budget
    ));
    assert_eq!(budget, 1);
    assert!(!f.observe(&record, &note("supported", "done", [2, 7]), 1, &mut budget));
    assert_eq!(budget, 0);
}

#[test]
fn markdown_downloads_resolve_only_this_request_and_never_expand_plain_commands() {
    use crate::{
        capabilities::Definition,
        python_tools::{MARKDOWN, download_inputs},
    };
    let mut scope = Scope {
        tools: vec!["md".into(), "search_engine".into(), "other".into()],
        ..Default::default()
    };
    scope.grants.commands = vec![
        Definition {
            id: "md".into(),
            template: MARKDOWN.into(),
            ..Default::default()
        },
        Definition {
            id: "other".into(),
            ..Default::default()
        },
    ];
    let url = "https://example.org/article";
    *scope.grants.downloads.get_mut() = download_inputs("See [doc](https://example.org/guide).");
    let mut session = Session::default();
    let mut result = json!({"results":[{"url":url}]});
    scope
        .grants
        .search_matches(result["results"].as_array().unwrap());
    session.annotate(&json!({"tool":"search_engine"}), &mut result);
    let mut a = json!({"tool":"md","input":"page-1"});
    assert!(Session::default().resolve_for(&scope, &mut a).is_err());
    session.resolve_for(&scope, &mut a).unwrap();
    assert_eq!(a["input"], url);
    a["input"] = json!("https://example.org/guide");
    session.resolve_for(&scope, &mut a).unwrap();
    let unrelated = "https://example.org/unrelated";
    scope.grants.discovered.get_mut().push(unrelated.into());
    a["input"] = json!(unrelated);
    assert!(session.resolve_for(&scope, &mut a).is_err());
    assert!(
        crate::services::extra(&scope, &[], &a)
            .unwrap_err()
            .contains("returned by search")
    );
    a = json!({"tool":"other","input":"page-1"});
    session.resolve_for(&scope, &mut a).unwrap();
    assert_eq!(a["input"], "page-1");
    scope.tools.retain(|k| k != "search_engine");
    session
        .resolve_for(&scope, &mut json!({"tool":"md","input":unrelated}))
        .unwrap();
}
