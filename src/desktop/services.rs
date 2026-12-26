use crate::{capabilities::*, store::*};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::ToSocketAddrs,
    path::Path,
    process::{Command, Stdio},
    time::{Duration, Instant},
};
use url::Url;

pub fn public_url(value: &str) -> Result<Url> {
    let url = Url::parse(value).map_err(|_| "Enter a valid HTTPS URL.")?;
    if url.scheme() != "https"
        || url.host_str().is_none()
        || url.port().is_some()
        || !url.username().is_empty()
        || url.password().is_some()
        || !matches!(url.host(), Some(url::Host::Domain(_)))
    {
        return Err("Use a public HTTPS domain with no credentials or custom port.".into());
    }
    Ok(url)
}
fn provider_request(value: &str) -> Result<String> {
    use std::sync::{LazyLock, Mutex};
    static NEXT: LazyLock<Mutex<std::collections::HashMap<String, Instant>>> =
        LazyLock::new(Default::default);
    let url = public_url(value)?;
    let host = url.host_str().ok_or("Invalid search address.")?;
    let interval = match host {
        "www.loc.gov" => 3500,
        "api.openarchieven.nl" => 350,
        "www.wikidata.org" | "nara-1950-census.s3.amazonaws.com" => 1200,
        _ => return search_document(value, 3_000_000),
    };
    loop {
        let mut limits = NEXT.lock().map_err(|_| "Provider timing unavailable.")?;
        let now = Instant::now();
        let delay = limits
            .get(host)
            .map_or(Duration::ZERO, |t| t.saturating_duration_since(now));
        if delay > Duration::from_secs(5) {
            return Err("Search provider temporarily unavailable.".into());
        }
        if delay.is_zero() {
            limits.insert(host.to_owned(), now + Duration::from_millis(interval));
            break;
        }
        drop(limits);
        std::thread::sleep(crate::tool_settings::remaining(
            delay.max(Duration::from_millis(1)),
        )?);
        crate::tool_settings::remaining(Duration::MAX)?;
    }
    let limit = if host == "nara-1950-census.s3.amazonaws.com"
        && url.path().starts_with("/metadata/html/")
    {
        64_000_000
    } else {
        3_000_000
    };
    let data = search_document(value, limit);
    // A short local budget must not put the provider on cooldown for other runs.
    if data.as_ref().is_err_and(|e| e.contains("timed out")) {
        return data;
    }
    if (data.is_err()
        || host == "www.loc.gov"
            && data
                .as_ref()
                .is_ok_and(|text| !text.trim_start().starts_with('{')))
        && let Ok(mut limits) = NEXT.lock()
    {
        limits.insert(
            host.into(),
            Instant::now() + Duration::from_secs(if host == "www.loc.gov" { 3600 } else { 60 }),
        );
    }
    data
}
fn search_document(value: &str, limit: usize) -> Result<String> {
    let (status, bytes) = download_status(value, limit, "Koala/1.0")?;
    search_response(status, &bytes)
}
pub(crate) fn search_response(status: u16, bytes: &[u8]) -> Result<String> {
    match status {
        200 => Ok(String::from_utf8_lossy(bytes).into_owned()),
        429 => Err("HTTP 429. Too many requests.".into()),
        _ => Err(format!(
            "HTTP {status}. Search provider returned no usable document."
        )),
    }
}
pub fn download(value: &str, limit: usize) -> Result<Vec<u8>> {
    let (status, data) = download_status(value, limit, "Koala/1.0")?;
    if status == 429 {
        return Err("HTTP 429. Too many requests.".into());
    }
    if status != 200 {
        return Err("The site did not return a document. Check the source URL.".into());
    }
    Ok(data)
}
pub fn download_status(value: &str, limit: usize, agent: &str) -> Result<(u16, Vec<u8>)> {
    download_timeout(value, limit, agent, 15)
}
pub fn download_timeout(
    value: &str,
    limit: usize,
    agent: &str,
    seconds: u64,
) -> Result<(u16, Vec<u8>)> {
    let (status, bytes, _, _) = request(value, limit, agent, seconds, false)?;
    Ok((status, bytes))
}
// Resolve one hop at a time. Automatic redirect following would skip our
// per-address permission checks and the pinned public address on each request.
pub(crate) fn follow_public(
    g: &Grants,
    current: &mut Url,
    mut get: impl FnMut(&Url) -> Result<(u16, Vec<u8>, String)>,
) -> Result<(u16, Vec<u8>)> {
    current.set_fragment(None);
    let mut seen = std::collections::HashSet::new();
    for _ in 0..5 {
        if crate::crawler::site_blocked(g, current.as_str()) {
            return Err("Previously blocked.".into());
        }
        if !seen.insert(current.clone()) {
            return Err("Repeated source redirect.".into());
        }
        let (status, body, location) = get(current)?;
        if !matches!(status, 301 | 302 | 303 | 307 | 308) {
            return Ok((status, body));
        }
        if location.trim().is_empty()
            || location.len() > 4096
            || location.chars().any(char::is_control)
        {
            return Err("Missing or invalid redirect.".into());
        }
        *current = crate::browser::public(current, &location)?;
    }
    Err("Too many redirects.".into())
}
pub(crate) fn load_public(
    g: &Grants,
    current: &mut Url,
    limit: usize,
    mut check: impl FnMut() -> Result<()>,
) -> Result<String> {
    let mut mime = String::new();
    let (status, bytes) = follow_public(g, current, |url| {
        check()?;
        let (status, bytes, location, format) =
            request(url.as_str(), limit, "Koala/1.0", 15, true)?;
        check()?;
        mime = format;
        Ok((status, bytes, location))
    })?;
    match status {
        200 => {}
        401 | 403 => return Err("This site requires manual access. No source was captured.".into()),
        429 => return Err("HTTP 429. Too many requests.".into()),
        _ => return Err(format!("Website returned HTTP {status}.")),
    }
    source_html(&bytes, &mime)
}
fn source_html(bytes: &[u8], mime: &str) -> Result<String> {
    let input = std::str::from_utf8(bytes).map_err(|_| "Choose UTF-8 HTML.")?;
    if input.contains('\0') {
        return Err("Choose HTML or plain text.".into());
    }
    match mime {
        "" | "text/html" | "application/xhtml+xml" => Ok(input.to_owned()),
        "application/json"
        | "text/plain"
        | "application/xml"
        | "text/xml"
        | "application/rss+xml"
        | "application/atom+xml" => {
            // Literal documents cannot supply live links or control references.
            Ok(format!(
                "<pre>{}</pre>",
                input
                    .replace('&', "&amp;")
                    .replace('<', "&lt;")
                    .replace('>', "&gt;")
            ))
        }
        _ => Err("Choose HTML or plain text. Use Document Reader for other formats.".into()),
    }
}
pub fn publication_request(value: &str) -> Result<(u16, Vec<u8>, String)> {
    let (status, bytes, location, _) =
        request(value, 8 * 1024 * 1024, "Koala-Research/1.0", 15, true)?;
    // Only successful responses are parsed. A redirect or HTTP error
    // can have a binary body and still consumes the transfer budget.
    Ok((status, bytes, location))
}
pub fn crawl_request(value: &str, extended: bool) -> Result<(u16, String, String, String)> {
    let (status, bytes, location, mime) = if extended {
        request(value, 2 * 1024 * 1024, "KoalaHyperCrawler/1.0", 15, true)?
    } else {
        request(value, 1024 * 1024, "KoalaWebcrawler/1.0", 15, true)?
    };
    if status == 200 && bytes.contains(&0) {
        return Err("Expected HTML or plain text.".into());
    }
    Ok((
        status,
        String::from_utf8_lossy(&bytes).into_owned(),
        location,
        mime,
    ))
}
pub(crate) fn request(
    value: &str,
    limit: usize,
    agent: &str,
    seconds: u64,
    metadata: bool,
) -> Result<(u16, Vec<u8>, String, String)> {
    let url = public_url(value)?;
    let host = url.host_str().unwrap();
    let cap = Duration::from_secs(seconds);
    crate::tool_settings::remaining(cap)?;
    let addr = (host, 443)
        .to_socket_addrs()
        .map_err(|_| "Cannot resolve the source.")?
        .find_map(|s| {
            let std::net::IpAddr::V4(ip) = s.ip() else {
                return None;
            };
            let [a, b, _, _] = ip.octets();
            (!ip.is_loopback()
                && !ip.is_link_local()
                && !ip.is_private()
                && !ip.is_documentation()
                && a != 0
                && a < 224
                && !(a == 100 && (64..128).contains(&b))
                && !(a == 198 && (b == 18 || b == 19))
                && !(a == 192 && b == 0))
                .then_some(ip)
        })
        .ok_or("No public source address.")?;
    // Pin the checked address. No proxy, redirects, user configuration or cookies.
    let result = Command::new(if cfg!(unix) {
        "/usr/bin/curl"
    } else {
        "curl.exe"
    })
    .args([
        "-q",
        "--user-agent",
        agent,
        "--silent",
        "--max-time",
        &format!("{:.3}", crate::tool_settings::remaining(cap)?.as_secs_f64()),
        "--proto",
        "=https",
        "--noproxy",
        "*",
        "--resolve",
        &format!("{host}:443:{addr}"),
        "--max-filesize",
        &limit.to_string(),
        "--write-out",
        if metadata {
            "\n%{http_code}\t%{redirect_url}\t%{content_type}"
        } else {
            "%{http_code}"
        },
        "--globoff",
        "--url",
        url.as_str(),
    ])
    .output()
    .map_err(|_| "Cannot start the HTTPS reader.")?;
    if result.status.code() == Some(28) {
        return Err("Source request timed out.".into());
    }
    if !result.status.success() || result.stdout.len() > limit + if metadata { 8192 } else { 3 } {
        return Err("Could not read the original HTTPS source.".into());
    }
    let mut bytes = result.stdout;
    if metadata {
        let end = bytes
            .iter()
            .rposition(|c| *c == b'\n')
            .filter(|n| *n <= limit)
            .ok_or("Missing response metadata.")?;
        let mut parts = std::str::from_utf8(&bytes[end + 1..])
            .map_err(|_| "Invalid response metadata.")?
            .split('\t');
        let status = parts
            .next()
            .and_then(|s| s.parse::<u16>().ok())
            .ok_or("Missing response code.")?;
        let location = parts
            .next()
            .ok_or("Missing redirect information.")?
            .to_owned();
        let mime = parts
            .next()
            .ok_or("Missing content type.")?
            .split(';')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_lowercase();
        if parts.next().is_some() {
            return Err("Invalid response metadata.".into());
        }
        bytes.truncate(end);
        return Ok((status, bytes, location, mime));
    }
    let end = bytes.len().checked_sub(3).ok_or("Missing response code.")?;
    let status = std::str::from_utf8(&bytes[end..])
        .ok()
        .and_then(|s| s.parse::<u16>().ok())
        .ok_or("Invalid response code.")?;
    bytes.truncate(end);
    Ok((status, bytes, String::new(), String::new()))
}
pub(crate) fn result_url(base: &Url, href: &str, search: bool) -> Option<Url> {
    let mut url = base.join(href).ok()?;
    if search
        && matches!(
            url.host_str(),
            Some("duckduckgo.com" | "html.duckduckgo.com" | "www.duckduckgo.com")
        )
        && url.path() == "/l/"
    {
        url = url
            .query_pairs()
            .find(|(k, _)| k == "uddg")
            .and_then(|(_, v)| Url::parse(&v).ok())?;
    }
    if search && url.host_str() == base.host_str() && url.path() == "/url" {
        url = url
            .query_pairs()
            .find(|(k, _)| k == "q" || k == "url")
            .and_then(|(_, v)| Url::parse(&v).ok())?;
    }
    if search
        && url.host_str().is_some_and(|h| {
            h == "google.com"
                || h.ends_with(".google.com")
                || matches!(h, "duckduckgo.com" | "search.brave.com")
                || h.ends_with(".duckduckgo.com")
        })
    {
        return None;
    }
    url.set_fragment(None);

    (url.as_str().len() <= 4096 && public_url(url.as_str()).is_ok()).then_some(url)
}
pub fn links(base: &Url, html: &str, search: bool, limit: usize) -> (String, Vec<Value>) {
    let (blocks, items) = crate::document::parse(html);
    if search {
        let text = blocks
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(64000)
            .collect();
        return (text, crate::result_cards::extract(base, html, limit));
    }
    parsed_links(base, blocks, items, false, limit)
}
pub(crate) fn parsed_links(
    base: &Url,
    blocks: Vec<(String, String)>,
    items: Vec<(String, String)>,
    search: bool,
    limit: usize,
) -> (String, Vec<Value>) {
    let mut urls = std::collections::HashSet::new();
    let mut out = vec![];
    for (href, title) in items {
        let Some(url) = result_url(base, &href, search) else {
            continue;
        };
        if !urls.insert(url.to_string()) {
            continue;
        }
        out.push(json!({"title":title,"url":url.as_str()}));
        if out.len() >= limit {
            break;
        }
    }
    (
        blocks
            .into_iter()
            .map(|(_, text)| text)
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(64000)
            .collect(),
        out,
    )
}
#[cfg(test)]
pub fn script(def: &Definition, input: &str) -> Result<Value> {
    script_checked(def, input, || Ok(()))
}
fn script_checked(
    def: &Definition,
    input: &str,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    if !def.enabled || def.archived || input.len() > 65536 {
        return Err("Invalid or disabled tool.".into());
    }
    def.validate_launch()?;
    let mut cmd = if !def.python.is_empty() {
        #[cfg(windows)]
        let mut c = Command::new(crate::python_tools::interpreter()?);
        #[cfg(unix)]
        let mut c = Command::new("/usr/bin/python3");
        c.args(["-I", "-c", &def.python]);
        c
    } else {
        if !Path::new(&def.command).is_absolute() {
            return Err("Choose an absolute executable path.".into());
        }
        let mut c = Command::new(&def.command);
        c.args(&def.arguments);
        c
    };
    // The model only controls standard input. Never interpolate input in a command.
    let dir = def.working_directory();
    check()?;
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut cmd, 0);
    cmd.env_clear();
    #[cfg(unix)]
    cmd.env("PATH", "/usr/bin:/bin:/usr/local/bin:/opt/homebrew/bin");
    #[cfg(windows)]
    {
        let root = std::env::var_os("SystemRoot").ok_or("Missing Windows directory.")?;
        cmd.env("SystemRoot", &root).env("PATH", Path::new(&root).join("System32"));
    }
    let mut child = cmd
        .current_dir(dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start the configured tool.")?;
    let mut writer = child.stdin.take().unwrap();
    let data = input.to_owned();
    std::thread::spawn(move || {
        let _ = writer.write_all(data.as_bytes());
    });
    let output = |pipe: Box<dyn Read + Send>| {
        std::thread::spawn(move || {
            let mut bytes = vec![];
            pipe.take(65537).read_to_end(&mut bytes).map(|_| bytes)
        })
    };
    let out = output(Box::new(child.stdout.take().unwrap()));
    let err = output(Box::new(child.stderr.take().unwrap()));
    let deadline = Instant::now() + Duration::from_secs(def.seconds.clamp(1, 300));
    let status = loop {
        if let Err(reason) = check() {
            break Err(reason);
        }
        if Instant::now() >= deadline {
            break Err("Tool time limit reached.".to_string());
        }
        match child.try_wait() {
            Ok(Some(status)) => break Ok(status),
            Err(_) => break Err("Tool wait failed.".into()),
            Ok(None) => std::thread::sleep(Duration::from_millis(20)),
        }
    };
    // A script may leave the pipes open in a child process even after the
    // parent exits. Revoke its process group before collecting output.
    #[cfg(unix)]
    crate::checks::stop_group(child.id());
    if status.is_err() {
        let _ = child.kill();
    }
    let _ = child.wait();
    let status = status?;
    while !out.is_finished() || !err.is_finished() {
        check()?;
        if Instant::now() >= deadline {
            return Err("Tool output did not close.".into());
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    let collect = |reader: std::thread::JoinHandle<std::io::Result<Vec<u8>>>| {
        reader
            .join()
            .ok()
            .and_then(|b| b.ok())
            .ok_or("Cannot read tool output.")
    };
    let stdout = collect(out)?;
    let stderr = collect(err)?;
    check()?;
    if stdout.len() + stderr.len() > 65536 {
        return Err("Tool output exceeds 64 KiB.".into());
    }
    Ok(
        json!({"status":status.code(),"output":String::from_utf8_lossy(&stdout),"error":String::from_utf8_lossy(&stderr)}),
    )
}
#[cfg(test)]
pub fn extra(scope: &Scope, connections: &[Connection], action: &Value) -> Result<Value> {
    extra_checked(scope, connections, action, || Ok(()))
}
pub fn extra_checked(
    scope: &Scope,
    connections: &[Connection],
    action: &Value,
    check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let key = action["tool"].as_str().ok_or("Missing tool.")?;
    if !scope.tools.iter().any(|k| k == key) {
        return Err("Tool not granted.".into());
    }
    let str_arg = |k: &str| action[k].as_str().ok_or("Missing tool input.");
    let g = &scope.grants;
    match key {
        "document" if action["action"] == "screen" => crate::reader::screen(scope, action),
        "census_reader"
            if action["action"] == "districts"
                || ["state", "place", "district", "sheet"]
                    .iter()
                    .any(|k| action.get(*k).is_some()) =>
        {
            crate::reader::census::run(scope, action, provider_request, check)
        }
        "document" | "census_reader" => {
            if action.get("action").is_some_and(|value| value != "read") {
                return Err("Unknown document action.".into());
            }
            crate::reader::read(g, connections, &scope.connections, action)
        }
        "context_record" => crate::contexts::propose(g, action),
        "calculate" => {
            let expression = str_arg("expression")?;
            if expression.len() > 256 {
                return Err("Expression is too long.".into());
            }
            let n = meval::eval_str(expression).map_err(|_| "Invalid expression.")?;
            if !n.is_finite() {
                return Err("Result is not finite.".into());
            }
            Ok(json!({"result":n}))
        }
        "search_engine" => crate::search::lookup(g, action, provider_request),
        "search" => crate::google::search(
            g,
            action,
            scope.tools.iter().any(|t| t == "research_browser"),
        ),
        "research_browser" => crate::browser::run_checked(scope, action, check),
        "open_page" => open_page(scope, str_arg("url")?, |url| {
            load_public(g, url, 3_000_000, check)
        }),
        "family" | "save_finding" => crate::research::record(g, action),
        "research" => {
            let q = str_arg("query")?.to_lowercase();
            Ok(
                json!({"records":g.sources.borrow().iter().rev().filter(|s|s.to_string().to_lowercase().contains(&q)).take(5).map(|s|json!({"result":s})).collect::<Vec<_>>()}),
            )
        }
        "read_mail" | "search_mail" => {
            let a = g
                .mail
                .iter()
                .find(|a| a.id == action["account"])
                .ok_or("Account not granted.")?;
            let mut check = check;
            let mut cursor = crate::mail::Cursor::for_model(g, a);
            let mut record =
                crate::mail::model_access(g, a, action, |account, op, input, offset, folder| {
                    check()?;
                    crate::mail::access_window(
                        account,
                        op,
                        input,
                        offset,
                        folder,
                        g.mail_progress.windows.get(&account.id),
                        &mut cursor,
                    )
                })?;
            cursor.save_model(g, a, key);
            if let Some(fields) = record.as_object_mut() {
                fields.insert(
                    "mailboxFolder".into(),
                    json!(if g.policy.mailbox.is_empty() {
                        "INBOX"
                    } else {
                        g.policy.mailbox.as_str()
                    }),
                );
            }
            Ok(record)
        }
        _ => {
            let def = g
                .commands
                .iter()
                .find(|d| d.id == key)
                .ok_or("Unknown tool.")?;
            if action
                .as_object()
                .is_none_or(|m| m.keys().any(|k| !matches!(k.as_str(), "input" | "tool")))
            {
                return Err("Unexpected command argument.".into());
            }
            if def.template == crate::python_tools::MARKDOWN {
                crate::python_tools::check_download(scope, def, str_arg("input")?)?;
            }
            let mut result = script_checked(
                def,
                &crate::fabrication::stdin(&def.input_type, action.get("input"))?,
                check,
            )?;
            if def.template == crate::python_tools::MARKDOWN {
                result["template"] = json!(def.template);
                result["revision"] = json!(def.revision());
                if result["status"] == 0 {
                    match def.verified_markdown(&result) {
                        Ok(path) => result["savedFile"] = json!(path),
                        Err(reason) => result["error"] = json!(reason),
                    }
                }
            }
            Ok(result)
        }
    }
}

fn computer(
    action: &Value,
    confirmations: &mut Vec<Value>,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    if cfg!(any(not(target_os = "macos"), test, feature = "snapshots")) {
        return Err("Computer Use requires the signed application.".into());
    }
    static PROMPT: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = PROMPT.try_lock().map_err(|_| "Computer Use is busy.")?;
    let helper = std::env::current_exe()
        .map_err(|_| "Cannot locate application.")?
        .with_file_name("KoalaComputerUse");
    check()?;
    let mut child = Command::new(helper)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|_| "Cannot start Computer Use.")?;
    if !child
        .stdin
        .take()
        .is_some_and(|mut pipe| pipe.write_all(action.to_string().as_bytes()).is_ok())
    {
        let _ = child.kill();
        let _ = child.wait();
        return Err("Cannot send action.".into());
    }
    computer_result(
        child,
        action["app"].as_str().unwrap_or_default(),
        confirmations,
        check,
    )
}

// Only the signed helper produces these status lines. Never parse UI text or
// diagnostic output as approval. The remaining bytes are the inspection JSON.
fn confirmation_lines<'a>(mut bytes: &'a [u8], app: &str, log: &mut Vec<Value>) -> &'a [u8] {
    for first in [true, false] {
        let Some(n) = bytes.iter().position(|b| *b == b'\n') else {
            break;
        };
        let Some((status, stamp)) = std::str::from_utf8(&bytes[..n])
            .ok()
            .and_then(|s| s.split_once(' '))
        else {
            break;
        };
        if (first && status != "requested") || (!first && !matches!(status, "approved" | "denied"))
        {
            break;
        }
        let Ok(at) = stamp.parse::<u64>() else { break };
        log.push(json!({"app":app,"status":status,"at":at}));
        bytes = &bytes[n + 1..];
    }
    if log.last().is_some_and(|e| e["status"] == "requested") {
        log.push(json!({"app":app,"status":"cancelled","at":std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap_or_default().as_millis()}));
    }
    bytes
}

