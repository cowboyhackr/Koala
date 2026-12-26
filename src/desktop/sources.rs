//! Selected public sources. Only a model choice invokes the reader.
//! The checkpoint identity includes filters and the normalized URL, but not the display name.
use crate::{
    capabilities::Grants,
    engine::version,
    services::public_url,
    store::{Result, now},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, HashSet};
use url::Url;

#[derive(Clone)]
pub struct Source {
    name: String,
    pub url: Url,
    paths: Vec<String>,
    terms: Vec<Vec<String>>,
    key: String,
}
#[derive(Serialize, Deserialize, Default, Clone)]
pub struct Snapshot {
    checked: i64,
    items: BTreeMap<String, Item>,
}
#[derive(Serialize, Deserialize, Clone)]
struct Item {
    version: String,
    #[serde(default, skip_serializing_if = "Value::is_null")]
    facts: Value,
}
pub type History = BTreeMap<String, Snapshot>;

fn normalized(raw: &str) -> Result<Url> {
    let mut url = public_url(raw)?;
    url.set_fragment(None);
    Ok(url)
}
pub fn parse(lines: &[String], terms: &[String]) -> Result<Vec<Source>> {
    if lines.len() > 24
        || lines.join("\n").chars().count() > 32000
        || terms.join("\n").chars().count() > 2000
    {
        return Err(
            "Use up to 24 sources, 32,000 source characters and 2,000 match characters.".into(),
        );
    }
    let terms: Vec<Vec<String>> = terms
        .iter()
        .map(|s| {
            s.split(',')
                .map(str::trim)
                .filter(|w| !w.is_empty())
                .map(str::to_lowercase)
                .collect::<Vec<_>>()
        })
        .filter(|g| !g.is_empty())
        .collect();
    let mut unique = HashSet::new();
    let mut sources = vec![];
    for line in lines {
        let parts = line.split('|').map(str::trim).collect::<Vec<_>>();
        let (name, url, paths) = match &parts[..] {
            [url] => (None, *url, ""),
            [label, url] => (Some(*label), *url, ""),
            [label, url, paths] => (Some(*label), *url, *paths),
            _ => return Err("Use Name | URL | /path, /other-path.".into()),
        };
        if url.chars().any(char::is_whitespace) {
            return Err("Check the source address.".into());
        }
        let url = normalized(url)?;
        if !unique.insert(url.clone()) {
            return Err("Each source needs a different URL.".into());
        }
        let name = name.unwrap_or(url.host_str().unwrap());
        let paths: Vec<_> = paths
            .split(',')
            .map(str::trim)
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
            .collect();
        if name.is_empty()
            || name.chars().count() > 200
            || name.chars().any(char::is_control)
            || paths.iter().any(|p| !p.starts_with('/'))
        {
            return Err("Check the source name and path prefixes.".into());
        }
        let key = version(&json!([url.as_str(), paths, terms]).to_string());
        sources.push(Source {
            name: name.into(),
            url,
            paths,
            terms: terms.clone(),
            key,
        });
    }
    Ok(sources)
}
struct Row {
    title: String,
    url: String,
    date: String,
    text: String,
    facts: Value,
}
fn plain(body: &str) -> String {
    crate::document::parse(body)
        .0
        .into_iter()
        .map(|(_, s)| s)
        .collect::<Vec<_>>()
        .join(" ")
}
#[path = "article_text.rs"]
mod article_text;
fn field(node: roxmltree::Node<'_, '_>, tag: &str) -> String {
    node.children()
        .find(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(tag))
        .map(|n| {
            n.descendants()
                .filter(|d| d.is_text())
                .filter_map(|d| d.text())
                .collect::<Vec<_>>()
                .join(" ")
                .trim()
                .to_string()
        })
        .unwrap_or_default()
}
fn publication(source: &Source, body: &str) -> Result<(Vec<Row>, Option<Value>)> {
    let head = body.chars().take(4096).collect::<String>().to_lowercase();
    if !["<rss", "<feed", "<urlset"]
        .iter()
        .any(|tag| head.contains(tag))
        && (head.contains("<html") || head.contains("<!doctype html"))
    {
        let (mut title, text) = article_text::parse(body)?;
        if title.is_empty() {
            title = source.name.clone()
        }
        let excerpt = text.chars().take(200000).collect::<String>();
        let page = json!({"url":source.url.as_str(),"title":title,"version":version(&excerpt),"checked":now(),"text":excerpt,"truncated":excerpt.len()!=text.len()});
        return Ok((
            vec![Row {
                title,
                text,
                url: source.url.to_string(),
                date: String::new(),
                facts: Value::Null,
            }],
            Some(page),
        ));
    }
    let doc =
        roxmltree::Document::parse(body).map_err(|_| "Expected HTML, a feed or a sitemap.")?;
    let tag = match doc.root_element().tag_name().name() {
        "urlset" => "url",
        "rss" => "item",
        "feed" => "entry",
        _ => return Err("Expected a publisher feed or sitemap.".into()),
    };
    let mut rows = vec![];
    for node in doc
        .descendants()
        .filter(|n| n.has_tag_name(tag) || n.is_element() && n.tag_name().name() == tag)
    {
        let raw = match tag {
            "url" => field(node, "loc"),
            "entry" => node
                .children()
                .find(|n| {
                    n.has_tag_name("link") && n.attribute("rel").is_none_or(|r| r == "alternate")
                })
                .and_then(|n| n.attribute("href"))
                .unwrap_or_default()
                .to_string(),
            _ => field(node, "link"),
        };
        if raw.is_empty() {
            return Err("A publication entry has no link.".into());
        }
        let target = normalized(
            source
                .url
                .join(&raw)
                .map_err(|_| "Invalid publication link.")?
                .as_str(),
        )?;
        if target.origin() != source.url.origin() {
            return Err("A publication link is outside the selected site.".into());
        }
        if !source.paths.is_empty()
            && !source
                .paths
                .iter()
                .any(|path| target.path().starts_with(path))
        {
            continue;
        }
        let title = if tag == "url" {
            target
                .path()
                .trim_end_matches('/')
                .rsplit('/')
                .next()
                .unwrap_or_default()
                .replace('-', " ")
        } else {
            field(node, "title")
        };
        if title.is_empty() {
            return Err("A publication entry has no title.".into());
        }
        let text = ["encoded", "description", "summary", "content"]
            .into_iter()
            .map(|t| field(node, t))
            .find(|s| !s.is_empty())
            .map(|s| plain(&s))
            .unwrap_or_default();
        rows.push(Row {
            title,
            url: target.into(),
            date: field(
                node,
                match tag {
                    "url" => "lastmod",
                    "entry" => "updated",
                    _ => "pubDate",
                },
            ),
            text,
            facts: Value::Null,
        });
    }
    if rows.is_empty() {
        return Err("No publication records found.".into());
    }
    Ok((rows, None))
}

