//! Local-only review of matching names. Never edits the research graph or grants
//! an agent access to an imported document.
use super::{Leads, normalize};
use crate::{crawler, engine, names::Groups, research::Library, store::Chat};
use regex::Regex;
use std::{
    collections::{BTreeMap, BTreeSet},
    sync::LazyLock,
};

#[derive(Default, Debug)]
pub struct Match {
    pub id: String,
    pub name: String,
    years: BTreeSet<String>,
    imports: BTreeSet<String>,
    hosts: BTreeSet<String>,
    versions: BTreeSet<u64>,
}
impl Match {
    pub fn conflict(&self) -> bool {
        self.years.len() > 1 || self.imports.len() > 1
    }
    pub fn description(&self) -> String {
        self.years
            .iter()
            .cloned()
            .chain(self.hosts.iter().cloned())
            .chain(self.versions.iter().map(|n| format!("v{n}")))
            .chain(self.imports.iter().map(|n| format!("GEDCOM {n}")))
            .collect::<Vec<_>>()
            .join(" · ")
    }
}
static YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:1[0-9]{3}|20[0-9]{2})\b").unwrap());
static BORN: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"^(?:was )?born (?:on )?(?:[0-9]{1,2} \p{L}+ |in )?((?:1[0-9]{3}|20[0-9]{2}))\b")
        .unwrap()
});

