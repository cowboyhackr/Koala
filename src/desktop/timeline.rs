//! Review leads only. A match never mutates an identity or establishes a relationship.
use crate::{
    crawler,
    research_plan::{Records, fold},
};
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeSet, sync::LazyLock};

static MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\p{M}+").unwrap());
static TARGET: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b([\p{L}'’-]+(?: +[\p{L}'’-]+){1,3}?) +(?:was +)?born\b[^.\n]{0,55}?\b((?:1[5-9]|20)\d{2})\b").unwrap()
});
static NAME: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\p{Lu}[\p{L}.'’-]*(?: +\p{Lu}[\p{L}.'’-]*){1,5}$").unwrap());
static YEARS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(\d{4})\s*[-–—]\s*(\d{4})$").unwrap());

pub fn normalize(name: &str) -> String {
    let decomposed = icu_normalizer::DecomposingNormalizer::new_nfkd().normalize(name);
    fold(&MARK.replace_all(&decomposed, ""))
}
fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let (m, n) = (a.chars().count(), b.chars().count());
    if m < 4 || m.abs_diff(n) > 1 {
        return false;
    }
    let prefix = a.chars().zip(b.chars()).take_while(|(a, b)| a == b).count();
    a.chars()
        .skip(prefix + usize::from(m >= n))
        .eq(b.chars().skip(prefix + usize::from(n >= m)))
}
fn matches(query: &str, label: &str) -> bool {
    let name = normalize(label);
    !query.is_empty()
        && query
            .split_whitespace()
            .all(|q| name.split_whitespace().any(|w| similar(q, w)))
}
fn name(v: &Value) -> &str {
    v["name"]
        .as_str()
        .or_else(|| v["text"].as_str())
        .unwrap_or_default()
}
pub fn candidate(query: &str, v: &Value) -> bool {
    matches(query, name(v))
        || v["aliases"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .any(|s| matches(query, s))
}
#[derive(Default)]
pub struct Review {
    pub gaps: Vec<Value>,
    pub leads: Vec<Value>,
    pub questions: Vec<Value>,
}
impl Review {
    pub fn build<'a>(map: &Records, docs: impl IntoIterator<Item = &'a Value>, task: &str) -> Self {
        let mut review = Self::default();
        let targets = TARGET
            .captures_iter(task)
            .take(30)
            .map(|c| {
                let words: Vec<_> = c[1].split_whitespace().collect();
                let label = words[words.len() - 2..].join(" ");
                (normalize(&label), label, c[2].to_owned())
            })
            .collect::<Vec<_>>();
        let mut seen = BTreeSet::new();
        for doc in docs {
            if review.leads.len() >= 40 {
                break;
            }
            let Some((text, url)) = doc["text"].as_str().zip(doc["url"].as_str()) else {
                continue;
            };
            let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
            let mut prior = "";
            let mut version = None;
            for line in lines.by_ref() {
                if line.eq_ignore_ascii_case("Female") || line.eq_ignore_ascii_case("Male") {
                    continue;
                }
                if let Some(years) = YEARS.captures(line)
                    && NAME.is_match(prior)
                    && seen.insert((prior, line, url))
                {
                    let number = *version.get_or_insert_with(|| crawler::version_id(doc));
                    review.leads.push(json!({"name":prior,"dates":line,"url":url,"versionId":number,"provisional":true}));
                    for (target, _, year) in &targets {
                        if year != &years[1] && matches(target, prior) {
                            review.questions.push(json!({"text":format!("Check birth year and identity for {prior}"),"taskYear":year,"sourceYear":&years[1],"versionId":number,"nextStep":"Check birth or census records."}));
                        }
                    }
                    if review.leads.len() >= 40 {
                        break;
                    }
                }
                prior = line;
            }
        }
        let people: Vec<_> = map
            .values()
            .filter(|r| r["action"] == "person" || r["kind"] == "person")
            .collect();
        if targets.is_empty()
            && map
                .values()
                .any(|r| matches!(r["role"].as_str(), Some("mother" | "father")))
        {
            for p in people.iter().take(30) {
                review.visit(map, Some(p), name(p), 0, 1);
            }
        }
        for (query, label, _) in targets {
            let candidates: Vec<_> = people
                .iter()
                .copied()
                .filter(|p| candidate(&query, p))
                .collect();
            if candidates.len() > 1 {
                review.questions.push(json!({"text":format!("Resolve identity for {label}"),"candidates":candidates.iter().map(|r|&r["key"]).collect::<Vec<_>>(),"nextStep":"Compare names, dates and places."}));
            }
            review.visit(
                map,
                if candidates.len() == 1 {
                    Some(candidates[0])
                } else {
                    None
                },
                &label,
                0,
                3,
            );
        }
        review
    }
    fn visit(
        &mut self,
        map: &Records,
        person: Option<&Value>,
        label: &str,
        depth: usize,
        limit: usize,
    ) {
        if depth >= limit {
            return;
        }
        for role in ["father", "mother"] {
            let ids: BTreeSet<_> = map
                .values()
                .filter(|r| {
                    r["action"] == "relationship"
                        && r["role"] == role
                        && person.is_some_and(|p| p["key"] == r["from"])
                })
                .filter_map(|r| r["to"].as_str())
                .collect();
            if ids.is_empty() {
                self.gaps.push(json!({"subject":label,"property":role,"value":"Missing structured link","generation":depth+1}));
            } else if ids.len() == 1
                && let Some(p) = ids.first().and_then(|id| map.get(*id))
            {
                self.visit(map, Some(p), name(p), depth + 1, limit);
            }
        }
    }
}

