//! Mail connection setup runs separately from browsing the selected mailbox.
use super::*;
use panels::{Layer, Operation::*, bar, op, show};
use widgets::*;

const SCOPES: &str = "ZohoMail.accounts.READ,ZohoMail.folders.READ,ZohoMail.messages.READ";
const SEND: &str = "ZohoMail.accounts.READ,ZohoMail.messages.CREATE";

fn matches_reconnect(saved: &Account, result: &Account) -> bool {
    saved.id == result.id
        && saved.project == result.project
        && saved.provider == result.provider
        && saved.host == result.host
        && saved.oauth == result.oauth
        && !saved.email.is_empty()
        && saved.email.eq_ignore_ascii_case(&result.email)
}
#[::core::prelude::v1::test]
fn reconnect_requires_the_original_mailbox_after_authorization() {
    let saved = Account {
        id: "mail".into(),
        provider: "Gmail".into(),
        email: "demo@example.test".into(),
        project: "sample".into(),
        host: "imap.gmail.com".into(),
        oauth: true,
    };
    let mut other = saved.clone();
    other.email.make_ascii_uppercase();
    assert!(matches_reconnect(&saved, &other));
    other.email = "other@example.test".into();
    assert!(!matches_reconnect(&saved, &other));
    assert!(!matches_reconnect(
        &saved,
        &Account {
            project: "second".into(),
            ..saved.clone()
        }
    ));
    assert!(!matches_reconnect(
        &saved,
        &Account {
            oauth: false,
            ..saved.clone()
        }
    ));
}
fn client_pair(client: &str, secret: &str) -> Result<[String; 2]> {
    let valid =
        |s: &str| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control);
    if !valid(client) || !valid(secret) {
        return Err("Enter the Google OAuth client ID and secret.".into());
    }
    Ok([client.trim().to_owned(), secret.trim().to_owned()])
}
fn imported_client(input: &[u8]) -> Result<[String; 2]> {
    if input.len() > 65536 {
        return Err("OAuth file exceeds 64 KiB.".into());
    }
    let json: serde_json::Value =
        serde_json::from_slice(input).map_err(|_| "Invalid OAuth JSON.")?;
    let app = &json["installed"];
    client_pair(
        app["client_id"].as_str().unwrap_or_default(),
        app["client_secret"].as_str().unwrap_or_default(),
    )
}
// Unsaved new-account fields only. Credentials never enter the draft or the workspace.
pub struct Draft {
    address: String,
    host: String,
}
impl Desktop {
    pub(super) fn unsaved_mail_setup(&self) -> bool {
        !self.panel.imap_drafts.is_empty()
            || self.mail_detail()
                && (!self.get("password").is_empty()
                    || ((!self.get("oauth_client").is_empty()
                        || !self.get("client_secret").is_empty())
                        && !self.saved_client())
                    || self.get("mail_id").is_empty()
                        && (!self.get("ext_email").trim().is_empty()
                            || self.get("mail_provider") == "Zoho"
                                && !matches!(self.get("ext_host"), "" | "imap.zoho.com")))
    }
    pub(super) fn remember_imap_draft(&mut self) {
        let project = self.get("project_account");
        let provider = self.get("mail_provider");
        if !self.mail_detail()
            || !self.get("mail_id").is_empty()
            || !matches!(provider, "Gmail" | "Zoho")
            || !self.data.projects.iter().any(|p| p.id == project)
        {
            return;
        }
        let key = (project.to_owned(), provider.to_owned());
        let address = self.get("ext_email").trim();
        let host = self.get("ext_host").trim();
        if address.len() > 320
            || host.len() > 253
            || (address.is_empty() && (provider == "Gmail" || host == "imap.zoho.com"))
        {
            self.panel.imap_drafts.remove(&key);
            return;
        }
        let draft = Draft {
            address: address.to_owned(),
            host: host.to_owned(),
        };
        self.panel.imap_drafts.insert(key, draft);
    }
    pub fn mail_detail(&self) -> bool {
        self.view == View::Connections && !self.get("mail_provider").is_empty()
    }
    pub fn back_to_connectors(&mut self) {
        let project = self.get("project_account").to_owned();
        self.go(View::Connections);
        self.put("project_account", project);
    }
    pub fn cancel_sign_in(&mut self) {
        if let Some(token) = self.panel.sign_in.take() {
            token.store(true, Ordering::Release);
        }
        self.clear_passwords();
        self.editor = Default::default();
    }
    pub fn open_mail_settings(&mut self, provider: &str, key: &str) -> Result<()> {
        let project = self.get("project_account").to_owned();
        if !matches!(provider, "Gmail" | "Zoho" | "Talk2Machine")
            || !self.data.projects.iter().any(|p| p.id == project)
        {
            return Err("Select a project.".into());
        }
        let account = if key.is_empty() {
            None
        } else {
            Some(
                self.data
                    .ext
                    .mail
                    .iter()
                    .find(|a| a.id == key && a.project == project && mail::connector(a) == provider)
                    .ok_or("Mailbox unavailable.")?
                    .clone(),
            )
        };
        self.back_to_connectors();
        self.put("mail_provider", provider);
        self.put("mail_id", key);
        self.put("mail_form", id());
        self.put(
            "ext_host",
            if provider == "Gmail" {
                "imap.gmail.com"
            } else {
                "imap.zoho.com"
            },
        );
        self.put("ext_region", "com");
        self.put("ext_oauth", (provider == "Talk2Machine").to_string());
        if let Some(a) = account {
            self.put("ext_email", a.email);
            self.put(if a.oauth { "ext_region" } else { "ext_host" }, a.host);
            self.put("ext_oauth", a.oauth.to_string());
            self.put(
                "ext_authorize",
                (provider == "Talk2Machine" && !self.data.ext.reply_accounts.contains(key))
                    .to_string(),
            );
        } else if let Some(draft) = self
            .panel
            .imap_drafts
            .remove(&(project, provider.to_owned()))
        {
            self.put("ext_email", draft.address);
            if provider == "Zoho" {
                self.put("ext_host", draft.host);
            }
        }
        Ok(())
    }
    fn google_setup(&self) -> bool {
        self.mail_detail()
            && self.get("mail_provider") == "Gmail"
            && (self.get("mail_id").is_empty()
                || self
                    .selected_mailbox()
                    .is_some_and(|a| a.oauth && mail::sign_in_needed(&a.id)))
            && self.panel.overlay.is_none()
            && self.panel.sign_in.is_none()
            && self.yes("ext_oauth")
    }
    fn saved_client(&self) -> bool {
        let saved = self.get("google_saved_version");
        !saved.is_empty()
            && client_pair(self.get("oauth_client"), self.get("client_secret"))
                .is_ok_and(|pair| engine::version(&json!(pair).to_string()) == saved)
    }
    fn restore_google_fields(&mut self, form: &str, pair: [String; 2]) {
        if !self.google_setup()
            || self.get("mail_form") != form
            || !self.get("oauth_client").is_empty()
            || !self.get("client_secret").is_empty()
            || self.yes("show_client_secret")
        {
            return;
        }
        self.put(
            "google_saved_version",
            engine::version(&json!(pair).to_string()),
        );
        let [client, secret] = pair;
        self.put("oauth_client", client);
        self.put("client_secret", secret);
    }
    pub fn refresh_google_client(&mut self, _cx: &mut Context<Self>) {
        if !self.google_setup() {
            return;
        }
        let form = id();
        self.put("mail_form", form.clone());
        if let Some(pair) = self.google_session.as_deref().cloned() {
            self.restore_google_fields(&form, pair);
        }
    }
    fn google_edit_version(&self) -> String {
        engine::version(&json!([self.get("oauth_client"), self.get("client_secret")]).to_string())
    }
    fn save_google_pair(&mut self, pair: [String; 2]) -> Result<()> {
        let raw = json!(pair).to_string();
        self.google_session = Some(zeroize::Zeroizing::new(pair.clone()));
        self.put("mail_form", id());
        self.put("google_saved_version", engine::version(&raw));
        let [client, secret] = pair;
        self.put("oauth_client", client);
        self.put("client_secret", secret);
        self.form.remove("show_client_secret");
        self.editor = Default::default();
        Ok(())
    }
    pub fn google_client(&mut self, import: bool, cx: &mut Context<Self>) -> Result<()> {
        if !self.google_setup() {
            return Err("Open Gmail setup.".into());
        }
        if !import {
            let pair = client_pair(self.get("oauth_client"), self.get("client_secret"))?;
            self.save_google_pair(pair)?;
            return Ok(());
        }
        let form = id();
        self.put("mail_form", form.clone());
        let before = self.google_edit_version();
        let prompt = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Import Google OAuth JSON".into()),
        });
        cx.spawn(async move |this, cx| {
            let Ok(Ok(Some(paths))) = prompt.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let result = cx
                .background_executor()
                .spawn(async move {
                    use std::io::Read;
                    if !path
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() <= 65536)
                    {
                        return Err("Choose an OAuth JSON file up to 64 KiB.".into());
                    }
                    let mut buf = vec![];
                    std::fs::File::open(path)
                        .and_then(|f| f.take(65537).read_to_end(&mut buf))
                        .map_err(|_| "Cannot read the OAuth file.")?;
                    imported_client(&buf)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                if app.get("mail_form") != form || !app.google_setup() {
                    return;
                }
                if app.google_edit_version() != before {
                    app.error = "Credentials changed. Select the file again.".into();
                } else if let Err(e) = result.and_then(|pair| app.save_google_pair(pair)) {
                    app.error = e;
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    pub fn begin_sign_in(&mut self, oauth: bool, cx: &mut Context<Self>) -> Result<()> {
        if self.panel.sign_in.is_some()
            || self.panel.overlay.is_some()
            || !self.mail_detail()
            || !self.recovery.failure.is_empty()
        {
            return Err("Finish the pending operation first.".into());
        }
        let project = self.get("project_account").to_owned();
        if !self.data.projects.iter().any(|p| p.id == project) {
            return Err("Select a project.".into());
        }
        let provider = self.get("mail_provider").to_owned();
        let mut a = self.mail_account(&provider, project.clone())?;
        if provider == "Gmail" {
            a.oauth = oauth;
        }
        let old = self.get("mail_id").to_owned();
        if !old.is_empty() {
            let saved = self
                .data
                .ext
                .mail
                .iter()
                .find(|m| m.id == old && m.project == project && mail::connector(m) == provider)
                .ok_or("Select an account.")?;
            if saved.oauth != a.oauth
                || (saved.oauth && !mail::sign_in_needed(&old))
                || !a.email.eq_ignore_ascii_case(&saved.email)
                || a.host != saved.host
            {
                return Err("Add a separate connection for this account.".into());
            }
            a.id = old.clone();
        }
        let google = a.provider == "Gmail" && a.oauth;
        if google && (!self.google_setup() || !self.saved_client()) {
            return Err("Enter your credentials for this session.".into());
        }
        let password = if google {
            String::new()
        } else {
            self.get("password").to_owned()
        };
        let [client, secret] = if google {
            let pair = client_pair(self.get("oauth_client"), self.get("client_secret"))?;
            if self.google_session.as_deref() != Some(&pair) {
                return Err("Enter the Google OAuth credentials again.".into());
            }
            pair
        } else if a.oauth {
            [
                self.get("oauth_client").to_owned(),
                self.get("client_secret").to_owned(),
            ]
        } else {
            Default::default()
        };
        let stop = Cancel::default();
        self.panel.sign_in = Some(stop.clone());
        self.clear_passwords();
        self.editor = Default::default();
        cx.spawn(async move |this, cx| {
            let guard = stop.clone();
            let result = cx
                .background_executor()
                .spawn(async move { mail::connect(a, password, client, secret, &guard) })
                .await;
            let _ = this.update(cx, |app, cx| {
                if !app
                    .panel
                    .sign_in
                    .as_ref()
                    .is_some_and(|s| std::sync::Arc::ptr_eq(s, &stop))
                {
                    return;
                }
                app.panel.sign_in = None;
                if stop.load(Ordering::Acquire)
                    || app.get("project_account") != project
                    || app.get("mail_id") != old
                    || app.get("mail_provider") != provider
                    || !app.data.projects.iter().any(|p| p.id == project)
                {
                    return;
                }
                match result.and_then(|(account, record)| {
                    if !old.is_empty()
                        && !app
                            .data
                            .ext
                            .mail
                            .iter()
                            .any(|saved| saved.id == old && matches_reconnect(saved, &account))
                    {
                        return Err("Sign in with the original mailbox and provider.".into());
                    }
                    if let Some(other) = app.data.ext.mail.iter().find(|v| {
                        v.project == project
                            && v.id != account.id
                            && v.provider == account.provider
                            && v.oauth == account.oauth
                            && v.email.eq_ignore_ascii_case(&account.email)
                    }) {
                        return Err(format!("Already connected as {}.", other.email));
                    }
                    mail::session_credential(&account.id, Some(&record))?;
                    Ok(account)
                }) {
                    Ok(saved) => {
                        if saved.oauth {
                            // A new read-only token does not restore sending rights.
                            app.data.ext.reply_accounts.remove(&saved.id);
                        }
                        app.data.ext.mail.retain(|v| v.id != saved.id);
                        app.put("mail_id", saved.id.clone());
                        app.data.ext.mail.push(saved);
                        app.persist();
                        app.back_to_connectors();
                    }
                    Err(e) => {
                        app.error = e;
                        app.refresh_google_client(cx);
                    }
                }
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
}
impl Desktop {
    fn account_button(
        &self,
        title: &str,
        cmd: Cmd,
        primary: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        (if primary {
            self.primary(title, cmd, cx)
        } else {
            self.button(title, cmd, cx)
        })
        .h(px(44.))
        .px(px(16.))
        .text_size(px(13.))
        .font_weight(FontWeight::SEMIBOLD)
    }
    fn secret_row(&self, key: &str, label: &str, cx: &mut Context<Self>) -> Div {
        let show = format!("show_{key}");
        let visible = self.yes(&show);
        let action = if visible { "Hide" } else { "Show" };
        let field = if key == "password" {
            "email password"
        } else {
            "Gmail client secret"
        };
        row()
            .gap(px(8.))
            .child(
                div()
                    .min_w_0()
                    .flex_1()
                    .child(self.input(key, label, "", 44., cx)),
            )
            .child(
                self.account_button(action, Toggle(show), false, cx)
                    .aria_label(format!("{action} {field}"))
                    .aria_toggled(if visible {
                        Toggled::True
                    } else {
                        Toggled::False
                    }),
            )
    }
    fn selected_mailbox(&self) -> Option<&Account> {
        if !self.mail_detail() || self.get("mail_form").is_empty() {
            return None;
        }
        self.data.ext.mail.iter().find(|a| {
            a.id == self.get("mail_id")
                && a.project == self.get("project_account")
                && mail::connector(a) == self.get("mail_provider")
        })
    }
    fn finish_mail_probe(&mut self, ticket: &str, form: &str, target: &Account, success: bool) {
        if self
            .panel
            .mail_probe
            .as_ref()
            .is_none_or(|(id, state)| id != ticket || state.is_some())
        {
            return;
        }
        self.panel.mail_probe = None;
        if self.get("mail_form") == form
            && self
                .selected_mailbox()
                .is_some_and(|a| json!(a) == json!(target))
        {
            self.panel.mail_probe = Some((ticket.to_owned(), Some(success)));
        }
    }
    pub fn test_mailbox(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.panel.sign_in.is_some()
            || self.panel.overlay.is_some()
            || matches!(self.panel.mail_probe, Some((_, None)))
        {
            return Ok(());
        }
        let account = self
            .selected_mailbox()
            .cloned()
            .ok_or("Select a saved mailbox.")?;
        mail::check_binding(&account)?;
        let form = self.get("mail_form").to_owned();
        let ticket = id();
        self.panel.mail_probe = Some((ticket.clone(), None));
        let target = account.clone();
        cx.spawn(async move |this, cx| {
            let success = cx
                .background_executor()
                .spawn(async move {
                    // Use the existing vault binding and provider endpoints. Never send
                    // the response, account details or provider errors to a model.
                    mail::probe(&target, mail::access)
                })
                .await;
            let _ = this.update(cx, |app, cx| {
                app.finish_mail_probe(&ticket, &form, &account, success);
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    fn account_status(&self, kind: &str, saved: Option<&Account>) -> Div {
        let message = saved.map_or("Not connected", |a| a.email.as_str());
        let state = saved.and(self.panel.mail_probe.as_ref()).map(|(_, v)| *v);
        let color = match state {
            Some(Some(true)) => 0x2b995c,
            Some(Some(false)) => {
                if self.dark {
                    0xff9188
                } else {
                    0xb42318
                }
            }
            _ => 0xb67708,
        };
        bar()
            .justify_between()
            .gap(px(12.))
            .child(
                bold(kind.to_owned())
                    .text_size(px(if kind == "IMAP" { 14. } else { 16. }))
                    .line_height(px(17.)),
            )
            .child(
                row()
                    .min_w_0()
                    .gap(px(8.))
                    .child(div().size(px(8.)).rounded_full().flex_none().bg(rgb(color)))
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .child(message.to_string()),
                    ),
            )
    }
    fn account_section(&self) -> Div {
        col()
            .flex_none()
            .border_1()
            .border_color(self.line())
            .rounded(px(12.))
            .p(px(if self.panel.mobile { 20. } else { 24. }))
    }
    fn connected_actions(&self, a: &Account, cx: &mut Context<Self>) -> Div {
        let title = if !a.oauth {
            "Open email"
        } else if a.provider == "Gmail" {
            "Open Gmail"
        } else {
            "Open inbox"
        };
        let (label, checking) = match self.panel.mail_probe.as_ref().map(|(_, v)| *v) {
            Some(None) => ("Checking…", true),
            Some(Some(true)) => ("Connected", false),
            Some(Some(false)) => ("Test failed · Retry", false),
            None => ("Test connection", false),
        };
        bar()
            .when(!a.oauth, |d| {
                d.child(self.account_button("Save connection", op(MailConnect(false)), true, cx))
            })
            .child(self.account_button(title, show(Layer::Inbox, &a.id), false, cx))
            .child(
                self.account_button(label, op(TestMailbox), false, cx)
                    .aria_label(format!("Test mailbox connection. {label}"))
                    .when(checking, |d| d.opacity(0.65)),
            )
            .child(self.account_button(
                if a.oauth {
                    "Disconnect"
                } else {
                    "Disconnect email"
                },
                op(Disconnect),
                false,
                cx,
            ))
    }
    fn zoho_permissions(&self, send: bool, cx: &mut Context<Self>) -> Div {
        let scopes = if send { SEND } else { SCOPES };
        col()
            .gap(px(10.))
            .child(
                row().justify_center().child(
                    self.link_button(
                        "Open Zoho API Console",
                        ServiceSettings("https://api-console.zoho.com/"),
                        cx,
                    )
                    .h(px(35.))
                    .font_weight(FontWeight::NORMAL)
                    .text_color(self.ink())
                    .underline(),
                ),
            )
            .child(
                bold(if send {
                    "Self Client permissions"
                } else {
                    "Permissions for Self Client → Generate Code"
                })
                .font_weight(FontWeight(550.))
                .text_size(px(13.))
                .line_height(px(16.)),
            )
            .child(
                self.hit("Copy permissions", Copy(scopes.into()), cx)
                    .h(px(44.))
                    .px(px(13.))
                    .border_1()
                    .border_color(self.control_line())
                    .bg(self.side())
                    .child(
                        div()
                            .truncate()
                            .flex_1()
                            .text_size(px(if self.panel.mobile { 16. } else { 14. }))
                            .child(scopes),
                    )
                    .child(self.symbol("copy", 16.)),
            )
    }
    fn zoho_section(&self, saved: Option<&Account>, cx: &mut Context<Self>) -> Div {
        let mut panel = self
            .account_section()
            .child(self.account_status("Zoho Mail API", saved).mb(px(20.)));
        if let Some(a) = saved {
            let authorized = self.data.ext.reply_accounts.contains(&a.id);
            let open = self.yes("ext_authorize");
            panel = panel.child(
                self.hit("Reply authorization", Toggle("ext_authorize".into()), cx)
                    .h(px(38.))
                    .text_size(px(14.))
                    .child(if open {
                        "▾  Reply authorization"
                    } else {
                        "▸  Reply authorization"
                    }),
            );
            if open {
                if authorized {
                    panel = panel.child(bar().child(self.account_button(
                        "Remove reply authorization",
                        op(ReplyGrant(false)),
                        false,
                        cx,
                    )));
                } else {
                    panel = panel
                        .child(self.zoho_permissions(true, cx))
                        .child(
                            self.field("password", "Reply authorization code", 44., cx)
                                .mt(px(18.)),
                        )
                        .child(
                            self.account_button(
                                "Authorize replies",
                                op(ReplyGrant(true)),
                                true,
                                cx,
                            )
                            .mt(px(10.)),
                        );
                }
            }
            return panel.child(self.connected_actions(a, cx).mt(px(20.)));
        }
        let locations = zoho::REGIONS
            .iter()
            .zip([
                "United States",
                "Europe",
                "India",
                "Australia",
                "Japan",
                "Canada",
                "Saudi Arabia",
                "China",
                "United Arab Emirates",
            ])
            .map(|(k, v)| (k.to_string(), v.to_owned()))
            .collect();
        panel = panel.child(self.zoho_permissions(false, cx)).child(
            self.combo(
                "ext_region",
                "Data center",
                self.get("ext_region"),
                locations,
                cx,
            )
            .mt(px(18.)),
        );
        for (key, label) in [
            ("oauth_client", "Client ID"),
            ("client_secret", "Client secret"),
            ("password", "Authorization code"),
        ] {
            panel = panel.child(
                self.field(key, label, 44., cx)
                    .mt(px(if key == "oauth_client" { 9. } else { 18. }))
                    .gap(px(10.))
                    .line_height(px(16.)),
            );
        }
        panel.child(
            self.account_button("Connect Zoho Mail", op(MailConnect(true)), true, cx)
                .mt(px(10.))
                .mb(px(20.)),
        )
    }
    fn imap_panel(&self, google: bool, saved: Option<&Account>, cx: &mut Context<Self>) -> Div {
        let mut panel = self.account_section();
        let bound = self.selected_mailbox();
        if bound.is_none_or(|a| !a.oauth) {
            panel = panel.child(self.account_status("IMAP", saved).mb(px(24.)));
            let open = saved.is_none() || self.yes("ext_change");
            if saved.is_some() {
                panel = panel.child(
                    self.hit("Connection settings", Toggle("ext_change".into()), cx)
                        .aria_expanded(open)
                        .font_weight(FontWeight(550.))
                        .h(px(40.))
                        .text_size(px(14.))
                        .child(if open {
                            "▼  Connection settings"
                        } else {
                            "▶  Connection settings"
                        }),
                );
            }
            if open {
                let help = if google {
                    "https://myaccount.google.com/apppasswords"
                } else {
                    "https://accounts.zoho.com/home#security/device_logins"
                };
                panel = panel
                    .child(
                        self.field("ext_email", "Email address", 44., cx)
                            .mt(px(8.))
                            .line_height(px(16.))
                            .gap(px(0.)),
                    )
                    .child(
                        bar()
                            .justify_between()
                            .mt(px(8.))
                            .child(bold("App password").text_size(px(13.)))
                            .child(
                                self.link_button("Create app password", ServiceSettings(help), cx)
                                    .text_color(self.ink())
                                    .underline()
                                    .h(px(35.))
                                    .px(px(0.))
                                    .text_size(px(12.)),
                            ),
                    )
                    .child(self.secret_row("password", "App password", cx));
                if !google {
                    panel = panel.child(self.imap_input(cx).mt(px(8.)));
                }
                panel = panel.child(if let Some(a) = saved {
                    self.connected_actions(a, cx)
                } else {
                    bar().child(self.account_button(
                        "Connect email",
                        op(MailConnect(false)),
                        true,
                        cx,
                    ))
                });
            }
        }
        if !google && saved.is_none() {
            panel = panel.pb(px(if self.panel.mobile { 40. } else { 44. }));
        }
        if google && bound.is_none_or(|a| a.oauth) {
            let open = self.yes("ext_oauth");
            panel = panel.child(
                col()
                    .mt(px(24.))
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(self.line())
                    .child(
                        self.hit("Connect with Google OAuth", Toggle("ext_oauth".into()), cx)
                            .aria_expanded(open)
                            .h(px(36.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(14.))
                            .child(if open {
                                "▾  Connect with Google OAuth"
                            } else {
                                "▸  Connect with Google OAuth"
                            }),
                    ),
            );
            if open {
                panel = panel.child(self.account_status("Gmail", saved).mt(px(18.)).mb(px(24.)));
                if let Some(a) = saved {
                    panel = panel.child(self.connected_actions(a, cx));
                } else {
                    let ready = self.saved_client();
                    panel = panel
                        .child(self.field("oauth_client", "OAuth client ID", 44., cx))
                        .child(
                            bold("OAuth client secret")
                                .text_size(px(13.))
                                .mt(px(18.))
                                .mb(px(8.)),
                        )
                        .child(self.secret_row("client_secret", "OAuth client secret", cx))
                        .child(
                            bar()
                                .mt(px(10.))
                                .child(self.account_button(
                                    "Use for session",
                                    op(GoogleClient(false)),
                                    false,
                                    cx,
                                ))
                                .child(self.account_button(
                                    "Import JSON",
                                    op(GoogleClient(true)),
                                    false,
                                    cx,
                                )),
                        )
                        .child(
                            bar()
                                .mt(px(20.))
                                .when(ready, |d| {
                                    d.child(self.account_button(
                                        "Connect Gmail",
                                        op(MailConnect(true)),
                                        true,
                                        cx,
                                    ))
                                })
                                .when(!ready, |d| {
                                    d.child(
                                        row()
                                            .h(px(44.))
                                            .px(px(17.))
                                            .text_size(px(13.))
                                            .font_weight(FontWeight::SEMIBOLD)
                                            .rounded(px(8.))
                                            .bg(Rgba {
                                                a: 0.5,
                                                ..self.accent()
                                            })
                                            .text_color(self.bg())
                                            .id("google-connect-disabled")
                                            .role(Role::Button)
                                            .aria_label("Connect Gmail")
                                            .aria_description(
                                                "Enter your credentials for this session",
                                            )
                                            .child("Connect Gmail"),
                                    )
                                }),
                        );
                }
            }
        }
        panel
    }
    pub fn account_page(&self, cx: &mut Context<Self>) -> Div {
        let kind = self.get("mail_provider");
        let google = kind == "Gmail";
        let api = kind == "Talk2Machine";
        let project = self.get("project_account");
        let name = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project)
            .map(|p| self.data.project_labels().label(p, true))
            .unwrap_or_else(|| "No project".into());
        let saved = self.data.ext.mail.iter().find(|a| {
            a.id == self.get("mail_id") && a.project == project && mail::connector(a) == kind
        });
        let title = if google {
            saved
                .map(|a| mail::mailbox_name(a, &self.data.ext.mail))
                .unwrap_or("Gmail")
        } else if api {
            "Talk2Machine"
        } else {
            "Zoho Mail"
        };
        let logo: &[u8] = if google {
            include_bytes!("../../platform/gmail.svg")
        } else {
            include_bytes!("../../platform/zoho.svg")
        };
        let mut page = col()
            .flex_none()
            .child(
                row()
                    .gap(px(14.))
                    .child(
                        gpui::img(screens::connector_logo(logo, cx))
                            .size(px(40.))
                            .flex_none(),
                    )
                    .child(self.screen_title(title).min_w_0()),
            )
            .child(
                self.label(name)
                    .line_height(px(20.8))
                    .mt(px(6.))
                    .mb(px(14.)),
            );
        if self.panel.sign_in.is_some() {
            return page.child(
                self.account_section().child(
                    bar()
                        .child(self.label("Connecting…"))
                        .child(space())
                        .child(self.account_button("Cancel sign-in", op(MailCancel), false, cx)),
                ),
            );
        }
        let active = saved.filter(|a| !mail::sign_in_needed(&a.id));
        page = page.child(if api {
            self.zoho_section(active, cx)
        } else {
            self.imap_panel(google, active, cx)
        });
        if saved.is_some() && active.is_none() {
            page = page.child(bar().mt(px(16.)).child(self.account_button(
                "Disconnect",
                op(Disconnect),
                false,
                cx,
            )));
        }
        if saved.is_some_and(|a| a.oauth || self.yes("ext_change")) {
            page = page.child(bar().mt(px(16.)).child(self.link_button(
                "Add account",
                op(MailSettings(kind.to_owned(), String::new())),
                cx,
            )));
            if google {
                page = page.child(
                    self.check(
                        "mail_folders",
                        "Show folders in inbox",
                        self.yes("mail_folders"),
                        cx,
                    )
                    .mt(px(12.)),
                );
            }
        }
        page
    }
}

#[::core::prelude::v1::test]
fn credential_import_accepts_desktop_clients_only_and_ignores_custom_endpoints() {
    let fixture=json!({"installed":{"client_id":"unit","client_secret":"example","token_uri":"https://example.invalid/"}}).to_string();
    assert_eq!(
        imported_client(fixture.as_bytes()).unwrap(),
        ["unit", "example"]
    );
    for invalid in [
        json!({"web":{"client_id":"unit","client_secret":"example"}}),
        json!({"installed":{"client_id":"unit"}}),
    ] {
        assert!(imported_client(invalid.to_string().as_bytes()).is_err());
    }
    assert!(imported_client(&vec![0; 65537]).is_err());
    assert!(client_pair("line\nbreak", "example").is_err());
}

#[cfg(all(test, feature = "snapshots"))]
mod credential_tests {
    use crate::{Cmd::*, Desktop, TestAppContext, View, store::Project};
    #[gpui::test]
    fn mailbox_checks_expire_on_form_account_or_project_change(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |a, _, _| {
            let acct = crate::capabilities::Account {
                id: "box".into(),
                project: "p".into(),
                provider: "Gmail".into(),
                host: "imap.gmail.com".into(),
                email: "reader@example.test".into(),
                ..Default::default()
            };
            a.data.projects.push(Project {
                id: "p".into(),
                name: "Example".into(),
                ..Default::default()
            });
            a.data.ext.mail.push(acct.clone());
            a.go(View::Connections);
            a.put("project_account", "p");
            a.open_mail_settings("Gmail", "box").unwrap();
            let form = a.get("mail_form").to_string();
            assert!(
                a.commit_input("ext_email", "other@example.test".into())
                    .is_err()
            );
            assert_eq!(a.get("ext_email"), "reader@example.test");
            a.panel.mail_probe = Some(("t".into(), None));
            a.finish_mail_probe("old", &form, &acct, true);
            assert!(matches!(a.panel.mail_probe, Some((_, None))));
            a.finish_mail_probe("t", &form, &acct, true);
            assert!(matches!(a.panel.mail_probe, Some((_, Some(true)))));
            a.panel.mail_probe = Some(("t".into(), None));
            a.put("project_account", "other");
            a.finish_mail_probe("t", &form, &acct, true);
            assert!(a.panel.mail_probe.is_none());
            a.put("project_account", "p");
            a.panel.mail_probe = Some(("t".into(), None));
            a.open_mail_settings("Gmail", "box").unwrap();
            a.finish_mail_probe("t", &form, &acct, true);
            assert!(a.panel.mail_probe.is_none());
            a.open_mail_settings("Gmail", "").unwrap();
            a.commit_input("ext_email", "new@example.test".into())
                .unwrap();
            assert_eq!(a.get("ext_email"), "new@example.test");
        });
    }
    #[gpui::test]
    fn new_mail_forms_recover_only_the_project_address_and_host(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |a, _, _| {
            for project in ["p", "q"] {
                a.data.projects.push(Project {
                    id: project.into(),
                    name: "Demo".into(),
                    ..Default::default()
                });
            }
            a.data.project = "p".into();
            a.go(View::Connections);
            a.open_mail_settings("Zoho", "").unwrap();
            a.put("ext_email", "first@example.test");
            a.put("ext_host", "imap.zoho.eu");
            a.put("password", "temporary");
            a.put("show_password", "true");
            a.back_to_connectors();
            a.open_mail_settings("Gmail", "").unwrap();
            assert!(a.get("ext_email").is_empty());
            assert_eq!(a.get("ext_host"), "imap.gmail.com");
            a.put("ext_email", "second@example.test");
            a.go(View::Chat);
            a.go(View::Connections);
            a.put("project_account", "q");
            a.open_mail_settings("Zoho", "").unwrap();
            assert!(a.get("ext_email").is_empty());
            assert_eq!(a.get("ext_host"), "imap.zoho.com");
            a.back_to_connectors();
            a.put("project_account", "p");
            a.open_mail_settings("Zoho", "").unwrap();
            assert_eq!(a.get("ext_email"), "first@example.test");
            assert_eq!(a.get("ext_host"), "imap.zoho.eu");
            assert!(a.get("password").is_empty() && !a.yes("show_password"));
            a.back_to_connectors();
            a.open_mail_settings("Gmail", "").unwrap();
            assert_eq!(a.get("ext_email"), "second@example.test");
            a.back_to_connectors();
            a.detach_mail("p", None, |_| panic!("No saved credentials"))
                .unwrap();
            a.open_mail_settings("Zoho", "").unwrap();
            assert!(a.get("ext_email").is_empty());
        });
    }

    #[gpui::test]
    fn saved_google_mailbox_requests_fresh_credentials_in_the_same_scope(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |a, _, cx| {
            a.data.projects.push(Project {
                id: "p".into(),
                name: "Demo".into(),
                ..Default::default()
            });
            a.data.project = "p".into();
            let account = crate::capabilities::Account {
                id: crate::store::id(),
                email: "fixture@example.test".into(),
                oauth: true,
                host: "imap.gmail.com".into(),
                project: "p".into(),
                provider: "Gmail".into(),
            };
            a.data.ext.mail.push(account.clone());
            a.go(View::Connections);
            a.open_mail_settings("Gmail", &account.id).unwrap();
            assert!(a.google_setup());
            assert!(a.begin_sign_in(true, cx).is_err());
            assert_eq!(a.get("mail_id"), account.id);
            assert_eq!(a.get("ext_email"), account.email);
            assert!(a.get("client_secret").is_empty());
            assert!(a.panel.sign_in.is_none());
        });
    }
    #[gpui::test]
    fn saved_google_fields_stay_in_their_open_form(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |a, _, cx| {
            a.data.projects.push(Project {
                id: "p".into(),
                name: "Demo".into(),
                ..Default::default()
            });
            a.data.project = "p".into();
            a.go(View::Connections);
            a.open_mail_settings("Gmail", "").unwrap();
            a.put("password", "temporary");
            a.dispatch(Toggle("ext_oauth".into()), cx);
            let first = a.get("mail_form").to_owned();
            let pair = || ["sample desktop".into(), "sample pass".into()];
            assert!(!a.saved_client());
            assert!(a.begin_sign_in(true, cx).is_err());
            a.put("oauth_client", "typing");
            a.restore_google_fields(&first, pair());
            assert_eq!(a.get("oauth_client"), "typing");
            assert!(a.get("client_secret").is_empty());
            a.dispatch(Toggle("ext_oauth".into()), cx);
            assert_eq!(a.get("password"), "temporary");
            a.dispatch(Toggle("ext_oauth".into()), cx);
            a.restore_google_fields(&first, pair());
            assert!(a.get("client_secret").is_empty());
            let current = a.get("mail_form").to_owned();
            a.restore_google_fields(&current, pair());
            assert!(a.saved_client());
            assert!(!a.yes("show_client_secret"));
            a.put("client_secret", "edited");
            assert!(!a.saved_client());
            assert!(a.begin_sign_in(true, cx).is_err());
            a.focus_field("client_secret");
            a.dispatch(Save, cx);
            assert!(a.panel.sign_in.is_none());
            assert!(a.error.is_empty());
            assert!(a.saved_client());
            assert_eq!(a.get("client_secret"), "edited");
            let session = a.google_session.as_deref().unwrap();
            assert_eq!(session[0], "sample desktop");
            assert_eq!(session[1], "edited");
            let serialized = serde_json::to_string(&a.data).unwrap();
            assert!(!serialized.contains("sample desktop") && !serialized.contains("\"edited\""));
            a.google_session = None;
            assert!(a.begin_sign_in(true, cx).is_err());
            a.dispatch(Close, cx);
            a.restore_google_fields(&current, pair());
            assert!(
                a.get("client_secret").is_empty()
                    && a.get("password").is_empty()
                    && a.get("google_saved_version").is_empty()
            );
        });
    }
}