fn trials(source: &Source, read: &mut impl FnMut(&str) -> Result<String>) -> Result<Vec<Row>> {
    let mut url = source.url.clone();
    let mut tokens = HashSet::new();
    let mut rows = Vec::new();
    loop {
        let data: Value =
            serde_json::from_str(&read(url.as_str())?).map_err(|_| "Invalid registry response.")?;
        for study in data["studies"].as_array().ok_or("Missing studies.")? {
            let protocol = &study["protocolSection"];
            let info = &protocol["identificationModule"];
            let status = &protocol["statusModule"];
            let id = info["nctId"]
                .as_str()
                .filter(|s| {
                    s.len() == 11
                        && s.starts_with("NCT")
                        && s[3..].bytes().all(|b| b.is_ascii_digit())
                })
                .ok_or("Invalid study ID.")?;
            let title = info["briefTitle"]
                .as_str()
                .filter(|s| !s.is_empty())
                .ok_or("Missing study title.")?;
            let state = status["overallStatus"]
                .as_str()
                .ok_or("Missing study status.")?;
            let mut drugs: Vec<_> = protocol["armsInterventionsModule"]["interventions"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| v["name"].as_str())
                .collect();
            drugs.sort_unstable();
            let date = status["lastUpdatePostDateStruct"]["date"]
                .as_str()
                .unwrap_or_default();
            let facts = json!({"status":state,"phase":protocol["designModule"]["phases"],"treatments":drugs,"resultsPosted":status["resultsFirstPostDateStruct"]["date"].as_str().unwrap_or(if study["hasResults"]==true{"yes"}else{"none"}),"updated":date});
            rows.push(Row {
                title: title.into(),
                url: format!("https://clinicaltrials.gov/study/{id}"),
                date: date.into(),
                text: String::new(),
                facts,
            });
        }
        let Some(token) = data["nextPageToken"].as_str().filter(|v| !v.is_empty()) else {
            return Ok(rows);
        };
        if !tokens.insert(token.to_owned()) {
            return Err("Registry repeated a page token.".into());
        }
        url = source.url.clone();
        let params: Vec<_> = source
            .url
            .query_pairs()
            .filter(|(k, _)| k != "pageToken")
            .collect();
        url.query_pairs_mut()
            .clear()
            .extend_pairs(params)
            .append_pair("pageToken", token);
    }
}
fn matches(source: &Source, text: &str) -> bool {
    let lower = text.to_lowercase();
    source
        .terms
        .iter()
        .all(|g| g.iter().any(|w| lower.contains(w)))
}
fn compare(
    source: &Source,
    previous: Option<&Snapshot>,
    inventory: bool,
    read: &mut impl FnMut(&str) -> Result<String>,
) -> Result<(Value, Snapshot, Option<Value>)> {
    let registry = source.url.host_str() == Some("clinicaltrials.gov")
        && source.url.path() == "/api/v2/studies";
    let (rows, page) = if registry {
        (trials(source, read)?, None)
    } else {
        publication(source, &read(source.url.as_str())?)?
    };
    if rows.len() > 10000 {
        return Err("Narrow the source to 10,000 records.".into());
    }
    let mut next = previous.cloned().unwrap_or_default();
    next.checked = now();
    let mut changes = vec![];
    for row in rows.iter().take(if inventory { 10 } else { rows.len() }) {
        let digest = version(&json!([row.title, row.date, row.text, row.facts]).to_string());
        let id = version(&row.url);
        let old = next.items.get(&id);
        if old.is_some_and(|o| o.version == digest) {
            continue;
        }
        if inventory || previous.is_some() {
            let mut evidence = format!("{} {}", row.title, row.text);
            if !registry
                && row.url != source.url.as_str()
                && (row.text.is_empty() || !matches(source, &evidence))
            {
                evidence = format!("{} {}", row.title, article_text::parse(&read(&row.url)?)?.1);
            }
            if registry || matches(source, &evidence) {
                let mut change = json!({"kind":if inventory{"Current"}else if old.is_some(){"Changed"}else{"New"},"title":row.title,"date":row.date,"url":row.url});
                if registry {
                    let mut fields = json!({});
                    for (name, value) in row.facts.as_object().unwrap() {
                        if let Some(o) = old {
                            if &o.facts[name] != value {
                                fields[name] = json!({"from":o.facts[name],"to":value})
                            }
                        } else {
                            fields[name] = value.clone()
                        }
                    }
                    change["fields"] = fields;
                    change["id"] = json!(row.url.rsplit('/').next());
                } else {
                    let lower = evidence.to_lowercase();
                    let index = source
                        .terms
                        .first()
                        .and_then(|g| g.iter().find_map(|w| lower.find(w)))
                        .map_or(0, |i| lower[..i].chars().count());
                    change["excerpt"] = json!(
                        evidence
                            .chars()
                            .skip(index.saturating_sub(110))
                            .take(470)
                            .collect::<String>()
                    );
                }
                changes.push(change);
            }
        }
        next.items.insert(
            id,
            Item {
                version: digest,
                facts: row.facts.clone(),
            },
        );
    }
    if next.items.len() > 50000 {
        return Err("Narrow the source history.".into());
    }
    let status = if inventory {
        "Read"
    } else if previous.is_none() {
        "Baseline"
    } else if changes.is_empty() {
        "No relevant change"
    } else {
        "Changed"
    };
    let mut report = json!({"source":source.name,"url":source.url.as_str(),"status":status,"checkedAt":next.checked,"since":previous.map(|p|p.checked),"records":rows.len(),"changes":changes});
    if inventory {
        report["sampled"] = json!(rows.len().min(10))
    }
    Ok((report, next, page))
}

