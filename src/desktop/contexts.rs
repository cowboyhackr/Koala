use super::*;
use panels::{Layer, Operation::DecideContext, bar, op, show};
use serde_json::Value;
use widgets::*;

pub fn used(c: &Chat, record: &ContextRecord) -> bool {
    let mut historical = true;
    for event in &c.events {
        if let Some(items) = event["contextDelivery"]["records"].as_array() {
            historical = false;
            if items.iter().any(|item| item["id"] == record.id) {
                return true;
            }
        }
    }
    let label = format!("Authorized context {} (revision ", record.name);
    historical
        && c.events.iter().any(|event| {
            event["request"]["messages"]
                .as_array()
                .is_some_and(|messages| {
                    messages.iter().any(|m| {
                        m["role"] == "system"
                            && m["content"]
                                .as_str()
                                .is_some_and(|block| block.starts_with(&label))
                    })
                })
        })
}
pub fn propose(g: &Grants, input: &Value) -> Result<Value> {
    if input.as_object().is_none_or(|o| {
        o.keys().any(|k| {
            !matches!(
                k.as_str(),
                "tool" | "context" | "revision" | "action" | "text"
            )
        })
    }) {
        return Err("Supply a context, revision, action and text.".into());
    }
    let record = g
        .contexts
        .iter()
        .find(|r| r.id == input["context"] && !r.archived)
        .ok_or("Context not granted.")?;
    if record.family() {
        return Err("Use a family proposal with citations.".into());
    }
    if !permits(&g.policy, &record.id, "propose") {
        return Err("This context does not allow proposals.".into());
    }
    if input["revision"] != record.revision {
        return Err("The context has changed.".into());
    }
    let _text = input["text"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty() && s.len() <= 64000 && !s.contains('\0'))
        .ok_or("Supply the proposed text.")?;
    if !matches!(input["action"].as_str(), Some("append" | "propose")) {
        return Err("Submit a proposed replacement or append text for human review.".into());
    }
    if !record.kind.is_empty() {
        record.change(input["action"].as_str().unwrap_or_default(), _text)?;
    }
    Ok(
        json!({"proposal":id(),"context":record.id,"revision":record.revision,"status":"awaiting-review"}),
    )
}
fn pending(c: &Chat) -> impl Iterator<Item = &Value> {
    let reviewed = c
        .events
        .iter()
        .filter_map(|e| e["contextReview"]["proposal"].as_str())
        .collect::<std::collections::HashSet<_>>();
    c.events.iter().filter(move |e| {
        e["action"]["tool"] == "context_record"
            && e["result"]["proposal"]
                .as_str()
                .is_some_and(|id| !reviewed.contains(id))
    })
}
fn replacement(s: &Store, c: &Chat, e: &Value) -> Result<String> {
    let current = s
        .ext
        .contexts
        .iter()
        .find(|r| r.id == e["result"]["context"] && !r.archived)
        .ok_or("Context unavailable.")?;
    if current.family() {
        return Err("Human review required.".into());
    }
    if e["result"]["revision"] != current.revision {
        return Err("A newer revision is available.".into());
    }
    if !s.available("context_record")
        || !s.agents.iter().any(|a| {
            a.id == c.agent
                && current.visible_to(&c.agent)
                && permits(&a.settings.policy, &current.id, "propose")
                && a.settings.tools.iter().any(|t| t == "context_record")
        })
    {
        return Err("Context access was removed.".into());
    }
    let text = e["action"]["text"]
        .as_str()
        .ok_or("Missing proposal.")?
        .trim();
    if !current.kind.is_empty() {
        return current.change(e["action"]["action"].as_str().unwrap_or_default(), text);
    }
    let value = match e["action"]["action"].as_str() {
        Some("propose") => text.into(),
        Some("append") if !current.text.is_empty() => format!("{}\n\n{text}", current.text),
        Some("append") => text.into(),
        _ => return Err("Invalid proposal.".into()),
    };
    if value == current.text || value.len() > 128 * 1024 || text.is_empty() {
        return Err("Check the proposed text.".into());
    }
    Ok(value)
}
impl Store {
    pub fn decide_context(&mut self, run: &str, key: &str, accept: bool) -> Result<()> {
        self.review_context(run, key, accept, None)
    }
    fn review_context(
        &mut self,
        run: &str,
        key: &str,
        accept: bool,
        review: Option<(&str, bool)>,
    ) -> Result<()> {
        let index = self
            .chats
            .iter()
            .position(|c| c.id == run && !c.agent.is_empty())
            .ok_or("Run unavailable.")?;
        let c = &self.chats[index];
        let proposal = pending(c)
            .find(|e| e["result"]["proposal"] == key)
            .ok_or("Proposal unavailable.")?;
        if accept {
            let text = replacement(self, c, proposal)?;
            let record = self
                .ext
                .contexts
                .iter_mut()
                .find(|r| r.id == proposal["result"]["context"])
                .ok_or("Context unavailable.")?;
            self.ext.history.push(record.replace(text, None)?);
            let context = record.id.clone();
            let actor = c.agent.clone();
            if !c.events.iter().any(|e| e["contextTrigger"] == true)
                && !review.is_some_and(|(_, triggered)| triggered)
            {
                self.queue_context(&context, &actor, review.map(|(id, _)| id));
            }
        }
        self.chats[index]
            .events
            .push(json!({"contextReview":{"proposal":key,"approved":accept,"time":now()}}));
        Ok(())
    }
}
impl Desktop {
    pub fn proposals(&self, record: &ContextRecord, cx: &mut Context<Self>) -> Div {
        let mut found = false;
        let mut items = col().gap(px(16.));
        for c in self.data.chats.iter().filter(|c| !c.agent.is_empty()) {
            for e in pending(c) {
                if e["result"]["context"] != record.id {
                    continue;
                }
                found = true;
                let decide = |accept| {
                    op(DecideContext(
                        c.id.clone(),
                        e["result"]["proposal"].as_str().unwrap().into(),
                        accept,
                    ))
                };
                let mut group = bar().gap(px(12.));
                let mut proposal = json!({"id":e["result"]["proposal"],"context":record.id,"action":e["action"]["action"],"text":e["action"]["text"]});
                proposal["agent"] = json!(c.title);
                let key = format!("record_compare/{}/{}", c.id, e["result"]["proposal"]);
                let open = self.yes(&key);
                if open {
                    proposal["revision"] = e["result"]["revision"].clone();
                }
                items = items.child(context_records::pre(&proposal).mt(px(4.)));
                match replacement(&self.data, c, e) {
                    Err(reason) => items = items.child(self.label(reason)),
                    Ok(next) => {
                        if open {
                            items = items
                                .child(bold("Current"))
                                .child(record.text.clone())
                                .child(bold("Proposed"))
                                .child(next);
                        }
                        if !self.jobs.contains_key(&c.id) {
                            group = group.child(self.context_button("Approve", decide(true), cx))
                        }
                    }
                }
                if !self.jobs.contains_key(&c.id) {
                    group = group.child(self.context_button("Reject", decide(false), cx))
                }
                items = items.child(
                    group.child(
                        self.link_button("Details", Toggle(key), cx)
                            .when(!self.panel.behind_dialog, |d| d.aria_expanded(open)),
                    ),
                );
                if open {
                    items = items.child(bar().child(self.link_button(
                        "Run details",
                        show(Layer::Inspect, &c.id),
                        cx,
                    )))
                }
            }
        }
        if !found {
            items = items.child(
                div()
                    .py(px(14.))
                    .text_size(px(14.))
                    .child("No pending proposals"),
            )
        }
        items
    }
}
#[::core::prelude::v1::test]
fn context_changes_require_review_and_current_authorization() {
    let mut s = Store::default();
    let mut a = Agent {
        name: "Reviewer".into(),
        instructions: "Review the notes.".into(),
        tools: vec!["context_record".into()],
        ..Default::default()
    };
    a.policy.contexts.push("notes".into());
    s.ext.contexts.push(ContextRecord {
        id: "notes".into(),
        name: "Notes".into(),
        revision: 2,
        text: "Original".into(),
        ..Default::default()
    });
    s.new_chat(String::new(), a.id.clone());
    s.agents.push(a.into());
    let key = s.current.clone();
    let scope = s.scoped(&s.chats[0]).unwrap();
    let action = json!({"tool":"context_record","action":"append","context":"notes","revision":2,"text":"Addition"});
    let mut bad = action.clone();
    bad["context"] = json!("another");
    assert!(propose(&scope.grants, &bad).is_err());
    let mut ids = Vec::new();
    for _ in 0..2 {
        let receipt = propose(&scope.grants, &action).unwrap();
        ids.push(receipt["proposal"].as_str().unwrap().to_string());
        s.chats[0]
            .events
            .push(json!({"action":action,"result":receipt}));
    }
    assert_eq!(s.ext.contexts[0].text, "Original");
    s.agents[0].settings.policy.contexts.clear();
    assert!(s.decide_context(&key, &ids[0], true).is_err());
    s.agents[0].settings.policy.contexts.push("notes".into());
    s.decide_context(&key, &ids[0], true).unwrap();
    assert_eq!(s.ext.contexts[0].text, "Original\n\nAddition");
    assert_eq!(s.ext.contexts[0].revision, 3);
    assert_eq!(s.ext.history[0].text, "Original");
    assert!(s.decide_context(&key, &ids[0], true).is_err());
    assert!(s.decide_context(&key, &ids[1], true).is_err());
    s.decide_context(&key, &ids[1], false).unwrap();
    assert_eq!(pending(&s.chats[0]).count(), 0);
}

