// The run log is the durable source. Only successful, scoped tool receipts
// supply documents, saved notes and pending links.
use crate::{capabilities::Grants, engine, services, store::*};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use url::Url;

#[derive(Default, serde::Serialize)]
pub struct Index {
    #[serde(skip)]
    fulltext: research_search::Search,
    notes: BTreeMap<String, Value>,
    pub searches: Vec<Value>,
    checks: Vec<Value>,
    pending: VecDeque<Value>,
    blocked: HashSet<String>,
}

// This key is only used to enforce an existing access refusal. It must
// never expand a grant or modify the URL of a version or a citation.
fn access_key(raw: &str) -> String {
    let Ok(mut u) = Url::parse(raw) else {
        return raw.to_owned();
    };
    u.set_fragment(None);
    if matches!(
        u.host_str(),
        Some("reddit.com" | "www.reddit.com" | "old.reddit.com")
    ) && let Some(mut parts) = u.path_segments()
        && parts.next().is_some_and(|p| p.eq_ignore_ascii_case("r"))
        && parts.next().is_some_and(|p| !p.is_empty())
        && parts
            .next()
            .is_some_and(|p| p.eq_ignore_ascii_case("comments"))
        && let Some(id) = parts.next()
        && !id.is_empty()
        && id.bytes().all(|b| b.is_ascii_alphanumeric())
    {
        return format!(
            "https://www.reddit.com/comments/{}",
            id.to_ascii_lowercase()
        );
    }
    u.to_string()
}
pub(crate) fn site_blocked(g: &Grants, url: &str) -> bool {
    g.index.borrow().blocked.contains(&access_key(url))
}
fn access_denied(message: &str) -> bool {
    matches!(
        message,
        "Blocked by robots.txt."
            | "HTTP 401"
            | "HTTP 403"
            | "Source HTTP 401."
            | "Source HTTP 403."
            | "robots.txt returned HTTP 401."
            | "robots.txt returned HTTP 403."
            | "Source requires access verification."
            | "Previously blocked."
    ) || message.starts_with("Access challenge:")
}
impl Index {
    // Derive history from receipts, including profiles written before queue
    // statuses were saved. Cache hits are not new network attempts.
    fn queue(&self) -> (Vec<Value>, Value) {
        let mut by_url = HashMap::<&str, usize>::new();
        let mut jobs = Vec::<Value>::new();
        for (pending, row) in self
            .checks
            .iter()
            .map(|v| (false, v))
            .chain(self.pending.iter().map(|v| (true, v)))
        {
            let Some(url) = row["requestedUrl"].as_str().or_else(|| row["url"].as_str()) else {
                continue;
            };
            if row["cached"] == true {
                continue;
            }
            let id = *by_url.entry(url).or_insert_with(|| {
                jobs.push(json!({}));
                jobs.len() - 1
            });
            let n = jobs[id]["attempts"].as_u64().unwrap_or_default() + u64::from(!pending);
            let state = if pending {
                "pending"
            } else if row["blocked"] == true {
                "blocked"
            } else if row["error"].is_string() {
                "failed"
            } else {
                "done"
            };
            jobs[id] = json!({"url":url,"status":state,"attempts":n,"depth":row["depth"],"max_depth":row["limit"],"error":row["error"]});
            if pending {
                jobs[id]["seed"] = row["seed"].clone();
                jobs[id]["limit"] = row["limit"].clone();
            }
        }
        jobs.reverse();
        let mut counts = json!({"pending":0,"done":0,"blocked":0,"failed":0});
        for job in &jobs {
            if let Some(state) = job["status"].as_str() {
                counts[state] = json!(counts[state].as_u64().unwrap_or_default() + 1);
            }
        }
        (jobs, counts)
    }
    pub fn empty(&self) -> bool {
        self.notes.is_empty()
            && self.searches.is_empty()
            && self.checks.is_empty()
            && self.pending.is_empty()
            && self.blocked.is_empty()
    }
}
pub(crate) fn compact_catalog(tools: &[String]) -> bool {
    tools.iter().any(|k| k == "research_plan")
        && tools.iter().any(|k| k == "hyper_web_crawler")
        && tools.iter().all(|k| {
            matches!(
                k.as_str(),
                "research_plan"
                    | "hyper_web_crawler"
                    | "context_record"
                    | "search_engine"
                    | "search"
                    | "read_sources"
                    | "research_browser"
                    | "census_reader"
                    | "computer"
                    | "document"
            )
        })
}
// The caller must validate the URL and the current tool grant first.
// Only return a receipt for the most recent version of a cited page.
// Do not treat a cached read as a new source check or a live browser.
pub(crate) fn saved_read(g: &Grants, url: &str, at: i64) -> Option<Value> {
    if !g.compact_research
        || g.policy.format == "Native tools"
        || g.policy.check_sources
        || !g.configured_sources.is_empty()
        || g.index.borrow().blocked.contains(&access_key(url))
    {
        return None;
    }
    let pages = g.sources.borrow();
    let page = pages
        .iter()
        .filter(|p| p["url"] == url)
        .max_by_key(|p| p["checked"].as_i64().unwrap_or_default())?;
    let fetched = page["checked"].as_i64()?;
    if !(0..7 * 86400).contains(&at.checked_sub(fetched)?)
        || !readable(page)
        || page["cached"] == true
    {
        return None;
    }
    let version = version_id(page);
    if !g.notebook.borrow().values().any(|record| {
        matches!(
            record["action"].as_str(),
            Some("claim" | "finding" | "relationship")
        ) && record["versionId"].as_u64() == Some(version)
            && record["quote"].as_str().is_some_and(|q| {
                !q.is_empty() && page["text"].as_str().is_some_and(|s| s.contains(q))
            })
    }) {
        return None;
    }
    Some(
        json!({"url":url,"versionId":version,"cached":true,"live":false,"fetchedAt":fetched,
        "title":page["title"],"notice":"Saved source only. Use Research Browser open with refresh=true for current content or live controls."}),
    )
}
pub fn pages(event: &Value) -> impl Iterator<Item = &Value> {
    let result = &event["result"];
    let valid = event.get("error").is_none() && result.get("error").is_none();
    let saved = valid
        && event["action"]["tool"] == "research_browser"
        && matches!(
            event["action"]["action"].as_str(),
            Some("open" | "load" | "inspect" | "fill" | "scroll" | "zoom" | "click" | "assist")
        )
        && (event["action"]["action"] != "assist"
            || (result["userApproved"] == true && result["status"] == "resumed"))
        && result["cached"] != true
        && result["requiresUser"] != true
        && result["savedPage"]["method"] == "browser"
        && result["url"] == result["savedPage"]["url"]
        && result["versionId"].as_u64() == Some(version_id(&result["savedPage"]));
    let one = valid
        && event["action"]["tool"] == "research_browser"
        && event["action"]["action"] == "capture"
        || valid
            && matches!(
                event["action"]["tool"].as_str(),
                Some("open_page" | "census_reader" | "document")
            );
    let many = valid
        && (event["action"]["tool"] == "webcrawler"
            || event["action"]["tool"] == "read_sources"
            || (event["action"]["tool"] == "hyper_web_crawler"
                && event["action"]["action"] == "crawl"));
    one.then_some(result)
        .into_iter()
        .chain(saved.then_some(&result["savedPage"]))
        .chain(
            result["pages"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(move |_| many),
        )
        .filter(|v| v["url"].is_string() && v["text"].is_string())
}

pub fn version_id(v: &Value) -> u64 {
    use sha2::{Digest, Sha256};
    let mut h = Sha256::new();
    h.update(v["url"].as_str().unwrap_or_default());
    h.update([0]);
    h.update(v["text"].as_str().unwrap_or_default());
    let bytes: [u8; 8] = h.finalize()[..8].try_into().unwrap();
    1 + (u64::from_be_bytes(bytes) >> 12)
}
pub fn reference(v: &Value) -> Value {
    let mut item = json!({"versionId":version_id(v),"url":v["url"],"checked":v["checked"],"length":v["text"].as_str().unwrap_or_default().chars().count()});
    for key in ["depth", "limit"] {
        if v[key].is_number() {
            item[key] = v[key].clone();
        }
    }
    for key in ["requestedUrl", "metadata"] {
        if !v[key].is_null() {
            item[key] = v[key].clone();
        }
    }
    if v["title"].is_string() {
        item["title"] = v["title"].clone();
    }
    item
}

// The inspector retains all historical requests. Both the research library
// and the next request use only events in the original owner's scope.
pub fn scoped_events(c: &Chat) -> impl Iterator<Item = &Value> {
    scoped_records(c, &c.events, !c.agent.is_empty())
}

pub(crate) fn scoped_records<'a>(
    c: &'a Chat,
    events: &'a [Value],
    mut authorized: bool,
) -> impl Iterator<Item = &'a Value> {
    events.iter().filter(move |e| {
        let request = e.get("request").is_some();
        if request {
            authorized = if c.agent.is_empty() {
                e["scope"] == "project" && e["project"] == c.project
            } else {
                e["scope"] == "agent" && e["agent"] == c.agent
            };
        }
        authorized
            && (if c.agent.is_empty() {
                e.get("scope").is_none_or(|s| s == "project")
                    && e.get("project").is_none_or(|p| p == &c.project)
                    && e.get("agent").is_none_or(|a| a == "")
            } else {
                e.get("scope").is_none_or(|s| s == "agent")
                    && e.get("agent").is_none_or(|a| a == &c.agent)
            })
    })
}

