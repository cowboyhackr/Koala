// Only named files under the entry directory can become local web resources.
// The renderer receives immutable bytes, never an OS directory or a connection.
use crate::{engine, store::*};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::{collections::BTreeMap, fs::File, io::Read, path::Path};

const MAX: usize = 16 * 1024 * 1024;

fn mime(name: &str) -> Result<&'static str> {
    Ok(
        match Path::new(name)
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_ascii_lowercase()
            .as_str()
        {
            "html" | "htm" => "text/html",
            "css" => "text/css",
            "js" | "mjs" => "text/javascript",
            "json" => "application/json",
            "txt" | "md" => "text/plain",
            "svg" => "image/svg+xml",
            "png" => "image/png",
            "jpg" | "jpeg" => "image/jpeg",
            "webp" => "image/webp",
            "ico" => "image/x-icon",
            "gif" => "image/gif",
            "woff" => "font/woff",
            "woff2" => "font/woff2",
            "mp3" => "audio/mpeg",
            "wav" => "audio/wav",
            "mp4" => "video/mp4",
            "webm" => "video/webm",
            _ => {
                return Err(
                    "Choose HTML, CSS, scripts, text, JSON, fonts, images or media.".into(),
                );
            }
        },
    )
}

pub fn collect(
    conn: &Connection,
    entry: &str,
    a: &Value,
    mut check: impl FnMut() -> Result<()>,
) -> Result<String> {
    let Some(files) = a.get("files") else {
        return Ok(String::new());
    };
    let files = files
        .as_array()
        .filter(|v| v.len() <= 200)
        .ok_or("Select up to 200 supporting files.")?;
    let entry = entry.strip_prefix("./").unwrap_or(entry);
    let prefix = entry.rfind('/').map_or("", |i| &entry[..=i]);
    let mut assets = BTreeMap::new();
    let mut remaining = MAX;
    for f in files {
        check()?;
        let file = f
            .as_str()
            .filter(|s| s.len() <= 1024)
            .ok_or("Invalid asset path.")?;
        let path = file.strip_prefix("./").unwrap_or(file);
        if path == entry {
            continue;
        }
        let name = path
            .strip_prefix(prefix)
            .filter(|n| {
                !n.contains(['?', '#', '%', '\\'])
                    && !n.split('/').any(|p| p.is_empty() || p.starts_with('.'))
            })
            .ok_or("Choose a public file inside the page directory.")?;
        if assets.contains_key(name) {
            continue;
        }
        let kind = mime(name)?;
        let approved = conn.checked(path, false)?;
        let file = File::open(&approved).map_err(|_| "Cannot open the supporting file.")?;
        let info = file
            .metadata()
            .map_err(|_| "Cannot inspect the supporting file.")?;
        if !info.is_file() || info.len() > remaining as u64 {
            return Err("Choose a regular file within the remaining asset limit.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let disk = conn
                .checked(path, false)?
                .symlink_metadata()
                .map_err(|_| "Asset unavailable.")?;
            if !disk.is_file()
                || info.nlink() != 1
                || (info.dev(), info.ino()) != (disk.dev(), disk.ino())
            {
                return Err("Supporting file changed during access.".into());
            }
        }
        let mut bytes = vec![];
        file.take(remaining as u64 + 1)
            .read_to_end(&mut bytes)
            .map_err(|_| "Cannot read the supporting file.")?;
        remaining = remaining
            .checked_sub(bytes.len())
            .ok_or("Supporting files exceed 16 MiB.")?;
        assets.insert(name, json!([kind, STANDARD.encode(bytes)]));
    }
    if assets.is_empty() {
        return Ok(String::new());
    }
    // An empty path cannot name an asset. Preserve only the basename so
    // links back to a non-index entry resolve without exposing its folder.
    let basename = &entry[prefix.len()..];
    if basename != "index.html" && assets.values().any(|v| v[0] == "text/html") {
        if basename.starts_with('.')
            || basename.contains(['?', '#', '%', '\\'])
            || basename.chars().any(char::is_control)
        {
            return Err("Choose a public HTML file name for the preview.".into());
        }
        assets.insert("", json!(basename));
    }
    Ok(json!(assets).to_string())
}

impl Page {
    pub fn revision(&self) -> String {
        if self.assets.is_empty() {
            return engine::version(&self.html);
        }
        engine::version(&format!(
            "{}:{}",
            engine::version(&self.html),
            engine::version(&self.assets)
        ))
    }
}

#[cfg(any(test, feature = "snapshots"))]
pub fn fixture() -> (std::path::PathBuf, Connection, Value) {
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir_all(root.join("site/js")).unwrap();
    std::fs::write(root.join("site/index.html"), r#"<!doctype html><link rel="stylesheet" href="main.css"><h1>Document</h1><script src="js/app.js"></script>"#).unwrap();
    std::fs::write(root.join("site/main.css"), "h1 { color: rgb(18, 60, 62) }").unwrap();
    std::fs::write(
        root.join("site/js/app.js"),
        r#"let h=document.querySelector("h1"); h.textContent=getComputedStyle(h).color;"#,
    )
    .unwrap();
    for file in [
        "outside.txt",
        "site/.hidden.txt",
        "site/block.txt",
        "site/no.rs",
    ] {
        std::fs::write(root.join(file), "PRIVATE").unwrap();
    }
    let c = Connection {
        id: "c".into(),
        folder: root.display().to_string(),
        readable: vec![
            "site/index.html".into(),
            "site/main.css".into(),
            "site/js".into(),
            "site/.hidden.txt".into(),
            "site/no.rs".into(),
            "outside.txt".into(),
        ],
        ..Default::default()
    };
    let action = json!({"tool":"local_preview","connection":"c","path":"site/index.html","files":["site/main.css","site/js/app.js"]});
    (root, c, action)
}
#[test]
fn grants_are_explicit_and_relative_to_the_page() {
    let (root, c, mut a) = fixture();
    let load = |a: &Value| collect(&c, "site/index.html", a, || Ok(()));
    let files: Value = serde_json::from_str(&load(&a).unwrap()).unwrap();
    assert_eq!(files.as_object().unwrap().len(), 2);
    assert_eq!(files["js/app.js"][0], "text/javascript");
    std::fs::write(root.join("site/js/card.html"), "<article>card</article>").unwrap();
    assert!(!files.as_object().unwrap().contains_key("js/card.html"));
    a["files"] = json!(["site/js/card.html"]);
    let selected: Value = serde_json::from_str(&load(&a).unwrap()).unwrap();
    assert_eq!(selected["js/card.html"][0], "text/html");
    let other: Value =
        serde_json::from_str(&collect(&c, "site/start here.htm", &a, || Ok(())).unwrap()).unwrap();
    assert_eq!(other[""], "start here.htm");
    assert!(collect(&c, "site/.private.htm", &a, || Ok(())).is_err());
    #[cfg(unix)]
    {
        std::fs::hard_link(
            root.join("site/js/card.html"),
            root.join("site/js/linked.html"),
        )
        .unwrap();
        assert!(load(&a).is_err());
    }
    assert!(collect(&c, "site/index.html", &a, || Err("Cancelled".into())).is_err());
    for path in [
        "outside.txt",
        "site/../outside.txt",
        "site/.hidden.txt",
        "site/block.txt",
        "site/no.rs",
        "site/js",
        "site/js/%2e%2e/block.txt",
    ] {
        a["files"] = json!([path]);
        assert!(load(&a).is_err(), "{path}");
    }
    std::fs::remove_dir_all(root).unwrap();
}
#[cfg(all(test, target_os = "macos", feature = "snapshots"))]
#[test]
#[ignore = "Use the website subprocess"]
fn preview_with_files() {
    let (root, conn, mut a) = fixture();
    std::fs::write(
        root.join("site/js/card.html"),
        "<article>Rendered template</article>",
    )
    .unwrap();
    std::fs::write(root.join("site/js/app.js"),r#"let h=document.querySelector("h1"); h.textContent=getComputedStyle(h).color; fetch("js/card.html").then(r=>r.text()).then(t=>document.body.insertAdjacentHTML("beforeend",t));"#).unwrap();
    a["files"]
        .as_array_mut()
        .unwrap()
        .push(json!("site/js/card.html"));
    let scope = Scope {
        connections: vec!["c".into()],
        tools: vec!["local_preview".into(), "browser_checks".into()],
        ..Default::default()
    };
    let (receipt, page) = engine::tool(&scope, std::slice::from_ref(&conn), &a, "owner").unwrap();
    let p = page.unwrap();
    assert!(!p.assets.is_empty() && !receipt.to_string().contains("app.js"));
    let key = receipt["artifactId"].clone();
    a = json!({"tool":"browser_checks","artifactId":key});
    a["steps"] = json!([{"action":"assert","selector":"h1","text":"rgb(18, 60, 62)"},{"action":"assert","selector":"article","text":"Rendered template"}]);
    let (receipt, _) = engine::tool(&scope, &[conn], &a, "owner").unwrap();
    assert_eq!(receipt["passed"], true, "{receipt}");
    assert_eq!(receipt["artifactId"], key);
    assert_eq!(receipt["steps"][0]["status"], "passed");
    assert_eq!(receipt["skipped"], 0);
    std::fs::remove_dir_all(root).unwrap();
}

// Connected artifacts remember the requested relative paths, never a grant or
// cached file contents. Bind the ID to the connection root as well as its ID.
fn connected_target(owner: &str, conn: &Connection, a: &Value) -> (String, Value) {
    let mut target = json!({"connection":conn.id,"path":a["path"]});
    if let Some(key) = a.get("workspaceId") {
        target["workspaceId"] = key.clone();
    }
    if let Some(files) = a.get("files") {
        target["files"] = files.clone();
    }
    let bytes = json!(["connected", owner, conn.folder, conn.project_path, &target]).to_string();
    (
        blake3::hash(bytes.as_bytes()).to_hex()[..40].to_string(),
        target,
    )
}
pub fn register(scope: &Scope, owner: &str, conn: &Connection, a: &Value, r: &mut Value) {
    if owner.is_empty() {
        return;
    }
    let (key, target) = connected_target(owner, conn, a);
    r["artifactId"] = json!(key);
    scope
        .grants
        .connected_targets
        .borrow_mut()
        .insert(key, target);
}
pub fn resolve_connected(
    scope: &Scope,
    connections: &[Connection],
    owner: &str,
    a: &mut Value,
) -> Result<()> {
    if !matches!(a["tool"].as_str(), Some("local_preview" | "browser_checks")) {
        return Ok(());
    }
    if let Some(path) = a["path"].as_str().filter(|s| Path::new(s).is_absolute()) {
        if scope.grants.policy.private_tree || !scope.tools.iter().any(|v| a["tool"] == *v) {
            return Err("Tool not authorized.".into());
        }
        if a.as_object().is_none_or(|o| {
            o.keys()
                .any(|k| !matches!(k.as_str(), "tool" | "path" | "steps"))
        }) {
            return Err("Choose a saved HTML program or a connected file.".into());
        }
        let key = scope
            .grants
            .generated_targets
            .get(path)
            .ok_or("Select a saved HTML program from this chat.")?;
        let artifacts = scope.grants.artifacts.borrow();
        let page = artifacts
            .get(key)
            .filter(|p| p.owner == owner && !p.private_tree && p.assets.is_empty())
            .ok_or("Page changed or unavailable in this chat.")?;
        verify_copy(path, &page.html)?;
        a.as_object_mut().unwrap().remove("path");
        a["artifactId"] = json!(key);
    }
    let Some(key) = a["artifactId"].as_str() else {
        return Ok(());
    };
    let targets = scope.grants.connected_targets.borrow();
    let Some(target) = targets.get(key) else {
        return Ok(());
    };
    if a.as_object().is_none_or(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "tool" | "artifactId" | "steps"))
    }) {
        return Err("Choose an artifact ID or a file target.".into());
    }
    let conn = connections
        .iter()
        .find(|c| c.id == target["connection"] && scope.connections.contains(&c.id))
        .ok_or("Connection not granted.")?;
    if owner.is_empty() || connected_target(owner, conn, target).0 != key {
        return Err("This local app or its connection changed.".into());
    }
    let mut request = target.clone();
    request["tool"] = a["tool"].clone();
    if let Some(plan) = a.get("steps") {
        request["steps"] = plan.clone();
    }
    *a = request;
    Ok(())
}

