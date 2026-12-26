mod turns;
use super::*;
use panels::{Operation::*, bar, op};
use serde_json::Value;
use widgets::*;
fn finish_nested(mut rows: Div, stack: &mut Vec<(usize, Div, Vec<Div>)>, depth: usize) -> Div {
    while stack.last().is_some_and(|(level, _, _)| *level >= depth) {
        let (level, card, replies) = stack.pop().unwrap();
        let card = card.children(replies);
        if let Some((parent_depth, parent, _)) = stack.last_mut() {
            *parent = std::mem::replace(parent, col())
                .child(card.ml(px(12. + 26. * (level - *parent_depth - 1) as f32)));
        } else {
            rows = rows.child(card.ml(px(26. * level as f32)));
        }
    }
    rows
}
fn run_heading(status: &str, finished: Option<i64>) -> String {
    let Some(t) =
        finished.and_then(|ms| time::OffsetDateTime::from_unix_timestamp(ms.div_euclid(1000)).ok())
    else {
        return status.to_owned();
    };
    let t = t.to_offset(time::UtcOffset::local_offset_at(t).unwrap_or(time::UtcOffset::UTC));
    format!(
        "{status} · {}/{}/{}, {}:{:02}:{:02} {}",
        t.month() as u8,
        t.day(),
        t.year(),
        (t.hour() + 11) % 12 + 1,
        t.minute(),
        t.second(),
        if t.hour() < 12 { "AM" } else { "PM" }
    )
}
fn pretty(v: &Value) -> String {
    serde_json::to_string_pretty(v).unwrap_or_default()
}
impl Store {
    // Keep the labels with the actual request. They must never enter the model payload.
    pub(crate) fn request_snapshot(&self, c: &Chat) -> Option<Value> {
        if !c.agent.is_empty() {
            return None;
        }
        let p = self.projects.iter().find(|p| p.id == c.project)?;
        let section = self.section_name(p);
        Some(json!({
            "project":p.id,"scope":"project","projectName":p.name,
            "projectPath":format!("{section} / {}",p.name),
            "history":c.history_label(),"historyStart":c.context_start.unwrap_or_default(),
            "chatId":c.id, "chatTitle":c.title,"sharedMemory":false,"otherProjects":0
        }))
    }
}
impl Desktop {
    pub fn context_record(&self) -> Result<Value> {
        let id = self.get("ext_chat");
        let c = if id.is_empty() {
            Chat {
                project: self.editing.clone(),
                ..Default::default()
            }
        } else {
            self.data
                .chats
                .iter()
                .find(|c| {
                    c.id == id && c.project == self.editing && !c.archived && c.agent.is_empty()
                })
                .cloned()
                .ok_or("Choose a chat in this project.")?
        };
        if self.get("ext_mode") == "Last request" {
            let mut event = c
                .events
                .iter()
                .rfind(|e| e.get("request").is_some())
                .cloned()
                .ok_or("No saved request.")?;
            if event["scope"] != "project"
                || event["sharedMemory"] == true
                || event["project"].as_str().is_none_or(str::is_empty)
                || event.get("chatId").is_some_and(|id| id != &c.id)
            {
                event["scope"] = json!("legacy");
            }
            return Ok(event);
        }
        let mut store = self.data.clone();
        let mut c = c;
        if !c.draft.trim().is_empty() {
            c.messages.push(Message::new("user", c.draft.trim().into()));
        }
        let original = store
            .projects
            .iter()
            .find(|p| p.id == self.editing)
            .cloned()
            .unwrap_or_default();
        store.projects.retain(|p| p.id != self.editing);
        store.projects.push(Project {
            id: self.editing.clone(),
            name: self.get("name").trim().into(),
            context: self.get("context").into(),
            memory: self.get("memory").into(),
            connections: self.selected("conn/"),
            tools: self.selected("tool/"),
            ..original
        });
        let scope = store.scoped(&c)?;
        let request = crate::history_budget::preview(
            &scope,
            store.scoped_request(&c, &scope)?,
            &store.selected_server()?,
        )?;
        let mut record = store.request_snapshot(&c).ok_or("Choose a project.")?;
        record["request"] = request;
        if record["request"]["breakdown"] == false {
            record["purpose"] = json!("token_count");
        }
        Ok(record)
    }
    pub fn memory_archive(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let small = width <= 600.;
        let h = if small { 290_f32 } else { 258_f32 };
        let field = self
            .input(
                "ext_archive_text",
                "Archived shared memory",
                "",
                h.min((height * 0.50).max(240.)),
                cx,
            )
            .p(px(16.))
            .line_height(px(if small { 25.6 } else { 22.4 }))
            .bg(self.side());
        let body = col()
            .child(self.popup_title("Shared memory archive", small, Some("memory archive"), cx))
            .child(field)
            .pb(px(3.));
        self.sized_popup("Shared memory archive", width, height, 800., 20., body)
    }
    pub fn preview_context(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let small = width <= 600.;
        let has_last = self
            .data
            .chats
            .iter()
            .find(|c| {
                c.id == self.get("ext_chat")
                    && c.project == self.editing
                    && c.agent.is_empty()
                    && !c.archived
            })
            .is_some_and(|c| c.events.iter().any(|e| e.get("request").is_some()));
        let mut options = vec![(String::new(), "New chat".to_string())];
        options.extend(
            self.data
                .chats
                .iter()
                .filter(|c| c.project == self.editing && c.agent.is_empty() && !c.archived)
                .map(|c| (c.id.clone(), format!("{} — {}", c.date_label(), c.title))),
        );
        let mut body = col()
            .flex_none()
            .child(self.popup_title("Context", small, Some("context"), cx))
            .child(
                bold("Chat")
                    .text_size(px(13.))
                    .line_height(px(16.))
                    .mb(px(8.)),
            )
            .child(self.combo("ext_chat", "", self.get("ext_chat"), options, cx));
        let picker = self
            .dropdown(
                "ext_mode",
                "",
                if has_last {
                    &["Next request", "Last request"]
                } else {
                    &["Next request"]
                },
                cx,
            )
            .w(px(if small { 141. } else { 131. }));
        let data = match self.context_record() {
            Ok(v) => v,
            Err(e) => {
                return self.sized_popup(
                    "Context",
                    width,
                    height,
                    800.,
                    20.,
                    body.child(picker.mt(px(22.))).child(self.label(e)),
                );
            }
        };
        let request = &data["request"];
        let legacy = data["scope"] == "legacy";
        let project = data["project"].as_str().unwrap_or_default();
        let name = if legacy || project.is_empty() {
            "Not recorded"
        } else if let Some(recorded) = data["projectPath"]
            .as_str()
            .or_else(|| data["projectName"].as_str())
            .filter(|s| !s.is_empty())
        {
            recorded
        } else {
            project
        };
        let mut meta = col().mt(px(18.)).gap(px(if small { 8. } else { 10. }));
        for (key, value) in [
            ("Project", name),
            (
                "Scope",
                if legacy && data["beforeIsolation"] == true {
                    "Before project isolation"
                } else if legacy {
                    "Historical · scope unknown"
                } else {
                    "Project only"
                },
            ),
            (
                "History",
                data["history"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("Original request"),
            ),
            ("Other projects", if legacy { "Not recorded" } else { "0" }),
            (
                "Shared memory",
                if data["sharedMemory"] == true {
                    "Included in old request"
                } else if legacy && data["beforeIsolation"] != true {
                    "Not recorded"
                } else {
                    "Not sent"
                },
            ),
        ] {
            let size = if small { 12. } else { 13. };
            let line = px(size * 1.5);
            meta = meta.child(
                row()
                    .items_start()
                    .gap(px(if small { 12. } else { 18. }))
                    .child(
                        self.label(key)
                            .text_size(px(size))
                            .line_height(line)
                            .w(relative(if small { 0.385 } else { 0.325 }))
                            .flex_none(),
                    )
                    .child(
                        div()
                            .text_size(px(size))
                            .line_height(line)
                            .flex_1()
                            .min_w_0()
                            .text_right()
                            .child(value.to_owned()),
                    ),
            );
        }
        let model = request["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .unwrap_or("No model selected")
            .to_owned();
        let model = if data["purpose"] == "token_count" {
            format!("{model} · Token count")
        } else {
            model
        };
        let mut toolbar = row()
            .gap(px(if small { 8. } else { 12. }))
            .mt(px(22.))
            .child(picker);
        if !small {
            toolbar = toolbar.child(
                div()
                    .text_size(px(12.))
                    .flex_1()
                    .text_right()
                    .child(model.clone()),
            );
        }
        toolbar = toolbar.child(
            self.hit("Copy context", Copy(pretty(&data)), cx)
                .justify_center()
                .size(px(40.))
                .child(self.symbol("copy", 18.)),
        );
        body = body.child(meta).child(toolbar);
        if small {
            body = body.child(
                div()
                    .mt(px(8.))
                    .line_height(px(15.))
                    .text_size(px(12.))
                    .child(model),
            );
        }
        let rows = request["messages"]
            .as_array()
            .or_else(|| request["input"].as_array());
        let mut messages = col().flex_none();
        if rows.is_none_or(|rows| rows.is_empty()) {
            messages = messages.child(self.label("No context").text_size(px(14.)));
        }
        for m in rows.into_iter().flatten() {
            let content = m["content"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| pretty(m));
            let title = match m["role"].as_str() {
                Some("user") => "You",
                Some("assistant") => "Assistant",
                Some("system") | Some("developer")
                    if legacy
                        && (data["sharedMemory"] == true
                            || content.starts_with(
                                "The user saved this memory for use across chats:",
                            )) =>
                {
                    "Shared memory archive"
                }
                Some("system") | Some("developer") if content.starts_with("Project context:") => {
                    "Project context"
                }
                Some("system") | Some("developer") if content.starts_with("Project memory:") => {
                    "Project memory"
                }
                Some("system") | Some("developer")
                    if content.starts_with("Email search results for this ") =>
                {
                    "Email search results"
                }
                Some("system") | Some("developer")
                    if content.starts_with("Koala tool catalog\n")
                        || content.contains(" Tool schemas: ") =>
                {
                    "Tool catalog"
                }
                Some("system") | Some("developer") => "System prompt",
                _ => "Tool",
            };
            messages = messages.child(
                col()
                    .flex_none()
                    .py(px(18.))
                    .border_t_1()
                    .border_color(self.line())
                    .child(
                        bold(title)
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .mb(px(12.)),
                    )
                    .child(
                        div()
                            .font_family("Menlo")
                            .text_size(px(13.))
                            .line_height(px(22.1))
                            .child(content),
                    ),
            );
        }
        let handle = self.panel.overlay_scroll.clone();
        let gutter = handle.max_offset().y > px(0.);
        let inner = col()
            .id("context-messages")
            .min_h_0()
            .track_scroll(&self.panel.overlay_scroll)
            .max_h(px(
                (height * 0.9 - if small { 419. } else { 425. }).max(110.)
            ))
            .overflow_y_scroll()
            .child(messages.when(gutter, |d| d.pr(px(14.))));
        let pane = col()
            .relative()
            .min_h_0()
            .mt(px(16.))
            .on_children_prepainted(move |_, w, _| {
                if gutter != (handle.max_offset().y > px(0.)) {
                    w.request_animation_frame();
                }
            })
            .child(inner)
            .when(gutter, |d| {
                d.child(
                    self.scrollbar(&self.panel.overlay_scroll, cx)
                        .w(px(15.))
                        .bg(self.control())
                        .border_l_1()
                        .border_r_1()
                        .border_color(self.line()),
                )
            });
        self.sized_popup("Context", width, height, 800., 20., body.child(pane))
    }
    pub fn record_dialog(&self, key: &str, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let small = width <= 600.;
        let detail = self.get("ext_detail");
        let selection = serde_json::from_str::<flow::Selection>(detail).ok();
        let title = match detail {
            "stream" => "Stream events".to_owned(),
            "error" => "Error JSON".to_owned(),
            "response" => "Model response".to_owned(),
            _ => selection
                .as_ref()
                .map_or_else(|| "Raw JSON".to_owned(), flow::Selection::heading),
        };
        let raw = matches!(detail, "raw" | "stream") || selection.is_some();
        let index = self.get("ext_index").parse::<usize>().ok();
        let chat = self.data.chats.iter().find(|c| c.id == key);
        let record = if detail == "error" {
            self.panel
                .error_detail
                .as_ref()
                .filter(|(owner, i, _)| owner == key && Some(*i) == index)
                .map(|(_, _, r)| r)
        } else {
            None
        };
        let events = chat.map(|c| c.events.as_slice()).unwrap_or_default();
        let selected = index.and_then(|i| events.get(i));
        let value = selection.as_ref().and_then(|s| selected?.pointer(&s.root));
        let decoded = selection
            .as_ref()
            .filter(|s| s.decoded)
            .and_then(|s| s.decode(value?));
        let matches = selection
            .as_ref()
            .and_then(|s| Some(s.matches(if s.decoded { decoded.as_ref()? } else { value? })))
            .unwrap_or_default();
        let current = self.get("ext_match").parse::<usize>().unwrap_or_default();
        let stream = self
            .panel
            .model_stream
            .as_ref()
            .filter(|s| detail == "stream" && s.owner == key && Some(s.event) == index);
        let field = self.get("ext_stream_field");
        let occurrences = stream.and_then(|s| s.occurrences(field, current));
        let occurrence = self
            .get("ext_stream_occurrence")
            .parse::<usize>()
            .unwrap_or_default();
        let value = occurrences
            .as_ref()
            .and_then(|v| v.get(occurrence))
            .map(|(_, v)| v);
        let source = match selected {
            _ if detail == "stream" && !field.is_empty() => value
                .map(flow::source)
                .unwrap_or_else(|| "Record unavailable.".into()),
            _ if detail == "error" => "Record unavailable.".into(),
            _ if detail == "stream" => stream
                .and_then(|s| s.page(current))
                .unwrap_or_else(|| "Model stream unavailable.".into()),
            _ if selection.is_some() => matches.get(current).map_or_else(
                || "Record unavailable.".to_owned(),
                |(_, v)| flow::source(v),
            ),
            Some(e) if detail == "response" => e["response"]
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| pretty(&e["response"])),
            Some(e) => pretty(e),
            None => "Record unavailable.".into(),
        };
        let mut heading = row()
            .gap(px(if raw { 8. } else { 16. }))
            .justify_between()
            .flex_none()
            .mb(px(if raw {
                12.
            } else if small {
                20.
            } else {
                24.
            }))
            .child(
                bold(title.clone())
                    .when(raw, |d| d.flex_1())
                    .min_w_0()
                    .text_size(px(if small { 20.5 } else { 21.5 })),
            );
        if detail == "error"
            && let Some(i) = index
            && let Some(message) = chat.and_then(|chat| chat.error_at(i))
        {
            heading = heading.child(self.copy_error_button(
                key,
                panels::ErrorSource::Record(i),
                message,
                self.ink(),
                cx,
            ));
        }
        let copy_value = |cx: &mut Context<Self>| {
            self.hit("Copy value", Copy(source.clone()), cx)
                .size(px(32.))
                .flex_none()
                .justify_center()
                .child(self.symbol("copy-muted", 16.))
        };
        // A whole reply has no occurrence row. Keep Copy with Back in
        // that case so the empty pointer does not take a row on narrow screens.
        let copy_by_path = small
            && selection.as_ref().is_some_and(|s| {
                matches.len() > 1
                    || matches
                        .first()
                        .is_some_and(|(p, _)| !s.display_path(p).is_empty())
            });
        if selection.is_some() && !copy_by_path {
            heading = heading.child(copy_value(cx));
        }
        heading = heading.child(
            self.button(if raw { "Back to flow" } else { "Close" }, Close, cx)
                .px(px(16.))
                .font_weight(FontWeight(525.))
                .h(px(44.))
                .text_size(px(13.)),
        );
        let mut panel = col()
            .id("record-panel")
            .role(Role::Dialog)
            .aria_label(title)
            .overflow_y_scroll()
            .w(px((width - 20.).min(800.)))
            .max_h(px(height * 0.9))
            .shadow(self.dialog_shadow())
            .rounded(px(if small { 13. } else { 16. }))
            .bg(self.surface())
            .p(px(if small { 21. } else { 29. }))
            .child(heading);
        let lines = self.yes("ext_lines");
        if raw {
            panel = panel.child(
                self.check("ext_lines", "Show line breaks", lines, cx)
                    .min_h(px(36.))
                    .mb(px(12.))
                    .flex_none()
                    .text_size(px(14.)),
            );
        }
        if let Some(s) = &selection {
            let choices = matches
                .iter()
                .enumerate()
                .map(|(i, (path, _))| (i.to_string(), s.display_path(path).to_owned()))
                .collect::<Vec<_>>();
            let path = if choices.len() > 1 {
                self.combo("ext_match", "", self.get("ext_match"), choices, cx)
            } else if let Some((_, path)) = choices.first().filter(|(_, path)| !path.is_empty()) {
                self.label(path.clone())
                    .font_family("Menlo")
                    .text_size(px(12.))
                    .flex_none()
            } else {
                div()
            };
            panel = panel.child(if copy_by_path {
                row()
                    .flex_none()
                    .gap(px(8.))
                    .child(path.flex_1().min_w_0())
                    .child(copy_value(cx))
            } else {
                path
            });
        } else if detail == "stream" {
            if let Some(s) = stream {
                let fields = s.field_choices();
                if fields.len() > 1 {
                    panel = panel.child(
                        self.combo("ext_stream_field", "Field", field, fields, cx)
                            .mb(px(8.)),
                    );
                }
                let pages = s.choices(field);
                if pages.len() > 1 {
                    panel = panel.child(self.combo(
                        "ext_match",
                        "Events",
                        self.get("ext_match"),
                        pages,
                        cx,
                    ));
                }
                if let Some(items) = &occurrences {
                    let choices = items
                        .iter()
                        .enumerate()
                        .map(|(i, (path, _))| (i.to_string(), path.clone()))
                        .collect();
                    panel = panel.child(
                        self.combo(
                            "ext_stream_occurrence",
                            "Occurrence",
                            self.get("ext_stream_occurrence"),
                            choices,
                            cx,
                        )
                        .mt(px(8.)),
                    );
                }
            }
        } else if raw && events.len() > 1 {
            let choices = events
                .iter()
                .enumerate()
                .map(|(i, _)| (i.to_string(), format!("/events/{i}")))
                .collect();
            panel = panel.child(self.combo("ext_index", "", self.get("ext_index"), choices, cx));
        } else if let Some(i) = index {
            let path = if detail == "response" {
                chat.map(|c| c.response_label(i)).unwrap_or_default()
            } else if let Some(r) = &record {
                r.pointer.clone()
            } else if raw {
                format!("/events/{i}")
            } else {
                format!("/events/{i}/{detail}")
            };
            panel = panel.child(
                div()
                    .child(path)
                    .when(raw, |d| d.text_color(self.muted()))
                    .when(detail != "response", |d| {
                        d.font_family("Menlo")
                            .text_size(px(12.))
                            .line_height(px(14.))
                    })
                    .when(detail == "response", |d| {
                        d.text_size(px(14.)).line_height(px(17.)).mb(px(8.))
                    })
                    .when(detail == "error", |d| d.mt(px(8.)))
                    .flex_none(),
            );
        }
        let text = if let Some(value) = value {
            exchanges::display(pretty(value), lines)
        } else if selection.is_some()
            && let Some((_, value)) = matches.get(current)
        {
            exchanges::display(pretty(value), lines)
        } else if raw {
            exchanges::display(source.clone(), lines)
        } else {
            source.clone()
        };
        let mut code = col()
            .min_h_0()
            .rounded(px(8.))
            .mt(px(8.))
            .bg(self.side())
            .p(px(if detail == "error" { 14. } else { 12. }))
            .font_family("Menlo")
            .text_size(px(if detail == "response" { 13. } else { 12. }))
            .line_height(px(if raw {
                18.
            } else if detail == "response" {
                15.
            } else {
                14.
            }));
        if let Some(r) = record {
            let mark = HighlightStyle {
                background_color: Some(rgb(0x339cff).into()),
                color: Some(self.ink().into()),
                ..Default::default()
            };
            let start = r.text[..r.range.start].rfind('\n').map_or(0, |n| n + 1);
            let end = r.text[r.range.end..]
                .find('\n')
                .map_or(r.text.len(), |n| r.range.end + n);
            let handle = self.panel.detail_scroll.clone();
            let reveal = self.panel.reveal_failure.clone();
            let index = usize::from(start > 1);
            code = code.on_children_prepainted(move |_, w, _| {
                if !reveal.get() {
                    return;
                }
                // A tracked div stores the unscrolled child rectangles in its handle.
                let Some(target) = handle.bounds_for_item(index) else {
                    return;
                };
                let viewport = handle.bounds();
                if viewport.size.height <= px(0.) {
                    return;
                }
                reveal.set(false);
                let spare = viewport.size.height - target.size.height;
                let delta = viewport.top() - target.top() + (spare / 2.).max(px(14.));
                let offset = handle.offset();
                let next = delta.clamp(-handle.max_offset().y, px(0.));
                if next != offset.y {
                    handle.set_offset(point(offset.x, next));
                    w.request_animation_frame();
                }
            });
            for (from, to) in [
                (0, start.saturating_sub(1)),
                (start, end),
                ((end + 1).min(r.text.len()), r.text.len()),
            ] {
                if from == to {
                    continue;
                }
                let text = r.text[from..to].to_owned();
                let part = if from == start {
                    self.marked_json(text, r.range.start - start..r.range.end - start, mark, cx)
                } else {
                    self.read_only_text(text, cx)
                };
                code = code.child(part.flex_none());
            }
        } else {
            code = code.child(self.read_only_text(text, cx).flex_none());
        }
        let name = match detail {
            "response" => "Exact model response",
            "error" => "JSON error record",
            "stream" => "Stream events",
            _ => "Raw JSON value",
        };
        let focused = self.editor.key == "#reading";
        let entity = cx.weak_entity();
        self.fields.borrow_mut().push("#reading".into());
        panel = panel.child(
            code.id("raw-record")
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::Document)
                        .aria_label(name)
                        .when(focused && !self.panel.focus_announced.replace(true), |d| {
                            d.aria_active_descendant()
                        })
                        .when(focused && self.editor.tab_focused(), |d| {
                            d.shadow(vec![BoxShadow {
                                inset: false,
                                color: self.focus_color().into(),
                                offset: point(px(0.), px(0.)),
                                blur_radius: px(0.),
                                spread_radius: px(2.),
                            }])
                        })
                        .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                            let _ = entity.update(cx, |app, cx| {
                                if app.panel.overlay == Some(panels::Layer::Flow)
                                    && !app.get("ext_detail").is_empty()
                                    && !app.blocked
                                    && !app.panel.behind_dialog
                                {
                                    app.focus_field("#reading");
                                    app.focus.focus(window, cx);
                                    cx.notify();
                                }
                            });
                        })
                })
                .overflow_y_scroll()
                .track_scroll(&self.panel.detail_scroll),
        );
        if raw && selection.is_none() {
            panel = panel.child(row().justify_end().mt(px(8.)).flex_none().child(
                self.link_button(
                    if value.is_some() {
                        "Copy value"
                    } else if detail == "stream" {
                        "Copy events"
                    } else {
                        "Copy"
                    },
                    Copy(source),
                    cx,
                ),
            ));
        }
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(panel)
    }
    pub fn exchange_dialog(
        &self,
        key: &str,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let chat = self.data.chats.iter().find(|c| c.id == key);
        let turns = exchanges::inspector(chat.map_or(&[], |c| c.events.as_slice()));
        let small = width <= 600.;
        let full = self.panel.max_overlay;
        let title = row()
            .flex_wrap()
            .flex_1()
            .min_w_0()
            .gap(px(6.))
            .child(
                bold("Requests and responses")
                    .text_size(px(if small { 20. } else { 21. }))
                    .line_height(px(if small { 24. } else { 26. })),
            )
            .child(
                self.label(exchanges::totals(&turns))
                    .text_size(px(15.))
                    .line_height(px(18.)),
            );
        let heading = row()
            .flex_none()
            .gap(px(4.))
            .mb(px(if small { 20. } else { 24. }))
            .child(title)
            .child(
                self.hit(
                    if full {
                        "Restore size"
                    } else {
                        "Expand to full screen"
                    },
                    op(Expand),
                    cx,
                )
                .size(px(40.))
                .flex_none()
                .justify_center()
                .child(self.mark(Mark::Full(full), 20.)),
            )
            .child(
                self.hit("Close requests and responses", Close, cx)
                    .size(px(40.))
                    .flex_none()
                    .justify_center()
                    .child(self.mark(Mark::Close, 20.)),
            );
        let mode = self.get("ext_format");
        let mut modes = row()
            .id("exchange-mode")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Group).aria_label("Chat request display")
            })
            .flex_none()
            .gap(px(4.))
            .p(px(4.))
            .bg(self.side())
            .rounded(px(10.))
            .border_1()
            .border_color(self.line());
        for (name, w) in [("Flow", 61.), ("Formatted", 98.), ("Raw JSON", 98.)] {
            modes = modes.child(
                self.hit(name, Choose("ext_format".into(), name.into()), cx)
                    .when(!self.panel.behind_dialog, |d| {
                        d.aria_toggled(if name == mode {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                    })
                    .w(px(w))
                    .h(px(40.))
                    .justify_center()
                    .text_size(px(13.))
                    .text_color(self.muted())
                    .font_weight(FontWeight::SEMIBOLD)
                    .when(name == mode, |d| {
                        d.bg(self.surface()).text_color(self.ink()).shadow_sm()
                    })
                    .child(name),
            );
        }
        let q = self.get("ext_query");
        let streams = self
            .panel
            .stream_search
            .as_ref()
            .filter(|s| s.matches(key, q));
        let search = self.input(
            "ext_query",
            "Search requests and responses",
            "Search requests and responses",
            44.,
            cx,
        );
        let lines = self.yes("ext_lines");
        let check = (mode == "Raw JSON").then(|| {
            self.check("ext_lines", "Show line breaks", lines, cx)
                .h(px(36.))
                .flex_none()
                .mb(px(12.))
                .text_size(px(14.))
        });
        let scroll = self.panel.overlay_scroll.clone();
        let gutter = scroll.max_offset().y > px(0.);
        let mut rows = col()
            .flex_none()
            .gap(px(12.))
            .when(gutter, |d| d.pr(px(15.)));
        // Finish nested exchanges before their enclosing tool response. Advance
        // even past filtered siblings so a search cannot reparent a result.
        let mut stack = Vec::new();
        let mut count = 0;
        let mut last_archive = None;
        for (index, t) in turns.iter().enumerate() {
            let depth = if mode == "Flow" { t.depth } else { 0 };
            rows = finish_nested(rows, &mut stack, depth);
            let excerpt = t.excerpt(q).or_else(|| streams.and_then(|s| s.excerpt(t)));
            if !q.is_empty() && excerpt.is_none() {
                continue;
            }
            count += 1;
            let empty = t.archive_without_exchanges();
            if t.archived.is_some() || empty {
                if last_archive != Some(t.first) {
                    let raw_status = chat
                        .and_then(|c| c.events.get(t.first))
                        .and_then(|e| e.pointer("/historicalRun/status"))
                        .and_then(Value::as_str)
                        .unwrap_or("Status not recorded");
                    let status = match raw_status {
                        "complete" | "completed" => "Completed",
                        "saved" => "Saved request",
                        "failed" => "Failed",
                        "stopped" => "Stopped",
                        s => s,
                    };
                    let stamp = chat
                        .and_then(|c| c.events.get(t.first))
                        .and_then(|e| exchanges::instant(&e["historicalRun"]["finishedAt"]));
                    let label = run_heading(status, stamp);
                    let mut header = col().flex_none().child(
                        self.hit(
                            "Open imported run record",
                            op(Detail(t.first, "raw".into())),
                            cx,
                        )
                        .aria_label(format!("Open imported run record · {label}"))
                        .child(bold(label.clone()).text_size(px(14.)).line_height(px(17.))),
                    );
                    if let Some(message) = chat
                        .and_then(|c| c.error_at(t.first))
                        .filter(|s| !s.is_empty())
                    {
                        let reason = chat.and_then(|c| c.imported_reason(t.first));
                        header = header.child(
                            self.hit(
                                "Open imported error JSON",
                                op(Detail(t.first, "error".into())),
                                cx,
                            )
                            .aria_label(format!("Open imported error JSON · {label}"))
                            .w_full()
                            .mt(px(14.))
                            .flex_none()
                            .child(
                                col()
                                    .w_full()
                                    .min_w_0()
                                    .border_1()
                                    .rounded(px(8.))
                                    .border_color(rgb(if self.dark { 0x714446 } else { 0xeac8c8 }))
                                    .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }))
                                    .text_color(rgb(if self.dark { 0xff817d } else { 0xba2623 }))
                                    .px(px(14.))
                                    .py(px(12.))
                                    .text_size(px(13.))
                                    .line_height(px(20.8))
                                    .child(message.to_owned())
                                    .children(reason.map(|r| {
                                        div()
                                            .mt(px(3.87))
                                            .text_size(px(11.05))
                                            .line_height(px(17.68))
                                            .child(format!("Reason: {r}"))
                                    })),
                            ),
                        );
                    }
                    if empty {
                        header = header.child(
                            div()
                                .text_size(px(16.))
                                .line_height(px(19.))
                                .child("No exchanges were recorded."),
                        );
                    }
                    rows = rows.child(header);
                    last_archive = Some(t.first);
                }
                if empty {
                    count -= 1;
                    continue;
                }
            } else if (count == 1 || last_archive.take().is_some())
                && let Some(chat) = chat
            {
                let status = match run_report::status(chat, self.jobs.contains_key(&chat.id)) {
                    "Complete" => "Completed",
                    s => s,
                };
                rows = rows.child(bold(status).text_size(px(14.)).line_height(px(17.)));
                if self.report_ready(chat) {
                    rows = rows.child(self.report_actions(chat, true, cx));
                }
            }
            let flow = mode == "Flow";
            let label = format!(
                "{} · {}",
                t.archived.unwrap_or(index) + 1,
                if flow && t.model() && t.archived.is_none() {
                    "Model".to_owned()
                } else if flow {
                    t.title().trim_start_matches("Tool: ").to_owned()
                } else {
                    t.title()
                }
            );
            let mut summary = col()
                .when(!flow, |d| d.flex_1())
                .when(flow, |d| d.flex_none())
                .min_w_0()
                .child(
                    bold(label.clone())
                        .text_size(px(if flow { 16. } else { 13. }))
                        .line_height(px(18.)),
                );
            if let Some((text, range)) = excerpt {
                let mark = HighlightStyle {
                    color: Some(self.surface().into()),
                    background_color: Some(self.accent().into()),
                    ..Default::default()
                };
                summary = summary.child(
                    div()
                        .text_size(px(13.))
                        .line_height(px(16.))
                        .text_color(self.muted())
                        .mt(px(4.))
                        .child(StyledText::new(text).with_highlights([(range, mark)])),
                );
            }
            let (card, replies) = self.exchange_card(key, t, index, summary, cx);
            stack.push((depth, card, replies));
            if mode == "Flow"
                && q.is_empty()
                && let Some((stamp, ms)) = t.finish
            {
                rows = finish_nested(rows, &mut stack, 0).child(self.finish_timing(t, stamp, ms));
            }
        }
        rows = finish_nested(rows, &mut stack, 0);
        let mut query = row()
            .flex_wrap()
            .gap(px(12.))
            .mb(px(12.))
            .flex_none()
            .child(div().min_w(px(192.)).flex_1().child(search))
            .when(q.is_empty(), |d| d.pr(px(12.)));
        if !q.is_empty() {
            let status = match count {
                _ if streams.is_some_and(|s| s.pending) => "Searching…".into(),
                _ if streams.is_some_and(|s| s.failed) => {
                    "Some stream events could not be searched.".into()
                }
                0 => "No matches".into(),
                1 => "1 matching turn".into(),
                n => format!("{n} matching turns"),
            };
            query = query.child(
                self.label(status.clone())
                    .id("exchange-search-status")
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Status).aria_label(status)
                    }),
            );
        } else if turns.is_empty() {
            rows = rows.child("No exchanges were recorded.");
        }
        let content = col()
            .min_h_0()
            .relative()
            .when(full, |d| d.flex_1())
            .on_children_prepainted(move |_, window, _| {
                if gutter != (scroll.max_offset().y > px(0.)) {
                    window.request_animation_frame();
                }
            })
            .child(
                col()
                    .min_h_0()
                    .id("exchanges")
                    .track_scroll(&self.panel.overlay_scroll)
                    .overflow_y_scroll()
                    .child(rows),
            )
            .child(self.scrollbar(&self.panel.overlay_scroll, cx));
        let copy = row().flex_none().justify_end().mt(px(24.)).child(
            self.button("Copy run records", CopyRun(key.into()), cx)
                .w(px(if small { 134. } else { 142. }))
                .px(px(4.))
                .h(px(44.))
                .text_size(px(13.)),
        );
        let panel = col()
            .id("exchange-panel")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Dialog).aria_label("Requests and responses")
            })
            .overflow_y_scroll()
            .bg(self.surface())
            .p(px(if small { 21. } else { 29. }))
            .when(full, |d| d.size_full())
            .when(!full, |d| {
                d.w(px((width - 20.).min(800.)))
                    .max_h(px(height * 0.9))
                    .shadow(self.dialog_shadow())
                    .rounded(px(if small { 13. } else { 16. }))
            })
            .child(heading)
            .child(row().flex_none().mb(px(20.)).child(modes))
            .child(query)
            .children(check)
            .child(content)
            .child(copy)
            .when(!self.error.is_empty(), |d| d.child(self.problem()));
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(panel)
    }
}