#[::core::prelude::v1::test]
fn history_tracks_identity_even_after_rename() {
    let mut c = Chat::default();
    let mut record = ContextRecord {
        id: "record".into(),
        name: "Initial".into(),
        ..Default::default()
    };
    let label = "Authorized context Initial (revision 1):\nText";
    c.events
        .push(json!({"request":{"messages":[{"role":"user","content":label}]}}));
    assert!(!used(&c, &record));
    c.events
        .push(json!({"request":{"messages":[{"role":"system","content":label}]}}));
    assert!(used(&c, &record));
    c.events
        .push(json!({"contextDelivery":{"records":[{"id":"record","revision":1}]}}));
    record.name = "Changed".into();
    assert!(used(&c, &record));
    record.name = "Initial".into();
    record.id = "other".into();
    assert!(!used(&c, &record));
}

// Each text record has its own grant. Original grants allowed reading and
// proposals only. Direct changes require an explicit saved capability.
pub type Rights = std::collections::BTreeMap<String, Vec<String>>;
const RIGHTS: [(&str, &str); 6] = [
    ("propose", "Propose"),
    ("append", "Append"),
    ("update", "Update"),
    ("approve", "Review"),
    ("delete", "Clear"),
    ("manage", "Rename"),
];
pub fn default_proposal(key: &str) -> bool {
    ["right/", "access_right/"]
        .iter()
        .any(|prefix| key.starts_with(prefix))
        && key.ends_with("/propose")
}
pub fn permits(p: &Policy, context: &str, right: &str) -> bool {
    p.contexts.iter().any(|c| c == context)
        && p.context_rights
            .get(context)
            .map_or(right == "propose", |v| v.iter().any(|k| k == right))
}
pub const MIN_TOKENS: u32 = 128;
pub const MAX_TOKENS: u32 = 128_000;

