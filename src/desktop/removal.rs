//! Confirm against persisted identity and recheck active work at the point of removal.
use super::*;
use std::collections::BTreeSet;
use widgets::*;

impl Desktop {
    pub fn removal_dialog(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let id = &self.editing;
        let small = width <= 600.;
        let mut note = "";
        let mut action = "Remove";
        let agent = self.return_modal == Some(Modal::Agent);
        let title = match self.return_modal {
            Some(Modal::Agent) => {
                action = "Delete";
                note = if self.data.agents.iter().any(|a| {
                    a.settings.policy.upstream.contains(id)
                        || a.settings.policy.agent_contexts.contains(id)
                }) {
                    "This deletes the agent’s schedule and run history. It pauses automatic runs for dependent agents. Files, emails, and existing chats are kept."
                } else {
                    "This deletes the agent’s schedule and run history. Files, emails, and existing chats are kept."
                };
                self.data
                    .agents
                    .iter()
                    .find(|a| a.id == *id)
                    .map(|a| format!("Delete “{}”?", a.settings.name))
                    .unwrap_or_else(|| "Delete agent?".to_owned())
            }
            Some(Modal::Project) => {
                let p = self.data.projects.iter().find(|p| p.id == *id);
                let mail = self.data.ext.mail.iter().any(|a| a.project == *id);
                let target = self
                    .data
                    .agents
                    .iter()
                    .any(|a| a.settings.policy.delivery_project == *id);
                note = if mail {
                    "This removes its saved context and memory, disconnects its mail accounts and pauses affected agents."
                } else if target {
                    "This removes its saved context and memory and pauses agents that deliver here."
                } else if p.is_some_and(|p| !p.context.is_empty() || !p.memory.is_empty()) {
                    "This removes its saved context and memory."
                } else {
                    ""
                };
                action = "Remove project";
                format!(
                    "Remove “{}”?",
                    p.map(|p| p.name.as_str()).unwrap_or("project")
                )
            }
            Some(Modal::Chat) => {
                let c = self.data.chats.iter().find(|c| c.id == *id);
                action = if c.is_some_and(|c| !c.agent.is_empty()) {
                    "Delete run"
                } else {
                    "Delete chat"
                };
                format!(
                    "Delete “{}”?",
                    c.map(|c| c.title.as_str()).unwrap_or("chat")
                )
            }
            Some(Modal::Connection) => {
                action = "Disconnect";
                format!(
                    "Disconnect “{}”?",
                    self.data
                        .configured(id)
                        .map(|c| c.name.as_str())
                        .unwrap_or("connection")
                )
            }
            Some(Modal::Page) => {
                action = "Delete page";
                format!(
                    "Delete “{}”?",
                    self.data
                        .pages
                        .iter()
                        .find(|p| p.id == *id)
                        .map(|p| p.title.as_str())
                        .unwrap_or("page")
                )
            }
            _ => "Remove this item?".into(),
        };
        let mut body = col().child(bold(title.clone()).text_size(px(16.)).line_height(px(18.)));
        if !note.is_empty() {
            body = body.child(
                div()
                    .mt(px(18.))
                    .text_size(px(14.))
                    .line_height(px(22.4))
                    .child(note),
            );
        }
        let pad = px(if small { 12. } else { 16. });
        body = body.child(
            row()
                .flex_wrap()
                .mt(px(24.))
                .gap(px(if small { 6. } else { 8. }))
                .when(agent, |d| d.justify_end())
                .child(
                    self.button("Cancel", Close, cx)
                        .h(px(44.))
                        .px(pad)
                        .text_size(px(13.)),
                )
                .child(
                    self.button(action, Remove, cx)
                        .h(px(44.))
                        .px(pad)
                        .text_size(px(13.))
                        .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 })),
                ),
        );
        self.popup(&title, width, height, body)
    }
    pub fn remove_saved_agent(&mut self, key: &str) -> Result<()> {
        if key.is_empty() || !self.data.agents.iter().any(|a| a.id == key) {
            return Err("Agent unavailable.".into());
        }
        let mut affected = BTreeSet::from([key.to_owned()]);
        for agent in &self.data.agents {
            if agent
                .settings
                .policy
                .upstream
                .iter()
                .chain(&agent.settings.policy.agent_contexts)
                .any(|s| s == key)
            {
                affected.insert(agent.id.clone());
            }
        }
        if self
            .data
            .chats
            .iter()
            .any(|c| affected.contains(&c.agent) && self.jobs.contains_key(&c.id))
        {
            return Err("Stop the active run first.".into());
        }
        let runs: BTreeSet<_> = self
            .data
            .chats
            .iter()
            .filter(|c| c.agent == key)
            .map(|c| c.id.clone())
            .collect();
        self.data.agents.retain(|a| a.id != key);
        let selected_overview = self.showing_agents() && self.panel.agent_page == key;
        if self.panel.agent_page == key {
            self.panel.agent_page.clear();
        }
        self.panel.expanded_agents.remove(key);
        self.panel.history_limit.remove(key);
        self.panel.nav_limits.remove(&(true, key.into()));
        for a in self
            .data
            .agents
            .iter_mut()
            .filter(|a| affected.contains(&a.id))
        {
            pause(a, &mut self.data.ext);
            a.settings.policy.upstream.retain(|s| s != key);
            a.settings.policy.agent_contexts.retain(|s| s != key);
            if a.settings.policy.private_tree {
                a.settings.policy.clear_private_preview();
            }
        }
        self.data.chats.retain(|c| c.agent != key);
        let ext = &mut self.data.ext;
        ext.source_history.remove(key);
        ext.automatic.remove(key);
        ext.processed_mail.remove(key);
        ext.mail_windows.remove(key);
        ext.folded_agents.retain(|id| id != key);
        ext.queue.retain(|id| !affected.contains(id));
        ext.context_queue.retain(|id, _| !affected.contains(id));
        ext.evals.remove_runs(key, &runs);
        if selected_overview || runs.contains(&self.data.current) {
            self.data.current.clear();
            self.data.project.clear();
            self.put("prompt", "");
            self.go(View::Agents);
        }
        Ok(())
    }
}

