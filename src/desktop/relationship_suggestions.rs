//! Unverified suggestions are attached to literal passages, never stored as evidence.
pub mod records;
use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

const NAME: &str = r"\p{Lu}[\p{L}’'-]+(?:[ \t]+(?:\p{Lu}\.|\p{Lu}[\p{L}’'-]+)){1,3}";
static PAIRS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
    r"(?m)(?:^|[.!?;\n][ \t]+)(?P<a>{NAME}),?[ \t]+(?i:(?:(?:is|was)[ \t]+)?(?:the[ \t]+)?(?P<role>mother|father|parent|daughter|son|sister|brother|spouse|wife|husband)[ \t]+of|(?P<marriage>(?:was |is )?married(?: to)?)|(?P<birth>(?:was )?born to))[ \t]+(?P<b>{NAME})(?:[ \t]+and[ \t]+(?P<other>{NAME}))?(?:[,.!;?\n]|$)"
)).unwrap()
});
static NAMED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(&format!(
    r"(?m)(?:^|[.!?;\n][ \t]+)(?P<a>{NAME})(?:[’']s|[ \t]+(?i:and (?:his|her)))[ \t]+(?i:(?P<role>mother|father|parent|daughter|son|sister|brother|spouse|wife|husband)),?[ \t]+(?:(?i:was|is)[ \t]+)?(?P<b>{NAME})(?:[,.!;?\n]|$)"
)).unwrap()
});

// In the notebook's schema 'to' holds the given role in relation to 'from'.
// Only consider full, directly named relatives. Never expand a surname here.
pub fn suggestions(fragment: &str) -> Vec<Value> {
    let mut rows = vec![];
    for (re, possessive) in [(&*PAIRS, false), (&*NAMED, true)] {
        for cap in re.captures_iter(fragment) {
            let subject = &cap["a"];
            let role = cap
                .name("role")
                .map_or(String::new(), |s| s.as_str().to_lowercase());
            let relationship = match role.as_str() {
                "mother" => "mother",
                "father" => "father",
                "parent" => "parent",
                "daughter" | "son" => "child",
                "sister" | "brother" => "sibling",
                _ if cap.name("birth").is_some() => "parent",
                _ => "spouse",
            };
            if relationship == "spouse" && cap.name("other").is_some() {
                continue;
            }
            for target in [cap.name("b"), cap.name("other")].into_iter().flatten() {
                let (from, to) = if possessive
                    || cap.name("birth").is_some()
                    || matches!(relationship, "spouse" | "sibling")
                {
                    (subject, target.as_str())
                } else {
                    (target.as_str(), subject)
                };
                if crate::research_plan::fold(from) == crate::research_plan::fold(to) {
                    continue;
                }
                let item = json!({"from":from,"role":relationship,"to":to,"unverified":true});
                if !rows.contains(&item) {
                    rows.push(item);
                }
                if rows.len() >= 8 {
                    return rows;
                }
            }
        }
    }
    rows
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn direction_and_shared_clauses_preserve_named_people() {
        for (source, owner, role, relative) in [
            (
                "Rae Quinn was the mother of Eli Quinn.",
                "Eli Quinn",
                "mother",
                "Rae Quinn",
            ),
            (
                "Cam Diaz and his wife, Pia Santos, arrived.",
                "Cam Diaz",
                "spouse",
                "Pia Santos",
            ),
            (
                "Léna J. Reed’s sister was Éva Reed.",
                "Léna J. Reed",
                "sibling",
                "Éva Reed",
            ),
            (
                "Lee Gray was married to Alex Park.",
                "Lee Gray",
                "spouse",
                "Alex Park",
            ),
        ] {
            assert_eq!(
                suggestions(source),
                vec![json!({"from":owner,"role":role,"to":relative,"unverified":true})],
                "{source}"
            );
        }
        let two = suggestions("Kai Park was born to Iris Moss and Alex Park.");
        assert_eq!(two.len(), 2);
        assert_eq!(two[1]["to"], "Alex Park");
        assert_eq!(two[0]["role"], "parent");
    }
    #[test]
    fn leave_negated_and_ambiguous_clauses_unresolved() {
        for source in [
            "Lee Gray was not the father of Kai Gray.",
            "Lee Gray may have married Rae Quinn.",
            "Ari Moss married an unknown person.",
            "Her parents were Lee and Kim Gray.",
            "Sam Park married Sam Park.",
            "Rae Quinn and Lee Park lived together.",
        ] {
            assert!(suggestions(source).is_empty(), "{source}");
        }
    }
}