// Only older GPUI records can retain an unbounded context budget.
// Compare with the saved agent, never a value supplied by the editor.
pub fn check_limit(value: u32, previous: Option<u32>) -> Result<()> {
    if (MIN_TOKENS..=MAX_TOKENS).contains(&value) || (value == 0 && previous == Some(0)) {
        Ok(())
    } else {
        Err("Enter a token limit from 128 to 128,000.".into())
    }
}
pub fn validate(p: &Policy) -> Result<()> {
    if !matches!(
        p.retrieval.as_str(),
        "" | "structured" | "exact" | "semantic" | "hybrid"
    ) {
        return Err("Select a retrieval method.".into());
    }
    if p.record_limit != 0 {
        check_limit(p.record_limit, None)?;
    }
    for (id, list) in &p.context_rights {
        if !p.contexts.contains(id)
            || list
                .iter()
                .any(|k| !RIGHTS.iter().any(|(right, _)| k == right))
        {
            return Err("Check the selected contexts and access rights.".into());
        }
    }
    Ok(())
}
impl Desktop {
    pub fn right_enabled(&self, key: &str) -> bool {
        if default_proposal(key) {
            self.get(key) != "false"
        } else {
            self.yes(key)
        }
    }
    pub fn rights_form(&self, prefix: &str, id: &str, cx: &mut Context<Self>) -> Div {
        let mut d = bar().pl(px(20.)).pb(px(8.));
        let family = self
            .data
            .ext
            .contexts
            .iter()
            .any(|c| c.id == id && c.family());
        for (right, name) in RIGHTS {
            if family && right != "propose" {
                continue;
            }
            let key = format!("{prefix}right/{id}/{right}");
            let active = self.right_enabled(&key);
            d = d.child(self.check(&key, name, active, cx).w(px(100.)));
        }
        d
    }
    pub fn read_rights(&self, prefix: &str, ids: &[String]) -> Rights {
        let mut rights = Rights::new();
        for id in ids {
            let enabled: Vec<String> = RIGHTS
                .iter()
                .filter(|(k, _)| self.right_enabled(&format!("{prefix}right/{id}/{k}")))
                .map(|(k, _)| k.to_string())
                .collect();
            if enabled != ["propose"] {
                rights.insert(id.clone(), enabled);
            }
        }
        rights
    }
    pub fn put_rights(&mut self, prefix: &str, rights: &Rights) {
        self.form
            .retain(|key, _| !key.starts_with(&format!("{prefix}right/")));
        for (id, enabled) in rights {
            for (k, _) in RIGHTS {
                self.put(
                    &format!("{prefix}right/{id}/{k}"),
                    enabled.iter().any(|r| r == k).to_string(),
                );
            }
        }
    }
}