// Only the generated page revision recorded in this chat can be checked again.
// Resource snapshots from connected folders always need a fresh folder grant.
pub fn artifact_id(p: &Page) -> String {
    let mut hash = blake3::Hasher::new();
    hash.update(json!([p.owner, p.title]).to_string().as_bytes());
    hash.update(p.html.as_bytes());
    hash.finalize().to_hex()[..40].to_string()
}
pub fn restore(data: &Store, c: &Chat, scope: &Scope) {
    if !scope
        .tools
        .iter()
        .any(|t| matches!(t.as_str(), "local_preview" | "browser_checks"))
        || scope.grants.policy.private_tree
    {
        return;
    }
    let owner = if !c.agent.is_empty() {
        &c.agent
    } else if !c.project.is_empty() {
        &c.project
    } else {
        &c.id
    };
    for event in &c.events {
        let a = &event["action"];
        if event["scope"] == "legacy"
            || !event["error"].is_null()
            || owner.is_empty()
            || !matches!(a["tool"].as_str(), Some("local_preview" | "browser_checks"))
        {
            continue;
        }
        let Some(key) = event["result"]["artifactId"].as_str() else {
            continue;
        };
        let Some(conn) = data
            .connections
            .iter()
            .find(|v| v.id == a["connection"] && scope.connections.contains(&v.id))
        else {
            continue;
        };
        let (id, target) = connected_target(owner, conn, a);
        if id == key {
            scope
                .grants
                .connected_targets
                .borrow_mut()
                .insert(id, target);
        }
    }
    let grants = c
        .events
        .iter()
        .filter(|e| {
            allowed_receipt(e) && matches!(e["action"]["tool"].as_str(), Some("save_page" | "code"))
        })
        .filter_map(|e| e["result"]["artifactId"].as_str())
        .collect::<std::collections::BTreeSet<_>>();
    if owner.is_empty() {
        return;
    }
    // Earlier Code Tool results predate artifact IDs. Match the exact Workspace
    // page and the generated bytes before issuing a handle for that revision.
    let mut originals = std::collections::BTreeSet::new();
    for e in c
        .events
        .iter()
        .filter(|e| e["result"].get("artifactId").is_none())
    {
        if let Some(id) = e["workspacePage"].as_str()
            && let Some((name, html)) = program(e)
        {
            originals.insert((id, name, html));
        }
    }
    if grants.is_empty() && originals.is_empty() {
        return;
    }
    for p in data
        .pages
        .iter()
        .filter(|p| p.owner == *owner && !p.private_tree && p.assets.is_empty())
    {
        let key = artifact_id(p);
        if grants.contains(key.as_str())
            || originals.contains(&(p.id.as_str(), p.title.as_str(), p.html.as_str()))
        {
            scope.grants.artifacts.borrow_mut().insert(key, p.clone());
        }
    }
}

