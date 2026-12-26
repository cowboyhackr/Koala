//! Scoped research notebook. Only successful tool receipts supply records.
//! Names are leads until the model supplies evidence from a specific version.
use crate::{capabilities::Grants, crawler, engine, research::Library, store::*};
use crate::{comparison, kinship};
use regex::Regex;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::sync::LazyLock;
pub type Records = BTreeMap<String, Value>;

pub fn schema() -> Value {
    json!({"tool":"research_plan","action":"Choose status(section,offset), extract(versionId,offset), person(key,text), entity(key,kind,name,text,aliases), match(name), question(key,text,priority,nextStep), reject(key,text), finding(text,versionId,quote), relationship(from,to,role,text,versionId,quote,sourceType), link(finding,from,to,role), claim(subject,property,value,text,versionId,quote,sourceType), cite(key), kinship(passage,from,to,role) for a returned passage ID and exact names, or resolve(key,finding,reason). Omit unrelated fields.","section":"records, searches, questions, conflicts, graph, sources, coverage, leads, review or rejected","offset":0,"versionId":1,"key":"stable key","name":"name","text":"one statement","kind":"person, organization, place, event or document","aliases":["name"],"priority":3,"nextStep":"next step","sourceType":"original, transcription, index, compiled, secondary or unknown","origin":"optional common underlying record","quote":"verbatim passage from a saved version","subject":"entity key","property":"single-valued attribute key","value":"literal from passage","from":"entity key or exact name for link","to":"entity key or exact name for link","role":"role of second person relative to first","passage":"returned passage ID","finding":"citation key","reason":"evidence for resolving this question"})
}
fn allowed(a: &Value) -> Result<&str> {
    let op = a["action"].as_str().ok_or("Select a research action.")?;
    let fields = match op {
        "status" => "section offset",
        "extract" => "versionId offset",
        "match" => "name",
        "cite" => "key",
        "entity" => "key kind name text aliases",
        "person" | "reject" => "key text",
        "question" => "key text priority nextStep",
        "resolve" => "key finding reason",
        "finding" => "key text versionId quote",
        "relationship" => "key text versionId quote from to role sourceType origin",
        "link" => "finding from to role",
        "kinship" => "passage from to role",
        "claim" => "subject property value text quote versionId sourceType origin",
        _ => return Err("Unknown research action.".into()),
    };
    if a["tool"] != "research_plan"
        || a.as_object().is_none_or(|m| {
            m.keys().any(|k| {
                !matches!(k.as_str(), "tool" | "action")
                    && !fields.split_whitespace().any(|f| f == k)
            })
        })
    {
        return Err("Unexpected research argument.".into());
    }
    Ok(op)
}
fn text<'a>(v: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    v[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && !s.contains('\0') && s.chars().count() <= max)
        .ok_or_else(|| format!("Check {key}."))
}
fn key<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    let s = text(v, k, 80)?;
    if !s
        .bytes()
        .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        return Err("Use letters, digits, hyphens or underscores in keys.".into());
    }
    Ok(s)
}
fn stable(prefix: &str, v: &Value) -> String {
    format!(
        "{prefix}_{}",
        &blake3::hash(v.to_string().as_bytes()).to_hex()[..28]
    )
}
pub(crate) fn graph_id(key: &Value) -> String {
    stable("plan", key)
}
pub(crate) fn fold(s: &str) -> String {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ")
}
pub(crate) fn contains(s: &str, name: &str) -> bool {
    !fold(name).is_empty() && format!(" {} ", fold(s)).contains(&format!(" {} ", fold(name)))
}
pub fn restore(map: &mut Records, event: &Value) {
    if event["action"]["tool"] != "research_plan"
        || event.get("error").is_some()
        || event["result"].get("error").is_some()
        || event["result"]["saved"] != true
    {
        return;
    }
    for item in event["result"]["updates"].as_array().into_iter().flatten() {
        if let Ok(k) = key(item, "key")
            && map
                .get(k)
                .is_none_or(|old| old["revision"].as_u64() < item["revision"].as_u64())
        {
            map.insert(k.into(), item.clone());
        }
    }
}
pub(crate) fn doc<'a>(docs: &'a [Value], a: &Value) -> Result<&'a Value> {
    let version = a["versionId"]
        .as_u64()
        .ok_or("Use a saved version number.")?;
    docs.iter()
        .find(|v| crawler::version_id(v) == version && crawler::readable(v))
        .ok_or_else(|| "This version is outside the research scope.".into())
}
fn entity(r: &Value) -> bool {
    matches!(r["action"].as_str(), Some("entity" | "person"))
}
fn name(r: &Value) -> &str {
    r["name"]
        .as_str()
        .or_else(|| r["text"].as_str())
        .unwrap_or_default()
}
pub(crate) fn citation<'a>(map: &'a Records, docs: &[Value], k: &str) -> Result<&'a Value> {
    let r = map
        .get(k)
        .filter(|v| {
            matches!(
                v["action"].as_str(),
                Some("claim" | "finding" | "relationship")
            )
        })
        .ok_or("Select a saved citation.")?;
    let d = doc(docs, r)?;
    if !d["text"]
        .as_str()
        .is_some_and(|s| s.contains(r["quote"].as_str().unwrap_or_default()))
    {
        return Err("Citation is no longer available.".into());
    }
    Ok(r)
}
static RELATIONS: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\b(?:mother|father|parents?|child|children|spouse|wife|husband|married|sisters?|brothers?|siblings?|sons?|daughters?|uncles?|aunts?|grandchild|grandchildren|grandsons?|granddaughters?|nieces?|nephews?|survived by|preceded in death|born|died|birth|death|associated with|compared with|treated with|reported|diagnosed|reduced|increased)\b").unwrap()
});
static NAMES: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\b\p{Lu}[\p{L}'’-]+(?:[ \t]+(?:\p{Lu}\.|\p{Lu}[\p{L}'’-]+)){0,2}[ \t]+\p{Lu}[\p{L}'’-]+\b").unwrap()
});
static DATES: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\b(?:1[0-9]{3}|20[0-9]{2})\b").unwrap());
pub(crate) fn years(s: &str) -> Vec<&str> {
    DATES.find_iter(s).take(20).map(|m| m.as_str()).collect()
}
pub(crate) fn source_candidates(title: &str, s: &str) -> Vec<Value> {
    let mut records = crate::relationship_suggestions::records::passages(title, s);
    let mut rows = candidates(s);
    if records.is_empty() {
        return rows;
    }
    let quotes = records
        .iter()
        .filter_map(|r| r["quote"].as_str())
        .collect::<std::collections::HashSet<_>>();
    rows.retain(|row| row["quote"].as_str().is_none_or(|q| !quotes.contains(q)));
    records.extend(rows);
    records.sort_by_key(|r| r["offset"].as_u64());
    records.truncate(1000);
    records
}
fn candidates(s: &str) -> Vec<Value> {
    let mut rows = vec![];
    let mut offset = 0;
    let mut char_offset = 0;
    while offset < s.len() && rows.len() < 1000 {
        let rest = &s[offset..];
        let mut end = 0;
        for (i, c) in rest.char_indices().take(270) {
            end = i + c.len_utf8();
            if c == '\n' {
                break;
            }
            if matches!(c, '.' | '!' | '?') && rest[end..].starts_with(char::is_whitespace) {
                let mut next = rest[end..].trim_start().chars();
                if next.next().is_some_and(char::is_uppercase)
                    && next.next().is_some_and(char::is_lowercase)
                    && !(c == '.'
                        && rest[..i]
                            .split_whitespace()
                            .next_back()
                            .is_some_and(|w| w.chars().count() == 1))
                {
                    break;
                }
            }
        }
        let fragment = &rest[..end];
        let start = char_offset + fragment.chars().take_while(|c| c.is_whitespace()).count();
        char_offset += fragment.chars().count();
        offset += end;
        if !RELATIONS.is_match(fragment)
            && !DATES.is_match(fragment)
            && NAMES.find_iter(fragment).take(2).count() < 2
        {
            continue;
        }
        let extra = rest[end..]
            .char_indices()
            .nth(155)
            .map_or(rest.len(), |(i, _)| i + end);
        let quote = rest[..extra].trim();
        if quote.chars().count() < 12
            || quote.contains("{\"")
            || (quote.contains('{') && quote.contains(':') && quote.contains(';'))
        {
            continue;
        }
        let items = |re: &Regex| {
            re.find_iter(quote)
                .take(20)
                .map(|m| m.as_str())
                .collect::<Vec<_>>()
        };
        let suggestions = crate::relationship_suggestions::suggestions(fragment.trim());
        rows.push(json!({"quote":quote,"offset":start,"relationshipSuggestions":suggestions,"names":items(&NAMES),"dates":items(&DATES),"links":items(&RELATIONS)}));
    }
    rows
}
fn paged(rows: Vec<Value>, offset: usize) -> Value {
    json!({"total":rows.len(),"records":rows.iter().skip(offset).take(10).collect::<Vec<_>>(),"nextOffset":(offset.saturating_add(10)<rows.len()).then_some(offset.saturating_add(10))})
}
fn status(g: &Grants, map: &Records, docs: &[Value], a: &Value, offset: usize) -> Result<Value> {
    let section = if a.get("section").is_none() {
        "records"
    } else {
        text(a, "section", 24)?
    };
    let mut rows: Vec<Value> = match section {
        "coverage" | "leads" | "review" => {
            let summary = crate::timeline::Review::build(map, docs, &g.research_task);
            match section {
                "coverage" => {
                    let mut result = coverage(map);
                    result.extend(summary.gaps);
                    result
                }
                "leads" => summary.leads,
                _ => summary.questions,
            }
        }
        "sources" => docs.iter().rev().map(crawler::reference).collect(),
        "searches" => g.index.borrow().searches.iter().rev().cloned().collect(),
        "questions" | "records" | "conflicts" | "graph" | "rejected" => map
            .values()
            .filter(|r| match section {
                "questions" => r["action"] == "question" && r["resolvedBy"].is_null(),
                "conflicts" => r["conflict"].is_object() && r["resolvedBy"].is_null(),
                "graph" => entity(r) || r["action"] == "relationship",
                "rejected" => r["action"] == "reject",
                _ => true,
            })
            .cloned()
            .collect(),
        _ => return Err("Unknown research section.".into()),
    };
    if section == "questions" {
        rows.sort_by_key(|q| q["priority"].as_u64().unwrap_or(3));
    }
    Ok(paged(rows, offset))
}