fn requested(a: &Value, typed: bool) -> Result<(&str, &str)> {
    let action = a["action"].as_str().ok_or("Choose a context action.")?;
    let (right, field) = match action {
        "approve" | "reject" => ("approve", "id"),
        "rename" => ("manage", "name"),
        "delete" => ("delete", if typed { "id" } else { "" }),
        "append" | "propose" | "update" => (action, "text"),
        _ => return Err("Unknown context action.".into()),
    };
    if a.as_object()
        .unwrap()
        .keys()
        .any(|k| !matches!(k.as_str(), "tool" | "context" | "revision" | "action") && k != field)
    {
        return Err("Use only fields for the selected context action.".into());
    }
    let value = if field.is_empty() {
        ""
    } else {
        a[field]
            .as_str()
            .map(str::trim)
            .filter(|v| !v.is_empty() && !v.contains('\0') && v.len() <= 64000)
            .ok_or("Missing or invalid context value.")?
    };
    Ok((right, value))
}

pub fn direct(scope: &crate::store::Scope, a: &Value) -> Result<bool> {
    if !scope.tools.iter().any(|s| s == "context_record") {
        return Err("Context tool not authorized.".into());
    }
    let g = &scope.grants;
    let r = g
        .contexts
        .iter()
        .find(|r| r.id == a["context"] && !r.archived)
        .ok_or("Context not granted.")?;
    if r.family() {
        if a["action"] != "propose"
            || !permits(&g.policy, &r.id, "propose")
            || a["revision"] != r.revision
        {
            return Err("Family records require a permitted proposal and human review.".into());
        }
        return Ok(true);
    }
    let (right, value) = requested(a, !r.kind.is_empty())?;
    if right == "propose" || right == "append" && !permits(&g.policy, &r.id, "append") {
        if !permits(&g.policy, &r.id, "propose") {
            return Err("This context is read only.".into());
        }
        return Ok(false);
    }
    if !permits(&g.policy, &r.id, right) {
        return Err("Action not authorized for this context.".into());
    }
    if right == "approve"
        && !g
            .proposals
            .iter()
            .any(|p| p["context"] == r.id && p["id"] == value)
    {
        return Err("Choose an available proposal from another agent.".into());
    }
    Ok(true)
}

