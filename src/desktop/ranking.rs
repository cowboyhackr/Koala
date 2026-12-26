//! Local, scope-bound matching of saved passages. No embeddings or external calls.
use crate::{research_plan::Records, timeline::normalize};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::LazyLock,
};

static TERMS: LazyLock<HashMap<&'static str, &'static str>> = LazyLock::new(|| {
    let mut terms = HashMap::new();
    for group in [
        "parent mother father parents paternal maternal dad mom",
        "sibling siblings sister brother sisters brothers",
        "child children daughter son daughters sons offspring",
        "spouse wife husband married marriage wedding spouses",
        "birth born birthday birthplace",
        "death died deceased obituary obituaries funeral burial passed",
        "family ancestor ancestors ancestry genealogy relatives",
        "treatment therapy treatments drug medication intervention",
        "outcome outcomes results efficacy response effectiveness",
        "safety toxicity adverse complications",
        "study studies research experiment trial trials",
        "residence location home lived resident",
        "career employment profession occupation",
        "education school university college",
    ] {
        let key = group.split_whitespace().next().unwrap();
        for word in group.split_whitespace() {
            terms.insert(word, key);
        }
    }
    terms
});
static STOP: LazyLock<HashSet<&'static str>> = LazyLock::new(|| {
    "the and that for from how with his her was are were who what when where which may this have had she but their also find search about agent instructions report source sources use only not all into than".split_whitespace().collect()
});

#[derive(Default)]
pub struct Query {
    aliases: HashMap<String, String>,
    targets: HashSet<String>,
}
impl Query {
    pub fn new(text: &str, records: &Records) -> Self {
        let mut q = Self::default();
        for r in records.values() {
            let Some(name) = r["name"].as_str() else {
                continue;
            };
            let canonical = normalize(name);
            let Some(first) = canonical.split_whitespace().next() else {
                continue;
            };
            for alias in r["aliases"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(Value::as_str)
            {
                let key = normalize(alias);
                if key.split_whitespace().count() == 1 {
                    q.aliases.insert(key, first.into());
                }
            }
        }
        q.targets = q.words(text);
        q
    }
    fn words(&self, text: &str) -> HashSet<String> {
        normalize(text)
            .split_whitespace()
            .filter(|w| w.chars().count() >= 3 && !STOP.contains(w))
            .map(|w| {
                self.aliases
                    .get(w)
                    .cloned()
                    .unwrap_or_else(|| TERMS.get(w).copied().unwrap_or(w).to_owned())
            })
            .collect()
    }
    pub fn rank(&self, title: &str, passages: &mut Vec<Value>) -> f64 {
        if self.targets.is_empty() {
            return 0.;
        }
        let mut scored = vec![];
        for row in passages.drain(..) {
            let terms = self.words(row["quote"].as_str().unwrap_or_default());
            let overlap = terms.intersection(&self.targets).count();
            if overlap > 0 {
                let links = row["links"].as_array().map_or(0, Vec::len).min(4);
                let score = overlap as f64 / (terms.len() as f64).sqrt() + links as f64 * 0.13;
                scored.push((score, row));
            }
        }
        scored.sort_by(|a, b| b.0.total_cmp(&a.0));
        let best = scored.first().map_or(0., |row| row.0);
        passages.extend(scored.into_iter().map(|(_, v)| v));
        best + if self.words(title).is_disjoint(&self.targets) {
            0.
        } else {
            0.1
        }
    }
}
#[test]
fn local_aliases_rank_exact_passages_without_changing_them() {
    use serde_json::json;
    let mut records = Records::new();
    records.insert("p".into(), json!({"name":"Renée Reed","aliases":["Rena"]}));
    let q = Query::new("Rena spouse", &records);
    let best = json!({"quote":"Renée married in May.","links":["married"]});
    let mut rows = vec![
        json!({"quote":"A marriage record from the local register."}),
        json!({"quote":"Unrelated date"}),
        best.clone(),
    ];
    assert!(q.rank("Book", &mut rows) > 0.);
    assert_eq!(rows[0], best);
    assert_eq!(rows.len(), 2);
    let mut blank = vec![best];
    assert_eq!(
        Query::new("Rena", &Records::new()).rank("Book", &mut blank),
        0.
    );
    assert!(blank.is_empty());
}
