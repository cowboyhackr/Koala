use super::*;
use std::time::Duration;
pub(super) type Response = (u16, String, String, String);
const USER_AGENT: &str = "KoalaWebcrawler";
const LIMIT: usize = 5;

pub fn run(g: &Grants, action: &Value, mut check: impl FnMut() -> Result<()>) -> Result<Value> {
    let mut clock = LOCK
        .try_lock()
        .map_err(|_| "Another research crawl is running.")?;
    let mut cancelled: Option<String> = None;
    let mut validate = || {
        if let Some(e) = &cancelled {
            return Err(e.clone());
        }
        check().inspect_err(|e| cancelled = Some(e.clone()))
    };
    let result = read(g, action, |url, delay| {
        let (status, (body, location, mime)) = clock.get(url, delay, &mut validate, || {
            services::crawl_request(url, false)
                .map(|(status, body, loc, mime)| (status, (body, loc, mime)))
        })?;
        Ok((status, body, location, mime))
    });
    cancelled.map_or(result, Err)
}

pub(super) fn follow(
    start: &Url,
    product: &str,
    blocked: &HashSet<String>,
    rules: Option<&str>,
    get: &mut impl FnMut(&str, Duration) -> Result<Response>,
) -> Result<(Url, u16, String, String)> {
    let mut url = start.clone();
    for _ in 0..=5 {
        if blocked.contains(&access_key(url.as_str())) {
            return Err("Previously blocked.".into());
        }
        let delay = match rules {
            Some(body) => robots(body, &url, product)?,
            None => Duration::ZERO,
        };
        let (status, body, location, mime) = get(url.as_str(), delay)?;
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok((url, status, body, mime));
        }
        if location.is_empty() || location.len() > 4096 {
            return Err("Missing or invalid redirect.".into());
        }
        let mut next = services::public_url(&location)?;
        if next.origin() != start.origin() {
            return Err("Redirect leaves the starting site.".into());
        }
        next.set_fragment(None);
        url = next;
    }
    Err("Too many redirects.".into())
}

fn read(
    g: &Grants,
    action: &Value,
    mut get: impl FnMut(&str, Duration) -> Result<Response>,
) -> Result<Value> {
    if action
        .as_object()
        .is_none_or(|a| a.keys().any(|k| !matches!(k.as_str(), "tool" | "url")))
    {
        return Err("Supply one URL.".into());
    }
    let mut start = services::public_url(text(action, "url", 4096)?)?;
    start.set_fragment(None);
    if !approved(g, start.as_str()) {
        return Err("Source URL not authorized.".into());
    }
    let blocked =
        |url: &str| json!({"url":url,"error":"Previously blocked.","blocked":true,"cached":true});
    if g.index
        .borrow()
        .blocked
        .contains(&access_key(start.as_str()))
    {
        return Ok(
            json!({"pages":[],"failures":[blocked(start.as_str())],"pageLimitReached":false}),
        );
    }
    let robots_url = start.join("/robots.txt").map_err(|_| "Invalid site.")?;
    let (_, status, body, _) = follow(
        &robots_url,
        USER_AGENT,
        &g.index.borrow().blocked,
        None,
        &mut get,
    )?;
    let policy = match status {
        401 | 403 => {
            g.index
                .borrow_mut()
                .blocked
                .insert(access_key(start.as_str()));
            return Ok(
                json!({"pages":[],"failures":[{"url":start.as_str(),"error":format!("robots.txt returned HTTP {status}."),"blocked":true,"checked":now()}],"pageLimitReached":false}),
            );
        }
        404 | 410 => String::new(),
        200 if !body.trim_start().starts_with('<') => body,
        _ => return Err("Cannot verify site rules.".into()),
    };
    let mut queue = VecDeque::from([start.to_string()]);
    let mut seen = HashSet::from([start.to_string()]);
    let mut finished = HashSet::new();
    let mut pages = Vec::new();
    let mut failures = Vec::new();
    let mut limited = false;
    let mut queued = 1;
    while let Some(address) = queue.pop_front() {
        if finished.contains(&address) {
            continue;
        }
        if g.index.borrow().blocked.contains(&access_key(&address)) {
            failures.push(blocked(&address));
            continue;
        }
        let url = services::public_url(&address)?;
        if url.origin() != start.origin() {
            return Err("Link leaves the starting site.".into());
        }
        let result = follow(
            &url,
            USER_AGENT,
            &g.index.borrow().blocked,
            Some(&policy),
            &mut get,
        )
        .and_then(|(url, status, body, mime)| {
            if status != 200 {
                return Err(format!("Source HTTP {status}."));
            }
            if !matches!(
                mime.as_str(),
                "text/html" | "text/plain" | "application/xhtml+xml"
            ) {
                return Err("Expected HTML or plain text.".into());
            }
            let research_page::Page {
                url,
                text,
                links,
                title,
                ..
            } = research_page::read(url, &mime, &body, false)?;
            Ok((url, text, links, title))
        });
        match result {
            Ok((url, body, links, title)) => {
                if !finished.insert(url.to_string()) {
                    continue;
                }
                seen.insert(url.to_string());
                for link in links {
                    if seen.insert(link.clone()) {
                        if queued >= LIMIT {
                            limited = true;
                            break;
                        }
                        queue.push_back(link);
                        queued += 1;
                    }
                }
                let mut page = json!({"url":url.as_str(),"title":title,"excerpt":segment(&body,0,1600),"checked":now(),"text":body});
                page["versionId"] = json!(version_id(&page));
                g.sources.borrow_mut().push(page.clone());
                pages.push(page);
            }
            Err(e) => {
                if matches!(
                    e.as_str(),
                    "Stopped." | "Time limit reached." | "Window closed."
                ) {
                    return Err(e);
                }
                let denied = access_denied(&e);
                if denied {
                    g.index.borrow_mut().blocked.insert(access_key(&address));
                }
                failures.push(json!({"url":address,"error":e,"blocked":denied,"checked":now()}));
                if matches!(e.as_str(), "Source HTTP 429." | "Source HTTP 503.")
                    || e.contains("timed out")
                {
                    break;
                }
            }
        }
    }
    Ok(json!({"pages":pages,"failures":failures,"pageLimitReached":limited}))
}

