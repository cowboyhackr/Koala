use super::*;
#[path = "shared_code.rs"]
mod shared_code;
#[path = "shared_messages.rs"]
mod shared_messages;
#[path = "shared_runs.rs"]
mod shared_runs;
use base64::{Engine, engine::general_purpose::STANDARD};
use rustls::{
    ServerConfig, ServerConnection, StreamOwned,
    pki_types::{CertificateDer, PrivatePkcs8KeyDer},
};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::{Ipv4Addr, TcpListener},
    sync::{Arc, RwLock, atomic::AtomicBool},
};
use widgets::*;

pub struct Share {
    pub url: String,
    pub password: String,
    pub fingerprint: String,
    selected: Vec<String>,
    files: shared_code::Files,
    editable: Vec<String>,
    send_grants: HashMap<String, String>,
    create_grants: HashMap<String, String>,
    run_grants: HashMap<String, shared_runs::RunGrant>,
    queue: std::sync::mpsc::Receiver<Edit>,
    live: Arc<AtomicBool>,
    docs: Arc<RwLock<Vec<Document>>>,
}
struct Document {
    path: String,
    title: String,
    content: String,
    edit: Option<String>,
    revision: String,
    retry: bool,
    send: Option<String>,
}
fn draft_path(path: &str) -> bool {
    path.starts_with("/chat/") || path.starts_with("/page/") || project_kind(path).is_some()
}
impl Document {
    fn new(path: String, title: String, content: String, edit: Option<String>) -> Self {
        let mut digest = Sha256::new();
        for field in [&path, &title, &content].into_iter().chain(edit.iter()) {
            digest.update((field.len() as u64).to_be_bytes());
            digest.update(field.as_bytes());
        }
        let revision = STANDARD.encode(digest.finalize());
        Self {
            path,
            title,
            content,
            edit,
            revision,
            retry: false,
            send: None,
        }
    }
}
impl Drop for Share {
    fn drop(&mut self) {
        self.live.store(false, Ordering::Release);
        if let Ok(mut docs) = self.docs.write() {
            docs.clear();
        }
    }
}
fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}
fn scope_key(kind: &str, id: &str, owner: &str) -> String {
    let digest = Sha256::digest(json!([kind, id, owner]).to_string().as_bytes());
    format!(
        "{kind}/{}",
        base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(digest)
    )
}
fn chat_key(c: &Chat) -> String {
    scope_key("chat", &c.id, &c.project)
}
fn page_key(p: &Page) -> String {
    scope_key("page", &p.id, &p.owner)
}
fn share_chat(c: &Chat) -> bool {
    !c.id.is_empty() && c.project != REFLECTION && !c.archived && c.agent.is_empty()
}
fn shared_projects(s: &Store) -> impl Iterator<Item = &Project> {
    s.projects
        .iter()
        .filter(|p| !p.id.is_empty() && p.id != REFLECTION)
}
// Only disambiguate duplicate names on the Mac. A client must not learn
// whether other projects with an identical title exist in the workspace.
fn local_project_label(s: &Store, p: &Project) -> String {
    if shared_projects(s).any(|other| other.id != p.id && other.name == p.name) {
        let fingerprint = blake3::hash(p.id.as_bytes()).to_hex();
        format!("{} · {}", p.name, &fingerprint[..8])
    } else {
        p.name.clone()
    }
}
fn project_key(kind: &str, p: &Project) -> String {
    scope_key(kind, &p.id, if p.code { "code" } else { "chat" })
}
fn project_kind(path: &str) -> Option<&'static str> {
    ["context", "memory"]
        .into_iter()
        .find(|kind| path.starts_with(&format!("/{kind}/")))
}
fn project_label(kind: &str) -> &'static str {
    if kind == "context" {
        "Context"
    } else {
        "Memory"
    }
}
fn share_page(s: &Store, p: &Page) -> bool {
    !p.id.is_empty()
        && !p.private_tree
        && p.assets.is_empty()
        && p.owner != REFLECTION
        && s.agents.iter().all(|a| a.id != p.owner)
        && (s.projects.iter().any(|project| project.id == p.owner)
            || s.chats.iter().any(|c| c.id == p.owner && share_chat(c)))
}
fn documents(s: &Store, allowed: &[String], editable: &[String]) -> Vec<Document> {
    let mut docs = vec![];
    for c in s
        .chats
        .iter()
        .filter(|c| share_chat(c) && allowed.contains(&chat_key(c)))
    {
        let mut content = String::new();
        for m in &c.messages {
            if !m.incomplete && matches!(m.role.as_str(), "assistant" | "user") {
                shared_messages::append(&mut content, &m.role, &m.content);
            }
        }
        let retry = c.pending_browser_message() && !c.error.is_empty();
        if c.pending_browser_message() {
            // Never send a model error, request body, or connection detail to a browser.
            content.push_str(if retry {
                "<p role='alert'>Reply failed.</p>"
            } else {
                "<p role='status'>Message sent.</p>"
            });
        }
        let mut doc = Document::new(
            format!("/{}", chat_key(c)),
            c.title.clone(),
            content,
            editable.contains(&chat_key(c)).then(|| c.draft.clone()),
        );
        doc.retry = retry;
        docs.push(doc);
    }
    for p in s
        .pages
        .iter()
        .filter(|p| share_page(s, p) && allowed.contains(&page_key(p)))
    {
        let child = format!(
            "<meta http-equiv=\"Content-Security-Policy\" content=\"connect-src 'none'\">{}",
            p.html
        );
        let content = format!(
            "<iframe sandbox='allow-scripts' referrerpolicy='no-referrer' title=\"{}\" srcdoc=\"{}\"></iframe>",
            escape(&p.title),
            escape(&child)
        );
        docs.push(Document::new(
            format!("/{}", page_key(p)),
            p.title.clone(),
            content,
            editable.contains(&page_key(p)).then(|| p.html.clone()),
        ));
    }
    for project in shared_projects(s) {
        for (kind, value) in [("context", &project.context), ("memory", &project.memory)] {
            let key = project_key(kind, project);
            if !allowed.contains(&key) {
                continue;
            }
            let edit = editable.contains(&key);
            let body = if edit {
                String::new()
            } else {
                format!("<p>{}</p>", escape(value))
            };
            docs.push(Document::new(
                format!("/{key}"),
                format!("{} · {}", project.name, project_label(kind)),
                body,
                edit.then(|| value.clone()),
            ));
        }
    }
    shared_runs::documents(s, allowed, &mut docs);
    docs
}
enum Submission {
    Send(String),
    Retry(String),
}
struct Edit {
    send: Option<Submission>,
    path: String,
    version: String,
    title: String,
    text: String,
    expires: Instant,
    confirm: std::sync::mpsc::Sender<bool>,
}
fn version(path: &str, title: &str, value: &str) -> String {
    let part = |field: &str, v: &str| engine::version(&json!([path, field, v]).to_string());
    format!("{}.{}", part("title", title), part("text", value))
}
fn new_chat_form(p: &Project, grant: &str) -> Document {
    let mut d = Document::new(
        format!("/{}", project_key("compose", p)),
        format!("{} · New chat", p.name),
        String::new(),
        Some(String::new()),
    );
    d.revision = version(&d.path, &d.title, grant);
    d
}
fn form(d: &Document) -> String {
    let Some(value) = &d.edit else {
        return String::new();
    };
    if d.path.starts_with("/compose/") {
        return format!(
            "<form method='post' action='{}'><input type='hidden' name='version' value='{}'><label>Title<input name='title' required maxlength='160'></label><label>Draft<textarea name='text' rows='12'></textarea></label><button>Create chat</button></form>",
            escape(&d.path),
            escape(&d.revision)
        );
    }
    if let Some(kind) = project_kind(&d.path) {
        return format!(
            "<form method='post' action='{}'><input type='hidden' name='version' value='{}'><input type='hidden' name='title' value=\"{}\"><label>{}<textarea name='text' rows='16'>\n{}</textarea></label><button>Save changes</button></form>",
            escape(&d.path),
            version(&d.path, &d.title, value),
            escape(&d.title),
            project_label(kind),
            escape(value)
        );
    }
    let send = d
        .send
        .as_ref()
        .map(|token| {
            let mut buttons = format!(
                "<button type='submit' name='send' value='{}'>Send message</button>",
                escape(token)
            );
            if d.retry {
                buttons.push_str(&format!(
                    "<button type='submit' name='retry_reply' value='{}'>Retry reply</button>",
                    escape(token)
                ));
            }
            buttons
        })
        .unwrap_or_default();
    let label = if d.path.starts_with("/chat/") {
        "Draft"
    } else {
        "HTML"
    };
    format!(
        "<form method='post' action='{}'><input type='hidden' name='version' value='{}'><label>Title<input name='title' required maxlength='160' value=\"{}\"></label><label>{label}<textarea name='text' rows='12'>\n{}</textarea></label><button>Save changes</button>{send}</form>",
        escape(&d.path),
        version(&d.path, &d.title, value),
        escape(&d.title),
        escape(value)
    )
}
fn single<'a>(request: &'a str, name: &str) -> Option<&'a str> {
    let mut headers = request
        .lines()
        .skip(1)
        .filter_map(|line| line.split_once(':'))
        .filter(|(h, _)| h.eq_ignore_ascii_case(name));
    let (_, v) = headers.next()?;
    if headers.next().is_some() {
        None
    } else {
        Some(v.trim())
    }
}
fn submit(request: &str, host: &str, login: &str, mut reader: impl Read) -> Option<EditFields> {
    if !valid(request, host, login)
        || single(request, "Origin")? != format!("https://{host}")
        || single(request, "Content-Type")? != "application/x-www-form-urlencoded"
        || request.lines().any(|l| {
            l.split_once(':')
                .is_some_and(|(h, _)| h.trim().eq_ignore_ascii_case("Transfer-Encoding"))
        })
    {
        return None;
    }
    let path = request
        .lines()
        .next()?
        .strip_prefix("POST ")?
        .strip_suffix(" HTTP/1.1")?;
    if !path.starts_with("/chat/")
        && !path.starts_with("/file-request/")
        && !path.starts_with("/agent/")
        && !path.starts_with("/compose/")
        && !path.starts_with("/page/")
        && project_kind(path).is_none()
    {
        return None;
    }
    let size = single(request, "Content-Length")?.parse::<usize>().ok()?;
    if size > 3_200_000 || path.starts_with("/file-request/") && size > 4096 {
        return None;
    }
    let mut bytes = vec![0; size];
    reader.read_exact(&mut bytes).ok()?;
    let mut fields = HashMap::new();
    for (k, v) in url::form_urlencoded::parse(&bytes) {
        if !matches!(
            k.as_ref(),
            "title" | "version" | "text" | "send" | "retry_reply"
        ) || fields.insert(k, v.into_owned()).is_some()
        {
            return None;
        }
    }
    if path.starts_with("/file-request/") {
        let text = fields.remove("text")?;
        let version = fields.remove("version")?;
        if !fields.is_empty()
            || !shared_code::request_path(&text)
            || uuid::Uuid::parse_str(&version).ok()?.to_string() != version
        {
            return None;
        }
        return Some(EditFields {
            path: path.into(),
            title: String::new(),
            text,
            version,
            send: None,
        });
    }
    if path.starts_with("/agent/") {
        let token = fields.remove("version")?;
        if !fields.is_empty() || uuid::Uuid::parse_str(&token).ok()?.to_string() != token {
            return None;
        }
        return Some(EditFields {
            path: path.into(),
            title: String::new(),
            text: String::new(),
            send: None,
            version: token,
        });
    }
    let title = fields.remove("title")?.trim().to_owned();
    let text = fields.remove("text")?.replace("\r\n", "\n");
    if title.is_empty()
        || title.chars().count()
            > if project_kind(path).is_some() {
                512
            } else {
                160
            }
        || title.chars().any(char::is_control)
        || text.contains('\0')
        || text.len()
            > if path.starts_with("/chat/") || path.starts_with("/compose/") {
                131072
            } else {
                1048576
            }
        || path.starts_with("/page/") && (!text.contains('<') || text.trim().is_empty())
    {
        return None;
    }
    let token_ok = |v: &str| {
        path.starts_with("/chat/") && v.len() == 64 && v.bytes().all(|b| b.is_ascii_hexdigit())
    };
    let send = match (fields.remove("send"), fields.remove("retry_reply")) {
        (None, None) => None,
        (Some(token), None) if token_ok(&token) && !text.trim().is_empty() => {
            Some(Submission::Send(token))
        }
        (None, Some(token)) if token_ok(&token) => Some(Submission::Retry(token)),
        _ => return None,
    };
    Some(EditFields {
        send,
        path: path.to_string(),
        version: fields.remove("version")?,
        title,
        text,
    })
}
struct EditFields {
    send: Option<Submission>,
    path: String,
    version: String,
    title: String,
    text: String,
}
fn post(
    request: &str,
    host: &str,
    login: &str,
    reader: impl Read,
    queue: &std::sync::mpsc::SyncSender<Edit>,
) -> String {
    if let Some(fields) = submit(request, host, login, reader) {
        // Acknowledge only the fields the editor submitted. A concurrent Mac
        // change to an untouched field must still conflict with a later edit.
        let receipt = (single(request, "X-Koala-Save") == Some("draft")
            && fields.send.is_none()
            && draft_path(&fields.path))
        .then(|| version(&fields.path, &fields.title, &fields.text));
        let (tx, rx) = std::sync::mpsc::channel();
        if queue
            .try_send(Edit {
                send: fields.send,
                path: fields.path,
                version: fields.version,
                title: fields.title,
                text: fields.text,
                expires: Instant::now() + Duration::from_secs(2),
                confirm: tx,
            })
            .is_ok()
            && rx.recv_timeout(Duration::from_secs(3)).unwrap_or(false)
        {
            if let Some(receipt) = receipt {
                return format!(
                    "HTTP/1.1 204 No Content\r\nX-Koala-Version: {receipt}\r\nCache-Control: no-store\r\nConnection: close\r\n\r\n"
                );
            }
            return "HTTP/1.1 303 See Other\r\nLocation: /\r\nCache-Control: no-store\r\nContent-Length: 0\r\nConnection: close\r\n\r\n".into();
        }
    }
    if request.starts_with("POST /agent/") {
        return "HTTP/1.1 409 Conflict\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nCheck run status and permission in Koala before trying again.".into();
    }
    "HTTP/1.1 409 Conflict\r\nContent-Type: text/plain; charset=utf-8\r\nCache-Control: no-store\r\nConnection: close\r\n\r\nCould not save. Reload and check editing access.".into()
}
// Recheck the live selection and version in the GPUI thread before persisting.
// The listener cannot invoke model, script, terminal, file or account services.
fn apply_edit(s: &mut Store, edit: &Edit, selected: &[String], editable: &[String]) -> bool {
    if Instant::now() >= edit.expires {
        return false;
    }
    let Some(key) = edit.path.strip_prefix('/') else {
        return false;
    };
    if !selected.iter().any(|k| k == key) || !editable.iter().any(|k| k == key) {
        return false;
    }
    if let Some(kind) = project_kind(&edit.path) {
        if edit.send.is_some() {
            return false;
        }
        let Some(project) = s
            .projects
            .iter_mut()
            .find(|p| !p.id.is_empty() && p.id != REFLECTION && project_key(kind, p) == key)
        else {
            return false;
        };
        let title = format!("{} · {}", project.name, project_label(kind));
        let field = if kind == "context" {
            &mut project.context
        } else {
            &mut project.memory
        };
        if edit.title != title || version(&edit.path, &title, field) != edit.version {
            return false;
        }
        field.clone_from(&edit.text);
        return true;
    }
    let target = if key.starts_with("chat/") {
        s.chats
            .iter_mut()
            .find(|c| share_chat(c) && chat_key(c) == key)
            .map(|c| (&mut c.title, &mut c.draft))
    } else if key.starts_with("page/") {
        s.pages
            .iter()
            .position(|p| share_page(s, p) && page_key(p) == key)
            .map(|i| {
                let p = &mut s.pages[i];
                (&mut p.title, &mut p.html)
            })
    } else {
        None
    };
    let Some((title, body)) = target else {
        return false;
    };
    let now = version(&edit.path, title, body);
    if now == edit.version {
        title.clone_from(&edit.title);
        body.clone_from(&edit.text);
        return true;
    }
    // Each fingerprint binds the document, field and original value. Resolve
    // both decisions before applying either field, including in-memory tests.
    let submitted = version(&edit.path, &edit.title, &edit.text);
    let Some((base_title, base_body)) = edit.version.split_once('.') else {
        return false;
    };
    let Some((mac_title, mac_body)) = now.split_once('.') else {
        return false;
    };
    let Some((remote_title, remote_body)) = submitted.split_once('.') else {
        return false;
    };
    if now == submitted
        || mac_title != remote_title && ![mac_title, remote_title].contains(&base_title)
        || mac_body != remote_body && ![mac_body, remote_body].contains(&base_body)
    {
        return false;
    }
    if remote_title != base_title {
        title.clone_from(&edit.title);
    }
    if remote_body != base_body {
        body.clone_from(&edit.text);
    }
    true
}
enum Accepted {
    Saved,
    Created(String),
    Message(String),
}
impl Share {
    // Apply only to a disposable copy. Save the accepted user turn before starting inference.
    fn prepare(&self, s: &mut Store, edit: &Edit) -> Option<Accepted> {
        if edit.path.starts_with("/compose/") {
            if edit.send.is_some() || Instant::now() >= edit.expires {
                return None;
            }
            let key = edit.path.strip_prefix('/')?;
            let grant = self.create_grants.get(key)?;
            let p = shared_projects(s).find(|p| project_key("compose", p) == key)?;
            if !self.selected.iter().any(|id| id == key)
                || edit.version != new_chat_form(p, grant).revision
            {
                return None;
            }
            let project = p.id.clone();
            // A browser-created draft must not replace the Mac's active editor or run.
            let current = std::mem::take(&mut s.current);
            let active = std::mem::take(&mut s.project);
            s.new_chat(project, String::new());
            s.current = current;
            s.project = active;
            let chat = &mut s.chats[0];
            chat.title.clone_from(&edit.title);
            chat.draft.clone_from(&edit.text);
            chat.unread = true;
            return Some(Accepted::Created(chat_key(chat)));
        }
        let retry = matches!(edit.send, Some(Submission::Retry(_)));
        if let Some(Submission::Send(submitted) | Submission::Retry(submitted)) = &edit.send {
            let key = edit.path.strip_prefix('/')?.to_string();
            if !self.selected.contains(&key)
                || !self.editable.contains(&key)
                || s.model.is_empty()
                || !retry && edit.text.trim().is_empty()
            {
                return None;
            }
            let doc = documents(s, std::slice::from_ref(&key), std::slice::from_ref(&key)).pop()?;
            if retry && !doc.retry
                || self.token(s, &doc).as_ref() != Some(submitted)
                || version(&doc.path, &doc.title, doc.edit.as_deref()?) != edit.version
            {
                return None;
            }
        }
        if !apply_edit(s, edit, &self.selected, &self.editable) {
            return None;
        }
        if edit.send.is_none() {
            return Some(Accepted::Saved);
        }
        let key = edit.path.strip_prefix('/')?;
        let c = s
            .chats
            .iter_mut()
            .find(|c| share_chat(c) && chat_key(c) == key)?;
        c.updated = now();
        c.error.clear();
        if !retry {
            let mut message = Message::new("user", edit.text.trim().into());
            message.from_browser = true;
            c.messages.push(message);
            c.draft.clear();
        }
        let chat = c.id.clone();
        let c = s.chats.iter().find(|c| c.id == chat)?;
        let scope = s.shared_scope(c).ok()?;
        s.scoped_request(c, &scope).ok()?;
        Some(Accepted::Message(chat))
    }
}
impl Desktop {
    pub fn apply_remote(&mut self, cx: &mut Context<Self>) {
        let Some(share) = &self.share else { return };
        let Ok(edit) = share.queue.try_recv() else {
            return;
        };
        let target = edit
            .path
            .strip_prefix('/')
            .and_then(|key| self.data.chats.iter().find(|c| chat_key(c) == key));
        let current = target.is_some_and(|c| c.id == self.data.current);
        let busy = !self.recovery.failure.is_empty()
            || self.modal.is_some()
            || self.panel.overlay.is_some()
            || self.editor.marked.is_some()
            || target.is_some_and(|c| self.jobs.contains_key(&c.id));
        if busy
            || (edit.send.is_some()
                && (!self.model_online()
                    || self.jobs.len() >= self.data.ext.inference.parallel.clamp(1, 4) as usize))
        {
            let _ = edit.confirm.send(false);
            return;
        }
        if edit.path.starts_with("/file-request/") {
            let ok = self
                .share
                .as_mut()
                .is_some_and(|service| service.receive_file_request(&edit, &self.data));
            let _ = edit.confirm.send(ok);
            if ok {
                cx.notify();
            }
            return;
        }
        if edit.path.starts_with("/agent/") {
            let ok = self.accept_run_request(&edit, cx);
            let _ = edit.confirm.send(ok);
            return;
        }
        let mut next = self.data.clone();
        let Some(send) = share.prepare(&mut next, &edit) else {
            let _ = edit.confirm.send(false);
            return;
        };
        if !self.profile.as_ref().is_some_and(|p| p.save(&next).is_ok()) {
            let _ = edit.confirm.send(false);
            return;
        }
        self.data = next;
        if let Some(share) = &mut self.share {
            if edit.send.is_some()
                && let Some(key) = edit.path.strip_prefix('/')
            {
                share.send_grants.insert(key.into(), crate::store::id());
            }
            if let Accepted::Created(key) = &send {
                // Consume the grant only after the profile save succeeds.
                share.selected.retain(|k| edit.path[1..] != **k);
                share.selected.push(key.clone());
                share.editable.push(key.clone());
            }
            share.refresh(&self.data);
        }
        if current
            && matches!(
                self.view,
                View::Files | View::Page | View::Chat | View::Workspace
            )
        {
            if self.editor.key == "prompt" {
                self.load_draft();
            } else if let Some(c) = self.data.chat() {
                self.put("prompt", c.draft.clone());
            }
        }
        let _ = edit.confirm.send(true);
        if let Accepted::Message(chat) = send
            && let Err(reason) = self.start_turn(chat.clone(), true, cx)
        {
            if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == chat) {
                c.error = reason.clone();
                c.events
                    .push(json!({"error":reason,"phase":"setup","time":now()}));
            }
            self.error = reason;
            self.persist();
        }
        cx.notify();
    }
}
fn valid(request: &str, host: &str, login: &str) -> bool {
    let mut h = None;
    let mut auth = None;
    for line in request.lines().skip(1).filter(|l| !l.is_empty()) {
        let Some((k, value)) = line.split_once(':') else {
            return false;
        };
        if k.eq_ignore_ascii_case("origin") && value.trim() != format!("https://{host}") {
            return false;
        }
        if k.eq_ignore_ascii_case("host") && h.replace(value.trim()).is_some() {
            return false;
        }
        if k.eq_ignore_ascii_case("authorization") && auth.replace(value.trim()).is_some() {
            return false;
        }
        if k.eq_ignore_ascii_case("sec-fetch-site")
            && !matches!(value.trim(), "same-origin" | "none")
        {
            return false;
        }
    }
    if h != Some(host) {
        return false;
    }
    let Some(actual) = auth.and_then(|v| v.strip_prefix("Basic ")) else {
        return false;
    };
    actual.len() == login.len()
        && actual
            .bytes()
            .zip(login.bytes())
            .fold(0, |d, (a, b)| d | (a ^ b))
            == 0
}
fn revision(path: &str, docs: &[Document]) -> Option<String> {
    if path == "/" {
        let index = docs.iter().map(|d| (&d.path, &d.title)).collect::<Vec<_>>();
        Some(engine::version(&json!(index).to_string()))
    } else {
        docs.iter()
            .find(|d| d.path == path)
            .map(|d| d.revision.clone())
    }
}
fn response(request: &str, host: &str, login: &str, docs: &[Document]) -> String {
    let mut updates = String::new();
    let (status, body) = if !valid(request, host, login) {
        (
            "401 Unauthorized\r\nWWW-Authenticate: Basic realm=\"Koala\"",
            "".to_owned(),
        )
    } else {
        let path = match request
            .lines()
            .next()
            .unwrap_or_default()
            .split_whitespace()
            .collect::<Vec<_>>()
            .as_slice()
        {
            ["GET", path, "HTTP/1.1"] => *path,
            _ => "",
        };
        if let Some(resource) = path.strip_prefix("/bridge/events") {
            // Send one revision and let EventSource reconnect. No idle
            // connection may block the single TLS listener or an edit.
            let value = revision(resource, docs);
            let document = docs.iter().find(|d| d.path == resource && d.edit.is_some());
            let editable = document.is_some();
            let field_version = document.filter(|d| draft_path(&d.path)).and_then(|d| {
                d.edit
                    .as_ref()
                    .map(|text| version(resource, &d.title, text))
            });
            let event = format!(
                "retry: 3000\ndata: {}\n\n",
                json!({"kind":"workspace","revision":value,"editable":editable,"version":field_version})
            );
            return format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nCross-Origin-Resource-Policy: same-origin\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{event}",
                event.len()
            );
        }
        if let Some(rev) = revision(path, docs) {
            updates =
                include_str!("../../platform/shared-updates.html").replace("{REVISION}", &rev);
        }
        if path == "/" {
            (
                "200 OK",
                "<h1>Workspace</h1>".to_owned()
                    + &docs
                        .iter()
                        .map(|d| {
                            format!(
                                "<p><a href=\"{}\">{}</a></p>",
                                escape(&d.path),
                                escape(&d.title)
                            )
                        })
                        .collect::<String>(),
            )
        } else if let Some(d) = docs.iter().find(|d| d.path == path) {
            (
                "200 OK",
                format!(
                    "<a href='/'>Workspace</a><h1>{}</h1>{}{}",
                    escape(&d.title),
                    d.content,
                    form(d)
                ),
            )
        } else {
            ("404 Not Found", String::new())
        }
    };
    let html = format!(
        "<!doctype html><meta charset=utf-8><meta name=viewport content='width=device-width,initial-scale=1'><title>Koala</title><style>body{{max-width:860px;margin:32px auto;padding:0 18px;font:16px/1.55 system-ui}}p,pre{{white-space:pre-wrap;overflow-wrap:anywhere}}aside{{padding:12px;border-radius:10px;background:#f7f7f8}}aside button{{font-size:14px}}button:disabled{{opacity:.6}}article{{margin-top:28px}}form{{display:grid;gap:16px;margin:24px 0}}input,textarea,button{{box-sizing:border-box;font:inherit;display:block;padding:10px;border-radius:8px;border:1px solid #c9cdd2}}input,textarea{{width:100%}}button{{width:fit-content;background:#202124;color:white}}iframe{{border:0;width:100%;height:80vh}}{}</style>{body}{updates}",
        shared_messages::STYLE
    );
    format!(
        "HTTP/1.1 {status}\r\nContent-Type: text/html; charset=utf-8\r\nCache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\nContent-Security-Policy: default-src 'none'; connect-src 'self'; img-src data: blob:; font-src data:; style-src 'unsafe-inline'; script-src 'unsafe-inline'; frame-src about:; frame-ancestors 'none'; form-action 'self'; base-uri 'none'\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{html}",
        html.len()
    )
}
fn local_address() -> Result<Ipv4Addr> {
    #[cfg(target_os = "macos")]
    {
        let data = std::process::Command::new("/sbin/ifconfig")
            .arg("-a")
            .output()
            .map_err(|e| e.to_string())?;
        let mut local = false;
        for line in String::from_utf8_lossy(&data.stdout).lines() {
            if !line.starts_with(char::is_whitespace) {
                local = line.starts_with("en") && line.contains("UP");
            }
            if local
                && let Some(ip) = line
                    .trim()
                    .strip_prefix("inet ")
                    .and_then(|s| s.split_whitespace().next())
                    .and_then(|s| s.parse::<Ipv4Addr>().ok())
                    .filter(Ipv4Addr::is_private)
            {
                return Ok(ip);
            }
        }
    }
    Err("Connect to a private local network.".into())
}
// The macOS native TLS server imports the identity into a temporary
// keychain. Keep each sharing session's identity entirely in memory.
fn sharing_tls(ip: Ipv4Addr) -> Result<(Arc<ServerConfig>, CertificateDer<'static>)> {
    let pair = rcgen::generate_simple_self_signed(vec![ip.to_string()])
        .map_err(|_| "Cannot generate a certificate.")?;
    let cert = pair.cert.der().clone();
    let key = PrivatePkcs8KeyDer::from(pair.signing_key.serialize_der());
    let config = ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .map_err(|_| "Cannot configure TLS.")?
    .with_no_client_auth()
    .with_single_cert(vec![cert.clone()], key.into())
    .map_err(|_| "Cannot start TLS.")?;
    Ok((Arc::new(config), cert))
}