fn computer_result(
    mut child: std::process::Child,
    app: &str,
    confirmations: &mut Vec<Value>,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    fn drain(stream: impl Read + Send + 'static) -> impl FnOnce() -> Result<Vec<u8>> {
        let reader = std::thread::spawn(move || {
            let mut data = Vec::new();
            stream.take(2_000_001).read_to_end(&mut data).map(|_| data)
        });
        move || {
            reader
                .join()
                .map_err(|_| "Computer Use stopped.")?
                .map_err(|_| "Cannot read Computer Use response.".into())
        }
    }
    let stdout = drain(child.stdout.take().ok_or("Missing output.")?);
    let stderr = drain(child.stderr.take().ok_or("Missing errors.")?);
    loop {
        if let Some(status) = child.try_wait().map_err(|_| "Computer Use stopped.")? {
            let output = stdout()?;
            let response = confirmation_lines(&output, app, confirmations);
            if confirmations
                .last()
                .is_some_and(|e| e["status"] == "denied")
            {
                return Err(DENIED.into());
            }
            if !status.success() {
                let errors = stderr()?;
                if errors.ends_with(DENIED.as_bytes()) {
                    return Err(DENIED.into());
                }
                return Err(String::from_utf8_lossy(&errors).chars().take(500).collect());
            }
            if !confirmations
                .last()
                .is_some_and(|e| e["status"] == "approved")
            {
                return Err("Missing Computer Use approval.".into());
            }
            return serde_json::from_slice(response)
                .map_err(|_| "Invalid Computer Use response.".into());
        }
        if let Err(error) = check() {
            let _ = child.kill();
            let _ = child.wait();
            if let Ok(output) = stdout() {
                confirmation_lines(&output, app, confirmations);
            }
            return Err(error);
        }
        std::thread::sleep(Duration::from_millis(25));
    }
}