#[derive(Default)]
pub struct Review {
    pub owner: String,
    pub rows: Vec<Match>,
}
impl Review {
    pub fn documents(chats: &[Chat], owner: &str) -> Vec<(String, String, u64)> {
        if owner.is_empty() {
            return vec![];
        }
        let mut docs = Vec::new();
        let mut seen = BTreeSet::new();
        for c in chats.iter().filter(|c| c.agent == owner) {
            let mut authorized = false;
            for e in &c.events {
                if e.get("request").is_some() {
                    authorized = e["scope"] == "agent" && e["agent"] == owner;
                }
                if !authorized
                    || e.get("scope").is_some_and(|s| s != "agent")
                    || e.get("agent").is_some_and(|a| a != owner)
                    || e["result"].get("error").is_some()
                {
                    continue;
                }
                for p in crawler::pages(e) {
                    if p.get("error").is_some() {
                        continue;
                    }
                    if let (Some(url), Some(text)) = (p["url"].as_str(), p["text"].as_str()) {
                        let version = crawler::version_id(p);
                        if seen.insert(version) {
                            docs.push((url.into(), text.into(), version));
                        }
                    }
                }
            }
        }

        docs
    }
    pub fn build(
        docs: Vec<(String, String, u64)>,
        owner: &str,
        lib: &Library,
        imports: &Leads,
        groups: &Groups,
    ) -> Self {
        let mut rows = vec![];
        let mut by_name: BTreeMap<String, Vec<usize>> = BTreeMap::new();
        if owner.is_empty() {
            return Self::default();
        }
        for (id, person) in &lib.people {
            let mut r = Match {
                id: id.clone(),
                name: person.name.clone(),
                ..Default::default()
            };
            if let Some(y) = YEAR.find(&person.detail) {
                r.years.insert(y.as_str().into());
            }
            for name in std::iter::once(person.name.as_str()).chain(groups.variants(&person.name)) {
                let n = normalize(name);
                if n.contains(' ') {
                    by_name.entry(n).or_default().push(rows.len());
                }
            }
            rows.push(r);
        }
        for (id, p) in &imports.people {
            if let Some(ix) = by_name.get(&normalize(&p.name)) {
                for &i in ix {
                    rows[i].imports.insert(id.clone());
                    if let Some(y) = YEAR.find(&p.birth) {
                        rows[i].years.insert(y.as_str().into());
                    }
                }
            }
        }
        let mut starts = std::collections::HashMap::<&str, Vec<(&str, &[usize])>>::new();
        for (name, ids) in &by_name {
            if let Some((first, rest)) = name.split_once(' ') {
                starts.entry(first).or_default().push((rest, ids));
            }
        }
        let mut seen = BTreeSet::new();
        let mut visit = |url: &str, text: &str, version: Option<u64>| {
            let Ok(url) = crate::services::public_url(url) else {
                return;
            };
            let Some(host) = url.host_str() else { return };
            let host = host.strip_prefix("www.").unwrap_or(host);
            let body = normalize(text);
            if body.is_empty() || !seen.insert(engine::version(&body)) {
                return;
            }
            let mut remaining = body.as_str();
            while let Some((first, next)) = remaining.split_once(' ') {
                remaining = next;
                let Some(options) = starts.get(first) else {
                    continue;
                };
                for &(rest, ids) in options {
                    let Some(after) = next.strip_prefix(rest) else {
                        continue;
                    };
                    if !after.is_empty() && !after.starts_with(' ') {
                        continue;
                    }
                    let birth = BORN.captures(after.trim_start());
                    for &i in ids {
                        let row = &mut rows[i];
                        row.hosts.insert(host.to_owned());
                        if let Some(n) = version {
                            row.versions.insert(n);
                        }
                        if let Some(ref m) = birth {
                            row.years.insert(m[1].to_owned());
                        }
                    }
                }
            }
        };
        for (url, text, version) in docs {
            visit(&url, &text, Some(version));
        }
        for n in &imports.notes {
            visit(&n.url, &n.text, None);
        }
        rows.retain(|r| !r.imports.is_empty() || r.hosts.len() >= 2);
        rows.sort_by_key(|r| !r.conflict());
        Self {
            owner: owner.into(),
            rows,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::family::fixture;
    use serde_json::json;
    #[test]
    fn receipts_require_an_owned_request_and_a_successful_capture() {
        let page = json!({"action":{"tool":"open_page"},"result":{"url":"https://example.org/one","text":"Sample One"}});
        let mut error = page.clone();
        error["result"]["error"] = json!("Failed");
        let mut other = page.clone();
        other["result"]["url"] = json!("https://example.org/two");
        let request = json!({"scope":"agent","agent":"a","request":{}});
        let chats = [
            Chat {
                agent: "a".into(),
                events: vec![
                    other.clone(),
                    request.clone(),
                    error,
                    page.clone(),
                    page,
                    json!({"scope":"legacy","request":{}}),
                    other.clone(),
                ],
                ..Default::default()
            },
            Chat {
                agent: "b".into(),
                events: vec![request, other],
                ..Default::default()
            },
        ];
        let docs = Review::documents(&chats, "a");
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].0, "https://example.org/one");
        assert!(Review::documents(&chats, "b").is_empty());
        assert!(Review::documents(&chats, "").is_empty());
    }
    #[test]
    fn names_require_distinct_hosts_and_text_or_a_private_import() {
        let mut lib = fixture();
        lib.people.get_mut("p1").unwrap().name = "Morgan West".into();
        let g = Groups::parse("Morgan West | Mo West").unwrap();
        let empty = Leads::default();
        let mut docs = vec![
            (
                "https://example.org/a".into(),
                "Mo West was born in 1906. Alex".into(),
                1,
            ),
            (
                "https://example.net/a".into(),
                "MO WEST was born in 1906 Alex.".into(),
                2,
            ),
            (
                "https://www.example.org/c".into(),
                "Morgan West, born 1906".into(),
                3,
            ),
            (
                "https://example.net/b".into(),
                "Morgan Wester. Alex".into(),
                4,
            ),
        ];
        assert!(
            Review::build(docs.clone(), "a", &lib, &empty, &g)
                .rows
                .is_empty()
        );
        docs.push((
            "https://example.net/c".into(),
            "Morgan West was born on 9 June 1907.".into(),
            5,
        ));
        let r = Review::build(docs, "a", &lib, &empty, &g);
        assert_eq!(r.rows.len(), 1);
        assert!(r.rows[0].conflict());
        assert_eq!(
            r.rows[0].description(),
            "1906 · 1907 · example.net · example.org · v1 · v3 · v5"
        );
        let mut leads = super::super::parse(
            "0 HEAD\n0 @S1@ INDI\n1 NAME Mo /West/\n1 BIRT\n2 DATE 1906\n0 TRLR",
        )
        .unwrap();
        let r = Review::build(vec![], "a", &lib, &leads, &g);
        assert!(!r.rows[0].conflict());
        leads.people.insert("S2".into(), leads.people["S1"].clone());
        assert!(Review::build(vec![], "a", &lib, &leads, &g).rows[0].conflict());
        assert_eq!(lib.revision, 7);
        assert!(!leads.shared);
    }
}
