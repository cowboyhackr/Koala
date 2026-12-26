use super::*;
use capabilities::ContextRecord;
use panels::{Layer, Operation::*, bar, op, show};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};
use widgets::*;

// Keep the editor and its focus separate from the manager's active record.
// Save access commits independently. Closing the manager discards only its draft.
pub(super) struct Parent {
    view: View,
    modal: Option<Modal>,
    editing: String,
    form: HashMap<String, String>,
    editor: Editor,
    yaml: bool,
    section: String,
    scroll: ScrollHandle,
}
impl Desktop {
    pub(super) fn swap_context_parent(&mut self) {
        use std::mem::swap;
        let Some(parent) = self.context_parent.as_mut() else {
            return;
        };
        swap(&mut self.view, &mut parent.view);
        swap(&mut self.modal, &mut parent.modal);
        swap(&mut self.editing, &mut parent.editing);
        swap(&mut self.editor, &mut parent.editor);
        swap(&mut self.form, &mut parent.form);
        swap(&mut self.yaml, &mut parent.yaml);
        swap(&mut self.panel.section, &mut parent.section);
        swap(&mut self.panel.sheet_scroll, &mut parent.scroll);
    }

    pub(super) fn open_agent_contexts(&mut self) -> Result<()> {
        if self.modal != Some(Modal::Agent)
            || self.context_parent.is_some()
            || !self.data.agents.iter().any(|r| r.id == self.editing)
        {
            return Err("Save the agent before opening Contexts.".into());
        }
        // A response to the covered form must not leave Refresh disabled.
        self.panel.agent_lookups.cancel_pending();
        let key = self.editing.clone();
        self.context_parent = Some(Box::new(Parent {
            view: View::Contexts,
            modal: None,
            editing: String::new(),
            form: HashMap::new(),
            editor: Editor::default(),
            yaml: false,
            section: "Access".into(),
            scroll: ScrollHandle::new(),
        }));
        self.swap_context_parent();
        self.panel.dropdown.clear();
        self.load_context("");
        self.load_access(key);
        Ok(())
    }

    fn sync_access_editor(&mut self, agent: &Agent, preview_changed: bool) -> Result<()> {
        let p = &agent.policy;
        if self.yaml {
            let mut draft = self
                .agent()
                .map_err(|_| "Correct the agent YAML before saving access.")?;
            draft.policy.contexts.clone_from(&p.contexts);
            draft.policy.context_rights.clone_from(&p.context_rights);
            draft.policy.record_limit = p.record_limit;
            draft.policy.retrieval.clone_from(&p.retrieval);
            draft.policy.on_context_change = p.on_context_change;
            if preview_changed {
                draft.policy.upstream.clone_from(&p.upstream);
                draft.policy.agent_contexts.clone_from(&p.agent_contexts);
                draft.policy.private_tree = p.private_tree;
                draft.policy.update_preview = p.update_preview;
            }
            self.put("yaml", agent_yaml::show(&draft, &self.data)?);
        } else {
            self.form.retain(|k, _| !k.starts_with("context/"));
            for id in &p.contexts {
                self.put(&format!("context/{id}"), "true");
            }
            self.put_rights("", &p.context_rights);
            self.put("record_limit", p.record_limit.to_string());
            self.put("retrieval", p.retrieval.clone());
            self.put("on_context_change", p.on_context_change.to_string());
            if preview_changed {
                self.form
                    .retain(|k, _| !k.starts_with("upstream/") && !k.starts_with("agent_context/"));
                for id in &p.agent_contexts {
                    self.put(&format!("agent_context/{id}"), "true");
                }
                for id in &p.upstream {
                    self.put(&format!("upstream/{id}"), "true");
                }
                self.put("private_tree", p.private_tree.to_string());
                self.put("preview", p.update_preview.to_string());
            }
        }
        Ok(())
    }
}

fn words(s: &str) -> BTreeSet<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|s| !s.is_empty())
        .map(String::from)
        .collect()
}
struct Candidate<'a> {
    context: &'a ContextRecord,
    row: Option<Value>,
}
impl Candidate<'_> {
    fn terms(&self) -> BTreeSet<String> {
        if let Some(fields) = self.row.as_ref().and_then(Value::as_object) {
            words(&json!(fields.values().collect::<Vec<_>>()).to_string())
        } else {
            words(&format!("{} {}", self.context.name, self.context.text))
        }
    }
}
#[derive(Default)]
pub struct Selection<'a> {
    pub authorized: Vec<&'a ContextRecord>,
    pub content: Option<String>,
    pub proposals: Vec<Value>,
    pub review: Value,
}
fn rank(rows: &mut Vec<Candidate<'_>>, query: &str, mode: &str) {
    if mode.is_empty() || mode == "structured" {
        return;
    }
    let query = words(query);
    let bags: Vec<_> = rows.iter().map(Candidate::terms).collect();
    let mut weights = BTreeMap::new();
    for bag in bags.iter().filter(|b| !b.is_disjoint(&query)) {
        for term in bag {
            *weights.entry(term).or_insert(0.) += 1. / (bag.len() as f64).sqrt();
        }
    }
    for w in &query {
        weights.insert(w, 1.);
    }
    let mut scored: Vec<_> = rows
        .drain(..)
        .zip(&bags)
        .filter_map(|(r, bag)| {
            let exact = query.intersection(bag).count() as f64;
            let semantic = bag.iter().filter_map(|w| weights.get(w)).sum::<f64>()
                / (bag.len().max(1) as f64).sqrt();
            let score = match mode {
                "exact" => exact,
                "semantic" => semantic,
                _ => exact + semantic,
            };
            (score > 0. || mode == "hybrid").then_some((r, score))
        })
        .collect();
    scored.sort_by(|a, b| b.1.total_cmp(&a.1));
    rows.extend(scored.into_iter().map(|(r, _)| r));
}