impl Store {
    pub fn reviewable(&self, agent: &str, p: &Policy) -> Vec<Value> {
        let mut list = vec![];
        let mut bytes = 0;
        for c in self
            .chats
            .iter()
            .filter(|c| !c.agent.is_empty() && c.agent != agent && !c.archived)
        {
            for e in pending(c) {
                let Some(id) = e["result"]["context"].as_str() else {
                    continue;
                };
                if self
                    .ext
                    .contexts
                    .iter()
                    .any(|r| r.id == id && r.visible_to(agent))
                    && permits(p, id, "approve")
                    && replacement(self, c, e).is_ok()
                {
                    let item = json!({"id":e["result"]["proposal"],"context":id,"revision":e["result"]["revision"],"action":e["action"]["action"],"text":e["action"]["text"]});
                    bytes += item.to_string().len();
                    if bytes > 128 * 1024 {
                        return list;
                    }
                    list.push(item);
                }
            }
        }
        list
    }

    pub fn context_action(&mut self, run: &str, a: &Value) -> Result<Value> {
        let caller = self
            .chats
            .iter()
            .find(|c| c.id == run && !c.archived && !c.agent.is_empty())
            .ok_or("Run unavailable.")?;
        let agent = self
            .agents
            .iter()
            .find(|r| {
                r.id == caller.agent && r.settings.tools.iter().any(|k| k == "context_record")
            })
            .ok_or("Agent tool unavailable.")?;
        let record = self
            .ext
            .contexts
            .iter()
            .find(|r| r.visible_to(&caller.agent) && r.id == a["context"])
            .ok_or("Unknown context.")?;
        if record.family() {
            if !self.available("context_record") {
                return Err("Context tool unavailable.".into());
            }
            let owner = caller.agent.clone();
            return self.propose_family(&owner, a);
        }
        let (right, value) = requested(a, !record.kind.is_empty())?;
        if !self.available("context_record")
            || right == "propose"
            || !permits(&agent.settings.policy, &record.id, right)
        {
            return Err("Context action not authorized.".into());
        }
        if record.revision != a["revision"] {
            return Err("The record changed. Check its current revision.".into());
        }
        let key = record.id.clone();
        let action = a["action"].as_str().unwrap();
        if right == "approve" {
            let source = self
                .chats
                .iter()
                .find(|c| {
                    !c.archived
                        && !c.agent.is_empty()
                        && c.agent != caller.agent
                        && pending(c).any(|e| {
                            e["result"]["context"] == key
                                && e["result"]["proposal"] == value
                                && e["result"]["revision"] == a["revision"]
                        })
                })
                .ok_or("Choose a current proposal from another agent.")?
                .id
                .clone();
            let reviewer = caller.agent.clone();
            let triggered = caller.events.iter().any(|e| e["contextTrigger"] == true);
            self.review_context(
                &source,
                value,
                action == "approve",
                Some((&reviewer, triggered)),
            )?;
            if let Some(last) = self
                .chats
                .iter_mut()
                .find(|c| c.id == source)
                .and_then(|c| c.events.last_mut())
            {
                last["contextReview"]["reviewer"] = json!(reviewer);
                last["contextReview"]["run"] = json!(run);
            }
        } else {
            let next = match action {
                "rename" => {
                    if !record.kind.is_empty() && !context_records::identifier(value)
                        || value.chars().count() > 180
                        || value.chars().any(char::is_control)
                        || self
                            .ext
                            .contexts
                            .iter()
                            .any(|r| !r.archived && r.name.eq_ignore_ascii_case(value))
                    {
                        return Err("Use a unique context name.".into());
                    }
                    record.text.clone()
                }
                _ if !record.kind.is_empty() => record.change(action, value)?,
                "delete" => String::new(),
                "update" => value.to_string(),
                "append" if !record.text.is_empty() => format!("{}\n\n{value}", record.text),
                "append" => value.into(),
                _ => return Err("Unsupported context action.".into()),
            };
            if next.len() > 128 * 1024 || next == record.text && action != "rename" {
                return Err("Invalid or unchanged record.".into());
            }
            let r = self.ext.contexts.iter_mut().find(|r| r.id == key).unwrap();
            self.ext
                .history
                .push(r.replace(next, (action == "rename").then(|| value.to_string()))?);
            let actor = caller.agent.clone();
            if !caller.events.iter().any(|e| e["contextTrigger"] == true) {
                self.queue_context(&key, &actor, None);
            }
        }
        let record = self.ext.contexts.iter().find(|r| r.id == key).unwrap();
        Ok(json!({"context":key,"revision":record.revision,"name":record.name,"status":action}))
    }
}

