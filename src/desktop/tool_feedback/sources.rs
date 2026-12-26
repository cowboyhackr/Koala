//! A failed public read is an observation, not a malformed model decision.
//! Never pick a tool, follow a link or extend the run's limits here.
use super::*;
use crate::{crawler, services};

const SKIP: &str = "Skipped a repeated unavailable source. No network request was made.";
#[derive(Default)]
pub(super) struct Sources {
    engines: HashSet<String>,
    pages: HashSet<String>,
    visited: HashSet<String>,
    repeats: u32,
}

fn page(a: &Value) -> Option<String> {
    match a["tool"].as_str()? {
        "open_page" | "document" | "census_reader" => {}
        "research_browser" if a["action"] == "open" => {}
        _ => return None,
    }
    let mut url = services::public_url(a["url"].as_str()?).ok()?;
    url.set_fragment(None);
    Some(url.to_string())
}
fn search(a: &Value) -> bool {
    matches!(a["tool"].as_str(), Some("search" | "search_engine"))
}
// Match errors emitted by the public readers, never source text, user refusals,
// invalid actions, time limits for the whole run or authorization errors.
fn unavailable(e: &str) -> bool {
    matches!(
        e,
        "The site did not return a document. Check the source URL."
            | "Cannot resolve the source."
            | "Could not read the original HTTPS source."
            | "Source request timed out."
            | "Tool timed out."
            | "Document reader timed out."
            | "Search provider temporarily unavailable."
            | "The search provider requires verification."
            | "This search provider needs manual verification."
            | "This site requires manual access. No source was captured."
            | "Google requires verification."
            | "Google did not return search results."
            | "Google did not return readable results."
            | "Invalid provider response."
            | "The newspaper service did not return JSON."
            | "Previously blocked."
            | "Blocked by robots.txt."
    ) || e.starts_with("HTTP 429.")
        || e.starts_with("Google requires verification. Request manual Research Browser assistance")
        || e.starts_with("Search unavailable. Retry after ")
        || e.starts_with("Search rate limit. Retry after ")
        || e.starts_with("Website returned HTTP ")
        || (e.starts_with("HTTP ") && e.contains(". Search provider returned no usable document."))
}
// Classify only local public-read failures. Neither a page's contents nor
// an arbitrary error string in a model response can change a run outcome.
pub(crate) fn source_miss(event: &Value) -> bool {
    let Some(error) = event["error"].as_str() else {
        return false;
    };
    let action = &event["action"];
    (error == SKIP || unavailable(error)) && (search(action) || page(action).is_some())
}

impl Sources {
    pub(super) fn check(&self, a: &Value) -> Result<()> {
        if (search(a) && self.engines.contains(&provider(a)))
            || (!self.pages.is_empty() && page(a).is_some_and(|url| self.pages.contains(&url)))
        {
            return Err(SKIP.into());
        }
        Ok(())
    }
    pub(super) fn observe(&mut self, a: &Value, r: &Value) {
        if let Some(url) = page(a) {
            self.visited.insert(url);
        }
        if r.get("error").is_none()
            && (search(a) && r["results"].as_array().is_some_and(|rows| !rows.is_empty())
                || r["versionId"].is_u64() && r["requiresUser"] != true)
        {
            // A successful alternative does not make an unavailable
            // provider usable again in this run.
            self.repeats = 0;
        }
    }
}