impl Desktop {
    // Validate every dependency before changing a credential. Never touch a different project.
    pub fn detach_mail(
        &mut self,
        project: &str,
        single: Option<&str>,
        mut erase: impl FnMut(&str) -> Result<()>,
    ) -> Result<()> {
        if project.is_empty() || !self.data.projects.iter().any(|p| p.id == project) {
            return Err("Project unavailable.".into());
        }
        let accounts: BTreeSet<_> = self
            .data
            .ext
            .mail
            .iter()
            .filter(|m| m.project == project && single.is_none_or(|id| id == m.id))
            .map(|a| a.id.clone())
            .collect();
        if single.is_some() && accounts.is_empty()
            || accounts.iter().any(|id| {
                id.is_empty() || self.data.ext.mail.iter().filter(|a| &a.id == id).count() != 1
            })
        {
            return Err("Check the selected mail account.".into());
        }
        let delivery = |a: &Agent| single.is_none() && a.policy.delivery_project == project;
        let affected: BTreeSet<_> = self
            .data
            .agents
            .iter()
            .filter(|a| {
                delivery(&a.settings)
                    || a.settings
                        .policy
                        .mail
                        .iter()
                        .any(|id| accounts.contains(id))
            })
            .map(|a| a.id.clone())
            .collect();
        if self.panel.busy
            || self.jobs.iter().any(|(id, j)| {
                j.delivery == project
                    || self.data.chats.iter().any(|c| {
                        &c.id == id && (c.project == project || affected.contains(&c.agent))
                    })
            })
        {
            return Err("Wait for the current request.".into());
        }
        for key in &accounts {
            // Save a completed disconnect even if another account fails to disconnect.
            erase(key)?;
            self.data.revoke_automatic(key);
            let ext = &mut self.data.ext;
            ext.reply_accounts.remove(key);
            ext.saved_answers.retain(|_, link| !link.belongs_to(key));
            ext.mail.retain(|m| m.id != *key);
            for a in &mut self.data.agents {
                if a.settings.policy.mail.contains(key) {
                    a.settings.policy.mail.retain(|k| k != key);
                    if a.settings.policy.mail.is_empty() {
                        a.settings.policy.mail_threads = false;
                        a.settings.policy.new_mail_only = false;
                    }
                    pause(a, ext);
                }
            }
            self.persist();
        }
        if single.is_none() {
            self.panel.imap_drafts.retain(|(id, _), _| id != project);
        }
        for a in &mut self.data.agents {
            if delivery(&a.settings) {
                a.settings.policy.delivery_project.clear();
                a.settings.policy.mail_threads = false;
                pause(a, &mut self.data.ext);
            }
        }
        Ok(())
    }
}
pub(super) fn pause(a: &mut AgentRecord, ext: &mut crate::capabilities::Extensions) {
    a.next_run = None;
    a.settings.scheduled = false;
    a.settings.policy.update_preview = false;
    a.settings.policy.on_context_change = false;
    ext.queue.retain(|id| id != &a.id);
    ext.context_queue.remove(&a.id);
}