pub fn restore(chats: &[Chat], current: &Chat, g: &mut Grants) {
    let mut events: Vec<_> = chats
        .iter()
        .filter(|c| {
            if !current.agent.is_empty() {
                c.agent == current.agent
            } else {
                c.agent.is_empty()
                    && c.project == current.project
                    && (!current.project.is_empty()
                        || (!current.id.is_empty() && c.id == current.id))
            }
        })
        .flat_map(|c| scoped_events(c).map(move |e| (c.updated, e)))
        .collect();
    events.sort_by_key(|(stamp, event)| event["result"]["timestamp"].as_i64().unwrap_or(*stamp));
    let idx = g.index.get_mut();
    let mut seen = HashMap::<u64, usize>::new();
    let mut recent = std::collections::VecDeque::new();
    for (_, e) in events {
        if e["action"]["tool"] == "research_plan"
            && e.get("error").is_none()
            && e["result"].get("error").is_none()
            && let Some(key) = e["result"]["citation"]["key"].as_str()
        {
            recent.retain(|item| *item != key);
            recent.push_front(key);
            recent.truncate(24);
        }
        crate::research_plan::restore(g.notebook.get_mut(), e);
        for page in pages(e) {
            if !readable(page) {
                if let Some(url) = page["url"].as_str() {
                    idx.blocked.insert(access_key(url));
                }
                continue;
            }
            let id = version_id(page);
            let docs = g.sources.get_mut();
            if let Some(&i) = seen.get(&id) {
                // A later check can restore a previous text version, or
                // change only its title. Keep one record for that content.
                if page["checked"].as_i64().unwrap_or_default()
                    >= docs[i]["checked"].as_i64().unwrap_or_default()
                {
                    docs[i] = page.clone();
                }
            } else {
                seen.insert(id, docs.len());
                docs.push(page.clone());
            }
        }
        if (e["action"]["tool"] == "webcrawler"
            || e["action"]["tool"] == "hyper_web_crawler" && e["action"]["action"] == "crawl")
            && e.get("error").is_none()
            && e["result"].get("error").is_none()
        {
            for f in e["result"]["failures"].as_array().into_iter().flatten() {
                if (f["blocked"] == true || f["error"].as_str().is_some_and(access_denied))
                    && let Some(url) = f["url"].as_str()
                {
                    idx.blocked.insert(access_key(url));
                }
            }
        }
        if e["action"]["tool"] != "hyper_web_crawler"
            || e.get("error").is_some()
            || e["result"].get("error").is_some()
        {
            continue;
        }
        let r = &e["result"];
        match e["action"]["action"].as_str() {
            Some("remember") => {
                if let Some(key) = r["note"]["key"].as_str() {
                    idx.notes.insert(key.into(), r["note"].clone());
                }
            }
            Some("search") => idx.searches.push(r["search"].clone()),
            Some("crawl") => {
                if let Some(jobs) = r["pending"].as_array() {
                    idx.pending = jobs.clone().into();
                }
                for f in r["failures"].as_array().into_iter().flatten() {
                    if f["cached"] != true {
                        let mut check = f.clone();
                        if f["error"].as_str().is_some_and(access_denied) {
                            check["blocked"] = json!(true);
                        }
                        idx.checks.push(check);
                    }
                }
                idx.checks
                    .extend(pages(e).filter(|p| readable(p)).map(reference));
            }
            _ => {}
        }
    }
    for key in recent {
        if let Some(record) = g.notebook.get_mut().get(key)
            && matches!(
                record["action"].as_str(),
                Some("finding" | "claim" | "relationship")
            )
            && record["versionId"]
                .as_u64()
                .is_some_and(|id| seen.contains_key(&id))
        {
            g.prior_citations.push(record.clone());
        }
    }
}

