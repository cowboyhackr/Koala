//! Only opt-in status and individually selected final answers may leave the Mac.
use super::{
    AgentRecord, Chat, Context, Desktop, Div, Document, Share, Store, bold, col, escape, px,
    run_report, scope_key,
};
use gpui::prelude::*;

pub(super) fn status_key(a: &AgentRecord) -> String {
    scope_key("agent", &a.id, "status")
}
fn answer_key(c: &Chat) -> Option<String> {
    if c.id.is_empty()
        || c.archived
        || c.agent.is_empty()
        || c.checkpoint.running
        || !c.error.is_empty()
    {
        return None;
    }
    let m = c
        .messages
        .last()
        .filter(|m| m.role == "assistant" && !m.content.trim().is_empty())?;
    let version = blake3::hash(m.content.as_bytes()).to_hex();
    Some(scope_key(
        "answer",
        &c.id,
        &format!("{}:{}:{}", c.agent, c.messages.len(), version),
    ))
}
fn label(a: &AgentRecord) -> String {
    format!("{} · Run history", a.settings.name)
}
pub(super) fn documents(s: &Store, allowed: &[String], docs: &mut Vec<Document>) {
    if !allowed.iter().any(|key| key.starts_with("agent/")) {
        return;
    }
    for a in s.agents.iter().filter(|a| !a.id.is_empty()) {
        let key = status_key(a);
        if !allowed.contains(&key) {
            continue;
        }
        let mut runs = s
            .chats
            .iter()
            .filter(|c| !c.archived && c.agent == a.id)
            .collect::<Vec<_>>();
        runs.sort_by_key(|c| std::cmp::Reverse(c.updated));
        let mut rows = String::new();
        let mut answers = Vec::new();
        for c in runs {
            let (requests, calls, failed) = run_report::counts(c);
            let date = crate::agent_overview::response_time(c.updated);
            let plural = |n| if n == 1 { "" } else { "s" };
            rows.push_str(&format!("<article><b>{}</b><p>{}<br>{requests} model request{} · {calls} tool call{} · {failed} failed</p>",run_report::status(c,c.checkpoint.running),escape(&date),plural(requests),plural(calls)));
            if let Some(id) = answer_key(c).filter(|id| allowed.contains(id)) {
                rows.push_str(&format!("<a href='/{id}'>View answer</a>"));
                let answer = escape(&c.messages.last().unwrap().content);
                answers.push(Document::new(
                    format!("/{id}"),
                    format!("{} · {}", a.settings.name, date),
                    format!("<a href='/{key}'>Run history</a><p>{answer}</p>"),
                    None,
                ));
            }
            rows.push_str("</article>");
        }
        if rows.is_empty() {
            rows.push_str("<p>No active runs</p>");
        }
        docs.push(Document::new(format!("/{key}"), label(a), rows, None));
        docs.extend(answers);
    }
}
pub(super) fn permissions(
    app: &Desktop,
    service: &Share,
    mut card: Div,
    cx: &mut Context<Desktop>,
) -> Div {
    if !app.data.agents.is_empty() {
        card = card.child(bold("Agents"));
    }
    for a in app.data.agents.iter().filter(|a| !a.id.is_empty()) {
        let id = status_key(a);
        let selected = service.selected.contains(&id);
        card = card.child(app.check(
            &format!("share/{id}"),
            &format!("{} · Run status", a.settings.name),
            selected,
            cx,
        ));
        if !selected {
            continue;
        }
        let mut section = col().flex_none().gap(px(8.)).pl(px(24.));
        let mut any = false;
        if service.run_grants.contains_key(&id) || available(&app.data, a) {
            section = section.child(
                app.check(
                    &format!("run-share/{id}"),
                    "Allow one run with saved permissions",
                    service.run_grants.contains_key(&id),
                    cx,
                )
                .aria_label(format!(
                    "{} · Allow one run with saved permissions",
                    a.settings.name
                )),
            );
            any = true;
        }
        for c in app.nav_entries(true, &a.id) {
            let Some(answer) = answer_key(c) else {
                continue;
            };
            let title = format!(
                "Share answer · {}",
                crate::agent_overview::response_time(c.updated)
            );
            section = section.child(
                app.check(
                    &format!("share/{answer}"),
                    &title,
                    service.selected.contains(&answer),
                    cx,
                )
                .aria_label(format!("{} · {title}", a.settings.name)),
            );
            any = true;
        }
        if any {
            card = card.child(section);
        }
    }
    card
}
pub(super) struct RunGrant {
    token: String,
    binding: blake3::Hash,
}
fn available(s: &Store, a: &AgentRecord) -> bool {
    !s.model.is_empty()
        && s.paused_until <= crate::store::now()
        && !a.id.is_empty()
        && !s
            .chats
            .iter()
            .any(|c| c.agent == a.id && c.checkpoint.running)
        && !a.settings.instructions.trim().is_empty()
}
// Hash only local settings. The browser gets an unrelated random ticket.
// A changed model, grant, tool definition or intervening run cancels consent.
fn binding(s: &Store, a: &AgentRecord) -> Option<blake3::Hash> {
    if !available(s, a) {
        return None;
    }
    let mut hash = blake3::Hasher::new();
    let x = &s.ext;
    serde_json::to_writer(
        &mut hash,
        &(
            (
                a,
                &s.server,
                &s.model_connection,
                &s.model,
                &s.system,
                &s.options,
                &x.inference,
            ),
            (
                &s.connections,
                &x.mail,
                &x.automatic,
                &x.reply_accounts,
                &x.disabled,
                &x.catalog,
                &x.groups,
                &x.identities,
            ),
            (
                &x.engines,
                &x.google,
                &x.search_limit,
                &x.engine_limit,
                &x.email_instructions,
                &x.page_timeout,
                &x.contexts,
            ),
        ),
    )
    .ok()?;
    Some(hash.finalize())
}
pub(super) fn update_grants(service: &mut Share, s: &Store, docs: &mut [Document]) {
    service.run_grants.retain(|key, grant| {
        let Some(doc) = docs.iter_mut().find(|d| d.path.strip_prefix('/') == Some(key.as_str())) else {
            return false
        };
        let Some(a) = s.agents.iter().find(|a| status_key(a) == *key) else {
            return false
        };
        if binding(s, a) != Some(grant.binding) {
            return false;
        }
        let button = format!(
            "<form method='post' action='{}'><button type='submit' name='version' value='{}'>Run once</button></form>",
            escape(&doc.path),
            escape(&grant.token)
        );
        doc.content.insert_str(0, &button);
        doc.revision = crate::engine::version(&doc.content);
        true
    });
}
impl Share {
    pub(crate) fn toggle_run(&mut self, key: &str, s: &Store) {
        if self.run_grants.remove(key).is_none()
            && self.selected.iter().any(|id| id == key)
            && let Some(a) = s.agents.iter().find(|a| status_key(a) == key)
            && let Some(binding) = binding(s, a)
        {
            self.run_grants.insert(
                key.into(),
                RunGrant {
                    token: crate::store::id(),
                    binding,
                },
            );
        }
        self.refresh(s);
    }
    fn claim_run(&mut self, s: &Store, edit: &super::Edit) -> Option<String> {
        let key = edit.path.strip_prefix('/')?;
        if edit.send.is_some()
            || !edit.text.is_empty()
            || !edit.title.is_empty()
            || !self.selected.iter().any(|id| id == key)
        {
            return None;
        }
        let grant = self.run_grants.get(key)?;
        if grant.token != edit.version {
            return None;
        }
        let a = s.agents.iter().find(|a| status_key(a) == key)?;
        if binding(s, a) != Some(grant.binding)
            || a.agent().validate(s).is_err()
            || std::time::Instant::now() >= edit.expires
        {
            return None;
        }
        self.run_grants.remove(key);
        self.refresh(s);
        Some(a.id.clone())
    }
}
impl Desktop {
    pub(super) fn accept_run_request(
        &mut self,
        edit: &super::Edit,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.profile.is_none()
            || self.dirty
            || self.data.paused_until > crate::store::now()
            || !self.model_online()
            || self.jobs.len() >= self.data.ext.inference.parallel.clamp(1, 4) as usize
            || self
                .data
                .agents
                .iter()
                .any(|a| status_key(a) == edit.path[1..] && self.agent_busy(&a.id))
        {
            return false;
        }
        let Some(id) = self
            .share
            .as_mut()
            .and_then(|share| share.claim_run(&self.data, edit))
        else {
            return false;
        };
        // The ordinary desktop path checks grants and records setup failures.
        // Consume before dispatch so a failed start cannot be replayed.
        let started = self
            .attempt(&id, false, None, super::Trigger::Browser, cx)
            .is_ok();
        cx.notify();
        started
    }
}
#[cfg(all(test, feature = "snapshots"))]
#[test]
fn sharing_status_excludes_answers_until_selected_and_removes_changed_or_archived_results() {
    use crate::store::{Agent, Message};
    let mut s = Store::default();
    let mut service = super::fixture(&s);
    for id in ["first", "second"] {
        s.agents.push(
            Agent {
                id: id.into(),
                name: id.into(),
                instructions: "private task".into(),
                ..Default::default()
            }
            .into(),
        );
        s.new_chat(String::new(), id.into());
        let c = &mut s.chats[0];
        c.messages
            .push(Message::new("user", "private question".into()));
        c.messages
            .push(Message::new("assistant", format!("{id} <result>")));
        c.events.push(serde_json::json!({"action":{"tool":"private tool"},"result":{"secret":"private result"}}));
    }
    let key = status_key(&s.agents[1]);
    let answer = answer_key(&s.chats[0]).unwrap();
    service.toggle(&answer, &s);
    assert!(service.selected.is_empty());
    service.toggle(&key, &s);
    service.toggle_write(&key, &s);
    assert!(service.editable.is_empty());
    {
        let docs = service.docs.read().unwrap();
        assert_eq!(docs.len(), 1);
        let text = &docs[0].content;
        assert!(text.contains("Complete") && text.contains("1 tool call"));
        assert!(!text.contains("private") && !text.contains("result"));
    }
    service.toggle(&answer, &s);
    {
        let docs = service.docs.read().unwrap();
        assert_eq!(docs.len(), 2);
        assert!(docs[1].content.contains("second &lt;result&gt;"));
        assert!(!docs[1].content.contains("first") && !docs[1].content.contains("private"));
        assert!(docs.iter().all(|d| d.edit.is_none() && d.send.is_none()));
    }
    s.chats[0].messages.last_mut().unwrap().content = "replacement".into();
    service.refresh(&s);
    assert!(!service.selected.contains(&answer));
    service.toggle(&answer_key(&s.chats[0]).unwrap(), &s);
    s.chats[0].archived = true;
    service.refresh(&s);
    assert_eq!(service.selected.as_slice(), std::slice::from_ref(&key));
    s.chats[0].archived = false;
    service.toggle(&answer_key(&s.chats[0]).unwrap(), &s);
    service.toggle(&key, &s);
    assert!(service.selected.is_empty());
}