impl Desktop {
    pub fn removing_tool(&self) -> bool {
        match self.panel.overlay {
            Some(panels::Layer::Group) => self.yes("ext_remove_group"),
            Some(panels::Layer::Script | panels::Layer::Python) => self.yes("ext_remove_tool"),
            _ => false,
        }
    }
    pub fn check_tool_revision(&self) -> Result<()> {
        let current = self
            .data
            .ext
            .catalog
            .iter()
            .find(|d| d.id == self.panel.key);
        if current.is_some_and(|d| d.archived)
            || current.map(Definition::revision).unwrap_or_default() != self.get("ext_revision")
        {
            return Err("This tool changed. Open it again.".into());
        }
        Ok(())
    }
    pub fn confirm_tool_removal(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let group = self.panel.overlay == Some(panels::Layer::Group);
        let key = &self.panel.key;
        let name = if group {
            self.data
                .ext
                .groups
                .iter()
                .find(|v| v.id == *key)
                .map(|v| v.name.as_str())
        } else {
            self.data
                .ext
                .catalog
                .iter()
                .find(|v| v.id == *key)
                .map(|v| v.name.as_str())
        };
        let small = width <= 600.;
        let title = format!("Delete “{}”?", name.unwrap_or("item"));
        let mut body = col().child(bold(title.clone()).text_size(px(16.)).line_height(px(18.)));
        if !group
            && self
                .data
                .agents
                .iter()
                .any(|a| a.settings.tools.contains(key))
        {
            body = body.child(
                self.label("This pauses automatic runs for agents that use the tool.")
                    .mt(px(16.)),
            );
        }
        let pad = px(if small { 12. } else { 16. });
        body = body.child(
            panels::bar()
                .mt(px(24.))
                .gap(px(if small { 6. } else { 8. }))
                .child(
                    self.button("Cancel", Close, cx)
                        .h(px(44.))
                        .px(pad)
                        .text_size(px(13.)),
                )
                .child(
                    self.button(
                        if group { "Delete group" } else { "Delete tool" },
                        panels::op(panels::Operation::ArchiveItem),
                        cx,
                    )
                    .h(px(44.))
                    .px(pad)
                    .text_size(px(13.))
                    .text_color(rgb(if self.dark {
                        0xff9292
                    } else {
                        0xb42318
                    })),
                ),
        );
        self.popup(&title, width, height, body)
    }
}
