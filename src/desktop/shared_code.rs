// Only the desktop can prepare a saved buffer. The HTTP side receives an
// opaque route and escaped text. It never resolves a path or reads a file.
use super::*;

const MAX_FILES: usize = 8;
const MAX_BYTES: usize = 256 * 1024;

struct Snapshot {
    key: String,
    owner: String,
    name: String,
    text: String,
}
impl Snapshot {
    fn available(&self, s: &Store) -> bool {
        s.chats
            .iter()
            .any(|c| share_chat(c) && chat_key(c) == self.owner)
    }
}
struct FilesSession(String);
impl Default for FilesSession {
    fn default() -> Self {
        Self(crate::store::id())
    }
}
#[derive(Default)]
pub(super) struct Files {
    session: FilesSession,
    pending: Option<Snapshot>,
    active: Vec<Snapshot>,
    requests: std::collections::BTreeMap<String, Request>,
}

impl Files {
    pub(super) fn is_empty(&self) -> bool {
        self.active.is_empty()
    }
    pub(super) fn retain(&mut self, s: &Store, selected: &[String]) {
        self.requests.retain(|owner, _| {
            selected.contains(owner)
                && s.chats
                    .iter()
                    .any(|c| share_chat(c) && chat_key(c) == *owner)
        });
        self.active.retain(|f| f.available(s));
        if self.pending.as_ref().is_some_and(|f| !f.available(s)) {
            self.pending = None;
        }
    }
    pub(super) fn append(&self, docs: &mut Vec<Document>) {
        for (owner, r) in &self.requests {
            if let Some(chat) = docs
                .iter()
                .find(|d| d.path.strip_prefix('/') == Some(owner.as_str()))
            {
                docs.push(r.form(&chat.title));
            }
        }
        for f in &self.active {
            docs.push(Document::new(format!("/{}",f.key),f.name.clone(),
                format!("<pre style='white-space:pre-wrap;overflow-wrap:anywhere'><code>{}</code></pre>",escape(&f.text)),None));
        }
    }
    pub(super) fn controls(&self, a: &Desktop, mut card: Div, cx: &mut Context<Desktop>) -> Div {
        if self.pending.is_some() || !self.is_empty() {
            card = card.child(bold("Read-only file copies"));
            for f in self.pending.iter().chain(&self.active) {
                let on = self.pending.as_ref().is_none_or(|p| p.key != f.key);
                card = card.child(a.check(&f.key, &format!("Share {}", f.name), on, cx));
            }
        }
        card
    }
}
impl Share {
    #[cfg(feature = "snapshots")]
    pub(crate) fn share_fixture_file(&mut self, s: &Store) {
        let key = self.files.pending.as_ref().unwrap().key.clone();
        self.toggle_file(&key, s).unwrap();
    }
    pub(crate) fn discard_pending_file(&mut self) {
        self.files.pending = None;
    }
    pub(crate) fn toggle_file(&mut self, key: &str, s: &Store) -> Result<()> {
        if let Some(i) = self.files.active.iter().position(|f| f.key == key) {
            self.files.active.remove(i);
        } else {
            let pending = self
                .files
                .pending
                .as_ref()
                .filter(|f| {
                    f.key == key
                        && f.available(s)
                        && s.chat().is_some_and(|c| chat_key(c) == f.owner)
                })
                .ok_or("Reopen file actions.")?;
            if self.files.active.len() >= MAX_FILES
                || self
                    .files
                    .active
                    .iter()
                    .any(|f| f.name.eq_ignore_ascii_case(&pending.name))
            {
                return Err("Stop sharing an existing copy first.".into());
            }
            if let Some(f) = self.files.pending.take() {
                self.files.active.push(f);
            }
        }
        self.refresh(s);
        Ok(())
    }
}

fn source_file(relative: &str) -> bool {
    if !crate::chat_folder::valid(relative) || relative.split('/').any(|p| p.starts_with('.')) {
        return false;
    }
    let path = std::path::Path::new(relative);
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .unwrap_or_default()
        .to_lowercase();
    if [
        "credential",
        "secret",
        "password",
        "private_key",
        "token.",
        "id_rsa",
        "id_ed25519",
    ]
    .iter()
    .any(|k| name.contains(k))
    {
        return false;
    }
    matches!(
        name.rsplit_once('.').map(|(_, ext)| ext),
        Some(
            "html"
                | "htm"
                | "css"
                | "js"
                | "ts"
                | "tsx"
                | "jsx"
                | "mjs"
                | "cjs"
                | "rs"
                | "py"
                | "go"
                | "java"
                | "swift"
                | "rb"
                | "php"
                | "sh"
                | "c"
                | "h"
                | "cpp"
                | "hpp"
                | "md"
                | "txt"
                | "sql"
        )
    )
}

