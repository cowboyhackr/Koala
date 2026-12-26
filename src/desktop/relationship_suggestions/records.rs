//! Literal records only. Keep both names and the role in one passage.
//! Suggestions never update the notebook, approvals or preview by themselves.
use crate::research_plan::fold;
use regex::Regex;
use serde_json::{Value, json};
use std::{collections::BTreeMap, sync::LazyLock};

static FULL: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\p{Lu}[\p{L}’'.-]*(?: +\p{Lu}[\p{L}’'.-]*){1,6}$").unwrap());
static LABELED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(bride|groom)(?:['’]s)?(?: (father|mother|maiden name))?\s*:\s*(.*)$")
        .unwrap()
});
static BIRTH: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\bWhen ([\p{Lu}][\p{L}’'. -]{2,100}?) was born (?:on \d{1,2} [A-Za-z]+ |in )\d{4}, (?:in [^;\n]{1,150}?, )?(?:his|her) father, ([^,\n]{2,100}), was \d{1,3} and (?:his|her) mother, ([^,\n]{2,100}), was \d{1,3}\.").unwrap()
});
static SPACE: LazyLock<Regex> = LazyLock::new(|| Regex::new(" {2,}").unwrap());
static BREAK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\r?\n[ \t]*\r?\n").unwrap());

fn name(s: &str) -> Option<String> {
    let s = s.trim();
    if s.len() > 240 {
        return None;
    }
    let label = if let Some((last, first)) = s.split_once(',') {
        if last.is_empty() || first.trim().is_empty() {
            return None;
        }
        format!("{} {}", first.trim(), last.trim())
    } else {
        s.to_string()
    };
    (FULL.is_match(&label) && label.chars().count() <= 120).then_some(label)
}
fn role(s: &str) -> Option<&'static str> {
    Some(match s.trim().to_ascii_lowercase().as_str() {
        "head" => "head",
        "wife" | "husband" | "spouse" => "spouse",
        "child" | "son" | "daughter" => "child",
        "father" => "father",
        "mother" => "mother",
        "sister" | "brother" | "sibling" => "sibling",
        "grandchild" | "grandson" | "granddaughter" => "grandchild",
        _ => return None,
    })
}
fn row(line: &str) -> Option<(String, &'static str)> {
    let cells: Vec<_> = if line.contains('\t') {
        line.split('\t').collect()
    } else if line.contains('|') {
        line.trim_matches('|').split('|').collect()
    } else if let Some((a, b)) = line.split_once(':') {
        vec![a, b]
    } else {
        SPACE.split(line).collect()
    };
    let mut roles = cells
        .iter()
        .enumerate()
        .filter_map(|(i, s)| Some((i, role(s)?)));
    let (i, kind) = roles.next()?;
    if roles.next().is_some() {
        return None;
    }
    let person = name(cells.get(if i == 0 { 1 } else { i - 1 })?)?;
    Some((person, kind))
}

pub(super) struct Pair<'a> {
    pub quote: &'a str,
    pub from: String,
    pub role: &'static str,
    pub to: String,
}
fn pairs<'a>(title: &str, text: &'a str) -> Vec<Pair<'a>> {
    let mut pairs = Vec::new();
    let intro =
        format!("{title} {}", text.chars().take(300).collect::<String>()).to_ascii_lowercase();
    let mut head = None;
    if text.contains('\t') || intro.contains("census") || intro.contains("household") {
        let mut start = 0;
        for line in text.split_inclusive('\n') {
            let raw = line.trim_end_matches(['\r', '\n']);
            let end = start + raw.len();
            let offset = start;
            start += line.len();
            let lower = raw.to_ascii_lowercase();
            if raw.trim().is_empty() || lower.contains("dwelling") || lower.contains("household") {
                head = None;
                continue;
            }
            let Some((person, kind)) = row(raw) else {
                head = None;
                continue;
            };
            if kind == "head" {
                head = Some((offset, person));
                continue;
            }
            if let Some((first, from)) = &head {
                let quote = text[*first..end].trim();
                if quote.chars().count() > 1200 {
                    head = None;
                    continue;
                }
                if fold(from) != fold(&person) {
                    pairs.push(Pair {
                        from: from.clone(),
                        role: kind,
                        to: person,
                        quote,
                    });
                }
            }
            if pairs.len() >= 1000 {
                break;
            }
        }
    }
    if intro.contains("marriage")
        || intro.contains("wedding")
        || text.to_ascii_lowercase().contains("bride:")
    {
        for block in BREAK.split(text) {
            if pairs.len() >= 1000 {
                break;
            }
            let quote = block.trim();
            if quote.chars().count() > 1200 {
                continue;
            }
            let mut labels = BTreeMap::new();
            for line in quote.lines() {
                let Some(c) = LABELED.captures(line.trim()) else {
                    continue;
                };
                let key = (
                    c[1].to_ascii_lowercase(),
                    c.get(2)
                        .map_or(String::new(), |m| m.as_str().to_ascii_lowercase()),
                );
                labels
                    .entry(key)
                    .and_modify(|v| *v = None)
                    .or_insert_with(|| name(&c[3]));
            }
            let get = |side: &str, role: &str| {
                labels
                    .get(&(side.to_owned(), role.to_owned()))
                    .and_then(Option::as_ref)
            };
            let (Some(bride), Some(groom)) = (get("bride", ""), get("groom", "")) else {
                continue;
            };
            if fold(bride) == fold(groom) {
                continue;
            }
            pairs.push(Pair {
                from: groom.clone(),
                role: "spouse",
                to: bride.clone(),
                quote,
            });
            for (side, from) in [("bride", bride), ("groom", groom)] {
                for role in ["father", "mother"] {
                    if let Some(to) = get(side, role)
                        && fold(to) != fold(from)
                        && fold(to) != fold(bride)
                        && fold(to) != fold(groom)
                    {
                        pairs.push(Pair {
                            from: from.clone(),
                            role,
                            to: to.clone(),
                            quote,
                        });
                    }
                }
            }
        }
    }
    for c in BIRTH.captures_iter(text) {
        if pairs.len() >= 1000 {
            break;
        }
        let (Some(from), Some(father), Some(mother)) = (name(&c[1]), name(&c[2]), name(&c[3]))
        else {
            continue;
        };
        if fold(&father) == fold(&mother)
            || fold(&from) == fold(&father)
            || fold(&from) == fold(&mother)
        {
            continue;
        }
        for (role, to) in [("father", father), ("mother", mother)] {
            pairs.push(Pair {
                from: from.clone(),
                role,
                to,
                quote: c.get(0).unwrap().as_str(),
            });
        }
    }
    pairs
}