fn number(v: &Value, k: &str, default: u64, lo: u64, hi: u64) -> Result<usize> {
    let n = match v.get(k) {
        None => default,
        Some(x) => x.as_u64().ok_or_else(|| format!("Invalid {k}."))?,
    };
    if !(lo..=hi).contains(&n) {
        return Err(format!("Choose {k} between {lo} and {hi}."));
    }
    Ok(n as usize)
}
fn text<'a>(a: &'a Value, k: &str, max: usize) -> Result<&'a str> {
    a[k].as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.chars().count() <= max)
        .ok_or_else(|| format!("Enter {k} up to {max} characters."))
}
fn segment(s: &str, pos: usize, n: usize) -> String {
    s.chars().skip(pos).take(n).collect()
}
pub(crate) fn find(s: &str, q: &str, pos: usize) -> Option<usize> {
    let tail = &s[s.char_indices().nth(pos).map_or(s.len(), |x| x.0)..];
    let m = regex::RegexBuilder::new(&regex::escape(q))
        .case_insensitive(true)
        .build()
        .ok()?
        .find(tail)?;
    Some(pos + tail[..m.start()].chars().count())
}

#[path = "research_search.rs"]
mod research_search;
pub(crate) fn challenge(title: &str, text: &str) -> bool {
    research_search::challenge(title, text)
}
pub(crate) fn readable(v: &Value) -> bool {
    research_search::readable(v)
}

#[path = "crawl_clock.rs"]
mod crawl_clock;
#[path = "webcrawler.rs"]
pub mod webcrawler;
use crawl_clock::LOCK;
pub fn run(g: &Grants, a: &Value, mut check: impl FnMut() -> Result<()>) -> Result<Value> {
    let action = text(a, "action", 12)?;
    let keys: &[&str] = match action {
        "search" => &["query", "offset", "limit"],
        "read" => &["versionId", "offset"],
        "passage" => &["versionId", "offset", "query"],
        "remember" => &["key", "kind", "text", "status", "sources"],
        "status" => &["section", "offset"],
        "crawl" => &["urls", "maxPages", "maxDepth", "refresh"],
        _ => return Err("Choose crawl, search, read, passage, remember or status.".into()),
    };
    if let Some(k) = a
        .as_object()
        .unwrap()
        .keys()
        .find(|k| !matches!(k.as_str(), "tool" | "action") && !keys.contains(&k.as_str()))
    {
        return Err(format!("{action} does not accept {k}."));
    }
    if action == "crawl" {
        let mut clock = LOCK
            .try_lock()
            .map_err(|_| "Another research crawl is running.")?;
        let _budget = crate::tool_settings::Limit::start(g.seconds("hyper_web_crawler"));
        let mut cancelled: Option<String> = None;
        let mut validate = || {
            if let Some(e) = &cancelled {
                return Err(e.clone());
            }
            check().inspect_err(|e| {
                if e != "Tool timed out." {
                    cancelled = Some(e.clone());
                }
            })?;
            crate::tool_settings::remaining(std::time::Duration::MAX).map(|_| ())
        };
        let result = fetch(g, a, &mut |url, delay| {
            let (status, (body, location, mime)) = clock.get(url, delay, &mut validate, || {
                services::crawl_request(url, true).map(|(s, b, l, m)| (s, (b, l, m)))
            })?;
            Ok((status, body, location, mime))
        });
        return cancelled.map_or(result, Err);
    }
    let offset = number(a, "offset", 0, 0, 10_000_000)?;
    let docs = g.sources.borrow();
    let mut index = g.index.borrow_mut();
    let mut result = match action {
        "search" => {
            let query = text(a, "query", 500)?;
            let limit = number(a, "limit", 10, 1, 20)?;
            let mut r = index.fulltext.run(&docs, query, offset, limit)?;
            if offset == 0 && r["search"]["count"] == 0 {
                let related = research_search::related(&docs, query, limit, &g.notebook.borrow());
                if !related.is_empty() {
                    r["related"] = json!(related);
                }
            }
            index.searches.push(r["search"].clone());
            r
        }
        "status" => {
            let section = a
                .get("section")
                .map_or(Ok("notes"), |_| text(a, "section", 12))?;
            let current = research_search::current(&docs);
            let (jobs, counts) = index.queue();
            let values: Vec<Value> = match section {
                "notes" => index.notes.values().cloned().collect(),
                "pages" => current.iter().rev().map(|&i| reference(&docs[i])).collect(),
                "queue" => jobs,
                "searches" => index.searches.iter().rev().cloned().collect(),
                "checks" => index.checks.iter().rev().cloned().collect(),
                _ => return Err("Choose notes, pages, queue, searches or checks.".into()),
            };
            json!({"pages":current.len(),"notes":index.notes.len(),"queue":counts,"section":section,"offset":offset,"total":values.len(),"items":values.iter().skip(offset).take(20).collect::<Vec<_>>(),"nextOffset":(offset+20<values.len()).then_some(offset+20)})
        }
        "remember" => {
            let key = text(a, "key", 120)?;
            let kind = text(a, "kind", 12)?;
            let status = text(a, "status", 6)?;
            let body = text(a, "text", 4000)?;
            if !matches!(kind, "question" | "task" | "evidence" | "entity")
                || !matches!(status, "open" | "done")
            {
                return Err("Invalid note kind or status.".into());
            }
            let refs = match a.get("sources") {
                None => &[][..],
                Some(v) => v
                    .as_array()
                    .ok_or("Supply an array of source version IDs.")?
                    .as_slice(),
            };
            if refs.len() > 24
                || kind == "evidence" && refs.is_empty()
                || refs.iter().any(|id| {
                    !docs
                        .iter()
                        .any(|v| Some(version_id(v)) == id.as_u64() && research_search::readable(v))
                })
            {
                return Err("Use saved source IDs. Evidence requires a source.".into());
            }
            let note = json!({"key":key,"kind":kind,"text":body,"status":status,"sources":refs,"updated":now()});
            index.notes.insert(key.into(), note.clone());
            json!({"note":note,"saved":true})
        }
        _ => {
            let doc = docs
                .iter()
                .find(|d| Some(version_id(d)) == a["versionId"].as_u64())
                .ok_or("Choose an available source version.")?;
            if !research_search::readable(doc) {
                return Err("Source requires access verification.".into());
            }
            let s = doc["text"].as_str().unwrap_or_default();
            let mut result = reference(doc);
            if action == "read" {
                result["offset"] = json!(offset);
                result["totalCharacters"] = result["length"].clone();
                result["text"] = json!(segment(s, offset, 12000));
                result["nextOffset"] =
                    json!((offset + 12000 < s.chars().count()).then_some(offset + 12000));
            } else {
                let q = text(a, "query", 160)?;
                let hit = find(s, q, offset);
                result["found"] = json!(hit.is_some());
                if let Some(pos) = hit {
                    let next = pos + q.chars().count();
                    result["offset"] = json!(pos);
                    result["matchOffset"] = json!(pos);
                    result["matchLength"] = json!(q.chars().count());
                    result["textOffset"] = json!(pos.saturating_sub(350));
                    result["text"] = json!(segment(s, pos.saturating_sub(350), 1000));
                    result["nextOffset"] = json!(find(s, q, next));
                } else if let Some(pos) = q
                    .split_whitespace()
                    .filter_map(|word| find(s, word, offset))
                    .min()
                {
                    result["related"] = json!({"text":segment(s,pos.saturating_sub(200),550)});
                }
            }
            result
        }
    };
    result["timestamp"] = json!(now());
    Ok(result)
}