pub(crate) const DENIED: &str = "Computer Use was not approved. No action ran.";

pub fn control(
    scope: &Scope,
    action: &Value,
    confirmations: &mut Vec<Value>,
    check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    #[cfg(test)]
    if let Some(fixture) = scope.grants.computer_fixture {
        return control_with(scope, action, |request| fixture(request, confirmations));
    }
    control_with(scope, action, |request| {
        computer(request, confirmations, check)
    })
}

fn control_with(
    scope: &Scope,
    action: &Value,
    perform: impl FnOnce(&Value) -> Result<Value>,
) -> Result<Value> {
    let g = &scope.grants;
    if g.computer_denied.get() || !scope.tools.iter().any(|k| k == "computer") {
        return Err("Computer Use is unavailable for this request.".into());
    }
    // Consume the previous inspection before validating the next action. Native
    // tokens never enter model output, persisted tool receipts or retry history.
    let previous = g.inspection.take();
    let kind = action["action"]
        .as_str()
        .ok_or("Missing computer action.")?;
    let allowed: &[&str] = match kind {
        "inspect" => &["app", "offset"],
        "press" => &["ref"],
        "fill" => &["ref", "value"],
        "scroll" => &["ref", "direction"],
        _ => return Err("Invalid computer action.".into()),
    };
    if action.as_object().is_none_or(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "tool" | "action") && !allowed.contains(&k.as_str()))
    }) {
        return Err("Invalid Computer Use fields.".into());
    }
    let mut request = json!({"action":kind,"owner":g.computer_owner,"model":g.computer_model});
    let app = if kind == "inspect" {
        let app = action["app"].as_str().ok_or("Enter an app identifier.")?;
        let lower = app.to_ascii_lowercase();
        if app.len() > 150
            || !app.contains('.')
            || app.split('.').any(|part| {
                part.is_empty() || !part.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
            })
            || ["io.github.koala.desktop", "com.backbone", "com.github.electron"]
                .iter()
                .any(|id| lower == *id || lower.starts_with(&format!("{id}.")))
        {
            return Err("Choose another running app.".into());
        }
        if let Some(offset) = action.get("offset") {
            request["offset"] = json!(
                offset
                    .as_u64()
                    .filter(|n| *n <= 1000)
                    .ok_or("Invalid Computer Use offset.")?
            );
        }
        app.to_owned()
    } else {
        let (app, page) = previous.ok_or("Inspect the app first.")?;
        let reference = action["ref"]
            .as_u64()
            .filter(|n| *n > 0)
            .ok_or("Use a current control reference.")?;
        let item = page["items"]
            .as_array()
            .into_iter()
            .flatten()
            .find(|i| {
                i["ref"] == reference
                    && i["token"].is_string()
                    && i["actions"]
                        .as_array()
                        .is_some_and(|a| a.iter().any(|k| k == kind))
            })
            .ok_or("Inspect this control again.")?;
        if kind == "fill" {
            let value = action["value"].as_str().ok_or("Enter a field value.")?;
            static UNSAFE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
                regex::Regex::new(r"[\p{Cc}\p{Cf}\p{Zl}\p{Zp}]").unwrap()
            });
            if value.is_empty() || value.encode_utf16().count() > 240 || UNSAFE.is_match(value) {
                return Err("Invalid field value.".into());
            }
            request["value"] = json!(value);
        }
        if kind == "scroll" {
            let direction = action["direction"]
                .as_str()
                .filter(|d| matches!(*d, "up" | "down"))
                .ok_or("Choose up or down.")?;
            request["direction"] = json!(direction);
        }
        request["token"] = item["token"].clone();
        request["approvedLabel"] = json!(format!(
            "{} · {} · {}",
            page["window"], item["role"], item["label"]
        ));
        app
    };
    request["app"] = json!(app);
    let mut page = perform(&request).inspect_err(|reason| {
        if matches!(
            reason.as_str(),
            DENIED
                | "Computer Use stopped."
                | "Stopped."
                | "Computer Use cancelled on pause."
                | "Time limit reached."
                | "Tool timed out."
        ) {
            g.computer_denied.set(true);
        }
    })?;
    if kind != "inspect" {
        return Ok(json!({"app":app,"action":kind,"completed":true}));
    }
    page["app"] = json!(app);
    let mut reference = g.next_control.get();
    if reference == 0 {
        reference = u64::from(uuid::Uuid::new_v4().as_u128() as u32) + 1;
    }
    for item in page["items"]
        .as_array_mut()
        .ok_or("Invalid Computer Use response.")?
    {
        if item["actions"].as_array().is_some_and(|a| !a.is_empty()) {
            item["ref"] = json!(reference);
            reference += 1;
        }
    }
    g.next_control.set(reference);
    g.inspection.replace(Some((app, page.clone())));
    for item in page["items"].as_array_mut().unwrap() {
        if let Some(row) = item.as_object_mut() {
            row.remove("token");
        }
    }
    Ok(page)
}

