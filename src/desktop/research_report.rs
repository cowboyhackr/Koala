//! Only the selected model chooses citations. Verify each key against a
//! successful Research Plan receipt and the still-authorized document version.
use crate::{capabilities::Grants, comparison, research::Library, research_plan, store::Result};
use regex::Regex;
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

pub const COLLECT: &str = "An empty Research Plan is a valid starting point. No prior finding or citation is required to search. Before reporting, choose one permitted tool action at a time. If the task permits public research and a search tool is enabled, you may search, read a relevant source, then save an exact quote from the returned version with Research Plan. Follow all task restrictions. If no authorized path remains, explain the specific obstacle in a blocked response.";
pub const INSTRUCTIONS: &str = "Citation keys are required only for the final report. Return that report as [[key]] tokens separated by spaces in the desired order. In Enforced JSON put these tokens and any STOP reason in the answer string. Select keys returned by successful Research Plan finding, claim, relationship, link or cite action in this turn or the earlier citations in this scope. Search hits and candidate passages are leads only. If blocked without a citation, return {\"blocked\":\"specific reason\"}.";
pub const GROWTH: &str = "Review the evidence for new people and relationships. If the evidence does not support a change, append STOP and a concrete reason of at most 2400 characters in at least six words after the citation keys. Do not add unsupported records.";
#[derive(Default)]
struct Baseline {
    people: BTreeSet<String>,
    links: BTreeSet<String>,
    verified: BTreeSet<String>,
}
impl Baseline {
    fn new(lib: &Library) -> Self {
        Self {
            people: lib.people.keys().cloned().collect(),
            links: lib.links.keys().cloned().collect(),
            verified: lib
                .links
                .iter()
                .filter(|(_, v)| v.confirmed)
                .map(|(k, _)| k.clone())
                .collect(),
        }
    }
    fn compare(&self, lib: &Library, remaining: u32) -> Value {
        let new_people = lib
            .people
            .keys()
            .filter(|k| !self.people.contains(*k))
            .count();
        let new_links = lib
            .links
            .keys()
            .filter(|k| !self.links.contains(*k))
            .count();
        let verified = lib
            .links
            .iter()
            .filter(|(k, v)| v.confirmed && !self.verified.contains(*k))
            .count();
        json!({"newPeople":new_people,"newLinks":new_links,"verifiedLinks":verified,
            "expanded":new_people+new_links+verified>0,"remaining":remaining})
    }
}
pub struct Report {
    before: Option<Baseline>,
    receipts: BTreeMap<String, Value>,
}
fn plain(text: &str) -> String {
    let mut s = String::new();
    for c in text
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
    {
        if "\\`*_{}[]()<>#!|".contains(c) {
            s.push('\\');
        }
        s.push(c);
    }
    s
}
fn valid_reason(s: &str) -> bool {
    static GAP: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)\b(empty results?|rejected|unsupported|unavailable|blocked|denied|limited|limit|exhausted|conflict\w*|missing|insufficient|inaccessible|failed|unverified|inconclusive|no|cannot|unable|could not|did not|requires?)\b").unwrap()
    });
    let lower = s.to_lowercase();
    lower.chars().count() <= 2400
        && lower.split_whitespace().count() >= 6
        && GAP.is_match(s)
        && ![
            "explain which records",
            "specific reason",
            "[[",
            "https:",
            "http:",
        ]
        .iter()
        .any(|x| lower.contains(x))
}
impl Report {
    pub fn start(g: &Grants) -> Self {
        Self {
            before: if g.assess_tree {
                g.family.borrow().as_ref().map(Baseline::new)
            } else {
                None
            },
            receipts: g
                .prior_citations
                .iter()
                .filter_map(|r| Some((r["key"].as_str()?.to_owned(), r.clone())))
                .collect(),
        }
    }
    pub fn observe(&mut self, action: &Value, result: &Value) {
        if action["tool"] == "research_plan"
            && result.get("error").is_none()
            && let Some(key) = result["citation"]["key"].as_str()
        {
            self.receipts.insert(key.into(), result["citation"].clone());
        }
    }
    pub fn check(&self, g: &Grants, text: &str, remaining: u32, log: &mut Value) -> Result<String> {
        if g.citation_report && self.receipts.is_empty() && remaining > 0 {
            return Err(format!(
                "No verified citation keys are available yet. {remaining} tool calls remain. {COLLECT}"
            ));
        }
        let mut body = text.trim();
        let mut reason = None;
        if let Some(before) = &self.before {
            static STOP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\s+STOP\s+").unwrap());
            let lib = g.family.borrow();
            let mut change = before.compare(lib.as_ref().ok_or("Tree unavailable.")?, remaining);
            if let Some(found) = STOP.find(body) {
                reason = Some(body[found.end()..].trim());
                body = body[..found.start()].trim();
            }
            if change["expanded"] != true {
                if let Some(r) = reason.filter(|r| valid_reason(r)) {
                    change["reason"] = json!(r);
                } else {
                    log["treeAssessment"] = change;
                    return Err(format!(
                        "No tree growth. {remaining} tool calls remain. {GROWTH}"
                    ));
                }
            } else {
                reason = None;
            }
            log["treeAssessment"] = change;
        }
        let mut paragraphs = vec![];
        let mut keys = vec![];
        let map = g.notebook.borrow();
        let docs = g.sources.borrow();
        for token in body.split_whitespace() {
            if keys.len() >= 100 {
                return Err("Select at most 100 citations.".into());
            }
            let key = token
                .strip_prefix("[[")
                .and_then(|s| s.strip_suffix("]]"))
                .unwrap_or_default();
            let Some(saved) = self.receipts.get(key) else {
                if self.receipts.is_empty() {
                    return Err(INSTRUCTIONS.into());
                }
                return Err(format!(
                    "{INSTRUCTIONS} Available keys are {}.",
                    self.receipts
                        .keys()
                        .take(100)
                        .cloned()
                        .collect::<Vec<_>>()
                        .join(", ")
                ));
            };
            let record = research_plan::citation(&map, &docs, key)?;
            if ["versionId", "version", "url", "text", "quote", "action"]
                .iter()
                .any(|k| saved[*k] != record[*k])
            {
                return Err("Source changed. Cite the current version again.".into());
            }
            paragraphs.push(format_record(
                &map,
                record,
                research_plan::doc(&docs, record)?,
            )?);
            keys.push(key);
        }
        if keys.is_empty() {
            return Err(INSTRUCTIONS.into());
        }
        log["reportedCitations"] = json!(keys);
        if let Some(r) = reason {
            paragraphs.push(plain(r));
        }
        Ok(paragraphs.join("\n\n"))
    }
}

