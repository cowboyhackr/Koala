//! A failed chat retries a model request. Its saved tool results are data,
//! never a list of operations to execute.
use crate::{
    engine::version,
    store::{Chat, Result, Scope, Store},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

const CHANGED: &str = "The project, history or permissions changed. Restore the original settings or send a new message.";
const INVALID: &str =
    "The last tool round cannot be resumed safely. Review its results and send a new message.";

#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Saved {
    question: usize,
    signature: String,
    first: usize,
    event: usize,
    digest: String,
    pub calls: u32,
    pub repairs: u32,
    pub corrections: u32,
    pub limit: u32,
    pub window: Option<(usize, usize, bool)>,
    pub failed_checks: BTreeSet<[u8; 32]>,
    pub pending_layout: BTreeMap<String, (u32, usize)>,
    pub inspection_only: bool,
}

impl Saved {
    pub fn bind(&mut self, event: usize, body: &Value) {
        self.event = event;
        self.digest = version(&body["messages"].to_string());
    }
}

impl Store {
    pub fn prepare_chat(&self, c: &Chat, scope: &mut Scope, body: &mut Value) -> Result<()> {
        if !c.agent.is_empty() {
            return Ok(());
        }
        let Some((index, m)) = c
            .messages
            .iter()
            .enumerate()
            .rev()
            .find(|(_, m)| !m.incomplete)
        else {
            return Ok(());
        };
        if m.role != "user" || index < c.context_start.unwrap_or_default() {
            return Ok(());
        }
        let g = &scope.grants;
        let selected = |name: &str| scope.tools.iter().any(|t| t == name);
        // Compare the uncompressed input and effective grants. Never transfer
        // configuration, credentials or a provider's options from the old call.
        let signature = version(
            &json!([
                c.id,
                c.project,
                c.context_start.unwrap_or_default(),
                index,
                m.time,
                m.from_browser,
                body["messages"],
                scope.tools,
                scope.connections,
                self.folders(scope),
                g.mail,
                g.commands,
                g.contexts,
                g.policy.format,
                g.tool_ids,
                g.tool_descriptions,
                g.tool_limits,
                selected("email_processor").then_some(&g.email_instructions),
                selected("search_engine").then_some(&g.engines),
                selected("search").then_some(&g.google),
                selected("open_page").then_some(g.page_timeout)
            ])
            .to_string(),
        );
        let Some(saved) = c.chat_retry.as_ref().filter(|r| r.question == index) else {
            scope.grants.chat_retry = Some(Box::new(Saved {
                question: index,
                signature,
                first: c.events.len(),
                limit: scope.steps,
                ..Default::default()
            }));
            return Ok(());
        };
        if saved.signature != signature {
            return Err(CHANGED.into());
        }
        let event = c.events.get(saved.event).ok_or(INVALID)?;
        let messages = &event["request"]["messages"];
        if saved.inspection_only
            || saved.first > saved.event
            || event["scope"] != "project"
            || event["project"] != c.project
            || event["agent"] != ""
            || !messages.is_array()
            || saved.digest != version(&messages.to_string())
            || saved.calls > saved.limit
            || c.events[saved.event + 1..]
                .iter()
                .any(|e| e.get("action").is_some() || e["inspectionOnly"] == true)
        {
            return Err(INVALID.into());
        }
        let (start, task, pinned) = saved.window.ok_or(INVALID)?;
        let rows = messages.as_array().ok_or(INVALID)?;
        if start > task
            || pinned && start == 0
            || rows
                .get(task)
                .is_none_or(|r| r["role"] != "user" || r["content"] != m.content)
        {
            return Err(INVALID.into());
        }
        let mut session = Box::<crate::tool_feedback::Session>::default();
        let mut receipts = Box::<crate::source_receipts::Index>::default();
        let mut working = rows.to_vec();
        let mut count = 0;
        for (i, e) in c
            .events
            .iter()
            .enumerate()
            .take(saved.event)
            .skip(saved.first)
        {
            if e.get("request").is_some()
                && (e.get("project").is_some_and(|v| v != &c.project) || e["scope"] == "agent")
            {
                return Err(INVALID.into());
            }
            let Some(a) = e.get("action") else { continue };
            count += 1;
            if count > saved.calls || !scope.tools.iter().any(|t| t == &a["tool"]) {
                return Err(INVALID.into());
            }
            let r = &e["result"];
            if r.is_null() || crate::progress::failed(r, e["error"].as_str()) {
                continue;
            }
            // Restore page-N references in order. A new search must not
            // assign an old reference to a different result.
            if matches!(a["tool"].as_str(), Some("search" | "search_engine")) {
                let mut restored = r.clone();
                session.annotate(a, &mut restored);
                if &restored != r {
                    return Err(INVALID.into());
                }
            }
            if a["tool"] == "youtube" && a["action"] == "uploads" {
                crate::youtube::retry_uploads(
                    &mut working[task + 1..],
                    a,
                    r,
                    count,
                    &scope.grants.tool_ids,
                );
            }
            session.remember(a, r);
            session.remember_write(a, r, c.edits.iter().any(|edit| edit.event == i));
            receipts.observe(count as usize, a, r);
        }
        // Use the current model and its current request format. Reuse only
        // the working messages of the verified turn.
        body["messages"] = Value::Array(working);
        scope.steps = scope.steps.min(saved.limit);
        scope.grants.retry_observations = Some(session);
        scope.grants.retry_receipts = Some(receipts);
        scope.grants.chat_retry = Some(saved.clone());
        Ok(())
    }
}