#[cfg(all(test, unix))]
#[test]
fn bounded_helper_reads_both_pipes_and_reaps_timeouts() {
    let start = |program: &str, arg: &str| {
        Command::new(program)
            .arg(arg)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap()
    };
    let mut log = Vec::new();
    let ok = computer_result(
        start("/bin/echo", "requested 1\napproved 2\n{\"items\":[]}"),
        "org.example.notes",
        &mut log,
        || Ok(()),
    )
    .unwrap();
    assert_eq!(
        log[1],
        json!({"app":"org.example.notes","status":"approved","at":2})
    );
    let mut log = Vec::new();
    let denied = computer_result(
        start("/bin/echo", "requested 2\ndenied 3\n{}"),
        "org.example.notes",
        &mut log,
        || Ok(()),
    )
    .unwrap_err();
    assert_eq!(denied, DENIED);
    assert_eq!(log[1]["status"], "denied");
    let mut log = Vec::new();
    confirmation_lines(b"requested 3\n", "org.example.notes", &mut log);
    assert_eq!(log[1]["status"], "cancelled");
    assert!(
        computer_result(
            start("/bin/echo", "{}"),
            "org.example.notes",
            &mut vec![],
            || Ok(())
        )
        .is_err()
    );
    assert_eq!(ok, json!({"items":[]}));
    assert!(computer_result(start("/bin/echo", "invalid"), "", &mut vec![], || Ok(())).is_err());
    let before = Instant::now();
    let error = computer_result(start("/bin/sleep", "5"), "", &mut vec![], || {
        Err("Stopped.".into())
    })
    .unwrap_err();
    assert_eq!(error, "Stopped.");
    assert!(before.elapsed() < Duration::from_secs(3));
    let _guard = crate::tool_settings::Limit::start(1);
    let error = computer_result(start("/bin/sleep", "3"), "", &mut vec![], || {
        crate::tool_settings::remaining(Duration::MAX).map(|_| ())
    })
    .unwrap_err();
    assert!(error.contains("timed out"));
}

