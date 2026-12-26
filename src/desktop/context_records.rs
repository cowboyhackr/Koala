use super::*;
use crate::timing::local_date;
use panels::{Operation::*, bar, op};
use serde_json::Value;
use widgets::*;
const TYPES: &[&str] = &[
    "people",
    "relationships",
    "instructions",
    "knowledge",
    "documents",
    "entities",
    "links",
    "memory",
    "tasks",
    "artifacts",
];
const BLANK: &str = "{\n  \"id\": \"\",\n  \"text\": \"\"\n}";
pub fn key(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && !s.starts_with(['-', '_'])
        && s.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'_' | b'-'))
}
pub fn identifier(s: &str) -> bool {
    s.len() <= 180 && s.split('/').all(key)
}
pub fn row_id(v: &Value) -> Result<&str> {
    v["id"]
        .as_str()
        .filter(|s| key(s) && v.to_string().len() <= 32000)
        .ok_or_else(|| "Use a lowercase record ID and a record up to 32000 bytes.".into())
}
pub fn rows(text: &str) -> Result<Vec<Value>> {
    let data: Vec<Value> = serde_json::from_str(text).map_err(|_| "Invalid context records.")?;
    let mut keys = std::collections::BTreeSet::new();
    for r in &data {
        if !keys.insert(row_id(r)?) {
            return Err("Duplicate record ID.".into());
        }
    }
    Ok(data)
}
impl ContextRecord {
    pub fn visible_to(&self, agent: &str) -> bool {
        !self.archived && (self.agent.is_empty() || self.agent == agent)
    }
    pub fn check_contents(&self, text: &str) -> Result<()> {
        if text.len() > 128 * 1024 {
            return Err("Context exceeds 128 KB.".into());
        }
        if !self.kind.is_empty() {
            if !TYPES.contains(&self.kind.as_str()) {
                return Err("Unknown context type.".into());
            }
            self.check_family_rows(&rows(text)?)?;
        }
        Ok(())
    }
    pub fn replace(&mut self, text: String, name: Option<String>) -> Result<Revision> {
        self.check_contents(&text)?;
        let version = self
            .revision
            .checked_add(1)
            .ok_or("Revision limit reached.")?;
        let stamp = now();
        let prior = Revision {
            time: stamp,
            saved: self.saved,
            version: self.revision,
            owner: self.id.clone(),
            key: self.name.clone(),
            text: std::mem::replace(&mut self.text, text),
        };
        self.saved = stamp;
        self.revision = version;
        if let Some(name) = name {
            self.name = name
        }
        Ok(prior)
    }
    pub fn change(&self, action: &str, input: &str) -> Result<String> {
        if self.family() && action != "delete" {
            return Err("Submit a family proposal for review.".into());
        }
        let mut items = rows(&self.text)?;
        let value: Value = if action == "delete" {
            json!({"id":input})
        } else {
            serde_json::from_str(input).map_err(|_| "Enter one JSON record.".to_owned())?
        };
        let key = row_id(&value)?;
        let index = items.iter().position(|r| r["id"] == key);
        match (action, index) {
            ("delete", Some(i)) => {
                items.remove(i);
            }
            ("append" | "propose", None) => items.push(value),
            ("update" | "propose", Some(i)) if items[i] != value => items[i] = value,
            _ => return Err("Record already exists, is missing, or has not changed.".into()),
        }
        let text = Value::Array(items).to_string();
        self.check_contents(&text)?;
        Ok(text)
    }
}
#[derive(Clone, Debug)]
pub enum Action {
    Create,
    Rename,
    Remove,
    Save,
    Edit(String),
    Delete(String),
    Restore(usize),
    Cancel,
}
fn edit(a: Action) -> Cmd {
    op(ContextEdit(a))
}
pub fn date(t: i64) -> String {
    time::OffsetDateTime::from_unix_timestamp(t)
        .ok()
        .filter(|_| t > 0)
        .map(local_date)
        .unwrap_or_default()
}
impl Desktop {
    pub fn load_context(&mut self, id: &str) {
        self.form.retain(|key, _| !key.starts_with("record_"));
        self.editor = Editor::default();
        self.put("record_kind", "knowledge");
        self.put("record_entry", BLANK);
        if let Some(p) = self
            .data
            .ext
            .contexts
            .iter()
            .find(|p| !p.archived && p.kind == "people")
        {
            self.put("record_people", p.id.clone())
        }
        if let Some(c) = self
            .data
            .ext
            .contexts
            .iter()
            .filter(|c| !c.archived)
            .min_by_key(|c| c.id != id)
            .cloned()
        {
            self.load_research_fields(&c);
            self.put("record_picker", c.id);
            self.put("record_name", c.name);
            self.put("record_version", c.revision.to_string());
        }
        self.prepare_drafts();
    }
    fn check_name(&self, name: &str, current: &str) -> Result<()> {
        if !identifier(name) {
            return Err(
                "Use lowercase letters, numbers, hyphens or underscores in each path segment."
                    .into(),
            );
        }
        if self
            .data
            .ext
            .contexts
            .iter()
            .any(|c| !c.archived && c.id != current && c.name.eq_ignore_ascii_case(name))
        {
            return Err("Choose a unique context ID.".into());
        }
        Ok(())
    }
    pub fn edit_record(&mut self, action: Action) -> Result<()> {
        use self::Action::{Cancel, Create, Delete, Edit, Remove, Rename, Restore, Save};
        if self.view != View::Contexts {
            return Err("Open Contexts.".into());
        }
        if matches!(action, Create) {
            let name = self.get("record_new").trim().to_string();
            self.check_name(&name, "")?;
            let agent = self.get("record_agent").to_owned();
            if !agent.is_empty() && !self.data.agents.iter().any(|a| a.id == agent) {
                return Err("Choose an available owner.".into());
            }
            let c = ContextRecord {
                id: id(),
                name,
                agent,
                kind: self.get("record_kind").into(),
                people: if self.get("record_kind") == "relationships" {
                    self.get("record_people").into()
                } else {
                    String::new()
                },
                revision: 1,
                saved: now(),
                text: "[]".into(),
                ..Default::default()
            };
            if c.kind.is_empty() {
                return Err("Choose a context type.".into());
            }
            c.check_contents(&c.text)?;
            if c.kind == "relationships" {
                c.linked_people(&self.data.ext.contexts)?;
            }
            let key = c.id.clone();
            self.data.ext.contexts.push(c);
            // New contexts must have no implicit rights in an open access draft.
            self.put(&format!("access_right/{key}/propose"), "false");
            self.load_context(&key);
            self.panel.sheet_scroll = ScrollHandle::new();
            self.panel.section = "Records".into();
            self.persist();
            return Ok(());
        }
        if matches!(action, Cancel) {
            self.put("record_confirm", "");
            return Ok(());
        }
        let key = self.get("record_picker").to_owned();
        let i = self
            .data
            .ext
            .contexts
            .iter()
            .position(|c| c.id == key && !c.archived)
            .ok_or("Select a current context.")?;
        let c = &self.data.ext.contexts[i];
        if self.get("record_version") != c.revision.to_string() {
            return Err("Context changed. Select the context again.".into());
        }
        let confirm = match &action {
            Remove => "remove".into(),
            Delete(id) => format!("delete/{id}"),
            Restore(i) => format!("restore/{i}"),
            _ => String::new(),
        };
        if !confirm.is_empty() && self.get("record_confirm") != confirm {
            self.put("record_confirm", confirm);
            return Ok(());
        }
        if c.kind.is_empty() {
            return Err("Use Edit for text contexts.".into());
        }
        if c.family() && matches!(&action, Save | Edit(_) | Restore(_)) {
            return Err("Submit family records for review.".into());
        }
        let mut name = None;
        let next = match action {
            Rename => {
                let value = self.get("record_name").trim();
                self.check_name(value, &key)?;
                if value == c.name {
                    return Ok(());
                }
                name = Some(value.to_string());
                c.text.clone()
            }
            Save => c.change("propose", self.get("record_entry"))?,
            Edit(id) => {
                let data = rows(&c.text)?;
                let value = data
                    .iter()
                    .find(|v| v["id"] == id)
                    .ok_or("Record unavailable.")?;
                self.put(
                    "record_entry",
                    serde_json::to_string_pretty(value).map_err(|e| e.to_string())?,
                );
                self.put("record_confirm", "");
                self.focus_field("record_entry");
                return Ok(());
            }
            Delete(id) => {
                self.data.check_dependents(c, Some(&id))?;
                c.change("delete", &id)?
            }
            Restore(i) => self
                .data
                .ext
                .history
                .get(i)
                .filter(|r| r.owner == key)
                .ok_or("Revision unavailable.")?
                .text
                .clone(),
            Remove => {
                self.data.check_dependents(c, None)?;
                let r = &mut self.data.ext.contexts[i];
                r.revision = r.revision.checked_add(1).ok_or("Revision limit reached.")?;
                r.archived = true;
                r.saved = now();
                for a in &mut self.data.agents {
                    if a.settings.policy.private_tree && a.settings.policy.contexts.contains(&key) {
                        crate::removal::pause(a, &mut self.data.ext);
                        a.settings.policy.clear_private_preview();
                    } else {
                        a.settings.policy.contexts.retain(|k| k != &key);
                        a.settings.policy.context_rights.remove(&key);
                    }
                }
                self.data.prune_context_queue();
                self.load_context("");
                self.load_access(self.get("access_agent").to_owned());
                self.persist();
                return Ok(());
            }
            Create | Cancel => unreachable!(),
        };
        let prior = self.data.ext.contexts[i].replace(next, name)?;
        self.data.ext.history.push(prior);
        self.data.queue_context(&key, "", None);
        self.load_context(&key);
        self.persist();
        Ok(())
    }
    pub fn context_button(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.button(label, cmd, cx)
            .h(px(44.))
            .px(px(16.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
    }
    fn record_actions(
        &self,
        mut group: Div,
        label: &str,
        k: &str,
        action: Action,
        cx: &mut Context<Self>,
    ) -> Div {
        let asking = self.get("record_confirm") == k;
        if asking {
            group = group.child(self.context_button("Cancel", edit(Action::Cancel), cx))
        }
        group.child(self.context_button(if asking { "Confirm" } else { label }, edit(action), cx))
    }
    pub fn new_context_fields(&self, cx: &mut Context<Self>) -> Div {
        let mut agents = vec![("".into(), "Shared".into())];
        agents.extend(
            self.data
                .agents
                .iter()
                .map(|a| (a.id.clone(), a.settings.name.clone())),
        );
        col()
            .flex_none()
            .gap(px(24.))
            .child(self.field("record_new", "Context ID", 44., cx))
            .child(self.dropdown("record_kind", "Type", TYPES, cx))
            .child(self.combo(
                "record_agent",
                "Owner",
                self.get("record_agent"),
                agents,
                cx,
            ))
            .when(self.get("record_kind") == "relationships", |d| {
                d.child(
                    self.combo(
                        "record_people",
                        "People",
                        self.get("record_people"),
                        self.data
                            .ext
                            .contexts
                            .iter()
                            .filter(|p| p.kind == "people" && !p.archived)
                            .map(|p| (p.id.clone(), p.name.clone()))
                            .collect(),
                        cx,
                    ),
                )
            })
            .child(bar().child(self.context_button("Create", edit(Action::Create), cx)))
    }
    pub fn context_rows(&self, c: &ContextRecord, cx: &mut Context<Self>) -> Div {
        let group = bar()
            .gap(px(12.))
            .child(
                self.field("record_name", "Context ID", 44., cx)
                    .w(px(244.))
                    .max_w_full(),
            )
            .child(self.context_button("Rename", edit(Action::Rename), cx));
        let mut body = col()
            .flex_none()
            .gap(px(16.))
            .pt(px(8.))
            .child(self.record_actions(group, "Remove", "remove", Action::Remove, cx))
            .child(bold(format!("{} · v{}", c.kind, c.revision)).text_size(px(14.)));
        let Ok(data) = rows(&c.text) else {
            return body.child("Invalid context records.");
        };
        for value in data {
            let id = value["id"].as_str().unwrap_or_default().to_owned();
            let group = bar().gap(px(12.)).when(!c.family(), |g| {
                g.child(self.context_button("Edit", edit(Action::Edit(id.clone())), cx))
            });
            body = body
                .child(pre(&value).mt(px(10.)))
                .child(self.record_actions(
                    group,
                    "Delete",
                    &format!("delete/{id}"),
                    Action::Delete(id),
                    cx,
                ));
        }
        body = body.child(
            self.field("record_entry", "Record", 134., cx)
                .when(c.family(), |d| d.mt(px(10.))),
        );
        if !c.family() {
            body =
                body.child(bar().child(self.context_button("Save record", edit(Action::Save), cx)))
        }
        if c.family() || !c.agent.is_empty() {
            body = body.child(self.record_sources(c, cx))
        }
        body
    }
    pub fn context_history(&self, c: &ContextRecord, cx: &mut Context<Self>) -> Div {
        let mut body = col().flex_none().gap(px(16.)).pt(px(10.));
        let past = self
            .data
            .ext
            .history
            .iter()
            .enumerate()
            .rev()
            .filter(|(_, r)| r.owner == c.id)
            .map(|(i, r)| (Some(i), r.version, r.saved, r.time, r.text.as_str()));
        for (index, v, saved, replaced, text) in
            std::iter::once((None, c.revision, c.saved, 0, c.text.as_str())).chain(past)
        {
            let key = format!(
                "record_history/{}",
                index.map(|i| i.to_string()).unwrap_or_default()
            );
            let open = self.yes(&key);
            let mut label = if v == 0 {
                "Prior version".to_owned()
            } else {
                format!("v{v}")
            };
            if saved > 0 {
                label.push_str(&format!(" · {}", date(saved)))
            } else if replaced > 0 {
                label.push_str(&format!(" · Replaced {}", date(replaced)))
            }
            body = body.child(
                self.hit(label.clone(), Toggle(key), cx)
                    .when(!self.panel.behind_dialog, |d| d.aria_expanded(open))
                    .min_h(px(40.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(14.))
                    .child(if open { "▾ " } else { "▸ " })
                    .child(label),
            );
            if open {
                if c.kind.is_empty() {
                    body = body.child(div().child(text.to_owned()))
                } else if let Ok(values) = rows(text) {
                    body = body.child(pre(
                        &json!({"version":v,"records":values,"at":saved.saturating_mul(1000)}),
                    ));
                }
                if c.family() {
                    if let Some(proof) = self
                        .data
                        .ext
                        .family_reviews
                        .iter()
                        .find(|p| p.published(&c.id, v))
                    {
                        body = body.child(pre(&proof.details()));
                    }
                } else if let Some(i) = index {
                    body = if c.kind.is_empty() {
                        body.child(bar().child(self.context_button(
                            "Restore",
                            op(PriorRecord(c.id.clone(), i)),
                            cx,
                        )))
                    } else {
                        body.child(self.record_actions(
                            bar(),
                            "Restore",
                            &format!("restore/{i}"),
                            Action::Restore(i),
                            cx,
                        ))
                    };
                }
            }
        }
        body
    }
}
pub fn pre(value: &Value) -> Div {
    div()
        .flex_none()
        .font_family("Menlo")
        .text_size(px(12.))
        .line_height(px(15.))
        .py(px(12.))
        .child(serde_json::to_string_pretty(value).unwrap_or_default())
}
#[cfg(test)]
mod tests {
    #[cfg(feature = "snapshots")]
    use super::{Action, Desktop, TestAppContext, View};
    use super::{Agent, ContextRecord, Store, json, rows};
    #[test]
    fn legacy_context_keeps_the_saved_checkpoint_input() {
        let original =
            json!({"id":"notes","name":"Notes","revision":7,"text":"Keep","archived":false});
        let c: ContextRecord = serde_json::from_value(original.clone()).unwrap();
        assert_eq!(serde_json::to_value(&c).unwrap(), original);
    }
    #[test]
    fn typed_records_enforce_scope_and_preserve_other_records() {
        let mut s = Store::default();
        let c = ContextRecord {
            id: "notes".into(),
            kind: "knowledge".into(),
            agent: "writer".into(),
            name: "notes".into(),
            text: r#"[{"id":"kept","text":"Private note"}]"#.into(),
            revision: 1,
            saved: 15,
            ..Default::default()
        };
        s.ext.contexts.push(c);
        let mut writer = Agent {
            id: "writer".into(),
            name: "Writer".into(),
            instructions: "Edit".into(),
            tools: vec!["context_record".into()],
            ..Default::default()
        };
        writer.policy.contexts.push("notes".into());
        writer.policy.context_rights.insert(
            "notes".into(),
            vec![
                "update".into(),
                "append".into(),
                "delete".into(),
                "propose".into(),
            ],
        );
        let mut other = writer.clone();
        other.id = "other".into();
        s.agents.push(writer.clone().into());
        s.agents.push(other.clone().into());
        assert!(writer.policy.check(&writer, &s).is_ok());
        assert!(other.policy.check(&other, &s).is_err());
        assert!(
            s.select_contexts(&other, "", true)
                .unwrap()
                .content
                .is_none()
        );
        let mut input = json!({"tool":"context_record","context":"notes","action":"append","text":r#"{"id":"second","text":"Added"}"#,"revision":1});
        s.new_chat("".into(), other.id);
        assert!(s.context_action(&s.current.clone(), &input).is_err());
        s.new_chat("".into(), writer.id);
        let run = s.current.clone();
        s.context_action(&run, &input).unwrap();
        assert!(s.context_action(&run, &input).is_err());
        input["revision"] = json!(2);
        assert!(s.context_action(&run, &input).is_err());
        input["action"] = json!("update");
        input["text"] = json!(r#"{"id":"second","text":"Updated"}"#);
        s.context_action(&run, &input).unwrap();
        assert_eq!(rows(&s.ext.contexts[0].text).unwrap()[1]["text"], "Updated");
        assert!(
            s.context_action(
                &run,
                &json!({"context":"notes","revision":3,"action":"delete"})
            )
            .is_err()
        );
        s.context_action(
            &run,
            &json!({"context":"notes","revision":3,"action":"delete","id":"second"}),
        )
        .unwrap();
        assert_eq!(s.ext.history.len(), 3);
        assert_eq!(s.ext.history[0].version, 1);
        assert_eq!(s.ext.history[0].saved, 15);
        assert_eq!(s.ext.contexts[0].text, s.ext.history[0].text);
        let bytes = serde_json::to_vec(&json!({"contexts":s.ext.contexts,"history":s.ext.history}))
            .unwrap();
        let mut restored = Store::default();
        restored.import_contexts(&bytes).unwrap();
        assert_ne!(restored.ext.contexts[0].id, "notes");
        assert!(!restored.ext.contexts[0].visible_to("other"));
        assert_eq!(restored.ext.contexts[0].id, restored.ext.history[0].owner);
        assert_eq!(restored.ext.history[2].version, 3);
        assert!(rows(r#"[{"id":"a"},{"id":"a"}]"#).is_err());
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn edit_restore_and_remove_use_saved_context_and_revision(cx: &mut TestAppContext) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, _| {
                d.data = Store::default();
                d.go(View::Contexts);
                d.put("record_new", "bad//id");
                assert!(d.edit_record(Action::Create).is_err());
                d.put("record_new", "project/outline");
                d.edit_record(Action::Create).unwrap();
                let key = d.get("record_picker").to_string();
                d.put("record_entry", r#"{"id":"first","text":"One"}"#);
                d.edit_record(Action::Save).unwrap();
                d.edit_record(Action::Edit("first".into())).unwrap();
                assert!(d.get("record_entry").contains("One"));
                d.put("record_entry", r#"{"id":"second","text":"Two"}"#);
                d.edit_record(Action::Save).unwrap();
                d.edit_record(Action::Restore(1)).unwrap();
                assert_eq!(d.data.ext.contexts[0].revision, 3);
                d.edit_record(Action::Restore(1)).unwrap();
                assert_eq!(d.data.ext.contexts[0].revision, 4);
                assert_eq!(rows(&d.data.ext.contexts[0].text).unwrap().len(), 1);
                d.put("record_new", "project/two");
                d.edit_record(Action::Create).unwrap();
                assert!(d.edit_record(Action::Restore(1)).is_ok());
                assert!(d.edit_record(Action::Restore(1)).is_err());
                d.load_context(&key);
                d.data.ext.contexts[0].revision += 1;
                assert!(d.edit_record(Action::Save).is_err());
                d.load_context(&key);
                let mut a = Agent::default();
                a.policy.contexts.push(key.clone());
                d.data.agents.push(a.into());
                d.edit_record(Action::Remove).unwrap();
                assert!(!d.data.ext.contexts[0].archived);
                d.edit_record(Action::Remove).unwrap();
                assert!(d.data.ext.contexts[0].archived);
                assert!(d.data.agents[0].settings.policy.contexts.is_empty());
                assert_ne!(d.get("record_picker"), key);
            })
            .unwrap();
    }
}