#[::core::prelude::v1::test]
fn context_rights_require_independent_reviewer_and_check_current_revision() {
    let mut s = Store::default();
    s.ext.contexts.push(ContextRecord {
        id: "record".into(),
        name: "Notes".into(),
        text: "Original".into(),
        revision: 1,
        ..Default::default()
    });
    for owner in ["writer", "reviewer"] {
        let mut agent = Agent {
            id: owner.into(),
            name: owner.into(),
            instructions: "Review notes".into(),
            tools: vec!["context_record".into()],
            ..Default::default()
        };
        agent.policy.contexts.push("record".into());
        agent.policy.context_rights.insert(
            "record".into(),
            if owner == "writer" {
                vec!["propose".into(), "approve".into()]
            } else {
                vec!["approve".into(), "update".into()]
            },
        );
        s.agents.push(agent.into());
        s.chats.push(Chat {
            id: owner.into(),
            agent: owner.into(),
            ..Default::default()
        });
    }
    let scope = s.scoped(&s.chats[0]).unwrap();
    let proposal = json!({"tool":"context_record","action":"append","context":"record","text":"New text","revision":1});
    assert!(!direct(&scope, &proposal).unwrap());
    let r = propose(&scope.grants, &proposal).unwrap();
    s.chats[0]
        .events
        .push(json!({"action":proposal,"result":r}));
    let accept = json!({"tool":"context_record","action":"approve","context":"record","id":r["proposal"],"revision":1});
    assert!(s.context_action("writer", &accept).is_err());
    let reviewer = s.scoped(&s.chats[1]).unwrap();
    assert!(direct(&reviewer, &accept).unwrap());
    assert!(propose(&reviewer.grants, &proposal).is_err());
    s.context_action("reviewer", &accept).unwrap();
    assert_eq!(s.ext.contexts[0].text, "Original\n\nNew text");
    assert!(s.context_action("reviewer", &accept).is_err());
    let update = json!({"tool":"context_record","action":"update","context":"record","text":"V3","revision":2});
    assert!(direct(&scope, &update).is_err());
    assert!(s.context_action("writer", &update).is_err());
    s.context_action("reviewer", &update).unwrap();
    assert_eq!(s.ext.contexts[0].text, "V3");
    assert_eq!(s.ext.history[1].text, "Original\n\nNew text");
    assert!(s.context_action("reviewer", &update).is_err());
    s.agents[1].settings.policy.context_rights.clear();
    assert!(
        s.context_action(
            "reviewer",
            &json!({"action":"update","context":"record","revision":3,"text":"V4"})
        )
        .is_err()
    );
}