#[test]
fn matching_is_for_review_and_preserves_distinct_people() {
    let record = json!({"name":"Léna Riley","aliases":["Helena May"]});
    assert!(candidate(&normalize("Lena Riley"), &record));
    assert!(candidate(&normalize("Helina May"), &record));
    assert!(!candidate(&normalize("Helena Ray"), &record));
    assert!(!candidate(&normalize("Lenora Vale"), &record));
    assert!(!candidate("", &record));
}

#[test]
fn date_disagreements_and_duplicate_people_are_questions_only() {
    let mut map = Records::new();
    for k in ["first", "second"] {
        map.insert(
            k.into(),
            json!({"name":"Alex Bryant","kind":"person","key":k}),
        );
    }
    let page = json!({"url":"https://example.org/year","text":"Alex Bryant\nMale\n1878–1941\nAlex Bryant\n1878–1941"});
    let old = map.clone();
    let report = Review::build(&map, [&page], "Check Alex Bryant was born in 1880.");
    assert_eq!(report.leads.len(), 1);
    assert_eq!(report.questions.len(), 2);
    assert_eq!(report.questions[0]["sourceYear"], "1878");
    assert_eq!(report.questions[0]["taskYear"], "1880");
    assert_eq!(
        report.questions[1]["candidates"].as_array().unwrap().len(),
        2
    );
    assert_eq!(report.gaps.len(), 2);
    assert_eq!(map, old);
    assert!(Review::build(&map, [], "Unrelated task").gaps.is_empty());
}

#[test]
fn known_links_advance_one_generation_and_cycles_are_bounded() {
    let mut map = Records::new();
    map.insert(
        "root".into(),
        json!({"key":"root","action":"person","text":"Kim Hart"}),
    );
    map.insert(
        "b".into(),
        json!({"key":"b","kind":"person","name":"Lane Hart"}),
    );
    map.insert(
        "r".into(),
        json!({"action":"relationship","role":"mother","from":"root","to":"b"}),
    );
    let task = "Kim Hart born 1900.";
    let r = Review::build(&map, [], task);
    assert_eq!(r.gaps.len(), 3);
    assert!(
        r.gaps
            .iter()
            .any(|g| g["subject"] == "Lane Hart" && g["generation"] == 2)
    );
    map.insert(
        "s".into(),
        json!({"action":"relationship","role":"mother","from":"b","to":"root"}),
    );
    let r = Review::build(&map, [], task);
    assert_eq!(r.gaps.len(), 3);
    assert!(
        r.gaps
            .iter()
            .all(|r| r["generation"].as_u64().unwrap() <= 3)
    );
}