fn format_record(map: &research_plan::Records, r: &Value, doc: &Value) -> Result<String> {
    let get = |key: &str| r[key].as_str().unwrap_or_default();
    let mut warning = String::new();
    if comparison::subject(r).is_some() {
        let groups = comparison::grouped(map, r);
        let review = comparison::review(&groups, r);
        warning = format!("**{review}** ");
        if review == "Conflicting evidence" {
            if let Some(resolved) = map.values().find(|q| {
                q["action"] == "question"
                    && q["resolvedBy"] == r["key"]
                    && q["conflict"].is_object()
            }) {
                warning = format!(
                    "**Conflict reviewed** {} — ",
                    plain(resolved["reason"].as_str().unwrap_or_default())
                );
            } else {
                let choices = groups
                    .iter()
                    .take(10)
                    .filter_map(|x| x["value"].as_str())
                    .map(plain)
                    .collect::<Vec<_>>()
                    .join(" / ");
                warning.push_str(&format!("{choices} — "));
            }
        }
    }
    if doc["url"] != r["url"]
        || r["version"]
            != json!(crate::engine::version(
                doc["text"].as_str().unwrap_or_default()
            ))
    {
        return Err("Cite the correct document version.".into());
    }
    let url = crate::services::public_url(get("url"))?;
    let mut source = plain(if get("title").trim().is_empty() {
        url.host_str().unwrap_or_default()
    } else {
        get("title")
    });
    if let Some(page) = doc["page"].as_u64() {
        source.push_str(&format!(", page {page}"));
    }
    if matches!(
        doc["method"].as_str(),
        Some("ocr" | "browser-ocr" | "vision-table" | "handwriting")
    ) {
        source.push_str(" (OCR)");
    }
    let href = url.as_str().replace('(', "%28").replace(')', "%29");
    Ok(format!(
        "{warning}{} [{source}]({href})\n\n> {}",
        plain(get("text")),
        plain(get("quote"))
    ))
}
pub fn summary(events: &[Value]) -> Option<String> {
    let v = events.iter().rev().find_map(|e| e.get("treeAssessment"))?;
    Some(format!(
        "New people {} · New relationships {} · Newly confirmed relationships {}",
        v["newPeople"].as_u64()?,
        v["newLinks"].as_u64()?,
        v["verifiedLinks"].as_u64()?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{crawler, engine, store::Scope, tests::answer_fixture};
    const PASSAGE: &str = "The bound volume was deposited in 1912.";
    fn grant() -> Grants {
        let grant = Grants {
            citation_report: true,
            assess_tree: true,
            ..Default::default()
        };
        grant.family.replace(Some(Library::default()));
        grant.sources.borrow_mut().push(json!({"url":"https://example.org/book(2)","text":PASSAGE,"method":"ocr","page":3,"title":"[Book]"}));
        grant
    }
    fn finding(g: &Grants) -> Value {
        json!({"tool":"research_plan","action":"finding","versionId":crawler::version_id(&g.sources.borrow()[0]),"key":"volume","text":"Register *year*","quote":PASSAGE})
    }
    #[test]
    fn initial_agent_report_rules_are_scoped_to_the_saved_configuration() {
        use crate::store::{Agent, Message, Store};
        let mut data = Store::default();
        data.agents.push(
            Agent {
                id: "r".into(),
                kind: "Research".into(),
                name: "Index".into(),
                instructions: "Review records".into(),
                tools: vec!["research_plan".into()],
                ..Default::default()
            }
            .into(),
        );
        data.new_chat(String::new(), "r".into());
        data.chats[0]
            .messages
            .push(Message::new("user", "Review the index.".into()));
        let scope = data.scoped(&data.chats[0]).unwrap();
        assert!(scope.grants.citation_report && !scope.grants.assess_tree);
        assert!(scope.instructions.iter().any(|v| v == COLLECT));
        data.ext.plans.insert(
            "r".into(),
            serde_json::from_value(json!({"enabled":true,"root":"Morgan"})).unwrap(),
        );
        let scope = data.scoped(&data.chats[0]).unwrap();
        assert!(scope.grants.assess_tree && scope.grants.plan.is_some());
        assert!(scope.instructions.iter().any(|v| v == GROWTH));
        data.chats[0]
            .messages
            .push(Message::new("assistant", "Report".into()));
        data.chats[0]
            .messages
            .push(Message::new("user", "Explain the evidence.".into()));
        let followup = data.scoped(&data.chats[0]).unwrap();
        assert!(!followup.grants.citation_report && !followup.grants.assess_tree);
        assert!(followup.grants.plan.is_none());
        assert!(
            !followup
                .instructions
                .iter()
                .any(|v| v.contains("Research preferences"))
        );
        assert!(followup.tools.iter().any(|t| t == "research_plan"));
        assert!(
            !followup
                .instructions
                .iter()
                .any(|v| v == GROWTH || v == COLLECT)
        );
    }
    #[test]
    fn only_authorized_prior_receipts_supply_citation_keys() {
        use crate::store::Chat;
        let g = grant();
        let action = finding(&g);
        let result = research_plan::run(&g, &action).unwrap();
        let mut run = Chat {
            agent: "one".into(),
            events: vec![
                json!({"action":{"tool":"open_page"},"result":g.sources.borrow()[0]}),
                json!({"action":action,"result":result}),
            ],
            ..Default::default()
        };
        let check = |run: &Chat, owner: &str| {
            let mut restored = Grants::default();
            crawler::restore(
                std::slice::from_ref(run),
                &Chat {
                    agent: owner.into(),
                    ..Default::default()
                },
                &mut restored,
            );
            Report::start(&restored).check(&restored, "[[volume]]", 0, &mut json!({}))
        };
        assert!(check(&run, "one").is_ok());
        assert!(check(&run, "two").is_err());
        run.events[1]["result"]["error"] = json!("Unable to save");
        assert!(check(&run, "one").is_err());
        run.events[1]["result"]
            .as_object_mut()
            .unwrap()
            .remove("error");
        run.events[0]["scope"] = json!("legacy");
        assert!(check(&run, "one").is_err());
    }
    #[test]
    fn counts_confirmations_not_other_edits() {
        let mut lib = crate::family::fixture();
        let first = Baseline::new(&lib);
        lib.revision += 1;
        assert_eq!(first.compare(&lib, 0)["expanded"], false);
        lib.links.get_mut("e2").unwrap().confirmed = true;
        assert_eq!(first.compare(&lib, 0)["verifiedLinks"], 1);
        let person = lib.people.remove("p1").unwrap();
        lib.people.insert("other".into(), person);
        assert_eq!(first.compare(&lib, 0)["newPeople"], 1);
    }
    #[test]
    fn checks_reject_changed_documents_unseen_keys_and_vague_reasons() {
        let g = grant();
        let mut r = Report::start(&g);
        let action = finding(&g);
        let result = research_plan::run(&g, &action).unwrap();
        let ok = "[[volume]] STOP The register has no entries naming relatives.";
        let check = |r: &Report, input| r.check(&g, input, 2, &mut json!({}));
        assert!(check(&r, ok).is_err());
        r.observe(&action, &result);
        for input in [
            "[[volume]]",
            "[[volume]] STOP cannot continue",
            "[[other]] STOP No relationship appears in the original document.",
            "[[volume]] STOP No match in the available index https://example.org",
        ] {
            assert!(check(&r, input).is_err(), "{input}");
        }
        assert!(check(&r, ok).unwrap().contains("page 3 (OCR)"));
        g.notebook.borrow_mut().get_mut("volume").unwrap()["quote"] = json!("deposited in 1912.");
        assert!(check(&r, ok).is_err());
        g.notebook
            .borrow_mut()
            .insert("volume".into(), result["citation"].clone());
        g.sources.borrow_mut().clear();
        assert!(check(&r, ok).is_err());
    }
    #[test]
    fn premature_report_returns_to_the_model_for_an_authorized_action() {
        let mut g = grant();
        g.assess_tree = false;
        let action = finding(&g);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for i in 0..3 {
                answer_fixture(&listener, |body| {
                    assert_eq!(body["model"], "selected");
                    match i {
                        0 => json!({"error":"No prior evidence"}).to_string(),
                        1 => {
                            let messages = body["messages"].as_array().unwrap();
                            let last = messages.last().unwrap();
                            assert_eq!(last["role"], "user");
                            assert!(last["content"].as_str().unwrap().contains(COLLECT));
                            assert!(messages.iter().all(|m| m["role"] != "tool"));
                            action.to_string()
                        }
                        _ => "[[volume]]".into(),
                    }
                });
            }
        });
        let task = engine::Task {
            server,
            body: json!({"model":"selected","messages":[],"stream":true}),
            owner: "test".into(),
            scope: Scope {
                grants: g,
                tools: vec!["research_plan".into()],
                steps: 1,
                minutes: 1,
                ..Default::default()
            },
            connections: vec![],
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        task.run(&tx, Default::default()).unwrap();
        worker.join().unwrap();
        let mut checks = vec![];
        let mut text = String::new();
        while let Ok(event) = rx.try_recv() {
            match event {
                engine::Event::Decision(v)
                    if v.get("reportedCitations").is_some() || v.get("reportError").is_some() =>
                {
                    checks.push(v)
                }
                engine::Event::Final(s) => text = s,
                _ => {}
            }
        }
        assert_eq!(checks.len(), 2);
        assert!(checks[0]["reportError"].is_string());
        assert_eq!(checks[1]["reportedCitations"], json!(["volume"]));
        assert!(text.contains(PASSAGE));
    }
    #[test]
    fn unsupported_first_answer_returns_to_search_then_an_independent_record() {
        let mut g = grant();
        g.agent_run = true;
        g.assess_tree = false;
        g.policy.format = "Enforced JSON".into();
        g.engines = crate::search::defaults();
        let health = g.search_health.clone();
        let action = finding(&g);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for i in 0..4 {
                answer_fixture(&listener, |body| {
                    assert_eq!(body["model"], "selected");
                    let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
                        .as_str()
                        .unwrap();
                    match i {
                        0 => json!({"answer":"Cannot identify the person because the dates disagree."}).to_string(),
                        1 => {
                            assert!(last.contains("No operation has run") && last.contains("Brave"));
                            assert!(!body.to_string().contains("dates disagree"));
                            // Simulate an outage only after the model sees the provider.
                            health
                                .request::<()>(Some("Brave"), || {
                                    Err("HTTP 503. Search provider returned no usable document.".into())
                                })
                                .unwrap_err();
                            json!({"tool":"search_engine","engine":"Brave","query":"Municipal registry"}).to_string()
                        },
                        2 => {
                            assert!(last.contains("changeApproach"));
                            action.to_string()
                        },
                        _ => json!({"answer":"[[volume]]"}).to_string()
                    }
                });
            }
        });
        let task = engine::Task {
            server,
            owner: "fixture".into(),
            connections: vec![],
            paused: Default::default(),
            body: json!({"model":"selected","messages":[{"role":"user","content":"Research the registry."}],"stream":true}),
            scope: Scope {
                grants: g,
                tools: vec!["research_plan".into(), "search_engine".into()],
                steps: 2,
                minutes: 1,
                ..Default::default()
            },
        };
        let (tx, rx) = async_channel::unbounded();
        task.run(&tx, Default::default()).unwrap();
        worker.join().unwrap();
        let mut tools = vec![];
        let mut checks = 0;
        let mut report = String::new();
        while let Ok(e) = rx.try_recv() {
            match e {
                engine::Event::Decision(v) if v["reconsider"].is_string() => checks += 1,
                engine::Event::Tool(v, _) => tools.push(v["action"]["tool"].clone()),
                engine::Event::Final(s) => report = s,
                _ => {}
            }
        }
        assert_eq!(checks, 1);
        assert_eq!(tools, vec![json!("search_engine"), json!("research_plan")]);
        assert!(report.contains(PASSAGE));
    }
    #[test]
    fn collection_advice_respects_remaining_calls_and_followups() {
        let mut g = grant();
        g.assess_tree = false;
        for (initial, remaining, expected) in [(true, 1, true), (true, 0, false), (false, 1, false)]
        {
            g.citation_report = initial;
            let error = Report::start(&g)
                .check(&g, "[[unknown]]", remaining, &mut json!({}))
                .unwrap_err();
            assert_eq!(error.contains(COLLECT), expected);
        }
    }
    #[test]
    fn model_revises_an_empty_tree_report_using_a_successful_saved_citation() {
        let mut g = grant();
        g.policy.format = "Enforced JSON".into();
        let action = finding(&g);
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for i in 0..3 {
                answer_fixture(&listener, |body| {
                    assert_eq!(body["model"], "selected");
                    match i {
                        0 => action.to_string(),
                        1 => json!({"answer":"[[volume]]"}).to_string(),
                        _ => {
                            assert!(body.to_string().contains("No tree growth"));
                            json!({"answer":"[[volume]] STOP No relatives were named in the original register."}).to_string()
                        }
                    }
                });
            }
        });
        let task = engine::Task {
            server,
            body: json!({"model":"selected","messages":[],"stream":true}),
            owner: "test".into(),
            scope: Scope {
                grants: g,
                tools: vec!["research_plan".into()],
                steps: 1,
                minutes: 1,
                ..Default::default()
            },
            connections: vec![],
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        task.run(&tx, Default::default()).unwrap();
        worker.join().unwrap();
        let mut text = String::new();
        let mut checks = vec![];
        while let Ok(event) = rx.try_recv() {
            match event {
                engine::Event::Decision(v) if v["treeAssessment"].is_object() => checks.push(v),
                engine::Event::Final(s) => text = s,
                _ => {}
            }
        }
        assert_eq!(checks.len(), 2);
        assert!(checks[0]["reportError"].is_string());
        assert_eq!(checks[1]["reportedCitations"], json!(["volume"]));
        assert_eq!(checks[1]["treeAssessment"]["remaining"], 0);
        assert!(
            text.contains(PASSAGE)
                && text.contains("book%282%29")
                && text.contains("No relatives")
                && !text.contains("STOP")
        );
    }
}