pub fn passages(title: &str, text: &str) -> Vec<Value> {
    let mut rows = BTreeMap::new();
    for pair in pairs(title, text) {
        let offset = pair.quote.as_ptr() as usize - text.as_ptr() as usize;
        // Children at different rows share the same head and start offset,
        // but each needs its own complete, verbatim citation.
        let row=rows.entry((offset,pair.quote.len())).or_insert_with(||json!({"quote":pair.quote,"names":[],"dates":crate::research_plan::years(pair.quote),"links":[],"relationshipSuggestions":[]}));
        for who in [&pair.from, &pair.to] {
            let names = row["names"].as_array_mut().unwrap();
            if !names.contains(&json!(who)) {
                names.push(json!(who));
            }
        }
        row["links"].as_array_mut().unwrap().push(json!(pair.role));
        row["relationshipSuggestions"]
            .as_array_mut()
            .unwrap()
            .push(json!({"from":pair.from,"to":pair.to,"role":pair.role,"unverified":true}));
    }
    let (mut bytes, mut chars) = (0, 0);
    rows.into_iter()
        .map(|((i, _), mut row)| {
            chars += text[bytes..i].chars().count();
            bytes = i;
            row["offset"] = json!(chars);
            row
        })
        .collect()
}

// A structured record can contain several different families or parent roles.
// Check the full document so clipping the quote cannot hide a second label.
pub fn stated(
    title: &str,
    source: &str,
    quote: &str,
    from: &str,
    to: &str,
    role: &str,
) -> Option<bool> {
    if !quote.lines().any(|line| {
        LABELED.is_match(line.trim())
            || line.contains('\t') && line.split('\t').any(|v| self::role(v).is_some())
            || row(line).is_some()
    }) && !BIRTH.is_match(quote)
    {
        return None;
    }
    let a = fold(from);
    let b = fold(to);
    Some(
        a != b
            && pairs(title, source).iter().any(|p| {
                quote.contains(p.quote)
                    && ((p.role == role
                        || role == "parent" && matches!(p.role, "mother" | "father"))
                        && fold(&p.from) == a
                        && fold(&p.to) == b
                        || matches!(role, "spouse" | "sibling")
                            && p.role == role
                            && fold(&p.from) == b
                            && fold(&p.to) == a)
            }),
    )
}

#[test]
fn record_boundaries_do_not_create_relatives() {
    for split in [
        "",
        "Unknown\tLodger",
        "\tHead",
        "Household 9",
        "Eva West\tHead\tWife",
    ] {
        let text = format!("Belle Oak\tHead\n{split}\nLena Oak\tDaughter");
        assert!(passages("Census", &text).is_empty());
        assert_eq!(
            stated("Census", &text, &text, "Belle Oak", "Lena Oak", "child"),
            Some(false)
        );
    }
    let siblings = "Erin Hill\tHead\nCleo Hill\tDaughter\nDana Hill\tSon";
    let rows = passages("Census", siblings);
    assert_eq!(rows.len(), 2);
    assert!(!rows[0]["quote"].as_str().unwrap().contains("Dana"));
    assert_eq!(rows[1]["quote"], siblings);
    assert_eq!(rows[1]["relationshipSuggestions"][0]["to"], "Dana Hill");
    assert_eq!(rows[0]["offset"], rows[1]["offset"]);
    let reduced = "Groom: Neil Vale\nBride: June Elm";
    let duplicate = format!("{reduced}\nBride: Joan Elm");
    assert!(passages("Wedding", &duplicate).is_empty());
    assert_eq!(
        stated(
            "Wedding",
            &duplicate,
            reduced,
            "Neil Vale",
            "June Elm",
            "spouse"
        ),
        Some(false)
    );
    let parents =
        "Bride: Ivy Lake\nGroom: Ben Ash\nBride’s Father: Sam Lake\nGroom’s Father: Evan Ash";
    assert_eq!(
        stated(
            "Marriage", parents, parents, "Ivy Lake", "Evan Ash", "father"
        ),
        Some(false)
    );
    assert!(passages("Marriage", "Groom: Neil Vale\n\nBride: June Elm").is_empty());
}