impl Store {
    // Imports never replace a record, acquire a grant, or reuse an agent ID.
    pub fn import_contexts(&mut self, bytes: &[u8]) -> Result<()> {
        #[derive(serde::Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Backup {
            contexts: Vec<ContextRecord>,
            #[serde(default)]
            proofs: Vec<crate::family_context::Review>,
            history: Vec<Revision>,
        }
        if bytes.len() > 32 * 1024 * 1024 {
            return Err("Backup exceeds 32 MB.".into());
        }
        let mut backup: Backup =
            serde_json::from_slice(bytes).map_err(|_| "Choose a Koala context backup.")?;
        if backup.contexts.is_empty() || backup.contexts.len() > 5000 {
            return Err("Invalid context count.".into());
        }
        let mut ids = std::collections::HashMap::new();
        let mut names = self
            .ext
            .contexts
            .iter()
            .map(|c| c.name.to_lowercase())
            .collect::<std::collections::HashSet<_>>();
        for record in &mut backup.contexts {
            record.check_contents(&record.text)?;
            if record.id.is_empty()
                || record.text.len() > 128 * 1024
                || record.name.trim().is_empty()
                || record.name.len() > 512
                || record.name.chars().any(char::is_control)
                || record.revision == u64::MAX
            {
                return Err("Invalid context backup.".into());
            }
            let fresh = id();
            if ids.insert(record.id.clone(), fresh.clone()).is_some() {
                return Err("Duplicate record ID.".into());
            }
            record.id = fresh;
            let base = record.name.trim().to_owned();
            record.name = base.clone();
            let mut i = 1;
            while !names.insert(record.name.to_lowercase()) {
                i += 1;
                record.name = format!("{base} ({i})");
            }
        }
        for c in &mut backup.contexts {
            if !c.people.is_empty() {
                c.people = ids.get(&c.people).ok_or("Missing people context.")?.clone()
            }
        }
        crate::family_context::import_reviews(&backup.contexts, &ids, &mut backup.proofs)?;
        for rev in &mut backup.history {
            rev.owner = ids
                .get(&rev.owner)
                .ok_or("Unknown context in history.")?
                .clone();
            let record = backup
                .contexts
                .iter()
                .find(|r| r.id == rev.owner)
                .ok_or("Missing context.")?;
            record.check_contents(&rev.text)?;
            if rev.text.len() > 128 * 1024
                || rev.key.len() > 512
                || rev.key.chars().any(char::is_control)
            {
                return Err("Invalid context history.".into());
            }
        }
        self.ext.family_reviews.extend(backup.proofs);
        self.ext.contexts.extend(backup.contexts);
        self.ext.history.extend(backup.history);
        Ok(())
    }
}

#[::core::prelude::v1::test]
fn imports_remap_history_and_never_replace_existing_grants() {
    let mut s = Store::default();
    s.ext.contexts.push(ContextRecord {
        id: "existing".into(),
        name: "Notes".into(),
        text: "old".into(),
        ..Default::default()
    });
    let mut backup = json!({"contexts":[{"id":"existing","name":"Notes","text":"new","revision":3}],"history":[{"owner":"existing","key":"Notes","text":"previous"}]});
    s.import_contexts(backup.to_string().as_bytes()).unwrap();
    let copy = &s.ext.contexts[1];
    assert_ne!(copy.id, "existing");
    assert_ne!(copy.name, "Notes");
    assert_eq!(s.ext.contexts[0].text, "old");
    assert_eq!(s.ext.history[0].owner, copy.id);
    backup["history"][0]["owner"] = json!("other");
    assert!(s.import_contexts(backup.to_string().as_bytes()).is_err());
    assert_eq!(s.ext.contexts.len(), 2);
}
