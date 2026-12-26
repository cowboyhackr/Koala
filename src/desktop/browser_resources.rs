use super::{Grants, Result, Session, Url, Value, json, platform, public, services};
use base64::{Engine, engine::general_purpose::STANDARD};
use std::collections::BTreeMap;

#[derive(Default, serde::Serialize)]
pub(crate) struct Bundle {
    pub base: String,
    files: BTreeMap<String, (String, String)>,
    #[serde(skip)]
    size: usize,
    #[serde(skip)]
    scripts: BTreeMap<String, Url>,
}

const SCRIPT_PREFIX: &str = "/.bb-script/";
impl Bundle {
    pub(super) fn prepare(&mut self, source: &mut String, dom: &mut Value) {
        let Some(prepared) = dom.as_object_mut().and_then(|o| o.remove("prepared")) else {
            return;
        };
        let Some(html) = prepared["html"]
            .as_str()
            .filter(|v| v.len() <= 1_048_576 && !v.contains('\0'))
        else {
            return;
        };
        for (index, raw) in prepared["scripts"]
            .as_array()
            .into_iter()
            .flatten()
            .take(32)
            .enumerate()
        {
            let Some(raw) = raw.as_str() else { continue };
            let Ok(url) = services::public_url(raw) else {
                continue;
            };
            if url.fragment().is_some()
                || url.as_str().len() > 2048
                || url.domain().is_none_or(|h| {
                    !h.contains('.') || h.ends_with(".local") || h.ends_with(".localhost")
                })
                || address(&url, &url[url::Position::BeforePath..]).as_ref() != Some(&url)
            {
                continue;
            }
            self.scripts.insert(format!("{SCRIPT_PREFIX}{index}"), url);
        }
        if !self.scripts.is_empty() {
            *source = html.to_owned();
        }
    }
}

// Requests from the opaque WebKit frame are observations, never grants.
// Preserve the exact query. Never interpret a request path as an authority.
fn address(base: &Url, path: &str) -> Option<Url> {
    if !path.starts_with('/')
        || path.starts_with("//")
        || path.len() > 2048
        || path.contains(['\\', '#'])
    {
        return None;
    }
    let url = public(base, path).ok()?;
    if &url[url::Position::BeforePath..] != path {
        return None;
    }
    if url.path().contains('&') {
        return None;
    }
    let decoded = url::form_urlencoded::parse(format!("p={}", url.path()).as_bytes())
        .next()?
        .1
        .to_lowercase();
    // Permit versioned package paths without admitting email addresses.
    static PACKAGE: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(r"^[a-z0-9._-]+@[0-9]+\.[0-9]+\.[0-9]+$").unwrap()
    });
    if decoded
        .split('/')
        .any(|s| s.contains('@') && !PACKAGE.is_match(s))
        || decoded.contains(['%', '\\', '?', '#'])
        || decoded.chars().any(char::is_control)
        || decoded.split('/').any(|p| {
            matches!(
                p,
                "." | ".."
                    | "login"
                    | "logout"
                    | "signout"
                    | "signin"
                    | "account"
                    | "accounts"
                    | "session"
                    | "oauth"
                    | "auth"
                    | "admin"
                    | "delete"
                    | "remove"
                    | "checkout"
                    | "payment"
                    | "password"
                    | "private"
                    | "unsubscribe"
                    | "token"
            )
        })
        || url.query_pairs().any(|(key, value)| {
            let key = key.to_lowercase();
            key.is_empty()
                || key.len() > 60
                || !key
                    .bytes()
                    .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
                || [
                    "email", "phone", "user", "pass", "login", "logout", "oauth", "jwt", "csrf",
                    "nonce", "access", "ticket", "redirect", "callback", "action", "auth",
                    "delete", "payment", "key",
                ]
                .iter()
                .any(|p| key.contains(p))
                || value.len() > 512
                || value.contains(['@', '\\'])
                || value.chars().any(char::is_control)
        })
    {
        return None;
    }
    Some(url)
}

