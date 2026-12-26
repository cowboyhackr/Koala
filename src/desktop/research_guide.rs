//! Private suggestions for the selected model. Tool receipts and saved records
//! retain the original operation's response.
pub(crate) mod assignment;
pub(crate) mod leads;
pub(crate) mod sheets;
use crate::{capabilities::Grants, family::Rotation};
use serde_json::{Value, json};

#[derive(Default)]
pub struct Guide {
    sheets: sheets::Sheets,
    rotation: Option<Rotation>,
    blocked: bool,
    captured: Option<u64>,
    cited: bool,
    reconsidered: bool,
    weak_engines: std::collections::HashMap<String, usize>,
    unavailable_engines: std::collections::HashSet<String>,
}
impl Guide {
    pub fn start(g: &Grants) -> Option<Self> {
        if !g.citation_report {
            return None;
        }
        let rotation = g
            .plan
            .as_ref()
            .zip(g.family.borrow().as_ref())
            .map(|(p, l)| Rotation::start(p, l));
        Some(Self {
            sheets: g.census_sheets.start(),
            rotation,
            ..Default::default()
        })
    }
    pub fn check(&self, scope: &crate::store::Scope, a: &Value) -> crate::store::Result<()> {
        if self.rotation.is_none() {
            return Ok(());
        }
        self.sheets.check(
            a,
            scope.tools.iter().any(|t| {
                t == "search"
                    || (t == "search_engine"
                        && scope
                            .grants
                            .engines
                            .iter()
                            .any(|e| e.url != crate::archives::CENSUS))
            }),
        )
    }
    pub fn observe(&mut self, g: &Grants, a: &Value, r: &Value) -> Option<Value> {
        let tool = a["tool"].as_str()?;
        if !matches!(
            tool,
            "search"
                | "search_engine"
                | "open_page"
                | "read_sources"
                | "research_plan"
                | "research_browser"
                | "document"
                | "census_reader"
                | "research"
                | "hyper_web_crawler"
        ) {
            return None;
        }
        let failures = r["failures"].as_array().is_some_and(|v| !v.is_empty());
        let error = r["error"].as_str().unwrap_or_default().to_lowercase();
        if tool == "search_engine"
            && r["changeApproach"].is_string()
            && let Some(name) = a["engine"].as_str()
        {
            self.unavailable_engines.insert(name.trim().to_lowercase());
        }
        // One reconsideration per new research receipt, never an unlimited
        // sequence of model retries with no operation between them.
        self.reconsidered = false;
        self.blocked = !error.is_empty()
            || r["changeApproach"].is_string()
            || failures
            || r["requiresUser"] == true
            || error.contains("access block")
            || error.contains("http 403")
            || error.contains("manual verification");
        if tool == "research_browser"
            && r["cached"] != true
            && r.get("error").is_none()
            && let Some(v) = r["versionId"].as_u64()
        {
            self.captured = Some(v);
        }
        let cited =
            tool == "research_plan" && r.get("error").is_none() && r["citation"]["key"].is_string();
        self.cited |= cited;
        let empty = failures
            || !error.is_empty()
            || r["found"] == false
            || ["matches", "results", "records"]
                .iter()
                .any(|k| r[*k].as_array().is_some_and(Vec::is_empty));
        self.blocked |= empty;
        let rotation = self.rotation.as_mut()?;
        let lib = g.family.borrow();
        let lib = lib.as_ref()?;
        let names = rotation.search_names(lib);
        let sheet = self.sheets.observe(a, r, &names);
        let search = if matches!(tool, "search" | "search_engine") {
            search_leads(&names, a, r)
        } else {
            None
        };
        let weak = search.as_ref().is_some_and(Vec::is_empty);
        let strong = search.as_ref().is_some_and(|hits| !hits.is_empty());
        let mut advice = rotation.advance(lib, empty || weak, cited || strong);
        if sheet && let Some(lead) = self.sheets.hint() {
            advice.get_or_insert_with(|| json!({}))["censusReview"] = lead;
        }
        if let Some(candidates) = search {
            if !candidates.is_empty() {
                let data = advice.get_or_insert_with(|| json!({}));
                data["possibleSources"] = json!(candidates);
                data["sourceReview"] = json!(
                    "These are unverified search leads. Read the original source and check identity before using any claim."
                );
            }
            if tool == "search_engine"
                && let Some(engine) = a["engine"].as_str()
            {
                let key = engine.trim().to_lowercase();
                if weak {
                    *self.weak_engines.entry(key.clone()).or_default() += 1;
                    if let Some(next) = g
                        .engines
                        .iter()
                        .filter(|e| {
                            let candidate = e.name.trim().to_lowercase();
                            candidate != key
                                && !self.unavailable_engines.contains(&candidate)
                                && g.search_health.available(Some(&e.name))
                        })
                        .min_by_key(|e| {
                            self.weak_engines
                                .get(&e.name.to_lowercase())
                                .copied()
                                .unwrap_or(0)
                        })
                    {
                        let data = advice.get_or_insert_with(|| json!({}));
                        data["otherEngine"] = json!(next.name);
                        data["engineReview"] = json!(
                            "No strong name match. Consider another enabled engine or different search terms only if allowed. Honor any engine the user specified."
                        );
                    }
                } else {
                    self.weak_engines.remove(&key);
                }
            }
        }
        advice
    }
    pub fn recheck(&mut self, s: &crate::store::Scope, calls: u32) -> Option<String> {
        if calls == 0 && s.steps > 0 && !self.reconsidered && !self.cited {
            let options = assignment::choices(s);
            if !options.is_empty() {
                self.reconsidered = true;
                return Some(format!(
                    "No operation has run. Missing proof or conflicting details are reasons to investigate each lead separately. Keep identities separate. {options} Check the assignment restrictions. If permitted, choose an available search and supply the query now. Otherwise restate the concrete restriction. Do not invent results or request an engine selection."
                ));
            }
        }
        self.reconsider(s.steps.saturating_sub(calls))
    }
    pub fn reconsider(&mut self, remaining: u32) -> Option<String> {
        if self.reconsidered || remaining == 0 {
            return None;
        }
        let hint = if self.blocked {
            "Consider an independent authorized source or a different enabled provider before stopping. Do not bypass a restriction. Choose the next action, support a report, or explain why no alternative is available.".to_owned()
        } else if !self.cited
            && let Some(version) = self.captured
        {
            format!(
                "Review the captured text for versionId {version}. If supported, use Research Plan finding with an exact quote, then cite the returned key. Otherwise explain the blocker."
            )
        } else {
            return None;
        };
        self.reconsidered = true;
        Some(hint)
    }
}
// Keep useful text beyond the normal compact-result cutoff. A match
// prioritizes a lead for inspection only. Never modify the source receipt.
fn search_leads(names: &[String], a: &Value, r: &Value) -> Option<Vec<Value>> {
    use crate::research_plan::{contains, fold};
    use unicode_segmentation::UnicodeSegmentation;
    let query = fold(a["query"].as_str()?);
    let rows = r["results"].as_array()?;
    let names: Vec<_> = names
        .iter()
        .filter_map(|n| {
            let (first, rest) = n.split_once(' ')?;
            let last = rest.split_whitespace().last()?;
            (last.chars().count() > 1 && contains(&query, last)).then_some((first, last))
        })
        .collect();
    if names.is_empty() {
        return None;
    }
    let mut found = Vec::new();
    for row in rows {
        let Some(reference) = row["ref"].as_str() else {
            continue;
        };
        let description = row["description"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
            .or_else(|| row["snippet"].as_str())
            .unwrap_or_default();
        let text = fold(&format!(
            "{} {description}",
            row["title"].as_str().unwrap_or_default()
        ));
        let record = text.split_whitespace().any(|w| {
            matches!(
                w,
                "birth"
                    | "death"
                    | "marriage"
                    | "family"
                    | "history"
                    | "histories"
                    | "obituary"
                    | "memorial"
                    | "cemetery"
                    | "census"
                    | "genealogy"
                    | "baptism"
                    | "parents"
                    | "siblings"
            ) || w.starts_with("biograph")
        });
        let Some((score, last)) = names
            .iter()
            .filter(|(_, last)| contains(&text, last))
            .map(|(first, last)| {
                let score = if first.chars().count() > 1 && contains(&text, first) {
                    4
                } else if record {
                    3
                } else {
                    2
                };
                (score, *last)
            })
            .max_by_key(|p| p.0)
        else {
            continue;
        };
        if score < 3 {
            continue;
        }
        // Byte positions in the lowercased text need not match the original.
        let center = description
            .split_word_bound_indices()
            .find_map(|(i, w)| (fold(w) == last).then_some(i))
            .unwrap_or(0);
        let start = description[..center].chars().count().saturating_sub(75);
        let excerpt: String = description.chars().skip(start).take(180).collect();
        found.push((score, json!({"ref":reference,"excerpt":excerpt})));
    }
    found.sort_by_key(|row| std::cmp::Reverse(row.0));
    Some(found.into_iter().take(3).map(|row| row.1).collect())
}

pub fn attach(result: &mut Value, lead: Option<Value>) {
    if let Some(data) = lead {
        if result.is_object() {
            result["privateResearchLeads"] = data;
        } else {
            *result = json!({"result":result.take(),"privateResearchLeads":data});
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn compact_history_results_keep_matching_text_for_review_only() {
        let names = vec!["ana torres".to_owned()];
        let search = json!({"tool":"search","query":"Torres siblings"});
        let result = json!({"results":[
            {"ref":"page-1","title":"Directory","description":"Unrelated"},
            {"ref":"page-2","title":"County biographies","description":format!("{}The sister of Jane Torres lived here.","Été ".repeat(55))},
            {"ref":"page-3","title":"Ana Torres","description":"Personal index"},
            {"ref":"page-4","title":"County history","description":"Other Torresville residents."}
        ]});
        let leads = search_leads(&names, &search, &result).unwrap();
        assert_eq!(leads.len(), 2);
        assert_eq!(leads[0]["ref"], "page-3");
        assert_eq!(leads[1]["ref"], "page-2");
        assert!(
            leads[1]["excerpt"]
                .as_str()
                .unwrap()
                .contains("sister of Jane Torres")
        );
        let mut feedback = result.clone();
        crate::tool_feedback::compact(&search, &mut feedback, 320);
        attach(&mut feedback, Some(json!({"possibleSources":leads})));
        assert!(!feedback["results"].to_string().contains("Jane Torres"));
        assert!(
            feedback["privateResearchLeads"]
                .to_string()
                .contains("Jane Torres")
        );
        assert!(result.get("privateResearchLeads").is_none());
        assert!(search_leads(&names, &json!({"query":"unrelated"}), &result).is_none());
    }
    #[test]
    fn weak_results_offer_only_saved_engines_and_reachable_names() {
        let mut g = grant(true);
        g.plan=Some(serde_json::from_value(json!({"enabled":true,"root":"Morgan Reed","rotate":true,"saturation":2,"provisional":false})).unwrap());
        g.engines = vec!["One", "Two"]
            .into_iter()
            .map(|n| crate::search::Engine {
                name: n.into(),
                url: "https://example.org/?q={query}".into(),
            })
            .collect();
        {
            let mut family = g.family.borrow_mut();
            let lib = family.as_mut().unwrap();
            lib.people.get_mut("p1").unwrap().name = "Morgan Reed".into();
            lib.people.get_mut("p3").unwrap().name = "Other Person".into();
        }
        let mut guide = Guide::start(&g).unwrap();
        let a = json!({"tool":"search_engine","engine":"One","query":"Reed parents"});
        let r = json!({"results":[{"title":"Unrelated directory","ref":"page-1"}]});
        let lead = guide.observe(&g, &a, &r).unwrap();
        assert_eq!(lead["otherEngine"], "Two");
        assert!(lead.get("alternative").is_none());
        let second = guide.observe(&g, &a, &r).unwrap();
        assert!(second["alternative"].is_object());
        assert!(!second.to_string().contains("Other Person"));
        assert!(
            guide
                .rotation
                .as_ref()
                .unwrap()
                .search_names(g.family.borrow().as_ref().unwrap())
                .iter()
                .all(|n| n != "other person")
        );
        let hit = json!({"results":[{"title":"Morgan Reed","ref":"page-2"}]});
        let lead = guide.observe(&g, &a, &hit).unwrap();
        assert_eq!(lead["possibleSources"][0]["ref"], "page-2");
        assert!(lead.get("otherEngine").is_none());
        assert!(lead.get("alternative").is_none());
        assert!(lead.get("citation").is_none());
        guide.observe(
            &g,
            &json!({"tool":"search_engine","engine":" two ","query":"Reed parents"}),
            &json!({"error":"Source request timed out.","changeApproach":"Change provider."}),
        );
        assert!(
            guide
                .observe(&g, &a, &r)
                .is_none_or(|lead| lead.get("otherEngine").is_none())
        );
    }
    fn grant(rotate: bool) -> Grants {
        let g=Grants{citation_report:true,assess_tree:true,plan:Some(serde_json::from_value(json!({"enabled":true,"root":"Morgan","rotate":rotate,"saturation":2,"provisional":false})).unwrap()),..Default::default()};
        g.family.replace(Some(crate::family::fixture()));
        g
    }
    #[test]
    fn branch_suggestions_are_local_and_use_only_reachable_people() {
        let g = grant(true);
        let mut guide = Guide::start(&g).unwrap();
        let search = json!({"tool":"search"});
        assert!(guide.observe(&g, &search, &json!({"results":[]})).is_none());
        let lead = guide
            .observe(&g, &json!({"tool":"research"}), &json!({"matches":[]}))
            .unwrap();
        assert_eq!(lead["alternative"]["id"], "p4");
        assert!(
            guide
                .observe(
                    &g,
                    &json!({"tool":"research_plan"}),
                    &json!({"citation":{"key":"one"}})
                )
                .is_none()
        );
        assert!(
            guide
                .observe(&g, &search, &json!({"found":false}))
                .is_none()
        );
        {
            let mut store = g.family.borrow_mut();
            let lib = store.as_mut().unwrap();
            lib.revision += 1;
            lib.links.get_mut("e2").unwrap().confirmed = true;
            lib.people.get_mut("p3").unwrap().confirmed = true;
        }
        let lead = guide
            .observe(&g, &json!({"tool":"research_plan"}), &json!({"saved":true}))
            .unwrap();
        assert_eq!(lead["newLeads"][0]["id"], "p3");
        assert!(guide.observe(&g, &search, &json!({"found":true})).is_none());
        let g = grant(false);
        let mut guide = Guide::start(&g).unwrap();
        for _ in 0..5 {
            assert!(guide.observe(&g, &search, &json!({"results":[]})).is_none());
        }
        assert!(Guide::start(&Grants::default()).is_none());
    }
    #[test]
    fn one_reconsideration_respects_limits_and_keeps_original_receipts() {
        let g = grant(true);
        let mut guide = Guide::start(&g).unwrap();
        let a = json!({"tool":"open_page"});
        let r = json!({"error":"HTTP 403"});
        guide.observe(&g, &a, &r);
        let mut feedback = r.clone();
        attach(&mut feedback, guide.observe(&g, &a, &r));
        assert!(r.get("privateResearchLeads").is_none());
        assert!(feedback["privateResearchLeads"]["alternative"].is_object());
        assert!(guide.reconsider(0).is_none());
        assert!(guide.reconsider(3).unwrap().contains("authorized"));
        assert!(guide.reconsider(2).is_none());
        guide.observe(&g, &json!({"tool":"search"}), &json!({"results":[]}));
        assert!(guide.reconsider(1).is_some());
        assert!(guide.reconsider(1).is_none());
        let mut guide = Guide::start(&g).unwrap();
        guide.observe(
            &g,
            &json!({"tool":"research_browser","action":"capture"}),
            &json!({"versionId":42}),
        );
        assert!(guide.reconsider(1).unwrap().contains("42"));
    }

    #[test]
    fn only_the_model_gets_the_suggestion_and_decides_when_to_stop() {
        use crate::{engine, store::Scope, tests::answer_fixture};
        let mut g = grant(true);
        g.policy.format = "Enforced JSON".into();
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let server = format!("http://{}", listener.local_addr().unwrap());
        let worker = std::thread::spawn(move || {
            for i in 0..3 {
                answer_fixture(&listener, |body| {
                    assert_eq!(body["model"], "selected");
                    assert_eq!(body.to_string().contains("privateResearchLeads"), i == 2);
                    if i == 2 {
                        assert!(body.to_string().contains("Jordan"));
                        json!({"blocked":"No document matched the authorized search."}).to_string()
                    } else {
                        json!({"tool":"research","query":format!("missing {i}")}).to_string()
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
                tools: vec!["research".into(), "research_plan".into()],
                steps: 2,
                minutes: 1,
                ..Default::default()
            },
            connections: vec![],
            paused: Default::default(),
        };
        let (tx, rx) = async_channel::unbounded();
        let e = task.run(&tx, Default::default()).unwrap_err();
        assert!(e.contains("No document"), "{e}");
        worker.join().unwrap();
        let mut tools = 0;
        while let Ok(event) = rx.try_recv() {
            if let engine::Event::Tool(v, _) = event {
                assert_eq!(v["result"], json!({"records":[]}));
                tools += 1;
            }
        }
        assert_eq!(tools, 2);
    }
}