#[cfg(all(test, unix))]
#[test]
fn stop_interrupts_the_script_and_child_process_and_caps_combined_output() {
    let dir = tempfile::tempdir().unwrap();
    let mut tool = Definition {
        id: "koala-example".into(),
        enabled: true,
        command: "/bin/sh".into(),
        directory: dir.path().to_string_lossy().into_owned(),
        arguments: vec![
            "-c".into(),
            "(sleep 0.35; echo done > child) & echo ready > ready; wait".into(),
        ],
        seconds: 3,
        ..Default::default()
    };
    let result = script_checked(&tool, "", || {
        if dir.path().join("ready").exists() {
            Err("Stopped.".into())
        } else {
            Ok(())
        }
    });
    assert_eq!(result.unwrap_err(), "Stopped.");
    std::thread::sleep(Duration::from_millis(460));
    assert!(!dir.path().join("child").exists());
    tool.arguments[1] = "printf '%040000d' 1; printf '%040000d' 2 >&2".into();
    assert_eq!(
        script(&tool, "").unwrap_err(),
        "Tool output exceeds 64 KiB."
    );
    tool.arguments[1] = "echo ran > started".into();
    assert!(script_checked(&tool, "", || Err("Stopped.".into())).is_err());
    assert!(!dir.path().join("started").exists());
}