fn robots(body: &str, url: &Url, product: &str) -> Result<std::time::Duration> {
    let mut agent = false;
    let mut has_directive = false;
    let mut match_len = 0;
    let mut allowed = true;
    let mut seconds = 1.0_f64;
    let path = &url[url::Position::BeforePath..url::Position::AfterQuery];
    for line in body.lines() {
        let Some((key, value)) = line.split('#').next().unwrap_or_default().split_once(':') else {
            continue;
        };
        let key = key.trim().to_lowercase();
        let value = value.trim();
        if key == "user-agent" {
            if has_directive {
                agent = false;
            }
            has_directive = false;
            agent |= value == "*" || value.eq_ignore_ascii_case(product);
        } else if agent {
            has_directive = true;
            if key == "crawl-delay" {
                let delay = value
                    .parse::<f64>()
                    .map_err(|_| "Invalid site crawl delay.")?;
                if !(0.0..=60.0).contains(&delay) {
                    return Err("Site crawl delay exceeds limit.".into());
                }
                seconds = seconds.max(delay);
            } else if matches!(key.as_str(), "allow" | "disallow") && !value.is_empty() {
                let pattern = value
                    .trim_end_matches('$')
                    .split('*')
                    .map(regex::escape)
                    .collect::<Vec<_>>()
                    .join(".*");
                let rule = regex::Regex::new(&format!(
                    "^{pattern}{}",
                    if value.ends_with('$') { "$" } else { "" }
                ))
                .map_err(|_| "Invalid site rule.")?;
                let n = value.trim_end_matches('$').replace('*', "").len();
                if rule.is_match(path)
                    && (n > match_len || n == match_len && key == "allow" || match_len == 0)
                {
                    match_len = n;
                    allowed = key == "allow";
                }
            }
        }
    }
    if !allowed {
        return Err("Blocked by robots.txt.".into());
    }
    Ok(std::time::Duration::from_secs_f64(seconds))
}

fn approved(g: &Grants, seed: &str) -> bool {
    let matches = |s: &String| {
        services::public_url(s).is_ok_and(|mut u| {
            u.set_fragment(None);
            u.as_str() == seed
        })
    };
    g.policy.sources.iter().any(matches) || g.discovered.borrow().iter().any(matches)
}

#[path = "research_page.rs"]
mod research_page;