impl Session {
    pub(super) fn pending(&self) -> Vec<Url> {
        self.requests().into_iter().map(|(_, url)| url).collect()
    }
    fn requests(&self) -> Vec<(String, Url)> {
        let Some(base) = self.url.as_ref() else {
            return vec![];
        };
        self.dom["resources"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .filter(|p| !self.bundle.files.contains_key(*p))
            .filter_map(|path| {
                let target = if path.starts_with(SCRIPT_PREFIX) {
                    self.bundle.scripts.get(path)?.clone()
                } else {
                    address(base, path)?
                };
                Some((path.to_owned(), target))
            })
            .take(16)
            .collect()
    }
    pub(super) fn resource(
        &mut self,
        g: &Grants,
        action: &Value,
        fetch: impl FnOnce(&Url) -> Result<(String, Vec<u8>)>,
    ) -> Result<Value> {
        let events = self
            .interactions
            .as_ref()
            .ok_or("Open an interactive page first.")?;
        let root = self.root.as_ref().ok_or("Open a public page first.")?;
        if self.reviewed
            || self.dom["gated"] == true
            || !g
                .policy
                .sources
                .iter()
                .chain(g.discovered.borrow().iter())
                .any(|u| u == root)
            || crate::crawler::site_blocked(g, root)
        {
            return Err("Source URL not authorized.".into());
        }
        let (key, target) = self
            .requests()
            .into_iter()
            .find(|(_, u)| action["url"] == u.as_str())
            .ok_or("Select a listed page resource.")?;
        if self.bundle.files.len() >= 16
            || self.bundle.size >= 2_097_152
            || crate::crawler::site_blocked(g, target.as_str())
        {
            return Err("This page resource is unavailable.".into());
        }
        let (mime, bytes) = fetch(&target)?;
        if bytes.len() > 1_048_576
            || bytes.len() + self.bundle.size > 2_097_152
            || bytes.contains(&0)
            || std::str::from_utf8(&bytes).is_err()
        {
            return Err("Choose a UTF-8 resource up to 1 MB within the 2 MB page limit.".into());
        }
        match mime.as_str() {
            "text/javascript" | "application/javascript" | "application/x-javascript" => {}
            kind if !key.starts_with(SCRIPT_PREFIX)
                && (kind == "application/json"
                    || (kind.starts_with("application/") && kind.ends_with("+json"))) =>
            {
                let _: Value =
                    serde_json::from_slice(&bytes).map_err(|_| "Invalid JSON response.")?;
            }
            _ => return Err("Only JavaScript and JSON responses are supported.".into()),
        }
        // Keep the original script's local key separate from page resources.
        self.bundle
            .files
            .insert(key.clone(), (mime.clone(), STANDARD.encode(&bytes)));
        match platform::interactive_report(
            &self.source,
            144000 / self.zoom,
            events,
            None,
            Some(&self.bundle),
        ) {
            Ok(dom) => {
                self.bundle.size += bytes.len();
                self.top = dom["scrollTop"].as_i64().unwrap_or_default();
                self.dom = dom;
                Ok(json!({"url":target.as_str(),"type":mime,"bytes":bytes.len()}))
            }
            Err(error) => {
                self.bundle.files.remove(&key);
                if error.contains("manual access") {
                    *self = Self {
                        help: self.url.take(),
                        root: self.root.take(),
                        ..Default::default()
                    };
                }
                Err(error)
            }
        }
    }
}

pub(super) fn read(url: &Url, mut check: impl FnMut() -> Result<()>) -> Result<(String, Vec<u8>)> {
    check()?;
    let (status, bytes, _, mime) =
        services::request(url.as_str(), 1_048_576, "Koala/1.0", 12, true)?;
    check()?;
    if status != 200 {
        return Err(format!("Page resource returned HTTP {status}."));
    }
    Ok((mime, bytes))
}

#[test]
fn resource_urls_keep_queries_and_reject_credentials_and_other_hosts() {
    let base = Url::parse("https://example.org/path/").unwrap();
    for path in [
        "//other.example.org/code.js",
        "/\\other.example.org",
        "/api?token=test",
        "/logout",
        "/api?email=test",
        "/%61ccount/messages",
        "/api?%6bey=x",
        "/api#fragment",
        "/profile/reader%40example.org",
        "/private&/logout",
        "/app@1.0.0@example.org",
        "/api?next=1\n",
        "https://example.org/",
    ] {
        assert!(address(&base, path).is_none(), "{path}");
    }
    assert!(address(&base, "/pkg/example@1.2.3/app.js").is_some());
    assert_eq!(
        address(&base, "/api?q=a%20b&page=2").unwrap().as_str(),
        "https://example.org/api?q=a%20b&page=2"
    );
}

// A page may ask for URLs, but only a subsequent explicit model action
// supplies any bytes. Use the same worker as capture and zoom.
#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Starts WebKit with local JavaScript and JSON fixtures"]
fn external_script_and_api() {
    let mut session = Session::default();
    let mut g = Grants::default();
    let root = "https://example.org/library/browse";
    g.policy.sources.push(root.into());
    let script = "https://static.example.org/start.js?v=2";
    let api = "https://example.org/data?q=maps";
    let html = r#"<body><script src="//static.example.org/start.js?v=2"></script>"#;
    let step = |s: &mut Session, a: Value| {
        s.step(
            &g,
            &a,
            |u| {
                assert_eq!(u.as_str(), root);
                Ok(html.into())
            },
            |source, width, toggles| platform::research_report(source, width, toggles, None),
        )
    };
    let open = step(
        &mut session,
        json!({"action":"open","url":root,"javascript":true}),
    )
    .unwrap();
    assert_eq!(open["resources"], json!([script]));
    let select = |url: &str| json!({"action":"load","url":url});
    for url in [
        api,
        "https://example.org/library/start.js?v=2",
        "https://static.example.org/start.js?v=3",
        "https://other.example.org/library/start.js?v=2",
    ] {
        assert!(session.resource(&g, &select(url), |_| panic!()).is_err());
    }
    let load = select(script);
    for (mime, bytes) in [
        ("text/html", b"<p>error".to_vec()),
        ("application/json", b"{}".to_vec()),
        ("text/javascript", vec![32; 1_048_577]),
    ] {
        assert!(
            session
                .resource(&g, &load, |_| Ok((mime.into(), bytes)))
                .is_err()
        );
    }
    let js = r#"document.body.innerHTML='<button>Find</button><output>Ready</output>';
    document.querySelector('button').onclick=async()=>{
      const r=await fetch('/data?q=maps');
      document.querySelector('output').textContent=(await r.json()).title;
    };"#;
    session
        .resource(&g, &load, |_| {
            Ok(("text/javascript".into(), js.as_bytes().to_vec()))
        })
        .unwrap();
    let before = step(&mut session, json!({"action":"click","ref":1})).unwrap();
    assert_eq!(before["resources"], json!([api]));
    let get = select(api);
    assert!(
        session
            .resource(&Grants::default(), &get, |_| panic!())
            .is_err()
    );
    session
        .resource(&g, &get, |_| {
            Ok((
                "application/json".into(),
                br#"{"title":"Results"}"#.to_vec(),
            ))
        })
        .unwrap();
    let result = step(&mut session, json!({"action":"zoom","percent":150})).unwrap();
    assert!(result["text"].as_str().unwrap().contains("Results"));
    assert_eq!(result["resources"], json!([]));
    assert!(session.viewport().is_ok());
    assert!(session.resource(&g, &get, |_| panic!()).is_err());
    step(
        &mut session,
        json!({"action":"open","url":root,"javascript":true}),
    )
    .unwrap();
    assert_eq!(session.pending()[0].as_str(), script);
}

// Separate from normal verification. No profile, model, tokens or accounts.
// Use only a public versioned package and the synthetic todo API.
#[cfg(all(target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Requires network access to jsDelivr, JSONPlaceholder and a WebKit test executable"]
fn public_https_script_and_json() {
    let root = "https://cdn.jsdelivr.net/npm/lodash@4.17.21/";
    let mut scope = crate::store::Scope::default();
    scope.grants.policy.sources.push(root.into());
    scope.tools.push("research_browser".into());
    let html = r#"<body>Loading<script src="lodash.min.js"></script>
    <script>if(typeof _!=="undefined") fetch("package.json").then(r=>r.json()).then(p=>{
    document.body.textContent=_.join([p.name,p.version]," ");
    }).catch(()=>{});</script>"#;
    let mut page = super::inspect(
        &scope,
        &json!({"action":"open","url":root,"javascript":true}),
        |_| Ok(html.into()),
        |s, w, t| platform::research_report(s, w, t, None),
    )
    .unwrap();
    for path in ["lodash.min.js", "package.json"] {
        let url = format!("{root}{path}");
        assert_eq!(page["resources"], json!([url]));
        page = super::run_checked(
            &scope,
            &json!({"tool":"research_browser","action":"load","url":url}),
            || Ok(()),
        )
        .unwrap();
        assert_eq!(page["loaded"]["url"], url);
    }
    assert_eq!(page["text"], "lodash 4.17.21");
    let api = "https://jsonplaceholder.typicode.com/";
    scope.grants.policy.sources = vec![api.into()];
    let html = r#"<body>Loading<script src="https://cdn.jsdelivr.net/npm/lodash@4.17.21/lodash.min.js"></script><script>
    if(typeof _!=="undefined") fetch('/todos/1').then(r=>r.json()).then(item=>document.body.textContent='Task '+item.id).catch(()=>{});
    </script>"#;
    let page = super::inspect(
        &scope,
        &json!({"action":"open","url":api,"javascript":true}),
        |_| Ok(html.into()),
        |s, w, t| platform::research_report(s, w, t, None),
    )
    .unwrap();
    let script = format!("{root}lodash.min.js");
    assert_eq!(page["resources"], json!([script]));
    let page = super::run_checked(
        &scope,
        &json!({"tool":"research_browser","action":"load","url":script}),
        || Ok(()),
    )
    .unwrap();
    let url = format!("{api}todos/1");
    assert_eq!(page["resources"], json!([url]));
    let page = super::run_checked(
        &scope,
        &json!({"tool":"research_browser","action":"load","url":url}),
        || Ok(()),
    )
    .unwrap();
    assert_eq!(page["text"], "Task 1");
}