impl Desktop {
    pub(crate) fn file_share_option(&self, path: &std::path::Path) -> Option<String> {
        let service = self.share.as_ref()?;
        let c = self
            .data
            .chat()
            .filter(|c| share_chat(c) && c.project == self.data.project)?;
        if !self.folder.is_empty()
            || self.original.len() > MAX_BYTES
            || self.get("source") != self.original
        {
            return None;
        }
        let root = self.chat_root(&c.id).ok()?;
        let relative = path.strip_prefix(&root.folder).ok()?.to_str()?;
        if !source_file(relative) || root.checked(relative, false).ok()?.as_path() != path {
            return None;
        }
        Some(scope_key(
            "selection",
            &service.files.session.0,
            &json!([chat_key(c), relative, engine::version(&self.original)]).to_string(),
        ))
    }
    pub(crate) fn prepare_file_share(&mut self, token: &str) -> Result<()> {
        let path = self.sharing_target(token)?;
        if self.file_share_option(&path).as_deref() != Some(token) {
            return Err("Reopen this file in Code.".into());
        }
        let owner = chat_key(self.data.chat().ok_or("Select a chat.")?);
        let f = Snapshot {
            key: format!("file-copy/{}", crate::store::id()),
            owner,
            name: self.file.clone(),
            text: self.original.clone(),
        };
        self.share
            .as_mut()
            .ok_or("Network access is off.")?
            .files
            .pending = Some(f);
        Ok(())
    }
}

// A request names a file. It cannot open one, list the chat folder or grant
// read access. Only the local review action resolves a path.
struct Request {
    route: String,
    token: String,
    path: Option<String>,
}
impl Request {
    fn new() -> Self {
        Self {
            route: format!("/file-request/{}", crate::store::id()),
            token: crate::store::id(),
            path: None,
        }
    }
    fn form(&self, chat: &str) -> Document {
        let body = if self.path.is_some() {
            "<p role='status'>File requested</p>".to_owned()
        } else {
            format!(
                "<form method='post' action='{}' autocomplete='off'><input type='hidden' name='version' value='{}'><label>Path in chat folder<input name='text' maxlength='512' required></label><button>Request file</button></form>",
                self.route, self.token
            )
        };
        Document::new(
            self.route.clone(),
            format!("{chat} · Request file"),
            body,
            None,
        )
    }
}
pub(super) fn request_path(path: &str) -> bool {
    path.len() <= 512
        && path.trim() == path
        && !path.contains([':', char::REPLACEMENT_CHARACTER])
        && !path
            .chars()
            .any(|c| matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}'))
        && source_file(path)
}
impl Files {
    pub(super) fn request_control(
        &self,
        a: &Desktop,
        key: &str,
        title: &str,
        cx: &mut Context<Desktop>,
    ) -> Div {
        let grant = self.requests.get(key);
        let mut section = col().flex_none().pl(px(24.)).gap(px(8.)).child(
            a.check(
                &format!("request-file/{key}"),
                "Allow one file request",
                grant.is_some(),
                cx,
            )
            .aria_label(format!("Allow one file request for {title}")),
        );
        if let Some(grant) = grant
            && let Some(path) = &grant.path
        {
            section = section
                .child(div().text_size(px(13.)).child(path.clone()))
                .child(
                    panels::bar()
                        .child(a.button(
                            "Review file",
                            Toggle(format!("review-request/{}", grant.token)),
                            cx,
                        ))
                        .child(a.button(
                            "Decline",
                            Toggle(format!("decline-request/{}", grant.token)),
                            cx,
                        )),
                );
        }
        section
    }
}
impl Share {
    pub(crate) fn toggle_request(&mut self, owner: &str, s: &Store) -> Result<()> {
        if self.requests_allowed(owner, s) {
            if self.files.requests.remove(owner).is_none() {
                self.files.requests.insert(owner.into(), Request::new());
            }
            self.refresh(s);
            Ok(())
        } else {
            Err("Share the chat first.".into())
        }
    }
    pub(crate) fn decline_request(&mut self, token: &str, s: &Store) {
        self.files.requests.retain(|_, r| r.token != token);
        self.refresh(s);
    }
    #[cfg(feature = "snapshots")]
    pub(crate) fn show_request_fixture(&mut self, s: &Store) {
        let key = chat_key(s.chat().unwrap());
        self.toggle_request(&key, s).unwrap();
        self.files.requests.get_mut(&key).unwrap().path = Some("reports/overview.md".into());
        self.refresh(s);
    }
    fn requests_allowed(&self, owner: &str, s: &Store) -> bool {
        self.selected.iter().any(|k| k == owner)
            && s.chats
                .iter()
                .any(|c| share_chat(c) && chat_key(c) == owner)
    }
    pub(super) fn receive_file_request(&mut self, edit: &Edit, s: &Store) -> bool {
        if edit.expires <= Instant::now()
            || edit.send.is_some()
            || !edit.title.is_empty()
            || !request_path(&edit.text)
        {
            return false;
        }
        let Some(key) = self
            .files
            .requests
            .iter()
            .find(|(owner, r)| {
                self.requests_allowed(owner, s)
                    && r.route == edit.path
                    && r.token == edit.version
                    && r.path.is_none()
            })
            .map(|(k, _)| k.clone())
        else {
            return false;
        };
        self.files.requests.get_mut(&key).unwrap().path = Some(edit.text.clone());
        self.refresh(s);
        true
    }
}
impl Desktop {
    pub(crate) fn review_file_request(
        &mut self,
        token: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.view != View::Network || !self.recovery.failure.is_empty() {
            return Err("Open Network first.".into());
        }
        let service = self.share.as_ref().ok_or("Network access is off.")?;
        let (owner, r) = service
            .files
            .requests
            .iter()
            .find(|(owner, r)| service.requests_allowed(owner, &self.data) && r.token == token)
            .ok_or("Request expired.")?;
        let path = r
            .path
            .clone()
            .filter(|p| request_path(p))
            .ok_or("Invalid file request.")?;
        let owner = owner.clone();
        let id = self
            .data
            .chats
            .iter()
            .find(|c| share_chat(c) && chat_key(c) == owner)
            .ok_or("Chat unavailable.")?
            .id
            .clone();
        let root = self
            .profile
            .as_ref()
            .ok_or("Open a local workspace.")?
            .code_folder(&id)?;
        let folder = Connection {
            folder: root.to_str().ok_or("Invalid chat folder.")?.into(),
            ..Default::default()
        };
        let target = folder.checked(&path, false)?;
        let text = folder.read_editor(&path)?;
        if text.len() > MAX_BYTES {
            return Err("Choose a file up to 256 KiB.".into());
        }
        self.action(Select(id.clone()), cx)?;
        self.go(View::Files);
        let root = self.chat_root(&id)?;
        if root.checked(&path, false)? != target || root.read_editor(&path)? != text {
            return Err("File changed. Review the request again.".into());
        }
        self.open_one(&target)?;
        if let Some(service) = &mut self.share {
            service.files.requests.remove(&owner);
            service.refresh(&self.data);
        }
        Ok(())
    }
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use super::{Desktop, Store, View, source_file};
    use crate::Cmd::{PrepareFileShare, Toggle};
    use gpui::TestAppContext;
    use std::fs;

