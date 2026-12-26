//! The model chooses each operation. Only authorized tool receipts can
//! supply a passage. The original result stays in the run inspector.
use crate::{capabilities::Grants, crawler, research_plan, store::Scope};
use serde_json::{Value, json};

fn enabled(s: &Scope, key: &str) -> bool {
    s.tools.iter().any(|t| t == key)
}

pub fn choices(s: &Scope) -> String {
    let mut options = vec![];
    if enabled(s, "search_engine") && !s.grants.engines.is_empty() {
        let engines: Vec<_> = s
            .grants
            .engines
            .iter()
            .filter(|e| s.grants.search_health.available(Some(&e.name)))
            .map(|e| e.name.as_str())
            .collect();
        if engines.is_empty() {
            options.push("All configured engines are temporarily unavailable. Review earlier results or report the blocker.".into());
        } else {
            options.push(format!("search_engine is enabled. Pick one configured engine from {} and supply engine and query.",json!(engines)));
        }
    }
    if enabled(s, "search") && s.grants.search_health.available(None) {
        options.push("search is enabled for Google. Supply query only.".into());
    }
    options.join(" ")
}

pub fn brief(s: &Scope) -> Option<String> {
    let g = &s.grants;
    if !g.citation_report || s.steps == 0 {
        return None;
    }
    let mut prompt = format!(
        "Perform this saved research assignment now.\n{}\nUse the saved facts as leads. Preserve all restrictions. Choose one action per turn. Only a recorded tool result proves that an operation ran.",
        g.research_task
    );
    let options = choices(s);
    if !options.is_empty() {
        prompt.push_str(&format!("\n{options} When public lookup is permitted and evidence is needed, start a real search now. You select the provider unless the task specifies one. Use a short query with a name and a distinguishing place or date. Try spelling variants, related people and different independent sources when necessary. Never claim a provider failed without a receipt."));
    }
    if enabled(s, "research_browser") {
        prompt.push_str("\nRead a promising result with research_browser action open and its page-N ref as url. Check the source, not the snippet.");
    }
    if g.assess_tree {
        prompt.push_str("\nWork outward from the root toward the requested generations on both sides. Compare dates, places and relatives to distinguish people. For each explicit family tie, choose research_plan action kinship with passage, from, to and role. The role describes TO relative to FROM. Review all supported links on a page, then use new relatives as search leads. Do not infer missing generations or merge namesakes. Continue across unresolved branches while useful actions remain.");
    }
    if g.prior_citations.is_empty() && !options.is_empty() {
        prompt.push_str("\nThe first decision is for evidence collection. Conflicting details are separate leads to investigate. Keep identities separate and test one lead at a time. If permitted, choose a search now. Do not write a report or a list of missing proof.");
    }
    if g.policy.format == "Native tools" {
        prompt.push_str("\nUse one native call for your next step.");
    } else {
        prompt.push_str("\nRespond with ONE JSON object only. Select a tool from the schemas, with tool and its arguments at top level. No prose or plan. Use an answer with verified citation keys only for a final report. Use blocked only for a concrete obstacle after checking allowed alternatives.");
    }
    Some(prompt)
}