fn open_page(
    scope: &Scope,
    url: &str,
    load: impl FnOnce(&mut Url) -> Result<String>,
) -> Result<Value> {
    let g = &scope.grants;
    if !g.policy.sources.iter().any(|s| s == url) && !g.discovered.borrow().iter().any(|s| s == url)
    {
        return Err("Source URL not authorized.".into());
    }
    let mut base = public_url(url)?;
    let (blocks, items, title) = crate::document::with_title(&load(&mut base)?);
    let (text, links) = parsed_links(&base, blocks, items, false, 24);
    if text.trim().is_empty() || crate::crawler::challenge(&title, &text) {
        return Err("No readable source text.".into());
    }
    if scope
        .tools
        .iter()
        .any(|t| t == "search" || t == "search_engine")
    {
        g.discovered.borrow_mut().extend(
            links
                .iter()
                .filter_map(|v| v["url"].as_str().map(str::to_owned)),
        );
    }
    let lower = text.to_lowercase();
    let matches: Vec<_> = g
        .policy
        .terms
        .iter()
        .filter(|t| {
            t.split(',')
                .any(|w| lower.contains(&w.trim().to_lowercase()))
        })
        .collect();
    let mut result = json!({"opened":true,"url":base.as_str(),"title":title,"text":text,"version":crate::engine::version(&text),"links":links,"matched":matches,"checked":now()});
    if base.as_str() != url {
        result["requestedUrl"] = json!(url);
    }
    g.sources.borrow_mut().push(result.clone());
    Ok(result)
}