    #[gpui::test]
    fn requesting_a_path_is_one_use_and_review_cannot_publish_it(cx: &mut TestAppContext) {
        use super::super::{Edit, chat_key, fixture, submit};
        use std::time::{Duration, Instant};
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx,|a,_,cx|{
            a.data=Store::default();
            a.data.new_chat(String::new(),String::new());
            let file=a.profile.as_ref().unwrap().code_folder(&a.data.current).unwrap().join("main.rs");
            fs::write(file,"// Private source").unwrap();
            a.go(View::Network);
            let key=chat_key(a.data.chat().unwrap());
            let mut service=fixture(&Store::default());
            assert!(service.toggle_request(&key,&a.data).is_err());
            service.toggle(&key,&a.data);
            service.toggle_request(&key,&a.data).unwrap();
            let r=&service.files.requests[&key];
            let path=r.route.clone();
            let token=r.token.clone();
            let parse=|input:&str|{
                let body=format!("version={token}&text={input}");
                let headers=format!("POST {path} HTTP/1.1\r\nHost: example.test\r\nOrigin: https://example.test\r\nAuthorization: Basic local\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",body.len());
                submit(&headers,"example.test","local",body.as_bytes())
            };
            for invalid in ["%2Ftmp%2Ffile.rs","..%2Ffile.rs",".backbone%2Fchat.txt","x.md&send=bad","a.md&text=b.md","%5cfile.txt","k%00.rs","%E2%80%AE.md"]{
                assert!(parse(invalid).is_none(),"{invalid}");
            }
            let fields=parse("main.rs").unwrap();
            let (confirm,_)=std::sync::mpsc::channel();
            let edit=Edit{path:fields.path,title:fields.title,version:fields.version,send:fields.send,text:fields.text,confirm,expires:Instant::now()+Duration::from_secs(2)};
            assert!(service.receive_file_request(&edit,&a.data));
            assert!(!service.receive_file_request(&edit,&a.data));
            assert!(!fixture(&a.data).receive_file_request(&edit,&a.data));
            a.share=Some(service);
            assert!(a.file.is_empty());
            assert!(fetch(a,&path[1..],"local").contains("File requested"));
            assert!(a.review_file_request("stale",cx).is_err());
            a.review_file_request(&token,cx).unwrap();
            assert_eq!(a.get("source"),"// Private source");
            assert!(a.view==View::Files);
            assert!(fetch(a,&path[1..],"local").starts_with("HTTP/1.1 404"));
            let service=a.share.as_mut().unwrap();
            assert!(service.files.is_empty() && service.files.pending.is_none());
            assert!(service.docs.read().unwrap().iter().all(|d|!d.content.contains("Private source")));
            service.toggle_request(&key,&a.data).unwrap();
            assert!(!service.receive_file_request(&edit,&a.data));
            service.toggle(&key,&a.data);
            assert!(service.files.requests.is_empty());
        });
    }
    #[test]
    fn exclude_internal_and_credential_paths() {
        for path in [
            ".backbone/chat.json",
            "src/.git/log.txt",
            "../readme.md",
            ".env.py",
            "id_rsa.txt",
            "credentials.txt",
            "config.key",
            "tokens.pem",
            "secret.sql",
            "app/Password.md",
        ] {
            assert!(!source_file(path), "{path}");
        }
        assert!(source_file("src/main.rs"));
    }
    fn fetch(a: &Desktop, key: &str, auth: &str) -> String {
        let docs = a.share.as_ref().unwrap().docs.read().unwrap();
        super::super::response(
            &format!(
                "GET /{key} HTTP/1.1\r\nHost: example.test\r\nAuthorization: Basic {auth}\r\n\r\n"
            ),
            "example.test",
            "local",
            &docs,
        )
    }

    #[gpui::test]
    fn sharing_requires_an_unchanged_selection_and_separate_permission(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            a.data.chats[0].title = "Keep this chat private".into();
            a.go(View::Files);
            let dir = a.terminal_dir().unwrap();
            let path = dir.join("source.html");
            let source = "<script>localOnly()</script>";
            fs::write(&path, source).unwrap();
            a.open_one(&path).unwrap();
            assert!(a.file_share_option(&path).is_none());
            a.share = Some(super::super::fixture(&Store::default()));
            let first = a.file_share_option(&path).unwrap();
            a.action(Toggle("filemenu".into()), cx).unwrap();
            a.share = Some(super::super::fixture(&Store::default()));
            assert!(a.action(PrepareFileShare(first), cx).is_err());
            a.action(Toggle("filemenu".into()), cx).unwrap();
            fs::write(&path, "edited").unwrap();
            assert!(
                a.action(PrepareFileShare(a.file_share_option(&path).unwrap()), cx)
                    .is_err()
            );
            fs::write(&path, source).unwrap();
            a.action(Toggle("filemenu".into()), cx).unwrap();
            a.file_menu_key("end", false, cx);
            a.file_menu_key("enter", false, cx);
            assert!(a.view == View::Network);
            let key = a
                .share
                .as_ref()
                .unwrap()
                .files
                .pending
                .as_ref()
                .unwrap()
                .key
                .clone();
            assert!(fetch(a, &key, "local").starts_with("HTTP/1.1 404"));
            a.action(Toggle(key.clone()), cx).unwrap();
            fs::write(&path, "private new version").unwrap();
            a.share.as_mut().unwrap().refresh(&a.data);
            let page = fetch(a, &key, "local");
            assert!(page.contains("&lt;script&gt;localOnly()&lt;/script&gt;"));
            for forbidden in [
                "<script>localOnly",
                "private new version",
                "<form",
                dir.to_str().unwrap(),
                "Keep this chat private",
            ] {
                assert!(!page.contains(forbidden));
            }
            assert!(fetch(a, &key, "wrong").starts_with("HTTP/1.1 401"));
            assert!(!fetch(a, "", "local").contains("Keep this chat private"));
            a.action(Toggle(key.clone()), cx).unwrap();
            assert!(!fetch(a, &key, "local").contains("localOnly"));
            assert!(a.action(Toggle(key), cx).is_err());
            assert_eq!(fs::read_to_string(path).unwrap(), "private new version");
        });
    }

    #[test]
    fn moving_the_chat_revokes_the_snapshot_permanently() {
        let mut s = Store::default();
        s.new_chat(String::new(), String::new());
        let mut service = super::super::fixture(&Store::default());
        service.files.pending = Some(super::Snapshot {
            key: "file-copy/test".into(),
            owner: super::chat_key(&s.chats[0]),
            name: "main.rs".into(),
            text: "example".into(),
        });
        service.toggle_file("file-copy/test", &s).unwrap();
        assert_eq!(service.docs.read().unwrap().len(), 1);
        s.chats[0].project = "elsewhere".into();
        service.refresh(&s);
        s.chats[0].project.clear();
        service.refresh(&s);
        assert!(service.docs.read().unwrap().is_empty());
    }
}
