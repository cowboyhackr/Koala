// Alias groups are user supplied search leads. They do not merge evidence,
// change IDs or promote provisional identities.
use crate::{research::Library, store::Result};
use std::collections::HashMap;
fn normalize(name: &str) -> String {
    name.split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}
#[derive(Default)]
pub struct Groups {
    names: Vec<Vec<String>>,
    index: HashMap<String, usize>,
}
impl Groups {
    pub fn parse(raw: &str) -> Result<Self> {
        let mut groups = Self::default();
        for line in raw.lines().filter(|s| !s.trim().is_empty()) {
            let group: Vec<_> = line.split('|').map(|n| n.trim().to_string()).collect();
            if !(2..=20).contains(&group.len()) || groups.names.len() >= 250 {
                return Err("Use 2–20 names per line and up to 250 groups.".into());
            }
            for name in &group {
                let key = normalize(name);
                if !(2..=110).contains(&name.chars().count())
                    || key.is_empty()
                    || name
                        .chars()
                        .any(|c| !c.is_alphabetic() && !" .’'()-".contains(c))
                {
                    return Err("Check the names in the alias groups.".into());
                }
                if groups.index.insert(key, groups.names.len()).is_some() {
                    return Err("Use each name in one alias group only.".into());
                }
            }
            groups.names.push(group)
        }
        Ok(groups)
    }
    pub fn same(&self, a: &str, b: &str) -> bool {
        let left = normalize(a);
        let right = normalize(b);
        !left.is_empty()
            && (left == right
                || self
                    .index
                    .get(&left)
                    .is_some_and(|g| self.index.get(&right) == Some(g)))
    }
    pub fn variants(&self, name: &str) -> Vec<&str> {
        let key = normalize(name);
        self.index
            .get(&key)
            .into_iter()
            .flat_map(|i| self.names[*i].iter())
            .filter(|s| normalize(s) != key)
            .map(String::as_str)
            .collect()
    }
    pub fn possible<'a>(&self, lib: &'a Library, id: &str, provisional: bool) -> Vec<&'a str> {
        let Some(person) = lib.people.get(id) else {
            return vec![];
        };
        let mut names = self
            .variants(&person.name)
            .into_iter()
            .map(normalize)
            .collect::<Vec<_>>();
        names.push(normalize(&person.name));
        lib.people
            .iter()
            .filter(|(key, p)| *key != id && (provisional || p.confirmed))
            .filter_map(|(key, p)| {
                let right = normalize(&p.name);
                names
                    .iter()
                    .any(|a| !a.is_empty() && (a == &right || similar(a, &right)))
                    .then_some(key.as_str())
            })
            .collect()
    }
}
fn similar(a: &str, b: &str) -> bool {
    fn first(n: &str) -> &str {
        match n {
            "jim" | "jimmy" => "james",
            "rudy" => "rudolph",
            "bob" => "robert",
            "bill" => "william",
            "beth" => "elizabeth",
            "kate" => "katherine",
            "jack" => "john",
            "peggy" => "margaret",
            _ => n,
        }
    }
    let x: Vec<_> = a.split_whitespace().collect();
    let y: Vec<_> = b.split_whitespace().collect();
    if x.len() < 2 || y.len() < 2 || first(x[0]) != first(y[0]) {
        return false;
    }
    if x.len() > 2
        && y.len() > 2
        && x.last() == y.last()
        && x[1].chars().next() != y[1].chars().next()
    {
        return false;
    }
    x[1..]
        .iter()
        .any(|word| word.chars().count() > 2 && y[1..].contains(word))
}

#[test]
fn groups_are_explicit_and_similarity_is_only_a_review_hint() {
    let groups = Groups::parse("Robin Park | Robyn Park\nElise Reed | Elise Stone").unwrap();
    assert!(groups.same(" ROBIN-PARK ", "Robyn Park"));
    assert_eq!(groups.variants("Elise Reed"), ["Elise Stone"]);
    assert!(!groups.same("Robin Park", "Elise Reed"));
    assert!(Groups::parse("One | Two\ntwo | Three").is_err());
    assert!(Groups::parse("One |  ").is_err());
    assert!(Groups::parse("One").is_err());
    assert!(similar("robert t swift", "bob swift"));
    assert!(!similar("robert t swift", "bob g swift"));
    assert!(!similar("robert t swift", "bob tree"));
    assert!(!groups.same("Bob Swift", "Robert Swift"));
}