fn allowed_receipt(e: &Value) -> bool {
    e["scope"] != "legacy" && e["error"].is_null() && e["result"].get("repositoryDraft").is_none()
}

fn program(e: &Value) -> Option<(&str, &str)> {
    let info = &e["result"]["program"];
    if !allowed_receipt(e)
        || e["action"]["tool"] != "code"
        || info["language"] != "HTML"
        || info["filename"] != "index.html"
    {
        return None;
    }
    Some((info["name"].as_str()?, info["source"].as_str()?))
}

// Register only paths derived from a receipt and this profile, without reading
// any file on the UI thread. No model-supplied directory is ever registered.
pub fn bind_programs(profile: &Profile, c: &Chat, scope: &mut Scope) {
    let artifacts = scope.grants.artifacts.borrow();
    if artifacts.is_empty() || c.archived || !c.agent.is_empty() {
        return;
    }
    let Ok(key) = crate::fabrication::normalized(&c.id) else {
        return;
    };
    let root = profile.dir.join("code").join(key);
    let pages = artifacts
        .iter()
        .map(|(k, p)| (p.id.as_str(), (k, p)))
        .collect::<BTreeMap<_, _>>();
    for e in &c.events {
        if let Some((name, html)) = program(e)
            && let Some((k, p)) = e["workspacePage"].as_str().and_then(|id| pages.get(id))
            && name == p.title
            && html == p.html
            && let Some((_, relative)) = crate::fabrication::generated_path(e)
            && let Some(path) = root.join(relative).to_str()
        {
            scope
                .grants
                .generated_targets
                .insert(path.into(), (*k).clone());
        }
    }
}