fn supported(role: &str, quote: &str) -> bool {
    let words: &[&str] = match role {
        "father" => &["father", "parents"],
        "mother" => &["mother", "parents"],
        "parent" => &["father", "mother", "parent", "parents"],
        "child" => &["son", "daughter", "child", "children"],
        "spouse" => &["marriage", "married", "wife", "husband", "spouse"],
        "sibling" => &[
            "sister", "sisters", "brother", "brothers", "siblings", "sibling",
        ],
        "grandchild" => &[
            "granddaughter",
            "granddaughters",
            "grandson",
            "grandsons",
            "grandchild",
            "grandchildren",
        ],
        "uncle" => &["uncle", "uncles"],
        "aunt" => &["aunt", "aunts"],
        "son-in-law" | "daughter-in-law" => return contains(quote, role),
        _ => return false,
    };
    words.iter().any(|word| contains(quote, word))
}
fn person(
    map: &mut Records,
    proof: &Value,
    value: &str,
    role: &str,
    stated: bool,
    changes: &mut Vec<Value>,
) -> Result<String> {
    let context = format!(
        "{} {}",
        proof["title"].as_str().unwrap_or_default(),
        proof["quote"].as_str().unwrap_or_default()
    );
    let valid = |who: &str| {
        stated
            || kinship::direct(&context, who)
            || kinship::shared(proof["quote"].as_str().unwrap_or_default(), who, role)
    };
    if let Some(r) = map.get(value) {
        if !entity(r) || r["kind"].as_str().is_some_and(|k| k != "person") || !valid(name(r)) {
            return Err("The citation must identify both people.".into());
        }
        return Ok(value.to_owned());
    }
    if !value.chars().any(char::is_alphabetic) || !valid(value) {
        return Err("Use a name from the quotation or title.".into());
    }
    let k = stable("person", &json!([proof["versionId"], fold(value)]));
    if let Some(r) = map.get(&k) {
        if r["name"] != value || r["kind"] != "person" {
            return Err("Identity key conflict.".into());
        }
    } else {
        let r = json!({"action":"entity","name":value,"text":value,"kind":"person","key":k,"revision":1});
        changes.push(r.clone());
        map.insert(k.clone(), r);
    }
    Ok(k)
}
fn relationship(
    g: &Grants,
    map: &mut Records,
    docs: &[Value],
    a: &Value,
    changes: &mut Vec<Value>,
) -> Result<Value> {
    // Resolve only a model-selected, in-scope passage. Revalidate the source
    // before creating provisional entities, then check the full link below.
    let proof = if a["action"] == "kinship" {
        let mut proof = g
            .passages
            .borrow()
            .get(key(a, "passage")?)
            .cloned()
            .ok_or("Select a passage ID from this run.")?;
        evidence(map, docs, &mut proof)?;
        proof
    } else {
        citation(map, docs, key(a, "finding")?)?.clone()
    };
    let role = text(a, "role", 32)?;
    let quote = text(&proof, "quote", 1200)?;
    let d = doc(docs, &proof)?;
    let left = text(a, "from", 120)?;
    let right = text(a, "to", 120)?;
    let stated = record_support(
        d,
        quote,
        map.get(left).map_or(left, name),
        map.get(right).map_or(right, name),
        role,
    )?;
    let from = person(map, &proof, left, "", stated, changes)?;
    let to = person(map, &proof, right, role, stated, changes)?;
    let second = name(&map[&to]);
    if !(stated
        || supported(role, quote)
            && (kinship::direct(quote, second) || kinship::shared(quote, second, role)))
        || fold(name(&map[&from])) == fold(second)
    {
        return Err("The quote must name the relative and state the relationship.".into());
    }
    Ok(
        json!({"action":"relationship","from":from,"to":to,"role":role,"text":format!("{} · {} · {}",name(&map[&from]),role,second),"quote":quote,"versionId":proof["versionId"],"sourceType":proof["sourceType"].as_str().unwrap_or("unknown"),"origin":proof["origin"].as_str().unwrap_or(proof["url"].as_str().unwrap_or_default())}),
    )
}
fn record_support(d: &Value, quote: &str, from: &str, to: &str, role: &str) -> Result<bool> {
    match crate::relationship_suggestions::records::stated(
        d["title"].as_str().unwrap_or_default(),
        d["text"].as_str().unwrap_or_default(),
        quote,
        from,
        to,
        role,
    ) {
        Some(false) => {
            Err("The selected record does not state this relationship for these two names.".into())
        }
        correct => Ok(correct.unwrap_or(false)),
    }
}
fn evidence(map: &Records, docs: &[Value], r: &mut Value) -> Result<()> {
    let d = doc(docs, r)?;
    let mut inferred = false;
    let mut labeled = false;
    let passage = text(r, "quote", 1200)?;
    if passage.chars().count() < 12 || !d["text"].as_str().is_some_and(|s| s.contains(passage)) {
        return Err("Copy at least 12 exact characters from the saved version.".into());
    }
    if r["action"] == "claim" {
        if !map.get(key(r, "subject")?).is_some_and(entity) {
            return Err("Save the subject first.".into());
        }
        key(r, "property")?;
        if !contains(passage, text(r, "value", 300)?) {
            return Err("Copy the value from the cited passage.".into());
        }
    }
    if r["action"] == "relationship" {
        for k in ["from", "to"] {
            if !map.get(key(r, k)?).is_some_and(entity) {
                return Err("Save both entities before linking.".into());
            }
        }
        if r["from"] == r["to"] {
            return Err("Choose two distinct entities.".into());
        }
        if r.get("role").is_some() {
            let role = text(r, "role", 32)?;
            if !matches!(
                role,
                "located_in" | "occurred_at" | "participant" | "member_of" | "associated_with"
            ) {
                let from = name(&map[text(r, "from", 80)?]);
                let to = name(&map[text(r, "to", 80)?]);
                labeled = record_support(d, passage, from, to, role)?;
                inferred = !labeled && kinship::shared(passage, to, role);
                if !labeled
                    && (!supported(role, passage)
                        || !(kinship::direct(passage, to) || inferred)
                        || !kinship::specific(
                            d["title"].as_str().unwrap_or_default(),
                            passage,
                            from,
                            to,
                            role,
                        )
                        || fold(from) == fold(to)
                        || (!contains(passage, from)
                            && !contains(d["title"].as_str().unwrap_or_default(), from)))
                {
                    return Err("Use an exact passage naming the relative and relationship.".into());
                }
            }
        }
    }
    if (r.get("sourceType").is_some() || r["action"] == "claim")
        && !matches!(
            r["sourceType"].as_str(),
            Some("original" | "transcription" | "index" | "compiled" | "secondary" | "unknown")
        )
    {
        return Err("Check the source classification.".into());
    }
    if labeled {
        r["labeledRelationship"] = json!(true);
    }
    if inferred {
        r["inferredSurname"] = json!(true);
    }
    r["url"] = d["url"].clone();
    r["title"] = d["title"].clone();
    r["version"] = json!(engine::version(d["text"].as_str().unwrap_or_default()));
    Ok(())
}
fn fact(v: &Value) -> Value {
    let lower = |k: &str| fold(v[k].as_str().unwrap_or_default());
    match v["action"].as_str() {
        Some("claim") => json!(["claim", v["subject"], v["property"], lower("value")]),
        Some("relationship") => json!([
            "relationship",
            v["from"],
            v["to"],
            v["role"]
                .as_str()
                .map(fold)
                .unwrap_or_else(|| lower("text"))
        ]),
        _ => json!(["finding", lower("text")]),
    }
}
pub fn coverage(map: &Records) -> Vec<Value> {
    let label = |key: &str| {
        map.get(key)
            .map(|r| name(r).to_owned())
            .unwrap_or_else(|| key.to_owned())
    };
    let mut subjects = BTreeMap::<_, Vec<_>>::new();
    for item in map.values() {
        if let Some(topic) = comparison::subject(item) {
            subjects.entry(topic).or_default().push(item);
        }
    }
    let mut rows = vec![];
    for (topic, items) in subjects {
        let groups = comparison::compare(topic.0, items);
        for g in &groups {
            let Some(r) = g["citations"][0].as_str().and_then(|k| map.get(k)) else {
                continue;
            };
            let answer = g["value"].as_str().unwrap_or_default();
            let value = if topic.0 == "claim" {
                answer.to_owned()
            } else {
                label(answer)
            };
            rows.push(json!({"subject":label(topic.1),"property":topic.2,"value":value,"review":comparison::review(&groups,r),"evidence":g}));
        }
    }
    rows
}
fn conflict(map: &Records, r: &Value) -> Option<Value> {
    let topic = comparison::subject(r)?;
    if topic.0 != "claim" && !matches!(topic.2, "mother" | "father") {
        return None;
    }
    let mut alternatives = BTreeMap::new();
    for row in map
        .values()
        .filter(|v| comparison::subject(v) == Some(topic))
    {
        let value = if topic.0 == "claim" {
            fold(row["value"].as_str()?)
        } else {
            row["to"].as_str()?.to_owned()
        };
        alternatives.insert(value, row["key"].clone());
    }
    if alternatives.len() < 2 {
        return None;
    }
    let k = if topic.0 == "claim" {
        stable("conflict", &json!([topic.1, topic.2]))
    } else {
        stable("conflict", &json!(topic))
    };
    let subject = map.get(topic.1).map(name).unwrap_or(topic.1);
    Some(
        json!({"key":k,"action":"question","priority":1,"conflict":{"subject":topic.1,"property":topic.2,"kind":topic.0},"text":format!("Resolve conflicting {} for {}",topic.2,subject),"alternatives":alternatives,"revision":map.get(&k).and_then(|v|v["revision"].as_u64()).unwrap_or_default()+1}),
    )
}
fn graph_updates(lib: &Library, map: &Records, r: &Value) -> Result<Vec<Value>> {
    let mut updates = vec![];
    let receipt = |id: &str, kind: &str, entry: Value| json!({"id":id,"kind":kind,"entry":entry,"version":r["version"]});
    let k = graph_id(&r["key"]);
    if r["action"] == "relationship"
        && r["role"].as_str().is_some_and(|s| {
            r["labeledRelationship"] == true
                || supported(s, r["quote"].as_str().unwrap_or_default())
        })
    {
        for field in ["from", "to"] {
            let row = &map[text(r, field, 80)?];
            if row["kind"].as_str().is_some_and(|v| v != "person") {
                return Err("Choose a person for this link.".into());
            }
            let id = graph_id(&row["key"]);
            if let Some(old) = lib.people.get(&id) {
                if old.name != name(row) {
                    return Err("Check the saved name before linking.".into());
                }
            } else {
                updates.push(receipt(&id,"person",json!({"name":name(row),"detail":row["text"],"source":r["url"],"quote":r["quote"],"confirmed":false})))
            }
        }
        updates.push(receipt(&k,"relationship",json!({"from":graph_id(&r["to"]),"to":graph_id(&r["from"]),"kind":format!("{} of",text(r,"role",32)?),"source":r["url"],"quote":r["quote"],"confirmed":false})));
    } else if matches!(r["action"].as_str(), Some("finding" | "claim")) {
        updates.push(receipt(
            &k,
            "finding",
            json!({"source":r["url"],"quote":r["quote"],"text":r["text"]}),
        ));
    }
    Ok(updates)
}
pub fn apply(lib: &mut Library, updates: &[Value]) -> Result<()> {
    let mut next = lib.clone();
    for r in updates {
        next.apply(r)?
    }
    *lib = next;
    Ok(())
}