pub fn feedback(result: &mut Value) {
    for page in result["pages"].as_array_mut().into_iter().flatten() {
        if let Some(object) = page.as_object_mut() {
            object.remove("text");
        }
    }
}

#[derive(Default)]
pub struct Report {
    lines: Vec<String>,
    seen: HashSet<String>,
    failed: bool,
}
fn escape(v: &Value) -> String {
    let mut s = String::new();
    for c in v.as_str().unwrap_or_default().chars() {
        if "\\\x60*_[]<>".contains(c) {
            s.push('\\')
        }
        s.push(if c.is_control() { ' ' } else { c });
    }
    s
}
impl Report {
    pub fn observe(&mut self, a: &Value, r: &Value) {
        for page in r["pages"].as_array().into_iter().flatten() {
            if self.seen.insert(escape(&page["url"])) {
                let title = escape(&page["title"]);
                let prefix = if title.is_empty() {
                    String::new()
                } else {
                    format!("{title} — ")
                };
                self.lines
                    .push(format!("- Read · {prefix}{}", escape(&page["url"])));
            }
        }
        for failure in r["failures"].as_array().into_iter().flatten() {
            self.failed = true;
            let status = if failure["cached"] == true {
                "Blocked (saved)"
            } else {
                "Failed"
            };
            self.lines.push(format!(
                "- {status} · {} — {}",
                escape(&failure["url"]),
                escape(&failure["error"])
            ));
        }
        if r["pageLimitReached"] == true {
            self.lines.push(format!(
                "- Page limit reached for {}. Some links were not checked.",
                escape(&a["url"])
            ));
        }
    }
    pub fn append(&self, text: &str) -> Option<String> {
        if self.lines.is_empty() {
            return None;
        }
        let tail = if self.failed {
            ""
        } else {
            "\nNo crawl failures."
        };
        Some(format!(
            "{text}\n\n### Crawl results\n\n{}{tail}",
            self.lines.join("\n")
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn response(body: &str) -> Response {
        (200, body.into(), String::new(), "text/html".into())
    }
    #[test]
    fn denied_rules_survive_restart_for_both_crawlers_and_only_the_authorized_owner() {
        let a = "https://old.reddit.com/r/example/comments/a12/sample/";
        let b = "https://www.reddit.com/r/example/comments/A12/sample.json#reply";
        let c = "https://reddit.com/r/example/comments/a13/sample/";
        let mut g = Grants::default();
        g.policy.sources.push(a.into());
        let action = json!({"tool":"webcrawler","url":a});
        let result = read(&g, &action, |url, _| {
            assert!(url.ends_with("/robots.txt"));
            Ok((403, String::new(), String::new(), String::new()))
        })
        .unwrap();
        assert_eq!(result["failures"][0]["blocked"], true);
        let chat = Chat {
            agent: "a".into(),
            events: vec![json!({"action":action,"result":result})],
            ..Default::default()
        };
        for owner in ["a", "b"] {
            let mut next = Grants::default();
            restore(
                std::slice::from_ref(&chat),
                &Chat {
                    agent: owner.into(),
                    ..Default::default()
                },
                &mut next,
            );
            let open = json!({"tool":"webcrawler","url":b});
            assert!(read(&next, &open, |_, _| panic!("not granted")).is_err());
            next.policy.sources.extend([b.into(), c.into()]);
            let mut calls = 0;
            let check = read(&next, &open, |url, _| {
                calls += 1;
                if url.ends_with("robots.txt") {
                    Ok((404, String::new(), String::new(), String::new()))
                } else {
                    Ok(response("Allowed"))
                }
            })
            .unwrap();
            assert_eq!(calls, if owner == "a" { 0 } else { 2 });
            if owner == "a" {
                assert_eq!(check["failures"][0]["cached"], true);
                let skipped = crawl(&next, &json!({"urls":[b],"refresh":true}), &mut |_, _| {
                    panic!("denied alias")
                })
                .unwrap();
                assert_eq!(skipped["failures"][0]["blocked"], true);
            }
            assert!(!next.index.borrow().blocked.contains(&access_key(c)));
        }
        for temporary in [
            "Source HTTP 503.",
            "Source HTTP 429.",
            "Source request timed out.",
        ] {
            assert!(!access_denied(temporary));
        }
    }
    #[test]
    fn simple_crawl_stays_on_one_site_and_reports_failures() {
        let g = Grants::default();
        let url = "https://example.org/";
        let a = json!({"tool":"webcrawler","url":url});
        assert!(read(&g, &a, |_, _| panic!()).is_err());
        g.discovered.borrow_mut().push(url.into());
        let mut visited = vec![];
        let mut result=read(&g,&a,|url,_|{
            visited.push(url.to_owned());
            Ok(match url {
                "https://example.org/robots.txt"=>response("User-agent: KoalaWebcrawler\nDisallow: /private"),
                "https://example.org/"=>response(r#"<title>A &amp; B</title><p>Public text</p>
                    <a href="https://other.example/">external</a><a href="/skip" rel="nofollow">ignored</a>
                    <a href="/story">story</a><a href="/story#link">duplicate</a>
                    <a href="/private">hidden</a><a href="/moved">redirect</a>
                    <a href="/last">last</a><a href="/six">limit</a>"#),
                "https://example.org/story"=>response("Read this article"),
                "https://example.org/moved"=>(302,String::new(),"https://other.example/".into(),String::new()),
                "https://example.org/last"=>response("More"),
                _=>panic!("unexpected page {url}"),
            })
        }).unwrap();
        assert_eq!(visited.len(), 5);
        assert_eq!(result["pages"][0]["title"], "A & B");
        assert_eq!(result["pages"].as_array().unwrap().len(), 3);
        assert_eq!(result["failures"].as_array().unwrap().len(), 2);
        assert_eq!(result["pageLimitReached"], true);
        assert!(g.index.borrow().pending.is_empty());
        let mut report = Report::default();
        report.observe(&a, &result);
        let answer = report.append("Summary").unwrap();
        assert!(
            answer.contains("A & B")
                && answer.contains("Blocked by robots.txt.")
                && answer.contains("Page limit reached")
        );
        feedback(&mut result);
        assert!(result["pages"][0].get("text").is_none());
        assert!(g.sources.borrow()[0]["text"].is_string());
        assert_eq!(result["pages"][1]["excerpt"], "Read this article");
    }
}
