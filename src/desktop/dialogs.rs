// Native chat and file dialogs share the same focus order as the main editors.
use super::*;
use panels::{Layer, Operation::*, op};
use widgets::*;

impl Store {
    fn chat_area(&self, c: &Chat) -> bool {
        self.projects.iter().any(|p| p.id == c.project && p.code)
    }
    pub fn chat_destinations(&self, chat: &Chat) -> (String, Vec<(String, String)>) {
        let code = self.chat_area(chat);
        let mut general = String::new();
        let mut choices = vec![];
        let labels = self.project_labels();
        for p in self.projects.iter().filter(|p| p.code == code) {
            if p.legacy_section.is_empty() && p.name.eq_ignore_ascii_case("general") {
                general = p.id.clone();
            }
            choices.push((p.id.clone(), labels.label(p, false)));
        }
        if general.is_empty() {
            choices.push((String::new(), "General (new project)".into()));
        }
        let dest = if chat.project.is_empty() {
            general
        } else {
            chat.project.clone()
        };
        (dest, choices)
    }
}
impl Desktop {
    pub fn tools_project(&self) -> Option<&Project> {
        if self.data.chat().is_some() {
            self.data.project()
        } else {
            self.data
                .composer_project(&self.data.project, self.tab == Tab::Code)
                .ok()
                .flatten()
        }
    }
    pub fn move_from_dialog(&mut self, key: &str) -> Result<()> {
        let chat = self
            .data
            .chats
            .iter()
            .find(|c| c.id == key && c.agent.is_empty() && !c.archived)
            .ok_or("Chat unavailable.")?;
        let mut dest = self.get("destination").to_owned();
        if !self
            .data
            .chat_destinations(chat)
            .1
            .iter()
            .any(|(id, _)| *id == dest)
        {
            return Err("Select a project in this workspace.".into());
        }
        if !dest.is_empty() && chat.project == dest {
            return Ok(());
        }
        let new = dest.is_empty();
        if new {
            dest = id();
            self.data.projects.push(Project {
                id: dest.clone(),
                name: "General".into(),
                code: self.data.chat_area(chat),
                ..Default::default()
            });
        }
        let result = self.relocate(
            key,
            &navigation::Target {
                project: dest,
                anchor: None,
                after: true,
            },
        );
        if result.is_err() && new {
            self.data.projects.pop();
        }
        result
    }
    pub(super) fn popup(&self, label: &str, width: f32, height: f32, body: Div) -> Div {
        self.sized_popup(label, width, height, 460., 20., body)
    }
    pub(super) fn sized_popup(
        &self,
        label: &str,
        width: f32,
        height: f32,
        limit: f32,
        inset: f32,
        body: Div,
    ) -> Div {
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                col()
                    .id("small-dialog")
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Dialog).aria_label(label.to_owned())
                    })
                    .w(px((width - inset).min(limit)))
                    .max_h(px(height - if width <= 600. { 24. } else { 48. }))
                    .overflow_y_scroll()
                    .p(px(if width <= 600. { 21. } else { 29. }))
                    .bg(self.surface())
                    .rounded(px(if width <= 600. { 13. } else { 16. }))
                    .shadow(self.dialog_shadow())
                    .child(body.flex_none())
                    .when(!self.error.is_empty(), |d| d.child(self.problem())),
            )
    }
    pub(super) fn popup_title(
        &self,
        label: &str,
        small: bool,
        close: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Div {
        row()
            .flex_none()
            .gap(px(16.))
            .mb(px(if small { 20. } else { 24. }))
            .child(
                bold(label.to_owned())
                    .text_size(px(if small { 21. } else { 22. }))
                    .line_height(px(if small { 24. } else { 26. }))
                    .min_w_0()
                    .flex_1(),
            )
            .when_some(close, |d, label| {
                d.child(
                    self.hit(format!("Close {label}"), Close, cx)
                        .justify_center()
                        .size(px(40.))
                        .child(self.mark(Mark::Close, 20.)),
                )
            })
    }
    pub fn chat_actions(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let small = width <= 600.;
        let Some(chat) = self.data.chats.iter().find(|c| c.id == self.editing) else {
            return self.popup(
                "Chat unavailable",
                width,
                height,
                col().child(self.popup_title("Chat unavailable", small, Some("chat actions"), cx)),
            );
        };
        let title = self.popup_title("Chat actions", small, Some("chat actions"), cx);
        let (_, choices) = self.data.chat_destinations(chat);
        let field = self
            .combo(
                "destination",
                "Project",
                self.get("destination"),
                choices,
                cx,
            )
            .gap(px(8.))
            .line_height(px(16.));
        let button = |text: &str, action: Cmd, w: f32, cx: &mut Context<Self>| {
            self.button(text, action, cx)
                .h(px(44.))
                .px(px(4.))
                .w(px(if small { w - 8. } else { w }))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
        };
        let mut actions = row()
            .mt(px(24.))
            .gap(px(if small { 6. } else { 8. }))
            .flex_wrap()
            .justify_end()
            .child(button(
                "Archive chat",
                Archive(self.editing.clone()),
                112.,
                cx,
            ))
            .child(
                button("Delete chat", Remove, 106., cx).text_color(rgb(if self.dark {
                    0xff9292
                } else {
                    0xb42318
                })),
            )
            .child(space())
            .child(button("Cancel", Close, 77., cx));
        let submit = self
            .primary("Move", Save, cx)
            .h(px(44.))
            .w(px(if small { 60. } else { 68. }))
            .px(px(3.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD);
        let mut body = col().child(title).child(field);
        if width < 412. {
            body = body
                .child(actions)
                .child(row().justify_end().mt(px(6.)).child(submit));
        } else {
            actions = actions.child(submit);
            body = body.child(actions);
        }
        self.popup("Chat actions", width, height, body)
    }
    pub fn project_popup(
        &self,
        layer: Layer,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let small = width <= 600.;
        if layer == Layer::OpenPath {
            let mut buttons = row()
                .mt(px(24.))
                .justify_end()
                .flex_wrap()
                .gap(px(if small { 6. } else { 8. }));
            let mut body = col()
                .child(self.popup_title("Open file", small, None, cx))
                .child(
                    self.field("ext_name", "File path on the Koala computer", 44., cx)
                        .line_height(px(16.))
                        .gap(px(8.)),
                );
            for (text, cmd, w) in [
                ("Browse…", op(OpenFile), 91.),
                ("Cancel", Close, 77.),
                ("Open", op(Commit), 67.),
            ] {
                let b = if text == "Open" {
                    self.primary(text, cmd, cx)
                } else {
                    self.button(text, cmd, cx)
                };
                buttons = buttons.child(
                    b.w(px(if small { w - 8. } else { w }))
                        .px(px(4.))
                        .h(px(44.))
                        .text_size(px(13.)),
                );
            }
            body = body.child(buttons);
            return self.popup("Open file", width, height, body);
        }
        let mut body = col().child(self.popup_title(
            "Enabled project tools",
            small,
            Some("enabled project tools"),
            cx,
        ));
        if self.composer_options()[0] {
            body = body.child(
                div()
                    .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 }))
                    .text_size(px(14.))
                    .mb(px(14.))
                    .child(
                        "You disabled all tools in this chat. The model cannot use these tools.",
                    ),
            );
        }
        let project = self.tools_project();
        if let Some(p) = project.filter(|p| !p.tools.is_empty()) {
            let definitions = self.data.definitions();
            for key in &p.tools {
                let mut item = col().min_w_0().flex_1();
                if let Some((_, name, summary)) = definitions
                    .iter()
                    .find(|(id, _, _)| id == key && self.data.available(id))
                {
                    item = item.child(name.clone());
                    if !summary.is_empty() {
                        item = item.child(
                            self.label(summary.clone())
                                .mt(px(2.))
                                .line_height(px(18.85)),
                        )
                    }
                } else {
                    item = item.child(format!("{key} (unavailable)"));
                }
                body = body.child(
                    row()
                        .gap(px(8.))
                        .text_size(px(16.))
                        .line_height(px(18.))
                        .items_start()
                        .child(div().w(px(12.)).flex_none().child("•"))
                        .child(item),
                );
            }
        } else {
            body = body.child(
                div()
                    .text_size(px(14.))
                    .line_height(px(22.))
                    .child("No tools enabled in this project."),
            );
        }
        body = body.child(
            row().mt(px(14.)).child(
                self.link_button("Edit project tools", EditProjectTools, cx)
                    .px(px(2.))
                    .h(px(36.))
                    .underline(),
            ),
        );
        self.popup("Enabled project tools", width, height, body)
    }
}
impl Chat {
    pub fn in_history(&self, layer: Layer, owner: &str, archived: bool) -> bool {
        !owner.is_empty()
            && self.archived == archived
            && match layer {
                Layer::Records => self.agent.is_empty() && self.project == owner,
                Layer::Runs => self.agent == owner,
                _ => false,
            }
    }
}
impl Desktop {
    // Change only the matching records. Keep the composer and file buffers intact
    // until the workspace, including its new selection, has been saved.
    pub fn change_history(&mut self, indices: &[usize], archive: bool) -> Result<()> {
        if indices.is_empty() {
            return Err("Select at least one record.".into());
        }
        if indices
            .iter()
            .any(|&i| self.jobs.contains_key(&self.data.chats[i].id))
        {
            return Err("Stop active requests first.".into());
        }
        if !self.recovery.failure.is_empty() || self.profile.is_none() {
            return Err("Resolve the workspace save error first.".into());
        }
        let hiding = archive
            && indices
                .iter()
                .any(|&i| self.data.chats[i].id == self.data.current);
        if hiding
            && (self.path_dirty()
                || self.view == View::Files
                    && !self.file.is_empty()
                    && self.get("source") != self.original)
        {
            return Err("Save or discard the file changes first.".into());
        }
        let previous = self.data.current.clone();
        let project = self.data.project.clone();
        let mut next = None;
        let mut run = None;
        for &i in indices {
            self.data.chats[i].archived = archive;
        }
        if hiding {
            let c = self.data.chat().unwrap();
            if c.agent.is_empty() {
                let owner = c.project.clone();
                next = self
                    .data
                    .chats
                    .iter()
                    .position(|c| !c.archived && c.agent.is_empty() && c.project == owner);
                self.data.current = next
                    .map(|i| self.data.chats[i].id.clone())
                    .unwrap_or_default();
                self.data.project = owner;
            } else {
                run = Some(c.agent.clone());
                self.data.current.clear();
                self.data.project.clear();
            }
        }
        let unread = next.is_some_and(|i| self.data.chats[i].unread);
        if let Some(i) = next {
            self.data.chats[i].unread = false;
        }
        self.persist();
        if !self.recovery.failure.is_empty() {
            for &i in indices {
                self.data.chats[i].archived = !archive;
            }
            self.data.current = previous;
            self.data.project = project;
            if let Some(i) = next {
                self.data.chats[i].unread = unread;
            }
            return Err("Could not save the history change.".into());
        }
        if hiding {
            if let Some(agent) = run {
                self.panel.agent_page = agent;
                self.go(View::Agents);
                self.put("prompt", "");
            } else {
                self.go(View::Chat);
                self.panel.tools_scroll = ScrollHandle::new();
                if next.is_some() {
                    self.restore_selected_workspace(false);
                }
            }
        }
        Ok(())
    }
    pub fn history_dialog(
        &self,
        layer: Layer,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let key = &self.panel.key;
        let small = width <= 600.;
        let (owner, noun) = if layer == Layer::Runs {
            (
                self.data
                    .agents
                    .iter()
                    .find(|a| a.id == *key)
                    .map(|a| a.settings.name.as_str()),
                "runs",
            )
        } else {
            (
                self.data
                    .projects
                    .iter()
                    .find(|p| p.id == *key)
                    .map(|p| p.name.as_str()),
                "chats",
            )
        };
        let title = format!("{} · Manage {noun}", owner.unwrap_or("Unavailable"));
        let heading = self.popup_title(&title, small, Some("history"), cx);
        let archived = self.yes("ext_archived");
        let mut tabs = row()
            .gap(px(if small { 0. } else { 4. }))
            .border_b_1()
            .border_color(self.line())
            .mb(px(8.))
            .flex_none();
        for (text, is_archived, w) in [("Active", false, 75.), ("Archived", true, 92.)] {
            let active = archived == is_archived;
            tabs = tabs.child(
                self.hit(
                    text,
                    Choose("ext_archived".into(), is_archived.to_string()),
                    cx,
                )
                .rounded_none()
                .justify_center()
                .h(px(44.))
                .text_size(px(16.))
                .when(small, |d| d.flex_1())
                .when(!small, |d| d.w(px(w)))
                .text_color(self.muted())
                .when(active, |d| {
                    d.border_b_2()
                        .border_color(rgb(0x087fff))
                        .text_color(self.ink())
                        .font_weight(FontWeight::SEMIBOLD)
                })
                .child(text),
            );
        }
        let mut list = col()
            .id("history-list")
            .max_h(px(height * 0.48))
            .overflow_y_scroll()
            .py(px(4.))
            .flex_none();
        let mut empty = true;
        let mut selected = false;
        for c in self
            .ordered_entries(layer == Layer::Runs, key, archived)
            .into_iter()
            .filter(|c| owner.is_some() && (layer != Layer::Runs || !self.jobs.contains_key(&c.id)))
        {
            let field = format!("ext_record/{}", c.id);
            let checked = self.yes(&field);
            selected |= checked;
            let preview;
            let name = if layer == Layer::Runs {
                preview = self.run_preview(c);
                preview.as_str()
            } else if c.title.is_empty() {
                "New chat"
            } else {
                &c.title
            };
            list = list.child(
                self.hit(name, Toggle(field), cx)
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::CheckBox).aria_toggled(if checked {
                            Toggled::True
                        } else {
                            Toggled::False
                        })
                    })
                    .flex_none()
                    .rounded_none()
                    .px(px(4.))
                    .py(px(12.))
                    .gap(px(12.))
                    .when(!empty, |d| d.border_t_1().border_color(self.line()))
                    .child(self.check_mark(checked))
                    .child(
                        col()
                            .flex_1()
                            .min_w_0()
                            .gap(px(3.))
                            .child(
                                div()
                                    .text_size(px(13.))
                                    .line_height(px(16.))
                                    .font_weight(FontWeight::MEDIUM)
                                    .child(name.to_owned()),
                            )
                            .child(
                                self.label(c.date_label())
                                    .text_size(px(11.))
                                    .line_height(px(12.)),
                            ),
                    ),
            );
            empty = false;
        }
        if empty {
            let status = if archived { "archived" } else { "active" };
            list = list.child(format!("No {status} {noun}."));
        }
        let submit = if archived {
            "Restore selected"
        } else {
            "Archive selected"
        };
        let w = px(if small { 131. } else { 139. });
        let mut actions = row()
            .flex_none()
            .mt(px(24.))
            .justify_end()
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD);
        if selected {
            actions = actions.child(
                self.primary(submit, op(Commit), cx)
                    .h(px(44.))
                    .w(w)
                    .px(px(4.))
                    .text_size(px(13.)),
            );
        } else {
            actions = actions.child(
                row()
                    .h(px(44.))
                    .w(w)
                    .rounded(px(8.))
                    .bg(self.accent())
                    .text_color(self.bg())
                    .opacity(0.45)
                    .justify_center()
                    .child(submit),
            );
        }
        self.sized_popup(
            &title,
            width,
            height,
            512.,
            32.,
            col().child(heading).child(tabs).child(list).child(actions),
        )
    }
}
impl Desktop {
    pub fn retry_dialog(
        &self,
        width: f32,
        height: f32,
        title: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let small = width <= 600.;
        let body = col()
            .child(self.popup_title(title, small, Some("retry dialog"), cx))
            .child(
                self.field(
                    "ext_feedback",
                    "Instructions for this retry (optional)",
                    if small { 180. } else { 160. },
                    cx,
                )
                .line_height(px(16.))
                .gap(px(8.)),
            )
            .child(
                row()
                    .mt(px(27.))
                    .gap(px(if small { 6. } else { 8. }))
                    .justify_end()
                    .child(
                        self.button("Cancel", Close, cx)
                            .h(px(44.))
                            .w(px(if small { 69. } else { 77. }))
                            .px(px(4.))
                            .text_size(px(13.)),
                    )
                    .child(
                        self.primary("Retry", op(Commit), cx)
                            .h(px(44.))
                            .w(px(if small { 60. } else { 68. }))
                            .px(px(4.))
                            .text_size(px(13.)),
                    ),
            );
        self.popup(title, width, height, body)
    }
}