impl Session {
    pub fn change_source(
        &mut self,
        s: &Scope,
        a: &Value,
        error: &str,
        remaining: u32,
    ) -> Result<Option<Value>> {
        if !s.grants.agent_run
            || !s.tools.iter().any(|t| t == &a["tool"])
            || (error != SKIP && !unavailable(error))
        {
            return Ok(None);
        }
        let sources = &mut self.unavailable;
        if search(a) {
            sources.engines.insert(provider(a));
            if error.contains("verification") {
                self.challenged.insert(provider(a));
            }
        } else if let Some(url) = page(a) {
            sources.pages.insert(url);
        } else {
            return Ok(None);
        }
        if error == SKIP {
            sources.repeats = sources.repeats.saturating_add(1);
            // Bounded runs can keep changing approach up to the user's
            // limits. Retain a loop guard for a completely unlimited run.
            if sources.repeats > 3 && s.steps == u32::MAX && s.minutes == 0 {
                return Err("The model repeatedly selected unavailable sources after being asked to change approach. No further requests were sent to those sources.".into());
            }
        }
        let enabled = |key: &str| s.tools.iter().any(|t| t == key);
        let allowed = |name: Option<&str>| {
            let key = match name {
                Some(name) => provider_key("search_engine", name),
                None => provider_key("search", ""),
            };
            !sources.engines.contains(&key)
                && !self.challenged.contains(&key)
                && s.grants.search_health.available(name)
        };
        let mut options = json!({});
        if enabled("search_engine") {
            let engines: Vec<_> = s
                .grants
                .engines
                .iter()
                .filter(|e| allowed(Some(&e.name)))
                .map(|e| &e.name)
                .collect();
            if !engines.is_empty() {
                options["search_engine"] = json!(engines);
            }
        }
        if enabled("search") && allowed(None) {
            options["search"] = json!("Google");
        }
        if enabled("research") {
            options["research"] = json!("Search the saved research library.");
        }
        if enabled("research_browser") || enabled("open_page") {
            let discovered = s.grants.discovered.borrow();
            let pages: Vec<_> = self
                .urls
                .iter()
                .enumerate()
                .filter_map(|(i, url)| {
                    if !discovered.contains(url) || crawler::site_blocked(&s.grants, url) {
                        return None;
                    }
                    let mut parsed = services::public_url(url).ok()?;
                    parsed.set_fragment(None);
                    if sources.visited.contains(parsed.as_str())
                        || sources.pages.contains(parsed.as_str())
                    {
                        return None;
                    }
                    Some(json!({"ref":format!("page-{}",i+1),"site":parsed.host_str()}))
                })
                .take(8)
                .collect();
            if !pages.is_empty() {
                options["unreadResults"] = json!(pages);
            }
        }
        let methods: Vec<_> = s
            .tools
            .iter()
            .filter(|tool| {
                matches!(
                    tool.as_str(),
                    "research_browser"
                        | "open_page"
                        | "read_sources"
                        | "research_plan"
                        | "document"
                        | "census_reader"
                        | "hyper_web_crawler"
                        | "webcrawler"
                )
            })
            .collect();
        if !methods.is_empty() {
            options["methods"] = json!(methods);
        }
        let instruction = if remaining == 0 {
            "No tool calls remain. Report supported findings or the precise blocker."
        } else {
            "Change approach now. Do not repeat this source or bypass access controls. Review the available alternatives and previous results. Choose an independent permitted provider, an unread relevant page, or a different authorized research method. Follow any source restrictions in the original task. If none is viable, report supported findings or the precise blocker. A failed read supplies no evidence."
        };
        let mut notice = json!({"error":error,"changeApproach":instruction,"alternatives":options,"remainingToolCalls":remaining});
        if error == SKIP {
            notice["repeatedSource"] = json!(true);
            if remaining > 0 {
                notice["changeApproach"] = json!(
                    "This route is unavailable for this run, even with different search terms. Select a different authorized method or provider from the remaining alternatives. Review unread results or saved evidence. Respect the original task and access restrictions. If no route remains, summarize supported findings and unresolved gaps."
                );
            }
        }
        Ok(Some(notice))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::engine::{Event, Task};

    fn scope() -> Scope {
        let mut s = Scope {
            tools: vec![
                "search_engine".into(),
                "research_browser".into(),
                "research".into(),
            ],
            steps: 3,
            minutes: 1,
            ..Default::default()
        };
        s.grants.agent_run = true;
        s.grants.engines = crate::search::defaults();
        s
    }

    #[test]
    fn public_failures_offer_only_unread_authorized_references() {
        let mut s = scope();
        let mut session = Session::default();
        let mut result = json!({"results":[{"url":"https://example.org/bad"},{"url":"https://example.net/other?private=abc"},{"url":"https://example.org/read"},{"url":"https://example.com/not-authorized"}]});
        s.grants
            .search_matches(&result["results"].as_array().unwrap()[..3]);
        session.annotate(
            &json!({"tool":"search_engine","engine":"Brave"}),
            &mut result,
        );
        session.annotate(
            &json!({"tool":"research_browser","action":"open","url":"https://example.org/read"}),
            &mut json!({"text":"prior"}),
        );
        let mut read = json!({"tool":"research_browser","action":"open","url":"page-1"});
        session.resolve_for(&s, &mut read).unwrap();
        let err = "The site did not return a document. Check the source URL.";
        let n = session.change_source(&s, &read, err, 2).unwrap().unwrap();
        assert_eq!(
            n["alternatives"]["unreadResults"],
            json!([{"ref":"page-2","site":"example.net"}])
        );
        assert!(!n.to_string().contains("private"));
        assert!(n["alternatives"].get("search").is_none());
        assert!(s.grants.sources.borrow().is_empty());
        read["url"] = json!("https://example.org/bad#fragment");
        assert_eq!(session.resolve_for(&s, &mut read).unwrap_err(), SKIP);
        for reason in [
            "Stopped.",
            "Time limit reached.",
            "Window closed.",
            "Tool not authorized.",
            "Invalid page reference.",
        ] {
            assert!(
                session
                    .change_source(&s, &read, reason, 2)
                    .unwrap()
                    .is_none()
            );
        }
        for action in [
            json!({"tool":"save_page"}),
            json!({"tool":"research_browser","action":"assist","url":"https://example.org/"}),
            json!({"tool":"search"}),
        ] {
            assert!(
                session
                    .change_source(&s, &action, err, 2)
                    .unwrap()
                    .is_none()
            );
        }
        let search = json!({"tool":"search_engine","engine":"Brave","query":"one"});
        let last = session.change_source(&s, &search, err, 0).unwrap().unwrap();
        assert!(
            last["changeApproach"]
                .as_str()
                .unwrap()
                .contains("No tool calls")
        );
        assert!(
            !last["alternatives"]["search_engine"]
                .to_string()
                .contains("Brave")
        );
        assert!(
            session
                .resolve_for(
                    &s,
                    &mut json!({"tool":"search_engine","engine":" brave ","query":"two"})
                )
                .is_err()
        );
        session.annotate(
            &json!({"tool":"search_engine","engine":"DuckDuckGo"}),
            &mut json!({"results":[{"url":"https://example.org/new"}]}),
        );
        assert_eq!(
            session.resolve_for(&s, &mut search.clone()).unwrap_err(),
            SKIP
        );
        for _ in 0..3 {
            session.change_source(&s, &search, SKIP, 2).unwrap();
        }
        let repeat = session
            .change_source(&s, &search, SKIP, 2)
            .unwrap()
            .unwrap();
        assert_eq!(repeat["repeatedSource"], true);
        s.steps = u32::MAX;
        s.minutes = 0;
        assert!(session.change_source(&s, &search, SKIP, 2).is_err());
        s.grants.agent_run = false;
        assert!(
            session
                .change_source(&s, &search, err, 2)
                .unwrap()
                .is_none()
        );
    }

    #[test]
    fn model_can_switch_methods_with_zero_repairs_after_an_outage() {
        let mut s = scope();
        s.steps = 8;
        assert_eq!(s.grants.policy.repairs, 0);
        s.grants
            .search_health
            .request::<()>(Some("Brave"), || {
                Err("HTTP 503. Search provider returned no usable document.".into())
            })
            .unwrap_err();
        s.grants
            .sources
            .borrow_mut()
            .push(json!({"text":"Registry volume seven"}));
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let responder = std::thread::spawn(move || {
            for i in 0..9 {
                crate::tests::answer_fixture(&listener, |body| {
                    assert_eq!(body["model"], "selected");
                    let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
                        .as_str()
                        .unwrap();
                    match i {
                        0 => json!({"tool":"search_engine","engine":"Brave","query":"first"})
                            .to_string(),
                        1 => {
                            assert!(
                                last.contains("changeApproach")
                                    && last.contains("DuckDuckGo")
                                    && !last.contains("Brave")
                            );
                            json!({"tool":"search_engine","engine":"Brave","query":"changed"})
                                .to_string()
                        }
                        2..=7 => {
                            assert_eq!(
                                body["messages"]
                                    .as_array()
                                    .unwrap()
                                    .iter()
                                    .filter(|m| m["content"]
                                        .as_str()
                                        .is_some_and(|s| s.contains(SKIP)))
                                    .count(),
                                1
                            );
                            if i < 7 {
                                return json!({"tool":"search_engine","engine":"Brave","query":format!("other {i}")}).to_string();
                            }
                            assert!(last.contains(SKIP) && last.contains("research library"));
                            json!({"tool":"research","query":"Registry"}).to_string()
                        }
                        _ => {
                            assert!(last.contains("Registry volume seven"));
                            "Finished".into()
                        }
                    }
                });
            }
        });
        let (tx, rx) = async_channel::unbounded();
        let task = Task {
            server,
            scope: s,
            connections: vec![],
            owner: "fixture".into(),
            paused: Default::default(),
            body: json!({"model":"selected","messages":[{"role":"user","content":"Find the registry."}]}),
        };
        task.run(&tx, Default::default()).unwrap();
        responder.join().unwrap();
        let mut calls = vec![];
        let mut recovery = vec![];
        while let Ok(e) = rx.try_recv() {
            match e {
                Event::Tool(v, _) => calls.push(v),
                Event::Decision(v) if v["purpose"] == "source-recovery" => {
                    recovery.push(v["remainingToolCalls"].clone())
                }
                _ => {}
            }
        }
        assert_eq!(
            recovery,
            (1..=7).rev().map(|i| json!(i)).collect::<Vec<_>>()
        );
        assert_eq!(calls.len(), 8);
        assert!(calls[1..7].iter().all(|call| call["error"] == SKIP));
        assert_eq!(calls[7]["action"]["tool"], "research");
        assert_eq!(
            calls[7]["result"]["records"][0]["result"]["text"],
            "Registry volume seven"
        );
    }
}