impl Store {
    // The saved preview and both execution paths consume this exact JSON.
    // Only a model with Context Record receives mutation grants and proposals.
    pub fn select_contexts<'a>(
        &'a self,
        agent: &Agent,
        question: &str,
        with_tool: bool,
    ) -> Result<Selection<'a>> {
        let p = &agent.policy;
        let mut selection = Selection::default();
        if p.private_tree || p.contexts.is_empty() {
            return Ok(selection);
        }
        let start = std::time::Instant::now();
        let mut rows = Vec::new();
        // The saved order decides ties and which records fit a small budget.
        let mut visible: BTreeMap<_, _> = self
            .ext
            .contexts
            .iter()
            .filter(|r| r.visible_to(&agent.id))
            .map(|r| (&r.id, r))
            .collect();
        for id in &p.contexts {
            let Some(context) = visible.remove(id) else {
                continue;
            };
            if context.kind.is_empty() {
                rows.push(Candidate { context, row: None });
            } else if let Ok(collection) = context_records::rows(&context.text) {
                rows.extend(collection.into_iter().map(|v| Candidate {
                    context,
                    row: Some(v),
                }));
            } else {
                continue;
            }
            selection.authorized.push(context);
        }
        if selection.authorized.is_empty() {
            return Ok(selection);
        }
        let available = rows.len();
        let encoded = |r: &ContextRecord, row: Option<&Value>| {
            let legacy;
            let record = if let Some(v) = row {
                v
            } else {
                legacy = json!({"id":r.id,"text":r.text});
                &legacy
            };
            json!({"context":r.name,"record":record})
        };
        let available_bytes = rows
            .iter()
            .map(|c| encoded(c.context, c.row.as_ref()).to_string().len())
            .sum::<usize>()
            + available.saturating_sub(1);
        let q = if question == "Run the saved task." {
            ""
        } else {
            question
        };
        rank(
            &mut rows,
            &format!("{} {} {}", agent.instructions, agent.goal, q),
            &p.retrieval,
        );
        // A relationship only makes sense with both endpoints in this request.
        rows.sort_by_key(|r| !r.context.people.is_empty());
        let limit = if p.record_limit == 0 {
            usize::MAX
        } else {
            (p.record_limit as usize).min(self.context_length(p) as usize / 2)
        };
        let mut grants = Vec::new();
        if with_tool {
            let pending = self.reviewable(&agent.id, p);
            for c in &selection.authorized {
                let mut rights = vec!["read"];
                rights.extend(
                    ["append", "update", "delete", "propose", "approve", "manage"]
                        .into_iter()
                        .filter(|r| contexts::permits(p, &c.id, r)),
                );
                if rights.len() == 1 {
                    continue;
                }
                let mut grant =
                    json!({"id":c.id,"context":c.name,"version":c.revision,"rights":rights});
                if rights.contains(&"approve") {
                    let items: Vec<_> = pending
                        .iter()
                        .filter(|v| v["context"] == c.id)
                        .take(10)
                        .collect();
                    grant["pending"] = json!(items);
                    selection.proposals.extend(items.into_iter().cloned());
                }
                grants.push(grant);
            }
        }
        let mut bundle = json!({"records":[]});
        if !grants.is_empty() {
            bundle["grants"] = json!(grants);
        }
        let overhead = bundle.to_string().len();
        let mut bytes = overhead;
        if overhead > limit {
            return Err("Increase the saved context token limit to include the grants.".into());
        }
        let mut included = BTreeSet::new();
        let mut seen = BTreeSet::new();
        let mut retrieved = Vec::new();
        let mut records = Vec::new();
        for Candidate { context: r, row } in rows {
            if !r.people.is_empty()
                && !["subject", "object"].iter().all(|k| {
                    row.as_ref()
                        .and_then(|v| v[*k].as_str())
                        .is_some_and(|id| included.contains(&format!("{}/{id}", r.people)))
                })
            {
                continue;
            }
            let item = encoded(r, row.as_ref());
            let size = item.to_string().len() + usize::from(!retrieved.is_empty());
            if bytes + size > limit {
                continue;
            }
            bytes += size;
            bundle["records"].as_array_mut().unwrap().push(item);
            if seen.insert(&r.id) {
                records.push(json!({"id":r.id,"revision":r.revision}));
            }
            let key = if let Some(record) = row {
                let key = format!("{}/{}", r.id, record["id"].as_str().unwrap_or_default());
                included.insert(key.clone());
                key
            } else {
                r.id.clone()
            };
            retrieved.push(key);
        }
        let content = bundle.to_string();
        debug_assert_eq!(content.len(), bytes);
        let sources: Vec<_> = selection
            .authorized
            .iter()
            .map(|r| json!({"id":r.id,"name":r.name,"version":r.revision}))
            .collect();
        selection.review = json!({"records":records,"sources":sources,"retrieved":retrieved,"available":available,
            "tokenUpperBound":content.len(),"limit":(limit!=usize::MAX).then_some(limit),
            "latencyMs":start.elapsed().as_millis(),"fingerprint":crate::engine::version(&content),"omittedBytes":available_bytes.saturating_sub(content.len()-overhead),
            "mode":if p.retrieval.is_empty(){"structured"}else{&p.retrieval}});
        selection.content = Some(content);
        Ok(selection)
    }
    pub fn queue_context(&mut self, id: &str, actor: &str, reviewer: Option<&str>) {
        for a in &self.agents {
            let p = &a.settings.policy;
            if a.id != actor
                && Some(a.id.as_str()) != reviewer
                && p.on_context_change
                && p.contexts.iter().any(|k| k == id)
                && self
                    .ext
                    .contexts
                    .iter()
                    .any(|c| c.id == id && c.visible_to(&a.id))
            {
                self.ext
                    .context_queue
                    .entry(a.id.clone())
                    .or_default()
                    .insert(id.into());
            }
        }
    }
    pub fn invalidate_preview_queue(&mut self, a: &Agent) {
        if !a.policy.update_preview
            || self
                .agents
                .iter()
                .filter(|prev| prev.id == a.id)
                .any(|prev| {
                    let p = &prev.settings.policy;
                    p.upstream != a.policy.upstream
                        || p.private_tree != a.policy.private_tree
                        || p.private_tree && p.contexts != a.policy.contexts
                        || !p.update_preview
                })
        {
            self.ext.queue.retain(|id| id != &a.id);
        }
    }
    pub fn prune_context_queue(&mut self) {
        self.ext.context_queue.retain(|id, records| {
            let Some(a) = self
                .agents
                .iter()
                .find(|a| a.id == *id && a.settings.policy.on_context_change)
            else {
                return false;
            };
            records.retain(|k| {
                a.settings.policy.contexts.contains(k)
                    && self
                        .ext
                        .contexts
                        .iter()
                        .any(|c| c.id == *k && c.visible_to(id))
            });
            !records.is_empty()
        });
    }
}
impl Desktop {
    pub fn next_context_run(&mut self) -> Option<String> {
        self.data.prune_context_queue();
        let key = self
            .data
            .ext
            .context_queue
            .keys()
            .find(|k| {
                !self
                    .data
                    .chats
                    .iter()
                    .any(|c| c.agent == **k && self.jobs.contains_key(&c.id))
            })?
            .clone();
        self.data.ext.context_queue.remove(&key);
        Some(key)
    }
    pub fn load_access(&mut self, key: String) {
        self.form.retain(|k, _| !k.starts_with("access_"));
        let Some(p) = self
            .data
            .agents
            .iter()
            .find(|a| a.id == key)
            .map(|a| a.settings.policy.clone())
        else {
            return;
        };
        self.put("access_agent", key);
        if p.private_tree {
            if let [source] = p.upstream.as_slice() {
                self.put("access_source", source.clone());
            }
            self.put("access_auto", p.update_preview.to_string());
        } else {
            for id in &p.upstream {
                self.put(&format!("access_upstream/{id}"), "true");
            }
            for id in &p.agent_contexts {
                self.put(&format!("access_agent_context/{id}"), "true");
            }
        }
        self.put("access_record_limit", p.record_limit.to_string());
        self.put(
            "access_retrieval",
            if p.retrieval.is_empty() {
                "structured".into()
            } else {
                p.retrieval
            },
        );
        self.put("access_on_context_change", p.on_context_change.to_string());
        self.put_rights("access_", &p.context_rights);
        for id in self
            .data
            .ext
            .contexts
            .iter()
            .filter(|c| !p.contexts.contains(&c.id))
            .map(|c| c.id.clone())
            .collect::<Vec<_>>()
        {
            self.put(&format!("access_right/{id}/propose"), "false");
        }
        for id in p.contexts {
            self.put(&format!("access_context/{id}"), "true");
        }
    }
    fn access_agent(&self) -> Result<Agent> {
        self.data
            .agents
            .iter()
            .find(|a| a.id == self.get("access_agent"))
            .map(|a| a.agent())
            .ok_or_else(|| "Choose an agent.".into())
    }
    pub fn save_access(&mut self) -> Result<()> {
        let mut a = self.access_agent()?;
        if self
            .data
            .chats
            .iter()
            .any(|c| c.agent == a.id && self.jobs.contains_key(&c.id))
        {
            return Err("Wait for the run to finish.".into());
        }
        let p = &mut a.policy;
        let source = self.get("access_source");
        let mut sync_preview = p.private_tree || !source.is_empty();
        let mut contexts = self.selected("access_context/");
        if !source.is_empty() {
            if !p.private_tree && !p.upstream.is_empty() && p.upstream != [source] {
                return Err("Clear other agent outputs in Agent Settings first.".into());
            }
            if !p.agent_contexts.is_empty() {
                return Err(
                    "Remove agent context access before selecting a private preview.".into(),
                );
            }
            p.private_tree = true;
            p.upstream = vec![source.into()];
            p.update_preview = self.yes("access_auto");
        } else if p.private_tree {
            contexts.retain(|id| !p.contexts.contains(id));
            p.upstream.clear();
            p.private_tree = false;
            p.update_preview = false;
        } else {
            let mut outputs = self.selected("access_upstream/");
            let mut inputs = self.selected("access_agent_context/");
            outputs.sort();
            inputs.sort();
            if outputs.len() != p.upstream.len()
                || outputs.iter().any(|id| !p.upstream.contains(id))
            {
                p.upstream = outputs;
                if p.upstream.is_empty() {
                    p.update_preview = false;
                }
                sync_preview = true;
            }
            if inputs.len() != p.agent_contexts.len()
                || inputs.iter().any(|id| !p.agent_contexts.contains(id))
            {
                p.agent_contexts = inputs;
                sync_preview = true;
            }
        }
        p.contexts = contexts;
        p.contexts.sort();
        p.context_rights = self.read_rights("access_", &p.contexts);
        let saved_limit = p.record_limit;
        p.record_limit = self
            .get("access_record_limit")
            .parse()
            .map_err(|_| "Check the token limit.")?;
        crate::contexts::check_limit(p.record_limit, Some(saved_limit))?;
        p.retrieval = self.get("access_retrieval").into();
        p.on_context_change = !p.private_tree && self.yes("access_on_context_change");
        a.policy.check(&a, &self.data)?;
        if self
            .context_parent
            .as_ref()
            .is_some_and(|parent| parent.editing == a.id)
        {
            self.swap_context_parent();
            let result = self.sync_access_editor(&a, sync_preview);
            self.swap_context_parent();
            result?;
        }
        self.data.invalidate_preview_queue(&a);
        self.data
            .agents
            .iter_mut()
            .find(|r| r.id == a.id)
            .ok_or("Agent unavailable.")?
            .settings
            .policy = a.policy;
        self.data.prune_context_queue();
        self.load_access(a.id);
        self.persist();
        Ok(())
    }
    pub fn preview_access(&mut self) -> Result<()> {
        let a = self.access_agent()?;
        let chat = Chat {
            agent: a.id,
            messages: vec![Message::new("user", "Run the saved task.".into())],
            ..Default::default()
        };
        let scope = self.data.scoped(&chat)?;
        let preview = if let Some((_, tree)) = &scope.grants.private_tree {
            serde_json::to_string_pretty(&json!({"privatePreview":tree}))
        } else if !scope.grants.agent_inputs.is_empty() {
            let contexts = scope
                .grants
                .context_blocks
                .iter()
                .map(|b| serde_json::from_str::<Value>(b))
                .collect::<std::result::Result<Vec<_>, _>>()
                .map_err(|_| "Cannot read saved context.")?;
            serde_json::to_string_pretty(
                &json!({"agentInputs":scope.grants.agent_inputs,"contexts":contexts}),
            )
        } else {
            match scope.grants.context_blocks.first() {
                Some(content) => serde_json::from_str::<Value>(content)
                    .and_then(|bundle| serde_json::to_string_pretty(&bundle)),
                None => Ok("[]".to_owned()),
            }
        };
        self.put(
            "access_preview",
            preview.map_err(|_| "Cannot read saved context.")?,
        );
        Ok(())
    }
    pub fn retrieval_controls(&self, prefix: &str, cx: &mut Context<Self>) -> Div {
        let limit = self.field(&format!("{prefix}record_limit"), "Token limit", 44., cx);
        let mode = self.dropdown(
            &format!("{prefix}retrieval"),
            "Retrieval",
            &["structured", "exact", "semantic", "hybrid"],
            cx,
        );
        let trigger = format!("{prefix}on_context_change");
        if prefix == "access_" {
            let change = if self.get("access_source").is_empty() {
                self.access_check(&trigger, "Run on context change", "", cx)
            } else {
                self.access_check(
                    "access_auto",
                    "Update Workspace when the tree grows",
                    "",
                    cx,
                )
            };
            return col()
                .flex_none()
                .gap(px(14.))
                .pt(px(8.))
                .child(
                    bar()
                        .items_start()
                        .gap_x(px(12.))
                        .gap_y(px(16.))
                        .child(limit.w(px(246.)).max_w_full())
                        .child(mode.w(px(170.)).max_w_full()),
                )
                .child(bar().child(change));
        }
        col()
            .gap(px(12.))
            .flex_none()
            .child(
                row()
                    .flex_none()
                    .gap(px(12.))
                    .items_start()
                    .child(limit.w(px(112.)))
                    .child(mode.flex_1().min_w_0()),
            )
            .child(self.check(&trigger, "Run on context change", self.yes(&trigger), cx))
    }
    pub fn access_check(
        &self,
        key: &str,
        label: &'static str,
        context: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let on = self.right_enabled(key);
        let name = if context.is_empty() {
            label.to_owned()
        } else {
            format!("{context} {label}")
        };
        self.hit(name, Toggle(key.into()), cx)
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::CheckBox)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .min_h(px(38.))
            .gap(px(10.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(label)
            .child(self.check_mark(on))
    }
    pub(super) fn agent_sources(&self, target: &str, prefix: &str, cx: &mut Context<Self>) -> Div {
        let mut sources = self
            .data
            .agents
            .iter()
            .filter(|a| a.id != target)
            .peekable();
        if sources.peek().is_none() {
            return div().flex_none();
        }
        let mut body = col()
            .flex_none()
            .gap(px(10.))
            .mt(px(12.))
            .mb(px(12.))
            .child(bold("Agent access").text_size(px(16.)));
        for source in sources {
            let mut group = col()
                .flex_none()
                .min_w_0()
                .p(px(12.))
                .gap(px(4.))
                .rounded(px(10.))
                .border_1()
                .border_color(self.line())
                .child(bold(source.settings.name.clone()).text_size(px(14.)));
            let context_label = if source.settings.kind == "Research" {
                "Read goal, instructions and search leads"
            } else {
                "Read goal and instructions"
            };
            for (field, label) in [
                ("upstream", "Read output and saved records"),
                ("agent_context", context_label),
            ] {
                let key = format!("{prefix}{field}/{}", source.id);
                group = group.child(
                    self.check(&key, label, self.yes(&key), cx)
                        .min_h(px(36.))
                        .when(!self.panel.behind_dialog, |d| {
                            d.aria_label(format!("{} · {label}", source.settings.name))
                        }),
                );
            }
            body = body.child(group);
        }
        body
    }
    pub fn context_permissions(&self, runs: bool, cx: &mut Context<Self>) -> Div {
        let selected = self.get("access_agent");
        let mut body = col().gap(px(16.)).child(
            self.combo(
                "access_agent",
                "Agent",
                selected,
                self.data
                    .agents
                    .iter()
                    .map(|a| (a.id.clone(), a.settings.name.clone()))
                    .collect(),
                cx,
            ),
        );
        if selected.is_empty() {
            return body;
        }
        if runs {
            for c in self.data.chats.iter().filter(|c| {
                !c.archived
                    && c.agent == selected
                    && (c.events.iter().any(|e| {
                        e.get("contextDelivery").is_some()
                            || e["previewTrigger"].is_string()
                            || e["result"]["privatePreview"] == true
                    }) || self.data.ext.contexts.iter().any(|r| contexts::used(c, r)))
            }) {
                let status = crate::run_report::status(c, self.jobs.contains_key(&c.id))
                    .to_ascii_lowercase();
                let label = format!("{} · {status}", context_records::date(c.updated));
                let key = format!("access_details/{}", c.id);
                let open = self.yes(&key);
                body = body.child(
                    self.hit(label.clone(), Toggle(key), cx)
                        .when(!self.panel.behind_dialog, |d| d.aria_expanded(open))
                        .min_h(px(40.))
                        .text_size(px(14.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .child(if open { "▾ " } else { "▸ " })
                        .child(label),
                );
                if open {
                    let deliveries = c
                        .events
                        .iter()
                        .filter_map(|e| e.get("contextDelivery"))
                        .collect::<Vec<_>>();
                    let mut report = json!({"agent":selected,"run":c.id,"status":status,"at":c.updated.saturating_mul(1000),"deliveries":deliveries});
                    if let Some(id) = c.events.iter().find_map(|e| e["previewTrigger"].as_str()) {
                        report["previewTrigger"] = json!(id);
                    }
                    if let Some(r) = c
                        .events
                        .iter()
                        .rev()
                        .map(|e| &e["result"])
                        .find(|r| r["privatePreview"] == true)
                    {
                        report["privatePreview"] =
                            json!({"people":r["people"].as_u64(),"links":r["links"].as_u64()});
                    }
                    body =
                        body.child(context_records::pre(&report)).child(bar().child(
                            self.link_button("Run details", show(Layer::Inspect, &c.id), cx),
                        ));
                }
            }
            return body;
        }
        if self.data.agents.iter().any(|a| {
            a.id == selected
                && (a.settings.policy.private_tree
                    || a.settings.tools.iter().any(|id| id == "save_page"))
        }) {
            let mut sources = vec![(String::new(), "Off".to_owned())];
            sources.extend(
                self.data
                    .agents
                    .iter()
                    .filter(|a| a.id != selected && a.settings.kind == "Research")
                    .map(|a| (a.id.clone(), a.settings.name.clone())),
            );
            body = body.child(
                self.combo(
                    "access_source",
                    "Private family preview",
                    self.get("access_source"),
                    sources,
                    cx,
                )
                .mt(px(8.)),
            );
        }
        if self.get("access_source").is_empty()
            && !self
                .data
                .agents
                .iter()
                .any(|a| a.id == selected && a.settings.policy.private_tree)
        {
            body = body.child(self.agent_sources(selected, "access_", cx));
        }
        body = body.child(self.retrieval_controls("access_", cx));
        for c in self
            .data
            .ext
            .contexts
            .iter()
            .filter(|c| c.visible_to(selected))
        {
            let key = format!("access_context/{}", c.id);
            let active = self.yes(&key);
            let mut choices = bar()
                .gap(px(12.))
                .child(self.access_check(&key, "read", &c.name, cx).px(px(6.)));
            for right in ["append", "update", "propose", "approve", "delete", "manage"] {
                if c.family() && right != "propose" {
                    continue;
                }
                let key = format!("access_right/{}/{right}", c.id);
                choices = if active {
                    choices.child(self.access_check(&key, right, &c.name, cx).px(px(6.)))
                } else {
                    choices.child(
                        row()
                            .px(px(6.))
                            .min_h(px(38.))
                            .gap(px(10.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .opacity(0.45)
                            .child(right)
                            .child(self.check_mark(false)),
                    )
                };
            }
            body = body.child(
                col()
                    .flex_none()
                    .relative()
                    .mx(px(2.))
                    .mt(px(6.))
                    .p(px(13.))
                    .child(
                        div()
                            .absolute()
                            .inset_0()
                            .border_1()
                            .border_color(self.line())
                            .rounded(px(10.)),
                    )
                    .child(
                        div()
                            .absolute()
                            .top(px(-10.))
                            .left(px(12.))
                            .max_w(relative(0.9))
                            .truncate()
                            .bg(self.surface())
                            .px(px(3.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_size(px(13.))
                            .child(c.name.clone()),
                    )
                    .child(choices),
            );
        }
        let mut actions = bar().gap(px(12.));
        for (label, action) in [
            ("Save access", SaveAccess),
            ("Preview saved context", PreviewAccess),
        ] {
            actions = actions.child(
                self.button(label, op(action), cx)
                    .h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD),
            );
        }
        body.child(actions)
            .when(self.get("access_preview").is_empty(), |d| d.pb(px(16.)))
            .when(!self.get("access_preview").is_empty(), |d| {
                d.child(
                    div()
                        .font_family("Menlo")
                        .text_size(px(12.))
                        .py(px(12.))
                        .line_height(px(15.))
                        .child(self.get("access_preview").to_owned()),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::{Agent, ContextRecord, Store, contexts, json};
    #[cfg(feature = "snapshots")]
    use super::{Chat, Cmd, Desktop, Message, TestAppContext, View};
    fn fixture() -> Store {
        let mut s = Store::default();
        for (name, text) in [
            ("one", "wheel axis"),
            ("two", "axis load"),
            ("three", "unrelated"),
            ("other", "wheel sensitive"),
        ] {
            s.ext.contexts.push(ContextRecord {
                id: name.into(),
                name: name.into(),
                text: text.into(),
                revision: 1,
                ..Default::default()
            });
        }
        for name in ["reader", "writer"] {
            let mut a = Agent {
                id: name.into(),
                name: name.into(),
                instructions: "wheel".into(),
                tools: vec!["context_record".into()],
                ..Default::default()
            };
            a.policy.contexts = vec!["one".into(), "two".into(), "three".into()];
            a.policy.on_context_change = true;
            a.policy
                .context_rights
                .insert("one".into(), vec!["update".into()]);
            s.agents.push(a.into());
        }
        s
    }
    #[::core::prelude::v1::test]
    fn retrieval_uses_only_allowed_records_and_fits_whole_blocks() {
        let mut s = fixture();
        let mut a = s.agents[0].agent();
        for (mode, expected) in [
            ("exact", vec!["one"]),
            ("semantic", vec!["one", "two"]),
            ("hybrid", vec!["one", "two", "three"]),
            ("structured", vec!["one", "two", "three"]),
        ] {
            a.policy.retrieval = mode.into();
            assert_eq!(
                s.select_contexts(&a, "", false).unwrap().review["retrieved"],
                json!(expected)
            );
        }
        a.policy.record_limit = 128;
        s.ext.contexts[0].text = "🙂".repeat(35);
        s.ext.contexts[2].archived = true;
        let limited = s.select_contexts(&a, "", false).unwrap();
        assert_eq!(limited.review["retrieved"], json!(["two"]));
        assert!(limited.content.unwrap().len() <= 128);
        assert!(s.select_contexts(&a, "", true).is_err());
        a.policy.record_limit = 20;
        assert!(contexts::validate(&a.policy).is_err());
    }
    #[::core::prelude::v1::test]
    fn collections_rank_complete_rows_and_count_only_selected_bytes() {
        let mut s = fixture();
        let c = &mut s.ext.contexts[0];
        c.kind = "knowledge".into();
        c.name = "wheel".into();
        c.text = json!([
            {"id":"large","text":"wheel ".repeat(110)},
            {"id":"notes","text":"axis load"},
            {"id":"match","text":"wheel axis"},
            {"id":"hidden","text":"unrelated"}
        ])
        .to_string();
        let mut a = s.agents[0].agent();
        a.policy.contexts = vec!["one".into()];
        a.policy.context_tokens = 1024;
        a.policy.record_limit = 8000;
        a.policy.retrieval = "exact".into();
        let selected = s.select_contexts(&a, "", false).unwrap();
        assert_eq!(selected.review["limit"], 512);
        assert_eq!(selected.review["available"], 4);
        assert_eq!(selected.review["retrieved"], json!(["one/match"]));
        assert_eq!(selected.review["records"].as_array().unwrap().len(), 1);
        let block = selected.content.unwrap();
        assert!(!block.contains("sensitive") && !block.contains("hidden"));
        assert_eq!(selected.review["tokenUpperBound"], block.len());
        let bundle: serde_json::Value = serde_json::from_str(&block).unwrap();
        assert_eq!(
            bundle["records"],
            json!([{"context":"wheel","record":{"id":"match","text":"wheel axis"}}])
        );
        assert!(bundle.get("grants").is_none());
        assert!(selected.review["omittedBytes"].as_u64().unwrap() > 0);
        assert_eq!(
            selected.review["fingerprint"],
            crate::engine::version(&block)
        );
        for (mode, n) in [("semantic", 2), ("hybrid", 3), ("structured", 3)] {
            a.policy.retrieval = mode.into();
            let result = s.select_contexts(&a, "", false).unwrap();
            let block = result.content.unwrap();
            assert_eq!(result.review["tokenUpperBound"], block.len());
            let bundle: serde_json::Value = serde_json::from_str(&block).unwrap();
            assert_eq!(bundle["records"].as_array().unwrap().len(), n);
        }
        a.policy.retrieval = "exact".into();
        let result = s.select_contexts(&a, "load", false).unwrap();
        assert_eq!(
            result.review["retrieved"],
            json!(["one/notes", "one/match"])
        );
        a.policy.record_limit = result.review["tokenUpperBound"].as_u64().unwrap() as u32 - 1;
        assert_eq!(
            s.select_contexts(&a, "load", false).unwrap().review["retrieved"],
            json!(["one/notes"])
        );
    }
    #[test]
    fn selection_respects_saved_grant_order_and_deduplicates() {
        let s = fixture();
        let mut a = s.agents[0].agent();
        a.policy.contexts = vec!["two".into(), "one".into(), "two".into()];
        a.policy.retrieval = "structured".into();
        let full = s.select_contexts(&a, "", false).unwrap();
        assert_eq!(full.review["retrieved"], json!(["two", "one"]));
        assert_eq!(full.review["available"], 2);
        assert!(full.review["latencyMs"].is_u64());
        a.policy.record_limit = 128;
        let selected = s.select_contexts(&a, "", false).unwrap();
        assert_eq!(selected.review["retrieved"], json!(["two"]));
        assert_eq!(selected.review["sources"][0]["id"], "two");
    }

    #[test]
    fn pending_items_are_scoped_to_the_review_grant_and_count_against_the_limit() {
        let mut s = fixture();
        let mut a = s.agents[0].agent();
        a.policy.contexts = vec!["one".into()];
        a.policy
            .context_rights
            .insert("one".into(), vec!["approve".into()]);
        a.policy.record_limit = 8000;
        s.agents[1].settings.policy.context_rights.clear();
        s.new_chat(String::new(), "writer".into());
        for i in 0..11 {
            s.chats[0].events.push(json!({
                "action":{"tool":"context_record","action":"append","text":format!("revision {i}")},
                "result":{"context":"one","revision":1,"proposal":format!("p{i}")}
            }));
        }
        let selected = s.select_contexts(&a, "", true).unwrap();
        let block = selected.content.unwrap();
        let bundle: serde_json::Value = serde_json::from_str(&block).unwrap();
        assert_eq!(selected.proposals.len(), 10);
        assert_eq!(bundle["grants"][0]["pending"], json!(selected.proposals));
        assert!(!block.contains("revision 10"));
        let plain = s.select_contexts(&a, "", false).unwrap();
        assert!(plain.proposals.is_empty());
        assert!(!plain.content.unwrap().contains("revision 0"));
        a.policy.record_limit = block.len() as u32 - 1;
        let reduced = s.select_contexts(&a, "", true).unwrap();
        assert_eq!(reduced.review["retrieved"], json!([]));
        a.policy.record_limit = reduced.content.unwrap().len() as u32 - 1;
        assert!(s.select_contexts(&a, "", true).is_err());
        s.agents[1].settings.policy.contexts.clear();
        assert!(
            s.select_contexts(&a, "", true)
                .unwrap()
                .proposals
                .is_empty()
        );
    }

    #[test]
    fn relationships_require_both_selected_people_in_the_linked_collection() {
        let mut s = fixture();
        let mut a = s.agents[0].agent();
        a.policy.contexts.truncate(2);
        a.policy.retrieval = "exact".into();
        a.instructions = "parent Taylor".into();
        let link = &mut s.ext.contexts[0];
        link.kind = "relationships".into();
        link.people = "two".into();
        link.text =
            json!([{"id":"relation","subject":"a","object":"b","role":"parent"}]).to_string();
        let people = &mut s.ext.contexts[1];
        people.kind = "people".into();
        people.text = json!([{"id":"a","name":"Taylor"},{"id":"b","name":"Morgan"}]).to_string();
        let result = s.select_contexts(&a, "", false).unwrap();
        assert_eq!(result.review["retrieved"], json!(["two/a"]));
        assert_eq!(result.review["records"].as_array().unwrap().len(), 1);
        let result = s.select_contexts(&a, "Morgan", false).unwrap();
        assert_eq!(
            result.review["retrieved"],
            json!(["two/a", "two/b", "one/relation"])
        );
        a.policy.record_limit = 128;
        assert_eq!(
            s.select_contexts(&a, "Morgan", false).unwrap().review["records"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        s.ext.contexts[1].agent = "someone-else".into();
        assert!(
            s.select_contexts(&a, "Morgan", false).unwrap().review["retrieved"]
                .as_array()
                .is_none_or(Vec::is_empty)
        );
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn read_only_collection_survives_a_native_profile_restart(cx: &mut TestAppContext) {
        use crate::context_records::Action;
        let dir = tempfile::tempdir().unwrap();
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, cx| {
                let (p, mut s) = crate::store::Profile::open(dir.path().into()).unwrap();
                let a = Agent {
                    id: "reader".into(),
                    name: "Draft reader".into(),
                    instructions: "Review records".into(),
                    scheduled: false,
                    ..Default::default()
                };
                s.agents = vec![a.into()];
                d.data = s;
                d.go(View::Contexts);
                d.put("record_new", "team/notes");
                d.put("record_agent", "reader");
                d.put("record_kind", "knowledge");
                d.edit_record(Action::Create).unwrap();
                d.put("record_entry", r#"{"id":"note","text":"A test record"}"#);
                d.edit_record(Action::Save).unwrap();
                let key = d.get("record_picker").to_owned();
                d.dispatch(Cmd::Toggle(format!("access_context/{key}")), cx);
                d.save_access().unwrap();
                d.preview_access().unwrap();
                let preview = d.get("access_preview").to_string();
                assert!(preview.contains("A test record"));
                p.save(&d.data).unwrap();
                drop(p);
                let (_profile, reopened) = crate::store::Profile::open(dir.path().into()).unwrap();
                d.data = reopened;
                d.load_access("reader".into());
                d.preview_access().unwrap();
                assert_eq!(preview, d.get("access_preview"));
                assert_eq!(d.data.ext.contexts[0].agent, "reader");
                let mut other = d.data.agents[0].agent();
                other.id = "someone-else".into();
                assert!(
                    d.data.select_contexts(&other, "", true).unwrap().review["retrieved"]
                        .as_array()
                        .is_none_or(Vec::is_empty)
                );
                assert!(other.policy.check(&other, &d.data).is_err());
                let a = &d.data.agents[0].settings;
                assert!(!a.scheduled);
                assert_eq!(a.policy.contexts, [key.clone()]);
                assert!(a.policy.context_rights[&key].is_empty());
                assert!(!contexts::permits(&a.policy, &key, "propose"));
            })
            .unwrap();
    }
    #[test]
    fn changes_coalesce_across_restarts_and_cannot_trigger_cycles() {
        let mut s = fixture();
        s.new_chat(String::new(), "writer".into());
        let run = s.chats[0].id.clone();
        let change = |n| json!({"tool":"context_record","context":"one","revision":n,"action":"update","text":format!("new {n}")});
        for i in 1..=2 {
            s.context_action(&run, &change(i)).unwrap();
        }
        let mut s: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        assert_eq!(s.ext.context_queue.len(), 1);
        assert_eq!(s.ext.context_queue["reader"].len(), 1);
        s.agents[0].settings.policy.contexts.clear();
        s.prune_context_queue();
        assert!(s.ext.context_queue.is_empty());
        s.agents[0].settings.policy.contexts.push("one".into());
        s.chats[0].events.push(json!({"contextTrigger":true}));
        s.context_action(&run, &change(3)).unwrap();
        assert!(s.ext.context_queue.is_empty());
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn paired_preview_requires_current_permissions_and_never_sends_rows(cx: &mut TestAppContext) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, _| {
                let (mut s, c) = crate::tree_preview::sample();
                s.ext.contexts = crate::family_context::fixture().0.ext.contexts;
                s.ext.contexts[0].text = r#"[{"id":"one","name":"Private Record"}]"#.into();
                s.agents[0].settings.policy.contexts = vec!["people".into(), "links".into()];
                d.data = s;
                d.go(View::Contexts);
                d.load_access(c.agent.clone());
                d.put("access_context/people", "true");
                assert!(d.save_access().is_err());
                d.put("access_context/links", "true");
                d.put("access_right/links/propose", "true");
                assert!(d.save_access().is_err());
                d.put("access_right/links/propose", "false");
                d.save_access().unwrap();
                d.preview_access().unwrap();
                assert!(d.get("access_preview").contains("Morgan"));
                assert!(!d.get("access_preview").contains("Private Record"));
                let body = d.data.request(&c).unwrap().to_string();
                assert!(!body.contains("Morgan") && !body.contains("Private Record"));
                let mut unsafe_switch = d.data.agents[1].agent();
                unsafe_switch.policy.private_tree = false;
                assert!(unsafe_switch.policy.check(&unsafe_switch, &d.data).is_err());
                d.data.agents[0]
                    .settings
                    .policy
                    .context_rights
                    .insert("links".into(), vec![]);
                assert!(d.data.request(&c).is_err());
                d.put("access_source", "");
                d.save_access().unwrap();
                let p = &d.data.agents[1].settings.policy;
                assert!(p.contexts.is_empty() && p.upstream.is_empty() && !p.private_tree);
            })
            .unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn deleting_either_private_dependency_revokes_the_pair_and_stops_pending_updates(
        cx: &mut TestAppContext,
    ) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, _| {
                for delete_source in [true, false] {
                    let (mut s, c) = crate::tree_preview::sample();
                    let source = s.agents[0].id.clone();
                    s.ext.contexts = crate::family_context::fixture().0.ext.contexts;
                    for a in &mut s.agents {
                        a.settings.policy.contexts = vec!["people".into(), "links".into()];
                    }
                    let b = &mut s.agents[1];
                    b.settings.scheduled = true;
                    b.next_run = Some(123);
                    for key in ["people", "links"] {
                        b.settings.policy.context_rights.insert(key.into(), vec![]);
                    }
                    s.ext.queue.push(c.agent.clone());
                    d.data = serde_json::from_value(json!(s)).unwrap();
                    assert!(d.data.scoped(&c).is_ok());
                    if delete_source {
                        d.remove_saved_agent(&source).unwrap();
                    } else {
                        d.go(View::Contexts);
                        d.load_context("links");
                        for _ in 0..2 {
                            d.edit_record(crate::context_records::Action::Remove)
                                .unwrap();
                        }
                    }
                    let b = d.data.agents.iter().find(|a| a.id == c.agent).unwrap();
                    assert!(!b.settings.scheduled && b.next_run.is_none());
                    assert!(d.data.ext.queue.is_empty());
                    let p = &b.settings.policy;
                    assert!(
                        !p.private_tree
                            && !p.update_preview
                            && p.upstream.is_empty()
                            && p.contexts.is_empty()
                            && p.context_rights.is_empty()
                    );
                }
            })
            .unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn private_preview_grant_never_becomes_unrestricted_output(cx: &mut TestAppContext) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, cx| {
                let (s, chat) = crate::tree_preview::sample();
                d.data = s;
                let source = d.data.agents[0].id.clone();
                d.go(View::Contexts);
                d.load_access(chat.agent.clone());
                assert_eq!(d.get("access_source"), source);
                assert!(d.yes("access_auto"));
                d.data.ext.queue.push(chat.agent.clone());
                d.dispatch(Cmd::Choose("access_source".into(), String::new()), cx);
                d.save_access().unwrap();
                let p = &d.data.agents[1].settings.policy;
                assert!(!p.private_tree && p.upstream.is_empty() && !p.update_preview);
                assert!(d.data.ext.queue.is_empty());
                d.dispatch(Cmd::Choose("access_source".into(), source.clone()), cx);
                assert!(!d.yes("access_auto"));
                d.put("access_context/unknown", "true");
                assert!(d.save_access().is_err());
                assert!(d.data.agents[1].settings.policy.upstream.is_empty());
                d.put("access_context/unknown", "false");
                d.dispatch(Cmd::Toggle("access_auto".into()), cx);
                d.save_access().unwrap();
                let p = &d.data.agents[1].settings.policy;
                assert!(p.private_tree && p.update_preview && !p.on_context_change);
                assert_eq!(p.upstream, [source]);
                let scope = d.data.scoped(&chat).unwrap();
                assert!(
                    scope.grants.private_tree.is_some() && scope.grants.context_blocks.is_empty()
                );
            })
            .unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn legacy_proposal_grant_changes_on_first_click(cx: &mut TestAppContext) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, cx| {
                d.data = fixture();
                d.go(View::Contexts);
                let key = "access_right/two/propose";
                assert!(d.right_enabled(key));
                for on in [false, true] {
                    d.dispatch(Cmd::Toggle(key.into()), cx);
                    assert_eq!(d.right_enabled(key), on);
                    d.save_access().unwrap();
                    assert_eq!(
                        contexts::permits(&d.data.agents[0].settings.policy, "two", "propose"),
                        on
                    );
                    assert_eq!(d.right_enabled(key), on);
                }
                d.dispatch(Cmd::Toggle("access_context/two".into()), cx);
                d.save_access().unwrap();
                assert!(!contexts::permits(
                    &d.data.agents[0].settings.policy,
                    "two",
                    "propose"
                ));
                assert!(!d.right_enabled(key));
            })
            .unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn preview_uses_only_saved_agent_grants_and_preserves_schedule(cx: &mut TestAppContext) {
        let window = cx.add_window(Desktop::new);
        window
            .update(cx, |d, _, cx| {
                d.data = fixture();
                d.data.agents[0].last = 42;
                d.go(View::Contexts);
                d.put("access_context/two", "false");
                d.put("access_context/other", "true");
                assert_eq!(
                    d.read_rights("access_", &["other".into()])["other"],
                    Vec::<String>::new()
                );
                d.put("access_context/other", "false");
                d.put("access_retrieval", "exact");
                d.preview_access().unwrap();
                assert!(d.get("access_preview").contains("axis load"));
                d.save_access().unwrap();
                assert_eq!(d.data.agents[0].last, 42);
                d.preview_access().unwrap();
                let preview = d.get("access_preview");
                assert!(!preview.contains("axis load") && !preview.contains("sensitive"));
                let chat = Chat {
                    agent: "reader".into(),
                    messages: vec![Message::new("user", "Run the saved task.".into())],
                    ..Default::default()
                };
                let bundle: serde_json::Value = serde_json::from_str(preview).unwrap();
                let scope = d.data.scoped(&chat).unwrap();
                assert_eq!(scope.grants.context_blocks.len(), 1);
                let block = &scope.grants.context_blocks[0];
                assert_eq!(bundle.to_string(), *block);
                assert!(
                    d.data.request(&chat).unwrap()["messages"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|v| v["role"] == "system" && v["content"] == *block)
                );
                assert!(
                    bundle["grants"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .any(|g| g["id"] == "one" && g["rights"] == json!(["read", "update"]))
                );
                assert!(
                    d.data
                        .request(&chat)
                        .unwrap()
                        .to_string()
                        .contains("wheel axis")
                );
                d.dispatch(Cmd::Choose("access_agent".into(), "writer".into()), cx);
                assert_eq!(d.get("access_preview"), "");
                assert!(d.yes("access_context/two"));
            })
            .unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn agent_context_grants_round_trip_through_access_form_yaml_and_requests(
        cx: &mut TestAppContext,
    ) {
        use super::{Modal, Value};
        let window = cx.add_window(Desktop::new);
        window.update(cx,|d,_,cx|{
        let source=Agent{id:"source".into(),name:"Archive".into(),kind:"Research".into(),instructions:"Find Dana Reed".into(),goal:"Trace the household".into(),tools:vec!["search_engine".into()],..Default::default()};
        let dest=Agent{id:"dest".into(),name:"Reader".into(),instructions:"Build the timeline".into(),..Default::default()};
        d.data=Store::default();
        let failed=Chat{id:"failed".into(),agent:source.id.clone(),run_task:source.assignment(),error:"Unavailable".into(),events:vec![json!({"request":{"private":"raw data"},"agent":"source","scope":"agent"}), json!({"action":{"tool":"search_engine","engine":"Brave"},"result":{"results":[{"url":"https://example.org/?hidden=1","description":"Dana Reed married Evan Marsh."}]}})],..Default::default()};
        let mut other=failed.clone();
        other.id="other".into();
        other.run_task="old assignment".into();
        other.events[1]["result"]["results"][0]["description"]=json!("Dana Reed married Unrelated.");
        d.data.chats=vec![failed,other,Chat{id:"completed".into(),agent:source.id.clone(),messages:vec![Message::new("assistant","Summary from archive".into())],..Default::default()}];
        d.data.agents=vec![source.into(),dest.into()];
        let chat=Chat{agent:"dest".into(),messages:vec![Message::new("user","Run the saved task.".into())],..Default::default()};
        let request=|d:&Desktop|d.data.request(&chat).unwrap().to_string();
        let before=request(d);
        assert!(!before.contains("Dana Reed")&&!before.contains("Summary from archive"));
        d.open(Modal::Agent,"dest".into());
        d.dispatch(Cmd::Toggle("upstream/source".into()),cx);
        d.dispatch(Cmd::Toggle("agent_context/source".into()),cx);
        let draft=d.agent().unwrap();
        assert_eq!(draft.policy.agent_contexts,["source"]);
        assert_eq!(draft.policy.upstream,["source"]);
        assert_eq!(request(d),before);
        d.dispatch(Cmd::TabYaml,cx);
        assert!(d.yaml && d.get("yaml").contains("agent_contexts"));
        d.open_agent_contexts().unwrap();
        d.dispatch(Cmd::Toggle("access_upstream/source".into()),cx);
        d.save_access().unwrap();
        assert!(request(d).contains("Summary from archive") && !request(d).contains("Dana Reed"));
        d.dispatch(Cmd::Toggle("access_agent_context/source".into()),cx);
        d.save_access().unwrap();
        d.preview_access().unwrap();
        let preview:Value=serde_json::from_str(d.get("access_preview")).unwrap();
        let scope=d.data.scoped(&chat).unwrap();
        assert_eq!(preview["agentInputs"],json!(scope.grants.agent_inputs));
        assert!(scope.tools.is_empty() && scope.connections.is_empty() && scope.grants.discovered.borrow().is_empty() && scope.grants.sources.borrow().is_empty());
        let granted=request(d);
        for expected in ["Trace the household","Dana Reed","Evan Marsh","unverifiedSearchLeads","Summary from archive"] { assert!(granted.contains(expected),"{expected}"); }
        for hidden in ["raw data","Unrelated","hidden=1"] {assert!(!granted.contains(hidden));}
        d.data=serde_json::from_value(serde_json::to_value(&d.data).unwrap()).unwrap();
        assert_eq!(request(d),granted);
        d.swap_context_parent();
        assert!(d.yaml);
        assert_eq!(d.agent().unwrap().policy.agent_contexts,["source"]);
        d.dispatch(Cmd::TabYaml,cx);
        assert!(d.yes("agent_context/source") && d.yes("upstream/source"));
        d.swap_context_parent();
        d.load_access("source".into());
        d.put("access_agent_context/dest","true");
        assert!(d.save_access().is_err());
        d.load_access("dest".into());
        d.put("access_agent_context/source","false");
        d.put("access_upstream/source","false");
        d.save_access().unwrap();
        assert_eq!(request(d),before);
    }).unwrap();
    }
}
