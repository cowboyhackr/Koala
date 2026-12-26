//! Read-only run result. Only saved events supply the model and payloads.
mod sections;
use super::*;
use panels::{Layer, bar, show};
use serde_json::Value;
use widgets::*;

pub fn pages<'a>(c: &Chat, all: &'a [Page]) -> Vec<&'a Page> {
    if c.agent.is_empty() || c.archived {
        return vec![];
    }
    let mut rows = Vec::new();
    let mut seen = std::collections::HashSet::new();
    let ids = crate::crawler::scoped_events(c)
        .filter(|e| e.get("error").is_none() && e.get("action").is_some())
        .filter_map(|e| e["workspacePage"].as_str());
    // Earlier GPUI versions only stored a link on the run itself.
    let prior = (!c.events.iter().any(|e| e.get("workspacePage").is_some()))
        .then_some(c.preview_page.as_str());
    for key in ids.chain(prior) {
        if !key.is_empty()
            && seen.insert(key)
            && let Some(p) = all.iter().find(|p| p.id == key && p.owner == c.agent)
        {
            rows.push(p)
        }
    }
    rows
}
fn saved_project(event: &Value) -> Option<&str> {
    let run = &event["historicalRun"];
    [
        &run["projectId"],
        &run["reference"]["projectId"],
        &event["project"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|id| !id.is_empty())
}
fn assessment(turn: &exchanges::Turn) -> bool {
    turn.records.iter().any(|e| {
        e["kind"] == "Goal assessment" || e["purpose"] == "assessment" || e["assessment"] == true
    })
}
pub(crate) fn record_side(event: &Value, outbound: bool) -> Option<Value> {
    if outbound {
        let mut result = serde_json::Map::new();
        for key in [
            "request", "action", "project", "scope", "agent", "time", "kind", "purpose",
        ] {
            if let Some(v) = event.get(key) {
                result.insert(key.into(), v.clone());
            }
        }
        (!result.is_empty()).then_some(Value::Object(result))
    } else {
        payload(event, "response")
    }
}
fn payload(event: &Value, side: &str) -> Option<Value> {
    if side == "request" {
        return event
            .get("request")
            .or_else(|| event.get("action"))
            .cloned();
    }
    let mut out = serde_json::Map::new();
    for k in [
        "response",
        "thinking",
        "usage",
        "result",
        "error",
        "tool_calls",
        "goalAssessment",
        "treeAssessment",
        "reportedCitations",
        "reportError",
        "blocked",
        "receipt",
        "confirmations",
        "browserCheckEvents",
        "mailReads",
        "designReview",
    ] {
        if let Some(value) = event.get(k) {
            out.insert(k.into(), value.clone());
        }
    }
    (!out.is_empty()).then_some(Value::Object(out))
}
// A missing half of an exchange has a display and copy value only. Never add
// that text to the saved event, full export, or a subsequent model request.
pub(crate) fn missing_side(turn: &exchanges::Turn, tab: &str) -> (Value, Value) {
    if tab == "request" {
        let empty = json!("No payload recorded");
        return (empty.clone(), empty);
    }
    let mut record = serde_json::Map::new();
    for event in turn.records {
        if let Some(Value::Object(saved)) = payload(event, "response") {
            record.extend(saved);
        }
    }
    let error = record
        .get("error")
        .filter(|v| !v.is_null() && v.as_str() != Some(""))
        .cloned()
        .unwrap_or_else(|| json!("No response recorded"));
    (json!({"error":error}), Value::Object(record))
}
fn recorded_model(event: &Value) -> Option<&str> {
    let req = &event["request"];
    [
        &req["model"],
        &req["body"]["model"],
        &req["scope"]["payload"]["model"],
        &event["usage"]["model"],
    ]
    .into_iter()
    .filter_map(Value::as_str)
    .find(|s| !s.is_empty())
    .or_else(|| {
        event["response"]["events"]
            .as_array()?
            .iter()
            .find_map(|v| v["model"].as_str().filter(|s| !s.is_empty()))
    })
}

// Keep the saved exchange order, including original request envelopes. Access
// only the chosen side. The complete event log has its own explicit action.
fn run_side(c: &Chat, side: &str, live: bool) -> Result<String> {
    let value = run_record(c, side, live)?;
    serde_json::to_string_pretty(&value).map_err(|_| "Could not copy run records.".into())
}
fn run_record(c: &Chat, side: &str, live: bool) -> Result<Value> {
    let outbound = match side {
        "request" => true,
        "response" => false,
        _ => return Err("Choose Requests or Responses.".into()),
    };
    let mut output = json!({"runId":c.id});
    let mut history = vec![];
    for (index, event) in c
        .events
        .iter()
        .enumerate()
        .filter(|(_, e)| e["historicalRun"].is_object())
    {
        let original = &event["historicalRun"];
        let mut saved = json!({"eventIndex":index});
        if let Some(id) = original["id"].as_str() {
            saved["runId"] = json!(id);
        }
        if outbound {
            saved["scope"] = json!("legacy");
            if let Some(scope) = original["scope"].as_str() {
                saved["recordedScope"] = json!(scope);
            }
            if let Some(id) = saved_project(event) {
                saved["projectId"] = json!(id);
            }
        }
        let fields: &[&str] = if outbound {
            &[
                "agentId",
                "startedAt",
                "window",
                "connectors",
                "toolIds",
                "fileEndpoints",
                "connectorWindows",
                "instructions",
                "goalThreshold",
            ]
        } else {
            &[
                "status",
                "finishedAt",
                "error",
                "summary",
                "report",
                "reportError",
                "goalAssessment",
            ]
        };
        for field in fields {
            if let Some(value) = original.get(*field) {
                saved[*field] = value.clone();
            }
        }
        history.push(saved);
    }
    if !history.is_empty() {
        output["historicalRuns"] = Value::Array(history);
    }
    let mut rows = vec![];
    for turn in exchanges::inspector(&c.events) {
        let entry = &turn.records[0];
        let kind = if turn.archived.is_some() {
            entry["kind"].as_str().unwrap_or("Exchange")
        } else if turn.model() {
            if assessment(&turn) {
                "Goal assessment"
            } else {
                "Model"
            }
        } else if entry.get("action").is_some() {
            "Tool"
        } else {
            "Event"
        };
        let mut row = json!({"kind":kind,"eventIndex":turn.first});
        let mut found = false;
        if let Some(i) = turn.archived {
            row["exchangeIndex"] = json!(i);
            let original = &c.events[turn.first]["historicalRun"];
            if let Some(id) = original["id"].as_str() {
                row["runId"] = json!(id);
            }
            if outbound {
                row["scope"] = json!("legacy");
                if let Some(scope) = original["scope"].as_str() {
                    row["recordedScope"] = json!(scope);
                }
                if let Some(id) = saved_project(&c.events[turn.first]) {
                    row["projectId"] = json!(id);
                }
            }
        }
        for record in turn.records {
            let Some(value) = payload(record, side) else {
                continue;
            };
            found = true;
            if outbound {
                row["request"] = value;
                if turn.archived.is_some() {
                    continue;
                }
                for (key, dest) in [
                    ("scope", "scope"),
                    ("project", "projectId"),
                    ("agent", "agentId"),
                    ("time", "time"),
                ] {
                    if let Some(v) = record.get(key).filter(|v| v.is_string() || v.is_number()) {
                        row[dest] = v.clone();
                    }
                }
            } else if let Value::Object(values) = value {
                for (k, v) in values {
                    row[k] = v;
                }
            }
        }
        if found {
            rows.push(row);
        }
    }
    output["exchanges"] = Value::Array(rows);
    if outbound {
        if !c.agent.is_empty() {
            output["agentId"] = json!(c.agent);
            if !c.run_task.is_empty() {
                output["instructions"] = json!(c.run_task);
            }
            if !c.checkpoint.goal.is_empty() {
                output["goalThreshold"] = json!(c.checkpoint.goal);
            }
        }
    } else {
        output["status"] = json!(run_report::status(c, live));
        if !c.error.is_empty() {
            output["error"] = json!(c.error);
        }
        if let Some(reply) = c.messages.iter().rev().find(|m| m.role == "assistant") {
            output["summary"] = json!(reply.content);
        }
    }
    Ok(output)
}
impl Desktop {
    pub(super) fn copy_run_side(
        &self,
        key: &str,
        side: &str,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.panel.overlay != Some(Layer::Inspect)
            || self.panel.key != key
            || self.get("ext_tab") != side
        {
            return Err("Run selection changed.".into());
        }
        let c = self
            .data
            .chats
            .iter()
            .find(|c| c.id == key)
            .ok_or("Run unavailable.")?;
        let text = run_side(c, side, self.jobs.contains_key(key))?;
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        Ok(())
    }
}

fn summary(c: &Chat) -> String {
    let mut parts = vec![];
    if let Some(last) = c.messages.iter().rev().find(|m| m.role == "assistant") {
        parts.push(last.content.clone());
    }
    if let Some(summary) = crate::research_report::summary(&c.events) {
        parts.push(summary);
    }
    if let Some(reason) = c.agent_stop() {
        parts.push(reason.into());
    } else if run_report::source_interruption(c) {
        parts.push("The run stopped before it produced a final answer.".into());
    } else if !c.error.is_empty() {
        parts.push(c.error.clone());
    }
    parts.join("\n\n")
}
fn historical_projects(c: &Chat, projects: &[Project]) -> Vec<String> {
    let mut labels = vec![];
    let mut seen = std::collections::HashSet::new();
    for event in c
        .events
        .iter()
        .filter(|e| e.get("request").is_some() || e["historicalRun"].is_object())
    {
        let id = saved_project(event);
        if id.is_none() && !c.agent.is_empty() || !seen.insert(id) {
            continue;
        }
        labels.push(match id {
            Some(id) => {
                let project = projects
                    .iter()
                    .find(|p| p.id == id)
                    .map(|p| p.name.as_str())
                    .unwrap_or(id);
                format!("Historical project · {project}")
            }
            None => "Historical scope not recorded".to_owned(),
        });
    }
    labels
}
fn model_name(c: &Chat) -> &str {
    let mut requested = false;
    for event in &c.events {
        if let Some(entries) = event
            .pointer("/historicalRun/exchanges")
            .and_then(Value::as_array)
        {
            for entry in entries
                .iter()
                .filter(|v| matches!(v["kind"].as_str(), Some("Model" | "Goal assessment")))
            {
                requested = true;
                if let Some(name) = recorded_model(entry) {
                    return name;
                }
            }
        }
        requested |= event.get("request").is_some();
        if let Some(name) = recorded_model(event) {
            return name;
        }
    }
    if requested {
        "Model not recorded"
    } else {
        "Model not used"
    }
}
impl Desktop {
    pub(crate) fn report_ready(&self, c: &Chat) -> bool {
        !c.archived
            && !c.checkpoint.running
            && !self.jobs.contains_key(&c.id)
            && run_report::available(c)
    }
    pub(crate) fn open_summary(&self) -> Option<&Chat> {
        if self.view != View::Workspace
            || !self.yes("summary")
            || self.menu
            || self.modal.is_some()
            || self.panel.overlay.is_some()
        {
            return None;
        }
        self.data.chat().filter(|c| self.report_ready(c))
    }

    pub(crate) fn export_summary(&self, cx: &mut Context<Self>) {
        let Some(text) = self.open_summary().and_then(run_report::document) else {
            return;
        };
        let text = text.into_owned();
        let dir = std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(std::env::temp_dir);
        let request = cx.prompt_for_new_path(&dir, Some("Run summary.md"));
        cx.spawn(async move |this, cx| {
            let result = match request.await {
                Ok(Ok(Some(path))) => {
                    cx.background_executor()
                        .spawn(async move { crate::store::create_private(&path, text.as_bytes()) })
                        .await
                }
                Ok(Ok(None)) => return,
                _ => Err("Could not open the save dialog.".into()),
            };
            if let Err(e) = result {
                let _ = this.update(cx, |s, cx| {
                    s.error = e;
                    cx.notify();
                });
            }
        })
        .detach();
    }
    pub(crate) fn report_actions(&self, c: &Chat, inspector: bool, cx: &mut Context<Self>) -> Div {
        let pages = pages(c, &self.data.pages);
        let mut actions = row()
            .flex_none()
            .max_w_full()
            .when(!pages.is_empty(), |d| d.w_full().my(px(12.)))
            .flex_wrap()
            .gap(px(12.))
            .when(!inspector, |d| d.min_h(px(40.)));
        for (i, p) in pages.iter().enumerate() {
            let label = if pages.len() == 1 {
                "Open in Workspace".to_owned()
            } else {
                format!("Open page {} in Workspace", i + 1)
            };
            actions = actions.child(
                self.primary(&label, RunPage(c.id.clone(), p.id.clone()), cx)
                    .aria_label(format!("Open {} in Workspace", p.title))
                    .px(px(16.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .max_w_full()
                    .h(px(44.))
                    .text_size(px(13.)),
            );
        }
        actions.child(
            self.hit("Open run summary in Workspace", Summary(c.id.clone()), cx)
                .when(inspector, |d| {
                    d.text_size(px(16.)).line_height(px(18.)).h(px(18.))
                })
                .when(!inspector, |d| d.min_h(px(36.)).text_size(px(13.)))
                .flex_none()
                .underline()
                .text_color(if self.dark {
                    self.link()
                } else {
                    rgb(0x0000ee)
                })
                .child("Run summary.md"),
        )
    }
    pub fn details(&self, k: &str, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let Some(c) = self.data.chats.iter().find(|c| c.id == k) else {
            return row()
                .absolute()
                .inset_0()
                .occlude()
                .bg(self.surface())
                .justify_center()
                .child("Run unavailable.")
                .child(self.button("Close", Close, cx));
        };
        let small = width <= 600.;
        let job = self.jobs.get(k);
        let status = if job.is_some_and(|j| j.paused.load(Ordering::Acquire)) {
            "Paused"
        } else {
            match run_report::status(c, job.is_some()) {
                "Complete" => "Completed",
                other => other,
            }
        };
        let agent = self.data.agents.iter().find(|a| a.id == c.agent);
        let name = agent
            .map(|a| a.settings.name.as_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&c.title);
        let title = if name.is_empty() { "Run result" } else { name };
        let heading = row()
            .flex_none()
            .gap(px(12.))
            .mb(px(if small { 20. } else { 24. }))
            .child(
                bold(title.to_owned())
                    .min_w_0()
                    .flex_1()
                    .text_size(px(if small { 20. } else { 21. }))
                    .line_height(px(if small { 24. } else { 26. })),
            )
            .child(
                self.hit("Close agent results", Close, cx)
                    .size(px(40.))
                    .justify_center()
                    .child(self.mark(Mark::Close, 20.)),
            );
        let (badge, ink) = match (status, self.dark) {
            ("Completed", false) => (0xecf8ef, 0x176734),
            ("Completed", true) => (0x203427, 0x88db9e),
            ("Failed", false) => (0xfff1f1, 0xba2623),
            ("Failed", true) => (0x3d2324, 0xff817d),
            ("Running", false) => (0xfbf4e3, 0x755209),
            ("Running", true) => (0x383021, 0xeac67d),
            (_, false) => (0xf0f0f1, 0x55575c),
            (_, true) => (0x303030, 0xcdcdcd),
        };
        let mut meta = row()
            .flex_none()
            .flex_wrap()
            .gap(px(if small { 8. } else { 12. }))
            .text_color(self.muted())
            .text_size(px(if small { 12. } else { 13. }))
            .mb(px(if small { 16. } else { 20. }))
            .child(
                bold(status)
                    .px(px(9.))
                    .h(px(25.))
                    .line_height(px(25.))
                    .text_size(px(12.))
                    .rounded(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .bg(rgb(badge))
                    .text_color(rgb(ink)),
            )
            .child(views::stamp(c.updated).replace(" · ", ", "))
            .child(model_name(c).to_owned());
        if self.report_ready(c) {
            meta = meta.child(self.report_actions(c, false, cx));
        }
        let tab = self.get("ext_tab");
        let mut tabs = row()
            .gap(px(4.))
            .p(px(4.))
            .rounded(px(10.))
            .bg(rgb(if self.dark { 0x2b2b2b } else { 0xf2f2f3 }))
            .when(small, |d| d.w_full());
        for (value, label, w) in [
            ("", "Summary", 86.),
            ("request", "Requests", 84.),
            ("response", "Responses", 94.),
        ] {
            tabs = tabs.child(
                self.hit(label, Choose("ext_tab".into(), value.into()), cx)
                    .aria_toggled(if tab == value {
                        Toggled::True
                    } else {
                        Toggled::False
                    })
                    .h(px(36.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM)
                    .justify_center()
                    .when(small, |d| d.flex_1())
                    .when(!small, |d| d.w(px(w)))
                    .when(tab == value, |d| {
                        d.bg(self.surface())
                            .border_1()
                            .border_color(self.line())
                            .shadow_sm()
                    })
                    .child(label),
            );
        }
        let copy_label = match tab {
            "request" => "Copy all requests",
            "response" => "Copy all responses",
            _ => "Copy summary",
        };
        let lists = if tab.is_empty() {
            run_report::listings(c)
        } else {
            vec![]
        };
        let evidence = if tab.is_empty() {
            sections::Evidence::from_run(c, self.yes("ext_read_sources"))
        } else {
            Default::default()
        };
        let copy = if tab.is_empty() {
            let mut text = summary(c);
            let extra = evidence.copy();
            if !extra.is_empty() {
                if !text.is_empty() {
                    text.push_str("\n\n");
                }
                text.push_str(&extra);
            }
            for list in &lists {
                text.push_str(&format!(
                    "\n\nFiles\n{}\n{}{}",
                    list.path,
                    if list.incomplete() {
                        "Incomplete listing\n"
                    } else {
                        ""
                    },
                    list.text()
                ));
            }
            Copy(text)
        } else {
            CopyRunSide(k.to_owned(), tab.to_owned())
        };
        let actions = row()
            .flex_none()
            .flex_wrap()
            .justify_between()
            .when(small, |d| d.justify_end())
            .gap(px(12.))
            .mb(px(20.))
            .child(tabs)
            .child(
                self.button("Requests and responses", show(Layer::Flow, k), cx)
                    .h(px(44.))
                    .w(px(187.))
                    .px(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.)),
            )
            .child(
                self.button(copy_label, copy, cx)
                    .h(px(44.))
                    .w(px(match tab {
                        "request" => 142.,
                        "response" => 152.,
                        _ => 128.,
                    }))
                    .px(px(6.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_size(px(13.)),
            );
        let mut panel = col()
            .id("run-result")
            .role(Role::Dialog)
            .aria_label("Run result")
            .overflow_y_scroll()
            .w(px((width - 20.).min(800.)))
            .max_h(px(height * 0.9))
            .bg(self.surface())
            .p(px(if small { 21. } else { 29. }))
            .rounded(px(if small { 13. } else { 16. }))
            .shadow(self.dialog_shadow())
            .child(heading)
            .child(meta);
        for label in historical_projects(c, &self.data.projects) {
            panel = panel.child(self.label(label).mb(px(16.)));
        }
        panel = panel.child(actions);
        let mut content = col()
            .gap(px(12.))
            .flex_none()
            .when(!tab.is_empty(), |d| d.pr(px(15.)));
        if tab.is_empty() {
            content = content.gap(px(0.)).text_size(px(14.)).line_height(px(22.4));
            let answer = summary(c);
            if !answer.is_empty() {
                content = content.child(div().flex_none().my(px(14.)).child(answer));
            }
            if !evidence.assessment.is_empty() {
                content = content.child(
                    col()
                        .py(px(20.))
                        .border_t_1()
                        .border_color(self.line())
                        .gap(px(14.))
                        .pb(px(34.))
                        .flex_none()
                        .child(
                            bold("Goal threshold")
                                .text_size(px(14.))
                                .line_height(px(17.)),
                        )
                        .when(!evidence.goal.is_empty(), |d| d.child(evidence.goal))
                        .child(evidence.assessment),
                );
            }
            content = content.children(
                evidence
                    .searches
                    .into_iter()
                    .map(|s| div().mb(px(14.)).child(s)),
            );
            if evidence.has_mail {
                content = content.child(
                    self.fold_record("ext_read_sources", "Email sources", cx)
                        .when(!evidence.messages.is_empty(), |d| d.mb(px(12.))),
                );
                for m in evidence.messages {
                    content = content.child(
                        col()
                            .flex_none()
                            .pt(px(16.))
                            .pb(px(30.))
                            .gap(px(14.))
                            .border_b_1()
                            .border_color(self.line())
                            .when(!m.subject.is_empty(), |d| {
                                d.child(bold(m.subject).text_size(px(14.)).line_height(px(17.)))
                            })
                            .when(!m.author.is_empty(), |d| d.child(m.author))
                            .child(
                                div()
                                    .font_family("Menlo")
                                    .text_size(px(14.))
                                    .line_height(px(23.8))
                                    .child(m.body),
                            )
                            .when(m.truncated, |d| d.child("Excerpt")),
                    );
                }
            }
            if evidence.empty {
                content = content.child("No matching messages");
            }
            if evidence.more {
                content = content.child("More matches are available. Refine the search.");
            }
            for list in lists {
                content = content.child(
                    col()
                        .flex_none()
                        .py(px(20.))
                        .border_t_1()
                        .border_color(self.line())
                        .gap(px(14.))
                        .child(bold("Files").text_size(px(14.)).line_height(px(17.)))
                        .child(list.path.clone())
                        .when(list.incomplete(), |d| d.child("Incomplete listing"))
                        .child(
                            div()
                                .text_size(px(14.))
                                .line_height(px(23.8))
                                .mb(px(20.))
                                .child(list.text()),
                        ),
                );
            }
        } else {
            let raw = self.get("ext_format") == "Raw JSON";
            let mut mode = row()
                .flex_none()
                .gap(px(4.))
                .bg(self.side())
                .border_1()
                .border_color(self.line())
                .p(px(4.))
                .rounded(px(10.));
            for name in ["Formatted", "Raw JSON"] {
                mode = mode.child(
                    self.hit(name, Choose("ext_format".into(), name.into()), cx)
                        .aria_toggled(if (name == "Raw JSON") == raw {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                        .h(px(40.))
                        .w(px(98.))
                        .justify_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .when((name == "Raw JSON") == raw, |d| {
                            d.bg(self.surface()).shadow_sm()
                        })
                        .child(name),
                );
            }
            panel = panel.child(row().flex_none().mb(px(20.)).child(mode));
            let lines = self.yes("ext_lines");
            if raw {
                panel = panel.child(
                    self.check("ext_lines", "Show line breaks", lines, cx)
                        .mb(px(12.))
                        .flex_none(),
                );
            }
            let mut count = 0;
            for turn in &exchanges::inspector(&c.events) {
                let sides = turn.sides();
                let selected: Vec<_> = sides
                    .iter()
                    .filter(|s| {
                        s.outbound == (tab == "request")
                            && (!s.field.is_empty()
                                || (turn.archived.is_none()
                                    && !turn.model()
                                    && payload(s.raw, tab).is_some()))
                    })
                    .collect();
                let missing = selected.is_empty();
                // Preserve pair numbering for incomplete calls. Standalone
                // metadata and old summary-only runs are not exchanges.
                if turn.records[0].get("historicalRun").is_some()
                    || (missing
                        && turn.archived.is_none()
                        && !turn.model()
                        && turn.records[0].get("action").is_none())
                {
                    continue;
                }
                let index = count;
                count += 1;
                let model = if turn.model() {
                    turn.records
                        .iter()
                        .find_map(recorded_model)
                        .unwrap_or_default()
                } else {
                    ""
                };
                let label = if turn.model() && assessment(turn) {
                    format!("Goal assessment {tab}")
                } else if turn.model() {
                    format!("Model {tab}")
                } else {
                    turn.title()
                };
                let key = format!("ext_exchange/{tab}/{}", turn.key());
                let open = (index == 0) != self.yes(&key);
                let mut card = col()
                    .flex_none()
                    .rounded(px(9.))
                    .overflow_hidden()
                    .border_1()
                    .border_color(self.line())
                    .child(
                        self.hit(&label, Toggle(key), cx)
                            .aria_expanded(open)
                            .rounded(px(0.))
                            .bg(self.side())
                            .border_b_1()
                            .border_color(self.line())
                            .min_h(px(59.))
                            .px(px(12.))
                            .gap(px(10.))
                            .child(self.label(if open { "⌄" } else { "›" }).text_size(px(20.)))
                            .child(self.label((index + 1).to_string()).text_size(px(13.)))
                            .child(bold(label.clone()).min_w_0().flex_1().text_size(px(13.)))
                            .child(self.label(model.to_owned()).text_size(px(12.))),
                    );
                if open {
                    if missing
                        || turn.archived.is_some()
                            && selected
                                .iter()
                                .all(|s| s.field == "error" || s.payload.is_null())
                    {
                        card = card.child(self.absent_payload(turn, tab, raw, cx));
                    } else {
                        for side in selected {
                            card = card.child(self.payload_view(turn, side, raw, cx));
                        }
                    }
                }
                content = content.child(card);
            }
            if count == 0 {
                content = content.child("No exchanges recorded");
            }
            content = content.pb(px(12.));
        }
        let mut harness = col().flex_none();
        if !tab.is_empty() {
            harness = harness
                .mt(px(12.))
                .border_t_1()
                .border_color(self.line())
                .child(
                    self.fold_record("ext_harness", "Koala run record (harness)", cx)
                        .text_color(self.muted())
                        .text_size(px(13.))
                        .min_h(px(38.)),
                );
            if self.yes("ext_harness") {
                harness = harness.child(
                    col()
                        .id("events-scroll")
                        .overflow_y_scroll()
                        .max_h(px(height * 0.23))
                        .child(self.raw_events(c, cx)),
                )
            }
        }
        let body = col()
            .relative()
            .min_h_0()
            .child(
                col()
                    .id("run-result-content")
                    .min_h_0()
                    .overflow_y_scroll()
                    .track_scroll(&self.panel.overlay_scroll)
                    .child(content),
            )
            .child(self.scrollbar(&self.panel.overlay_scroll, cx));
        row()
            .absolute()
            .inset_0()
            .occlude()
            .bg(self.overlay_color())
            .justify_center()
            .child(
                panel
                    .child(body)
                    .child(harness)
                    .when(!self.error.is_empty(), |d| d.child(self.problem())),
            )
    }
    fn raw_events(&self, c: &Chat, cx: &mut Context<Self>) -> Div {
        let mut filters = bar();
        for (key, label) in [("", "All"), ("action", "Tools"), ("error", "Errors")] {
            filters = filters.child(
                self.button(label, Choose("ext_kind".into(), key.into()), cx)
                    .when(self.get("ext_kind") == key, |d| d.bg(self.side())),
            );
        }
        let list = col()
            .gap(px(12.))
            .child(self.field("ext_query", "Search", 44., cx))
            .child(filters);
        let q = self.get("ext_query").to_lowercase();
        let Ok(mut value) = run_record(c, self.get("ext_tab"), self.jobs.contains_key(&c.id))
        else {
            return list.child("Run unavailable.");
        };
        let filter = self.get("ext_kind");
        if let Some(items) = value["exchanges"].as_array_mut() {
            items.retain(|item| {
                let keep = match filter {
                    "action" => item["kind"] == "Tool",
                    "error" => item.get("error").is_some(),
                    _ => true,
                };
                keep && (q.is_empty() || item.to_string().to_lowercase().contains(&q))
            });
        }
        if self.get("ext_format") == "Raw JSON" {
            let text = exchanges::display(flow::source(&value), self.yes("ext_lines"));
            list.child(div().font_family("Menlo").text_size(px(12.)).child(text))
        } else {
            list.child(self.formatted_value(&value, "ext_harness/value", 0, cx))
        }
    }
}
#[::core::prelude::v1::test]
fn copy_uses_the_selected_side_and_historical_model() {
    let event = json!({"action":{"tool":"calculate"},"result":{"value":2},"error":"Incomplete"});
    assert_eq!(payload(&event, "request").unwrap(), event["action"]);
    let response = payload(&event, "response").unwrap();
    assert!(response.get("action").is_none());
    assert_eq!(response["result"]["value"], 2);
    assert_eq!(response["error"], "Incomplete");
    let c = Chat {
        events: vec![json!({"request":{"model":"original"}}), event],
        ..Default::default()
    };
    assert_eq!(model_name(&c), "original");
    assert!(payload(&c.events[0], "response").is_none());
}

#[::core::prelude::v1::test]
fn moved_chats_keep_each_request_scope_and_unknown_legacy_records() {
    let c = Chat {
        project: "current".into(),
        events: vec![
            json!({"request":{}}),
            json!({"request":{},"project":"old"}),
            json!({"request":{},"project":"old"}),
            json!({"request":{},"project":"past"}),
        ],
        ..Default::default()
    };
    let p = Project {
        id: "old".into(),
        name: "Design".into(),
        ..Default::default()
    };
    assert_eq!(
        historical_projects(&c, &[p]),
        [
            "Historical scope not recorded",
            "Historical project · Design",
            "Historical project · past"
        ]
    );
}

#[::core::prelude::v1::test]
fn run_inspection_preserves_imported_envelopes_without_crossing_sides() {
    let mut c = Chat {
        id: "copy".into(),
        project: "new-project".into(),
        events: vec![
            json!({"historicalRun":{"id":"original","exchanges":[
                {"kind":"Model","request":{"body":{"model":"archived","messages":["question"]}},
                    "response":{"text":"answer"},"confirmations":[{"accepted":true}]},
                {"kind":"Tool","request":{"input":"query"},"response":{"value":"result"},
                    "browserCheckEvents":["measured"]} ]}}),
            json!({"snapshotOf":0,"request":{"model":"duplicate"}}),
            json!({"request":{"model":"later"},"project":"previous-project","scope":"project","time":33}),
            json!({"usage":{"tokens":7}}),
            json!({"response":"completion"}),
            json!({"action":{"tool":"calculate","expression":"1+1"},"result":{"value":2}}),
        ],
        ..Default::default()
    };
    assert_eq!(model_name(&c), "archived");
    let query = run_side(&c, "request", false).unwrap();
    let result = run_side(&c, "response", false).unwrap();
    for excluded in [
        "answer",
        "measured",
        "completion",
        "result",
        "duplicate",
        "new-project",
    ] {
        assert!(!query.contains(excluded), "{excluded}");
    }
    for excluded in ["question", "query", "1+1", "duplicate", "new-project"] {
        assert!(!result.contains(excluded), "{excluded}");
    }
    let q: Value = serde_json::from_str(&query).unwrap();
    let r: Value = serde_json::from_str(&result).unwrap();
    assert_eq!(q["exchanges"].as_array().unwrap().len(), 4);
    assert_eq!(q["exchanges"][0]["runId"], "original");
    assert_eq!(q["exchanges"][0]["request"]["body"]["model"], "archived");
    assert_eq!(q["exchanges"][2]["projectId"], "previous-project");
    assert_eq!(r["exchanges"][0]["confirmations"][0]["accepted"], true);
    assert_eq!(r["exchanges"][1]["browserCheckEvents"][0], "measured");
    assert_eq!(r["exchanges"][2]["usage"]["tokens"], 7);
    assert_eq!(r["exchanges"][3]["result"]["value"], 2);
    assert!(run_side(&c, "invalid", false).is_err());
    c.events.clear();
    assert_eq!(model_name(&c), "Model not used");
}

#[::core::prelude::v1::test]
fn saved_inspections_use_only_original_scope_and_the_selected_direction() {
    let entry = json!({"kind":"Model","request":{"model":"question"},"response":{"text":"answer"},"scope":"project","project":"untrusted","other":"extra"});
    assert!(
        !record_side(&entry, true)
            .unwrap()
            .to_string()
            .contains("answer")
    );
    assert!(
        !record_side(&entry, false)
            .unwrap()
            .to_string()
            .contains("question")
    );
    let chat = Chat {
        project: "current".into(),
        events: vec![
            json!({"historicalRun":{"id":"one","reference":{"projectId":"old"},"scope":"project","instructions":"input","summary":"output","exchanges":[entry]}}),
            json!({"historicalRun":{"id":"two","status":"failed","error":"lost"}}),
            json!({"request":{"model":"check"}}),
            json!({"purpose":"assessment","response":true}),
        ],
        ..Default::default()
    };
    let q = run_record(&chat, "request", false).unwrap();
    let a = run_record(&chat, "response", false).unwrap();
    assert_eq!(q["historicalRuns"][0]["instructions"], "input");
    assert_eq!(a["historicalRuns"][0]["summary"], "output");
    assert_eq!(a["historicalRuns"][1]["error"], "lost");
    assert_eq!(q["exchanges"][0]["scope"], "legacy");
    assert_eq!(q["exchanges"][0]["recordedScope"], "project");
    assert_eq!(q["exchanges"][0]["projectId"], "old");
    assert_eq!(q["exchanges"][1]["kind"], "Goal assessment");
    assert_eq!(a["exchanges"][1]["kind"], "Goal assessment");
    assert_eq!(
        historical_projects(&chat, &[]),
        ["Historical project · old", "Historical scope not recorded"]
    );
    for s in ["output", "lost", "current", "extra", "answer", "untrusted"] {
        assert!(!q.to_string().contains(s), "{s}");
    }
    for s in ["input", "old", "current", "extra", "question", "untrusted"] {
        assert!(!a.to_string().contains(s), "{s}");
    }
}

#[cfg(test)]
#[::core::prelude::v1::test]
fn incomplete_exchange_displays_only_the_selected_side() {
    let events = vec![json!({"historicalRun":{"exchanges":[
        {"kind":"Model","response":{"text":"private answer"}},
        {"kind":"Model","request":{"body":{"model":"local","messages":["private task"]}},"error":"Request interrupted","confirmations":[true]},
        {"kind":"Tool","request":{"input":"private input"}}
    ]}})];
    let rows = exchanges::inspector(&events);
    let (label, request) = missing_side(&rows[0], "request");
    assert_eq!(label, json!("No payload recorded"));
    assert_eq!(label, request);
    let (display, raw) = missing_side(&rows[1], "response");
    assert_eq!(display, json!({"error":"Request interrupted"}));
    assert_eq!(
        raw,
        json!({"error":"Request interrupted","confirmations":[true]})
    );
    let (empty, saved) = missing_side(&rows[2], "response");
    assert_eq!(empty, json!({"error":"No response recorded"}));
    assert_eq!(saved, json!({}));
    let c = Chat {
        events,
        ..Default::default()
    };
    for side in ["request", "response"] {
        let record = run_side(&c, side, false).unwrap();
        assert!(
            !record.contains("No payload recorded") && !record.contains("No response recorded")
        );
    }
}