#[cfg(all(test, unix))]
#[::core::prelude::v1::test]
fn sharing_accepts_a_client_pinned_to_this_sessions_certificate() {
    use rustls::{ClientConfig, ClientConnection, RootCertStore};
    use std::os::unix::net::UnixStream;
    let ip = Ipv4Addr::LOCALHOST;
    let (config, cert) = sharing_tls(ip).unwrap();
    assert_ne!(cert, sharing_tls(ip).unwrap().1);
    let mut roots = RootCertStore::empty();
    roots.add(cert).unwrap();
    let client = ClientConfig::builder_with_provider(Arc::new(
        rustls::crypto::aws_lc_rs::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_root_certificates(roots)
    .with_no_client_auth();
    let (a, b) = UnixStream::pair().unwrap();
    for socket in [&a, &b] {
        socket
            .set_read_timeout(Some(Duration::from_secs(3)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(3)))
            .unwrap();
    }
    let worker = std::thread::spawn(move || {
        let mut server = StreamOwned::new(ServerConnection::new(config).unwrap(), a);
        let mut request = [0; 4];
        server.read_exact(&mut request).unwrap();
        assert_eq!(&request, b"ping");
        server.write_all(b"pong").unwrap();
        server.conn.send_close_notify();
        server.flush().unwrap();
    });
    let session = ClientConnection::new(Arc::new(client), ip.into()).unwrap();
    let mut io = StreamOwned::new(session, b);
    io.write_all(b"ping").unwrap();
    let mut reply = Vec::new();
    io.read_to_end(&mut reply).unwrap();
    assert_eq!(reply, b"pong");
    worker.join().unwrap();
}

impl Share {
    pub fn start() -> Result<Self> {
        if cfg!(any(test, feature = "snapshots")) {
            return Err("Sharing is disabled in tests.".into());
        }
        let ip = local_address()?;
        let (tls, cert) = sharing_tls(ip)?;
        let fingerprint = Sha256::digest(&cert)
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<Vec<_>>()
            .join(":");
        let listener = TcpListener::bind((ip, 0)).map_err(|e| e.to_string())?;
        listener.set_nonblocking(true).map_err(|e| e.to_string())?;
        let host = listener
            .local_addr()
            .map_err(|e| e.to_string())?
            .to_string();
        let live = Arc::new(AtomicBool::new(true));
        let docs = Arc::new(RwLock::new(Vec::<Document>::new()));
        let password = uuid::Uuid::new_v4().simple().to_string();
        let login = STANDARD.encode(format!("koala:{password}"));
        let (sender, queue) = std::sync::mpsc::sync_channel(1);
        let share = Self {
            url: format!("https://{host}/"),
            password,
            fingerprint,
            selected: vec![],
            files: Default::default(),
            editable: vec![],
            send_grants: HashMap::new(),
            create_grants: HashMap::new(),
            run_grants: HashMap::new(),
            queue,
            live: live.clone(),
            docs: docs.clone(),
        };
        std::thread::spawn(move || {
            while live.load(Ordering::Acquire) {
                let Ok((stream, peer)) = listener.accept() else {
                    std::thread::sleep(Duration::from_millis(100));
                    continue;
                };
                if !matches!(peer.ip(),std::net::IpAddr::V4(addr) if addr.is_private()) {
                    continue;
                }
                let timeout = Some(Duration::from_secs(3));
                if stream.set_write_timeout(timeout).is_err()
                    || stream.set_read_timeout(timeout).is_err()
                {
                    continue;
                }
                let Ok(session) = ServerConnection::new(tls.clone()) else {
                    continue;
                };
                let mut io = StreamOwned::new(session, stream);
                let mut request = String::new();
                let mut reader = BufReader::new(&mut io);
                let mut header = Read::by_ref(&mut reader).take(16384);
                while let Ok(n) = header.read_line(&mut request) {
                    if n == 0 || request.ends_with("\r\n\r\n") {
                        break;
                    }
                }
                if !request.ends_with("\r\n\r\n") {
                    continue;
                }
                let text = if request.starts_with("POST ") {
                    post(&request, &host, &login, reader, &sender)
                } else {
                    let Ok(state) = docs.read() else { break };
                    response(&request, &host, &login, &state)
                };
                if live.load(Ordering::Acquire) {
                    let _ = io.write_all(text.as_bytes());
                    io.conn.send_close_notify();
                    let _ = io.flush();
                }
            }
        });
        Ok(share)
    }
    fn token(&self, s: &Store, doc: &Document) -> Option<String> {
        let key = doc.path.strip_prefix('/')?;
        if doc.edit.is_none() || !key.starts_with("chat/") {
            return None;
        }
        let grant = self.send_grants.get(key)?;
        // Reject stale forms after a message, model change or permission change.
        let binding = json!([
            grant,
            doc.path,
            doc.revision,
            s.server,
            s.model_connection,
            s.model
        ]);
        Some(
            blake3::hash(binding.to_string().as_bytes())
                .to_hex()
                .to_string(),
        )
    }
    pub fn toggle_send(&mut self, key: &str, s: &Store) {
        if self.editable.iter().any(|k| k == key)
            && s.chats.iter().any(|c| share_chat(c) && chat_key(c) == key)
            && self.send_grants.remove(key).is_none()
        {
            self.send_grants.insert(key.into(), crate::store::id());
        }
        self.refresh(s);
    }
    pub fn refresh(&mut self, s: &Store) {
        self.files.retain(s, &self.selected);
        if self.selected.is_empty()
            && self.files.is_empty()
            && self.docs.read().is_ok_and(|d| d.is_empty())
        {
            return;
        }
        let mut next = documents(s, &self.selected, &self.editable);
        self.files.append(&mut next);
        shared_runs::update_grants(self, s, &mut next);
        for p in shared_projects(s) {
            let key = project_key("compose", p);
            if self.selected.contains(&key) {
                let grant = self
                    .create_grants
                    .entry(key)
                    .or_insert_with(crate::store::id);
                next.push(new_chat_form(p, grant));
            }
        }
        self.selected
            .retain(|k| next.iter().any(|d| d.path[1..] == *k));
        self.create_grants.retain(|k, _| self.selected.contains(k));
        self.editable.retain(|k| self.selected.contains(k));
        self.send_grants
            .retain(|key, _| self.editable.contains(key));
        for doc in &mut next {
            if let Some(token) = self.token(s, doc) {
                doc.revision = token.clone();
                doc.send = Some(token);
            }
        }
        if let Ok(mut docs) = self.docs.write() {
            *docs = next;
        }
    }
    pub fn toggle_write(&mut self, id: &str, s: &Store) {
        if id.starts_with("agent/") || id.starts_with("answer/") || id.starts_with("compose/") {
            return;
        }
        if !self.selected.iter().any(|k| k == id) {
            return;
        }
        if self.editable.iter().any(|k| k == id) {
            self.editable.retain(|k| k != id)
        } else {
            self.editable.push(id.to_owned())
        }
        self.refresh(s);
    }
    pub fn toggle(&mut self, id: &str, s: &Store) {
        if self.selected.iter().any(|k| k == id) {
            self.editable.retain(|k| k != id);
            self.selected.retain(|k| k != id)
        } else {
            self.selected.push(id.to_owned())
        }
        self.refresh(s);
    }
}
impl Desktop {
    pub(super) fn start_network(&mut self) {
        if !self.recovery.failure.is_empty() {
            self.panel.network_error = "Save or recover your changes before sharing.".into();
            return;
        }
        if self.share.is_some() {
            return;
        }
        match Share::start() {
            Ok(session) => {
                self.share = Some(session);
                self.panel.network_error.clear();
            }
            Err(e) => self.panel.network_error = e,
        }
    }
    pub(super) fn stop_network(&mut self) {
        self.share = None;
        self.panel.network_error.clear();
        self.data.network_enabled = false;
        self.persist();
    }
    pub fn network_login(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let mut body = col().child(self.popup_title("Network sign-in", width <= 600., None, cx));
        if let Some(s) = self.share.as_ref() {
            // Read from the active session only. No credentials in command IDs,
            // text fields, serialized state or clipboard actions.
            let fingerprint = s
                .fingerprint
                .split(':')
                .collect::<Vec<_>>()
                .chunks(if width <= 600. { 8 } else { 16 })
                .map(|line| line.join(":"))
                .collect::<Vec<_>>()
                .join(":\n");
            for (label, value) in [
                ("Username", "koala"),
                ("Password", &s.password),
                ("Certificate SHA-256", &fingerprint),
            ] {
                body = body.child(
                    col().gap(px(4.)).mb(px(16.)).child(bold(label)).child(
                        div()
                            .font_family("Menlo")
                            .text_size(px(13.))
                            .line_height(px(20.))
                            .child(value.to_owned()),
                    ),
                );
            }
        } else {
            body = body.child("Network access is off.");
        }
        self.popup(
            "Network sign-in",
            width,
            height,
            body.child(row().justify_end().child(self.primary("Done", Close, cx))),
        )
    }
    pub fn network(&self, cx: &mut Context<Self>) -> Div {
        let on = self.share.is_some();
        let mut card = self
            .card()
            .px(px(if self.panel.mobile { 20. } else { 24. }))
            .pt(px(if self.panel.mobile { 15. } else { 19. }))
            .min_h(px(if self.panel.mobile { 80. } else { 88. }))
            .child(
                row().child(bold("Workspace sharing")).child(space()).child(
                    self.check("network", if on { "On" } else { "Off" }, on, cx)
                        .aria_label("Workspace sharing")
                        .gap(px(12.)),
                ),
            );
        if !self.panel.network_error.is_empty() {
            card = card.child(
                div()
                    .flex_none()
                    .rounded(px(8.))
                    .border_1()
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .line_height(px(20.8))
                    .border_color(rgb(if self.dark { 0x714446 } else { 0xeac8c8 }))
                    .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }))
                    .text_color(rgb(if self.dark { 0xff817d } else { 0xba2623 }))
                    .child(self.panel.network_error.clone()),
            );
            if self.data.network_enabled && !on {
                card = card.child(
                    panels::bar()
                        .child(self.button("Retry", Toggle("network".into()), cx))
                        .child(self.link_button("Keep off after restart", StopNetwork, cx)),
                );
            }
        }
        if let Some(service) = &self.share {
            card = card.child(
                panels::bar()
                    .gap(px(12.))
                    .mt(px(2.))
                    .child(
                        self.hit("Open network workspace", OpenNetwork, cx)
                            .min_h(px(36.))
                            .underline()
                            .child(service.url.clone()),
                    )
                    .child(
                        self.button("Copy URL", Copy(service.url.clone()), cx)
                            .h(px(44.)),
                    )
                    .child(
                        self.button(
                            "Show sign-in details",
                            panels::show(panels::Layer::NetworkLogin, ""),
                            cx,
                        )
                        .h(px(44.)),
                    ),
            );
            card = service.files.controls(self, card, cx);
            if shared_projects(&self.data).next().is_some() {
                card = card.child(bold("Projects"));
            }
            for project in shared_projects(&self.data) {
                let name = local_project_label(&self.data, project);
                let mut section = col()
                    .gap(px(12.))
                    .child(bold(name.clone()).text_size(px(14.)));
                for kind in ["context", "memory"] {
                    let id = project_key(kind, project);
                    let selected = service.selected.contains(&id);
                    let label = project_label(kind);
                    section = section.child(
                        self.check(
                            &format!("share/{id}"),
                            if kind == "context" {
                                "Read project context"
                            } else {
                                "Read project memory"
                            },
                            selected,
                            cx,
                        )
                        .aria_label(format!("Share {label} for {name}")),
                    );
                    if selected {
                        section = section.child(
                            div().pl(px(24.)).child(
                                self.check(
                                    &format!("edit-share/{id}"),
                                    if kind == "context" {
                                        "Edit project context"
                                    } else {
                                        "Edit project memory"
                                    },
                                    service.editable.contains(&id),
                                    cx,
                                )
                                .aria_label(format!("Edit {label} for {name}")),
                            ),
                        );
                    }
                }
                let key = project_key("compose", project);
                section = section.child(
                    self.check(
                        &format!("share/{key}"),
                        "Create one shared chat",
                        service.selected.contains(&key),
                        cx,
                    )
                    .aria_label(format!("Create one shared chat in {name}")),
                );
                card = card.child(section);
            }
            card = shared_runs::permissions(self, service, card, cx);
            if self.data.chats.iter().any(share_chat)
                || self.data.pages.iter().any(|p| share_page(&self.data, p))
            {
                card = card.child(bold("Shared for reading"));
            }
            for (id, title) in self
                .data
                .chats
                .iter()
                .filter(|c| share_chat(c))
                .map(|c| (chat_key(c), &c.title))
                .chain(
                    self.data
                        .pages
                        .iter()
                        .filter(|p| share_page(&self.data, p))
                        .map(|p| (page_key(p), &p.title)),
                )
            {
                card = card.child(self.check(
                    &format!("share/{id}"),
                    title,
                    service.selected.contains(&id),
                    cx,
                ));
                if service.selected.contains(&id) {
                    let label = if id.starts_with("chat/") {
                        "Edit title and draft"
                    } else {
                        "Edit title and HTML"
                    };
                    card = card.child(div().pl(px(24.)).child(self.check(
                        &format!("edit-share/{id}"),
                        label,
                        service.editable.contains(&id),
                        cx,
                    )));
                    if id.starts_with("chat/") && service.editable.contains(&id) {
                        card = card.child(div().pl(px(24.)).child(self.check(
                            &format!("send-share/{id}"),
                            "Send messages with project context and memory",
                            service.send_grants.contains_key(&id),
                            cx,
                        )));
                    }
                    if id.starts_with("chat/") {
                        card = card.child(service.files.request_control(self, &id, title, cx));
                    }
                }
            }
        }
        card
    }
}
#[cfg(feature = "snapshots")]
pub fn permission_fixture(service: &mut Share, s: &Store) {
    if let Some(a) = s.agents.last() {
        let key = shared_runs::status_key(a);
        service.toggle(&key, s);
        service.toggle_run(&key, s);
        return;
    }
    let key = project_key("context", s.projects.last().unwrap());
    service.toggle(&key, s);
}
#[cfg(feature = "snapshots")]
pub fn fixture(s: &Store) -> Share {
    let (_, queue) = std::sync::mpsc::sync_channel(1);
    let mut service = Share {
        url: "https://example.invalid/".into(),
        password: String::new(),
        fingerprint: String::new(),
        selected: vec![],
        files: Default::default(),
        editable: vec![],
        send_grants: HashMap::new(),
        create_grants: HashMap::new(),
        run_grants: HashMap::new(),
        queue,
        live: Arc::new(AtomicBool::new(false)),
        docs: Arc::new(RwLock::new(vec![])),
    };
    if let Some(c) = s.chat() {
        let key = chat_key(c);
        service.toggle(&key, s);
        service.toggle_write(&key, s);
    }
    service
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn authenticated_selection_omits_private_state() {
    let mut s = Store::default();
    s.new_chat(String::new(), String::new());
    s.chats[0]
        .messages
        .push(Message::new("user", "<div>Hi</div>".into()));
    s.chats[0].draft = "private-draft".into();
    s.chats[0].events.push(json!({"secret":"private-event"}));
    let host = "example.test";
    let auth = "test";
    let request = format!(
        "GET /{} HTTP/1.1\r\nHost: {host}\r\nAuthorization: Basic {auth}\r\n\r\n",
        chat_key(&s.chats[0])
    );
    assert!(documents(&s, &[], &[]).is_empty());
    let docs = documents(&s, &[chat_key(&s.chats[0])], &[]);
    let ok = response(&request, host, auth, &docs);
    assert!(
        ok.starts_with("HTTP/1.1 200") && ok.contains("&lt;div&gt;Hi") && !ok.contains("private-")
    );
    for bad in [
        request.replace(host, "other"),
        request.replace("Basic test", "Basic bad"),
        request.replace("GET", "POST"),
        request.replace("Host:", "Sec-Fetch-Site: cross-site\r\nHost:"),
    ] {
        assert!(!response(&bad, host, auth, &docs).contains("Hi"));
    }
    assert!(Share::start().is_err());
}

#[::core::prelude::v1::test]
fn remote_editor_requires_origin_grant_current_draft_and_same_chat() {
    let mut s = Store::default();
    s.new_chat("sample".into(), String::new());
    let allowed = vec![chat_key(&s.chats[0])];
    s.chats[0].draft = "private-unchanged".into();
    let docs = documents(&s, &allowed, &allowed);
    assert!(form(&docs[0]).contains("private-unchanged"));
    let d = &docs[0];
    let value = version(&d.path, &d.title, d.edit.as_deref().unwrap());
    let data = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("version", &value)
        .append_pair("title", "Review")
        .append_pair("text", "One & two\r\nNext")
        .finish();
    let header = format!(
        "POST {} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
        d.path,
        data.len()
    );
    let parse = |h: &str| submit(h, "host", "login", data.as_bytes());
    for wrong in [
        header.replace("https://host", "https://wrong"),
        header.replace("Basic login", "Basic wrong"),
        header.replace("Origin:", "Origin: https://host\r\nOrigin:"),
        header.replace(
            "Content-Type:",
            "Transfer-Encoding: chunked\r\nContent-Type:",
        ),
    ] {
        assert!(parse(&wrong).is_none());
    }
    let f = parse(&header).unwrap();
    let (confirm, _) = std::sync::mpsc::channel();
    let mut edit = Edit {
        send: None,
        path: f.path,
        version: f.version,
        title: f.title,
        text: f.text,
        expires: Instant::now() + Duration::from_secs(2),
        confirm,
    };
    assert!(!apply_edit(&mut s, &edit, &allowed, &[]));
    assert!(apply_edit(&mut s, &edit, &allowed, &allowed));
    assert_eq!(s.chats[0].draft, "One & two\nNext");
    assert!(!apply_edit(&mut s, &edit, &allowed, &allowed));
    assert!(s.chats[0].messages.is_empty());
    edit.version = version(&edit.path, &s.chats[0].title, &s.chats[0].draft);
    s.chats[0].agent = "special".into();
    assert!(!apply_edit(&mut s, &edit, &allowed, &allowed));
}

#[cfg(feature = "snapshots")]
#[::core::prelude::v1::test]
fn network_restart_remembers_only_activation() {
    let folder = std::env::temp_dir().join(id());
    let (p, mut state) = Profile::open(folder.clone()).unwrap();
    assert!(!state.network_enabled);
    state.new_chat("project".into(), String::new());
    let mut session = fixture(&state);
    let key = chat_key(&state.chats[0]);
    assert!(session.editable.contains(&key));
    session.toggle(&key, &state);
    session.toggle(&key, &state);
    assert!(!session.editable.contains(&key));
    state.network_enabled = true;
    p.save(&state).unwrap();
    let bytes = std::fs::read_to_string(folder.join("workspace.json")).unwrap();
    assert!(!bytes.contains("example.invalid"));
    drop(p);
    let (p, reloaded) = Profile::open(folder.clone()).unwrap();
    assert!(reloaded.network_enabled);
    assert!(documents(&reloaded, &[], &[]).is_empty());
    drop(p);
    std::fs::remove_dir_all(folder).unwrap();
}

#[::core::prelude::v1::test]
fn private_trees_stay_local_after_owner_removal() {
    let (mut s, c) = crate::tree_preview::sample();
    let scope = s.scoped(&c).unwrap();
    let (_, p) = crate::tree_preview::page(
        &scope,
        &serde_json::json!({"tool":"save_page","action":"familyPreview","theme":"forest"}),
        &c.agent,
        false,
    )
    .unwrap();
    let page = p.unwrap();
    let allowed = vec![page_key(&page)];
    s.pages.push(page);
    s.agents.clear();
    assert!(documents(&s, &allowed, &allowed).is_empty());
}

#[cfg(feature = "snapshots")]
#[::core::prelude::v1::test]
fn network_grants_are_scoped_and_do_not_return_after_a_move() {
    let mut s = Store::default();
    s.new_chat(String::new(), String::new());
    s.pages.push(Page {
        id: s.current.clone(),
        owner: s.current.clone(),
        title: "private-page".into(),
        html: "<p>personal</p>".into(),
        ..Default::default()
    });
    let mut service = fixture(&s);
    let chat = chat_key(&s.chats[0]);
    let page = page_key(&s.pages[0]);
    assert_ne!(chat, page);
    let docs = documents(&s, &service.selected, &service.editable);
    assert_eq!(docs.len(), 1);
    assert_eq!(docs[0].path, format!("/{chat}"));
    let mut edit = Edit {
        send: None,
        path: format!("/{page}"),
        version: version(&format!("/{page}"), "private-page", "<p>personal</p>"),
        title: "Changed".into(),
        text: "<p>Edited</p>".into(),
        expires: Instant::now() + Duration::from_secs(3),
        confirm: std::sync::mpsc::channel().0,
    };
    assert!(!apply_edit(
        &mut s,
        &edit,
        &service.selected,
        &service.editable
    ));
    service.toggle(&page, &s);
    assert!(!apply_edit(
        &mut s,
        &edit,
        &service.selected,
        &service.editable
    ));
    service.toggle_write(&page, &s);
    assert!(apply_edit(
        &mut s,
        &edit,
        &service.selected,
        &service.editable
    ));
    edit.path = format!("/{chat}");
    edit.version = version(&edit.path, &s.chats[0].title, &s.chats[0].draft);
    s.chats[0].project = "other".into();
    assert!(!apply_edit(
        &mut s,
        &edit,
        &service.selected,
        &service.editable
    ));
    service.refresh(&s);
    s.chats[0].project.clear();
    service.refresh(&s);
    assert!(!service.selected.contains(&chat));
    assert!(!service.editable.contains(&chat));
    s.chats[0].archived = true;
    service.refresh(&s);
    assert!(service.selected.is_empty());
    assert!(service.docs.read().unwrap().is_empty());
    s.chats.clear();
    assert!(documents(&s, &[page], &[]).is_empty());
}

#[::core::prelude::v1::test]
fn shared_events_report_only_changes_visible_to_the_request() {
    let mut s = Store::default();
    s.new_chat(String::new(), String::new());
    let key = chat_key(&s.chats[0]);
    let request = format!(
        "GET /bridge/events/{key} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\n\r\n"
    );
    let events = |store: &Store| {
        response(
            &request,
            "host",
            "login",
            &documents(store, std::slice::from_ref(&key), &[]),
        )
    };
    let before = events(&s);
    assert!(before.contains("text/event-stream"));
    assert!(before.contains("\"version\":null"));
    let accessible = documents(&s, std::slice::from_ref(&key), std::slice::from_ref(&key));
    let shared = response(&request, "host", "login", &accessible);
    let expected = version(
        &accessible[0].path,
        &accessible[0].title,
        accessible[0].edit.as_deref().unwrap(),
    );
    assert!(shared.contains(&expected));
    assert!(!before.contains(&expected));
    assert!(!before.contains("New chat"));
    assert!(response(&request, "host", "wrong", &[]).starts_with("HTTP/1.1 401"));
    assert!(
        response(
            &request.replace("Host:", "Origin: null\r\nHost:"),
            "host",
            "login",
            &[]
        )
        .starts_with("HTTP/1.1 401")
    );
    s.chats[0].draft = "unshared draft".into();
    s.chats[0].events.push(json!({"text":"private event"}));
    s.new_chat(String::new(), String::new());
    assert_eq!(before, events(&s));
    s.chats[1]
        .messages
        .push(Message::new("user", "test message".into()));
    let after = events(&s);
    assert_ne!(before, after);
    assert!(!after.contains("test message"));
    s.chats[1].archived = true;
    assert!(events(&s).contains("\"revision\":null"));
}

#[::core::prelude::v1::test]
fn concurrent_edits_merge_disjoint_fields_and_reject_partial_conflicts() {
    let mut store = Store::default();
    store.new_chat("one".into(), String::new());
    let key = chat_key(&store.chats[0]);
    let keys = vec![key.clone()];
    let path = format!("/{key}");
    let mut edit = Edit {
        send: None,
        version: version(&path, "First", "Draft"),
        path,
        title: "First".into(),
        text: "Browser".into(),
        expires: Instant::now() + Duration::from_secs(5),
        confirm: std::sync::mpsc::channel().0,
    };
    store.chats[0].title = "Mac".into();
    store.chats[0].draft = "Draft".into();
    assert!(apply_edit(&mut store, &edit, &keys, &keys));
    assert_eq!(store.chats[0].title, "Mac");
    assert_eq!(store.chats[0].draft, "Browser");
    edit.version = version(&edit.path, "Mac", "Browser");
    edit.title = "Rename".into();
    store.chats[0].draft = "Changed locally".into();
    assert!(apply_edit(&mut store, &edit, &keys, &keys));
    assert_eq!(store.chats[0].title, "Rename");
    assert_eq!(store.chats[0].draft, "Changed locally");
    edit.version = version(&edit.path, "Rename", "Prior");
    edit.title = "Conflict".into();
    assert!(!apply_edit(&mut store, &edit, &keys, &keys));
    assert_eq!(store.chats[0].title, "Rename");
    assert_eq!(store.chats[0].draft, "Changed locally");
    edit.text = "Changed locally".into();
    edit.title = "Both agree on draft".into();
    assert!(apply_edit(&mut store, &edit, &keys, &keys));
    assert_eq!(store.chats[0].title, edit.title);
    edit.version = version("/chat/other", "Both agree on draft", "Changed locally");
    edit.title = "Invalid base".into();
    assert!(!apply_edit(&mut store, &edit, &keys, &keys));
}

#[cfg(feature = "snapshots")]
#[::core::prelude::v1::test]
fn sending_requires_fresh_per_chat_permission_and_uses_only_the_owning_project() {
    let mut s = Store {
        model: "fixture".into(),
        ..Default::default()
    };
    for owner in ["other", "current"] {
        s.projects.push(Project {
            id: owner.into(),
            context: format!("{owner} context"),
            memory: format!("{owner} memory"),
            tools: vec!["search".into()],
            connections: vec!["folder".into()],
            ..Default::default()
        });
        s.new_chat(owner.into(), String::new());
    }
    let key = chat_key(&s.chats[0]);
    let mut service = fixture(&s);
    assert!(service.docs.read().unwrap()[0].send.is_none());
    service.toggle_send(&key, &s);
    let request = |service: &Share| {
        let docs = service.docs.read().unwrap();
        let d = &docs[0];
        let token = d.send.as_ref().unwrap();
        assert!(form(d).contains("Send message"));
        let data = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("title", &d.title)
            .append_pair("text", "What should I review?")
            .append_pair("send", token)
            .append_pair(
                "version",
                &version(&d.path, &d.title, d.edit.as_deref().unwrap()),
            )
            .finish();
        let header = format!(
            "POST {} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
            d.path,
            data.len()
        );
        let f = submit(&header, "host", "login", data.as_bytes()).unwrap();
        Edit {
            path: f.path,
            version: f.version,
            title: f.title,
            text: f.text,
            send: f.send,
            expires: Instant::now() + Duration::from_secs(10),
            confirm: std::sync::mpsc::channel().0,
        }
    };
    let edit = request(&service);
    let mut changed = s.clone();
    changed.model = "different".into();
    assert!(service.prepare(&mut changed, &edit).is_none());
    changed = s.clone();
    changed.chats[0].draft = "local edit".into();
    assert!(service.prepare(&mut changed, &edit).is_none());
    changed = s.clone();
    changed.chats[0].project = "other".into();
    assert!(service.prepare(&mut changed, &edit).is_none());
    service.toggle_send(&key, &s);
    assert!(service.prepare(&mut s, &edit).is_none());
    service.toggle_send(&key, &s);
    assert!(service.prepare(&mut s, &edit).is_none());
    let edit = request(&service);
    assert!(matches!(service.prepare(&mut s,&edit),Some(Accepted::Message(k)) if k==s.current));
    assert!(service.prepare(&mut s, &edit).is_none());
    let c = &s.chats[0];
    assert_eq!(c.messages.len(), 1);
    assert!(s.chats[1].messages.is_empty());
    let scope = s.shared_scope(c).unwrap();
    assert!(scope.tools.is_empty() && scope.connections.is_empty() && scope.grants.mail.is_empty());
    let body = s.scoped_request(c, &scope).unwrap().to_string();
    assert!(
        body.contains("fixture")
            && body.contains("What should I review?")
            && body.contains("current context")
            && body.contains("current memory")
            && !body.contains("other memory")
            && !body.contains("other context")
    );
    assert_eq!(s.projects[1].tools, ["search"]);
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let server = format!("http://{}", listener.local_addr().unwrap());
    let worker = std::thread::spawn(move || {
        crate::tests::answer_fixture(&listener, |payload| {
            let text = payload.to_string();
            assert_eq!(payload["model"], "fixture");
            assert!(text.contains("current memory") && text.contains("What should I review?"));
            assert!(!text.contains("other memory") && payload.get("tools").is_none());
            "Saved reply".into()
        });
    });
    let task = engine::Task {
        server,
        body: s.scoped_request(c, &scope).unwrap(),
        owner: c.project.clone(),
        connections: s.folders(&scope),
        scope,
        paused: Default::default(),
    };
    let (tx, rx) = async_channel::unbounded();
    task.run(&tx, Default::default()).unwrap();
    worker.join().unwrap();
    let mut answered = false;
    while let Ok(event) = rx.try_recv() {
        match event {
            Event::Response(answer, _) => answered |= answer == "Saved reply",
            Event::Tool(..) => panic!("Unexpected tool use"),
            _ => {}
        }
    }
    assert!(answered);
    assert!(s.chats[0].pending_browser_message());
    assert!(s.scoped(&s.chats[0]).unwrap().tools.is_empty());
    let mut stored: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    assert!(stored.chats[0].pending_browser_message());
    stored.chats[0]
        .messages
        .push(Message::new("assistant", "Answer".into()));
    assert!(!stored.chats[0].pending_browser_message());
    stored.chats[0].repeat_message(0).unwrap();
    assert!(stored.chats[0].pending_browser_message());
    assert!(stored.scoped(&stored.chats[0]).unwrap().tools.is_empty());
    assert!(
        !stored
            .request(&stored.chats[0])
            .unwrap()
            .to_string()
            .contains("from_browser")
    );

    s.chats[0].draft = "Keep this draft".into();
    s.chats[0].error = "Local model details".into();
    let mut partial = Message::new("assistant", "Unfinished text".into());
    partial.incomplete = true;
    partial.saved_error = "Local model details".into();
    s.chats[0].messages.push(partial);
    assert!(s.chats[0].pending_browser_message());
    assert!(s.scoped(&s.chats[0]).unwrap().tools.is_empty());
    service.refresh(&s);
    let retry = {
        let docs = service.docs.read().unwrap();
        let d = &docs[0];
        assert!(d.content.contains("Reply failed."));
        assert!(
            !d.content.contains("Local model details") && !d.content.contains("Unfinished text")
        );
        assert!(form(d).contains("Retry reply"));
        let token = d.send.as_ref().unwrap();
        let data = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("title", &d.title)
            .append_pair("text", d.edit.as_deref().unwrap())
            .append_pair("retry_reply", token)
            .append_pair(
                "version",
                &version(&d.path, &d.title, d.edit.as_deref().unwrap()),
            )
            .finish();
        let post = |body: &str| {
            let header = format!(
                "POST {} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
                d.path,
                body.len()
            );
            submit(&header, "host", "login", body.as_bytes())
        };
        assert!(post(&format!("{data}&send={token}")).is_none());
        let f = post(&data).unwrap();
        Edit {
            path: f.path,
            version: f.version,
            title: f.title,
            text: f.text,
            send: f.send,
            expires: Instant::now() + Duration::from_secs(10),
            confirm: std::sync::mpsc::channel().0,
        }
    };
    let mut local = s.clone();
    local.chats[0].messages[0].from_browser = false;
    assert!(service.prepare(&mut local, &retry).is_none());
    assert!(matches!(
        service.prepare(&mut s, &retry),
        Some(Accepted::Message(_))
    ));
    assert_eq!(s.chats[0].messages.len(), 2);
    s.chats[0].prepare_reply();
    assert!(s.chats[0].pending_browser_message());
    assert_eq!(s.chats[0].messages.len(), 1);
    assert_eq!(s.chats[0].draft, "Keep this draft");
    assert!(s.chats[0].error.is_empty());
    assert!(service.prepare(&mut s, &retry).is_none());
    service.toggle_write(&key, &s);
    assert!(service.send_grants.is_empty());
    s.chats[0].agent = "agent".into();
    assert!(s.shared_scope(&s.chats[0]).is_err());
}

#[cfg(all(test, feature = "snapshots"))]
#[::core::prelude::v1::test]
fn project_fields_keep_separate_read_write_and_owner_boundaries() {
    let mut s = Store::default();
    for id in ["alpha", "beta", REFLECTION] {
        s.projects.push(Project {
            id: id.into(),
            name: "Shared name".into(),
            context: format!("{id} context"),
            memory: format!("{id} memory"),
            tools: vec!["private tool".into()],
            connections: vec!["private connection".into()],
            ..Default::default()
        });
    }
    let mut service = fixture(&s);
    assert_ne!(
        local_project_label(&s, &s.projects[0]),
        local_project_label(&s, &s.projects[1])
    );
    let key = project_key("context", &s.projects[0]);
    let path = format!("/{key}");
    let memory = project_key("memory", &s.projects[0]);
    let read = |service: &Share| {
        let docs = service.docs.read().unwrap();
        response(
            &format!("GET {path} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\n\r\n"),
            "host",
            "login",
            &docs,
        )
    };
    assert!(read(&service).contains("404 Not Found"));
    service.toggle(&project_key("context", &s.projects[2]), &s);
    assert!(service.selected.is_empty());
    service.toggle(&key, &s);
    let html = read(&service);
    assert!(html.contains("alpha context"));
    for forbidden in [
        "beta context",
        "alpha memory",
        "beta memory",
        "private tool",
        "private connection",
        "<form",
    ] {
        assert!(!html.contains(forbidden));
    }
    service.toggle_send(&key, &s);
    assert!(service.send_grants.is_empty());
    let title = "Shared name · Context";
    let body = url::form_urlencoded::Serializer::new(String::new())
        .append_pair("title", title)
        .append_pair("text", "Updated <script>example</script>")
        .append_pair("version", &version(&path, title, "alpha context"))
        .finish();
    let parse = |body: &str| {
        let header = format!(
            "POST {path} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        submit(&header, "host", "login", body.as_bytes())
    };
    assert!(parse(&format!("{body}&send={}", "0".repeat(64))).is_none());
    let f = parse(&body).unwrap();
    let mut edit = Edit {
        path: f.path,
        version: f.version,
        title: f.title,
        text: f.text,
        send: f.send,
        expires: Instant::now() + Duration::from_secs(20),
        confirm: std::sync::mpsc::channel().0,
    };
    assert!(service.prepare(&mut s, &edit).is_none());
    service.toggle_write(&key, &s);
    assert!(read(&service).contains("<form"));
    let mut changed = s.clone();
    changed.projects[0].name = "Renamed".into();
    assert!(service.prepare(&mut changed, &edit).is_none());
    changed = s.clone();
    changed.projects[0].context = "Newer".into();
    assert!(service.prepare(&mut changed, &edit).is_none());
    s.projects[0].memory = "Local update".into();
    assert!(matches!(
        service.prepare(&mut s, &edit),
        Some(Accepted::Saved)
    ));
    assert_eq!(s.projects[0].context, edit.text);
    assert_eq!(s.projects[0].memory, "Local update");
    assert_eq!(s.projects[1].context, "beta context");
    service.refresh(&s);
    let html = read(&service);
    assert!(html.contains("Updated &lt;script&gt;example&lt;/script&gt;"));
    assert!(!html.contains("<script>example"));
    service.toggle(&memory, &s);
    edit.path = format!("/{memory}");
    edit.title = "Shared name · Memory".into();
    edit.version = version(&edit.path, &edit.title, "Local update");
    edit.text = "Revised".into();
    assert!(service.prepare(&mut s, &edit).is_none());
    service.toggle_write(&memory, &s);
    assert!(matches!(
        service.prepare(&mut s, &edit),
        Some(Accepted::Saved)
    ));
    assert_eq!(s.projects[0].memory, "Revised");
    s.projects.remove(0);
    service.refresh(&s);
    assert!(service.editable.is_empty() && service.selected.is_empty());
    assert!(service.prepare(&mut s, &edit).is_none());
}

#[cfg(all(test, feature = "snapshots"))]
mod draft_tests {
    use super::{
        Desktop, Duration, Edit, Instant, Project, REFLECTION, Store, fixture, form, project_key,
        submit,
    };
    use gpui::TestAppContext;
    #[gpui::test]
    fn remote_creation_is_one_use_and_never_sends_or_switches_the_mac(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| check(a, cx));
    }
    fn check(a: &mut Desktop, cx: &mut gpui::Context<Desktop>) {
        let mut service = fixture(&Store::default());
        let (tx, queue) = std::sync::mpsc::sync_channel(1);
        service.queue = queue;
        for id in ["shared", "local", REFLECTION] {
            a.data.projects.push(Project {
                id: id.into(),
                name: id.into(),
                context: "Private context".into(),
                memory: "Private memory".into(),
                ..Default::default()
            });
        }
        a.data.new_chat("local".into(), String::new());
        let original = a.data.current.clone();
        a.data.chats[0].draft = "Private draft".into();
        let count = a.data.chats.len();
        let key = project_key(
            "compose",
            a.data.projects.iter().find(|p| p.id == "shared").unwrap(),
        );
        service.toggle(
            &project_key("compose", a.data.projects.last().unwrap()),
            &a.data,
        );
        assert!(service.docs.read().unwrap().is_empty());
        service.toggle(&key, &a.data);
        let revision = || {
            let docs = service.docs.read().unwrap();
            assert_eq!(docs.len(), 1);
            let html = form(&docs[0]);
            assert!(
                html.contains("Create chat")
                    && !html.contains("Private")
                    && !html.contains("Send message")
            );
            docs[0].revision.clone()
        };
        let stale = revision();
        service.toggle(&key, &a.data);
        service.toggle(&key, &a.data);
        let version = service.docs.read().unwrap()[0].revision.clone();
        assert_ne!(stale, version);
        let parse = |version: &str, extra: &str| {
            let body = url::form_urlencoded::Serializer::new(String::new())
                .append_pair("title", "Shared chat")
                .append_pair("text", "Review this draft")
                .append_pair("version", version)
                .finish()
                + extra;
            let header = format!(
                "POST /{key} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
                body.len()
            );
            submit(&header, "host", "login", body.as_bytes())
        };
        assert!(parse(&version, &format!("&send={}", "0".repeat(64))).is_none());
        let enqueue = |ver: &str| {
            let fields = parse(ver, "").unwrap();
            let (confirm, ack) = std::sync::mpsc::channel();
            tx.send(Edit {
                path: fields.path,
                version: fields.version,
                title: fields.title,
                text: fields.text,
                send: fields.send,
                expires: Instant::now() + Duration::from_secs(2),
                confirm,
            })
            .unwrap();
            ack
        };
        a.share = Some(service);
        for (value, expected) in [(&stale, false), (&version, true), (&version, false)] {
            let ack = enqueue(value);
            a.apply_remote(cx);
            assert_eq!(ack.try_recv().unwrap(), expected);
        }
        assert_eq!(a.data.chats.len(), count + 1);
        assert_eq!(a.data.current, original);
        assert_eq!(a.data.project, "local");
        assert_eq!(a.data.chat().unwrap().draft, "Private draft");
        let saved = a.profile.as_ref().unwrap().load().unwrap();
        let c = &saved.chats[0];
        assert_eq!(c.project, "shared");
        assert_eq!(c.title, "Shared chat");
        assert_eq!(c.draft, "Review this draft");
        assert!(c.unread && c.messages.is_empty() && a.jobs.is_empty());
        let service = a.share.as_ref().unwrap();
        let docs = service.docs.read().unwrap();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0].edit.as_deref(), Some("Review this draft"));
        assert!(docs[0].send.is_none() && service.create_grants.is_empty());
    }
}