const PENDING_LIMIT: usize = 5000;
#[cfg(test)]
fn crawl(
    g: &Grants,
    a: &Value,
    get: &mut impl FnMut(&str, std::time::Duration) -> Result<(u16, String)>,
) -> Result<Value> {
    fetch(g, a, &mut |url, delay| {
        get(url, delay).map(|(s, body)| (s, body, String::new(), "text/html".into()))
    })
}
fn fetch(
    g: &Grants,
    a: &Value,
    get: &mut impl FnMut(&str, std::time::Duration) -> Result<webcrawler::Response>,
) -> Result<Value> {
    let limit = number(a, "maxPages", 5, 1, 10)?;
    let max_depth = number(a, "maxDepth", 1, 0, 3)?;
    let refresh = match a.get("refresh") {
        Some(v) => v.as_bool().ok_or("Invalid refresh setting.")?,
        None => false,
    };
    let urls = match a.get("urls") {
        Some(v) => v
            .as_array()
            .ok_or("Supply a list of HTTPS URLs.")?
            .as_slice(),
        None => &[],
    };
    if urls.len() > 24 || refresh && urls.is_empty() {
        return Err("Supply up to 24 approved URLs. Refresh requires URLs.".into());
    }
    let mut idx = g.index.borrow_mut();
    let mut queue = VecDeque::<Value>::new();
    let mut seen = HashSet::new();
    for value in urls {
        let mut u = services::public_url(
            value
                .as_str()
                .filter(|s| s.len() <= 4096)
                .ok_or("Invalid public URL.")?,
        )?;
        u.set_fragment(None);
        if !approved(g, u.as_str()) {
            return Err("Source URL not authorized.".into());
        }
        if seen.insert(u.to_string()) {
            queue
                .push_back(json!({"url":u.as_str(),"seed":u.as_str(),"depth":0,"limit":max_depth,"refresh":refresh}));
        }
    }
    if queue.is_empty() {
        for job in std::mem::take(&mut idx.pending) {
            if job["seed"].as_str().is_some_and(|s| approved(g, s)) {
                seen.insert(job["url"].as_str().unwrap_or_default().to_string());
                queue.push_back(job);
            } else {
                idx.pending.push_back(job);
            }
        }
    } else {
        let kept = idx
            .pending
            .iter()
            .filter(|j| !seen.contains(j["url"].as_str().unwrap_or_default()))
            .count();
        if kept + queue.len() > PENDING_LIMIT {
            return Err("Resume the pending crawl before adding more URLs.".into());
        }
        idx.pending
            .retain(|j| !seen.contains(j["url"].as_str().unwrap_or_default()));
    }
    // Only newly discovered links need duplicate suppression. Explicit
    // seeds still go through the cache, refresh and permission checks.
    for item in idx
        .pending
        .iter()
        .chain(idx.checks.iter())
        .chain(g.sources.borrow().iter())
    {
        if let Some(u) = item["url"].as_str() {
            seen.insert(u.to_owned());
        }
    }
    let mut failures = vec![];
    let mut pages = vec![];
    let mut cached = vec![];
    let mut policies = HashMap::new();
    let mut timed_out = false;
    let mut limited = false;
    for _ in 0..limit {
        let Some(job) = queue.pop_front() else { break };
        let seed = services::public_url(job["seed"].as_str().ok_or("Invalid seed.")?)?;
        let url = job["url"].as_str().ok_or("Missing source.")?;
        let base = services::public_url(url)?;
        if seed.origin() != base.origin() || !approved(g, seed.as_str()) {
            return Err("Source outside authorized scope.".into());
        }
        if idx.blocked.contains(&access_key(url)) {
            failures.push(
                json!({"url":url,"error":"Previously blocked.","blocked":true,"cached":true}),
            );
            continue;
        }
        let force = job["depth"] == 0 && job["refresh"] == true;
        if !force
            && let Some(prev) = idx
                .checks
                .iter()
                .rev()
                .find(|r| r["url"] == url || r["requestedUrl"] == url)
            && prev["error"].is_string()
        {
            let mut failure = prev.clone();
            failure["cached"] = json!(true);
            failure["needsRefresh"] = json!(true);
            failures.push(failure);
            continue;
        }
        if !force
            && let Some(doc) = g
                .sources
                .borrow()
                .iter()
                .filter(|d| {
                    (d["url"] == url || d["requestedUrl"] == url) && research_search::readable(d)
                })
                .max_by_key(|d| d["checked"].as_i64().unwrap_or_default())
        {
            let mut item = reference(doc);
            item["cached"] = json!(true);
            item["contentReviewed"] = json!(false);
            cached.push(item);
            continue;
        }
        let mut read = || -> Result<research_page::Page> {
            const PRODUCT: &str = "KoalaHyperCrawler";
            let robots_url = base.join("/robots.txt").map_err(|_| "Invalid site.")?;
            let policy = policies.entry(robots_url.clone()).or_insert_with(|| {
                match webcrawler::follow(&robots_url, PRODUCT, &idx.blocked, None, get) {
                    Ok((_, 200, body, _))
                        if body.len() <= 512000 && !body.trim_start().starts_with('<') =>
                    {
                        Ok(body)
                    }
                    Ok((_, 404 | 410, _, _)) => Ok(String::new()),
                    Ok((_, s @ (401 | 403), _, _)) => Err(format!("robots.txt returned HTTP {s}.")),
                    Ok((_, s @ (429 | 503), _, _)) => {
                        limited = true;
                        Err(format!("robots.txt returned HTTP {s}."))
                    }
                    Err(e) => Err(e),
                    _ => Err("Cannot verify site rules.".to_owned()),
                }
            });
            let (destination, status, body, mime) = webcrawler::follow(
                &base,
                PRODUCT,
                &idx.blocked,
                Some(policy.as_ref().map_err(Clone::clone)?),
                get,
            )?;
            if status != 200 {
                limited = matches!(status, 429 | 503);
                return Err(format!("Source HTTP {status}."));
            }
            research_page::read(destination, &mime, &body, true)
        };
        let research_page::Page {
            url: destination,
            text,
            links,
            title,
            metadata,
        } = match read() {
            Ok(pair) => pair,
            Err(error) => {
                if matches!(
                    error.as_str(),
                    "Tool timed out." | "Crawl time limit reached." | "Source request timed out."
                ) {
                    timed_out = true;
                    queue.push_front(job);
                    break;
                }
                let blocked = access_denied(&error);
                if blocked {
                    idx.blocked.insert(access_key(url));
                }
                failures.push(json!({"url":url,"error":error,"blocked":blocked,"rateLimited":limited,"depth":job["depth"],"limit":job["limit"],"checked":now()}));
                if limited {
                    break;
                }
                continue;
            }
        };
        if destination != base {
            seen.insert(destination.to_string());
            queue.retain(|item| item["url"] != destination.as_str());
            idx.pending
                .retain(|item| item["url"] != destination.as_str());
        }
        let depth = number(&job, "depth", 0, 0, 3)?;
        let ceiling = number(&job, "limit", 0, 0, 3)?;
        if depth < ceiling {
            for link in links {
                if queue.len() + idx.pending.len() >= PENDING_LIMIT {
                    break;
                }
                if seen.insert(link.clone()) {
                    queue.push_back(
                        json!({"url":link,"seed":seed.as_str(),"depth":depth+1,"limit":ceiling}),
                    );
                }
            }
        }
        let lower = text.to_lowercase();
        let matched = g
            .policy
            .terms
            .iter()
            .filter(|t| {
                t.split(',')
                    .any(|w| lower.contains(&w.trim().to_lowercase()))
            })
            .collect::<Vec<_>>();
        let mut page = json!({"url":destination.as_str(),"metadata":metadata,"title":title,"depth":depth,"limit":ceiling,"text":text,"version":engine::version(&text),"checked":now(),"matched":matched});
        if destination != base {
            page["requestedUrl"] = json!(url);
        }
        page["versionId"] = json!(version_id(&page));
        g.sources.borrow_mut().push(page.clone());
        pages.push(page);
    }
    idx.checks.extend(pages.iter().map(reference));
    idx.checks
        .extend(failures.iter().filter(|f| f["cached"] != true).cloned());
    idx.pending.extend(queue);
    let (_, summary) = idx.queue();
    Ok(
        json!({"pages":pages,"cachedSources":cached,"failures":failures,"pending":idx.pending,"queue":summary,"timedOut":timed_out,"rateLimited":limited,"timestamp":now()}),
    )
}

