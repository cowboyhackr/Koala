//! Review citations for one subject and property or directed relationship.
//! Merge source groups transitively, including across conflicting answers.
use crate::research_plan::{Records, fold};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use url::Url;

fn root(parent: &mut [usize], mut i: usize) -> usize {
    while parent[i] != i {
        parent[i] = parent[parent[i]];
        i = parent[i];
    }
    i
}
fn field<'a>(v: &'a Value, key: &str) -> &'a str {
    v[key].as_str().unwrap_or_default()
}
pub fn subject(v: &Value) -> Option<(&str, &str, &str)> {
    let kind = field(v, "action");
    match kind {
        "claim" => Some((kind, field(v, "subject"), field(v, "property"))),
        "relationship" if v["role"].is_string() => Some((kind, field(v, "from"), field(v, "role"))),
        _ => None,
    }
}
pub fn grouped(map: &Records, item: &Value) -> Vec<Value> {
    let Some(topic) = subject(item) else {
        return vec![];
    };
    compare(topic.0, map.values().filter(|v| subject(v) == Some(topic)))
}
pub fn compare<'a>(kind: &str, records: impl IntoIterator<Item = &'a Value>) -> Vec<Value> {
    let mut parent = Vec::new();
    let mut signatures = HashMap::new();
    let mut answers: BTreeMap<String, Vec<(usize, &Value)>> = BTreeMap::new();
    for r in records {
        let Ok(url) = Url::parse(field(r, "url")) else {
            continue;
        };
        let Some(host) = url.host_str() else { continue };
        let value = if kind == "claim" {
            fold(field(r, "value"))
        } else {
            field(r, "to").to_owned()
        };
        let quote = fold(field(r, "quote"));
        if quote.is_empty() || value.is_empty() {
            continue;
        }
        let index = parent.len();
        parent.push(index);
        for (kind, s) in [
            (
                "host",
                host.trim_end_matches('.')
                    .trim_start_matches("www.")
                    .to_owned(),
            ),
            ("quote", quote),
            ("version", field(r, "version").into()),
            ("origin", fold(field(r, "origin"))),
        ] {
            if !s.is_empty()
                && let Some(i) = signatures.insert((kind, s), index)
            {
                let left = root(&mut parent, index);
                let right = root(&mut parent, i);
                parent[left] = right;
            }
        }
        answers.entry(value).or_default().push((index, r));
    }
    let field_name = if kind == "claim" { "value" } else { "to" };
    answers
        .into_values()
        .map(|group| {
            let value = &group[0].1[field_name];
            let mut sources = BTreeSet::new();
            let mut kinds = BTreeSet::new();
            let mut citations = vec![];
            for (index, r) in group {
                citations.push(&r["key"]);
                if r["inferredSurname"] != true {
                    sources.insert(root(&mut parent, index));
                    kinds.insert(r["sourceType"].as_str().unwrap_or("unknown"));
                }
            }
            json!({
                "value": value,
                "citations": citations,
                "sourceTypes": kinds,
                "possibleIndependentSources": sources.len()
            })
        })
        .collect()
}
pub fn support<'a>(groups: &'a [Value], r: &Value) -> Option<&'a Value> {
    groups.iter().find(|g| {
        g["citations"]
            .as_array()
            .is_some_and(|v| v.contains(&r["key"]))
    })
}
pub fn review(groups: &[Value], r: &Value) -> &'static str {
    if r["inferredSurname"] == true {
        return "Provisional. Verify the shared surname.";
    }
    if groups.len() > 1
        && (r["action"] == "claim" || matches!(r["role"].as_str(), Some("father" | "mother")))
    {
        return "Conflicting evidence";
    }
    if let Some(group) = support(groups, r)
        && group["possibleIndependentSources"].as_u64().unwrap_or(0) >= 2
    {
        if group["sourceTypes"]
            .as_array()
            .is_some_and(|v| v.iter().any(|t| t == "original"))
        {
            return "Distinct source groups. Confirm identity.";
        }
        return "Provisional. Check an original record.";
    }
    "Provisional. Independent record required."
}

#[test]
fn copies_and_bridge_citations_cannot_inflate_the_count() {
    let mut map = Records::default();
    for (k, host, quote, digest, origin) in [
        ("a", "example.org", "same text", "1", "record"),
        ("b", "www.example.org", "other", "2", "two"),
        ("c", "archive.example.org", "Same text.", "3", "three"),
        ("d", "example.net", "different", "4", "four"),
        ("e", "example.edu", "distant", "4", "RECORD"),
    ] {
        map.insert(k.into(),json!({"key":k,"action":"relationship","role":"father","from":"subject","to":"parent","quote":quote,"version":digest,"origin":origin,"url":format!("https://{host}/{k}"),"sourceType":"index"}));
    }
    assert_eq!(grouped(&map, &map["a"])[0]["possibleIndependentSources"], 1);
    let mut independent = map["d"].clone();
    independent["key"] = json!("f");
    independent["url"] = json!("https://example.com/6");
    independent["quote"] = json!("Unrelated wording");
    independent["version"] = json!("6");
    independent["origin"] = json!("six");
    independent["sourceType"] = json!("original");
    map.insert("f".into(), independent.clone());
    let rows = grouped(&map, &map["a"]);
    assert_eq!(rows[0]["possibleIndependentSources"], 2);
    assert!(review(&rows, &map["a"]).contains("Confirm identity"));
    independent["to"] = json!("another");
    independent["from"] = json!("parent");
    map.insert("g".into(), independent);
    assert_eq!(grouped(&map, &map["a"]), rows);
}