#[test]
fn page_redirects_preserve_source_identity_without_granting_an_entire_site() {
    let mut scope = Scope::default();
    scope.tools = vec!["open_page".into(), "search".into()];
    let address = "https://example.org/old";
    assert!(open_page(&scope, address, |_| panic!()).is_err());
    scope.grants.policy.sources.push(address.into());
    let get = |target: &mut Url| {
        let (_, data) = follow_public(&scope.grants, target, |u| match u.as_str() {
            "https://example.org/old" => Ok((301, Vec::new(), "./public/index#summary".into())),
            "https://example.org/public/index" => Ok((
                200,
                b"<title>Report</title><p>Welcome</p><a href='chapter'>First</a>".to_vec(),
                String::new(),
            )),
            _ => panic!("Unexpected URL"),
        })?;
        source_html(&data, "text/html")
    };
    let result = open_page(&scope, address, get).unwrap();
    assert_eq!(result["requestedUrl"], address);
    assert_eq!(result["url"], "https://example.org/public/index");
    assert_eq!(
        result["links"][0]["url"],
        "https://example.org/public/chapter"
    );
    assert_eq!(scope.grants.sources.borrow()[0], result);
    assert!(open_page(&scope, "https://example.org/public/second", |_| panic!()).is_err());
    for target in [
        "//other.example.org/",
        "http://example.org/",
        "/login?%74oken=x",
        "https://user@example.org/",
        "/old#again",
    ] {
        let mut calls = 0;
        let mut url = public_url(address).unwrap();
        assert!(
            follow_public(&scope.grants, &mut url, |_| {
                calls += 1;
                Ok((307, Vec::new(), target.to_owned()))
            })
            .is_err()
        );
        assert_eq!(calls, 1);
    }
    assert!(
        open_page(&scope, address, |_| Ok(
            "<title>Just a moment...</title><a href='/restricted'>Wait</a>".into()
        ))
        .is_err()
    );
    assert_eq!(
        scope.grants.discovered.borrow().as_slice(),
        ["https://example.org/public/chapter"]
    );
    assert_eq!(scope.grants.sources.borrow().len(), 1);
    let plain = b"<a href='/restricted'>No link</a> & more";
    let literal = open_page(&scope, address, |_| source_html(plain, "text/plain")).unwrap();
    assert_eq!(literal["links"], json!([]));
    assert_eq!(literal["text"], std::str::from_utf8(plain).unwrap());
    assert!(source_html(b"binary", "image/png").is_err());
    assert!(source_html(&[0], "text/html").is_err());
}