pub fn feedback(result: &Value) -> Value {
    let mut reply = json!({});
    if let Some(object) = result.as_object() {
        for (key, value) in object {
            if !matches!(key.as_str(), "pending" | "pages") {
                reply[key] = value.clone();
            }
        }
    }
    reply["pending"] = json!(result["pending"].as_array().map_or(0, Vec::len));
    reply["pages"] = json!(
        result["pages"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|v| {
                let mut detail = reference(v);
                detail["excerpt"] = json!(segment(v["text"].as_str().unwrap_or_default(), 0, 480));
                detail["matched"] = v["matched"].clone();
                detail
            })
            .collect::<Vec<_>>()
    );
    reply
}

#[cfg(test)]
mod tests {
    use super::*;
    fn execute(g: &Grants, mut a: Value) -> Result<Value> {
        a["tool"] = json!("hyper_web_crawler");
        run(g, &a, || Ok(()))
    }
    #[test]
    fn related_passages_and_read_pages_preserve_exact_text_and_scope() {
        let g = Grants::default();
        let source = "The trial began on 12 May 2020 and ended later that year.";
        let doc = json!({"url":"https://example.org/entry","text":format!("{source}\n{}end","λ".repeat(12_000)),"title":"Index"});
        let id = version_id(&doc);
        let blocked = json!({"url":"https://example.org/challenge","title":"Just a moment...","text":"The experiment was announced in May 2021."});
        let rejected = version_id(&blocked);
        g.sources.borrow_mut().extend([doc, blocked]);
        let r = execute(&g, json!({"action":"search","query":"experiment"})).unwrap();
        assert_eq!(r["matches"], json!([]));
        assert_eq!(r["related"][0]["versionId"], id);
        assert!(
            r["related"][0]["excerpt"]
                .as_str()
                .unwrap()
                .starts_with(source)
        );
        for query in ["experiment AND absent", "\"experiment\"", "experim*"] {
            assert!(
                execute(&g, json!({"action":"search","query":query}))
                    .unwrap()
                    .get("related")
                    .is_none()
            );
        }
        let out = execute(&g, json!({"action":"read","versionId":id})).unwrap();
        assert_eq!(out["nextOffset"], 12000);
        let end = execute(
            &g,
            json!({"action":"read","versionId":id,"offset":out["nextOffset"]}),
        )
        .unwrap();
        assert!(end["nextOffset"].is_null());
        assert_eq!(
            format!(
                "{}{}",
                out["text"].as_str().unwrap(),
                end["text"].as_str().unwrap()
            ),
            g.sources.borrow()[0]["text"]
        );
        let status = execute(&g, json!({"action":"status","section":"pages"})).unwrap();
        assert_eq!(status["pages"], 1);
        assert_eq!(status["items"][0]["versionId"], id);
        assert!(execute(&g, json!({"action":"read","versionId":rejected})).is_err());
        assert!(execute(&g,json!({"action":"remember","key":"k","kind":"evidence","text":"note","status":"open","sources":[rejected]})).is_err());
        assert!(
            !serde_json::to_string(&*g.index.borrow())
                .unwrap()
                .contains(source)
        );
    }
    #[test]
    fn restore_isolates_source_versions_notes_and_passage_offsets() {
        let mut c = Chat {
            project: "p".into(),
            id: "one".into(),
            ..Default::default()
        };
        let base = "https://example.org/";
        let source =
            |s: &str| json!({"action":{"tool":"open_page"},"result":{"url":base,"text":s}});
        c.events = vec![
            json!({"request":{},"scope":"project","project":"p"}),
            source("🌐 café north café"),
            source("café south"),
            source("café south"),
        ];
        let mut moved = c.clone();
        moved.move_to("q");
        moved.events.extend([
            json!({"request":{},"scope":"legacy","project":"q"}),
            source("old"),
            json!({"request":{},"scope":"project","project":"q"}),
            source("new"),
        ]);
        let mut isolated = Grants::default();
        restore(&[moved.clone()], &moved, &mut isolated);
        assert_eq!(isolated.sources.borrow().len(), 1);
        assert_eq!(isolated.sources.borrow()[0]["text"], "new");
        let mut g = Grants::default();
        restore(&[c.clone()], &c, &mut g);
        let r = execute(
            &g,
            json!({"action":"search","query":"café AND north NOT south OR lake"}),
        )
        .unwrap();
        // Search follows the latest page. Citations and explicit reads
        // can still select the previous version of the same URL.
        assert_eq!(r["matches"], json!([]));
        let live = execute(
            &g,
            json!({"action":"search","query":"café AND south NOT north OR lake"}),
        )
        .unwrap();
        assert_eq!(live["matches"].as_array().unwrap().len(), 1);
        let id = &json!(version_id(&c.events[1]["result"]));
        assert_ne!(live["matches"][0]["versionId"], *id);
        let passage = execute(
            &g,
            json!({"action":"passage","versionId":id,"query":"CAFÉ"}),
        )
        .unwrap();
        assert_eq!(passage["offset"], 2);
        assert_eq!(passage["nextOffset"], 13);
        let read = json!({"action":"read","versionId":id,"offset":7});
        assert_eq!(execute(&g, read.clone()).unwrap()["text"], "north café");
        assert!(execute(&g, json!({"action":"read","versionId":id,"url":base})).is_err());
        let mut note = json!({"tool":"hyper_web_crawler","action":"remember","key":"item","kind":"evidence","text":"source","status":"open","sources":[]});
        assert!(execute(&g, note.clone()).is_err());
        note["sources"] = json!([id]);
        for state in ["open", "done"] {
            note["status"] = json!(state);
            c.events
                .push(json!({"action":note,"result":execute(&g,note.clone()).unwrap()}));
        }
        for (project, agent, allow) in [
            ("p", "", true),
            ("q", "", false),
            ("p", "a", false),
            ("", "", false),
        ] {
            let mut scoped = Grants::default();
            restore(
                &[c.clone()],
                &Chat {
                    project: project.into(),
                    agent: agent.into(),
                    ..Default::default()
                },
                &mut scoped,
            );
            let list = execute(&scoped, json!({"action":"status","section":"notes"})).unwrap();
            assert_eq!(list["total"], u64::from(allow));
            if allow {
                assert_eq!(list["items"][0]["status"], "done");
            }
            assert_eq!(execute(&scoped, read.clone()).is_ok(), allow);
            assert_eq!(scoped.sources.borrow().len(), if allow { 2 } else { 0 });
        }
    }
    #[test]
    fn site_limits_and_timeouts_stop_the_batch_and_restore_only_pending_work() {
        let urls = ["https://example.org/a", "https://example.org/b"];
        for (at_rules, code) in [
            (true, 429),
            (false, 429),
            (true, 503),
            (false, 503),
            (true, 0),
            (false, 0),
        ] {
            let mut g = Grants::default();
            g.policy.sources = urls.map(String::from).to_vec();
            let action =
                json!({"tool":"hyper_web_crawler","action":"crawl","urls":urls,"refresh":true});
            let mut calls = 0;
            let result = crawl(&g, &action, &mut |url, _| {
                calls += 1;
                if url.ends_with("robots.txt") && !at_rules {
                    return Ok((404, String::new()));
                }
                assert!(!url.ends_with("/b"));
                if code == 0 {
                    Err("Tool timed out.".into())
                } else {
                    Ok((code, String::new()))
                }
            })
            .unwrap();
            assert_eq!(calls, if at_rules { 1 } else { 2 });
            assert_eq!(result["timedOut"], code == 0);
            assert_eq!(result["rateLimited"], code != 0);
            assert_eq!(result["queue"]["failed"], u64::from(code != 0));
            let count = if code == 0 { 2 } else { 1 };
            assert_eq!(result["queue"]["pending"], count);
            let c = Chat {
                agent: "test".into(),
                events: vec![json!({"action":action,"result":result})],
                ..Default::default()
            };
            let mut next = Grants::default();
            restore(std::slice::from_ref(&c), &c, &mut next);
            next.policy.sources = g.policy.sources;
            let request = json!({"action":"status","section":"queue"});
            let status = execute(&next, request.clone()).unwrap();
            assert_eq!(status["total"], 2);
            assert_eq!(status["queue"], result["queue"]);
            if code != 0 {
                let cached = crawl(&next, &json!({"urls":[urls[0]]}), &mut |_, _| {
                    panic!("failed check repeated")
                })
                .unwrap();
                assert_eq!(cached["failures"][0]["needsRefresh"], true);
                assert_eq!(cached["queue"], result["queue"]);
            }
            let mut ok = |url: &str, _| {
                if url.ends_with("robots.txt") {
                    Ok((404, String::new()))
                } else {
                    Ok((200, "<p>Page</p>".into()))
                }
            };
            let resumed = crawl(&next, &json!({}), &mut ok).unwrap();
            assert_eq!(resumed["pages"].as_array().unwrap().len(), count);
            assert_eq!(resumed["queue"]["done"], count);
            if code != 0 {
                let refreshed =
                    crawl(&next, &json!({"urls":[urls[0]],"refresh":true}), &mut ok).unwrap();
                assert_eq!(refreshed["queue"]["failed"], 0);
                assert_eq!(refreshed["queue"]["done"], 2);
                let history = execute(&next, request).unwrap();
                let first = history["items"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|item| item["url"] == urls[0])
                    .unwrap();
                assert_eq!(first["attempts"], 2);
                assert_eq!(first["status"], "done");
            }
        }
    }
    #[test]
    fn large_queue_rejects_overflow_without_losing_jobs_and_paginates_status() {
        let mut g = Grants::default();
        let site = "https://example.org/";
        g.policy.sources.push(site.into());
        g.index.get_mut().pending = (0..5000)
            .map(|n| json!({"seed":site,"url":format!("{site}{n}"),"depth":1,"limit":1}))
            .collect();
        assert!(
            crawl(&g, &json!({"urls":[site]}), &mut |_, _| panic!(
                "full queue"
            ))
            .is_err()
        );
        let status = execute(
            &g,
            json!({"action":"status","section":"queue","offset":4981}),
        )
        .unwrap();
        assert_eq!(status["items"].as_array().unwrap().len(), 19);
        assert_eq!(status["queue"]["pending"], 5000);
        assert!(status["nextOffset"].is_null());
        let done = crawl(&g, &json!({"maxPages":1}), &mut |url, _| {
            if url.ends_with("robots.txt") {
                Ok((404, String::new()))
            } else {
                Ok((200, "<p>Done</p>".into()))
            }
        })
        .unwrap();
        assert_eq!(feedback(&done)["pending"], 4999);
        assert_eq!(done["queue"]["done"], 1);
    }
    #[test]
    fn follows_checked_redirects_and_records_metadata_without_leaving_the_site() {
        let start = "https://example.org/start";
        let mut g = Grants::default();
        g.policy.sources.push(start.into());
        let action = json!({"urls":[start]});
        let mut calls = vec![];
        let result=fetch(&g,&action,&mut|url,delay|{
            calls.push(url.to_owned());
            let (status,body,target)=match url{
                "https://example.org/robots.txt"=>(302,"","https://example.org/rules"),
                "https://example.org/rules"=>(200,"User-agent: KoalaHyperCrawler\nCrawl-delay: 3\nDisallow: /closed",""),
                "https://example.org/start"=>(301,"","https://example.org/articles/news#part"),
                "https://example.org/articles/news"=>{
                    assert_eq!(delay.as_secs(),3);
                    (200,r#"<head><title>Test</title><meta name="dc.creator" content="Research &amp; Review"><meta property="article:published_time" content="2026-01-01"></head><p>News</p><a href="go">Go</a><a href="/more">More</a>"#,"")
                }
                "https://example.org/articles/go"=>(302,"","https://example.org/closed"),
                "https://example.org/more"=>(302,"","https://other.org/out"),
                _=>panic!("unauthorized URL")
            };
            Ok((status,body.into(),target.into(),"text/html".into()))
        }).unwrap();
        assert_eq!(calls.len(), 6);
        assert_eq!(result["failures"][0]["blocked"], true);
        assert!(
            result["failures"][1]["error"]
                .as_str()
                .unwrap()
                .contains("leaves")
        );
        let page = &result["pages"][0];
        assert_eq!(page["url"], "https://example.org/articles/news");
        assert_eq!(page["requestedUrl"], start);
        assert_eq!(page["metadata"]["author"], "Research & Review");
        assert_eq!(page["metadata"]["publishedAt"], "2026-01-01");
        let saved = crawl(&g, &action, &mut |_, _| panic!("cached redirect requested")).unwrap();
        assert_eq!(saved["cachedSources"][0]["versionId"], page["versionId"]);
        assert_eq!(saved["queue"]["done"], 1);
    }
    #[test]
    fn a_challenge_never_overwrites_or_becomes_citable_evidence() {
        let url = "https://example.org/source";
        let old = json!({"url":url,"text":"Study report","checked":1});
        let challenge =
            json!({"url":url,"title":"Robot Check","text":"Verify your browser","checked":2});
        let event = json!({"action":{"tool":"hyper_web_crawler","action":"crawl"},"result":{"pages":[old,challenge],"failures":[]}});
        let chat = Chat {
            agent: "a".into(),
            events: vec![event],
            ..Default::default()
        };
        let mut g = Grants::default();
        restore(std::slice::from_ref(&chat), &chat, &mut g);
        assert_eq!(g.sources.borrow().as_slice(), std::slice::from_ref(&old));
        assert_eq!(
            execute(&g, json!({"action":"search","query":"report"})).unwrap()["search"]["count"],
            1
        );
        assert!(
            crate::research_plan::doc(
                std::slice::from_ref(&challenge),
                &json!({"versionId":version_id(&challenge)})
            )
            .is_err()
        );
        g.policy.sources.push(url.into());
        let blocked = crawl(&g, &json!({"urls":[url],"refresh":true}), &mut |_, _| {
            panic!("blocked")
        })
        .unwrap();
        assert_eq!(blocked["failures"][0]["cached"], true);
    }
    #[test]
    fn crawl_authority_queue_robots_cache_and_partial_failure() {
        let mut g = Grants::default();
        let url = "https://example.org/";
        let start = json!({"tool":"hyper_web_crawler","action":"crawl","urls":[url],"maxPages":1});
        let never = |_: &str, _| panic!("unexpected request");
        assert!(crawl(&g, &start, &mut never.clone()).is_err());
        g.policy.sources.push(url.into());
        let mut calls = vec![];
        let first=crawl(&g,&start,&mut |u,delay|{
            calls.push(u.to_owned());
            if u.ends_with("robots.txt"){return Ok((200,"User-agent: *\nCrawl-delay: 2".into()));}
            assert_eq!(delay.as_secs(),2);
            Ok((200,r#"<title>Index of articles</title><h1>Example</h1><a href="/a">A</a><a href="https://other.org/">Other</a><a href="/hidden">No</a><a href="/b">B</a>"#.into()))
        }).unwrap();
        assert_eq!(calls.len(), 2);
        assert_eq!(first["pages"][0]["title"], "Index of articles");
        assert_eq!(first["pending"].as_array().unwrap().len(), 3);
        assert_eq!(feedback(&first)["pending"], 3);
        assert!(feedback(&first)["pages"][0]["text"].is_null());
        let c = Chat {
            agent: "agent".into(),
            events: vec![json!({"action":start,"result":first})],
            ..Default::default()
        };
        let mut g = Grants::default();
        restore(&[c.clone()], &c, &mut g);
        let resume = json!({"action":"crawl"});
        let revoked = crawl(&g, &resume, &mut never.clone()).unwrap();
        assert_eq!(revoked["pages"], json!([]));
        g.policy.sources.push(url.into());
        let mut requested = vec![];
        let next = crawl(&g, &resume, &mut |u, _| {
            requested.push(u.to_string());
            match u {
                "https://example.org/robots.txt" => {
                    Ok((200, "User-agent: *\nDisallow: /hid*".into()))
                }
                "https://example.org/a" => Ok((200, "<p>Page A</p>".into())),
                "https://example.org/b" => Ok((403, "Denied".into())),
                _ => panic!("Outside approved source set"),
            }
        })
        .unwrap();
        assert_eq!(requested.len(), 3);
        assert_eq!(next["pages"][0]["text"], "Page A");
        assert_eq!(next["failures"].as_array().unwrap().len(), 2);
        assert_eq!(next["pending"], json!([]));
        let cache = crawl(&g, &start, &mut never.clone()).unwrap();
        assert_eq!(
            cache["cachedSources"][0]["versionId"],
            first["pages"][0]["versionId"]
        );
        assert_eq!(cache["pages"], json!([]));
        g.policy.sources.push("https://example.org/b".into());
        let denied = crawl(
            &g,
            &json!({"urls":["https://example.org/b"],"refresh":true}),
            &mut never.clone(),
        )
        .unwrap();
        assert_eq!(denied["failures"][0]["cached"], true);
    }
    #[test]
    fn authorized_model_action_is_required_for_local_index_access() {
        let mut s = Scope::default();
        let a = json!({"tool":"hyper_web_crawler","action":"status"});
        assert!(engine::tool(&s, &[], &a, "").is_err());
        s.tools.push("hyper_web_crawler".into());
        assert_eq!(engine::tool(&s, &[], &a, "").unwrap().0["total"], 0);
        let mut body = json!({});
        s.grants.policy.format = "Native tools".into();
        crate::decisions::configure(&mut body, &s, true, &[]);
        let args = &body["tools"][0]["function"]["parameters"]["properties"];
        assert_eq!(args["sources"]["items"]["type"], "integer");
        assert_eq!(args["urls"]["items"]["type"], "string");
    }
}
