use super::*;
use panels::{Operation::*, bar, op};
use widgets::*;

#[derive(Default)]
pub struct Lookups {
    accounts: Vec<String>,
    folders: Vec<(String, String)>,
    folder_ticket: Option<String>,
    status_ticket: Option<String>,
    status: HashMap<String, bool>,
    status_problem: String,
    problem: String,
}
impl Lookups {
    pub(super) fn cancel_pending(&mut self) {
        self.folder_ticket = None;
        self.status_ticket = None;
    }
}
// Only read-only lookups may expire. A timeout must never re-enable a
// pending write, OAuth grant, message delivery or model request.
fn lookup<T: std::marker::Send + 'static>(
    cx: &mut Context<Desktop>,
    seconds: u64,
    error: &'static str,
    read: impl FnOnce(&async_channel::Sender<Result<T>>) -> Result<T> + std::marker::Send + 'static,
) -> async_channel::Receiver<Result<T>> {
    let (tx, rx) = async_channel::bounded(1);
    let timeout = cx
        .background_executor()
        .timer(std::time::Duration::from_secs(seconds));
    let deadline = tx.clone();
    cx.spawn(async move |_, _| {
        timeout.await;
        let _ = deadline.try_send(Err(error.into()));
    })
    .detach();
    if !cfg!(any(test, feature = "snapshots")) {
        // OS reads may outlive a cancelled editor. Bound pending workers even
        // when a filesystem or secure store does not return from a read.
        use std::sync::atomic::{AtomicUsize, Ordering};
        static PENDING: AtomicUsize = AtomicUsize::new(0);
        struct Slot;
        impl Drop for Slot {
            fn drop(&mut self) {
                PENDING.fetch_sub(1, Ordering::Relaxed);
            }
        }
        if PENDING
            .try_update(Ordering::Relaxed, Ordering::Relaxed, |n| {
                (n < 4).then_some(n + 1)
            })
            .is_err()
        {
            let _ = tx.try_send(Err(
                "Previous connector checks are still running. Try again later.".into(),
            ));
            return rx;
        }
        let slot = Slot;
        let worker = tx.clone();
        if std::thread::Builder::new()
            .name("connector-check".into())
            .spawn(move || {
                let _guard = slot;
                if !worker.is_closed() {
                    let result = read(&worker);
                    let _ = worker.try_send(result);
                }
            })
            .is_err()
        {
            let _ = tx.try_send(Err("Could not start the connector check.".into()));
        }
    }
    rx
}

