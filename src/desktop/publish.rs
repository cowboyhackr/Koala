// The model can prepare or inspect a handoff. Only the desktop review action
// can acquire a deployment credential and send the approved bytes.
use crate::{engine, store::*};
use base64::prelude::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, HashSet},
    io::Read,
};
#[derive(Clone, Default, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Destination {
    pub account: String,
    pub project: String,
    pub branch: String,
    pub revision: String,
}
#[derive(Clone)]
pub struct File {
    pub path: String,
    pub mime: String,
    pub data: Vec<u8>,
}
pub struct Bundle {
    pub files: Vec<File>,
    pub title: String,
    pub posts: Vec<Value>,
}
pub fn status_label(receipt: &Value) -> &'static str {
    match receipt["status"].as_str() {
        Some("awaiting-review") => "Ready for review",
        Some("publishing") => "Publishing",
        Some("deploying") => "Deploying",
        Some("verifying") => "Verifying",
        Some("published") => "Published",
        Some("failed") => "Failed",
        _ => "Unavailable",
    }
}

pub fn review_action(receipt: &Value) -> Option<&'static str> {
    let id = &receipt["deploymentId"];
    match receipt["status"].as_str()? {
        "awaiting-review" if id.is_null() => Some("Publish selected posts"),
        "deploying" | "verifying" if id.as_str().is_some_and(|s| slug(s, 100)) => {
            Some("Check deployment")
        }
        _ => None,
    }
}
fn deployment_url(raw: &str) -> Result<url::Url> {
    let url = crate::services::public_url(raw)?;
    if url.path() != "/"
        || url.query().is_some()
        || url.fragment().is_some()
        || !url.host_str().is_some_and(|s| {
            s.strip_suffix(".pages.dev")
                .is_some_and(|prefix| prefix.split('.').all(|part| slug(part, 63)))
        })
    {
        return Err("Invalid deployment host.".into());
    }
    Ok(url)
}
pub fn published_url(receipt: &Value) -> Option<String> {
    if receipt["status"] != "published"
        || !receipt["deploymentId"]
            .as_str()
            .is_some_and(|id| slug(id, 100))
    {
        return None;
    }
    deployment_url(field(receipt, "url", 2048).ok()?)
        .ok()
        .map(Into::into)
}
impl Bundle {
    #[cfg(any(target_os = "macos", test))]
    pub fn preview(&self) -> Result<(&str, String)> {
        let entry = self
            .files
            .first()
            .filter(|f| f.path == "index.html")
            .ok_or("Missing public page.")?;
        let html = std::str::from_utf8(&entry.data).map_err(|_| "Invalid public page.")?;
        let mut assets = BTreeMap::new();
        for f in self.files.iter().skip(1) {
            assets.insert(
                f.path.as_str(),
                json!([f.mime, BASE64_STANDARD.encode(&f.data)]),
            );
        }
        Ok((html, json!(assets).to_string()))
    }
    pub fn digest(&self) -> String {
        let mut hash = Sha256::new();
        for f in &self.files {
            hash.update(f.path.as_bytes());
            hash.update([0]);
            hash.update(f.mime.as_bytes());
            hash.update([0]);
            hash.update(Sha256::digest(&f.data));
        }
        hex(&hash.finalize())
    }
}
fn field<'a>(v: &'a Value, key: &str, n: usize) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|x| x.chars().count() <= n)
        .ok_or_else(|| format!("Invalid {key}."))
}
fn unique<'a>(list: &'a [Value], id: &Value) -> Result<&'a Value> {
    if !id.is_string() {
        return Err("Missing ID.".into());
    }
    let mut matches = list.iter().filter(|v| v["id"] == *id);
    let v = matches.next().ok_or("Missing public post or media.")?;
    if matches.next().is_some() {
        return Err("Duplicate ID.".into());
    }
    Ok(v)
}
fn hex(b: &[u8]) -> String {
    use std::fmt::Write;
    b.iter().fold(String::new(), |mut acc, v| {
        write!(&mut acc, "{v:02x}").unwrap();
        acc
    })
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&#39;")
}
fn array<'a>(source: &'a Value, key: &str) -> Result<&'a [Value]> {
    match source.get(key) {
        None => Ok(&[]),
        Some(v) => v
            .as_array()
            .map(Vec::as_slice)
            .ok_or_else(|| format!("Invalid {key} list.")),
    }
}
pub(crate) fn bundle(source: &Value, selected: &[Value]) -> Result<Bundle> {
    if !(1..=100).contains(&selected.len()) {
        return Err("Select one to 100 public posts.".into());
    }
    let mut seen = HashSet::new();
    let title = field(source, "title", 200)?;
    let mut files = vec![];
    let mut posts = vec![];
    let mut bytes = 0;
    let mut used = HashSet::new();
    let escaped = escape(title);
    let mut html = format!(
        r#"<!doctype html><html lang="en"><head><meta charset="utf-8"><meta name="viewport" content="width=device-width,initial-scale=1"><title>{escaped}</title><style>body{{font:18px/1.6 system-ui;max-width:760px;margin:48px auto;padding:0 24px;color:#20252b;overflow-wrap:anywhere}}article{{border-top:1px solid #ddd;padding:24px 0}}.body{{white-space:pre-wrap}}img,video{{max-width:100%;height:auto}}audio{{max-width:100%}}</style></head><body><h1>{escaped}</h1>"#
    );
    for id in selected {
        if !seen.insert(id) {
            return Err("Select each post once.".into());
        }
        let p = unique(array(source, "posts")?, id)?;
        if p["published"] != true {
            return Err("Only explicitly public posts can be published.".into());
        }
        let heading = field(p, "title", 300)?;
        let body = field(p, "body", 100000)?;
        bytes += body.len();
        html.push_str(&format!(
            r#"<article><h2>{}</h2><div class="body">{}</div>"#,
            escape(heading),
            escape(body)
        ));
        let mut references = vec![];
        for key in array(p, "media")? {
            if references.len() >= 256 {
                return Err("Too many media references.".into());
            }
            let item = unique(array(source, "media")?, key)?;
            let mime = field(item, "mime", 40)?;
            let ext = match mime {
                "image/png" => "png",
                "image/jpeg" => "jpg",
                "image/webp" => "webp",
                "image/gif" => "gif",
                "audio/mpeg" => "mp3",
                "video/mp4" => "mp4",
                "video/webm" => "webm",
                _ => return Err("Unsupported public media.".into()),
            };
            let data = BASE64_STANDARD
                .decode(field(item, "base64", 6 * 1024 * 1024)?)
                .map_err(|_| "Invalid media encoding.")?;
            if data.is_empty() || data.len() > 4 * 1024 * 1024 {
                return Err("Use media up to 4 MB.".into());
            }
            let path = format!("media/{}.{ext}", hex(&Sha256::digest(&data)));
            if used.insert(path.clone()) {
                bytes += data.len();
                if bytes > 20 * 1024 * 1024 {
                    return Err("Public copy exceeds 20 MB.".into());
                }
                files.push(File {
                    path: path.clone(),
                    mime: mime.into(),
                    data,
                });
            }
            let tag = mime.split('/').next().unwrap();
            if tag == "image" {
                html.push_str(&format!(r#"<img alt="" src="{path}">"#));
            } else {
                html.push_str(&format!(r#"<{tag} controls src="{path}"></{tag}>"#));
            }
            references.push(json!({"path":path,"type":mime}));
        }
        html.push_str("</article>");
        posts.push(json!({"title":heading,"body":body,"media":references}));
    }
    html.push_str("</body></html>");
    if bytes > 20 * 1024 * 1024 {
        return Err("Public copy exceeds 20 MB.".into());
    }
    files.insert(
        0,
        File {
            path: "index.html".into(),
            mime: "text/html".into(),
            data: html.into_bytes(),
        },
    );
    Ok(Bundle {
        title: title.into(),
        files,
        posts,
    })
}
fn build(
    scope: &Scope,
    connections: &[Connection],
    a: &Value,
) -> Result<(Bundle, Destination, String)> {
    let dest = connections
        .iter()
        .find(|c| c.id == a["connectionId"] && scope.connections.contains(&c.id))
        .and_then(|c| c.pages.clone())
        .ok_or("Select a Cloudflare Pages connection.")?;
    let source = &a["source"];
    let folder = connections
        .iter()
        .find(|c| {
            c.id == source["connectionId"] && scope.connections.contains(&c.id) && c.pages.is_none()
        })
        .ok_or("Select a source folder.")?;
    let path = folder.checked(field(source, "path", 4096)?, false)?;
    if !path.is_file()
        || path
            .extension()
            .is_none_or(|e| !e.eq_ignore_ascii_case("json"))
    {
        return Err("Choose a JSON export.".into());
    }
    let mut data = vec![];
    const CAP: u64 = 32 * 1024 * 1024;
    std::fs::File::open(&path)
        .map_err(|_| "Cannot open the export.")?
        .take(CAP + 1)
        .read_to_end(&mut data)
        .map_err(|_| "Cannot read the export.")?;
    if data.len() as u64 > CAP {
        return Err("Export exceeds 32 MB.".into());
    }
    let parsed = serde_json::from_slice(&data).map_err(|_| "Invalid public-post export.")?;
    Ok((
        bundle(&parsed, array(a, "selectedPostIds")?)?,
        dest,
        engine::target_version(&path),
    ))
}

pub fn tool(scope: &Scope, connections: &[Connection], a: &Value) -> Result<Value> {
    let action = field(a, "action", 12)?;
    let keys = match action {
        "prepare" => ["source", "selectedPostIds"],
        "status" => ["handoffId", "handoffId"],
        _ => return Err("Choose prepare or status. Publishing requires manual review.".into()),
    };
    if a.as_object().unwrap().keys().any(|k| {
        !matches!(k.as_str(), "tool" | "connectionId" | "action") && !keys.contains(&k.as_str())
    }) {
        return Err("Unknown publishing field.".into());
    }
    if action == "status" {
        return scope
            .grants
            .handoffs
            .borrow()
            .iter()
            .find(|r| {
                r["id"] == a["handoffId"]
                    && r["connectionId"] == a["connectionId"]
                    && connections.iter().any(|c| {
                        scope.connections.contains(&c.id)
                            && c.id == a["connectionId"]
                            && c.pages
                                .as_ref()
                                .is_some_and(|d| d.revision == r["revision"])
                    })
            })
            .cloned()
            .ok_or("Handoff not available to this caller.".into());
    }
    if a["source"].as_object().is_none_or(|s| {
        s.keys()
            .any(|k| !matches!(k.as_str(), "connectionId" | "path"))
    }) {
        return Err("Supply a connected folder and export path.".into());
    }
    let (copy, destination, path) = build(scope, connections, a)?;
    let result = json!({"id":id(),"connectionId":a["connectionId"],"revision":destination.revision,"sourceVersion":path,"title":copy.title,"count":copy.posts.len(),"files":copy.files.len(),"status":"awaiting-review","hash":copy.digest(),"createdAt":now()});
    scope.grants.handoffs.borrow_mut().push(result.clone());
    Ok(result)
}
impl Store {
    pub fn handoffs<'a>(
        &'a self,
        owner: Option<&'a Chat>,
    ) -> impl Iterator<Item = (&'a Chat, &'a Value, Value)> + 'a {
        self.chats
            .iter()
            .filter(move |c| {
                !c.archived
                    && owner.is_none_or(|o| {
                        if !o.agent.is_empty() {
                            c.agent == o.agent
                        } else {
                            c.agent.is_empty()
                                && if o.project.is_empty() {
                                    o.id == c.id
                                } else {
                                    o.project == c.project
                                }
                        }
                    })
            })
            .flat_map(move |c| {
                c.events.iter().filter_map(move |e| {
                    if e["action"]["tool"] != "site_publishing"
                        || e["action"]["action"] != "prepare"
                        || e["result"]["status"] != "awaiting-review"
                    {
                        return None;
                    }
                    let mut r = e["result"].clone();
                    if let Some(state) = self.ext.deployments.get(r["id"].as_str()?) {
                        for (k, v) in state.as_object()? {
                            r[k] = v.clone();
                        }
                    }
                    Some((c, &e["action"], r))
                })
            })
    }
    pub fn review(&self, key: &str) -> Result<(Bundle, Destination, Value)> {
        let (c, a, r) = self
            .handoffs(None)
            .find(|(_, _, r)| r["id"] == key)
            .ok_or("Handoff unavailable.")?;
        let scope = self.scoped(c)?;
        if !scope.tools.iter().any(|k| k == "site_publishing") {
            return Err("Publishing permission removed.".into());
        }
        let (bundle, dest, path) = build(&scope, &self.connections, a)?;
        if r["hash"] != bundle.digest()
            || r["revision"] != dest.revision
            || r["sourceVersion"] != path
        {
            return Err("Source or connection changed. Prepare a new handoff.".into());
        }
        Ok((bundle, dest, r))
    }
}
fn slug(s: &str, max: usize) -> bool {
    !s.is_empty()
        && s.len() <= max
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
impl Destination {
    pub fn validate(&self) -> Result<()> {
        if self.account.len() != 32
            || !self.account.bytes().all(|b| b.is_ascii_hexdigit())
            || !slug(&self.project, 63)
            || !slug(&self.branch, 100)
            || self.revision.is_empty()
        {
            return Err("Check the Cloudflare account ID, project and branch.".into());
        }
        Ok(())
    }
    pub fn credential(&self, value: Option<&str>) -> Result<String> {
        self.validate()?;
        if let Some(v) = value
            && !v.is_empty()
            && !slug(v, 512)
        {
            return Err("Invalid API token.".into());
        }
        crate::session_keys::Service::Pages.access(&self.revision, value)
    }
}

trait Transport {
    fn api(&mut self, path: &str, bearer: &str, body: Option<(&str, &[u8])>) -> Result<Value>;
    fn fetch(&mut self, url: &str, limit: usize) -> Result<Vec<u8>>;
}
struct Client(ureq::Agent);
impl Transport for Client {
    fn api(&mut self, path: &str, bearer: &str, body: Option<(&str, &[u8])>) -> Result<Value> {
        let url = format!("https://api.cloudflare.com/client/v4{path}");
        if bearer.is_empty() || bearer.chars().any(char::is_control) {
            return Err("Invalid Cloudflare credential.".into());
        }
        let auth = format!("Bearer {bearer}");
        let mut response = if let Some((mime, bytes)) = body {
            self.0
                .post(&url)
                .header("Authorization", &auth)
                .header("Content-Type", mime)
                .send(bytes)
        } else {
            self.0.get(&url).header("Authorization", &auth).call()
        }
        .map_err(|_| "Cloudflare Pages request failed.")?;
        if !response.status().is_success() {
            return Err("Unexpected Cloudflare response.".into());
        }
        let data = response
            .body_mut()
            .with_config()
            .limit(1024 * 1024)
            .read_to_vec()
            .map_err(|_| "Cannot read deployment status.")?;
        let parsed: Value =
            serde_json::from_slice(&data).map_err(|_| "Invalid Cloudflare response.")?;
        if parsed["success"] != true {
            return Err("Cloudflare rejected the request.".into());
        }
        Ok(parsed["result"].clone())
    }
    fn fetch(&mut self, url: &str, limit: usize) -> Result<Vec<u8>> {
        crate::services::download(url, limit)
    }
}
fn project(d: &Destination) -> String {
    format!("/accounts/{}/pages/projects/{}", d.account, d.project)
}
pub fn test_destination(d: &Destination) -> Result<()> {
    let token = d.credential(None)?;
    let result = Client(crate::mail::https()).api(&project(d), &token, None)?;
    if result["name"] != d.project {
        return Err("Cloudflare Pages project unavailable.".into());
    }
    Ok(())
}
fn upload(
    d: &Destination,
    token: &str,
    files: &[File],
    client: &mut impl Transport,
) -> Result<String> {
    d.validate()?;
    let p = project(d);
    let response = client.api(&format!("{p}/upload-token"), token, None)?;
    let jwt = field(&response, "jwt", 8192)?;
    let mut manifest = BTreeMap::new();
    for f in files {
        let bytes = BASE64_STANDARD.encode(&f.data);
        let ext = f.path.rsplit('.').next().unwrap_or_default();
        let hash = blake3::hash(format!("{bytes}{ext}").as_bytes()).to_hex()[..32].to_owned();
        let payload =
            json!([{"key":hash,"value":bytes,"base64":true,"metadata":{"contentType":f.mime}}])
                .to_string();
        client.api(
            "/pages/assets/upload",
            jwt,
            Some(("application/json", payload.as_bytes())),
        )?;
        manifest.insert(format!("/{}", f.path), hash);
    }
    let boundary = format!("Koala{}", id());
    let mut body = String::new();
    for (name, s) in [
        ("manifest", json!(manifest).to_string()),
        ("branch", d.branch.clone()),
        ("commit_message", "Koala selected public posts".into()),
    ] {
        body.push_str(&format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{s}\r\n"
        ));
    }
    body.push_str(&format!("--{boundary}--\r\n"));
    let response = client.api(
        &format!("{p}/deployments"),
        token,
        Some((
            &format!("multipart/form-data; boundary={boundary}"),
            body.as_bytes(),
        )),
    )?;
    let key = field(&response, "id", 100)?;
    if !slug(key, 100) {
        return Err("Missing deployment ID.".into());
    }
    Ok(key.to_owned())
}
fn status(
    d: &Destination,
    token: &str,
    key: &str,
    files: &[File],
    client: &mut impl Transport,
) -> Result<Value> {
    if !slug(key, 100) {
        return Err("Invalid deployment ID.".into());
    }
    let deployment = client.api(&format!("{}/deployments/{key}", project(d)), token, None)?;
    let step = &deployment["latest_stage"];
    let mut result = json!({"deploymentId":key,"status":"deploying"});
    if matches!(step["status"].as_str(), Some("failure" | "canceled")) {
        result["status"] = json!("failed");
    } else if step["name"] == "deploy" && step["status"] == "success" {
        let url = deployment_url(field(&deployment, "url", 2048)?)?;
        for f in files {
            let path = url
                .join(&format!("/{}", f.path))
                .map_err(|_| "Invalid asset path.")?;
            if client.fetch(path.as_str(), f.data.len())? != f.data {
                return Err("Live files do not match the approved copy.".into());
            }
        }
        result["status"] = json!("published");
        result["url"] = json!(url.as_str());
    }
    Ok(result)
}
pub fn deploy(d: Destination, files: Vec<File>, key: Option<String>) -> Value {
    let mut client = Client(crate::mail::https());
    let token = match d.credential(None) {
        Ok(t) => t,
        Err(e) => return json!({"status":"failed","error":e,"deploymentId":key}),
    };
    let key = match key {
        Some(k) => k,
        None => match upload(&d, &token, &files, &mut client) {
            Ok(k) => k,
            Err(e) => return json!({"status":"failed","error":e}),
        },
    };
    status(&d, &token, &key, &files, &mut client)
        .unwrap_or_else(|e| json!({"deploymentId":key,"status":"verifying","error":e}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn example() -> Value {
        json!({"title":"Issue & news","posts":[{"id":"one","title":"<script>","published":true,"body":"approved","media":["photo"]},{"id":"two","title":"Draft","published":false,"body":"private"}],"media":[{"id":"photo","mime":"image/png","base64":BASE64_STANDARD.encode("example")},{"id":"unused","mime":"image/png","base64":BASE64_STANDARD.encode("private")}],"storage":"private"})
    }
    fn destination() -> Destination {
        Destination {
            account: "a".repeat(32),
            project: "sample".into(),
            branch: "main".into(),
            revision: "r1".into(),
        }
    }
    #[test]
    fn preview_uses_the_selected_bytes_only_and_links_require_a_completed_deployment() {
        let copy = bundle(&example(), &[json!("one")]).unwrap();
        let (html, assets) = copy.preview().unwrap();
        assert_eq!(html.as_bytes(), copy.files[0].data);
        assert!(!html.contains("private") && !html.contains("<script>"));
        let map: Value = serde_json::from_str(&assets).unwrap();
        assert_eq!(map.as_object().unwrap().len(), 1);
        let media = &copy.files[1];
        assert_eq!(map[&media.path][1], BASE64_STANDARD.encode(&media.data));
        let mut receipt = json!({"status":"verifying","deploymentId":"test-id","url":"https://abc.example.pages.dev/"});
        assert!(published_url(&receipt).is_none());
        assert_eq!(review_action(&receipt), Some("Check deployment"));
        assert_eq!(
            review_action(&json!({"status":"awaiting-review"})),
            Some("Publish selected posts")
        );
        assert_eq!(
            review_action(&json!({"status":"awaiting-review","deploymentId":"example"})),
            None
        );
        assert_eq!(review_action(&json!({"status":"deploying"})), None);
        receipt["status"] = json!("published");
        assert!(review_action(&receipt).is_none());
        assert_eq!(
            published_url(&receipt).unwrap(),
            "https://abc.example.pages.dev/"
        );
        for bad in [
            "https://pages.dev/",
            "https://example.pages.dev.example.org/",
            "https://user@example.pages.dev/",
            "https://example.pages.dev/share",
            "https://example.pages.dev/?q=1",
            "http://example.pages.dev",
        ] {
            receipt["url"] = json!(bad);
            assert!(published_url(&receipt).is_none());
        }
    }
    #[test]
    fn explicit_public_posts_only() {
        for list in [
            vec![],
            vec![json!("one"), json!("one")],
            vec![json!("two")],
            vec![json!("missing")],
        ] {
            assert!(bundle(&example(), &list).is_err());
        }
        let data = bundle(&example(), &[json!("one")]).unwrap();
        assert_eq!(data.files.len(), 2);
        let html = std::str::from_utf8(&data.files[0].data).unwrap();
        assert!(html.contains("&lt;script&gt;") && html.contains("Issue &amp; news"));
        assert!(!html.contains("private") && !html.contains("<script>"));
        assert_eq!(data.files[1].data, b"example");
        let mut malicious = example();
        malicious["media"][0]["mime"] = json!("text/html");
        assert!(bundle(&malicious, &[json!("one")]).is_err());
    }
    #[test]
    fn handoff_is_owner_bound_and_requires_unchanged_grants_and_source() {
        let folder = std::env::temp_dir().join(id());
        std::fs::create_dir(&folder).unwrap();
        let file = folder.join("public.json");
        std::fs::write(&file, example().to_string()).unwrap();
        let mut s = Store::default();
        s.connections = vec![
            Connection {
                id: "source".into(),
                folder: folder.display().to_string(),
                ..Default::default()
            },
            Connection {
                id: "cloud".into(),
                pages: Some(destination()),
                ..Default::default()
            },
        ];
        let p = Project {
            id: "owner".into(),
            connections: vec!["cloud".into(), "source".into()],
            tools: vec!["site_publishing".into()],
            ..Default::default()
        };
        s.projects.push(p.clone());
        s.projects.push(Project {
            id: "other".into(),
            ..p
        });
        let mut c = Chat {
            project: "owner".into(),
            id: "chat".into(),
            ..Default::default()
        };
        let a = json!({"tool":"site_publishing","action":"prepare","connectionId":"cloud","source":{"connectionId":"source","path":"public.json"},"selectedPostIds":["one"]});
        let scope = s.scoped(&c).unwrap();
        let run = |scope: &Scope, action: &Value| {
            engine::tool(scope, &s.connections, action, "owner").map(|v| v.0)
        };
        assert!(
            run(
                &scope,
                &json!({"tool":"site_publishing","action":"publish"})
            )
            .is_err()
        );
        let r = run(&scope, &a).unwrap();
        assert_eq!(r["status"], "awaiting-review");
        assert!(!r.to_string().contains("private"));
        let k = r["id"].as_str().unwrap();
        let status = json!({"tool":"site_publishing","action":"status","connectionId":"cloud","handoffId":k});
        assert!(run(&scope, &status).is_ok());
        c.events.push(json!({"action":a,"result":r}));
        s.chats.push(c.clone());
        assert!(s.review(k).is_ok());
        c.project = "other".into();
        assert!(run(&s.scoped(&c).unwrap(), &status).is_err());
        s.projects[0].connections.pop();
        assert!(s.review(k).is_err());
        s.projects[0].connections.push("source".into());
        s.connections[1].pages.as_mut().unwrap().revision = "changed".into();
        assert!(s.review(k).is_err());
        s.connections[1].pages = Some(destination());
        let mut modified = example();
        modified["posts"][0]["body"] = json!("different");
        std::fs::write(&file, modified.to_string()).unwrap();
        assert!(s.review(k).is_err());
        std::fs::remove_dir_all(folder).unwrap();
    }
    struct Mock {
        calls: usize,
        fail: bool,
        bad: bool,
        files: Vec<File>,
    }
    impl Transport for Mock {
        fn api(&mut self, path: &str, bearer: &str, body: Option<(&str, &[u8])>) -> Result<Value> {
            self.calls += 1;
            if path.ends_with("/upload-token") {
                assert_eq!(bearer, "test");
                return Ok(json!({"jwt":"ephemeral"}));
            }
            if path.ends_with("/upload") {
                assert_eq!(bearer, "ephemeral");
                if self.fail {
                    return Err("Rejected.".into());
                }
                let item: Value = serde_json::from_slice(body.unwrap().1).unwrap();
                assert_eq!(item[0]["key"].as_str().unwrap().len(), 32);
                assert!(!item.to_string().contains("private"));
                return Ok(json!({}));
            }
            if path.ends_with("/deployments") {
                let body = std::str::from_utf8(body.unwrap().1).unwrap();
                assert!(body.contains("/index.html") && body.contains("manifest"));
                return Ok(json!({"id":"d1"}));
            }
            assert!(path.ends_with("/deployments/d1"));
            Ok(
                json!({"latest_stage":{"name":"deploy","status":"success"},"url":"https://example.pages.dev/"}),
            )
        }
        fn fetch(&mut self, url: &str, _: usize) -> Result<Vec<u8>> {
            if self.bad {
                return Ok(vec![]);
            }
            Ok(self
                .files
                .iter()
                .find(|f| url.ends_with(&f.path))
                .unwrap()
                .data
                .clone())
        }
    }
    #[test]
    fn deploy_requires_successful_upload_and_exact_live_bytes() {
        let d = destination();
        let files = bundle(&example(), &[json!("one")]).unwrap().files;
        let mut client = Mock {
            calls: 0,
            fail: true,
            bad: true,
            files: files.clone(),
        };
        assert!(upload(&d, "test", &files, &mut client).is_err());
        assert_eq!(client.calls, 2);
        client.fail = false;
        let key = upload(&d, "test", &files, &mut client).unwrap();
        assert!(status(&d, "test", &key, &files, &mut client).is_err());
        client.bad = false;
        assert_eq!(
            status(&d, "test", &key, &files, &mut client).unwrap()["status"],
            "published"
        );
    }
}