// A path is an alias for a checked Workspace revision. Use the in-memory
// page for rendering, never file contents supplied by an external edit.
fn verify_copy(name: &str, html: &str) -> Result<()> {
    let path = Path::new(name);
    let error = "The saved HTML program changed or moved. Select the current revision.";
    let validate = || -> Result<std::fs::Metadata> {
        let m = path.symlink_metadata().map_err(|_| error)?;
        if !m.is_file()
            || m.len() != html.len() as u64
            || path.canonicalize().ok().as_deref() != Some(path)
        {
            return Err(error.into());
        }
        Ok(m)
    };
    let before = validate()?;
    let f = File::open(path).map_err(|_| error)?;
    let after = validate()?;
    let opened = f.metadata().map_err(|_| error)?;
    if !opened.is_file() || before.len() != after.len() || opened.len() != after.len() {
        return Err(error.into());
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        if opened.nlink() != 1
            || [before, after]
                .iter()
                .any(|m| (m.dev(), m.ino()) != (opened.dev(), opened.ino()))
        {
            return Err(error.into());
        }
    }
    let mut bytes = Vec::new();
    f.take(opened.len() + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| error)?;
    if bytes != html.as_bytes() {
        return Err(error.into());
    }
    Ok(())
}

pub fn reopen(scope: &Scope, owner: &str, action: &Value) -> Result<(Value, Option<Page>)> {
    if action.as_object().is_none_or(|o| {
        o.keys()
            .any(|k| !matches!(k.as_str(), "tool" | "artifactId" | "steps"))
    }) {
        return Err("Choose an artifact ID or a file target.".into());
    }
    let key = action["artifactId"].as_str().ok_or("Missing page ID.")?;
    let artifacts = scope.grants.artifacts.borrow();
    let p = artifacts
        .get(key)
        .filter(|p| !owner.is_empty() && p.owner == owner && !p.private_tree && p.assets.is_empty())
        .ok_or("Page changed or unavailable in this chat.")?;
    if action["tool"] == "browser_checks" {
        let metrics = crate::platform::web_report(&p.html, None, action.get("steps"))?;
        let mut result = crate::browser_checks::report(metrics);
        result["artifactId"] = json!(key);
        return Ok((result, None));
    }
    Ok((json!({"artifactId":key,"saved":p.title}), Some(p.clone())))
}