#[cfg(all(test, feature = "snapshots"))]
#[test]
fn run_tickets_are_single_use_and_bound_to_the_saved_settings() {
    use crate::store::Agent;
    let mut s = Store {
        model: "local".into(),
        paused_until: 0,
        ..Default::default()
    };
    s.agents.push(
        Agent {
            id: "a".into(),
            name: "Review".into(),
            instructions: "Private instructions".into(),
            ..Default::default()
        }
        .into(),
    );
    let key = status_key(&s.agents[0]);
    let mut service = super::fixture(&s);
    service.toggle_run(&key, &s);
    assert!(service.run_grants.is_empty());
    service.toggle(&key, &s);
    assert!(!service.docs.read().unwrap()[0].content.contains("Run once"));
    service.toggle_run(&key, &s);
    let token = service.run_grants[&key].token.clone();
    {
        let docs = service.docs.read().unwrap();
        let doc = &docs[0];
        assert!(doc.content.contains("Run once") && doc.content.contains(&token));
        assert!(!doc.content.contains("Private instructions") && !doc.content.contains("local"));
        assert!(doc.edit.is_none() && doc.send.is_none());
    }
    let submit = |body: &str| {
        let req = format!(
            "POST /{key} HTTP/1.1\r\nHost: host\r\nAuthorization: Basic login\r\nOrigin: https://host\r\nContent-Type: application/x-www-form-urlencoded\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        super::submit(&req, "host", "login", body.as_bytes())
    };
    let body = format!("version={token}");
    for extra in [
        "&text=task",
        "&version=duplicate",
        "&send=1",
        "&title=Other",
        "&instructions=unsafe",
    ] {
        assert!(submit(&format!("{body}{extra}")).is_none());
    }
    let fields = submit(&body).unwrap();
    let mut edit = super::Edit {
        path: fields.path,
        title: fields.title,
        text: fields.text,
        version: fields.version,
        send: fields.send,
        expires: std::time::Instant::now(),
        confirm: std::sync::mpsc::channel().0,
    };
    assert!(service.claim_run(&s, &edit).is_none());
    edit.expires += std::time::Duration::from_secs(30);
    for k in 0..6 {
        let mut other = s.clone();
        match k {
            0 => other.paused_until = i64::MAX,
            1 => other.model = "another".into(),
            2 => other.agents[0].settings.instructions.push('!'),
            3 => other.agents[0].last += 100,
            4 => {
                let mut identity = other.identity("research_plan").unwrap();
                identity.seconds = Some(5);
                other
                    .ext
                    .identities
                    .insert("research_plan".into(), identity);
            }
            _ => other.ext.disabled.push("search".into()),
        }
        assert!(service.claim_run(&other, &edit).is_none());
    }
    let mut changed = s.clone();
    changed.model = "another".into();
    service.refresh(&changed);
    service.refresh(&s);
    assert!(service.run_grants.is_empty());
    assert!(!service.docs.read().unwrap()[0].content.contains("Run once"));
    service.toggle_run(&key, &s);
    service.toggle(&key, &s);
    assert!(service.run_grants.is_empty());
    service.toggle(&key, &s);
    service.toggle_run(&key, &s);
    assert!(service.claim_run(&s, &edit).is_none());
    edit.version = service.run_grants[&key].token.clone();
    assert_eq!(service.claim_run(&s, &edit), Some("a".into()));
    assert!(service.claim_run(&s, &edit).is_none());
    assert!(!service.docs.read().unwrap()[0].content.contains("Run once"));
    assert!(s.chats.is_empty());
}