// Keep a small, per-request index. A passage ID is never authority to
// access another source, and evidence is rechecked at the time of use.
pub fn passages(g: &Grants, a: &Value, r: &Value) -> Vec<Value> {
    if !g.assess_tree || r.get("error").is_some() {
        return vec![];
    }
    let mut versions = vec![];
    match a["tool"].as_str() {
        Some("hyper_web_crawler" | "read_sources") => {
            versions.extend(
                r["pages"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .take(5)
                    .map(crawler::version_id),
            );
        }
        Some("research_browser" | "document" | "census_reader" | "open_page") => {
            versions.extend(r["versionId"].as_u64());
        }
        Some("research_plan") if a["action"] == "extract" => {
            versions.extend(a["versionId"].as_u64())
        }
        _ => return vec![],
    }
    let docs = g.sources.borrow();
    let task = research_plan::fold(&g.research_task);
    let terms = task
        .split_whitespace()
        .filter(|t| t.len() > 3)
        .take(128)
        .collect::<std::collections::HashSet<_>>();
    let mut candidates = Vec::new();
    for version in versions {
        let Ok(doc) = research_plan::doc(&docs, &json!({"versionId":version})) else {
            continue;
        };
        let rows = if a["action"] == "extract" {
            r["records"].as_array().cloned().unwrap_or_default()
        } else {
            research_plan::source_candidates(
                doc["title"].as_str().unwrap_or_default(),
                doc["text"].as_str().unwrap_or_default(),
            )
        };
        for row in rows {
            let Some(q) = row["quote"]
                .as_str()
                .filter(|q| q.len() >= 12 && q.chars().count() <= 1200)
            else {
                continue;
            };
            let ties = row["relationshipSuggestions"]
                .as_array()
                .is_some_and(|l| !l.is_empty());
            if !ties && !row["links"].as_array().is_some_and(|l| !l.is_empty()) {
                continue;
            }
            let folded = research_plan::fold(q);
            let score = folded
                .split_whitespace()
                .filter(|t| terms.contains(t))
                .take(8)
                .count()
                + usize::from(ties) * 3;
            candidates.push((score, version, row));
        }
    }
    candidates.sort_by_key(|v| std::cmp::Reverse(v.0));
    let mut refs = g.passages.borrow_mut();
    candidates.into_iter().take(5).map(|(_,version,row)|{
        let proof=json!({"versionId":version,"quote":row["quote"]});
        let id=format!("p-{}",&blake3::hash(proof.to_string().as_bytes()).to_hex()[..16]);
        refs.insert(id.clone(),proof);
        json!({"passage":id,"versionId":version,"quote":row["quote"],"unverifiedSuggestions":row["relationshipSuggestions"]})
    }).collect()
}

pub fn next(s: &Scope, a: &Value, r: &Value, remaining: u32) -> String {
    if !s.grants.citation_report || s.grants.policy.format == "Native tools" {
        return String::new();
    }
    let mut note = format!("\nRemaining tool calls: {remaining}. ");
    if remaining == 0 {
        note.push_str("Return the final citation keys now or report the specific blocker.");
    } else if r["changeApproach"].is_string() {
        note.push_str(
            "Select a different permitted approach now or explain the remaining blocker.",
        );
    } else if r["requiresUser"] == true {
        note.push_str("This page requires manual access. No accessible evidence was saved from it. Respect the restriction. Consider an independent public source within the assignment.");
    } else if r["results"].as_array().is_some_and(Vec::is_empty) {
        note.push_str("No results for that query. If permitted, simplify the terms, remove restrictive quotes, or try one related name and a place. Use a different authorized source when appropriate.");
    } else if a["tool"] == "research_browser"
        && r["text"].as_str().is_some_and(|s| s.trim().is_empty())
        && r["versionId"].is_null()
    {
        note.push_str("No readable passage was returned. Review available controls or choose another permitted source. Do not cite this page.");
    } else if r.get("error").is_some() {
        note.push_str("Reconsider your query, provider or source within the saved permissions. Respect any access restriction. ");
        note.push_str(&choices(s));
    } else if matches!(a["tool"].as_str(), Some("search" | "search_engine")) {
        note.push_str("Choose a relevant page-N to read or refine the search. Search hits alone cannot be cited.");
    } else if r["privateResearchLeads"]["passages"].is_array() {
        note.push_str("Check the identity and wording. To record one supported link use research_plan action kinship with passage, from, to and role. Copy the passage ID. Never infer from adjacent records.");
    } else if r["citation"]["key"].is_string() {
        note.push_str("Keep the citation key. Review any other supported links and investigate unresolved leads before the final report.");
    } else {
        note.push_str(
            "Check for relevant passages and exact quotes. Continue toward the saved goal.",
        );
    }
    note.push_str(" One JSON decision only.");
    note
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        research::Library,
        store::{Agent, Message, Store},
    };
    #[test]
    fn initial_assignment_names_only_the_current_agents_tools_and_facts() {
        let mut data = Store::default();
        data.system = "Personal chat only".into();
        data.agents.push(
            Agent {
                id: "indexer".into(),
                name: "Indexer".into(),
                kind: "Research".into(),
                goal: "Trace two generations".into(),
                instructions: "Investigate Ari Marsh".into(),
                tools: vec!["research_plan".into(), "search_engine".into()],
                ..Default::default()
            }
            .into(),
        );
        data.new_chat(String::new(), "indexer".into());
        data.chats[0]
            .messages
            .push(Message::new("user", "Run the saved task.".into()));
        let c = &data.chats[0];
        let mut scope = data.scoped(c).unwrap();
        scope.grants.engines = vec![crate::search::Engine {
            name: "Archive".into(),
            url: "https://example.org/q={query}".into(),
        }];
        let body = data.scoped_request(c, &scope).unwrap();
        let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
            .as_str()
            .unwrap();
        assert!(
            last.contains("Ari Marsh")
                && last.contains("Trace two generations")
                && last.contains("Archive")
        );
        assert!(!last.contains("Google") && !body.to_string().contains("Personal chat only"));
        scope.grants.policy.format = "Enforced JSON".into();
        let request = data.scoped_request(c, &scope).unwrap();
        let text = request.to_string();
        assert!(text.contains("Until the first citation") && text.contains("Conflicting details"));
        assert!(!text.contains("Either select a tool"));
        scope.grants.engines.clear();
        assert!(choices(&scope).is_empty());
        scope.steps = 0;
        assert!(brief(&scope).is_none());
        scope.steps = 5;
        scope.grants.citation_report = false;
        assert!(brief(&scope).is_none());
    }
    #[test]
    fn census_contract_follows_the_authorized_endpoint_even_if_renamed() {
        let mut s = Scope {
            tools: vec!["search_engine".into()],
            ..Default::default()
        };
        s.grants.engines = vec![crate::search::Engine {
            name: "Districts".into(),
            url: crate::archives::CENSUS.into(),
        }];
        let schema = crate::capabilities::tool_schema("search_engine", &s);
        let input = schema["query"].as_str().unwrap();
        assert!(input.contains("Districts") && input.contains(crate::archives::CENSUS_INPUT));
        let native = crate::native_schema::function("search_engine", &s, &[]);
        assert_eq!(
            native["function"]["parameters"]["properties"]["query"]["description"],
            input
        );
        let failure = crate::archives::census("Ari Marsh AA", 1, |_| panic!()).unwrap_err();
        assert!(input.contains(&failure));
        s.grants.engines[0].url = "https://example.org/?q={query}".into();
        assert!(
            !crate::capabilities::tool_schema("search_engine", &s)
                .to_string()
                .contains(&failure)
        );
    }

    #[test]
    fn unreadable_sources_and_empty_results_do_not_suggest_citation() {
        let mut s = Scope::default();
        s.grants.citation_report = true;
        let a = json!({"tool":"research_browser","action":"open"});
        assert!(next(&s, &a, &json!({"text":""}), 2).contains("No readable passage"));
        assert!(next(&s, &a, &json!({"text":"","requiresUser":true}), 2).contains("manual access"));
        assert!(
            next(&s, &json!({"tool":"search"}), &json!({"results":[]}), 2).contains("simplify")
        );
        assert!(next(&s, &a, &json!({"requiresUser":true}), 0).contains("final"));
    }
    #[test]
    fn a_blocker_before_any_search_can_be_reviewed_only_once() {
        let mut s = Scope {
            steps: 4,
            tools: vec!["search".into()],
            ..Default::default()
        };
        s.grants.citation_report = true;
        let mut guide = super::super::Guide::start(&s.grants).unwrap();
        assert!(guide.recheck(&s, 0).unwrap().contains("Google"));
        assert!(guide.recheck(&s, 0).is_none());
        let mut fresh = super::super::Guide::start(&s.grants).unwrap();
        assert!(fresh.recheck(&s, 1).is_none());
        s.steps = 0;
        assert!(fresh.recheck(&s, 0).is_none());
        s.steps = 4;
        s.tools.clear();
        assert!(fresh.recheck(&s, 0).is_none());
    }
    #[test]
    fn a_link_requires_a_model_choice_and_a_live_scoped_quote() {
        let g = Grants {
            assess_tree: true,
            citation_report: true,
            ..Default::default()
        };
        g.family.replace(Some(Library::default()));
        let source = json!({"url":"https://example.org/book","title":"Town register","text":"Evan Reed was born in 1911. His mother was Dana Reed."});
        let v = crawler::version_id(&source);
        g.sources.borrow_mut().push(source);
        let result = json!({"versionId":v});
        assert!(passages(&g, &json!({"tool":"search"}), &result).is_empty());
        let rows = passages(
            &g,
            &json!({"tool":"research_browser","action":"open"}),
            &result,
        );
        let id = rows
            .iter()
            .find(|r| r["quote"].as_str().unwrap().starts_with("Evan"))
            .unwrap()["passage"]
            .clone();
        assert!(g.notebook.borrow().is_empty());
        let mut act = json!({"tool":"research_plan","action":"kinship","passage":id,"from":"Evan Reed","to":"Dana Reed","role":"spouse"});
        assert!(research_plan::run(&g, &act).is_err());
        assert!(g.notebook.borrow().is_empty());
        act["role"] = json!("mother");
        assert!(research_plan::run(&Grants::default(), &act).is_err());
        let mut report = crate::research_report::Report::start(&g);
        let saved = research_plan::run(&g, &act).unwrap();
        report.observe(&act, &saved);
        let mut log = json!({});
        let key = saved["key"].as_str().unwrap();
        let text = report
            .check(&g, &format!("[[{key}]]"), 3, &mut log)
            .unwrap();
        assert!(text.contains("Dana Reed") && text.contains("example.org/book"));
        assert_eq!(log["treeAssessment"]["newPeople"], 2);
        assert_eq!(log["treeAssessment"]["newLinks"], 1);
        assert!(
            g.family
                .borrow()
                .as_ref()
                .unwrap()
                .links
                .values()
                .all(|l| !l.confirmed)
        );
        assert_eq!(research_plan::run(&g, &act).unwrap()["duplicate"], true);
        g.sources.borrow_mut().clear();
        assert!(research_plan::run(&g, &act).is_err());
    }
}