#[test]
fn preview_requires_current_page_owner_and_receipt() {
    let mut s = Store::default();
    s.new_chat(String::new(), String::new());
    let mut c = s.chats[0].clone();
    let p = Page {
        owner: c.id.clone(),
        title: "Preview".into(),
        html: "<h1>Preview</h1>".into(),
        ..Default::default()
    };
    let key = artifact_id(&p);
    let mut a = json!({"tool":"local_preview","artifactId":key});
    s.pages.push(p);
    let load = |s: &Store, c: &Chat| {
        let scope = Scope {
            tools: vec!["local_preview".into()],
            ..Default::default()
        };
        restore(s, c, &scope);
        scope
    };
    assert!(engine::tool(&load(&s, &c), &[], &a, &c.id).is_err());
    c.events
        .push(json!({"action":{"tool":"save_page"},"result":{"artifactId":key}}));
    let scope = load(&s, &c);
    assert!(engine::tool(&scope, &[], &a, &c.id).unwrap().1.is_some());
    assert!(engine::tool(&scope, &[], &a, "other").is_err());
    s.pages[0].html.push('!');
    assert!(engine::tool(&load(&s, &c), &[], &a, &c.id).is_err());
    a["path"] = json!("different.html");
    assert!(engine::tool(&scope, &[], &a, &c.id).is_err());
}