#[::core::prelude::v1::test]
fn draft_save_receipts_require_acceptance_and_exclude_commands() {
    let round_trip = |path: &str, extra: &str, accepted: bool| {
        let body = format!("title=Draft&text=A%0D%0AB&version=previous{extra}");
        let header = format!(
            "POST {path} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nX-Koala-Save: draft\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let (tx, rx) = std::sync::mpsc::sync_channel::<Edit>(1);
        std::thread::scope(|scope| {
            scope.spawn(move || {
                let edit = rx.recv_timeout(Duration::from_secs(2)).unwrap();
                assert_eq!(edit.text, "A\nB");
                edit.confirm.send(accepted).unwrap();
            });
            post(&header, "host", "login", body.as_bytes(), &tx)
        })
    };
    let response = round_trip("/chat/test", "", true);
    assert!(response.starts_with("HTTP/1.1 204"));
    assert_eq!(
        single(&response, "X-Koala-Version"),
        Some(version("/chat/test", "Draft", "A\nB").as_str())
    );
    assert!(
        round_trip("/chat/test", &format!("&send={}", "a".repeat(64)), true)
            .starts_with("HTTP/1.1 303")
    );
    assert!(round_trip("/chat/test", "", false).starts_with("HTTP/1.1 409"));
    assert!(round_trip("/compose/test", "", true).starts_with("HTTP/1.1 303"));
}
