//! Build the displayed and model-facing queue from the same reachable graph.
//! No queue entry executes a search or changes an identity.
use super::{Library, Plan, adjacent};
use crate::{names::Groups, research_plan::fold};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct History {
    round: u64,
    last: String,
    people: BTreeMap<String, Progress>,
    gains: BTreeMap<String, u8>,
}
#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Progress {
    attempts: u32,
    parents: Option<[u32; 2]>,
    until: u64,
}
pub(super) struct Task<'a> {
    pub id: &'a str,
    pub branch: &'a str,
    pub goal: String,
    pub attempts: u32,
    pub deferred: bool,
    priority: i16,
}
fn parent_query(words: &str) -> [bool; 2] {
    let mut hits = [false; 2];
    for word in words.split_whitespace() {
        match word {
            "father" | "paternal" => hits[0] = true,
            "mother" | "maternal" => hits[1] = true,
            "parents" | "parent" => hits = [true; 2],
            _ => {}
        }
    }
    hits
}
impl Plan {
    pub(super) fn missing(&self, g: i16, side: u8, roles: &[String]) -> Vec<&'static str> {
        let parents = roles
            .iter()
            .filter(|r| matches!(r.as_str(), "father" | "mother" | "parent"))
            .count();
        ["father", "mother", "spouse", "sibling", "child"]
            .into_iter()
            .filter(|&role| {
                let allowed = match role {
                    "father" | "mother" => parents < 2 && g < i16::from(self.ancestors),
                    "child" => -g < i16::from(self.descendants),
                    _ => side < self.collateral,
                };
                allowed
                    && !roles.iter().any(|r| match r.as_str() {
                        "son" | "daughter" => role == "child",
                        "wife" | "husband" => role == "spouse",
                        "brother" | "sister" => role == "sibling",
                        _ => r == role,
                    })
            })
            .collect()
    }

    pub(super) fn tasks<'a>(&self, lib: &'a Library) -> Vec<Task<'a>> {
        let reach = self.reach(lib);
        let Some(&(root, _, _, _)) = reach.first() else {
            return Vec::new();
        };
        let ids = reach.iter().map(|r| r.0).collect::<HashSet<_>>();
        let mut links = HashMap::<&str, Vec<(&str, String)>>::new();
        let mut conflicts = HashSet::new();
        for c in lib
            .citations
            .values()
            .filter(|c| c.stance == "contradicts" && c.decision != "dismissed")
        {
            conflicts.insert(c.target.as_str());
            if let Some(edge) = lib.links.get(&c.target) {
                conflicts.insert(&edge.from);
                conflicts.insert(&edge.to);
            }
        }
        for edge in lib.links.values().filter(|r| {
            (self.provisional || r.confirmed)
                && ids.contains(r.from.as_str())
                && ids.contains(r.to.as_str())
        }) {
            for id in [&edge.from, &edge.to] {
                if let Some((other, _, role)) = adjacent(edge, id) {
                    links.entry(id).or_default().push((other, role));
                }
            }
        }
        let mut jobs = Vec::new();
        for (id, g, side, branch) in reach {
            let mut relatives = links.remove(id).unwrap_or_default();
            relatives.sort_unstable();
            relatives.dedup();
            let full = lib.people[id].name.split_whitespace().count() > 1;
            if !full && relatives.is_empty() {
                continue;
            }
            let roles = relatives.iter().map(|r| r.1.clone()).collect::<Vec<_>>();
            let missing = self.missing(g, side, &roles);
            let conflict = conflicts.contains(id)
                || ["mother", "father"]
                    .iter()
                    .any(|p| roles.iter().filter(|r| r == p).count() > 1);
            let mut goals = Vec::new();
            for (i, role) in ["father", "mother"].iter().enumerate() {
                if missing.contains(role) {
                    goals.push((Some(i), format!("find {role}")));
                }
            }
            if goals.is_empty() {
                goals.push((
                    None,
                    if conflict {
                        "verify identity and dates".to_string()
                    } else if missing.is_empty() {
                        "verify existing links".to_string()
                    } else {
                        format!("check {}", missing.join(", "))
                    },
                ));
            }
            let progress = self.history.people.get(id);
            let count = progress
                .map(|h| h.attempts)
                .or_else(|| self.attempts.get(id).copied())
                .unwrap_or_default();
            for (parent, mut goal) in goals {
                if !full {
                    let relative = &lib.people[relatives[0].0].name;
                    goal = format!(
                        "{}verify full name via {relative}",
                        if parent.is_some() {
                            format!("{goal} and ")
                        } else {
                            String::new()
                        }
                    );
                } else if conflict && parent.is_some() {
                    goal.push_str(" after resolving identity");
                }
                let source = if parent.is_some() {
                    "birth or census"
                } else if missing.contains(&"spouse") {
                    "marriage"
                } else {
                    "obituary or household"
                };
                let priority = i16::from(id == root) * 7
                    + i16::from(roles.iter().any(|r| r == "parent-in-law")) * 5
                    + (g - 2).abs().min(4)
                    + i16::from(parent.is_none() || conflict) * 3
                    + i16::from(!full) * 10
                    - i16::from(
                        self.history
                            .gains
                            .get(branch)
                            .copied()
                            .unwrap_or_default()
                            .min(4),
                    );
                jobs.push(Task {
                    id,
                    branch,
                    goal: format!("{goal} · {source}"),
                    priority,
                    attempts: parent
                        .and_then(|i| progress?.parents.map(|c| c[i]))
                        .unwrap_or(count),
                    deferred: progress.is_some_and(|p| p.until > self.history.round),
                });
            }
        }
        jobs.sort_by_cached_key(|j| {
            (
                j.deferred,
                j.attempts,
                j.priority,
                lib.people[j.id].name.to_lowercase(),
            )
        });
        if !self.rotate {
            return jobs;
        }
        let (roots, rest): (Vec<_>, Vec<_>) = jobs.into_iter().partition(|q| q.id == root);
        let (deferred, active): (Vec<_>, Vec<_>) = rest.into_iter().partition(|q| q.deferred);
        let mut by_branch = HashMap::<&str, VecDeque<(usize, Task)>>::new();
        for (i, q) in active.into_iter().enumerate() {
            by_branch.entry(q.branch).or_default().push_back((i, q));
        }
        let mut branches = by_branch.into_values().collect::<Vec<_>>();
        let mut out = Vec::new();
        let mut last = self.history.last.as_str();
        while !branches.is_empty() {
            branches.sort_unstable_by_key(|v| v[0].0);
            if branches.len() > 1 && branches[0][0].1.branch == last {
                branches.swap(0, 1);
            }
            for v in &mut branches {
                let (_, job) = v.pop_front().unwrap();
                last = job.branch;
                out.push(job);
            }
            branches.retain(|v| !v.is_empty());
        }
        out.extend(deferred);
        out.extend(roots);
        out
    }

    pub(super) fn queue<'a>(&self, lib: &'a Library) -> Vec<&'a str> {
        let mut seen = HashSet::new();
        self.tasks(lib)
            .into_iter()
            .filter(|t| !t.deferred && seen.insert(t.id))
            .map(|t| t.id)
            .collect()
    }

    pub fn finish(&mut self, lib: &Library, events: &[Value]) {
        if !events.iter().any(|v| {
            v["reportedCitations"].is_array()
                && v["treeAssessment"]["expanded"].is_boolean()
                && v.get("reportError").is_none()
        }) {
            return;
        }
        let groups = Groups::parse(&self.aliases).unwrap_or_default();
        let reach = self.reach(lib);
        let history = &mut self.history;
        history.round = history.round.saturating_add(1);
        let branch = reach.iter().map(|r| (r.0, r.3)).collect::<HashMap<_, _>>();
        let mut lookup = HashMap::<String, Option<&str>>::new();
        for &(id, _, _, _) in &reach {
            let name = &lib.people[id].name;
            for alias in std::iter::once(name.as_str()).chain(groups.variants(name)) {
                let full = fold(alias);
                if full.contains(' ') {
                    lookup
                        .entry(full)
                        .and_modify(|entry| {
                            if *entry != Some(id) {
                                *entry = None;
                            }
                        })
                        .or_insert(Some(id));
                }
            }
        }
        let mut starts = HashMap::<&str, Vec<(&str, &str)>>::new();
        for (name, id) in &lookup {
            if let (Some((first, rest)), Some(id)) = (name.split_once(' '), id) {
                starts.entry(first).or_default().push((rest, *id));
            }
        }
        let mut gains = HashSet::new();
        let mut tried = HashMap::<&str, u32>::new();
        for event in events {
            let a = &event["action"];
            let r = &event["result"];
            if event.get("error").is_none() && r.get("error").is_none() {
                let edges = match a["tool"].as_str() {
                    Some("research_plan") => {
                        r["graph"].as_array().map(Vec::as_slice).unwrap_or_default()
                    }
                    Some("family") => std::slice::from_ref(r),
                    _ => &[],
                };
                for update in edges.iter().filter(|u| u["kind"] == "relationship") {
                    if let Some(edge) = update["id"].as_str().and_then(|k| lib.links.get(k)) {
                        gains.insert(edge.from.as_str());
                        gains.insert(edge.to.as_str());
                    }
                }
            }
            if !matches!(
                a["tool"].as_str(),
                Some(
                    "research" | "search" | "search_engine" | "research_plan" | "hyper_web_crawler"
                )
            ) {
                continue;
            }
            let words = fold(
                &["query", "from", "to", "name"]
                    .into_iter()
                    .filter_map(|k| a[k].as_str())
                    .collect::<Vec<_>>()
                    .join(" "),
            );
            let mut hits = Vec::new();
            let mut rest = words.as_str();
            while let Some((first, next)) = rest.split_once(' ') {
                rest = next;
                if let Some(names) = starts.get(first) {
                    for &(suffix, id) in names {
                        if next
                            .strip_prefix(suffix)
                            .is_some_and(|s| s.is_empty() || s.starts_with(' '))
                        {
                            hits.push(id);
                        }
                    }
                }
            }
            hits.sort_unstable();
            hits.dedup();
            let parents = parent_query(&words);
            for id in hits {
                history.last = branch[id].to_owned();
                let progress = history.people.entry(id.to_string()).or_default();
                progress.attempts = progress.attempts.saturating_add(1);
                if parents.contains(&true) {
                    let counts = progress.parents.get_or_insert([0, 0]);
                    for (n, asked) in counts.iter_mut().zip(parents) {
                        *n = n.saturating_add(u32::from(asked));
                    }
                }
                let failures = tried.entry(id).or_default();
                if event.get("error").is_some()
                    || r.get("error").is_some()
                    || r["found"] == false
                    || ["results", "matches", "records"]
                        .iter()
                        .any(|k| r[*k].as_array().is_some_and(Vec::is_empty))
                {
                    *failures = failures.saturating_add(1);
                }
            }
        }
        for value in history.gains.values_mut() {
            *value = value.saturating_mul(3) / 5;
        }
        for (id, empty) in tried {
            let progress = history.people.get_mut(id).unwrap();
            if gains.contains(id) {
                self.attempts.remove(id);
                progress.until = 0;
                let value = history.gains.entry(branch[id].into()).or_default();
                *value = value.saturating_add(2).min(4);
            } else {
                let n = self.attempts.entry(id.to_string()).or_default();
                *n = n.saturating_add(empty.max(1));
                if *n >= u32::from(self.saturation.max(1)) {
                    progress.until = history.round.saturating_add(2);
                    *n = 0;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::fixture;
    use serde_json::json;
    #[test]
    fn projected_goals_and_branches_obey_relationship_bounds() {
        let mut lib = fixture();
        let mut plan = Plan {
            root: "Morgan".into(),
            enabled: true,
            ..Default::default()
        };
        assert_eq!(plan.confirmed_ancestors(&lib)[0], 1);
        lib.links.get_mut("e1").unwrap().confirmed = false;
        assert_eq!(plan.confirmed_ancestors(&lib)[0], 0);
        lib.links.get_mut("e1").unwrap().confirmed = true;
        let tasks = plan.tasks(&lib);
        assert_eq!(tasks.len(), 8);
        assert_eq!(
            tasks.iter().map(|t| t.id).collect::<Vec<_>>(),
            ["p2", "p4", "p3", "p2", "p4", "p3", "p1", "p1"]
        );
        assert!(tasks[0].goal.contains("via Morgan"));
        assert!(plan.instruction(&lib).unwrap().contains(&tasks[0].goal));
        lib.links.get_mut("e1").unwrap().kind = "mother of".into();
        assert!(
            !plan
                .tasks(&lib)
                .iter()
                .any(|t| t.id == "p1" && t.goal.starts_with("find mother"))
        );
        lib.links.get_mut("e1").unwrap().kind = "grandparent of".into();
        plan.ancestors = 1;
        assert!(!plan.queue(&lib).contains(&"p2"));
        lib.links.get_mut("e1").unwrap().kind = "uncle of".into();
        assert!(plan.queue(&lib).contains(&"p2"));
        plan.collateral = 0;
        assert!(!plan.queue(&lib).contains(&"p2"));
    }
    #[test]
    fn repeated_names_and_unrelated_results_cannot_claim_a_branch() {
        let mut lib = fixture();
        let mut plan = Plan {
            root: "Morgan".into(),
            enabled: true,
            saturation: 1,
            ..Default::default()
        };
        lib.people.get_mut("p2").unwrap().name = "Sam Reed".into();
        lib.people.get_mut("p4").unwrap().name = "Sam Reed".into();
        let events = [
            json!({"action":{"tool":"search","query":"Sam Reed mother"},"result":{"results":[]}}),
            json!({"action":{"tool":"research_plan"},"result":{"graph":[{"id":"e2","kind":"relationship"}]}}),
            json!({"treeAssessment":{"expanded":true},"reportedCitations":["example"]}),
        ];
        plan.finish(&lib, &events);
        assert!(plan.history.people.is_empty());
        lib.people.get_mut("p4").unwrap().name = "Sam Reeds".into();
        plan.finish(&lib, &events);
        assert!(!plan.queue(&lib).contains(&"p2"));
        assert!(plan.queue(&lib).contains(&"p4"));
        plan.finish(&lib, &events[2..]);
        assert!(!plan.queue(&lib).contains(&"p2"));
        plan.finish(&lib, &events[2..]);
        assert!(plan.queue(&lib).contains(&"p2"));
    }
}
