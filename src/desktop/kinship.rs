//! Check only the two identities and direction supplied by the model.
use crate::research_plan::{contains, fold};
use regex::Regex;
use std::sync::LazyLock;

static PAIR: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bparents[,:]? +(\p{Lu}[\p{L}.’'-]*(?: +\p{Lu}\.?)?) +and +\p{Lu}[\p{L}’'-]+(?: +\p{Lu}\.?)?(?: +\([\p{L}’'-]+\))? +(\p{Lu}[\p{L}’'-]+)(?:[,;.\n]|$)").unwrap()
});
static PARENS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s*\([^()]+\)\s*").unwrap());
pub fn direct(quote: &str, name: &str) -> bool {
    contains(quote, name) || contains(&PARENS.replace_all(quote, " "), name)
}
pub fn shared(quote: &str, name: &str, role: &str) -> bool {
    if !matches!(role, "mother" | "father" | "parent") || direct(quote, name) {
        return false;
    }
    let Some((given, last)) = name.trim().rsplit_once(' ') else {
        return false;
    };
    PAIR.captures_iter(quote)
        .any(|m| fold(&m[1]) == fold(given) && fold(&m[2]) == fold(last))
}

pub fn specific(title: &str, quote: &str, from: &str, to: &str, role: &str) -> bool {
    if contains(title, "obituary")
        && (contains(quote, "his") || contains(quote, "her"))
        && !contains(title, from)
    {
        return false;
    }
    let roles: &[&str] = match role {
        "uncle" => &["uncle", "uncles"],
        "aunt" => &["aunt", "aunts"],
        "grandchild" => &[
            "grandchild",
            "grandchildren",
            "grandson",
            "grandsons",
            "granddaughter",
            "granddaughters",
        ],
        "son-in-law" | "daughter-in-law" => &[role],
        _ => return true,
    };
    let target = format!("{} ", fold(to));
    quote.split([';', '\n']).any(|part| {
        let words = format!(" {} ", fold(part));
        roles.iter().any(|r| {
            let prefix = format!(" {} ", fold(r));
            words.match_indices(&prefix).any(|(i, _)| {
                let rest = &words[i + prefix.len()..];
                ["", "rev ", "fr ", "father "].iter().any(|s| {
                    rest.strip_prefix(s)
                        .is_some_and(|name| name.starts_with(&target))
                })
            })
        })
    })
}
#[test]
fn extended_roles_stay_with_the_named_relative() {
    let quote = "His uncle, Rev. Lake Gray; his aunt, Cam Reed.";
    assert!(specific(
        "Obituary of Lee Hill",
        quote,
        "Lee Hill",
        "Lake Gray",
        "uncle"
    ));
    assert!(!specific(
        "Obituary of Lee Hill",
        quote,
        "Lee Hill",
        "Cam Reed",
        "uncle"
    ));
    assert!(!specific(
        "Obituary of Kim Hill",
        quote,
        "Lee Hill",
        "Cam Reed",
        "aunt"
    ));
    assert!(direct("Lyn (Stone) Gray", "Lyn Gray"));
}