pub fn run(g: &Grants, a: &Value) -> Result<Value> {
    let op = allowed(a)?;
    let docs = g.sources.borrow();
    let offset = a
        .get("offset")
        .map_or(Ok(0), |v| v.as_u64().ok_or("Invalid page offset."))? as usize;
    let mut map = g.notebook.borrow().clone();
    match op {
        "status" => return status(g, &map, &docs, a, offset),
        "extract" => {
            let page = doc(&docs, a)?;
            let mut report = paged(
                source_candidates(
                    page["title"].as_str().unwrap_or_default(),
                    page["text"].as_str().unwrap_or_default(),
                ),
                offset,
            );
            report["source"] = crawler::reference(page);
            return Ok(report);
        }
        "match" => {
            let query = crate::timeline::normalize(text(a, "name", 300)?);
            if query.is_empty() {
                return Err("Enter a name.".into());
            }
            let candidates: Vec<_> = map
                .values()
                .filter(|v| entity(v) && crate::timeline::candidate(&query, v))
                .take(10)
                .collect();
            return Ok(json!({"candidates":candidates}));
        }
        "cite" => {
            let record = citation(&map, &docs, key(a, "key")?)?;
            let groups = comparison::grouped(&map, record);
            return Ok(
                json!({"citation":record,"comparison":groups,"review":comparison::subject(record).map(|_|comparison::review(&groups,record))}),
            );
        }
        _ => {}
    }
    let mut changes = vec![];
    let mut r = if matches!(op, "link" | "kinship") {
        relationship(g, &mut map, &docs, a, &mut changes)?
    } else {
        a.clone()
    };
    r.as_object_mut().unwrap().remove("tool");
    let signed = matches!(
        op,
        "finding" | "relationship" | "claim" | "link" | "kinship"
    );
    for field in ["nextStep", "reason", "origin"] {
        if r.get(field).is_some() {
            text(&r, field, 300)?;
        }
    }
    if op != "resolve" {
        text(&r, "text", 1200)?;
    }
    if signed {
        evidence(&map, &docs, &mut r)?;
        let identity = fact(&r);
        if let Some(prior) = map.values().find(|v| {
            matches!(
                v["action"].as_str(),
                Some("claim" | "finding" | "relationship")
            ) && fact(v) == identity
                && (v["versionId"] == r["versionId"]
                    || v["url"] == r["url"] && v["quote"] == r["quote"])
        }) {
            return Ok(
                json!({"saved":false,"duplicate":true,"novel":false,"key":prior["key"],"citation":prior}),
            );
        }
        if r.get("key").is_none() {
            r["key"] = json!(stable("cite", &json!([identity, r["versionId"]])));
        }
    }
    let k = key(&r, "key")?.to_owned();
    let prior = map.get(&k);
    if let Some(old) = prior
        && op != "resolve"
        && (signed
            || old["action"] != r["action"]
            || old["conflict"].is_object()
            || entity(old) && name(old) != name(&r))
    {
        return Err("Use a new key for a different record.".into());
    }
    match op {
        "entity" => {
            if !matches!(
                r["kind"].as_str(),
                Some("person" | "place" | "document" | "organization" | "event")
            ) {
                return Err("Check the entity kind.".into());
            }
            text(&r, "name", 150)?;
            if r.get("aliases").is_some()
                && r["aliases"].as_array().is_none_or(|v| {
                    v.len() > 20
                        || v.iter().any(|a| {
                            a.as_str()
                                .is_none_or(|s| s.trim().is_empty() || s.chars().count() > 150)
                        })
                })
            {
                return Err("Use up to 20 short names.".into());
            }
        }
        "question" => {
            if r.get("priority").is_some() && !matches!(r["priority"].as_u64(), Some(1..=5)) {
                return Err("Use priority 1 to 5.".into());
            }
        }
        "resolve" => {
            let old = prior
                .filter(|v| v["action"] == "question")
                .ok_or("Choose a saved question.")?;
            let proof = citation(&map, &docs, key(a, "finding")?)?;
            if let Some(c) = old["conflict"].as_object() {
                let expected = (
                    c.get("kind").and_then(Value::as_str).unwrap_or("claim"),
                    c.get("subject").and_then(Value::as_str).unwrap_or_default(),
                    c.get("property")
                        .and_then(Value::as_str)
                        .unwrap_or_default(),
                );
                if comparison::subject(proof) != Some(expected) {
                    return Err("Choose evidence for this conflict.".into());
                }
                text(a, "reason", 300)?;
            }
            if proof["action"] == "relationship" {
                if proof["inferredSurname"] == true || comparison::subject(proof).is_none() {
                    return Err("Use a citation with an explicit name and role.".into());
                }
                let groups = comparison::compare(
                    "relationship",
                    map.values().filter(|v| {
                        v["inferredSurname"] != true
                            && comparison::subject(v) == comparison::subject(proof)
                            && v["key"]
                                .as_str()
                                .is_some_and(|key| citation(&map, &docs, key).is_ok())
                    }),
                );

                let group = comparison::support(&groups, proof)
                    .ok_or("Choose a supported relationship.")?;
                if group["possibleIndependentSources"]
                    .as_u64()
                    .unwrap_or_default()
                    < 2
                {
                    return Err(
                        "Find a second independent record before resolving this link.".into(),
                    );
                }
            }
            r = old.clone();
            r["resolvedBy"] = proof["key"].clone();
            r["reason"] = a["reason"].clone();
        }
        _ => {}
    }
    let novel = signed
        && !map
            .values()
            .any(|v| v["action"] == r["action"] && fact(v) == fact(&r));
    r["revision"] = json!(
        prior
            .and_then(|v| v["revision"].as_u64())
            .unwrap_or_default()
            + 1
    );
    map.insert(k.clone(), r.clone());
    changes.push(r.clone());
    let conflict = conflict(&map, &r);
    if let Some(c) = &conflict {
        let id = key(c, "key")?;
        if map.get(id).is_some_and(|v| !v["conflict"].is_object()) {
            return Err("Conflict key already in use.".into());
        }
        map.insert(id.into(), c.clone());
        changes.push(c.clone());
    }
    let mut graph = vec![];
    if signed && let Some(lib) = g.family.borrow_mut().as_mut() {
        graph = graph_updates(lib, &map, &r)?;
        apply(lib, &graph)?;
    }
    *g.notebook.borrow_mut() = map;
    Ok(
        json!({"key":k,"saved":true,"novel":novel,"citation":signed.then_some(r),"conflict":conflict,"updates":changes,"graph":graph,"timestamp":now()}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    const QUOTE: &str = "Evan Reed was born in 1911. His mother was Dana Reed.";
    fn scope() -> Scope {
        let mut s = Scope::default();
        s.tools.push("research_plan".into());
        s.grants.family.replace(Some(Library::default()));
        s.grants.sources.replace(vec![
            json!({"url":"https://example.org/1","text":QUOTE}),
            json!({"url":"https://example.org/2","text":"Evan Reed was born in 1912."}),
        ]);
        s
    }
    fn call(s: &Scope, mut v: Value) -> Result<Value> {
        v["tool"] = json!("research_plan");
        engine::tool(s, &[], &v, "owner").map(|p| p.0)
    }
    #[test]
    fn conflict_keeps_each_exact_version_and_requires_reason() {
        let s = scope();
        let v1 = crawler::version_id(&s.grants.sources.borrow()[0]);
        let v2 = crawler::version_id(&s.grants.sources.borrow()[1]);
        let subject = json!({"action":"entity","kind":"person","key":"evan","name":"Evan Reed","text":"Evan Reed","aliases":["E. Reed"]});
        call(&s, subject).unwrap();
        let a = json!({"action":"claim","subject":"evan","property":"birth_year","text":"Born in 1911","value":"1911","versionId":v1,"quote":"Evan Reed was born in 1911.","sourceType":"index"});
        let mut b = a.clone();
        b["value"] = json!("1912");
        assert!(call(&s, b.clone()).is_err());
        b["versionId"] = json!(v2);
        b["quote"] = json!("Evan Reed was born in 1912.");
        b["text"] = json!("Born in 1912");
        let first = call(&s, a.clone()).unwrap();
        assert_eq!(call(&s, a).unwrap()["duplicate"], true);
        let second = call(&s, b).unwrap();
        assert_eq!(
            second["conflict"]["alternatives"]
                .as_object()
                .unwrap()
                .len(),
            2
        );
        let questions = json!({"action":"status","section":"questions"});
        assert_eq!(call(&s, questions.clone()).unwrap()["total"], 1);
        let mut resolve =
            json!({"action":"resolve","key":second["conflict"]["key"],"finding":first["key"]});
        assert!(call(&s, resolve.clone()).is_err());
        resolve["reason"] = json!("Earlier entry.");
        call(&s, resolve).unwrap();
        assert_eq!(call(&s, questions).unwrap()["total"], 0);
        assert_eq!(
            call(&s, json!({"action":"cite","key":second["key"]})).unwrap()["citation"]["value"],
            "1912"
        );
        assert_eq!(
            call(&s, json!({"action":"match","name":"E. Reed"})).unwrap()["candidates"][0]["key"],
            "evan"
        );
    }
    #[test]
    fn explicit_household_roles_and_parent_labels_are_version_bound_and_never_confirmed() {
        let table = "Census · Île\r\n1\tForest, André\tHead\t35\r\n2\tForest, Lily\tDaughter\t8\r\n3\t\tHead\t55\r\n4\tOther, Max\tSon\t15";
        let marriage = "Groom: Bert Grove\nBride: Lena Oak\nBride's Mother: Ivy Lake\nGroom’s Father: Saul Grove";
        let birth = "When Yara Reed was born on 4 May 1912, in Oak Village, her father, Ezra Reed, was 32 and her mother, Jane Hill, was 30.";
        for (source, from, to, role, wrong) in [
            (table, "André Forest", "Lily Forest", "child", "spouse"),
            (marriage, "Lena Oak", "Ivy Lake", "mother", "father"),
            (marriage, "Bert Grove", "Lena Oak", "spouse", "mother"),
            (birth, "Yara Reed", "Ezra Reed", "father", "mother"),
        ] {
            let s = scope();
            s.grants.sources.borrow_mut()[0]["text"] = json!(source);
            let version = crawler::version_id(&s.grants.sources.borrow()[0]);
            let candidates = call(&s, json!({"action":"extract","versionId":version})).unwrap();
            let row = candidates["records"]
                .as_array()
                .unwrap()
                .iter()
                .find(|r| {
                    r["relationshipSuggestions"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|p| {
                            p["from"] == from
                                && p["to"] == to
                                && p["role"] == role
                                && p["unverified"] == true
                        })
                })
                .unwrap();
            let quote = row["quote"].as_str().unwrap();
            assert!(
                source
                    .chars()
                    .skip(row["offset"].as_u64().unwrap() as usize)
                    .collect::<String>()
                    .starts_with(quote)
            );
            assert!(!quote.contains("Max"));
            assert!(s.grants.family.borrow().as_ref().unwrap().people.is_empty());
            call(&s,json!({"action":"finding","key":"record","text":"Household entry","quote":quote,"versionId":version})).unwrap();
            let mut link =
                json!({"action":"link","from":from,"to":to,"role":wrong,"finding":"record"});
            assert!(call(&s, link.clone()).is_err());
            assert_eq!(s.grants.notebook.borrow().len(), 1);
            link["role"] = json!(role);
            let result = call(&s, link).unwrap();
            assert_eq!(result["graph"].as_array().unwrap().len(), 3);
            let lib = s.grants.family.borrow();
            let lib = lib.as_ref().unwrap();
            let edge = lib.links.values().next().unwrap();
            assert!(!edge.confirmed && edge.quote == quote);
        }
    }
    #[test]
    fn links_are_atomic_and_always_provisional() {
        let mut s = scope();
        let v1 = crawler::version_id(&s.grants.sources.borrow()[0]);
        let extract = json!({"action":"extract","versionId":v1});
        let found = call(&s, extract.clone()).unwrap();
        assert_eq!(found["records"][0]["dates"][0], "1911");
        let proof = json!({"action":"finding","key":"birth","text":"Birth record","quote":QUOTE,"versionId":v1});
        call(&s, proof).unwrap();
        let mut link = json!({"action":"link","from":"Evan Reed","to":"Dana Reed","role":"spouse","finding":"birth"});
        assert!(call(&s, link.clone()).is_err());
        assert_eq!(s.grants.notebook.borrow().len(), 1);
        link["role"] = json!("mother");
        let result = call(&s, link.clone()).unwrap();
        assert_eq!(result["graph"].as_array().unwrap().len(), 3);
        assert_eq!(call(&s, link.clone()).unwrap()["duplicate"], true);
        link["confirmed"] = json!(true);
        assert!(call(&s, link).is_err());
        let library = s.grants.family.borrow().clone().unwrap();
        assert_eq!(library.people.len(), 2);
        assert_eq!(library.links.len(), 1);
        assert!(library.people.values().all(|p| !p.confirmed));
        assert!(library.links.values().all(|p| !p.confirmed));
        let (key, edge) = library.links.first_key_value().unwrap();
        assert_eq!(library.people[&edge.from].name, "Dana Reed");
        assert_eq!(library.people[&edge.to].name, "Evan Reed");
        assert_eq!(edge.kind, "mother of");
        let page = crate::tree_preview::snapshot(&library, None, &Default::default()).unwrap();
        let person = |name: &str| {
            page["people"]
                .as_array()
                .unwrap()
                .iter()
                .find(|p| p["name"] == name)
                .unwrap()
        };
        let child = person("Evan Reed");
        let parent = person("Dana Reed");
        assert_eq!(page["links"][0]["from"], child["id"]);
        assert_eq!(page["links"][0]["to"], parent["id"]);
        assert_eq!(
            parent["generation"].as_i64().unwrap(),
            child["generation"].as_i64().unwrap() + 1
        );
        let ged = String::from_utf8(crate::gedcom::export(&library, true).unwrap()).unwrap();
        let index = |name: &str| {
            ged.split("0 @I")
                .find(|s| s.contains(name))
                .unwrap()
                .split('@')
                .next()
                .unwrap()
                .to_owned()
        };
        assert!(ged.contains(&format!("1 WIFE @I{}@", index("Dana Reed"))));
        assert!(ged.contains(&format!("1 CHIL @I{}@", index("Evan Reed"))));
        let corrected = serde_json::to_value(&library).unwrap();
        let mut old = corrected.clone();
        old["links"][key]["from"] = json!(edge.to);
        old["links"][key]["to"] = json!(edge.from);
        old["links"][key]["kind"] = json!("mother");
        for input in [old.clone(), corrected.clone()] {
            let restored = serde_json::from_value::<Library>(input).unwrap();
            assert_eq!(serde_json::to_value(&restored).unwrap(), corrected);
        }
        let mut replay = library.clone();
        replay.links.clear();
        replay
            .apply(&json!({"id":key,"kind":"relationship","entry":old["links"][key]}))
            .unwrap();
        assert_eq!(
            serde_json::to_value(&replay.links).unwrap(),
            corrected["links"]
        );
        s.tools.clear();
        assert!(call(&s, extract).is_err());
    }
    #[test]
    fn conflicting_parents_need_separate_evidence_and_a_reason() {
        let s = scope();
        for (key, name) in [
            ("child", "Evan Reed"),
            ("a", "Dana Reed"),
            ("b", "Ada Reed"),
        ] {
            call(&s, json!({"action":"person","key":key,"text":name})).unwrap();
        }
        let cite = |k: &str, url: &str, who: &str, quote: &str| {
            let doc = json!({"url":url,"text":quote});
            let number = crawler::version_id(&doc);
            s.grants.sources.borrow_mut().push(doc);
            call(&s,json!({"action":"relationship","key":k,"from":"child","to":who,"role":"mother","versionId":number,"text":quote,"quote":quote,"sourceType":"original"})).unwrap()
        };
        cite(
            "a1",
            "https://example.org/a",
            "a",
            "Dana Reed was the mother of Evan Reed.",
        );
        cite(
            "a2",
            "https://example.org/b",
            "a",
            "Evan Reed named his mother, Dana Reed.",
        );
        let other = cite(
            "b1",
            "https://example.org/c",
            "b",
            "Ada Reed, mother of Evan Reed.",
        );
        let q = &other["conflict"]["key"];
        let coverage = call(&s, json!({"action":"status","section":"coverage"})).unwrap();
        let rows = coverage["records"].as_array().unwrap();
        assert_eq!(
            rows.iter()
                .filter(|v| v["review"] == "Conflicting evidence")
                .count(),
            2
        );
        assert_eq!(
            rows.iter()
                .filter(|v| v["generation"] == 1 && v["value"] == "Missing structured link")
                .count(),
            5
        );
        assert_eq!(coverage["total"], 7);
        assert_eq!(coverage["records"][0]["review"], "Conflicting evidence");
        let mut resolve = json!({"action":"resolve","key":q,"finding":"a1","reason":"A separate household entry."});
        assert!(call(&s, resolve.clone()).is_err());
        cite(
            "a3",
            "https://example.net/d",
            "a",
            "Mother Dana Reed registered Evan Reed.",
        );
        let record = call(&s, json!({"action":"cite","key":"a1"})).unwrap();
        assert_eq!(record["comparison"][0]["possibleIndependentSources"], 2);
        resolve["reason"] = json!("");
        assert!(call(&s, resolve.clone()).is_err());
        resolve["reason"] = json!("Two distinct entries identify this person.");
        call(&s, resolve).unwrap();
        assert_eq!(
            call(&s, json!({"action":"status","section":"conflicts"})).unwrap()["total"],
            0
        );
        assert_eq!(
            call(&s, json!({"action":"status","section":"graph"})).unwrap()["total"],
            7
        );
    }
    #[test]
    fn parent_pair_accepts_only_an_explicitly_requested_provisional_surname() {
        let s = scope();
        let quote = "Mira Roy named her parents, Glen and Lena (Cole) Roy.";
        let doc = json!({"url":"https://example.com/pair","text":quote});
        let version = crawler::version_id(&doc);
        s.grants.sources.borrow_mut().push(doc);
        call(&s,json!({"action":"finding","key":"pair","text":"Named parents","quote":quote,"versionId":version})).unwrap();
        let mut link = json!({"action":"link","role":"father","from":"Mira Roy","to":"Glen Cole","finding":"pair"});
        assert!(call(&s, link.clone()).is_err());
        link["to"] = json!("Glen Roy");
        let result = call(&s, link).unwrap();
        assert_eq!(result["citation"]["inferredSurname"], true);
        assert_eq!(result["citation"]["quote"], quote);
        assert_eq!(result["graph"][2]["entry"]["confirmed"], false);
        assert!(
            call(&s, json!({"action":"cite","key":result["key"]})).unwrap()["review"]
                .as_str()
                .unwrap()
                .contains("Provisional")
        );
    }
    #[test]
    fn passage_context_preserves_initials_and_cross_sentence_names() {
        let source =
            "Léna J. Reed was born in 1918. Her father was Dale Reed.\nThen a separate entry.";
        let rows = candidates(source);
        let first = rows[0]["quote"].as_str().unwrap();
        assert!(
            source.contains(first) && first.contains("Léna J. Reed") && first.contains("Dale Reed")
        );
        assert_eq!(candidates(&"É".repeat(2000)).len(), 0);
        assert_eq!(
            candidates("Mira J. Park married Jamie Quinn. The next volume.")[0]["names"],
            json!(["Mira J. Park", "Jamie Quinn"])
        );
    }
    #[test]
    fn suggested_relationships_start_at_exact_character_and_exclude_following_context() {
        let text = "Édition.\n  In 1921 the register was lost. Kai Park was born to Iris Moss and Alex Park.";
        let rows = candidates(text);
        assert_eq!(rows.len(), 2);
        assert!(rows[0]["quote"].as_str().unwrap().contains("Iris Moss"));
        assert_eq!(rows[0]["relationshipSuggestions"], json!([]));
        let row = &rows[1];
        assert_eq!(row["relationshipSuggestions"][0]["unverified"], true);
        let passage = text
            .chars()
            .skip(row["offset"].as_u64().unwrap() as usize)
            .collect::<String>();
        assert_eq!(passage, row["quote"]);
        assert!(passage.starts_with("Kai Park"));
    }
    #[test]
    fn restores_only_successful_project_entries() {
        let s = scope();
        let action = json!({"tool":"research_plan","action":"question","key":"q","text":"What is the date?"});
        let r = call(&s, action.clone()).unwrap();
        let mut c = Chat {
            project: "one".into(),
            events: vec![
                json!({"request":{},"project":"one","scope":"project"}),
                json!({"action":action,"result":r}),
            ],
            ..Default::default()
        };
        let mut grants = Grants::default();
        crawler::restore(&[c.clone()], &c, &mut grants);
        assert_eq!(grants.notebook.borrow().len(), 1);
        c.move_to("two");
        let mut grants = Grants::default();
        crawler::restore(&[c.clone()], &c, &mut grants);
        assert!(grants.notebook.borrow().is_empty());
    }
}