pub fn run(g: &Grants, a: &Value, check: impl FnMut() -> Result<()>) -> Result<Value> {
    run_http(g, a, check, crate::services::publication_request)
}
#[cfg(test)]
fn run_with(
    g: &Grants,
    a: &Value,
    check: impl FnMut() -> Result<()>,
    mut get: impl FnMut(&str) -> Result<String>,
) -> Result<Value> {
    run_http(g, a, check, |url| {
        get(url).map(|s| (200, s.into_bytes(), String::new()))
    })
}
fn run_http(
    g: &Grants,
    a: &Value,
    mut check: impl FnMut() -> Result<()>,
    mut get: impl FnMut(&str) -> Result<(u16, Vec<u8>, String)>,
) -> Result<Value> {
    if a["tool"] != "read_sources"
        || a.as_object()
            .is_none_or(|m| m.keys().any(|k| !matches!(k.as_str(), "tool" | "input")))
    {
        return Err("Invalid Read Sources arguments.".into());
    }
    let input = a["input"]
        .as_str()
        .ok_or("Enter a source list or saved sources.")?
        .trim();
    let inventory = input != "saved sources";
    let items = if inventory {
        let urls = input
            .lines()
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .collect::<Vec<_>>();
        let sources = parse(&urls, &[])?;
        for s in &sources {
            if !g
                .policy
                .sources
                .iter()
                .chain(g.discovered.borrow().iter())
                .any(|url| normalized(url).is_ok_and(|u| s.url == u))
            {
                return Err("Source URL not authorized.".into());
            }
        }
        sources
    } else {
        g.configured_sources.clone()
    };
    if items.is_empty() {
        return Err("Select at least one source.".into());
    }
    if inventory
        && let [item] = items.as_slice()
        && !input.contains(['|', '\n', '\r'])
    {
        check()?;
        if let Some(saved) = crate::crawler::saved_read(g, item.url.as_str(), now()) {
            return Ok(saved);
        }
    }
    let mut reports = vec![];
    let mut updates = History::new();
    let mut pages = vec![];
    let mut bytes = 0;
    let mut requests = 0;
    let started = std::time::Instant::now();
    for source in items {
        check()?;
        let history = g.source_history.borrow();
        let previous = if inventory {
            None
        } else {
            history.get(&source.key)
        };
        let outcome = compare(&source, previous, inventory, &mut |url| {
            // Only follow redirects for the source or a selected entry. Keep
            // the original evidence URL and checkpoint key across site moves.
            let mut current = normalized(url)?;
            let article = current != source.url
                && !source.paths.is_empty()
                && source.paths.iter().any(|p| current.path().starts_with(p));
            let (status, data) = crate::services::follow_public(g, &mut current, |target| {
                check()?;
                if target.origin() != source.url.origin()
                    || (article && !source.paths.iter().any(|p| target.path().starts_with(p)))
                {
                    return Err("Redirect leaves the selected source.".into());
                }
                requests += 1;
                if requests > 200 || started.elapsed().as_secs() >= g.seconds("read_sources") {
                    return Err("Source request limit reached.".into());
                }
                let response = get(target.as_str())?;
                bytes += response.1.len();
                if bytes > 32 * 1024 * 1024 {
                    return Err("Source data exceeds 32 MB.".into());
                }
                Ok(response)
            })?;
            if status != 200 {
                return Err(format!("HTTP {status}"));
            }
            String::from_utf8(data).map_err(|_| "Expected UTF-8 source text.".into())
        });
        check()?;
        match outcome{
 Ok((r,next,page))=>{
 reports.push(r);
 if !inventory{updates.insert(source.key,next);}
 if let Some(page)=page{pages.push(page)}
 }
 Err(error)=>reports.push(json!({"url":source.url.as_str(),"source":source.name,"checkedAt":now(),"since":previous.map(|s|s.checked),"status":"Access failed","error":error}))
 }
    }
    let result = json!({"sources":reports,"pages":pages,"checkpoints":updates,"saved":!inventory});
    if result.to_string().len() > 8 * 1024 * 1024 {
        return Err("Narrow the source list before saving this check.".into());
    }
    g.source_history.borrow_mut().extend(updates);
    g.sources.borrow_mut().extend(pages);
    Ok(result)
}
// Checkpoint metadata stays in the agent profile. Only the verified reports reach the model.
pub fn persist(ext: &mut crate::capabilities::Extensions, agent: &str, result: &mut Value) {
    let Some(value) = result.as_object_mut().and_then(|o| o.remove("checkpoints")) else {
        return;
    };
    if agent.is_empty() || result["saved"] != true {
        return;
    }
    if let Ok(updates) = serde_json::from_value::<History>(value)
        && !updates.is_empty()
    {
        let history = ext.source_history.entry(agent.to_owned()).or_default();
        for (k, s) in updates {
            if history.get(&k).is_none_or(|p| p.checked <= s.checked) {
                history.insert(k, s);
            }
        }
    }
}
pub fn feedback(result: &Value) -> Value {
    if result["cached"] == true {
        return result.clone();
    }
    let mut summaries = result["sources"].clone();
    for entry in summaries.as_array_mut().into_iter().flatten() {
        if let Some(changes) = entry["changes"].as_array_mut() {
            let count = changes.len();
            changes.truncate(40);
            entry["changeCount"] = json!(count);
        }
    }
    json!({"saved":result["saved"],"sources":summaries,"instructions":"Baseline is the first successful check. Distinguish current inventory from changes. Include access failures. If changeCount exceeds the returned list, report partial coverage."})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Agent, Chat, Store};
    const FEED: &str = "Archive | https://example.org/feed | /news/,/articles/";
    fn configured() -> Grants {
        let mut g = Grants {
            configured_sources: parse(&[FEED.into()], &["boat,rail".into(), "north".into()])
                .unwrap(),
            ..Default::default()
        };
        g.policy.sources.push("https://example.org/feed".into());
        g
    }
    fn saved() -> Value {
        json!({"tool":"read_sources","input":"saved sources"})
    }
    fn feed(title: &str) -> String {
        format!(
            "<rss><channel><item><title>{title}</title><description><![CDATA[<b>north coast</b>]]></description><link>/news/item</link></item><item><title>Excluded</title><link>/sport</link></item></channel></rss>"
        )
    }
    #[test]
    fn page_chrome_does_not_trigger_saved_source_changes() {
        let g = configured();
        let read = |menu: &str, body: &str| {
            run_with(&g,&saved(),||Ok(()),|_|Ok(format!("<html><body><nav>{menu}</nav><main>{body}</main><footer>Boat north</footer></body></html>"))).unwrap()
        };
        assert_eq!(read("Home", "Initial")["sources"][0]["status"], "Baseline");
        assert_eq!(
            read("News", "Initial")["sources"][0]["status"],
            "No relevant change"
        );
        let unrelated = read("Boat north", "A different crossing.");
        assert_eq!(unrelated["sources"][0]["status"], "No relevant change");
        assert_eq!(unrelated["pages"][0]["text"], "A different crossing.");
        assert_eq!(
            read("Home", "A rail line to the north.")["sources"][0]["status"],
            "Changed"
        );
        let denied = read("Home", "Verify you are human");
        assert_eq!(denied["sources"][0]["status"], "Access failed");
        assert_eq!(denied["pages"], json!([]));
        assert_eq!(
            read("Home", "A rail line to the north.")["sources"][0]["status"],
            "No relevant change"
        );
    }
    #[test]
    fn redirects_keep_original_grants_filters_and_checkpoint() {
        let g = configured();
        let redirects = |location: &str| Ok((302, vec![255], location.to_owned()));
        let data = |text: String| Ok((200, text.into_bytes(), String::new()));
        let mut calls = vec![];
        let result = run_http(
            &g,
            &saved(),
            || Ok(()),
            |url| {
                calls.push(url.to_string());
                if calls.len() == 1 {
                    redirects("/feeds/current#news")
                } else {
                    data(feed("Boat"))
                }
            },
        )
        .unwrap();
        assert_eq!(
            calls,
            [
                "https://example.org/feed",
                "https://example.org/feeds/current"
            ]
        );
        assert_eq!(result["sources"][0]["status"], "Baseline");
        let before = serde_json::to_value(&*g.source_history.borrow()).unwrap();
        for target in [
            "//elsewhere.example.org/",
            "http://example.org/",
            "https://who@example.org/",
            "https://example.org:8443/",
            "/feed#loop",
            "",
        ] {
            let mut calls = 0;
            let result = run_http(
                &g,
                &saved(),
                || Ok(()),
                |_| {
                    calls += 1;
                    redirects(target)
                },
            )
            .unwrap();
            assert_eq!(calls, 1);
            assert_eq!(result["sources"][0]["status"], "Access failed");
        }
        let result = run_http(
            &g,
            &saved(),
            || Ok(()),
            |url| match url {
                "https://example.org/feed" => data(feed("Travel")),
                "https://example.org/news/item" => redirects("/sport/outside"),
                _ => panic!("outside article path"),
            },
        )
        .unwrap();
        assert_eq!(result["sources"][0]["status"], "Access failed");
        let mut count = 0;
        let r = run_http(
            &g,
            &saved(),
            || Ok(()),
            |_| {
                count += 1;
                redirects(&format!("?next={count}"))
            },
        )
        .unwrap();
        assert_eq!(count, 5);
        assert_eq!(r["sources"][0]["error"], "Too many redirects.");
        let mut cancelled = false;
        assert!(
            run_http(
                &g,
                &saved(),
                || if std::mem::replace(&mut cancelled, true) {
                    Err("Stopped.".into())
                } else {
                    Ok(())
                },
                |_| panic!()
            )
            .is_err()
        );
        assert_eq!(
            serde_json::to_value(&*g.source_history.borrow()).unwrap(),
            before
        );
    }
    #[test]
    fn direct_reads_reuse_only_recent_cited_latest_versions_in_the_working_scope() {
        use crate::crawler::{compact_catalog, saved_read, version_id};
        let mut tools = [
            "read_sources",
            "research_browser",
            "research_plan",
            "hyper_web_crawler",
        ]
        .map(String::from)
        .to_vec();
        let mut g = Grants {
            compact_research: compact_catalog(&tools),
            ..Default::default()
        };
        assert!(g.compact_research);
        tools.push("code".into());
        assert!(!compact_catalog(&tools));
        assert!(!compact_catalog(&tools[..2]));
        let at = now();
        let url = "https://example.org/a";
        let quote = "A vessel crossed the lake.";
        let doc = json!({"url":url,"title":"Log","text":quote,"checked":at-100});
        let id = version_id(&doc);
        g.sources.borrow_mut().push(doc.clone());
        let action = json!({"tool":"read_sources","input":url});
        assert!(saved_read(&g, url, at).is_none());
        g.notebook.borrow_mut().insert(
            "entry".into(),
            json!({"action":"claim","versionId":id,"quote":"another passage"}),
        );
        assert!(saved_read(&g, url, at).is_none());
        g.notebook.borrow_mut().insert(
            "entry".into(),
            json!({"action":"claim","versionId":id,"quote":quote}),
        );
        let never = |_: &str| panic!("unexpected network request");
        assert!(run_with(&g, &action, || Ok(()), never).is_err());
        g.discovered.borrow_mut().push(url.into());
        assert!(run_with(&g, &action, || Err("Stopped.".into()), never).is_err());
        let saved = run_with(&g, &action, || Ok(()), never).unwrap();
        assert_eq!(saved["cached"], true);
        assert_eq!(saved["live"], false);
        assert_eq!(saved["versionId"], id);
        assert!(saved.get("checked").is_none() && saved.get("text").is_none());
        assert_eq!(feedback(&saved), saved);
        assert!(g.source_history.borrow().is_empty());
        assert_eq!(g.sources.borrow().len(), 1);
        assert!(saved_read(&g, url, at - 101).is_none());
        assert!(saved_read(&g, url, at - 100 + 7 * 86400 - 1).is_some());
        assert!(saved_read(&g, url, at - 100 + 7 * 86400).is_none());
        g.policy.format = "Native tools".into();
        assert!(saved_read(&g, url, at).is_none());
        g.policy.format.clear();
        g.configured_sources = configured().configured_sources;
        assert!(saved_read(&g, url, at).is_none());
        g.configured_sources.clear();
        let newer = json!({"url":url,"checked":at,"text":"Later report"});
        g.sources.borrow_mut().insert(0, newer);
        assert!(saved_read(&g, url, at).is_none());
        assert_eq!(
            run_with(
                &g,
                &action,
                || Ok(()),
                |_| Ok("<html><body>Fresh text</body></html>".into())
            )
            .unwrap()["sources"][0]["status"],
            "Read"
        );
    }
    #[test]
    fn explicit_addresses_are_checked_before_fetch_and_do_not_advance_history() {
        let g = configured();
        for url in [
            "https://example.org/other",
            "https://127.0.0.1/",
            "https://a:b@example.org/",
        ] {
            assert!(
                run_with(
                    &g,
                    &json!({"tool":"read_sources","input":url}),
                    || Ok(()),
                    |_| panic!()
                )
                .is_err()
            );
        }
        let r = run_with(
            &g,
            &json!({"tool":"read_sources","input":g.policy.sources[0]}),
            || Ok(()),
            |_| Ok("<html><body>Evidence</body></html>".into()),
        )
        .unwrap();
        assert_eq!(r["sources"][0]["status"], "Read");
        assert!(g.source_history.borrow().is_empty());
        assert_eq!(g.sources.borrow()[0]["text"], "Evidence");
        assert!(
            parse(
                &[FEED.into(), "https://example.org/feed#section".into()],
                &[]
            )
            .is_err()
        );
        assert!(parse(&["X | https://example.org/ | relative".into()], &[]).is_err());
        assert!(run_with(&g, &saved(), || Err("Stop".into()), |_| panic!()).is_err());
    }
    #[test]
    fn failed_source_keeps_the_prior_version_across_restart_and_filters_are_scoped() {
        let g = configured();
        let mut store = Store::default();
        let mut a = Agent {
            name: "Publisher".into(),
            instructions: "Compare".into(),
            tools: vec!["read_sources".into()],
            ..Default::default()
        };
        a.policy.sources = vec![FEED.into()];
        a.policy.terms = vec!["boat,rail".into(), "north".into()];
        a.policy.check_sources = true;
        a.validate(&store).unwrap();
        let id = a.id.clone();
        store.agents.push(a.clone().into());
        let mut first = run_with(&g, &saved(), || Ok(()), |_| Ok(feed("Rail"))).unwrap();
        assert_eq!(first["sources"][0]["status"], "Baseline");
        assert_eq!(first["sources"][0]["records"], 1);
        assert!(feedback(&first).get("checkpoints").is_none());
        persist(&mut store.ext, &id, &mut first);
        let store: Store = serde_json::from_str(&serde_json::to_string(&store).unwrap()).unwrap();
        let c = Chat {
            agent: id.clone(),
            ..Default::default()
        };
        let g = store.scoped(&c).unwrap().grants;
        assert_eq!(g.source_history.borrow().len(), 1);
        let failed = run_with(
            &g,
            &saved(),
            || Ok(()),
            |_| Ok(feed("Boat").replace("/news/item", "https://other.example.org/news/item")),
        )
        .unwrap();
        assert_eq!(failed["sources"][0]["status"], "Access failed");
        let r = run_with(&g, &saved(), || Ok(()), |_| Ok(feed("Boat"))).unwrap();
        assert_eq!(r["sources"][0]["changes"][0]["kind"], "Changed");
        let r = run_with(&g, &saved(), || Ok(()), |_| Ok(feed("Boat"))).unwrap();
        assert_eq!(r["sources"][0]["status"], "No relevant change");
        let mut store = store;
        a.id = "another".into();
        store.agents.push(a.into());
        assert!(
            store
                .scoped(&Chat {
                    agent: "another".into(),
                    ..Default::default()
                })
                .unwrap()
                .grants
                .source_history
                .borrow()
                .is_empty()
        );
        let r = run_with(
            &g,
            &saved(),
            || Ok(()),
            |url| {
                if url.ends_with("feed") {
                    Ok(feed("Plane"))
                } else {
                    Ok("<html>north, air</html>".into())
                }
            },
        )
        .unwrap();
        assert_eq!(r["sources"][0]["status"], "No relevant change");
    }
    #[test]
    fn registry_pages_and_sitemap_boundaries() {
        let source = parse(
            &["https://clinicaltrials.gov/api/v2/studies?query.term=example".into()],
            &[],
        )
        .unwrap()
        .pop()
        .unwrap();
        let mut n = 0;
        let rows=trials(&source,&mut |url|{
 n+=1;
 if n==2{assert!(url.contains("pageToken=more") && url.contains("query.term=example"))}
 Ok(json!({"nextPageToken":(n==1).then_some("more"),"studies":[{"protocolSection":{"identificationModule":{"nctId":format!("NCT0000000{n}"),"briefTitle":"Record"},"statusModule":{"overallStatus":"ACTIVE"}}}]}).to_string())
 }).unwrap();
        assert_eq!(rows.len(), 2);
        assert!(
            trials(&source, &mut |_| Ok(
                json!({"studies":[],"nextPageToken":"x"}).to_string()
            ))
            .is_err()
        );
        let source = &configured().configured_sources[0];
        let rows=publication(source,"<urlset xmlns=\"http://www.sitemaps.org/schemas/sitemap/0.9\"><url><loc>https://example.org/articles/first-item</loc></url></urlset>").unwrap().0;
        assert_eq!(rows[0].title, "first item");
    }
}