#[cfg(test)]
mod computer_use {
    use super::*;
    fn granted() -> Scope {
        let mut scope = Scope {
            tools: vec!["computer".into()],
            ..Default::default()
        };
        scope.grants.computer_owner = "Chat Example".into();
        scope.grants.computer_model = "local-example".into();
        scope
    }
    fn inspect() -> Value {
        json!({"tool":"computer","action":"inspect","app":"org.example.notes"})
    }
    fn page() -> Value {
        json!({"window":"Example","items":[{"role":"field","label":"Name","token":"native-handle","actions":["fill"]},{"role":"text","label":"Notes","token":"read-only","actions":[]}],"nextOffset":20})
    }
    #[test]
    fn refusal_blocks_further_prompts_only_for_the_current_request() {
        let scope = granted();
        let result = control_with(&scope, &inspect(), |q| {
            assert_eq!(q["owner"], "Chat Example");
            assert_eq!(q["model"], "local-example");
            Err(DENIED.into())
        });
        assert_eq!(result.unwrap_err(), DENIED);
        assert!(control_with(&scope, &inspect(), |_| panic!("prompted again")).is_err());
        let fresh = granted();
        assert!(control_with(&fresh, &inspect(), |_| Ok(page())).is_ok());
    }
    #[test]
    fn latest_control_references_are_single_use_and_never_export_native_handles() {
        let scope = granted();
        let reply = control_with(&scope, &inspect(), |_| Ok(page())).unwrap();
        assert_eq!(reply["nextOffset"], 20);
        assert!(!reply.to_string().contains("token"));
        assert!(reply["items"][1].get("ref").is_none());
        let reference = reply["items"][0]["ref"].as_u64().unwrap();
        let fill = json!({"tool":"computer","action":"fill","ref":reference,"value":"Example"});
        assert!(control_with(&granted(), &fill, |_| panic!("foreign ref")).is_err());
        let result = control_with(&scope, &fill, |q| {
            assert_eq!(q["app"], "org.example.notes");
            assert_eq!(q["token"], "native-handle");
            assert_eq!(q["value"], "Example");
            assert!(q["approvedLabel"].as_str().unwrap().contains("Name"));
            Ok(page())
        })
        .unwrap();
        assert_eq!(
            result,
            json!({"app":"org.example.notes","action":"fill","completed":true})
        );
        assert!(control_with(&scope, &fill, |_| panic!("replayed")).is_err());
        let again = control_with(&scope, &inspect(), |_| Ok(page())).unwrap();
        assert_eq!(again["items"][0]["ref"], reference + 1);
        assert!(control_with(&scope, &fill, |_| panic!("previous inspection")).is_err());
    }
    #[test]
    fn ungranted_and_malformed_actions_never_ask_for_approval() {
        assert!(control_with(&Scope::default(), &inspect(), |_| panic!("missing grant")).is_err());
        for extra in [
            json!({"app":"org..notes"}),
            json!({"app":"com.github.electron"}),
            json!({"offset":-1}),
            json!({"offset":"1"}),
            json!({"offset":1001}),
            json!({"token":"stale"}),
            json!({"owner":"other"}),
            json!({"model":"other"}),
        ] {
            let mut action = inspect();
            action
                .as_object_mut()
                .unwrap()
                .extend(extra.as_object().unwrap().clone());
            assert!(control_with(&granted(), &action, |_| panic!("invalid field")).is_err());
        }
        for extra in [
            json!({"action":"press"}),
            json!({"action":"fill","value":"a\u{202e}b"}),
            json!({"action":"fill","value":"a\nb"}),
            json!({"action":"fill","value":"x".repeat(241)}),
            json!({"action":"fill","value":"A","app":"other.app"}),
        ] {
            let scope = granted();
            let reply = control_with(&scope, &inspect(), |_| Ok(page())).unwrap();
            let mut action = extra;
            action["ref"] = reply["items"][0]["ref"].clone();
            assert!(control_with(&scope, &action, |_| panic!("invalid action")).is_err());
        }
    }
}