#[test]
fn code_previews_require_the_same_chat_receipt_revision_and_file() {
    let root = tempfile::tempdir().unwrap();
    let (profile, mut store) = Profile::open(root.path().to_owned()).unwrap();
    let mut chat = Chat {
        id: id(),
        project: "design".into(),
        ..Default::default()
    };
    let p = Page {
        id: id(),
        owner: chat.project.clone(),
        title: "Guide".into(),
        html: "<h1>Guide</h1>".into(),
        ..Default::default()
    };
    let key = artifact_id(&p);
    let mut e = json!({"workspacePage":p.id,"action":{"tool":"code"},"result":{"program":{"name":p.title,"filename":"index.html","language":"HTML","source":p.html}}});
    let path = profile.save_program(&chat.id, &mut e).unwrap();
    store.pages.push(p);
    chat.events.push(e);
    let load = |s: &Store, c: &Chat| {
        let mut scope = Scope {
            tools: vec!["local_preview".into(), "browser_checks".into()],
            ..Default::default()
        };
        restore(s, c, &scope);
        bind_programs(&profile, c, &mut scope);
        scope
    };
    let action = json!({"tool":"local_preview","path":path});
    let preview = |scope: &Scope, a: &Value| engine::tool(scope, &[], a, "design");
    // Receipts from before the introduction of Code Tool artifact IDs.
    let scope = load(&store, &chat);
    assert_eq!(preview(&scope, &action).unwrap().0["artifactId"], key);
    let mut check = json!({"tool":"browser_checks","path":path,"steps":[{"action":"assert","selector":"h1","text":"Guide"}]});
    resolve_connected(&scope, &[], "design", &mut check).unwrap();
    assert_eq!(check["artifactId"], key);
    assert!(check.get("path").is_none());
    assert_eq!(check["steps"][0]["text"], "Guide");
    let mut other = chat.clone();
    other.id = id();
    assert!(preview(&load(&store, &other), &action).is_err());
    other.events.clear();
    assert!(
        preview(
            &load(&store, &other),
            &json!({"tool":"local_preview","artifactId":key})
        )
        .is_err()
    );
    chat.events[0]["result"]["artifactId"] = json!(key);
    let scope = load(&store, &chat);
    assert!(preview(&scope, &action).is_ok());
    for field in ["files", "artifactId", "connection", "workspaceId"] {
        let mut mixed = action.clone();
        mixed[field] = json!("x");
        assert!(preview(&scope, &mixed).is_err());
    }
    assert!(engine::tool(&scope, &[], &action, "other").is_err());
    assert!(
        preview(
            &scope,
            &json!({"tool":"local_preview","path":root.path().join("other.html")})
        )
        .is_err()
    );
    std::fs::write(&path, "<h1>Other</h1>").unwrap();
    assert!(preview(&scope, &action).is_err());
    std::fs::write(&path, &store.pages[0].html).unwrap();
    #[cfg(unix)]
    {
        let link = root.path().join("second.html");
        std::fs::hard_link(&path, &link).unwrap();
        assert!(preview(&scope, &action).is_err());
        std::fs::remove_file(link).unwrap();
    }
    store.pages[0].html.push('!');
    assert!(preview(&load(&store, &chat), &action).is_err());
    store.pages[0].html.pop();
    chat.events[0]["scope"] = json!("legacy");
    assert!(load(&store, &chat).grants.artifacts.borrow().is_empty());
}

#[test]
fn connected_previews_reload_files_only_with_current_grants() {
    let (root, conn, action) = fixture();
    let mut data = Store::default();
    data.connections.push(conn.clone());
    data.new_chat(String::new(), String::new());
    let mut c = data.chats[0].clone();
    let load = |s: &Store, c: &Chat| {
        let scope = Scope {
            tools: vec!["local_preview".into()],
            connections: vec![conn.id.clone()],
            ..Default::default()
        };
        restore(s, c, &scope);
        scope
    };
    let scope = load(&data, &c);
    let (result, page) = engine::tool(&scope, &data.connections, &action, &c.id).unwrap();
    let open = json!({"tool":"local_preview","artifactId":result["artifactId"]});
    assert!(open["artifactId"].is_string());
    assert!(engine::tool(&scope, &data.connections, &open, "other").is_err());
    assert!(engine::tool(&load(&data, &c), &data.connections, &open, &c.id).is_err());
    let mut mixed = open.clone();
    mixed["files"] = json!([]);
    assert!(engine::tool(&scope, &data.connections, &mixed, &c.id).is_err());
    c.events.push(json!({"action":action,"result":result}));
    let c: Chat = serde_json::from_value(json!(c)).unwrap();
    let restored = load(&data, &c);
    let first = page.unwrap();
    std::fs::write(root.join("site/index.html"), "<h1>New</h1>").unwrap();
    std::fs::write(root.join("site/main.css"), "h1{color:blue}").unwrap();
    let (next, preview) = engine::tool(&restored, &data.connections, &open, &c.id).unwrap();
    assert_eq!(next["artifactId"], open["artifactId"]);
    let preview = preview.unwrap();
    assert_ne!(first.assets, preview.assets);
    assert_eq!(preview.html, "<h1>New</h1>");
    data.connections[0]
        .readable
        .retain(|s| s != "site/main.css");
    assert!(engine::tool(&restored, &data.connections, &open, &c.id).is_err());
    data.connections[0] = conn.clone();
    data.connections[0].folder.push_str("/site");
    assert!(load(&data, &c).grants.connected_targets.borrow().is_empty());
    assert!(engine::tool(&restored, &data.connections, &open, &c.id).is_err());
    data.connections.clear();
    assert!(engine::tool(&restored, &data.connections, &open, &c.id).is_err());
    std::fs::remove_dir_all(root).unwrap();
}