fn check_status(
    cx: &mut Context<Desktop>,
    data: &Store,
    project: Option<&str>,
) -> async_channel::Receiver<Result<HashMap<String, bool>>> {
    let accounts = data
        .ext
        .mail
        .iter()
        .filter(|a| project.is_none_or(|p| p == a.project))
        .cloned()
        .collect::<Vec<_>>();
    let paths = data
        .connections
        .iter()
        .filter(|c| c.folder_connection())
        .cloned()
        .collect::<Vec<_>>();
    let agent = project.is_none();
    lookup(
        cx,
        10,
        "Connector status did not respond in time.",
        move |channel| {
            let mut status = HashMap::new();
            for a in accounts {
                if channel.is_closed() {
                    break;
                }
                status.insert(
                    if agent {
                        format!("account/{}", a.id)
                    } else {
                        a.id.clone()
                    },
                    mail::configured(&a),
                );
            }
            for connection in paths {
                let available = endpoint_available(&connection);
                let id = connection.id;
                if channel.is_closed() {
                    break;
                }
                status.insert(if agent { format!("conn/{id}") } else { id }, available);
            }
            Ok(status)
        },
    )
}
fn endpoint_available(c: &crate::store::Connection) -> bool {
    match c.project_path.as_deref() {
        Some(leaf) if leaf != "." => c.checked(leaf, false).is_ok_and(|p| p.is_file()),
        _ => std::path::Path::new(&c.folder).is_dir(),
    }
}
// The saved policy contains one folder identifier. A matching label alone
// cannot make account-specific Gmail or Zoho IDs interchangeable.
fn common_folders(
    pages: impl IntoIterator<Item = Result<serde_json::Value>>,
) -> Result<serde_json::Value> {
    use serde_json::{Value, json};
    let mut matched: Option<Vec<Value>> = None;
    for page in pages {
        let page = page?;
        let rows = page.as_array().ok_or("Invalid mailbox folder list.")?;
        let mut unique = std::collections::HashSet::new();
        let list = rows
            .iter()
            .filter_map(|row| {
                let id = row["id"].as_str()?;
                let name = row["name"].as_str()?;
                if id.is_empty()
                    || name.is_empty()
                    || id.chars().chain(name.chars()).any(char::is_control)
                {
                    return None;
                }
                let id = if id.eq_ignore_ascii_case("INBOX") {
                    "INBOX"
                } else {
                    id
                };
                unique.insert(id).then(|| json!({"id":id,"name":name}))
            })
            .collect::<Vec<_>>();
        if let Some(items) = &mut matched {
            let pairs: std::collections::HashSet<_> = list
                .iter()
                .map(|r| (r["id"].as_str().unwrap(), r["name"].as_str().unwrap()))
                .collect();
            items.retain(|r| {
                let id = r["id"].as_str().unwrap();
                if id == "INBOX" {
                    unique.contains(id)
                } else {
                    pairs.contains(&(id, r["name"].as_str().unwrap()))
                }
            });
        } else {
            matched = Some(list);
        }
    }
    matched
        .filter(|items| !items.is_empty())
        .map(Value::Array)
        .ok_or_else(|| "The selected connectors have no folder in common.".into())
}
pub(crate) fn provider(a: &Account) -> &'static str {
    if a.provider == "Gmail" {
        "gmail"
    } else {
        "zoho"
    }
}
pub const TOOL_LIMIT: usize = 16;
const RESEARCH_TOOLS: [&str; 6] = [
    "search_engine",
    "search",
    "hyper_web_crawler",
    "research_browser",
    "document",
    "research_plan",
];
impl Desktop {
    pub fn add_research_tools(&mut self) -> Result<()> {
        if self.modal != Some(Modal::Agent) || self.yaml || self.panel.overlay.is_some() {
            return Err("Open the agent form.".into());
        }
        let keys = RESEARCH_TOOLS
            .iter()
            .filter(|t| self.data.available(t))
            .map(|t| format!("tool/{t}"))
            .filter(|k| !self.yes(k))
            .collect::<Vec<_>>();
        if !keys.is_empty() && self.selected("tool/").len() + keys.len() > TOOL_LIMIT {
            return Err("Choose up to sixteen tools.".into());
        }
        for k in keys {
            self.put(&k, "true");
        }
        Ok(())
    }
    pub fn needs_file_selection(&self) -> bool {
        self.modal == Some(Modal::Agent)
            && !self.yaml
            && self.yes("provider/files")
            && !self.connector_keys("files").iter().any(|key| self.yes(key))
    }
    fn connector_keys(&self, group: &str) -> Vec<String> {
        match group {
            "files" => self
                .data
                .connections
                .iter()
                .filter(|c| c.folder_connection())
                .map(|c| format!("conn/{}", c.id))
                .collect(),
            _ => self
                .data
                .ext
                .mail
                .iter()
                .filter(|a| provider(a) == group)
                .map(|a| format!("account/{}", a.id))
                .collect(),
        }
    }
    pub fn toggle_provider(&mut self, group: &str) {
        let accounts = self.selected("account/");
        let keys = self.connector_keys(group);
        let name = format!("provider/{group}");
        if keys.iter().any(|key| self.yes(key)) || self.yes(&name) {
            for key in keys {
                self.form.remove(&key);
            }
            self.form.remove(&name);
            self.form.remove(&format!("multi/{group}"));
        } else if group == "files" {
            // Expanding the file list does not grant its first endpoint.
            self.put(&name, "true");
        } else if keys.len() == 1 {
            self.put(&keys[0], "true");
        } else if !keys.is_empty() {
            self.put(&name, "true");
        }
        if self.selected("account/") != accounts {
            self.reset_folders();
        }
    }
    pub fn choose_mailbox_account(&mut self, group: &str, choice: &str) -> Result<()> {
        if self.modal != Some(Modal::Agent)
            || self.yaml
            || self.panel.overlay.is_some()
            || !matches!(group, "gmail" | "zoho")
        {
            return Err("Open the agent form.".into());
        }
        let keys = self.connector_keys(group);
        let multi = format!("multi/{group}");
        if choice == "multiple" && keys.len() > 1 {
            self.put(&multi, "true");
            return Ok(());
        }
        if !keys.iter().any(|k| k == choice) {
            return Err("Choose an available account.".into());
        }
        let before = self.selected("account/");
        for key in keys {
            self.form.remove(&key);
        }
        self.form.remove(&multi);
        self.put(choice, "true");
        if before != self.selected("account/") {
            self.reset_folders();
        }
        Ok(())
    }
    pub fn reset_folders(&mut self) {
        self.form.retain(|k, _| !k.starts_with("confirm_replies/"));
        self.put("reply_to_chat", "false");
        self.put("mailbox", "INBOX");
        let info = &mut self.panel.agent_lookups;
        info.accounts.clear();
        info.folders.clear();
        info.folder_ticket = None;
        info.problem.clear();
    }
    pub fn probe_agent(&mut self, folders: bool, cx: &mut Context<Self>) -> Result<()> {
        if self.modal != Some(Modal::Agent) || self.yaml {
            return Err("Open the agent form.".into());
        }
        let ticket = id();
        let editor = self.editing.clone();
        let info = &self.panel.agent_lookups;
        if folders && info.folder_ticket.is_some() || !folders && info.status_ticket.is_some() {
            return Ok(());
        }
        if folders {
            let mut ids = self.selected("account/");
            ids.sort();
            if ids.is_empty() {
                return Err("Select a connector.".into());
            }
            let accounts = ids
                .iter()
                .map(|id| {
                    self.data
                        .ext
                        .mail
                        .iter()
                        .find(|a| &a.id == id)
                        .cloned()
                        .ok_or_else(|| "Mailbox unavailable.".to_owned())
                })
                .collect::<Result<Vec<_>>>()?;
            self.panel.agent_lookups.accounts = ids;
            self.panel.agent_lookups.folder_ticket = Some(ticket.clone());
            self.panel.agent_lookups.problem.clear();
            let rx = lookup(cx, 30, "Folders did not load in time.", move |channel| {
                common_folders(accounts.iter().map(|a| {
                    if channel.is_closed() {
                        return Err("Folder check expired.".into());
                    }
                    mail::access(a, "folders", "", 0)
                }))
            });
            cx.spawn(async move |this, cx| {
                if let Ok(result) = rx.recv().await {
                    let _ = this.update(cx, |a, cx| {
                        if a.editing == editor && a.modal == Some(Modal::Agent) {
                            a.receive_folders(&ticket, result);
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        } else {
            self.panel.agent_lookups.status_ticket = Some(ticket.clone());
            self.panel.agent_lookups.status_problem.clear();
            let rx = check_status(cx, &self.data, None);
            cx.spawn(async move |this, cx| {
                if let Ok(status) = rx.recv().await {
                    let _ = this.update(cx, |a, cx| {
                        let info = &mut a.panel.agent_lookups;
                        if a.editing == editor
                            && a.modal == Some(Modal::Agent)
                            && info.status_ticket.as_ref() == Some(&ticket)
                        {
                            match status {
                                Ok(states) => info.status = states,
                                Err(problem) => {
                                    info.status.clear();
                                    info.status_problem = problem;
                                }
                            }
                            info.status_ticket = None;
                            cx.notify();
                        }
                    });
                }
            })
            .detach();
        }
        Ok(())
    }
    pub fn refresh_connectors(&mut self, cx: &mut Context<Self>) {
        if self.view != View::Connections || self.panel.connector_ticket.is_some() {
            return;
        }
        let project = self.get("project_account").to_owned();
        let ticket = id();
        self.panel.connector_ticket = Some(ticket.clone());
        self.panel.connector_problem.clear();
        let rx = check_status(cx, &self.data, Some(&project));
        cx.spawn(async move |this, cx| {
            if let Ok(result) = rx.recv().await {
                let _ = this.update(cx, |a, cx| {
                    if a.panel.connector_ticket.as_ref() != Some(&ticket) {
                        return;
                    }
                    a.panel.connector_ticket = None;
                    if a.view == View::Connections && a.get("project_account") == project {
                        match result {
                            Ok(states) => a.panel.connector_state = states,
                            Err(e) => {
                                a.panel.connector_state.clear();
                                a.panel.connector_problem = e;
                            }
                        }
                        cx.notify();
                    }
                });
            }
        })
        .detach();
    }
    pub(super) fn lookup_error(&self, error: &str, retry: Cmd, cx: &mut Context<Self>) -> Div {
        let (key, name) = if matches!(&retry, Cmd::Extra(AgentProbe(true))) {
            ("folder-lookup-problem", "Retry loading folders")
        } else {
            ("connector-lookup-problem", "Retry connector status")
        };
        row()
            .flex_none()
            .gap(px(10.))
            .child(
                div()
                    .id(key)
                    .role(Role::Alert)
                    .flex_1()
                    .min_w_0()
                    .text_color(rgb(if self.dark { 0xff9188 } else { 0xb42318 }))
                    .child(error.to_owned()),
            )
            .child(self.button("Retry", retry, cx).aria_label(name).h(px(40.)))
    }
    fn receive_folders(&mut self, ticket: &str, result: Result<serde_json::Value>) {
        let mut ids = self.selected("account/");
        ids.sort();
        let info = &mut self.panel.agent_lookups;
        if info.folder_ticket.as_deref() != Some(ticket) {
            return;
        }
        info.folder_ticket = None;
        if ids.is_empty() || ids != info.accounts {
            return;
        }
        info.problem.clear();
        match result {
            Ok(rows) => {
                info.folders = rows
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|r| {
                        Some((
                            r["id"].as_str()?.to_string(),
                            r["name"].as_str()?.to_string(),
                        ))
                    })
                    .collect();
                if ids.len() == 1 && !info.folders.iter().any(|v| v.0 == "INBOX") {
                    info.folders.insert(0, ("INBOX".into(), "Inbox".into()));
                }
            }
            Err(e) => info.problem = e,
        }
    }
    fn refresh_row(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Div {
        row()
            .flex_none()
            .justify_between()
            .h(px(40.))
            .child(bold(label.to_owned()).text_size(px(if self.panel.mobile { 14. } else { 16. })))
            .child(
                self.hit(
                    match label {
                        "Connectors" => "Refresh connector status",
                        "Folder" => "Load folders",
                        _ => "Refresh tools",
                    },
                    cmd,
                    cx,
                )
                .size(px(40.))
                .justify_center()
                .child(self.mark(Mark::Refresh, 18.))
                .mr(px(10.)),
            )
    }
    fn tick(&self, on: bool) -> Div {
        self.check_mark(on).size(px(16.))
    }
    fn option_style(&self, d: Stateful<Div>, on: bool, mobile: bool) -> Stateful<Div> {
        d.when(!self.panel.behind_dialog, |d| {
            d.role(Role::CheckBox)
                .aria_toggled(if on { Toggled::True } else { Toggled::False })
        })
        .flex_1()
        .min_w_0()
        .min_h(px(52.))
        .gap(px(if mobile { 6. } else { 8. }))
        .p(px(if mobile { 10. } else { 12. }))
        .text_size(px(13.))
        .line_height(px(16.))
        .border_1()
        .border_color(self.line())
        .when(on, |d| {
            d.bg(rgb(if self.dark { 0x20344a } else { 0xe8f3ff }))
        })
    }
    fn connector_state(&self, keys: &[String], files: bool) -> (u32, &'static str) {
        let info = &self.panel.agent_lookups;
        if keys.is_empty() {
            return (0xb67804, "Not configured");
        }
        if info.status_ticket.is_some() {
            return (0xca8a14, "Checking connection");
        }
        let selected = keys.iter().any(|k| self.yes(k));
        let endpoints = keys.iter().filter(|k| !selected || self.yes(k));
        let mut ok = 0;
        let mut total = 0;
        for k in endpoints {
            total += 1;
            match info.status.get(k) {
                Some(true) => ok += 1,
                Some(false) => {}
                None if !info.status_problem.is_empty() => return (0xd04a40, "Status unavailable"),
                None => return (0xca8a14, "Checking connection"),
            }
        }
        match ok {
            0 => (
                0xd04a40,
                if files {
                    "Unavailable"
                } else {
                    "Not configured"
                },
            ),
            n if n < total => (
                0xb67804,
                if files {
                    "Some paths unavailable"
                } else {
                    "Some accounts not configured"
                },
            ),
            _ => (0x22914b, if files { "Available" } else { "Configured" }),
        }
    }
    pub fn agent_connectors(&self, mobile: bool, cx: &mut Context<Self>) -> Div {
        let info = &self.panel.agent_lookups;
        let mut body = col().flex_none().gap(px(8.)).mt(px(27.)).child(
            self.refresh_row("Connectors", op(AgentProbe(false)), cx)
                .mb(px(8.)),
        );
        if !info.status_problem.is_empty() {
            body = body.child(self.lookup_error(&info.status_problem, op(AgentProbe(false)), cx));
        }
        let groups: [(&str, &str, &[u8]); 3] = [
            ("gmail", "Gmail", include_bytes!("../../platform/gmail.svg")),
            (
                "zoho",
                "Zoho Mail",
                include_bytes!("../../platform/zoho.svg"),
            ),
            (
                "files",
                "File paths",
                include_bytes!("../../platform/files.svg"),
            ),
        ];
        let cols = if mobile { 2 } else { 3 };
        for chunk in groups.chunks(cols) {
            let mut r = row().flex_none().items_stretch().gap(px(8.));
            for &(kind, title, logo) in chunk {
                let keys = self.connector_keys(kind);
                let on = keys.iter().any(|k| self.yes(k)) || self.yes(&format!("provider/{kind}"));
                let (color, status) = self.connector_state(&keys, kind == "files");
                let title = if kind == "gmail" {
                    self.data
                        .ext
                        .mail
                        .iter()
                        .find(|a| provider(a) == kind && self.yes(&format!("account/{}", a.id)))
                        .and_then(|a| a.email.split('@').next())
                        .unwrap_or(title)
                } else {
                    title
                };
                let selected = keys.iter().filter(|k| self.yes(k)).collect::<Vec<_>>();
                let tip = if kind != "files" && selected.len() == 1 {
                    let mailbox = self
                        .data
                        .ext
                        .mail
                        .iter()
                        .find(|a| format!("account/{}", a.id) == *selected[0])
                        .map_or(title, |a| a.email.as_str());
                    format!("{mailbox}, {status}")
                } else {
                    format!("{title}, {status}")
                };
                let option = self
                    .hit(title, op(Provider(kind.into())), cx)
                    .aria_label(tip.clone())
                    .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(tip.clone())).into())
                    .child(self.tick(on))
                    .child(
                        gpui::img(screens::connector_logo(logo, cx))
                            .size(px(20.))
                            .flex_none(),
                    )
                    .child(div().min_w_0().flex_1().truncate().child(title.to_owned()))
                    .child(div().size(px(8.)).flex_none().bg(rgb(color)).rounded_full())
                    .when(keys.is_empty() && kind != "files", |d| {
                        d.cursor_default().opacity(0.85)
                    });
                r = r.child(self.option_style(option, on, mobile));
            }
            for _ in chunk.len()..cols {
                r = r.child(space().px(px(if mobile { 11. } else { 13. })));
            }
            body = body.child(r);
        }
        for (group, _, _) in groups {
            let keys = self.connector_keys(group);
            if !self.yes(&format!("provider/{group}")) && !keys.iter().any(|k| self.yes(k)) {
                continue;
            }
            if group == "files" {
                let mut paths = self
                    .connection_group("File paths")
                    .flex_none()
                    .gap(px(8.))
                    .mt(px(18.))
                    .border_color(self.line())
                    .rounded(px(8.))
                    .px(px(16.))
                    .pt(px(24.))
                    .pb(px(if keys.is_empty() { 16. } else { 24. }));
                if keys.is_empty() {
                    paths = paths.child(
                        bar().child(
                            self.button("Refresh paths", op(AgentProbe(false)), cx)
                                .h(px(44.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD),
                        ),
                    );
                }
                for c in self
                    .data
                    .connections
                    .iter()
                    .filter(|c| c.folder_connection())
                {
                    let k = format!("conn/{}", c.id);
                    let path = crate::project_paths::display(c);
                    let access = if !c.writable {
                        "Read only"
                    } else if c.project_path.is_none()
                        && (!c.immutable.is_empty() || !c.write_paths.is_empty())
                    {
                        "Limited write access"
                    } else {
                        "Read and write"
                    };
                    let active = self.yes(&k);
                    paths = paths.child(
                        self.hit(format!("{path} · {access}"), Cmd::Toggle(k), cx)
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::CheckBox).aria_toggled(if active {
                                    Toggled::True
                                } else {
                                    Toggled::False
                                })
                            })
                            .min_h(px(40.))
                            .flex_none()
                            .gap(px(10.))
                            .py(px(6.))
                            .child(self.check_mark(active))
                            .child(
                                col()
                                    .min_w_0()
                                    .flex_1()
                                    .gap(px(6.))
                                    .text_size(px(13.))
                                    .line_height(px(16.))
                                    .child(bold(path))
                                    .child(
                                        self.label(access).text_size(px(12.)).line_height(px(15.)),
                                    ),
                            ),
                    );
                }
                body = body.child(paths);
            } else {
                let mut choices: Vec<_> = self
                    .data
                    .ext
                    .mail
                    .iter()
                    .filter(|a| provider(a) == group)
                    .map(|a| (format!("account/{}", a.id), a.email.clone()))
                    .collect();
                let active = keys.iter().filter(|k| self.yes(k)).collect::<Vec<_>>();
                let multiple = active.len() > 1 || self.yes(&format!("multi/{group}"));
                let current = if multiple {
                    "multiple"
                } else {
                    active.first().map_or("Select account", |s| s.as_str())
                };
                if choices.len() > 1 {
                    choices.push(("multiple".into(), "Multiple accounts".into()));
                }
                body = body.child(
                    self.combo(
                        &format!("mail_account/{group}"),
                        if group == "gmail" {
                            "Gmail account"
                        } else {
                            "Zoho Mail account"
                        },
                        current,
                        choices,
                        cx,
                    )
                    .mt(px(8.))
                    .line_height(px(18.)),
                );
                if multiple {
                    for a in self.data.ext.mail.iter().filter(|a| provider(a) == group) {
                        let k = format!("account/{}", a.id);
                        let title = format!("{} · {}", mail::connector(a), a.email);
                        body = body.child(self.check(&k, &title, self.yes(&k), cx));
                    }
                }
            }
        }
        let selected = self.selected("account/");
        if !selected.is_empty() {
            body = body.child(self.field("query", "Search", 44., cx).mt(px(10.)));
            body = body.child(self.refresh_row("Folder", op(AgentProbe(true)), cx));
            let mut ids = selected;
            ids.sort();
            if !info.folders.is_empty() && info.accounts == ids {
                let current = self.get("mailbox");
                let mut choices = info.folders.clone();
                if !current.is_empty() && !choices.iter().any(|(id, _)| id == current) {
                    choices.insert(0, (current.into(), current.into()));
                }
                body = body.child(self.combo("mailbox", "", current, choices, cx));
            } else {
                body = body.child(self.input("mailbox", "Folder", "INBOX", 44., cx));
            }
            if !info.problem.is_empty() {
                body = body.child(self.lookup_error(&info.problem, op(AgentProbe(true)), cx));
            }
            body = body.child(self.check(
                "new_mail_only",
                "Process new messages only",
                self.yes("new_mail_only"),
                cx,
            ));
        }
        body
    }
    pub fn agent_tools(&self, mobile: bool, cx: &mut Context<Self>) -> Div {
        let mut section = col()
            .flex_none()
            .gap(px(8.))
            .mt(px(24.))
            .child(self.refresh_row("Tools", op(RefreshCatalog), cx).mb(px(8.)))
            .child(
                bar().mb(px(4.)).child(
                    self.hit("Add research tools", op(ResearchTools), cx)
                        .h(px(36.))
                        .px(px(2.))
                        .text_size(px(13.))
                        .child(div().underline().child("Add research tools")),
                ),
            );
        let mut tools = self.data.definitions();
        tools.retain(|(key, _, _)| self.data.available(key));
        for key in self.selected("tool/") {
            if !tools.iter().any(|t| t.0 == key) {
                tools.push((key.clone(), format!("{key} (unavailable)"), String::new()));
            }
        }
        let cols = if mobile { 2 } else { 3 };
        for chunk in tools.chunks(cols) {
            let mut r = row().items_stretch().gap(px(8.)).flex_none();
            for (key, name, summary) in chunk {
                let k = format!("tool/{key}");
                let on = self.yes(&k);
                let id = self.data.tool_id(key).to_owned();
                let card = self
                    .hit(name, Toggle(k), cx)
                    .aria_description(id.clone())
                    .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(id.clone())).into())
                    .child(self.tick(on))
                    .child(self.symbol("tool", 16.))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(2.))
                            .child(div().line_height(px(15.)).child(name.clone()))
                            .when(!summary.is_empty(), |d| {
                                d.child(
                                    self.label(summary.clone())
                                        .text_size(px(13.))
                                        .line_height(px(18.85)),
                                )
                            }),
                    );
                r = r.child(self.option_style(card, on, mobile));
            }
            for _ in chunk.len()..cols {
                r = r.child(space());
            }
            section = section.child(r);
        }
        section
    }
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use super::{Account, Cmd, Desktop, Modal, Provider, TestAppContext, op};
    #[gpui::test]
    fn status_uses_the_selected_endpoints_even_during_a_refresh(cx: &mut TestAppContext) {
        cx.add_window(Desktop::new)
            .update(cx, |a, _, _| {
                let keys = ["account/one".to_string(), "account/two".to_string()];
                let info = &mut a.panel.agent_lookups;
                info.status.insert(keys[0].clone(), true);
                info.status.insert(keys[1].clone(), false);
                a.put(&keys[1], "true");
                assert_eq!(a.connector_state(&keys, false).1, "Not configured");
                a.put(&keys[0], "true");
                assert_eq!(
                    a.connector_state(&keys, false).1,
                    "Some accounts not configured"
                );
                a.put(&keys[1], "false");
                assert_eq!(a.connector_state(&keys, false).1, "Configured");
                a.panel.agent_lookups.status_ticket = Some("refresh".into());
                assert_eq!(a.connector_state(&keys, false).1, "Checking connection");
            })
            .unwrap();
    }
    #[gpui::test]
    fn file_list_never_grants_on_expand_and_checks_the_selected_file(cx: &mut TestAppContext) {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("outline.txt");
        std::fs::write(&path, "Example").unwrap();
        let c = crate::store::Connection {
            id: "one".into(),
            name: "Outline".into(),
            folder: dir.path().to_string_lossy().into_owned(),
            project_path: Some("outline.txt".into()),
            readable: vec!["outline.txt".into()],
            ..Default::default()
        };
        assert!(super::endpoint_available(&c));
        assert_eq!(
            std::path::PathBuf::from(crate::project_paths::display(&c)),
            path
        );
        std::fs::remove_file(&path).unwrap();
        assert!(!super::endpoint_available(&c));
        cx.add_window(Desktop::new)
            .update(cx, |d, _, cx| {
                d.open(Modal::Agent, String::new());
                d.dispatch(op(Provider("files".into())), cx);
                assert!(d.yes("provider/files"));
                assert!(d.needs_file_selection());
                d.data.connections.push(c);
                d.put("name", "Example");
                assert_eq!(
                    d.save(cx).unwrap_err(),
                    "Select a file path or clear File paths."
                );
                assert!(d.data.agents.is_empty());
                assert!(d.selected("conn/").is_empty());
                d.dispatch(Cmd::Toggle("conn/one".into()), cx);
                assert!(d.yes("conn/one"));
                assert!(!d.needs_file_selection());
                // Reopen a previously saved selection with no expansion flag.
                d.form.remove("provider/files");
                d.dispatch(Cmd::Toggle("conn/one".into()), cx);
                assert!(d.needs_file_selection());
                d.yaml = true;
                assert!(!d.needs_file_selection());
                d.yaml = false;
                d.dispatch(op(Provider("files".into())), cx);
                assert!(!d.needs_file_selection());
                assert!(!d.yes("conn/one") && !d.yes("provider/files"));
            })
            .unwrap();
    }
    #[gpui::test]
    fn research_shortcut_is_atomic_and_preserves_existing_grants_across_restart(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, cx| {
                d.open(Modal::Agent, String::new());
                d.put("scheduled", "false");
                d.put("name", "Reader");
                d.put("instructions", "Review an archive.");
                d.put("kind", "Research");
                d.dispatch(Cmd::Toggle("tool/read_sources".into()), cx);
                for _ in 0..2 {
                    d.dispatch(op(super::ResearchTools), cx);
                }
                assert!(!d.yes("tool/computer"));
                d.dispatch(Cmd::Save, cx);
                assert_eq!(d.modal, None, "{}", d.error);
                let saved: crate::store::Store =
                    serde_json::from_value(serde_json::json!(d.data)).unwrap();
                let agent = saved.agents[0].agent();
                let mut tools = agent.tools.clone();
                tools.sort();
                assert_eq!(
                    tools,
                    [
                        "document",
                        "hyper_web_crawler",
                        "read_sources",
                        "research_browser",
                        "research_plan",
                        "search",
                        "search_engine"
                    ]
                );
                assert!(!agent.scheduled);
                d.open(Modal::Agent, agent.id);
                for key in [
                    "save_page",
                    "email_processor",
                    "open_page",
                    "code",
                    "youtube",
                    "run_progress",
                    "family",
                    "save_finding",
                    "census_reader",
                    "research",
                ] {
                    d.dispatch(Cmd::Toggle(format!("tool/{key}")), cx);
                }
                assert_eq!(d.selected("tool/").len(), 16);
                assert!(!d.yes("tool/research"));
                d.put("tool/document", "false");
                d.put("tool/search", "false");
                d.put("tool/research", "true");
                let before = d.selected("tool/");
                assert!(d.add_research_tools().is_err());
                assert_eq!(before, d.selected("tool/"));
                d.data.ext.disabled.push("document".into());
                d.add_research_tools().unwrap();
                assert!(!d.yes("tool/document") && d.yes("tool/search"));
            })
            .unwrap();
    }
    #[gpui::test]
    fn status_and_folder_timeouts_preserve_drafts_and_reject_late_results(cx: &mut TestAppContext) {
        use std::time::Duration;
        let (app, cx) = cx.add_window_view(Desktop::new);
        let old = app.update_in(cx, |d, _, cx| {
            d.data.ext.mail.push(Account {
                id: "a".into(),
                provider: "Gmail".into(),
                email: "test@example.org".into(),
                ..Default::default()
            });
            d.dispatch(Cmd::Open(Modal::Agent, String::new()), cx);
            d.dispatch(op(Provider("gmail".into())), cx);
            assert!(d.panel.agent_lookups.status_ticket.is_some());
            d.put("mailbox", "Work");
            d.put("instructions", "Draft");
            d.probe_agent(true, cx).unwrap();
            d.probe_agent(false, cx).unwrap();
            d.panel.agent_lookups.folder_ticket.clone().unwrap()
        });
        cx.run_until_parked();
        cx.update(|_, app| app.background_executor().clone())
            .advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            let info = &d.panel.agent_lookups;
            assert!(info.status_ticket.is_none());
            assert!(!info.status_problem.is_empty());
            assert!(info.folder_ticket.is_some());
            assert!(!d.panel.busy);
            d.probe_agent(false, cx).unwrap();
            assert!(d.panel.agent_lookups.status_problem.is_empty());
            d.put("instructions", "Revised");
        });
        cx.run_until_parked();
        cx.update(|_, app| app.background_executor().clone())
            .advance_clock(Duration::from_secs(20));
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            let info = &d.panel.agent_lookups;
            assert!(info.folder_ticket.is_none() && !info.problem.is_empty());
            d.probe_agent(true, cx).unwrap();
            let next = d.panel.agent_lookups.folder_ticket.clone().unwrap();
            d.receive_folders(&old, Ok(serde_json::json!([{"id":"late","name":"Late"}])));
            assert_eq!(d.panel.agent_lookups.folder_ticket.as_ref(), Some(&next));
            d.receive_folders(&next, Ok(serde_json::json!([{"id":"Work","name":"Work"}])));
            assert_eq!(d.panel.agent_lookups.folders.len(), 2);
            assert!(d.panel.agent_lookups.problem.is_empty());
            assert_eq!(d.get("mailbox"), "Work");
            assert_eq!(d.get("instructions"), "Revised");
            assert_eq!(d.selected("account/"), ["a"]);
        });
    }
    #[gpui::test]
    fn connector_refresh_is_independent_of_writes_and_the_selected_project(
        cx: &mut TestAppContext,
    ) {
        use std::time::Duration;
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |d, _, cx| {
            d.go(crate::View::Connections);
            d.put("project_account", "old");
            d.refresh_connectors(cx);
            assert!(!d.panel.busy && d.panel.connector_ticket.is_some());
            d.put("project_account", "new");
            assert!(d.panel.connector_ticket.is_none());
        });
        cx.run_until_parked();
        cx.update(|_, app| app.background_executor().clone())
            .advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            assert!(d.panel.connector_problem.is_empty());
            d.refresh_connectors(cx);
            assert!(d.panel.connector_ticket.is_some());
        });
        cx.run_until_parked();
        cx.update(|_, app| app.background_executor().clone())
            .advance_clock(Duration::from_secs(11));
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            assert!(!d.panel.connector_problem.is_empty());
            assert!(!d.panel.busy && d.panel.connector_ticket.is_none());
            d.refresh_connectors(cx);
            assert!(d.panel.connector_ticket.is_some());
            assert!(d.panel.connector_problem.is_empty());
        });
    }
    #[test]
    fn shared_folders_intersect_identifiers_and_reject_partial_results() {
        use serde_json::json;
        let first = json!([{"id":"Inbox","name":"Inbox"},{"id":"labels-1","name":"Work"},{"id":"A","name":"A"},{"id":"A","name":"A"},{"id":"only","name":"Private"}]);
        let second = json!([{"id":"INBOX","name":"Boîte"},{"id":"labels-2","name":"Work"},{"id":"A","name":"A"},{"id":"only","name":"Different"}]);
        let rows = super::common_folders([Ok(first.clone()), Ok(second)]).unwrap();
        assert_eq!(
            rows,
            json!([{"id":"INBOX","name":"Inbox"},{"id":"A","name":"A"}])
        );
        assert!(super::common_folders([Ok(first.clone()), Ok(json!([]))]).is_err());
        assert!(super::common_folders([Ok(first), Err("offline".into())]).is_err());
    }
    #[gpui::test]
    fn folder_results_belong_only_to_the_open_mailbox(cx: &mut TestAppContext) {
        let w = cx.add_window(Desktop::new);
        w.update(cx, |d, _, cx| {
            for (id, provider) in [("a", "Gmail"), ("b", "Zoho Mail")] {
                d.data.ext.mail.push(Account {
                    id: id.into(),
                    provider: provider.into(),
                    email: format!("{id}@example.org"),
                    ..Default::default()
                });
            }
            d.dispatch(Cmd::Open(Modal::Agent, String::new()), cx);
            d.put("name", "Folder draft");
            d.dispatch(op(Provider("gmail".into())), cx);
            d.put("mailbox", "Personal");
            d.probe_agent(true, cx).unwrap();
            let old = d.panel.agent_lookups.folder_ticket.clone().unwrap();
            d.dispatch(op(Provider("gmail".into())), cx);
            d.dispatch(op(Provider("zoho".into())), cx);
            assert_eq!(d.get("mailbox"), "INBOX");
            d.probe_agent(true, cx).unwrap();
            let current = d.panel.agent_lookups.folder_ticket.clone().unwrap();
            d.receive_folders(&old, Ok(serde_json::json!([{"id":"old","name":"Old"}])));
            assert!(d.panel.agent_lookups.folders.is_empty());
            d.put("mailbox", "Manual");
            let rows = (0..500)
                .map(|i| serde_json::json!({"id":format!("id-{i}"),"name":format!("Team {i}")}))
                .collect();
            d.receive_folders(&current, Ok(serde_json::Value::Array(rows)));
            assert_eq!(d.panel.agent_lookups.folders.len(), 501);
            assert_eq!(d.panel.agent_lookups.folders.last().unwrap().0, "id-499");
            assert_eq!(d.get("mailbox"), "Manual");
            d.probe_agent(true, cx).unwrap();
            d.probe_agent(false, cx).unwrap();
            d.put("instructions", "Check the draft");
            d.put("time", "14:30");
            d.dispatch(Cmd::Save, cx);
            let saved = &d.data.agents[0].settings;
            assert_eq!(saved.policy.mail, ["b"]);
            assert_eq!(saved.policy.mailbox, "Manual");
            assert_eq!(saved.instructions, "Check the draft");
            assert_eq!(saved.time, "14:30");
        })
        .unwrap();
    }
}
