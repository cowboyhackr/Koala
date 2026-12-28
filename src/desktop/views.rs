use super::*;
use panels::{Operation::*, *};
use widgets::*;

const THREAD_WIDTH: f32 = 700.;
const ACTION_ICON: f32 = 18.;
const ACTION_PADDING: f32 = 8.;

fn action_height(mobile: bool) -> f32 {
    if mobile { 40. } else { 32. }
}
#[cfg(all(target_os = "macos", not(test)))]
#[derive(PartialEq)]
struct SceneOwner {
    tab: Tab,
    view: View,
    chat: String,
    project: String,
    agent: String,
    page: String,
    folder: String,
    dark: bool,
    menu: bool,
    size: Size<Pixels>,
    scale: f32,
}
#[cfg(all(target_os = "macos", not(test)))]
#[derive(PartialEq)]
enum Plane {
    ContextParent,
    Sheet,
    Editor(Modal, String),
    Connections,
    Panel(Layer, String),
    Detail,
    Confirmation,
}

#[cfg(all(target_os = "macos", not(test)))]
#[derive(Default)]
pub(super) struct Backdrop {
    owner: Option<SceneOwner>,
    frames: Vec<(Plane, Option<std::sync::Arc<RenderImage>>)>,
    depth: usize,
    can_capture: bool,
    preparing: bool,
}

#[cfg(all(target_os = "macos", not(test)))]
impl Backdrop {
    fn begin(&mut self, w: &mut Window, owner: SceneOwner) {
        self.depth = 0;
        self.can_capture = self.owner.as_ref() == Some(&owner);
        if !self.can_capture {
            self.finish(w);
        }
        self.owner = Some(owner);
    }
    // A new owner (or an editor opened in the same event as its
    // parent) needs a complete frame behind the dialog. Never keep
    // deferring the controls if the window is continuously resizing.
    fn prepare(&mut self) -> bool {
        if !self.can_capture && self.depth == self.frames.len() && !self.preparing {
            self.preparing = true;
            return true;
        }
        self.preparing = false;
        false
    }
    fn finish(&mut self, w: &mut Window) {
        for (_, image) in self.frames.drain(self.depth..) {
            if let Some(old) = image {
                let _ = w.drop_image(old);
            }
        }
    }
    // The previous GPUI frame can supply the background only if all
    // of its dialogs still belong to this owner and precede the new one.
    fn layer(&mut self, w: &mut Window, plane: Plane) -> Option<Img> {
        if self.depth == self.frames.len() {
            let image = if self.can_capture {
                Self::capture(w)
            } else {
                None
            };
            self.frames.push((plane, image));
            self.can_capture = false;
        } else if self.frames[self.depth].0 != plane {
            self.frames[self.depth].0 = plane;
            self.depth += 1;
            self.finish(w);
            self.depth -= 1;
            self.can_capture = false;
        }
        let i = self.depth;
        self.depth += 1;
        self.frames[i].1.as_ref().map(|image| {
            img(image.clone())
                .absolute()
                .inset_0()
                .size_full()
                .object_fit(ObjectFit::Fill)
        })
    }
    fn capture(w: &Window) -> Option<std::sync::Arc<RenderImage>> {
        let frame = w.render_to_image().ok()?;
        let scale = w.scale_factor().max(1.);
        let width = (frame.width() as f32 / (scale * 2.)).ceil() as u32;
        let height = (frame.height() as f32 / (scale * 2.)).ceil() as u32;
        if width == 0 || height == 0 {
            return None;
        }
        let mut small = image::imageops::thumbnail(&frame, width, height);
        drop(frame);
        for pixel in small.pixels_mut() {
            pixel.0.swap(0, 2);
        }
        let blurred = image::imageops::fast_blur(&small, 1.5);
        Some(std::sync::Arc::new(RenderImage::new(vec![
            image::Frame::new(blurred),
        ])))
    }
}

pub(super) fn stamp(t: i64) -> String {
    crate::layout::timestamp(&json!(t.saturating_mul(1000)))
}
impl Chat {
    pub fn date_label(&self) -> String {
        if self.updated > 0 {
            let text = stamp(self.updated);
            if !text.is_empty() {
                return text;
            }
        }
        if self.legacy_run_date.is_empty() {
            "Date unavailable".into()
        } else {
            self.legacy_run_date.clone()
        }
    }
}
fn group() -> Div {
    row().flex_wrap().gap(px(8.))
}
fn tool_name(key: &str) -> &str {
    CATALOG.iter().find(|t| t.0 == key).map_or(key, |t| t.1)
}
impl Desktop {
    fn answer_block(&self, c: &Chat, m: &Message, namespace: &str, cx: &mut Context<Self>) -> Div {
        use answer_details::PAGE;
        let key = (c.id.clone(), m.event_range.unwrap_or_default());
        let start = self
            .panel
            .source_pages
            .get(&key)
            .copied()
            .unwrap_or_default();
        let (text, total) = c.answer_page(m, start..start + PAGE);
        let mut out = self.prose(&text, namespace, cx);
        if total > PAGE {
            let mut actions = group();
            if start > 0 {
                actions = actions.child(self.link_button(
                    "Previous changes",
                    SourceChanges(key.0.clone(), key.1, start.saturating_sub(PAGE)),
                    cx,
                ));
            }
            actions = actions.child(self.label(format!(
                "{}–{} of {}",
                start + 1,
                (start + PAGE).min(total),
                total
            )));
            if start + PAGE < total {
                actions = actions.child(self.link_button(
                    "Next changes",
                    SourceChanges(key.0, key.1, start + PAGE),
                    cx,
                ));
            }
            out = out.child(actions);
        }
        out
    }

    fn service_link(
        &self,
        label: &'static str,
        url: &'static str,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        self.hit(label, ServiceSettings(url), cx)
            .text_size(px(16.))
            .h(px(18.))
            .mt(px(-6.))
            .underline()
            .text_color(if self.dark {
                self.link()
            } else {
                rgb(0x0000ee)
            })
            .child(label)
    }
    fn connection_fields(&self, title: &'static str) -> Div {
        self.connection_group(title).gap(px(13.))
    }
    pub(super) fn connection_group(&self, title: &'static str) -> Div {
        let edge = if self.dark {
            self.control_line()
        } else {
            rgb(0x999999)
        };
        col()
            .relative()
            .gap(px(14.))
            .mt(px(12.))
            .border_1()
            .border_t_0()
            .border_color(edge)
            .px(px(13.))
            .pt(px(26.))
            .pb(px(11.))
            .child(
                row()
                    .absolute()
                    .top(px(-10.))
                    .left_0()
                    .right_0()
                    .h(px(20.))
                    .child(div().h(px(1.)).w(px(12.)).bg(edge))
                    .child(
                        bold(title)
                            .font_weight(FontWeight(550.))
                            .text_size(px(13.))
                            .px(px(3.)),
                    )
                    .child(div().h(px(1.)).flex_1().bg(edge)),
            )
    }
    fn execution_form(&self, narrow: bool, cx: &mut Context<Self>) -> Div {
        let repo = self.get("connection_type") == "Repository";
        let parents = self
            .data
            .connections
            .iter()
            .filter(|c| c.id != self.editing && c.folder_connection() && (!repo || !c.releases))
            .map(|p| (p.id.clone(), p.name.clone()))
            .collect();
        let access = self.connection_group("Access").child(self.combo(
            "exec_files",
            "Project Files connection",
            self.get("exec_files"),
            parents,
            cx,
        ));
        if repo {
            let mut checks = self.connection_group("Required checks");
            for (r, label) in self.required_options() {
                let k = r.key();
                checks = checks.child(self.check(&k, &label, self.yes(&k), cx));
            }
            checks = checks.child(self.field("passes", "Successful passes per check", 44., cx));
            let draft = self
                .connection_group("Draft release")
                .child(
                    col()
                        .gap(px(6.))
                        .child(bold("Publisher").text_size(px(13.)))
                        .child(
                            row()
                                .h(px(44.))
                                .px(px(13.))
                                .rounded(px(6.))
                                .border_1()
                                .border_color(self.control_line())
                                .bg(self.side())
                                .child("Codex"),
                        ),
                )
                .child(self.field("report", "Report path", 44., cx))
                .child(self.field("manifest", "Manifest path", 44., cx))
                .child(checks)
                .child(self.check(
                    "draft_pages",
                    "Allow HTML pages in release drafts",
                    self.yes("draft_pages"),
                    cx,
                ))
                .child(self.check(
                    "draft_files",
                    "Allow Project Files edits in release drafts",
                    self.yes("draft_files"),
                    cx,
                ));
            return col().gap(px(14.)).flex_none().child(access).child(draft);
        }
        let command_field = |k: &str, label: &str, h: f32, cx: &mut Context<Self>| {
            self.field(k, label, h, cx).gap(px(0.))
        };
        let mut cmds = self.connection_group("Commands");
        for i in 0..self.cmd_count() {
            cmds = cmds.child(
                col()
                    .gap(px(12.))
                    .mt(px(1.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.control_line())
                    .p(px(12.))
                    .pt(px(24.))
                    .child(command_field(&format!("cmd_id{i}"), "Command ID", 44., cx))
                    .child(command_field(
                        &format!("cmd_exe{i}"),
                        "Executable path",
                        44.,
                        cx,
                    ))
                    .child(command_field(
                        &format!("cmd_args{i}"),
                        "Arguments (one per line)",
                        if narrow { 103. } else { 93. },
                        cx,
                    ))
                    .child(command_field(
                        &format!("cmd_timeout{i}"),
                        "Timeout (seconds)",
                        44.,
                        cx,
                    ))
                    .child(command_field(
                        &format!("cmd_outputs{i}"),
                        "Output paths (one per line)",
                        if narrow { 77. } else { 71. },
                        cx,
                    ))
                    .child(group().child(self.button(
                        "Remove command",
                        Choose("edit_commands".into(), i.to_string()),
                        cx,
                    ))),
            );
        }
        if self.cmd_count() < 20 {
            cmds = cmds.child(group().child(self.button(
                "Add command",
                Choose("edit_commands".into(), "add".into()),
                cx,
            )));
        }
        col().gap(px(14.)).flex_none().child(access).child(cmds)
    }

    fn project_dot(&self, id: &str) -> Div {
        // Stable across project renames and queue reordering.
        let colors = if self.dark {
            [0x9db899, 0x94aedd, 0xd4af79, 0xc19dbd, 0x7dbbb5]
        } else {
            [0x50774c, 0x4d689a, 0x926525, 0x895984, 0x357975]
        };
        let color = if id.is_empty() {
            self.muted()
        } else {
            let index = id
                .bytes()
                .fold(0usize, |n, b| (n * 31 + b as usize) % colors.len());
            rgb(colors[index])
        };
        div().flex_none().size(px(7.)).rounded_full().bg(color)
    }

    pub(super) fn chat_project_options(&self) -> Vec<(String, Cmd)> {
        let query = self.get("chat_project_query").trim().to_lowercase();
        let labels = self.data.project_labels();
        let mut options = vec![("No project".to_owned(), NewUnscoped)];
        options.extend(
            self.data
                .projects
                .iter()
                .filter(|p| p.id != REFLECTION)
                .map(|p| (labels.label(p, true), New(p.id.clone()))),
        );
        options.retain(|(label, _)| label.to_lowercase().contains(&query));
        options.push(("Create project".into(), Open(Modal::Project, String::new())));
        options
    }

    fn chat_palette(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let mut items = col()
            .id("new-chat-options")
            .track_scroll(&self.panel.chat_choices)
            .overflow_y_scroll()
            .max_h(px((height * 0.7 - 90.).clamp(48., 324.)));
        let options = self.chat_project_options();
        let selected = self.panel.chat_choice.min(options.len() - 1);
        for (i, (label, cmd)) in options.into_iter().enumerate() {
            let mut line = row()
                .flex_none()
                .h(px(38.))
                .rounded(px(7.))
                .when(i == selected, |d| {
                    d.bg(if self.dark {
                        rgb(0x343434)
                    } else {
                        rgb(0xe3e3e4)
                    })
                });
            let mut button = self
                .hit(label.clone(), cmd.clone(), cx)
                .flex_1()
                .min_w_0()
                .h_full()
                .gap(px(10.))
                .px(px(11.))
                .text_size(px(14.))
                .aria_selected(i == selected);
            button = match &cmd {
                New(id) => button.child(
                    div()
                        .flex()
                        .w(px(16.))
                        .justify_center()
                        .child(self.project_dot(id)),
                ),
                NewUnscoped => button.child(self.mark(Mark::Document, 16.)),
                _ => button.child(self.mark(Mark::Plus, 16.)),
            };
            line = line
                .group("project")
                .child(button.child(div().flex_1().truncate().child(label.clone())));
            if let New(id) = &cmd {
                line = line.child(self.row_actions(true, id, &label, cx));
            }
            items = items.child(line);
        }
        row()
            .absolute()
            .inset_0()
            .occlude()
            .items_start()
            .justify_center()
            .pt(px(height * 0.16))
            .bg(rgba(0x00000065))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|app, _, _, cx| {
                    cx.stop_propagation();
                    app.dispatch(PickChatProject, cx)
                }),
            )
            .child(
                col()
                    .w(px((width - 32.).clamp(180., 470.)))
                    .rounded(px(14.))
                    .shadow_md()
                    .border_1()
                    .border_color(self.line())
                    .bg(if self.dark {
                        rgb(0x202020)
                    } else {
                        self.surface()
                    })
                    .occlude()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .child(
                        row()
                            .h(px(50.))
                            .px(px(17.))
                            .gap(px(10.))
                            .border_b_1()
                            .border_color(self.line())
                            .child(self.tinted_mark(Mark::Search, 17., self.muted()))
                            .child(
                                self.input(
                                    "chat_project_query",
                                    "Search projects",
                                    "New chat in…",
                                    32.,
                                    cx,
                                )
                                .flex_1()
                                .min_w_0(),
                            )
                            .child(self.label("Esc").text_size(px(12.))),
                    )
                    .child(col().p(px(6.)).child(items)),
            )
    }

    fn queue_header(&self, settled: bool, count: usize, cx: &mut Context<Self>) -> Stateful<Div> {
        let (title, open, cmd) = if settled {
            ("Settled", self.panel.settled_open, ToggleSettled)
        } else {
            ("Active", !self.panel.active_collapsed, ToggleActive)
        };
        self.hit(title, cmd, cx)
            .aria_expanded(open)
            .h(px(32.))
            .flex_none()
            .w_full()
            .rounded(px(6.))
            .px(px(8.))
            .gap(px(8.))
            .text_color(self.muted())
            .text_size(px(12.))
            .child(title)
            .child(space())
            .child(count.to_string())
            .child(self.tinted_mark(
                if open { Mark::Down } else { Mark::Forward },
                12.,
                self.muted(),
            ))
    }

    fn sidebar(&self, w: f32, cx: &mut Context<Self>) -> Div {
        let unread = self.data.chats.iter().filter(|c| c.in_activity()).count();
        let button_size = action_height(self.panel.mobile);
        let mut shelf = col().flex_none().max_h(relative(0.42));
        let mut nav = col()
            .w(px(w))
            .h_full()
            .flex_none()
            .pt(px(10.))
            .px(px(8.))
            .pb(px(if self.panel.mobile { 18. } else { 8. }))
            .border_r_1()
            .border_color(if self.dark {
                rgb(0x222222)
            } else {
                self.line()
            })
            .bg(self.side());
        let mut list = col()
            .id("nav-list")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Navigation)
                    .aria_label(if self.tab == Tab::Agents {
                        "Agents"
                    } else {
                        "Projects and chats"
                    })
            })
            .track_scroll(&self.panel.nav_scroll)
            .on_scroll(cx.listener(|app, _, _, cx| {
                if app.dismiss_row_menu(false) {
                    cx.notify()
                }
            }))
            .on_drag_move(cx.listener(|app, event: &DragMoveEvent<MoveRow>, _, cx| {
                let pos = event.event.position;
                if !event.bounds.contains(&pos) {
                    return;
                }
                let handle = &app.panel.nav_scroll;
                let offset = handle.offset();
                let dy = if pos.y - event.bounds.origin.y < px(30.) {
                    12.
                } else if event.bounds.bottom() - pos.y < px(30.) {
                    -12.
                } else {
                    return;
                };
                handle.set_offset(point(
                    offset.x,
                    px((logical(offset.y) + dy).clamp(-logical(handle.max_offset().y), 0.)),
                ));
                cx.notify();
            }))
            .overflow_y_scroll()
            .flex_1()
            .pt(px(4.))
            .gap(px(if self.tab == Tab::Agents { 4. } else { 0. }));
        let focus_key = format!("#area-tab/{:?}", self.tab);
        if self.tab == Tab::Agents {
            nav = nav.child(
                self.tab_button("Back to chats", Nav(Tab::Chats), focus_key, cx)
                    .h(px(button_size))
                    .child("‹  Back to chats"),
            );
            nav = nav
                .child(self.button("Evals", Go(View::Evals), cx).h(px(44.)))
                .child(self.button("Contexts", Go(View::Contexts), cx).h(px(44.)))
                .child(
                    if self.data.agents.is_empty() {
                        self.primary("＋  New agent", Open(Modal::Agent, String::new()), cx)
                    } else {
                        self.button("＋  New agent", Open(Modal::Agent, String::new()), cx)
                    }
                    .h(px(44.))
                    .text_size(px(13.)),
                );
            if self.data.agents.is_empty() {
                list = list.child(self.label("No agents").px(px(10.)).pt(px(6.)));
            }
            self.panel.in_nav_list.set(true);
            for a in &self.data.agents {
                let folded = self.data.ext.folded_agents.contains(&a.id);
                let selected = self.showing_agents() && self.panel.agent_page == a.id;
                list = list.child(
                    row()
                        .group("project")
                        .mt(px(1.))
                        .mx(px(1.))
                        .rounded(px(7.))
                        .when(selected, |d| {
                            d.bg(rgb(if self.dark { 0x353535 } else { 0xe7e8ea }))
                        })
                        .flex_none()
                        .child(
                            self.hit(
                                format!(
                                    "{} runs for {}",
                                    if folded { "Show" } else { "Hide" },
                                    a.settings.name
                                ),
                                op(FoldAgent(a.id.clone())),
                                cx,
                            )
                            .w(px(if self.panel.mobile { 40. } else { 28. }))
                            .flex_none()
                            .h(px(40.))
                            .aria_expanded(!folded)
                            .justify_center()
                            .child(if folded {
                                self.mark(Mark::Folded, 14.)
                            } else {
                                self.symbol("chevron", 14.)
                            }),
                        )
                        .child(
                            self.hit(a.settings.name.clone(), op(AgentPage(a.id.clone())), cx)
                                .tooltip(screens::tip(a.settings.name.clone()))
                                .flex_1()
                                .min_w_0()
                                .min_h(px(if self.panel.mobile { 44. } else { 38. }))
                                .pl(px(2.))
                                .pr(px(10.))
                                .relative()
                                .when(selected, |d| {
                                    d.aria_selected(true).child(
                                        div()
                                            .absolute()
                                            .top_0()
                                            .bottom_0()
                                            .left_0()
                                            .w(px(3.))
                                            .bg(rgb(0x339cff)),
                                    )
                                })
                                .gap(px(7.))
                                .py(px(7.))
                                .child(
                                    icon(if self.dark { "folder-light" } else { "folder" }, 16.)
                                        .flex_none(),
                                )
                                .child(
                                    bold(a.settings.name.clone())
                                        .min_w_0()
                                        .text_size(px(13.))
                                        .line_height(px(19.))
                                        .line_clamp(2),
                                ),
                        )
                        .child(self.row_actions(false, &a.id, &a.settings.name, cx)),
                );
                if folded {
                    continue;
                }
                list = list.child(self.nav_children(true, &a.id, &a.settings.name, cx));
            }
        } else {
            let button_size: f32 = if self.panel.mobile { 36. } else { 28. };
            let query = self.get("queue_search").trim().to_lowercase();
            let filtered = self
                .panel
                .queue_project
                .as_ref()
                .filter(|id| id.is_empty() || self.data.projects.iter().any(|p| p.id == **id));
            let ink = self.muted();
            let filtering = filtered.is_some() || self.panel.queue_filter_open;
            nav = nav.child(
                row()
                    .flex_none()
                    .mb(px(6.))
                    .gap(px(4.))
                    .child(
                        row()
                            .flex_1()
                            .min_w_0()
                            .h(px(button_size.max(32.)))
                            .rounded(px(8.))
                            .pl(px(10.))
                            .pr(px(2.))
                            .gap(px(7.))
                            .bg(rgb(if self.dark { 0x2c2c2c } else { 0xeaeaec }))
                            .child(self.tinted_mark(Mark::Search, 15., ink))
                            .child(
                                self.input("queue_search", "Search chats", "Search chats", 32., cx)
                                    .flex_1()
                                    .min_w_0(),
                            )
                            .when(!query.is_empty(), |d| {
                                d.child(
                                    self.hit("Clear search", ClearQueueSearch, cx)
                                        .size(px(20.))
                                        .justify_center()
                                        .child(self.tinted_mark(Mark::Close, 14., ink)),
                                )
                            })
                            .child(
                                self.hit("Filter projects", ToggleQueueFilter, cx)
                                    .size(px(button_size))
                                    .justify_center()
                                    .rounded(px(6.))
                                    .aria_expanded(self.panel.queue_filter_open)
                                    .when(filtering, |d| d.bg(self.control()))
                                    .tooltip(screens::tip("Filter projects".into()))
                                    .child(self.tinted_mark(
                                        Mark::Filter,
                                        16.,
                                        if filtering { self.ink() } else { ink },
                                    )),
                            ),
                    )
                    .child(
                        self.tab_button("New chat", PickChatProject, focus_key, cx)
                            .size(px(button_size.max(32.)))
                            .flex_none()
                            .justify_center()
                            .rounded(px(7.))
                            .tooltip(screens::tip("New chat".into()))
                            .child(self.mark(Mark::Compose, 18.)),
                    ),
            );
            self.panel.in_nav_list.set(true);
            let labels = self.data.project_labels();
            if self.panel.queue_filter_open {
                let mut picker = col()
                    .flex_none()
                    .p(px(5.))
                    .rounded(px(8.))
                    .bg(self.control());
                for (id, name) in [
                    (None, "All projects".to_string()),
                    (Some(String::new()), "No project".to_string()),
                ]
                .into_iter()
                .chain(
                    self.data
                        .projects
                        .iter()
                        .filter(|p| p.id != REFLECTION)
                        .map(|p| (Some(p.id.clone()), labels.label(p, true))),
                ) {
                    let current = filtered == id.as_ref();
                    picker = picker.child(
                        self.hit(name.clone(), FilterQueue(id), cx)
                            .h(px(32.))
                            .px(px(8.))
                            .gap(px(6.))
                            .text_size(px(13.))
                            .child(div().flex_1().truncate().child(name))
                            .when(current, |d| d.child(self.mark(Mark::Check, 14.))),
                    );
                }
                list = list.child(picker);
            }
            let (mut settled, mut active): (Vec<_>, Vec<_>) = self
                .data
                .chats
                .iter()
                .filter(|c| {
                    c.agent.is_empty()
                        && c.project != REFLECTION
                        && filtered.is_none_or(|id| *id == c.project)
                        && (query.is_empty()
                            || c.title.to_lowercase().contains(&query)
                            || self.data.projects.iter().any(|p| {
                                p.id == c.project && p.name.to_lowercase().contains(&query)
                            }))
                })
                .partition(|c| c.archived);
            list = list.child(self.queue_header(false, active.len(), cx));
            if !self.panel.active_collapsed {
                if active.is_empty() {
                    list = list.child(
                        self.label("No active chats")
                            .px(px(8.))
                            .py(px(6.))
                            .text_size(px(12.)),
                    );
                }
                active.sort_by_key(|c| std::cmp::Reverse(c.updated));
                for c in active {
                    list = list.child(self.chat_row(c, &c.title, cx));
                }
            }
            self.panel.in_nav_list.set(false);
            shelf = shelf.child(self.queue_header(true, settled.len(), cx));
            if self.panel.settled_open {
                let mut items = col()
                    .id("settled-chats")
                    .track_scroll(&self.panel.settled_scroll)
                    .overflow_y_scroll()
                    .min_h_0();
                if settled.is_empty() {
                    items = items.child(
                        self.label("No settled chats")
                            .px(px(8.))
                            .py(px(6.))
                            .text_size(px(12.)),
                    );
                }
                settled.sort_by_key(|c| std::cmp::Reverse(c.updated));
                for c in settled {
                    items = items.child(self.chat_row(c, &c.title, cx));
                }
                shelf = shelf.child(items);
            }
        }
        self.panel.in_nav_list.set(false);
        nav.child(list).child(shelf).child(
            row()
                .mt(px(8.))
                .gap(px(4.))
                .flex_none()
                .child(
                    self.hit("Settings", Go(View::Settings), cx)
                        .tooltip(screens::tip("Settings".into()))
                        .size(px(button_size))
                        .justify_center()
                        .child(icon(
                            if self.dark {
                                "settings-light"
                            } else {
                                "settings"
                            },
                            ACTION_ICON,
                        )),
                )
                .child(
                    self.hit(
                        if unread == 0 {
                            "Activity".to_string()
                        } else {
                            format!("Activity, {unread} unread chats")
                        },
                        Go(View::Activity),
                        cx,
                    )
                    .relative()
                    .when(unread > 0, |d| {
                        d.child(
                            row()
                                .absolute()
                                .top(px(1.))
                                .right_0()
                                .size(px(14.))
                                .rounded_full()
                                .border_2()
                                .border_color(self.surface())
                                .bg(self.ink())
                                .text_color(self.surface())
                                .justify_center()
                                .text_size(px(11.))
                                .child("+"),
                        )
                    })
                    .tooltip(screens::tip("Activity".into()))
                    .size(px(button_size))
                    .justify_center()
                    .child(icon(
                        if self.dark { "bell-light" } else { "bell" },
                        ACTION_ICON,
                    )),
                ),
        )
    }
    pub(super) fn nav_entries(&self, runs: bool, owner: &str) -> Vec<&Chat> {
        self.ordered_entries(runs, owner, false)
    }
    pub(super) fn ordered_entries(&self, runs: bool, owner: &str, archived: bool) -> Vec<&Chat> {
        let mut rows = self
            .data
            .chats
            .iter()
            .filter(|c| {
                c.archived == archived
                    && if runs {
                        !owner.is_empty() && c.agent == owner
                    } else {
                        c.agent.is_empty() && c.project == owner
                    }
            })
            .collect::<Vec<_>>();
        if runs {
            rows.sort_by_key(|c| std::cmp::Reverse(c.updated));
        }
        rows
    }
    fn nav_children(&self, runs: bool, owner: &str, name: &str, cx: &mut Context<Self>) -> Div {
        let key = (runs, owner.to_string());
        let limit = self.panel.nav_limits.get(&key).copied().unwrap_or(5);
        let entries = self.nav_entries(runs, owner);
        let mut list = col()
            .ml(px(20.))
            .pl(px(5.))
            .gap(px(if runs { 0. } else { 2. }))
            .mt(px(2.))
            .mr(px(1.))
            .mb(px(9.))
            .flex_none()
            .border_l_1()
            .border_color(self.line());
        if entries.is_empty() && runs {
            list = list.child(
                self.label("No active runs")
                    .text_size(px(12.))
                    .mx(px(10.))
                    .my(px(6.)),
            );
        }
        for c in entries.iter().take(limit) {
            if runs {
                list = list.child(self.chat_row(c, &self.run_preview(c), cx));
            } else {
                list = list.child(self.chat_row(c, &c.title, cx));
            }
        }
        if entries.len() > limit {
            let label = if runs {
                format!("Show more runs for {name}")
            } else {
                format!("Show more chats in {name}")
            };
            list = list.child(
                self.hit(label, op(MoreEntries(runs, key.1)), cx)
                    .min_h(px(if self.panel.mobile { 44. } else { 36. }))
                    .px(px(10.))
                    .text_color(self.muted())
                    .text_size(px(13.))
                    .child("Show more"),
            );
        }
        list
    }
    fn chat_row(&self, c: &Chat, name: &str, cx: &mut Context<Self>) -> Div {
        let r = if c.agent.is_empty() && !c.archived {
            self.drop_row(row(), &c.project, Some(c.id.clone()), cx)
        } else {
            row()
        };
        #[cfg(all(test, feature = "snapshots"))]
        let r = {
            let rows = self.panel.chat_bounds.clone();
            let key = c.id.clone();
            r.on_children_prepainted(move |bounds, _, _| {
                if let Some(item) = bounds.iter().find(|b| b.size.height > gpui::px(10.)) {
                    rows.borrow_mut().insert(key.clone(), *item);
                }
            })
        };
        let active = self.data.current == c.id
            && matches!(
                self.view,
                View::Chat | View::Files | View::Page | View::Workspace
            );
        let run = !c.agent.is_empty();
        let date = c.date_label();
        let overlay = !self.panel.show_actions() && !self.menu;
        let busy = self.jobs.contains_key(&c.id);
        let show_actions = !overlay
            || self.keyboard_action.borrow().as_ref().is_some_and(
                |cmd| matches!(cmd,Open(Modal::Chat,id)|Archive(id)|Select(id) if id==&c.id),
            );
        let elapsed = crate::store::now().saturating_sub(c.updated);
        let age = match elapsed {
            _ if c.updated <= 0 => String::new(),
            ..60 => "now".to_string(),
            60..3600 => format!("{}m", elapsed / 60),
            3600..86400 => format!("{}h", elapsed / 3600),
            _ => format!("{}d", elapsed / 86400),
        };
        let project = self.data.projects.iter().find(|p| p.id == c.project);
        let project_name = project.map_or("No project", |p| p.name.as_str());
        let status = if busy {
            "Working"
        } else if !c.error.is_empty() {
            "Failed"
        } else if !c.draft.is_empty() {
            "Draft"
        } else if c.unread {
            "Done"
        } else {
            ""
        };
        let ink = if self.dark {
            rgb(0xb4b4b4)
        } else {
            self.muted()
        };
        let selected = if self.dark {
            rgb(0x303030)
        } else {
            rgb(0xe7e8ea)
        };
        let hovered = if self.dark {
            rgb(0x2c2c2c)
        } else {
            self.hover()
        };
        let action_size = if self.panel.mobile { 36. } else { 26. };
        let lines = col()
            .gap(px(3.))
            .flex_1()
            .min_w_0()
            .when(!run, |d| {
                d.child(
                    row()
                        .h(px(17.))
                        .text_color(ink)
                        .text_size(px(12.))
                        .gap(px(6.))
                        .child(self.project_dot(project.map_or("", |p| p.id.as_str())))
                        .child(div().flex_1().truncate().child(project_name.to_owned()))
                        .when(!show_actions, |d| {
                            d.child(
                                div()
                                    .min_w(px(52.))
                                    .text_right()
                                    .group_hover("chat", |s| s.invisible())
                                    .flex()
                                    .justify_end()
                                    .when(!c.archived && status == "Done", |d| {
                                        d.child(self.tinted_mark(Mark::Check, 15., ink))
                                    })
                                    .when(c.archived || status != "Done", |d| {
                                        d.child(if c.archived {
                                            "Reopen".to_owned()
                                        } else if status.is_empty() {
                                            age.clone()
                                        } else {
                                            status.to_owned()
                                        })
                                    }),
                            )
                        }),
                )
            })
            .child(
                div()
                    .truncate()
                    .line_height(px(19.))
                    .text_size(px(14.))
                    .when(active, |d| d.font_weight(FontWeight::MEDIUM))
                    .child(name.to_owned()),
            );
        let title = if c.archived {
            format!("Unsettle {name}")
        } else {
            name.to_string()
        };
        r.group("chat")
            .w_full()
            .mb(px(2.))
            .relative()
            .flex_none()
            .rounded(px(6.))
            .when(!active, |d| d.hover(|s| s.bg(hovered)))
            .when(active, |d| d.bg(selected))
            .child(
                self.hit(title.clone(), Select(c.id.clone()), cx)
                    .aria_description(format!("{project_name} · {date} {status}"))
                    .tooltip(screens::tip(format!("{project_name} · {title} · {date}")))
                    .when(active && !self.panel.behind_dialog, |d| {
                        d.aria_selected(true)
                    })
                    .when(!run && !c.archived, |d| {
                        d.on_drag(
                            MoveRow {
                                project: false,
                                id: c.id.clone(),
                                title: c.title.clone(),
                            },
                            |info, _, _, cx| cx.new(|_| info.clone()),
                        )
                    })
                    .flex_1()
                    .min_w_0()
                    .rounded(px(6.))
                    .px(px(10.))
                    .py(px(9.))
                    .hover(|s| s.bg(if active { selected } else { hovered }))
                    .child(lines),
            )
            .child(
                row()
                    .flex_none()
                    .when(overlay, |d| {
                        d.absolute()
                            .top(px(4.))
                            .right(px(4.))
                            .rounded(px(6.))
                            .bg(if active { selected } else { hovered })
                    })
                    .when(!show_actions, |d| {
                        d.invisible().group_hover("chat", |s| s.visible())
                    })
                    .when(c.archived, |d| {
                        d.child(
                            self.tab_button(
                                "Unsettle",
                                Select(c.id.clone()),
                                format!("#unsettle/{}", c.id),
                                cx,
                            )
                            .aria_label(format!("Unsettle {name}"))
                            .tooltip(screens::tip("Unsettle".into()))
                            .size(px(action_size))
                            .justify_center()
                            .child(self.tinted_mark(
                                Mark::Undo,
                                16.,
                                ink,
                            )),
                        )
                    })
                    .when(!c.archived && !run && !busy, |d| {
                        d.child(
                            self.hit("Settle", Archive(c.id.clone()), cx)
                                .aria_label(format!("Settle {name}"))
                                .tooltip(screens::tip("Settle".into()))
                                .size(px(action_size))
                                .justify_center()
                                .child(
                                    row()
                                        .size(px(15.))
                                        .rounded_full()
                                        .border_1()
                                        .border_color(ink)
                                        .justify_center()
                                        .child(self.tinted_mark(Mark::Check, 12., ink)),
                                ),
                        )
                    })
                    .when(!c.archived, |d| {
                        d.child(
                            self.hit("Chat actions", Open(Modal::Chat, c.id.clone()), cx)
                                .aria_label(format!("Chat actions: {name}"))
                                .tooltip(screens::tip("Chat actions".into()))
                                .size(px(action_size))
                                .justify_center()
                                .child("···"),
                        )
                    }),
            )
    }
    fn header(&self, width: f32, mobile: bool, cx: &mut Context<Self>) -> Div {
        let inset = if mobile { 12. } else { 18. };
        let small = width - 2. * inset <= 460.;
        let current = self.data.chat();
        let project = self.data.project();
        let reflection = self.data.reflection.as_ref().filter(|_| {
            self.data.project == REFLECTION
                && matches!(
                    self.view,
                    View::Chat | View::Workspace | View::Page | View::Files
                )
        });
        let mut left = row()
            .gap(px(if mobile { 6. } else { 9. }))
            .min_w_0()
            .flex_1();
        if mobile && self.data.reflection.is_none() {
            left = left.child(
                self.tab_button("Open navigation", Menu, "#open-navigation".into(), cx)
                    .when(!self.panel.behind_dialog, |d| d.aria_expanded(self.menu))
                    .size(px(40.))
                    .justify_center()
                    .child(icon(if self.dark { "menu-light" } else { "menu" }, 20.)),
            );
        }
        if !matches!(
            self.view,
            View::Chat | View::Files | View::Workspace | View::Page | View::Activity
        ) || self.showing_agents()
            || (matches!(self.view, View::Chat | View::Workspace | View::Page)
                && current.is_some_and(|c| !c.agent.is_empty()))
        {
            left = left.child(
                self.hit("Back", Close, cx)
                    .aria_label(format!("Back to {}", self.back_label()))
                    .min_w_0()
                    .max_w_full()
                    .gap(px(7.))
                    .h(px(40.))
                    .text_size(px(13.))
                    .child(self.mark(Mark::HeaderBack, 15.))
                    .child(
                        div()
                            .min_w_0()
                            .truncate()
                            .child(self.back_label().to_owned()),
                    ),
            );
        } else if let Some(path) = reflection {
            let path = path.to_string_lossy().to_string();
            let label = if cfg!(target_os = "macos") {
                format!("Open Koala code folder: {path}")
            } else {
                format!("Show source folder: {path}")
            };
            let link = self
                .hit(label, op(ShowSourceFolder), cx)
                .min_w_0()
                .text_size(px(12.))
                .line_height(px(16.))
                .text_color(self.muted())
                .child(div().min_w_0().child(path));
            let close = self
                .button("Close Reflection", op(CloseReflection), cx)
                .h(px(44.))
                .px(px(16.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD);
            let title = div()
                .text_size(px(if small { 13. } else { 14. }))
                .line_height(px(17.))
                .child("Reflection");
            if small {
                left = left.child(
                    col()
                        .min_w_0()
                        .flex_1()
                        .gap(px(2.))
                        .child(title)
                        .child(link)
                        .child(close.w_full().mt(px(5.))),
                );
            } else {
                left = left
                    .child(title.flex_none())
                    .child(link)
                    .child(space())
                    .child(close);
            }
        } else {
            let title = col().overflow_hidden().child(
                div()
                    .text_size(px(if mobile { 13. } else { 14. }))
                    .line_height(px(if mobile { 16. } else { 17. }))
                    .truncate()
                    .child(current.map(|c| c.title.clone()).unwrap_or_else(|| {
                        if self.tab == Tab::Code {
                            "New code chat".into()
                        } else {
                            "New chat".into()
                        }
                    })),
            );
            let mut head = row().min_w_0().gap(px(7.));
            if let Some(p) = project {
                let label = self.data.project_labels().label(p, true);
                head = head.child(
                    self.hit(p.name.clone(), Open(Modal::Project, p.id.clone()), cx)
                        .aria_label(format!("Project settings: {label}"))
                        .tooltip(screens::tip(label))
                        .text_size(px(13.))
                        .text_color(self.muted())
                        .line_height(px(16.))
                        .when(small, |d| d.py(px(2.)))
                        .max_w(px((width * 0.23).min(190.)))
                        .child(div().truncate().child(p.name.clone())),
                );
                head = head.child(self.label("/").text_size(px(13.)));
            }
            left = if let Some(c) = current {
                left.child(
                    head.flex_1().child(
                        self.hit("Rename chat", RenameChat(c.id.clone()), cx)
                            .tooltip(screens::tip(format!("{} — {}", c.date_label(), c.title)))
                            .min_w_0()
                            .flex_1()
                            .child(title),
                    ),
                )
            } else {
                left.child(head.flex_1().child(title))
            };
        }
        let help = self.workspace_assistance().is_some();
        let workspace_label = if help {
            "Workspace · Action needed"
        } else {
            "Workspace"
        };
        let workspace = self
            .hit(workspace_label, ToggleWorkspace, cx)
            .when(!self.panel.behind_dialog, |d| {
                d.aria_expanded(matches!(
                    self.view,
                    View::Workspace | View::Page | View::Files
                ))
            })
            .size(px(action_height(mobile)))
            .justify_center()
            .tooltip(screens::tip(workspace_label.into()))
            .when(help, |d| d.bg(self.hover()))
            .child(self.symbol("menu", ACTION_ICON));
        let workspace = row()
            .gap(px(12.))
            .when(
                self.view == View::Chat
                    && current
                        .is_some_and(|c| !c.agent.is_empty() && self.jobs.contains_key(&c.id)),
                |d| {
                    d.child(
                        self.hit("Stop run", Stop, cx)
                            .size(px(if small { 28. } else { 32. }))
                            .justify_center()
                            .rounded(px(8.))
                            .bg(self.ink())
                            .child(div().size(px(12.)).rounded(px(2.)).bg(self.bg())),
                    )
                },
            )
            .child(workspace);
        let details = row().when(
            matches!(self.view, View::Chat | View::Activity)
                || (matches!(self.view, View::Files | View::Workspace | View::Page)
                    && !self.showing_agents()),
            |d| {
                let open = self.panel.inspector_open;
                let label = if open {
                    "Hide inspector"
                } else {
                    "Show inspector"
                };
                let color = if open { self.ink() } else { self.muted() };
                d.child(
                    self.tab_button(label, ToggleInspector, "#inspector".into(), cx)
                        .tooltip(screens::tip(label.into()))
                        .aria_expanded(open)
                        .size(px(action_height(mobile)))
                        .justify_center()
                        .when(open, |d| d.bg(self.hover()))
                        .child(self.tinted_mark(Mark::Details, ACTION_ICON, color)),
                )
            },
        );
        let top = row().gap(px(6.)).child(left);
        let show_workspace = matches!(
            self.view,
            View::Chat
                | View::Files
                | View::Page
                | View::Workspace
                | View::Agents
                | View::Contexts
                | View::Evals
                | View::Activity
        );
        col()
            .bg(self.bg())
            .justify_center()
            .flex_none()
            .min_h(px(if mobile { 52. } else { 50. }))
            .px(px(inset))
            .child(
                top.when(show_workspace, |d| d.child(workspace))
                    .child(details),
            )
    }

    fn provider_bar(&self, cx: &mut Context<Self>) -> Div {
        let open = self.panel.provider_menu;
        let providers = self.model_providers();
        let selected = &self.data.model_connection;
        let name = providers
            .iter()
            .find(|(id, _)| id == selected)
            .map_or("Unavailable", |(_, name)| name.as_str());
        let label = if self.server_check {
            "Connecting…"
        } else {
            name
        };
        let status = self.health.label(&self.data);
        let ink = if self.dark { rgb(0xe3e4e5) } else { self.ink() };
        let bar = row()
            .relative()
            .flex_none()
            .h(px(36.))
            .mb(px(3.))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                self.tab_button(
                    "Model connection",
                    ToggleProviderMenu,
                    "#composer/provider".into(),
                    cx,
                )
                .aria_label(format!("Model connection, {label}, {status}"))
                .tooltip(screens::tip(status))
                .aria_expanded(open)
                .h(px(28.))
                .max_w_full()
                .px(px(8.))
                .gap(px(6.))
                .rounded_full()
                .text_size(px(13.))
                .text_color(ink)
                .when(open, |d| d.bg(self.hover()))
                .child(self.tinted_mark(Mark::Laptop, 16., ink))
                .child(div().min_w_0().truncate().child(label.to_owned()))
                .child(self.tinted_mark(Mark::Down, 14., ink)),
            );
        if !open {
            return bar;
        }
        let query = self.get("provider_search").trim().to_lowercase();
        let mut rows = col()
            .id("provider-options")
            .max_h(px(146.))
            .overflow_y_scroll();
        let mut any = false;
        for (id, name) in providers {
            if !name.to_lowercase().contains(&query) {
                continue;
            }
            any = true;
            let current = &id == selected;
            let disabled = self.model_selector_disabled("provider");
            rows = rows.child(
                self.hit(name.clone(), Choose("provider".into(), id), cx)
                    .h(px(30.))
                    .flex_none()
                    .px(px(8.))
                    .gap(px(6.))
                    .text_size(px(13.))
                    .rounded(px(9.))
                    .when(current, |d| {
                        d.bg(if self.dark {
                            rgb(0x363738)
                        } else {
                            self.hover()
                        })
                    })
                    .when(disabled, |d| d.opacity(0.6))
                    .child(self.tinted_mark(Mark::Laptop, 16., ink))
                    .child(div().min_w_0().flex_1().truncate().child(name))
                    .when(current, |d| {
                        d.child(self.tinted_mark(Mark::Check, 14., ink))
                    }),
            );
        }
        if !any {
            rows = rows.child(
                self.label("No matching connections")
                    .px(px(8.))
                    .py(px(6.))
                    .text_size(px(12.)),
            );
        }
        bar.child(
            col()
                .absolute()
                .bottom_full()
                .left(px(6.))
                .w(px(260.))
                .max_w_full()
                .occlude()
                .p(px(6.))
                .rounded(px(15.))
                .bg(if self.dark {
                    rgb(0x272829)
                } else {
                    self.surface()
                })
                .border_1()
                .border_color(self.line())
                .shadow_md()
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .child(
                    row()
                        .gap(px(6.))
                        .px(px(8.))
                        .mb(px(4.))
                        .border_b_1()
                        .border_color(self.line())
                        .child(self.tinted_mark(Mark::Search, 14., self.muted()))
                        .child(
                            self.input(
                                "provider_search",
                                "Find a model connection",
                                "Search connections",
                                32.,
                                cx,
                            )
                            .flex_1()
                            .min_w_0(),
                        ),
                )
                .child(rows)
                .child(
                    self.hit("Manage connections", Go(View::Model), cx)
                        .h(px(31.))
                        .mt(px(4.))
                        .px(px(8.))
                        .gap(px(6.))
                        .text_size(px(13.))
                        .child(self.symbol("settings", 16.))
                        .child("Manage connections"),
                ),
        )
    }
    fn tool_history_row(
        &self,
        id: &str,
        name: &str,
        stacked: bool,
        divider: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        let row = col()
            .max_w_full()
            .flex_none()
            .py(px(if stacked { 2. } else { 10. }))
            .when(!stacked, |d| d.w_full())
            .when(!stacked && divider, |d| {
                d.border_t_1().border_color(self.line())
            })
            .child(
                self.hit(format!("Edit tool: {name}"), op(UsedTool(id.into())), cx)
                    .when(!stacked, |d| d.w_full())
                    .max_w_full()
                    .flex_none()
                    .child(
                        div()
                            .text_size(px(13.))
                            .line_height(px(16.))
                            .min_w_0()
                            .child(name.to_owned()),
                    ),
            );
        if self
            .panel
            .missing_tool
            .as_ref()
            .is_some_and(|(chat, key)| chat == &self.data.current && key == id)
        {
            row.child(
                div()
                    .text_size(px(13.))
                    .id("unavailable-tool-alert")
                    .role(Role::Alert)
                    .aria_label("This tool is no longer available.")
                    .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 }))
                    .child("This tool is no longer available."),
            )
        } else {
            row
        }
    }
    fn path_marker(
        &self,
        list: Div,
        item: Div,
        s: &str,
        index: changes::FileRef,
        stacked: bool,
        cx: &mut Context<Self>,
    ) -> Div {
        if let Some(c) = self.data.chat() {
            let edits = self.file_markers(c, index);
            if let Some(latest) = edits.last() {
                let added = edits.iter().any(|v| v.created);
                let anchors = self.panel.file_preview.bounds.clone();
                let expanded = self
                    .panel
                    .file_preview
                    .open
                    .as_ref()
                    .is_some_and(|(owner, item)| owner == &c.id && *item == index);
                let (background, label) = match (added, self.dark) {
                    (true, false) => (0xecf8ef, 0x176734),
                    (false, false) => (0xfbf4e3, 0x755209),
                    (true, true) => (0x203427, 0x88db9e),
                    (false, true) => (0x383021, 0xeac67d),
                };
                let hint = if added {
                    "Added in this run"
                } else {
                    "Modified in this run"
                };
                let status = self
                    .hit(format!("View changes: {s}"), op(FileChanges(index)), cx)
                    .when(!self.panel.behind_dialog, |d| {
                        d.aria_expanded(expanded).aria_description(hint)
                    })
                    .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(hint.into())).into())
                    .px(px(5.))
                    .py(px(1.))
                    .rounded(px(4.))
                    .font_family("Menlo")
                    .line_height(px(14.))
                    .bg(rgb(background))
                    .text_size(px(11.))
                    .font_weight(FontWeight::BOLD)
                    .text_color(rgb(label))
                    .child(if added { "A" } else { "M" });
                let info = row().mt(px(5.)).gap(px(7.)).child(status).child(
                    self.label(stamp(latest.time))
                        .text_size(px(11.))
                        .line_height(px(14.)),
                );
                return list.child(
                    item.child(info)
                        .on_children_prepainted(move |children, _, _| {
                            if let (Some(first), Some(last)) = (children.first(), children.last()) {
                                // Use the entire row, including its vertical padding.
                                let mut rect = first.union(last);
                                let inset = px(if stacked { 2. } else { 10. });
                                rect.origin.y -= inset;
                                rect.size.height += inset * 2.;
                                anchors.borrow_mut().insert(index, rect);
                            }
                        })
                        .id(SharedString::from(format!("changed-file/{index}")))
                        .on_hover(
                            cx.listener(move |d, on: &bool, _, cx| d.hover_changes(index, *on, cx)),
                        ),
                );
            }
        }
        list.child(item)
    }
    fn tools_panel(&self, stacked: bool, cx: &mut Context<Self>) -> Div {
        let run = self.data.chat().is_some_and(|c| !c.agent.is_empty());
        let mut panel = col()
            .id("used-tools")
            .bg(self.surface())
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Complementary).aria_label("Tools used")
            })
            .track_scroll(&self.panel.tools_scroll)
            .px(px(if stacked { 14. } else { 16. }))
            .when(stacked, |d| d.pr(px(29.)))
            .py(px(if stacked { 10. } else { 16. }))
            .border_1()
            .border_color(self.line())
            .rounded(px(12.))
            .overflow_y_scroll();
        let events = self
            .data
            .chat()
            .map(|c| c.events.as_slice())
            .unwrap_or_default();
        for (title, key) in [
            ("Tools used", "tool"),
            ("Connections used", "connection"),
            ("File paths", "path"),
        ] {
            let mut seen = std::collections::HashSet::new();
            let mut list = if stacked {
                row()
                    .flex_wrap()
                    .items_start()
                    .flex_none()
                    .gap_x(px(16.))
                    .gap_y(px(4.))
            } else {
                col().flex_none()
            };
            if key == "tool"
                && let Some(c) = self.data.chat()
            {
                for (id, label) in &c.historical_tools {
                    let native = self.data.tool_key(id);
                    if seen.insert(("", "", native.to_owned())) {
                        list = list.child(self.tool_history_row(
                            native,
                            label,
                            stacked,
                            seen.len() > 1,
                            cx,
                        ));
                    }
                }
            }
            for (index, v) in events.iter().enumerate() {
                let a = &v["action"];
                let generated = if key == "path" && a.get("path").is_none() {
                    crate::fabrication::generated_path(v)
                        .map(|(_, p)| p.to_string_lossy().into_owned())
                } else {
                    None
                };
                let Some(s) = a[key].as_str().or(generated.as_deref()).or_else(|| {
                    if key == "connection" {
                        a["account"].as_str()
                    } else {
                        None
                    }
                }) else {
                    continue;
                };
                let conn = if key == "path" {
                    a["connection"].as_str().unwrap_or_default()
                } else {
                    ""
                };
                let workspace = if key == "path" {
                    a["workspaceId"].as_str().unwrap_or_default()
                } else {
                    ""
                };
                if !seen.insert((conn, workspace, s.to_owned())) {
                    continue;
                }
                let mut label = s;
                let cmd = match key {
                    "tool" => {
                        let name = self
                            .data
                            .ext
                            .catalog
                            .iter()
                            .find(|d| d.id == s)
                            .map(|d| d.name.as_str())
                            .or_else(|| self.data.ext.identities.get(s).map(|v| v.name.as_str()))
                            .unwrap_or_else(|| tool_name(s));
                        list =
                            list.child(self.tool_history_row(s, name, stacked, seen.len() > 1, cx));
                        continue;
                    }
                    "connection" => {
                        if let Some(c) = self.data.connections.iter().find(|c| c.id == s) {
                            label = &c.name;
                            Some(Open(Modal::Connection, s.into()))
                        } else {
                            if let Some(m) = self.data.ext.mail.iter().find(|m| m.id == s) {
                                label = &m.email;
                            }
                            None
                        }
                    }
                    _ if generated.is_some() && v["result"]["program"].is_object() => {
                        Some(show(Layer::Program, &index.to_string()))
                    }
                    _ if generated.is_some() => Some(op(RevealUsed(index))),
                    _ if !workspace.is_empty() => None,
                    _ if !conn.is_empty() && self.data.connections.iter().any(|c| c.id == conn) => {
                        Some(op(RevealUsed(index)))
                    }
                    _ => None,
                };
                let content = div()
                    .id(SharedString::from(format!("resource-{key}-{index}")))
                    .when(
                        key == "path"
                            && !self.panel.behind_dialog
                            && (!conn.is_empty() || !workspace.is_empty()),
                        |d| {
                            let scope = [conn, workspace]
                                .into_iter()
                                .filter(|s| !s.is_empty())
                                .collect::<Vec<_>>()
                                .join(" · ");
                            d.role(Role::Group).aria_label(format!("{s} ({scope})"))
                        },
                    )
                    .min_w_0()
                    .text_size(px(if key == "path" { 12. } else { 13. }))
                    .line_height(px(if key == "path" { 14. } else { 16. }))
                    .when(key == "path", |d| d.font_family("Menlo"))
                    .child(label.to_owned());
                let mut item = col()
                    .flex_none()
                    .max_w_full()
                    .py(px(if stacked { 2. } else { 10. }))
                    .when(!stacked, |d| d.w_full())
                    .when(!stacked && seen.len() > 1, |d| {
                        d.border_t_1().border_color(self.line())
                    });
                if let Some(cmd) = cmd {
                    let name = if generated.is_some() && v["result"]["program"].is_object() {
                        format!("Review {s}")
                    } else if key == "path" {
                        format!("Show in folder: {s}")
                    } else {
                        format!("Edit {key}: {label}")
                    };
                    item = item.child(
                        self.hit(name, cmd, cx)
                            .when(!stacked, |d| d.w_full())
                            .max_w_full()
                            .flex_none()
                            .child(content),
                    );
                } else {
                    item = item.child(content.flex_none())
                }
                list = if key == "path" {
                    self.path_marker(list, item, s, changes::FileRef::Event(index), stacked, cx)
                } else {
                    list.child(item)
                };
            }
            if key != "tool"
                && let Some(chat) = self.data.chat()
            {
                let resources = &chat.historical_resources;
                let rows = if key == "connection" {
                    &resources.connections
                } else {
                    &resources.paths
                };
                for (n, (id, workspace, label)) in rows.iter().enumerate() {
                    if key == "path"
                        && seen.contains(&(id.as_str(), workspace.as_str(), label.clone()))
                    {
                        continue;
                    }
                    if key == "connection" && seen.contains(&("", "", workspace.clone())) {
                        continue;
                    }
                    let separator = !seen.is_empty();
                    seen.insert((id, workspace, label.clone()));
                    let item = col()
                        .flex_none()
                        .max_w_full()
                        .py(px(if stacked { 2. } else { 10. }))
                        .when(!stacked, |d| d.w_full())
                        .when(!stacked && separator, |d| {
                            d.border_t_1().border_color(self.line())
                        })
                        .child(
                            div()
                                .min_w_0()
                                .text_size(px(if key == "path" { 12. } else { 13. }))
                                .line_height(px(if key == "path" { 14. } else { 16. }))
                                .when(key == "path", |d| d.font_family("Menlo"))
                                .child(label.clone()),
                        );
                    list = if key == "path" {
                        self.path_marker(
                            list,
                            item,
                            label,
                            changes::FileRef::Archive(n),
                            stacked,
                            cx,
                        )
                    } else {
                        list.child(item)
                    };
                }
            }
            if seen.is_empty() {
                list = list.child(
                    self.label("None yet")
                        .text_size(px(12.))
                        .line_height(px(16.)),
                );
            }
            panel = panel.child(
                col()
                    .flex_none()
                    .gap(px(3.))
                    .mb(px(10.))
                    .pb(px(10.))
                    .border_b_1()
                    .border_color(self.line())
                    .child(bold(title).text_size(px(12.)).line_height(px(17.)))
                    .child(list),
            );
        }
        for (i, title) in [
            "Disable All Tools",
            "Thinking",
            "Show thinking",
            "Show metrics",
        ]
        .iter()
        .enumerate()
        {
            if i != 3 && self.data.chat().is_some_and(|c| !c.agent.is_empty()) {
                continue;
            }
            panel = panel.child(
                self.check(&format!("option{i}"), title, self.composer_options()[i], cx)
                    .flex_none()
                    .min_h(px(26.))
                    .text_size(px(12.))
                    .mb(px(if i == 3 { 0. } else { 2. })),
            );
        }
        if stacked {
            col()
                .h(px(
                    if matches!(self.view, View::Chat | View::Activity) || !self.panel.narrow {
                        130.
                    } else {
                        100.
                    },
                ))
                .flex_none()
                .when(!run, |d| d.mx(px(16.)).mt(px(8.)))
                .relative()
                .child(panel.flex_1())
                .child(
                    self.scrollbar(&self.panel.tools_scroll, cx)
                        .right(px(1.))
                        .top(px(1.))
                        .bottom(px(1.))
                        .w(px(14.))
                        .bg(self.control())
                        .border_l_1()
                        .border_color(self.line()),
                )
        } else {
            col()
                .w(px(192.))
                .when(!run, |d| d.h_full().pr(px(12.)).py(px(12.)))
                .when(run, |d| d.max_h(px(486.)))
                .flex_none()
                .child(
                    col()
                        .relative()
                        .min_h_0()
                        .child(panel)
                        .child(self.scrollbar(&self.panel.tools_scroll, cx)),
                )
        }
    }
    fn run_heading(&self, c: &Chat, stacked: bool, cx: &mut Context<Self>) -> Div {
        let job = self.jobs.get(&c.id);
        let mut actions = bar().gap(px(8.)).max_w_full().when(stacked, |d| d.w_full());
        let disabled = |name: &'static str| {
            row()
                .h(px(44.))
                .px(px(16.))
                .text_size(px(13.))
                .font_weight(FontWeight::MEDIUM)
                .border_1()
                .border_color(self.control_line())
                .rounded(px(8.))
                .text_color(self.muted())
                .opacity(0.55)
                .child(name)
        };
        if let Some(active) = job {
            actions = actions
                .child(disabled("Retry"))
                .child(
                    self.button(
                        if active.paused.load(Ordering::Acquire) {
                            "Resume"
                        } else {
                            "Pause"
                        },
                        PauseRun,
                        cx,
                    )
                    .h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::MEDIUM),
                )
                .child(disabled("Settle run"));
        } else {
            actions = actions
                .child(
                    self.button("Retry", show(Layer::RetryRun, &c.id), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(disabled("Pause"))
                .child(
                    self.button("Settle run", Archive(c.id.clone()), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                );
        }
        if job.is_some() {
            actions = actions
                .child(disabled("Run details"))
                .child(disabled("Requests and responses"));
        } else {
            actions = actions
                .child(
                    self.button("Run details", show(Layer::Inspect, &c.id), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                )
                .child(
                    self.button("Requests and responses", show(Layer::Flow, &c.id), cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM),
                );
        }
        bar()
            .w_full()
            .gap(px(12.))
            .child(
                self.screen_title(&c.title)
                    .min_w(px(140.))
                    .flex_1()
                    .when(stacked, |d| d.flex_none().w_full()),
            )
            .child(actions)
    }
    fn reply_progress(&self, using_tools: bool) -> Div {
        let color = rgb(if self.dark { 0xa3a3a3 } else { 0x777a80 });
        col()
            .flex_none()
            .when(using_tools, |d| {
                d.child(div().mb(px(12.)).child("Using tools…"))
            })
            .child(
                row()
                    .id("reply-progress")
                    .flex_none()
                    .gap(px(5.))
                    .py(px(14.))
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Status).aria_label("Generating reply")
                    })
                    .children((0..3usize).map(|i| {
                        let dot = div().size(px(6.)).rounded_full().bg(color);
                        if cfg!(feature = "snapshots") {
                            return dot.into_any_element();
                        }
                        dot.with_animation(
                            ("pulse", i),
                            Animation::new(std::time::Duration::from_millis(1200))
                                .repeat()
                                .with_max_fps(24.),
                            move |el, t| {
                                el.opacity(
                                    0.625
                                        + 0.375
                                            * ((t - i as f32 * 0.125) * std::f32::consts::TAU)
                                                .cos(),
                                )
                            },
                        )
                        .into_any_element()
                    })),
            )
    }
    fn reasoning_block(&self, text: &str, progress: bool, cx: &mut Context<Self>) -> Div {
        col()
            .flex_none()
            .min_w_0()
            .border_l_2()
            .border_color(self.line())
            .mt(px(4.))
            .mb(px(10.))
            .pl(px(12.))
            .text_color(self.muted())
            .text_size(px(14.))
            .line_height(px(if progress { 17. } else { 24.5 }))
            .child(
                div()
                    .font_weight(FontWeight::BOLD)
                    .text_size(px(13.))
                    .line_height(px(if progress { 16. } else { 22.75 }))
                    .child("Thinking"),
            )
            .child(self.read_only_text(text.to_owned(), cx))
    }
    pub(super) fn copy_error_button(
        &self,
        id: &str,
        source: ErrorSource,
        error: &str,
        ink: Rgba,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let copied = self
            .panel
            .copied_failure
            .as_ref()
            .is_some_and(|(owner, key, _)| owner == id && *key == source);
        let name = match source {
            ErrorSource::Message(i, _) => format!("Copy error {}", i + 1),
            _ => "Copy error".into(),
        };
        let tip = if copied { "Copied" } else { "Copy error" };
        self.hit(
            name,
            op(CopyFailure(id.to_owned(), source, error.to_owned())),
            cx,
        )
        .aria_label("Copy error")
        .when(copied, |d| d.aria_description("Error copied."))
        .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(tip.into())).into())
        .size(px(40.))
        .justify_center()
        .child(self.tinted_mark(
            if copied { Mark::Check } else { Mark::Copy },
            if matches!(source, ErrorSource::Record(_)) {
                18.
            } else {
                20.
            },
            ink,
        ))
    }
    fn saved_failure(&self, c: &Chat, i: usize, m: &Message, cx: &mut Context<Self>) -> Div {
        let error = &m.saved_error;
        let event = c.saved_failure_index(m);
        let danger = rgb(if self.dark { 0xff817d } else { 0xba2623 });
        row()
            .w_full()
            .flex_wrap()
            .flex_none()
            .gap(px(12.))
            .mt(px(12.))
            .border_1()
            .rounded(px(8.))
            .px(px(14.))
            .py(px(12.))
            .text_size(px(13.))
            .line_height(px(20.8))
            .text_color(danger)
            .border_color(rgb(if self.dark { 0x714446 } else { 0xeac8c8 }))
            .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }))
            .child(
                div()
                    .id(("saved-error", i))
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Alert).aria_label(error.to_owned())
                    })
                    .min_w_0()
                    .flex_grow(1.)
                    .flex_basis(px(240.))
                    .child(
                        if let Some(index) = event.filter(|_| !self.jobs.contains_key(&c.id)) {
                            self.hit(
                                format!("View saved error JSON {i}"),
                                op(ShowSavedFailure(c.id.clone(), i, index)),
                                cx,
                            )
                            .w_full()
                            .child(div().min_w_0().child(error.clone()))
                            .into_any_element()
                        } else {
                            self.read_only_text(error.clone(), cx).into_any_element()
                        },
                    ),
            )
            .child(self.copy_error_button(
                &c.id,
                ErrorSource::Message(i, m.time),
                error,
                danger,
                cx,
            ))
            .when(
                self.data
                    .chat()
                    .and_then(Chat::failed_question)
                    .is_some_and(|index| index + 1 == i)
                    && !self.jobs.contains_key(&self.data.current),
                |d| {
                    if self.data.model.is_empty() {
                        d.child(self.label("Retry").opacity(0.5))
                    } else {
                        d.child(
                            self.button("Retry", Retry, cx)
                                .aria_label("Retry with saved context"),
                        )
                    }
                },
            )
    }
    fn progress_name<'a>(&'a self, key: &'a str) -> &'a str {
        self.data
            .ext
            .identities
            .get(key)
            .map(|t| t.name.as_str())
            .or_else(|| {
                self.data
                    .ext
                    .catalog
                    .iter()
                    .find(|t| t.id == key)
                    .map(|t| t.name.as_str())
            })
            .unwrap_or_else(|| tool_name(key))
    }
    fn active_status(&self, job: &Pending) -> Div {
        use run_steps::Phase;
        let mut text = if job.stop.load(Ordering::Acquire) {
            "Stopping…".into()
        } else if job.paused.load(Ordering::Acquire) {
            "Paused".into()
        } else if self.panel.assistance.contains_key(&self.data.current) {
            "Waiting for browser assistance".into()
        } else if let Some(id) = job.progress.tool.as_deref() {
            format!("Running {}", self.progress_name(id))
        } else {
            match &job.progress.model {
                Phase::History(i, n) => format!("History {i} / {n}"),
                Phase::Completed(id) => format!("Completed {}", self.progress_name(id)),
                Phase::Starting => "Starting".into(),
                Phase::Retry(n) => format!("Model retry {n}"),
                Phase::Assessing => "Checking completion".into(),
                Phase::Waiting => "Waiting for the agent…".into(),
            }
        };
        if let Some(at) = job.progress.saved {
            text.push_str(&format!(" · Saved {}", stamp(at).replace(" · ", ", ")));
        }
        col().flex_none().pt(px(32.)).pb(px(2.)).child(
            self.label(text.clone())
                .id("agent-progress-state")
                .min_w_0()
                .text_size(px(14.))
                .line_height(px(19.6))
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::Status).aria_label(text)
                }),
        )
    }
    fn run_progress(
        &self,
        events: &[serde_json::Value],
        job: Option<&Pending>,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let live = job.map(|j| (j.output.as_str(), j.reasoning.as_str()));
        let rows = run_steps::steps(events, self.data.current_options()[3], live);
        if rows.is_empty() && live.is_none() {
            return None;
        }
        let mut section = col()
            .flex_none()
            .w_full()
            .min_w_0()
            .gap(px(12.))
            .text_size(px(16.))
            .line_height(px(22.4));
        if live.is_some() && rows.is_empty() {
            section = section.child(self.label("Starting run…"))
        }
        for step in rows {
            let mut heading = row()
                .line_height(px(23.8))
                .flex_wrap()
                .gap_x(px(12.))
                .gap_y(px(4.))
                .child(
                    div().font_weight(FontWeight::BOLD).min_w_0().child(
                        if step.tool {
                            self.progress_name(step.heading)
                        } else {
                            step.heading
                        }
                        .to_owned(),
                    ),
                );
            if !step.tool {
                let mut time = step
                    .time
                    .map(agent_overview::response_time)
                    .unwrap_or_else(|| "Time not recorded".into());
                if step.started && step.time.is_some() {
                    time.insert_str(0, "Started · ")
                }
                heading = heading.child(self.label(time).text_size(px(12.)).line_height(px(16.8)));
            }
            let mut item = col().py(px(8.)).flex_none().min_w_0().child(heading);
            if !step.thinking.is_empty() {
                item = item.child(
                    self.reasoning_block(step.thinking, true, cx)
                        .mt(px(8.))
                        .mb(px(8.)),
                )
            }
            if !step.output.is_empty() {
                item = item.child(
                    self.read_only_text(step.output.into_owned(), cx)
                        .line_height(px(18.)),
                )
            }
            if let Some(metric) = step.measurement {
                item = item.child(
                    self.label(metric)
                        .text_size(px(12.))
                        .line_height(px(19.2))
                        .my(px(8.)),
                )
            }
            section = section.child(item);
        }
        Some(section)
    }
    fn run_message(
        &self,
        c: &Chat,
        m: &Message,
        model: &str,
        first: bool,
        namespace: &str,
        cx: &mut Context<Self>,
    ) -> Div {
        let request = m.role == "user";
        let heading = if request {
            format!(
                "Request · {}",
                if m.time == 0 {
                    "Time not recorded".to_owned()
                } else {
                    stamp(m.time)
                }
            )
        } else {
            format!(
                "{} · {}",
                model,
                if m.time == 0 {
                    "Time not recorded".to_owned()
                } else {
                    agent_overview::response_time(m.time)
                }
            )
        };
        let body = if request {
            row().justify_end().child(
                div()
                    .rounded(px(16.))
                    .rounded_br(px(4.))
                    .px(px(18.))
                    .py(px(12.))
                    .max_w(relative(if self.panel.mobile { 0.94 } else { 0.85 }))
                    .bg(rgb(if self.dark { 0x2d2d2d } else { 0xf2f2f3 }))
                    .line_height(px(26.25))
                    .child(self.read_only_text(
                        if first && !c.run_task.is_empty() {
                            c.run_task.clone()
                        } else {
                            m.content.clone()
                        },
                        cx,
                    )),
            )
        } else {
            self.answer_block(c, m, namespace, cx)
        };

        col()
            .gap(px(4.))
            .flex_none()
            .child(
                self.label(heading)
                    .text_size(px(12.))
                    .line_height(px(17.))
                    .when(request, |d| d.self_end()),
            )
            .when(
                !request
                    && m.event_range.is_none()
                    && self.data.current_options()[2]
                    && !m.reasoning.is_empty(),
                |d| d.child(self.reasoning_block(&m.reasoning, false, cx)),
            )
            .text_size(px(15.))
            .when(!request, |d| d.py(px(3.)))
            .child(body)
            .when(!request, |d| {
                d.child(
                    self.label(c.timing(m, true))
                        .mt(px(6.))
                        .text_size(px(12.))
                        .line_height(px(17.)),
                )
            })
    }
    fn mail_disclosure(
        &self,
        c: &Chat,
        m: &Message,
        i: usize,
        cx: &mut Context<Self>,
    ) -> Option<Div> {
        let lines = m.sources_in(&c.project)?;
        let key = format!("mail-disclosure/{}/{i}", c.id);
        let open = self.yes(&key);
        Some(
            col()
                .flex_none()
                .max_w_full()
                .mt(px(8.))
                .gap(px(14.))
                .text_size(px(14.))
                .line_height(px(22.4))
                .when(m.role == "user", |d| d.self_end())
                .child(self.fold_record(&key, "Email sources", cx))
                .when(open, |d| {
                    d.pb(px(14.))
                        .children(lines.iter().map(|line| div().min_w_0().child(line.clone())))
                }),
        )
    }
    fn message_alpha(&self, i: usize) -> f32 {
        if self.panel.show_actions() {
            return 1.;
        }
        let Some(&(start, from, on)) = self.panel.message_fades.get(&i) else {
            return 0.;
        };
        let t = (start.elapsed().as_secs_f32() / 0.16).min(1.);
        from + (if on { 1. } else { 0. } - from) * t * t * (3. - 2. * t)
    }
    fn hover_message(&mut self, i: usize, on: bool, cx: &mut Context<Self>) {
        if self.panel.show_actions() || self.panel.message_fades.get(&i).is_some_and(|v| v.2 == on)
        {
            return;
        }
        let from = self.message_alpha(i);
        self.panel
            .message_fades
            .insert(i, (std::time::Instant::now(), from, on));
        cx.notify();
    }
    fn chat(&self, width: f32, mobile: bool, cx: &mut Context<Self>) -> Div {
        let stacked = width <= 760.;
        let current = self.data.chat();
        let job = self.jobs.get(&self.data.current);
        let agent = current.filter(|c| !c.agent.is_empty());
        let mut history = col()
            .id("messages")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Log).aria_label(if agent.is_some() {
                    "Run conversation"
                } else {
                    "Messages"
                })
            })
            .track_scroll(&self.history)
            .overflow_y_scroll()
            .flex_1()
            .when(agent.is_some(), |d| d.flex_initial().min_h_0().w_full())
            .items_center();
        let thread_inset = if mobile { 14. } else { 28. };
        let mut messages = col()
            .max_w(px(THREAD_WIDTH))
            .w_full()
            .flex_none()
            .when(agent.is_none(), |d| {
                d.px(px(thread_inset))
                    .pt(px(if mobile { 28. } else { 40. }))
                    .text_size(px(15.))
                    .line_height(px(23.5))
            })
            .gap(px(if agent.is_some() { 30. } else { 8. }));
        if stacked && let Some(c) = agent {
            messages = messages
                .pr(px(16.))
                .child(self.run_heading(c, true, cx).mb(px(-6.)))
                .when(self.panel.inspector_open, |d| {
                    d.child(self.tools_panel(true, cx).mb(px(-14.)))
                });
        }
        let empty = agent.is_none() && current.is_none_or(|c| c.messages.is_empty());
        if empty {
            history = history
                .justify_center()
                .child(self.mascot.sprite(self.panel.mobile));
        } else if let Some(c) = current {
            if agent.is_some() {
                if let Some(active) = job {
                    messages = messages.child(self.active_status(active));
                }
                let ledger = run_steps::ledger(&c.events);
                if !ledger.is_empty() {
                    let mut details = col()
                        .flex_none()
                        .gap(px(if mobile { 8. } else { 10. }))
                        .mb(px(-6.))
                        .rounded(px(10.))
                        .border_1()
                        .border_color(self.line())
                        .bg(self.side())
                        .px(px(20.))
                        .py(px(18.))
                        .text_size(px(if mobile { 12. } else { 13. }))
                        .line_height(px(if mobile { 18. } else { 19.5 }));
                    for (key, status) in ledger {
                        details = details.child(
                            row()
                                .w_full()
                                .gap(px(if mobile { 12. } else { 18. }))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(if mobile { 90. } else { 100. }))
                                        .text_color(self.muted())
                                        .child(key.to_owned()),
                                )
                                .child(
                                    div()
                                        .flex_basis(px(0.))
                                        .flex_grow(if mobile { 1.5 } else { 2. })
                                        .text_right()
                                        .child(status.to_owned()),
                                ),
                        );
                    }
                    messages = messages.child(details);
                }
            }
            if agent.is_some()
                && !c
                    .messages
                    .iter()
                    .any(|m| m.role == "user" || !chat_turn::mail_exchanges(c, m).is_empty())
            {
                messages = messages.child(
                    self.label("No request text recorded.")
                        .flex_none()
                        .mb(px(-30.))
                        .py(px(18.))
                        .text_size(px(14.))
                        .line_height(px(19.6)),
                );
            }
            let detailed = self.data.current_options()[3];
            let mut timeline = crate::response_metrics::Timeline::default();
            // Render the current response with the saved messages, without
            // committing a draft to history or copying each incoming chunk.
            let pending = job.filter(|_| agent.is_none()).map(|job| Message {
                role: "assistant".into(),
                time: job.started_at,
                model: self.data.model.clone(),
                event_range: Some([job.first_event, c.events.len()]),
                incomplete: true,
                ..Default::default()
            });
            let delivery = self.data.delivery_goal(c);
            for (i, m) in c.messages.iter().chain(pending.iter()).enumerate() {
                if agent.is_some() {
                    if m.role == "assistant"
                        && let Some(events) =
                            m.event_range.and_then(|[from, to]| c.events.get(from..to))
                    {
                        messages = messages
                            .children(self.run_progress(events, None, cx).map(|d| d.mb(px(-26.))));
                    }
                    let pairs = chat_turn::mail_exchanges(c, m);
                    for (n, (question, answer, model)) in pairs.iter().enumerate() {
                        messages = messages
                            .child(self.run_message(
                                c,
                                question,
                                "Request",
                                false,
                                &format!("run/{i}/mail/{n}/request"),
                                cx,
                            ))
                            .child(self.run_message(
                                c,
                                answer,
                                model,
                                false,
                                &format!("run/{i}/mail/{n}/reply"),
                                cx,
                            ));
                    }
                    if !pairs.is_empty() && !m.incomplete {
                        // The poll summary remains available in Run summary.md.
                        continue;
                    }
                    messages = messages.child(self.run_message(
                        c,
                        m,
                        c.run_model(m).unwrap_or("Model"),
                        i == 0,
                        &format!("run/{i}"),
                        cx,
                    ));
                    continue;
                }
                let time = stamp(m.time).replace(" AM", " am").replace(" PM", " pm");
                let alpha = self.message_alpha(i);
                if m.role == "user" {
                    let copy_key = format!("#copy-request/{i}");
                    let mut footer = row()
                        .justify_end()
                        .items_center()
                        .gap(px(3.))
                        .flex_wrap()
                        .when(m.from_browser, |d| {
                            d.child(self.label("Browser").text_size(px(12.)))
                        })
                        .child(self.label(time).text_size(px(12.)).mr(px(4.)))
                        .child(
                            self.tab_button(
                                &format!("Copy message {}", i + 1),
                                Copy(m.content.clone()),
                                copy_key.clone(),
                                cx,
                            )
                            .aria_label("Copy message")
                            .tooltip(screens::tip("Copy message".into()))
                            .size(px(if mobile { 36. } else { 26. }))
                            .justify_center()
                            .child(self.symbol("copy-muted", 15.)),
                        );
                    if c.can_retry(i) {
                        let failed = c.retries_failure(i);
                        let label = if failed {
                            "Retry with saved context"
                        } else {
                            "Retry this message"
                        };
                        let glyph = self.tinted_mark(Mark::Refresh, 15., self.muted());
                        footer = if job.is_none()
                            && !self.data.model.is_empty()
                            && (failed || self.model_online())
                        {
                            footer.child(
                                self.hit(label, RetryMessage(i), cx)
                                    .tooltip(screens::tip(label.into()))
                                    .size(px(if mobile { 36. } else { 26. }))
                                    .justify_center()
                                    .child(glyph),
                            )
                        } else {
                            footer.child(
                                row()
                                    .id(("retry-offline", i))
                                    .size(px(26.))
                                    .justify_center()
                                    .opacity(0.5)
                                    .tooltip(screens::tip("Retry unavailable".into()))
                                    .child(glyph),
                            )
                        };
                    }
                    let focused = self.editor.key == copy_key
                        || self
                            .keyboard_action
                            .borrow()
                            .as_ref()
                            .is_some_and(|cmd| matches!(cmd,RetryMessage(n) if *n==i));
                    messages = messages.child(
                        col()
                            .id(("user-message", i))
                            .on_hover(cx.listener(move |app, on: &bool, _, cx| {
                                app.hover_message(i, *on, cx)
                            }))
                            .gap(px(2.))
                            .flex_none()
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Group).aria_label("You")
                            })
                            .child(
                                row().justify_end().child(
                                    div()
                                        .rounded(px(13.))
                                        .rounded_br(px(4.))
                                        .px(px(14.))
                                        .py(px(8.))
                                        .max_w(relative(if mobile { 0.92 } else { 0.85 }))
                                        .bg(rgb(if self.dark { 0x2d2d2d } else { 0xf2f2f3 }))
                                        .line_height(px(23.5))
                                        .child(self.read_only_text(
                                            match delivery.filter(|_| i == 0) {
                                                Some(goal) => format!(
                                                    "{}\n\nGoal threshold:\n{}",
                                                    m.content, goal.threshold
                                                ),
                                                None => m.content.clone(),
                                            },
                                            cx,
                                        )),
                                ),
                            )
                            .children(self.mail_disclosure(c, m, i, cx))
                            .child(footer.opacity(if focused { 1. } else { alpha })),
                    );
                } else {
                    let model = c.run_model(m).unwrap_or("Assistant");
                    let mut response = col()
                        .id(("assistant-message", i))
                        .on_hover(
                            cx.listener(move |app, on: &bool, _, cx| app.hover_message(i, *on, cx)),
                        )
                        .when(!self.panel.behind_dialog, |d| {
                            d.role(Role::Group).aria_label(model.to_owned())
                        })
                        .gap(px(3.))
                        .flex_none();
                    let live = job.filter(|_| i == c.messages.len());
                    let (content, reasoning) =
                        live.map_or((&m.content, &m.reasoning), |j| (&j.output, &j.reasoning));
                    if self.data.current_options()[2] && !reasoning.is_empty() {
                        response = response.child(self.reasoning_block(reasoning, false, cx));
                    }
                    response = response.child(
                        if let Some(job) =
                            live.filter(|j| content.is_empty() || j.progress.tool.is_some())
                        {
                            self.reply_progress(job.using_tools)
                        } else {
                            if live.is_some() {
                                self.prose(content, &format!("chat/{i}"), cx)
                            } else {
                                self.answer_block(c, m, &format!("chat/{i}"), cx)
                            }
                        },
                    );
                    if let Some(goal) = delivery.filter(|_| i == 1) {
                        response = response.child(
                            self.read_only_text(goal.assessment.clone(), cx)
                                .mt(px(10.))
                                .line_height(px(23.5)),
                        );
                    }
                    if m.incomplete && !m.saved_error.is_empty() {
                        response = response.child(self.saved_failure(c, i, m, cx));
                    }
                    if detailed {
                        let rows = timeline.rows(c, m);
                        if !rows.is_empty() {
                            response =
                                response.child(col().mt(px(4.)).mb(px(4.)).gap(px(8.)).children(
                                    rows.into_iter().map(|s| {
                                        self.label(s).text_size(px(12.)).line_height(px(19.2))
                                    }),
                                ));
                        }
                    }
                    response = response.children(self.mail_disclosure(c, m, i, cx));
                    if live.is_some() || m.content.is_empty() {
                        messages = messages.child(response);
                        continue;
                    }
                    let copied =
                        self.panel
                            .copied_response
                            .as_ref()
                            .is_some_and(|(id, index, time, _)| {
                                id == &c.id && *index == i && *time == m.time
                            });
                    let label = format!("Copy response · {model}");
                    let tip = if copied {
                        "Copied".to_owned()
                    } else {
                        label.clone()
                    };
                    let trigger =
                        self.hit("Copy response", CopyMessage(c.id.clone(), i, m.time), cx);
                    let keyboard_copy = self.keyboard_action.borrow().as_ref().is_some_and(
                        |cmd| matches!(cmd,CopyMessage(id,n,t) if id==&c.id && *n==i && *t==m.time),
                    );
                    let copy = trigger
                        .aria_label(label)
                        .when(copied, |d| d.aria_description("Response copied."))
                        .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(tip.clone())).into())
                        .size(px(if mobile { 36. } else { 26. }))
                        .flex_none()
                        .justify_center()
                        .when(!copied, |d| d.child(self.symbol("copy-muted", 16.)))
                        .when(copied, |d| {
                            d.child(
                                self.tinted_mark(Mark::Check, 16., self.muted())
                                    .id(("copy-confirmation", i))
                                    .role(Role::Status)
                                    .aria_label("Response copied."),
                            )
                        });
                    let timing = if m.incomplete {
                        String::new()
                    } else {
                        c.timing(m, detailed)
                    };
                    let meta = if timing.is_empty() {
                        time
                    } else {
                        format!("{time} · {timing}")
                    };
                    let actions = row()
                        .gap(px(5.))
                        .opacity(if keyboard_copy { 1. } else { alpha })
                        .child(self.label(meta).text_size(px(12.)).min_w_0())
                        .child(copy);
                    messages = messages.child(response.child(actions));
                }
            }
            if let Some(job) = job
                && agent.is_some()
            {
                let events = c.events.get(job.first_event..).unwrap_or_default();
                messages = messages.children(self.run_progress(events, Some(job), cx));
            } else if agent.is_some()
                && !c.error.is_empty()
                && c.messages.last().is_some_and(|m| m.role == "user")
            {
                let previous = c
                    .messages
                    .iter()
                    .rev()
                    .find_map(|m| m.event_range.map(|r| r[1]))
                    .unwrap_or_default();
                if let Some(events) = c.events.get(previous.max(c.checkpoint.first_event)..) {
                    messages = messages.children(self.run_progress(events, None, cx));
                }
            }
            for (index, event) in c
                .events
                .iter()
                .enumerate()
                .rev()
                .filter(|(i, e)| {
                    e["result"]["draft"] == true && !c.edits.iter().any(|m| m.event == *i)
                })
                .take(5)
            {
                messages = messages.child(group().child(self.button(
                    &format!(
                        "Review {}",
                        event["action"]["path"].as_str().unwrap_or("file")
                    ),
                    op(Review(index)),
                    cx,
                )));
            }
            for (i, e) in c
                .events
                .iter()
                .enumerate()
                .rev()
                .filter(|(_, e)| {
                    matches!(e["action"]["tool"].as_str(), Some("code" | "fab_lab"))
                        && (e["result"]["program"].is_object()
                            || e["result"]["definition"].is_object())
                })
                .take(5)
            {
                let res = &e["result"];
                if let Some(id) = res["definition"]["id"].as_str()
                    && let Some(d) = self
                        .data
                        .ext
                        .catalog
                        .iter()
                        .find(|d| d.id == id && !d.archived)
                {
                    messages = messages.child(group().child(self.button(
                        &format!("Review {}", d.name),
                        show(Layer::Python, id),
                        cx,
                    )));
                } else if let Some(file) = res["program"]["filename"].as_str()
                    && (agent.is_some() || crate::fabrication::generated_path(e).is_none())
                {
                    messages = messages.child(group().child(self.button(
                        &format!("Review {file}"),
                        show(Layer::Program, &i.to_string()),
                        cx,
                    )));
                }
            }
            if agent.is_some() && job.is_none() && run_report::available(c) {
                messages = messages.child(
                    row().child(
                        self.hit("Run summary.md", Summary(c.id.clone()), cx)
                            .when(self.data.current_options()[3], |d| {
                                let stats = run_report::performance(c, true);
                                d.aria_description(stats.clone()).tooltip(move |_, cx| {
                                    cx.new(|_| screens::InfoTip(stats.clone())).into()
                                })
                            })
                            .text_color(self.link())
                            .underline()
                            .text_size(px(16.))
                            .line_height(px(18.))
                            .child("Run summary.md"),
                    ),
                );
            }
            history = history.child(
                messages
                    .when(agent.is_none(), |d| {
                        d.pb(px(if mobile { 38. } else { 42. }))
                    })
                    .when(agent.is_some() && job.is_some(), |d| {
                        let inset = if mobile {
                            40.
                        } else if stacked {
                            48.
                        } else {
                            64.
                        };
                        d.pb(px(inset + 12.))
                    }),
            );
        }
        let mut links = row()
            .justify_end()
            .flex_wrap()
            .gap_x(px(12.))
            .gap_y(px(4.))
            .mb(px(4.));
        let link = |title: &'static str, cmd, cx: &mut Context<Self>| {
            self.hit(title, cmd, cx)
                .min_h(px(28.))
                .text_size(px(12.))
                .text_color(self.link())
                .underline()
                .child(title)
        };
        if agent.is_none() && current.is_some_and(|c| !c.events.is_empty()) {
            links = links
                .child(link(
                    "Requests and responses",
                    show(Layer::Flow, &self.data.current),
                    cx,
                ))
                .child(space());
        }

        // A running agent exposes Stop in the fixed header. Do not register a
        // hidden input or send button in the keyboard or accessibility order.
        let live_run = agent.and(job);
        let composer = if live_run.is_some() {
            None
        } else {
            // Register the action after the message and dictation controls.
            let action_size = px(action_height(mobile));
            let send = |cx: &mut Context<Self>| {
                if job.is_some() {
                    self.tab_button("Stop", Stop, "#composer/stop".into(), cx)
                        .size(action_size)
                        .flex_none()
                        .rounded_full()
                        .justify_center()
                        .bg(self.ink())
                        .text_color(self.bg())
                        .child(div().size(px(10.)).rounded(px(2.)).bg(self.bg()))
                } else {
                    let enabled = self.model_online()
                        && !self.data.model.is_empty()
                        && agent.is_none_or(|c| {
                            !self.agent_busy(&c.agent)
                                && self.get("prompt").trim().encode_utf16().count() <= 10000
                        })
                        && !self.get("prompt").trim().is_empty();
                    let label = if agent.is_some() {
                        "Send follow-up"
                    } else {
                        "Send"
                    };
                    let send = if enabled {
                        self.tab_button(label, Send, "#composer/send".into(), cx)
                    } else {
                        row()
                            .id("disabled-send")
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Button)
                                    .aria_label(label)
                                    .aria_description("Unavailable")
                            })
                    };
                    send.size(action_size)
                        .flex_none()
                        .rounded_full()
                        .justify_center()
                        .bg(if enabled {
                            self.accent()
                        } else if self.dark {
                            rgb(0x404040)
                        } else {
                            rgb(0xe9e9eb)
                        })
                        .child(if enabled {
                            icon(if self.dark { "arrow" } else { "arrow-light" }, ACTION_ICON)
                        } else {
                            widgets::glyph(
                                "arrow",
                                ACTION_ICON,
                                Some(if self.dark { [174; 3] } else { [110; 3] }),
                            )
                        })
                }
            };
            let model_name = if self.data.model.is_empty() {
                "Choose model".to_string()
            } else {
                self.data.model.clone()
            };
            let failure = current.filter(|c| {
                !c.error.is_empty()
                    && c.agent_stop().is_none()
                    && !crate::run_report::source_interruption(c)
                    && job.is_none()
                    && !self
                        .panel
                        .hidden_error
                        .as_ref()
                        .is_some_and(|(id, n, text)| {
                            id == &c.id && *n == c.events.len() && text == &c.error
                        })
            });
            let composer = col()
                .w_full()
                .max_w(px(THREAD_WIDTH))
                .flex_none()
                .when(agent.is_none(), |d| {
                    d.pb(px(if mobile { 16. } else { 22. }))
                        .pt(px(if mobile { 12. } else { 18. }))
                        .px(px(thread_inset))
                })
                .when(agent.is_some(), |d| {
                    d.mt(px(if stacked { 8. } else { 16. }))
                        .mb(px(if mobile { 48. } else { 8. }))
                        .when(stacked, |d| d.pr(px(16.)))
                })
                .when_some(failure, |d, c| {
                    d.child(self.failure_banner(c, mobile || width <= 760., cx))
                })
                .when(agent.is_none(), |d| {
                    d.child(links).child(self.provider_bar(cx))
                })
                .child(
                    col()
                        .flex_none()
                        .w_full()
                        .px(px(6.))
                        .pt(px(4.))
                        .pb(px(5.))
                        .gap(px(9.))
                        .rounded(px(14.))
                        .border_1()
                        .border_color(rgb(if self.dark { 0x333333 } else { 0xe9e9e9 }))
                        .bg(rgb(if self.dark { 0x2d2d2d } else { 0xfafafa }))
                        .child(
                            div()
                                .w_full()
                                .px(px(6.))
                                .relative()
                                .min_w_0()
                                .child(self.input(
                                    "prompt",
                                    if agent.is_some() {
                                        "Message agent"
                                    } else {
                                        "Message"
                                    },
                                    if agent.is_some() {
                                        "Message agent"
                                    } else {
                                        "Message"
                                    },
                                    36.,
                                    cx,
                                ))
                                .when(self.editor.key == "prompt", |d| {
                                    d.child(self.scrollbar(&self.editor.scroll, cx))
                                }),
                        )
                        .child(
                            row()
                                .w_full()
                                .gap(px(4.))
                                .when(agent.is_none(), |d| {
                                    d.child(
                                        self.tab_button(
                                            "Project tools",
                                            show(Layer::Enabled, ""),
                                            "#composer/tools".into(),
                                            cx,
                                        )
                                        .tooltip(screens::tip("Project tools".into()))
                                        .size(action_size)
                                        .justify_center()
                                        .flex_none()
                                        .rounded_full()
                                        .hover(|s| {
                                            s.bg(rgba(if self.dark {
                                                0xffffff1c
                                            } else {
                                                0x00000012
                                            }))
                                        })
                                        .child(self.mark(Mark::Plus, 20.)),
                                    )
                                })
                                .child(
                                    self.tab_button(
                                        "Choose model",
                                        Go(View::Model),
                                        "#composer/model".into(),
                                        cx,
                                    )
                                    .h(action_size)
                                    .hover(|s| {
                                        s.bg(rgba(if self.dark { 0xffffff12 } else { 0x0000000d }))
                                    })
                                    .max_w(px((width * 0.4).min(240.)))
                                    .gap(px(4.))
                                    .px(px(ACTION_PADDING))
                                    .text_size(px(13.))
                                    .text_color(self.muted())
                                    .child(div().min_w_0().truncate().child(model_name))
                                    .child(self.symbol("chevron-muted", ACTION_ICON)),
                                )
                                .child(space())
                                .when(agent.is_none() && cfg!(target_os = "macos"), |d| {
                                    d.child(
                                        self.mic("prompt", cx)
                                            .size(action_size)
                                            .flex_none()
                                            .self_center(),
                                    )
                                })
                                .child(send(cx)),
                        ),
                );
            Some(row().flex_none().justify_center().child(composer))
        };
        let chat_scroll = agent.is_none() && !empty;
        let gutter = chat_scroll && self.history.max_offset().y > px(0.);
        let history_handle = self.history.clone();
        let thread = col()
            .when(stacked && agent.is_some(), |d| d.pt(px(26.)))
            .overflow_hidden()
            .flex_1()
            .h_full()
            .child(
                col()
                    .relative()
                    .flex_1()
                    .when(agent.is_some(), |d| d.flex_initial().min_h_0())
                    .on_children_prepainted(move |_, w, _| {
                        if chat_scroll && gutter != (history_handle.max_offset().y > px(0.)) {
                            w.request_animation_frame();
                        }
                    })
                    .child(history)
                    .when(chat_scroll, |d| {
                        d.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right(px(if gutter { 15. } else { 0. }))
                                .h(px(22.))
                                .bg(linear_gradient(
                                    180.,
                                    linear_color_stop(self.bg(), 0.),
                                    linear_color_stop(Rgba { a: 0., ..self.bg() }, 1.),
                                )),
                        )
                    })
                    .child(self.scrollbar(&self.history, cx).when(gutter, |d| {
                        d.w(px(15.))
                            .bg(self.control())
                            .border_l_1()
                            .border_color(self.line())
                    })),
            )
            .children(composer);
        let mut view = col().flex_1();
        if let Some(c) = agent {
            let gutter = if mobile || width <= 600. { 18. } else { 36. };
            if stacked {
                return col()
                    .px(px(gutter))
                    .w_full()
                    .min_h_0()
                    .flex_1()
                    .child(thread.min_h_0());
            }
            let heading = self.run_heading(c, false, cx);
            let content = col()
                .w_full()
                .max_w(px(1120.))
                .flex_1()
                .min_h_0()
                .gap(px(if stacked { 16. } else { 24. }))
                .child(heading);
            let content = content.child(
                row()
                    .gap(px(24.))
                    .items_start()
                    .min_h_0()
                    .flex_1()
                    .child(thread.min_w_0())
                    .when(self.panel.inspector_open, |d| {
                        d.child(self.tools_panel(false, cx))
                    }),
            );
            return col()
                .items_center()
                .px(px(gutter))
                .pt(px(if stacked { 18. } else { 40. }))
                .w_full()
                .min_h_0()
                .flex_1()
                .child(content);
        }
        let mut body = row().flex_1().min_h_0().overflow_hidden().child(thread);
        if !self.panel.inspector_open {
            return view.child(body);
        }
        if stacked {
            view = view.child(self.tools_panel(true, cx));
        } else {
            body = body.child(self.tools_panel(false, cx));
        }
        view.child(body)
    }
    fn settings_tabs(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        let mut tabs = row()
            .id("settings-tabs")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::TabList).aria_label("Settings")
            })
            .flex_none()
            .gap(px(if self.panel.mobile { 0. } else { 4. }))
            .border_b_1()
            .border_color(self.line());
        for (v, s) in [
            (View::Settings, "Workspace"),
            (View::Model, "Model"),
            (View::Network, "Network"),
        ] {
            tabs = tabs.child(
                self.tab_button(s, Go(v), format!("#settings-tab/{v:?}"), cx)
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Tab).aria_selected(v == self.view)
                    })
                    .text_size(px(16.))
                    .text_color(if v == self.view {
                        self.ink()
                    } else {
                        self.muted()
                    })
                    .px(px(14.))
                    .when(self.panel.mobile, |d| d.flex_1().min_w_0().px(px(2.)))
                    .h(px(44.))
                    .justify_center()
                    .rounded_none()
                    .when(v == self.view, |d| {
                        d.border_b_2()
                            .border_color(rgb(0x339cff))
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(s),
            );
        }
        tabs
    }
    pub(super) fn page_nav_button(
        &self,
        label: &str,
        glyph: Mark,
        cmd: Option<Cmd>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        if let Some(cmd) = cmd {
            self.hit(label, cmd, cx)
                .w(px(if self.panel.mobile { 40. } else { 30. }))
                .h(px(34.))
                .justify_center()
                .child(self.mark(glyph, 18.))
                .into_any_element()
        } else {
            row()
                .flex_none()
                .w(px(if self.panel.mobile { 40. } else { 30. }))
                .h(px(34.))
                .justify_center()
                .opacity(0.35)
                .child(self.mark(glyph, 18.))
                .into_any_element()
        }
    }
    fn release_terminal_mouse(&mut self, e: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = &mut self.terminal
            && let Err(err) = t.report_mouse(
                terminal_mouse::Action::Release(e.button),
                e.position,
                e.modifiers,
            )
        {
            self.error = err;
            cx.notify();
        }
    }
    pub(super) fn close_page_button(&self, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hit("Close page", ClosePage, cx)
            .flex_none()
            .min_h(px(30.))
            .px(px(2.))
            .text_size(px(13.))
            .underline()
            .child("Close page")
    }
    fn workspace(&self, width: f32, _height: f32, cx: &mut Context<Self>) -> Div {
        let report = self.data.chat().filter(|c| self.report_ready(c));
        let files = !self.showing_agents() && self.data.chat().is_none_or(|c| c.agent.is_empty());
        let summary = self.yes("summary") && report.is_some();
        let web = self.view != View::Files && !summary;
        let panel_gap = if self.showing_agents() && !self.yes("page_options") {
            0.
        } else if self.panel.narrow {
            2.
        } else {
            8.
        };
        let mut panel = col()
            .flex_1()
            .p(px(12.))
            .pt(px(if self.panel.narrow { 6. } else { 12. }))
            .gap(px(panel_gap))
            .when(self.view == View::Files, |d| {
                d.gap_0().when(self.panel.narrow, |d| d.pb(px(6.)))
            })
            .when(!self.panel.narrow && !self.panel.full, |d| d.border_l_1())
            .border_color(self.line())
            .child(
                row()
                    .flex_none()
                    .child(bold("Workspace").text_size(px(16.)))
                    .child(space())
                    .when(
                        self.view == View::Workspace
                            && !summary
                            && !self.platform.browsing
                            && self.source_index().is_none()
                            && self.workspace_assistance().is_none()
                            && self.can_create_page(),
                        |bar| {
                            bar.child(
                                self.hit("New page", Open(Modal::Page, String::new()), cx)
                                    .size(px(40.))
                                    .justify_center()
                                    .child(self.mark(Mark::Plus, 18.)),
                            )
                        },
                    )
                    .child(
                        self.hit(
                            if self.panel.full {
                                "Restore Workspace"
                            } else {
                                "Expand Workspace"
                            },
                            op(Full),
                            cx,
                        )
                        .size(px(40.))
                        .justify_center()
                        .child(self.mark(Mark::Full(self.panel.full), 20.)),
                    )
                    .child(
                        self.hit("Hide Workspace", HideWorkspace, cx)
                            .size(px(40.))
                            .justify_center()
                            .child(self.mark(Mark::Close, 20.)),
                    ),
            )
            .when(files || report.is_some(), |panel| {
                panel.child(
                    group()
                        .id("workspace-view")
                        .when(!self.panel.behind_dialog, |d| {
                            d.role(Role::Group).aria_label("Workspace view")
                        })
                        .flex_none()
                        .self_start()
                        .when(self.view == View::Files, |d| {
                            d.my(px(if self.panel.narrow { 2. } else { 8. }))
                        })
                        .border_1()
                        .border_color(self.line())
                        .bg(self.side())
                        .rounded(px(10.))
                        .p(px(4.))
                        .gap(px(4.))
                        .children(
                            [
                                ("Code", Go(View::Files), self.view == View::Files),
                                ("Web page", WebMode, web),
                            ]
                            .into_iter()
                            .skip(usize::from(!files))
                            .chain(report.map(|c| ("Run summary", Summary(c.id.clone()), summary)))
                            .map(|(label, cmd, active)| {
                                let token = match cmd {
                                    Go(View::Files) => "#workspace-code",
                                    WebMode => "#workspace-web",
                                    _ => "#workspace-summary",
                                };
                                self.tab_button(label, cmd, token.into(), cx)
                                    .when(!self.panel.behind_dialog, |d| {
                                        d.aria_toggled(if active {
                                            Toggled::True
                                        } else {
                                            Toggled::False
                                        })
                                    })
                                    .h(px(40.))
                                    .px(px(16.))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight::SEMIBOLD)
                                    .text_color(self.muted())
                                    .when(active, |d| {
                                        d.bg(self.bg()).text_color(self.ink()).shadow_sm()
                                    })
                                    .child(label)
                            }),
                        ),
                )
            });
        if summary && let Some(text) = report.and_then(run_report::document) {
            let path = self
                .hit("Copy summary", Copy(text.to_string()), cx)
                .flex_none()
                .self_start()
                .mt(px(12.))
                .mb(px(if self.panel.narrow { 10. } else { 4. }))
                .text_size(px(12.))
                .line_height(px(19.2))
                .child("Run summary.md");
            let entity = cx.weak_entity();
            if !self.panel.behind_dialog {
                self.fields.borrow_mut().push("#summary".into());
            }
            let focused = self.editor.key == "#summary";
            // A split window contains two independent selectable documents.
            self.panel.rendering_summary.set(true);
            let content = self.prose(&text, "summary", cx);
            self.panel.rendering_summary.set(false);
            return panel.child(path).child(
                col()
                    .relative()
                    .flex_1()
                    .min_h_0()
                    .child(
                        col()
                            .id("run-summary")
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Document)
                                    .aria_label("Markdown file contents")
                                    .when(
                                        focused && !self.panel.focus_announced.replace(true),
                                        |d| d.aria_active_descendant(),
                                    )
                                    .when(focused && self.editor.tab_focused(), |d| {
                                        d.shadow(vec![BoxShadow {
                                            inset: true,
                                            color: self.focus_color().into(),
                                            offset: point(px(0.), px(0.)),
                                            blur_radius: px(0.),
                                            spread_radius: px(2.),
                                        }])
                                    })
                                    .on_a11y_action(
                                        AccessibleAction::Focus,
                                        move |_, window, cx| {
                                            let _ = entity.update(cx, |app, cx| {
                                                if app.open_summary().is_some() && !app.blocked {
                                                    app.focus_field("#summary");
                                                    app.focus.focus(window, cx);
                                                    cx.notify();
                                                }
                                            });
                                        },
                                    )
                            })
                            .track_scroll(&self.panel.page_scroll)
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .child(content.flex_none().pl(px(4.)).pr(px(19.)).pb(px(20.))),
                    )
                    .child(
                        self.scrollbar(&self.panel.page_scroll, cx)
                            .w(px(15.))
                            .border_l_1()
                            .border_color(self.line())
                            .bg(self.control()),
                    ),
            );
        }
        let mut picker = None;
        let manual = self.platform.locations.get(&self.data);
        let help = self.panel.assistance.contains_key(&self.data.current);
        if web && !help {
            if let Some(message) = self.platform.locations.error {
                panel = panel.child(self.label(message));
            }
            if self.showing_agents() {
                let Some(agent) = self.data.overview_agent() else {
                    return panel.child(
                        div()
                            .mt(px(14.))
                            .text_size(px(14.))
                            .line_height(px(22.4))
                            .child("No open page."),
                    );
                };
                let mut items = vec![("web".into(), "Open Page".into())];
                items.extend(
                    self.data
                        .pages
                        .iter()
                        .filter(|p| p.owner == agent)
                        .map(|p| (format!("page/{}", p.id), format!("Preview · {}", p.title))),
                );
                if items.len() > 1 {
                    let selected = if self.view == View::Page {
                        format!("page/{}", self.page)
                    } else {
                        "web".into()
                    };
                    picker = Some(
                        self.combo("workspace_page", "", &selected, items, cx)
                            .min_w_0()
                            .flex_1(),
                    );
                }
            } else if let Some(chat) = self.data.chat() {
                let mut items = Vec::new();
                if let Some(preview) = self
                    .data
                    .pages
                    .iter()
                    .find(|p| p.id == chat.preview_page && p.owner == self.owner())
                    && (self.view != View::Page || preview.id == self.page)
                {
                    items.push(("preview".into(), format!("Preview · {}", preview.title)));
                }
                if let Some(address) = manual
                    && let Ok(url) = services::public_url(address)
                {
                    items.push((
                        "web".into(),
                        format!("Open Page · {}", url.origin().ascii_serialization()),
                    ));
                }
                let active = self.source_index();
                if let Some(source) = active
                    .or_else(|| chat.sources_open.len().checked_sub(1))
                    .and_then(|i| chat.source_at(i))
                {
                    let label = source["title"]
                        .as_str()
                        .filter(|s| !s.is_empty())
                        .or(source["url"].as_str())
                        .unwrap_or_default();
                    items.push(("reader".into(), format!("Open Page · {label}")));
                }
                let selected = if self.view == View::Page {
                    "preview"
                } else if active.is_some() {
                    "reader"
                } else {
                    "web"
                };
                if items.len() > 1
                    && items
                        .iter()
                        .any(|(key, _): &(String, String)| key == selected)
                {
                    picker = Some(
                        self.combo("workspace_page", "", selected, items, cx)
                            .min_w_0()
                            .flex_1(),
                    );
                }
                if let Some(index) = active {
                    return self.source_reader(panel, picker, index, cx);
                }
            }
        }
        if self.view == View::Workspace
            && self.data.chat().is_none()
            && !self.showing_agents()
            && self.get("address").is_empty()
            && !self.platform.browsing
            && !self.data.pages.iter().any(|p| self.page_allowed(p))
        {
            return panel.child(
                div()
                    .mt(px(14.))
                    .text_size(px(14.))
                    .line_height(px(22.4))
                    .child("No open page."),
            );
        }
        if self.view == View::Workspace
            && (self.data.chat().is_some()
                || self.showing_agents()
                || !self.get("address").is_empty()
                || self.platform.browsing)
        {
            if let Some(task) = self.panel.assistance.get(&self.data.current) {
                if let Some(page) = &self.platform.reviewed {
                    return panel
                        .child(
                            group()
                                .child(self.primary(
                                    if task.saves {
                                        "Save and share page"
                                    } else {
                                        "Share page and resume"
                                    },
                                    ShareSource,
                                    cx,
                                ))
                                .child(self.link_button("Back", BackToSource, cx))
                                .child(self.link_button("Cancel task", ResumeBrowser(false), cx)),
                        )
                        .child(
                            div()
                                .id("review-source")
                                .flex_1()
                                .min_h_0()
                                .w_full()
                                .overflow_y_scroll()
                                .child(
                                    div()
                                        .py(px(8.))
                                        .text_sm()
                                        .text_color(self.muted())
                                        .child(page.url.clone()),
                                )
                                .when(!page.links.is_empty(), |d| {
                                    d.child(
                                        col()
                                            .gap(px(6.))
                                            .pb(px(12.))
                                            .child(bold("Share links").text_size(px(13.)))
                                            .children(page.links.iter().enumerate().map(
                                                |(i, link)| {
                                                    self.check(
                                                        &format!("review_link/{i}"),
                                                        &format!("{}\n{}", link.label, link.href),
                                                        link.selected,
                                                        cx,
                                                    )
                                                    .w_full()
                                                    .min_w_0()
                                                    .py(px(5.))
                                                },
                                            )),
                                    )
                                })
                                .child(
                                    div()
                                        .text_size(px(15.))
                                        .line_height(px(23.))
                                        .child(page.text.clone()),
                                ),
                        );
                }
                let excerpt = self.get("browser_excerpt");
                let host = url::Url::parse(&task.url)
                    .ok()
                    .map(|u| u.origin().ascii_serialization())
                    .unwrap_or_default();
                if self.reviewable() && !self.platform.review_failed && excerpt.trim().is_empty() {
                    panel = panel.child(
                        group()
                            .gap(px(if self.panel.narrow { 8. } else { 12. }))
                            .child(div().text_size(px(15.)).child(host))
                            .child(self.primary(
                                if self.reviewing() {
                                    "Reading page…"
                                } else {
                                    "Resume research"
                                },
                                ReviewSource,
                                cx,
                            ))
                            .child(self.link_button("Cancel task", ResumeBrowser(false), cx)),
                    );
                    if self.modal.is_none()
                        && self.panel.overlay.is_none()
                        && !self.menu
                        && let Some(view) = &self.platform.browser
                    {
                        return panel.child(div().flex_1().w_full().child(view.clone()));
                    }
                    return panel;
                }
                panel = panel
                    .child(
                        group()
                            .child(div().max_w_full().text_size(px(15.)).child(host))
                            .child(self.primary(
                                if self.reviewing() {
                                    "Reading page…"
                                } else if self.reviewable() && excerpt.trim().is_empty() {
                                    "Review page"
                                } else if excerpt.trim().is_empty() {
                                    "Resume research"
                                } else {
                                    "Share excerpt"
                                },
                                if self.reviewable() && excerpt.trim().is_empty() {
                                    ReviewSource
                                } else {
                                    ResumeBrowser(true)
                                },
                                cx,
                            ))
                            .child(self.link_button("Cancel task", ResumeBrowser(false), cx)),
                    )
                    .child(self.input(
                        "browser_excerpt",
                        "Public excerpt",
                        "Public excerpt",
                        if self.panel.narrow && !self.panel.full {
                            40.
                        } else {
                            74.
                        },
                        cx,
                    ));
            }
            let state = &self.platform.state;
            let reopening = self.reopening_page();
            let opening = self.opening_saved_page();
            let mut nav = row()
                .flex_none()
                .gap(px(2.))
                .my(px(6.))
                .when(reopening, |d| d.mt(px(6. - panel_gap)));
            #[cfg(target_os = "macos")]
            for (label, glyph, command, enabled) in [
                ("Back", Mark::Back, 1, state["back"] == true),
                ("Forward", Mark::Forward, 2, state["forward"] == true),
                if !opening && state["loading"] == true {
                    ("Stop loading", Mark::Close, 4, true)
                } else {
                    (
                        "Refresh page",
                        Mark::Refresh,
                        3,
                        self.platform.browsing && !reopening,
                    )
                },
            ] {
                nav = nav.child(self.page_nav_button(
                    label,
                    glyph,
                    enabled.then_some(Navigate(command)),
                    cx,
                ));
            }
            let address = if opening {
                row()
                    .id("opening-address")
                    .h(px(44.))
                    .w_full()
                    .px(px(8.))
                    .rounded(px(8.))
                    .border_1()
                    .border_color(self.control_line())
                    .bg(self.control())
                    .text_size(px(if self.panel.mobile { 16. } else { 14. }))
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Label)
                            .aria_label("Website address")
                            .aria_value(self.get("address").to_owned())
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .child(self.get("address").to_owned()),
                    )
            } else {
                self.input("address", "Website address", "Website address", 44., cx)
                    .px(px(8.))
            };
            nav = nav.child(div().flex_1().min_w_0().child(address));
            #[cfg(not(target_os = "macos"))]
            {
                nav = nav.child(self.button("Open in browser", Navigate(0), cx));
            }
            if !help
                && !self.platform.browsing
                && manual.is_none()
                && self.data.chat().is_some_and(|c| !c.sources_open.is_empty())
            {
                panel = panel.child(row().flex_none().child(self.link_button(
                    "Open Page",
                    Choose("workspace_page".into(), "reader".into()),
                    cx,
                )));
            }
            if self.showing_agents()
                && !self.platform.browsing
                && manual.is_none()
                && picker.is_some()
            {
                panel = panel.child(row().flex_none().children(picker.take()));
            }
            if !help && (self.platform.browsing || manual.is_some()) {
                if width < 540.
                    && let Some(pick) = picker.take()
                {
                    panel = panel.child(pick.flex_none().w_full());
                }
                panel = panel.child(
                    row()
                        .gap(px(6.))
                        .flex_none()
                        .when(
                            picker.is_none() && !self.platform.browsing && manual.is_some(),
                            |d| {
                                d.child(self.link_button(
                                    "Open Page",
                                    Choose("workspace_page".into(), "web".into()),
                                    cx,
                                ))
                            },
                        )
                        .when(picker.is_none(), |d| d.child(space()))
                        .children(picker.take())
                        .child(self.close_page_button(cx).min_h(px(36.))),
                );
            }
            panel = panel.child(nav);
            if reopening && let Some(owner) = browser_pages::Owner::current(&self.data) {
                let failed = state["error"].as_str().is_some_and(|e| !e.is_empty());
                let status = if failed {
                    "Could not reopen the saved page."
                } else {
                    "Opening saved page…"
                };
                return panel
                    .child(
                        div()
                            .id("reopen-status")
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Status).aria_label(status)
                            })
                            .mt(px(14. - panel_gap))
                            .text_size(px(14.))
                            .line_height(px(22.4))
                            .child(status),
                    )
                    .when(failed, |d| {
                        d.child(
                            self.button("Retry opening page", RetrySavedPage(owner), cx)
                                .mt(px(14. - panel_gap))
                                .h(px(44.))
                                .w_full()
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD),
                        )
                    });
            }
            if self.platform.browsing
                && self.modal.is_none()
                && self.panel.overlay.is_none()
                && !self.menu
                && let Some(native) = &self.platform.browser
            {
                if let Some(error) = state["error"].as_str().filter(|e| !e.is_empty()) {
                    panel = panel.child(self.label(error.to_owned()));
                    if !help
                        && manual.is_some()
                        && let Some(owner) = browser_pages::Owner::current(&self.data)
                    {
                        panel = panel.child(
                            self.button("Retry opening page", RetrySavedPage(owner), cx)
                                .w_full()
                                .justify_center()
                                .h(px(44.)),
                        )
                    }
                }
                return panel.child(
                    div()
                        .flex_1()
                        .w_full()
                        .when(self.panel.dropdown != "workspace_page", |d| {
                            d.child(native.clone())
                        }),
                );
            }
            if help {
                return panel;
            }
        }
        if self.view == View::Page
            && !self.menu
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && let Some(p) = self.scoped_page(&self.page)
        {
            let native = self
                .platform
                .page
                .as_ref()
                .filter(|_| self.platform.history & 4 == 0);
            let options = native.is_some() && self.yes("page_options");
            if width < 540.
                && !options
                && let Some(pick) = picker.take()
            {
                panel = panel.child(pick.flex_none().w_full());
            }
            let toggle = Choose("page_options".into(), (!options).to_string());
            panel = panel.child(
                row()
                    .flex_none()
                    .when(native.is_some(), |d| {
                        d.child(
                            self.hit("Page options", toggle, cx)
                                .w(px(30.))
                                .h(px(30.))
                                .justify_center()
                                .when(options, |d| d.rounded(px(6.)).bg(self.side()))
                                .child("•••"),
                        )
                    })
                    .when(picker.is_none(), |d| d.child(space()))
                    .children(picker)
                    .child(self.close_page_button(cx).min_h(px(36.))),
            );
            if options {
                let actions = col()
                    .gap(px(4.))
                    .child(
                        group()
                            .when(!p.private_tree, |g| {
                                g.child(self.button("Edit", Open(Modal::Page, p.id.clone()), cx))
                                    .child(self.button("Copy HTML", Copy(p.html.clone()), cx))
                            })
                            .child(self.button(
                                "Browser checks",
                                show(Layer::InspectionReport, &p.id),
                                cx,
                            )),
                    )
                    .child(group().children(["Fit", "Desktop", "Mobile"].map(|label| {
                        self.button(label, Choose("device".into(), label.into()), cx)
                            .when(
                                self.get("device") == label
                                    || label == "Fit" && self.get("device").is_empty(),
                                |d| d.bg(self.side()),
                            )
                    })));
                panel = panel.child(actions);
            } else if self.data.chat().is_some() || self.showing_agents() || native.is_none() {
                panel = panel.child(
                    row()
                        .flex_none()
                        .gap(px(2.))
                        .mt(px(6. - panel_gap))
                        .mb(px(6.))
                        .child(self.page_nav_button(
                            "Back",
                            Mark::Back,
                            (self.platform.history & 1 != 0).then_some(Navigate(1)),
                            cx,
                        ))
                        .child(self.page_nav_button(
                            "Forward",
                            Mark::Forward,
                            (self.platform.history & 2 != 0).then_some(Navigate(2)),
                            cx,
                        ))
                        .child(self.page_nav_button(
                            "Refresh page",
                            Mark::Refresh,
                            native.is_some().then_some(RefreshPage),
                            cx,
                        ))
                        .child(
                            div().flex_1().min_w_0().child(
                                self.input("preview_address", "Website address", "", 44., cx)
                                    .px(px(8.))
                                    .bg(self.side())
                                    .tooltip({
                                        let title = p.title.clone();
                                        move |_, cx| {
                                            cx.new(|_| screens::InfoTip(title.clone())).into()
                                        }
                                    }),
                            ),
                        ),
                );
            }
            let Some(native) = native else {
                return panel
                    .child(
                        div()
                            .text_size(px(14.))
                            .line_height(px(22.4))
                            .my(px(8.))
                            .child("Could not reopen the saved page."),
                    )
                    .child(
                        self.button("Retry opening page", RefreshPage, cx)
                            .w_full()
                            .justify_center()
                            .h(px(44.)),
                    );
            };
            return panel.child(
                div()
                    .mt(px(12. - panel_gap))
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .border_1()
                    .border_color(self.line())
                    .when(self.panel.dropdown != "workspace_page", |d| {
                        d.child(native.clone())
                    }),
            );
        }
        if self.view == View::Files {
            let compact = self.panel.narrow;
            let terminal_height = (self.panel.pane_height * self.panel.terminal_fraction()).max(1.);
            let source_height = self.panel.pane_height - terminal_height;
            let source_scroll = source_height < if compact { 53. } else { 64. }
                || self.panel.chat_files.has_files() && source_height < 140.
                || self.panel.source_scroll.max_offset().y > px(0.);
            self.panel.code_pane.set(Some(CodePane::Source));
            let mut pane = col()
                .id("code-source")
                .track_scroll(&self.panel.source_scroll)
                .when(source_scroll, |d| d.pr(px(15.)))
                .flex_1()
                .min_h_0()
                .py(px(if self.panel.narrow { 3. } else { 7. }))
                .gap(px(if self.panel.narrow { 3. } else { 6. }))
                .overflow_y_scroll();
            let mut head = group()
                .flex_none()
                .child(bold("Files").text_size(px(14.)))
                .child(space())
                .child(
                    self.button("Open file", show(Layer::OpenPath, ""), cx)
                        .w(px(90.))
                        .px(px(8.))
                        .h(px(28.)),
                );
            if self
                .data
                .connections
                .iter()
                .any(|c| c.id == self.folder && c.writable)
            {
                head = head
                    .child(self.button("New file", show(Layer::File, ""), cx))
                    .child(self.button("New folder", show(Layer::NewFolder, ""), cx));
            }
            if !self.path.is_empty() {
                let parent = PathBuf::from(&self.path)
                    .parent()
                    .unwrap_or_else(|| std::path::Path::new(""))
                    .to_string_lossy()
                    .to_string();
                head = head.child(self.link_button(
                    "Parent folder",
                    Browse(self.folder.clone(), parent),
                    cx,
                ));
            }
            pane = pane.child(head);
            // Leave the list reachable by scrolling when only the header fits.
            let collapsed = source_height < 68.
                && self.panel.chat_files.has_files()
                && self.folder.is_empty()
                && self.file.is_empty()
                && self.data.connections.is_empty();
            let empty_source = || {
                div()
                    .flex_1()
                    .min_h(px(16.))
                    .bg(self.side())
                    .rounded(px(6.))
            };
            let mut picker_row = 1 + usize::from(collapsed);
            if collapsed {
                pane = pane.child(empty_source());
            }
            if self.folder.is_empty() && self.data.project != REFLECTION {
                if let Some(chat) = self
                    .data
                    .chat()
                    .filter(|c| !c.archived && !self.panel.chat_files.belongs_to(&c.id))
                {
                    picker_row += 1;
                    pane = pane.child(row().child(self.button(
                        "Open chat folder",
                        ChatDirectory(chat.id.clone(), String::new(), 0),
                        cx,
                    )));
                }
                pane = pane.child(self.chat_file_list(cx));
                picker_row += 1;
            }
            if !self.panel.tabs.is_empty() {
                if self.panel.reveal_file.replace(false) {
                    self.panel.source_scroll.scroll_to_item(picker_row);
                }
                let labels = panels::FileTab::labels(&self.panel.tabs, &self.data);
                let mut choices = self
                    .panel
                    .tabs
                    .iter()
                    .zip(labels)
                    .map(|(t, name)| (t.option_id(&self.data.current), name))
                    .collect::<Vec<_>>();
                let active = self.panel.tabs.iter().position(|t| t.active(self));
                let selected = active
                    .map(|i| choices[i].0.clone())
                    .unwrap_or_else(|| "Open files".to_owned());
                if let Some(i) = active {
                    choices.push((
                        format!("close:{selected}"),
                        format!("Close {}", choices[i].1),
                    ));
                }
                let mut files = row().flex_none().min_w_0().gap(px(4.)).child(
                    self.combo("open_files", "", &selected, choices, cx)
                        .flex_1()
                        .min_w_0(),
                );
                if active.is_some() {
                    files = files.child(
                        self.file_trigger(
                            &format!("Actions for {}", self.file),
                            Toggle("filemenu".into()),
                            None,
                            cx,
                        )
                        .flex_none(),
                    );
                }
                pane = pane.child(files);
                picker_row += 1;
            }
            if let Some((owner, index, folder)) = self.generated_candidate() {
                picker_row += 1;
                pane = pane.child(
                    row().child(
                        self.link_button(
                            "Open generated file",
                            op(OpenGenerated(owner, index, folder)),
                            cx,
                        )
                        .underline(),
                    ),
                );
            }
            if !self.file.is_empty() && self.original != self.get("source") {
                pane = pane.child(self.link_button(
                    if self.yes("diff") {
                        "Hide changes"
                    } else {
                        "Show changes"
                    },
                    Toggle("diff".into()),
                    cx,
                ));
                if self.yes("diff") {
                    // The initial layout can also request the file picker.
                    // Use the new row bounds after the diff enters the list.
                    let reveal = self.panel.reveal_changes.replace(false);
                    if reveal {
                        self.panel.source_scroll.scroll_to_item(picker_row + 1);
                    }
                    pane = pane.child(self.changes(reveal, cx));
                }
            }
            if self.folder.is_empty() {
                if !self.file.is_empty() {
                    let dirty = self.get("source") != self.original;
                    pane = pane.child(
                        self.input("source", "File contents", "", 110., cx)
                            .h_auto()
                            .flex_1()
                            .min_h(px(if compact { 96. } else { 72. })),
                    );
                    if dirty {
                        pane = pane.child(
                            group()
                                .child(self.primary("Save file", Write, cx))
                                .child(self.link_button("Discard changes", Discard, cx)),
                        );
                    }
                }
                if let Some(chat) = self.data.chat() {
                    for (i, e) in chat.events.iter().enumerate().rev().filter(|(_, e)| {
                        e["result"]["folder"].is_string()
                            && matches!(e["action"]["tool"].as_str(), Some("code" | "fab_lab"))
                    }) {
                        let result = &e["result"];
                        let name = result["program"]["name"]
                            .as_str()
                            .or(result["definition"]["name"].as_str())
                            .unwrap_or("Program");
                        let file = result["program"]["filename"].as_str().unwrap_or("main.py");
                        pane = pane.child(
                            self.hit(format!("Open {name} {file}"), op(OpenProgram(i)), cx)
                                .px(px(6.))
                                .h(px(32.))
                                .flex_none()
                                .gap(px(6.))
                                .child(div().flex_1().truncate().child(name.to_owned()))
                                .child(self.label(file.to_owned())),
                        );
                    }
                }
                if !collapsed && self.file.is_empty() && self.data.connections.is_empty() {
                    pane = pane.child(empty_source());
                }
                for c in self
                    .data
                    .connections
                    .iter()
                    .filter(|c| c.folder_connection())
                {
                    pane =
                        pane.child(self.button(&c.name, Browse(c.id.clone(), String::new()), cx));
                }
            } else {
                if !self.file.is_empty() {
                    pane = pane.child(self.input("source", "File contents", "", 200., cx));
                    if self
                        .data
                        .connections
                        .iter()
                        .any(|c| c.id == self.folder && c.writable)
                        && self.get("source") != self.original
                    {
                        pane = pane.child(
                            group()
                                .child(self.primary("Save file", Write, cx))
                                .child(self.link_button("Discard changes", Discard, cx)),
                        );
                    }
                }
                for (name, is_dir) in &self.files {
                    let path = crate::paths::child(&self.path, name);
                    let cmd = if *is_dir {
                        Browse(self.folder.clone(), path)
                    } else {
                        Edit(self.folder.clone(), path)
                    };
                    pane = pane.child(
                        self.hit(name, cmd, cx)
                            .gap(px(10.))
                            .h(px(32.))
                            .flex_none()
                            .when(*is_dir, |d| d.child(self.symbol("folder-muted", 16.)))
                            .child(name.clone()),
                    );
                }
            }
            self.panel.code_pane.set(None);
            panel = panel
                .child(
                    col().flex_1().min_h_0().relative().child(pane).child(
                        self.scrollbar(&self.panel.source_scroll, cx)
                            .right(px(-12.)),
                    ),
                )
                .child(
                    row()
                        .flex_none()
                        .justify_center()
                        .h(px(16.))
                        .cursor(CursorStyle::ResizeUpDown)
                        .id("terminal-resize")
                        .map(|d| self.accessible_splitter(d, true, cx))
                        .child(div().absolute().w_full().h(px(1.)).bg(self.line()))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|a, e: &MouseDownEvent, _, cx| {
                                a.editor = Editor::new("#terminal-divider", 0);
                                a.begin_divider(logical(e.position.y), e.click_count);
                                cx.notify();
                            }),
                        )
                        .child(div().w(px(36.)).h(px(4.)).rounded_full().bg(
                            if self.editor.key == "#terminal-divider" {
                                rgb(0x1681dc)
                            } else {
                                self.muted()
                            },
                        )),
                );
            self.panel.code_pane.set(Some(CodePane::Terminal));
            let mut terminal = col()
                .id("terminal-pane")
                .track_scroll(&self.panel.terminal_scroll)
                .overflow_y_scroll()
                .flex_1()
                .min_h_0()
                .py(px(if compact { 3. } else { 7. }))
                .gap(px(if compact { 3. } else { 6. }));
            let mut tools = group()
                .child(bold("Terminal").text_size(px(14.)))
                .child(space());
            if let Some(t) = self.terminal.as_ref().filter(|t| t.has_shell()) {
                tools = tools.child(self.link_button(
                    if t.finished {
                        "Return to shell"
                    } else {
                        "Stop program"
                    },
                    StopTerminal,
                    cx,
                ));
            } else if self.terminal.as_ref().is_some_and(|t| !t.finished) {
                tools = tools.child(
                    self.hit("End terminal", StopTerminal, cx)
                        .h(px(28.))
                        .px(px(2.))
                        .text_size(px(13.))
                        .underline()
                        .child("End terminal"),
                );
            } else if self.local_terminal()
                || self
                    .data
                    .connections
                    .iter()
                    .any(|c| c.id == self.folder && c.shell)
            {
                tools = tools.child(self.button("Start terminal", StartTerminal, cx).h(px(28.)));
            }
            if self.terminal.is_none()
                && !self.local_terminal()
                && !self
                    .data
                    .connections
                    .iter()
                    .any(|c| c.id == self.folder && c.shell)
            {
                tools = tools.child(
                    self.label("Start terminal")
                        .h(px(28.))
                        .w(px(120.))
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .opacity(0.55)
                        .flex()
                        .justify_center()
                        .items_center()
                        .rounded(px(6.))
                        .border_1()
                        .border_color(self.line()),
                );
            }
            terminal = terminal.child(tools.flex_none());
            if let Some(t) = &self.terminal {
                let screen = t.parser.screen();
                let origin = t.selection.origin.clone();
                let background = self.surface();
                terminal = terminal
                    .child(
                        self.hit("Terminal input", FocusTerminal, cx)
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Terminal).when(self.panel.screen_reader, |d| {
                                    d.aria_value(screen.contents())
                                })
                            })
                            .flex_1()
                            .min_h(px(if t.finished { 0. } else { 48. }))
                            .items_start()
                            .overflow_hidden()
                            .bg(background)
                            .hover(move |s| s.bg(background))
                            .text_color(self.ink())
                            .relative()
                            .on_any_mouse_down(cx.listener(|app, e: &MouseDownEvent, w, cx| {
                                if let Some(t) = &mut app.terminal {
                                    match t.report_mouse(
                                        terminal_mouse::Action::Press(e.button),
                                        e.position,
                                        e.modifiers,
                                    ) {
                                        Ok(false) if e.button == MouseButton::Left => t.select(
                                            e.position,
                                            e.click_count,
                                            e.modifiers.shift,
                                            e.modifiers.alt,
                                        ),
                                        Ok(false) => return,
                                        Ok(true) => {}
                                        Err(err) => app.error = err,
                                    }
                                    app.focus.focus(w, cx);
                                    app.editor = widgets::Editor::new("terminal", 0);
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            }))
                            .on_mouse_move(cx.listener(|app, e: &MouseMoveEvent, _, cx| {
                                if let Some(t) = &mut app.terminal
                                    && let Err(err) = t.report_mouse(
                                        terminal_mouse::Action::Move(e.pressed_button),
                                        e.position,
                                        e.modifiers,
                                    )
                                {
                                    app.error = err;
                                    cx.notify();
                                }
                            }))
                            .map(|mut element| {
                                for button in
                                    [MouseButton::Left, MouseButton::Middle, MouseButton::Right]
                                {
                                    element = element
                                        .on_mouse_up(
                                            button,
                                            cx.listener(Self::release_terminal_mouse),
                                        )
                                        .on_mouse_up_out(
                                            button,
                                            cx.listener(Self::release_terminal_mouse),
                                        );
                                }
                                element
                            })
                            .font_family("Menlo")
                            .text_size(px(12.))
                            .line_height(px(16.))
                            .on_scroll(cx.listener(|app, e: &ScrollEvent, _, cx| {
                                if let Some(t) = &mut app.terminal {
                                    let change = t.wheel(logical(e.delta.pixel_delta(px(16.)).y));
                                    if change == 0 {
                                        cx.stop_propagation();
                                        return;
                                    }
                                    match t.report_mouse(
                                        terminal_mouse::Action::Wheel(change),
                                        e.position,
                                        e.modifiers,
                                    ) {
                                        Ok(false) => t.scroll(change),
                                        Ok(true) => {}
                                        Err(err) => app.error = err,
                                    }
                                    cx.stop_propagation();
                                    cx.notify();
                                }
                            }))
                            .child(
                                canvas(
                                    |_, _, _| (),
                                    move |bounds, _, _, _| origin.set(bounds.origin),
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .child(terminal::styled(
                                screen,
                                t.cursor(),
                                self.dark,
                                &t.selection,
                            ))
                            .when_some(t.cursor(), |d, caret| {
                                let mark = div().absolute();
                                let mark = match caret {
                                    terminal::Cursor::Block(..) => return d,
                                    terminal::Cursor::Bar(x, y) => mark
                                        .left(px(x))
                                        .top(px(y))
                                        .w(px(1.))
                                        .h(px(16.))
                                        .bg(self.ink()),
                                    terminal::Cursor::Underline(x, y, width) => mark
                                        .left(px(x))
                                        .top(px(y))
                                        .w(px(width))
                                        .h(px(2.))
                                        .bg(self.ink()),
                                    terminal::Cursor::Outline(x, y, width) => mark
                                        .left(px(x))
                                        .top(px(y))
                                        .w(px(width))
                                        .h(px(16.))
                                        .border_1()
                                        .border_color(self.ink()),
                                };
                                d.child(mark)
                            }),
                    )
                    .child(
                        div()
                            .id("terminal-status")
                            .flex_none()
                            .text_size(px(11.))
                            .line_height(px(13.))
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis_start()
                            .text_color(self.muted())
                            .when(!self.panel.behind_dialog, |d| {
                                d.role(Role::Status).aria_label(t.status.clone())
                            })
                            .child(t.status.clone()),
                    );
            }
            self.panel.code_pane.set(None);
            panel.child(
                col()
                    .relative()
                    .flex_none()
                    .h(px(terminal_height))
                    .child(terminal)
                    .child(
                        self.scrollbar(&self.panel.terminal_scroll, cx)
                            .right(px(-12.)),
                    ),
            )
        } else if self.showing_agents() {
            panel
        } else if self.view == View::Workspace
            && !self.data.pages.iter().any(|p| self.page_allowed(p))
        {
            panel.child(
                div()
                    .mt(px(if self.panel.narrow { 12. } else { 5. }))
                    .text_size(px(14.))
                    .line_height(px(22.4))
                    .child("No open page."),
            )
        } else {
            panel.child(self.page_view(width, cx))
        }
    }
    fn architecture(&self, compact: bool) -> Div {
        let pair = || {
            if compact {
                col().flex_none().gap(px(8.))
            } else {
                row().flex_none().items_stretch().gap(px(16.))
            }
        };
        let heading = |name: &'static str| bold(name).text_size(px(17.6)).line_height(px(21.));
        let card = |name: &'static str, summary: &'static str| {
            col()
                .when(!compact, |d| d.flex_1())
                .p(px(20.))
                .border_1()
                .border_color(self.line())
                .rounded(px(12.))
                .gap(px(10.))
                .child(heading(name))
                .child(summary)
        };
        let boundary = || {
            col()
                .border_t_1()
                .border_color(self.line())
                .pt(px(12.))
                .gap(px(6.))
        };
        let mut scope = boundary().text_size(px(14.4)).line_height(px(21.6));
        for (name, meaning) in [
            ("Context", "Reference text for chats in this project."),
            (
                "Memory",
                "Saved notes and preferences for chats in this project.",
            ),
        ] {
            scope = scope.child(
                row()
                    .items_start()
                    .gap(px(12.))
                    .child(bold(name).w(px(56.6875)).whitespace_nowrap().flex_none())
                    .child(div().flex_1().min_w_0().child(meaning)),
            );
        }
        let join = |reverse: bool| {
            let color = rgb(0x2985ff);
            let line = div()
                .bg(color)
                .w(px(1.))
                .h(px(if compact { 16. } else { 12. }));
            let mut d = col().items_center().flex_none();
            if compact {
                return d.child(line);
            }
            let branches = div()
                .w(relative(0.5))
                .h(px(16.))
                .border_color(color)
                .border_l_1()
                .border_r_1();
            d = if reverse {
                d.child(line).child(branches.border_t_1())
            } else {
                d.child(branches.border_b_1()).child(line)
            };
            d
        };
        let model = if self.data.model.is_empty() {
            "No model selected".to_owned()
        } else {
            self.data.model.clone()
        };
        col().flex_none().text_size(px(14.)).line_height(px(21.))
            .child(pair().child(card("Chats","A conversation in one project.").child(scope))
                .child(card("Agents","Run instructions on demand or on a schedule with selected tools and connections.").child(boundary().child("The model receives this agent’s instructions and results."))))
            .child(join(false))
            .child(col().flex_none().p(px(20.)).rounded(px(12.)).border_1().border_color(self.line()).bg(self.accent()).text_color(self.bg()).text_center()
                .child(heading("Selected model")).child(bold(model).text_size(px(16.)).line_height(px(18.)).mt(px(6.)))
                .child(div().mt(px(10.)).child("Chooses an action or returns an answer. Koala checks each action before it runs.")))
            .child(join(true))
            .child(pair().child(card("Tools","Perform a task on supplied input. Email Processor extracts facts from email text."))
                .child(card("Connections","Provide authorized access to mailboxes and file paths. Talk2Machine reads mail and sends authorized replies.")))
    }
    fn beside_workspace(&self, width: f32, mobile: bool, cx: &mut Context<Self>) -> Div {
        if self.showing_agents() {
            self.render_page(View::Agents, width, cx)
        } else {
            self.chat(width, mobile, cx)
        }
    }
    fn page_view(&self, width: f32, cx: &mut Context<Self>) -> Div {
        self.render_page(self.view, width, cx)
    }
    fn render_page(&self, kind: View, width: f32, cx: &mut Context<Self>) -> Div {
        let mut view = col().w_full().max_w(px(800.)).flex_none().gap(px(20.));
        let title = match kind {
            View::Settings | View::Model | View::Network => "Settings",
            View::Contexts | View::Evals => "",
            View::Agents => "Agents",
            View::Connections => "Connectors",
            View::Files => "Connected paths",
            View::Brand => "Custom branding",
            View::Tools => "Tools",
            View::Architecture => "Architecture",
            View::Roadmap => "Product roadmap",
            View::History => "Chat history",
            View::Activity => "Activity",

            View::Workspace => "Workspace",
            View::Page => "Web page",
            View::Chat => "Chat",
        };
        if !matches!(
            kind,
            View::Contexts
                | View::Evals
                | View::Connections
                | View::Tools
                | View::Agents
                | View::Page
                | View::Workspace
        ) {
            view = view.child(self.screen_title(title).mb(px(if self.panel.mobile {
                4.
            } else {
                8.
            })));
        }
        if matches!(kind, View::Settings | View::Model | View::Network) {
            view = view.child(self.settings_tabs(cx));
        }
        match kind {
            View::Settings => {
                view = view.child(
                    row()
                        .child(bold("Appearance").text_size(px(14.)))
                        .child(space())
                        .child(
                            self.combo(
                                "theme",
                                "",
                                &self.data.theme,
                                ["System", "Light", "Dark"]
                                    .map(|s| (s.into(), s.into()))
                                    .to_vec(),
                                cx,
                            )
                            .w(px(128.)),
                        ),
                );
                for group in [
                    vec![
                        ("Connectors", View::Connections, "plug"),
                        ("Custom branding", View::Brand, "mark"),
                        ("Tools", View::Tools, "tool"),
                    ],
                    vec![
                        ("Architecture", View::Architecture, "architecture"),
                        ("Product roadmap", View::Roadmap, "roadmap"),
                    ],
                ] {
                    let group_secondary = group[0].1 == View::Architecture;
                    let mut links = col()
                        .flex_none()
                        .border_1()
                        .border_color(self.line())
                        .rounded(px(10.));
                    for (n, (name, v, symbol)) in group.into_iter().enumerate() {
                        if v == View::Roadmap && !self.data.ext.legacy_memory.is_empty() {
                            links = links.child(
                                self.hit(
                                    "Shared memory archive",
                                    show(Layer::ArchiveMemory, ""),
                                    cx,
                                )
                                .h(px(54.))
                                .px(px(16.))
                                .gap(px(14.))
                                .border_t_1()
                                .border_color(self.line())
                                .child(self.symbol("folder-muted", 20.))
                                .child(bold("Shared memory archive"))
                                .child(space())
                                .child("›"),
                            );
                        }
                        links = links.child(
                            self.hit(name, Go(v), cx)
                                .rounded_none()
                                .h(px(54.))
                                .px(px(16.))
                                .gap(px(14.))
                                .when(n > 0, |d| d.border_t_1().border_color(self.line()))
                                .child(self.symbol(symbol, 20.))
                                .child(bold(name))
                                .child(space())
                                .child("›"),
                        );
                    }
                    view = view.child(links.when(group_secondary, |d| d.mt(px(-4.))));
                }
            }
            View::Model => view = view.child(self.models_page(width, cx)),
            View::Contexts | View::Evals => view = view.child(self.agent_list(cx)),
            View::Network => view = view.child(self.network(cx)),
            View::Brand => {
                view = view.child(
                    col()
                        .max_w(px(480.))
                        .gap(px(16.))
                        .child(self.field("brand", "App name", 44., cx).gap(px(11.)))
                        .child(self.brand_icon(96.))
                        .child(
                            bar()
                                .child(self.button("Choose logo", op(UploadLogo), cx).h(px(44.)))
                                .when(!self.data.ext.logo.is_empty(), |d| {
                                    d.child(self.link_button("Remove logo", op(ClearLogo), cx))
                                }),
                        )
                        .child(
                            bar()
                                .gap(px(12.))
                                .child(self.primary("Save", Save, cx).h(px(44.)))
                                .child(
                                    self.button("Reset to default", op(ResetBrand), cx)
                                        .h(px(44.)),
                                ),
                        ),
                );
            }
            View::Tools => view = view.child(self.catalog(cx)),
            View::Roadmap => {
                let table = |title: &'static str, entries: &[(&'static str, &'static str)]| {
                    let mut rows = col()
                        .flex_none()
                        .px(px(18.))
                        .border_1()
                        .rounded(px(12.))
                        .border_color(self.line());
                    for (index, &(name, text)) in entries.iter().enumerate() {
                        let label = bold(name);
                        let contents = div().min_w_0().child(text);
                        let item = if width <= 554. {
                            col().gap(px(2.)).child(label).child(contents)
                        } else {
                            row()
                                .items_start()
                                .child(label.w(relative(1. / 3.)).min_w(px(144.)).pr(px(16.)))
                                .child(contents.flex_1())
                        };
                        rows = rows.child(
                            item.flex_none()
                                .py(px(14.))
                                .text_size(px(16.))
                                .line_height(px(24.))
                                .when(index > 0, |d| d.border_t_1().border_color(self.line())),
                        );
                    }
                    col()
                        .flex_none()
                        .gap(px(10.))
                        .child(bold(title).text_size(px(17.6)).line_height(px(21.)))
                        .child(rows)
                };
                view = view.child(table("Proposed features",&[
                    (
                        "Model selection of chat actions",
                        "Let the model choose from all actions allowed in the chat. An inbox search should work even when another project tool is enabled.",
                    ),
                    (
                        "Model reasoning setting",
                        "Choose a reasoning mode supported by the selected model for chats and agents. Start with reasoning off, show when the model is thinking, and record the mode for each request.",
                    ),
                    (
                        "Evidence for an answer",
                        "Open the project note, email, or tool result that supports a specific answer.",
                    ),
                    (
                        "Context used for a request",
                        "Reserve room for the answer. Show which project sources and chat messages fit, what was left out, and why. Distinguish token estimates from measured counts.",
                    ),
                    (
                        "Native tool calls",
                        "Test one read-only tool with a model that supports typed tool calls. Compare it with the current JSON protocol and keep permission checks for both.",
                    ),
                    (
                        "Request inspector by conversation turn",
                        "Group model calls and tool results under the request that started them. Open the same view from an answer or an agent run. Align timestamps, durations, and token counts in each step.",
                    ),
                    (
                        "Agent goal results",
                        "Distinguish an action that failed from a completed action that did not meet the goal. Show the evidence for each result.",
                    ),
                    (
                        "Load run details on demand",
                        "Keep a short run summary with the chat. Store full records separately and load them when opened. Measure the effect on phone load times and workspace saves.",
                    ),
                    (
                        "Reasoning comparison",
                        "Run the same project tasks with reasoning on and off. Compare answer accuracy, tool choices, tokens, and response time.",
                    ),
                    (
                        "Agent templates",
                        "Create a new agent from a saved set of instructions, tools, and schedule.",
                    ),
                ]));
                view=view.child(table("Available",&[
                    (
                        "Project chats",
                        "Open a project to see its chats. Drag chats between projects or reorder projects.",
                    ),
                    (
                        "Context and memory",
                        "Save project references and preferences. Inspect the context sent with a chat request.",
                    ),
                    (
                        "Local models",
                        "Select a model, set its context length, and check memory use and response speed.",
                    ),
                    (
                        "Connections",
                        "Connect Gmail, Zoho, or Talk2Machine. Grant read or write access to selected file paths.",
                    ),
                    (
                        "Local tools",
                        "Create Python scripts, open them in VS Code, and choose which tools a chat can use.",
                    ),
                    (
                        "Website research",
                        "Search Google and save a page as Markdown.",
                    ),
                    (
                        "Scheduled agents",
                        "Set instructions, a schedule, and a completion condition. Review each run.",
                    ),
                    (
                        "Tool selection for custom agents",
                        "Choose reusable tools for each agent alongside its connections.",
                    ),
                    (
                        "Email processing",
                        "Turn a Talk2Machine email with the subject “Chat” into a project chat. Choose whether to send the model’s answer to the sender.",
                    ),
                    (
                        "Request inspection",
                        "Trace model, tool, and connection exchanges from a chat or an agent run.",
                    ),
                ]).mt(px(4.)));
            }
            View::Architecture => view = view.child(self.architecture(width <= 554.)),
            View::Connections if self.path_page() => view = view.child(self.project_paths_page(cx)),
            View::Connections if self.mail_detail() => view = view.child(self.account_page(cx)),
            View::Connections => view = view.child(self.connectors(cx)),
            View::Agents => view = view.child(self.agent_list(cx)),
            View::History | View::Activity => {
                if kind == View::History {
                    view = view.child(row().child(self.button(
                        "Import chat history…",
                        op(ChooseHistory),
                        cx,
                    )));
                }
                view = view.child(self.field("filter", "Search", 42., cx));
                for c in self.data.chats.iter().filter(|c| {
                    c.project != REFLECTION
                        && c.title
                            .to_lowercase()
                            .contains(&self.get("filter").to_lowercase())
                        && (kind == View::History || !c.events.is_empty())
                }) {
                    view = view.child(
                        self.card()
                            .child(
                                self.hit(c.title.clone(), Select(c.id.clone()), cx)
                                    .child(bold(c.title.clone())),
                            )
                            .child(self.label(c.date_label()))
                            .child(
                                group()
                                    .child(self.button(
                                        "Run details",
                                        show(Layer::Inspect, &c.id),
                                        cx,
                                    ))
                                    .child(self.button(
                                        if c.archived { "Unsettle" } else { "Settle" },
                                        if c.archived {
                                            Select(c.id.clone())
                                        } else {
                                            Archive(c.id.clone())
                                        },
                                        cx,
                                    )),
                            ),
                    );
                }
            }
            View::Workspace => {
                for p in self.data.pages.iter().filter(|p| self.page_allowed(p)) {
                    view = view.child(
                        self.card()
                            .child(
                                self.hit(p.title.clone(), SelectPage(p.id.clone()), cx)
                                    .child(bold(p.title.clone())),
                            )
                            .child(
                                group()
                                    .child(self.button("Open", SelectPage(p.id.clone()), cx))
                                    .when(!p.private_tree, |g| {
                                        g.child(self.button(
                                            "Edit",
                                            Open(Modal::Page, p.id.clone()),
                                            cx,
                                        ))
                                    }),
                            ),
                    );
                }
            }
            View::Page => {
                if let Some(p) = self.scoped_page(&self.page) {
                    view = view.child(bold(p.title.clone()));
                    if !p.private_tree {
                        view = view.child(
                            group()
                                .child(self.button("Edit", Open(Modal::Page, p.id.clone()), cx))
                                .child(self.button("Copy HTML", Copy(p.html.clone()), cx)),
                        );
                        view =
                            view.child(self.card().child(self.blocks(document::blocks(&p.html))));
                    }
                }
            }
            _ => {}
        }
        let auto_gutter = self.path_page() || kind == View::Tools && self.panel.section == "Groups";
        let scroll = self.panel.page_scroll.clone();
        let gutter = scroll.max_offset().y > px(0.);
        col()
            .relative()
            .flex_1()
            .on_children_prepainted(move |_, w, _| {
                if auto_gutter && gutter != (scroll.max_offset().y > px(0.)) {
                    w.request_animation_frame();
                }
            })
            .child(
                col()
                    .id(SharedString::from(format!("page-{:?}", kind)))
                    .track_scroll(&self.panel.page_scroll)
                    .flex_1()
                    .overflow_y_scroll()
                    .px(px(if self.panel.mobile && kind != View::Workspace {
                        18.
                    } else if width < 600. && kind != View::Agents {
                        14.
                    } else {
                        36.
                    }))
                    .when(
                        matches!(kind, View::Model | View::Roadmap)
                            || kind == View::Connections
                                && ((!self.mail_detail() && !self.path_page())
                                    || self.path_page() && gutter
                                    || self.get("mail_provider") == "Talk2Machine"
                                    || self.yes("ext_oauth"))
                            || kind == View::Tools && (self.panel.section != "Groups" || gutter)
                            || self.panel.mobile
                                && (kind == View::Architecture
                                    || kind == View::Agents
                                        && self.showing_agents()
                                        && self.view != View::Agents
                                        && !self.panel.agent_page.is_empty()),
                        |d| d.pr(px(if self.panel.mobile { 33. } else { 51. })),
                    )
                    .pt(px(if self.panel.mobile && kind != View::Workspace {
                        26.
                    } else if width < 600. && kind != View::Agents {
                        20.
                    } else {
                        40.
                    }))
                    .pb(px(
                        if kind == View::Connections && (self.mail_detail() || self.path_page()) {
                            // Each connector section ends with a 20 px margin in the
                            // settings scroller, including the final section.
                            if self.panel.mobile {
                                60.
                            } else if self.panel.viewport_width <= 900. {
                                68.
                            } else {
                                84.
                            }
                        } else {
                            64.
                        },
                    ))
                    .items_center()
                    .child(view),
            )
            .child(self.scrollbar(&self.panel.page_scroll, cx))
    }
    pub fn blocks(&self, blocks: Vec<(String, String)>) -> Div {
        let mut reader = col().gap(px(14.));
        for (tag, text) in blocks {
            reader = reader.child(match tag.as_str() {
                "h1" => bold(text).text_size(px(30.)),
                "h2" => bold(text).text_size(px(23.)),
                "h3" | "h4" => bold(text).text_size(px(18.)),
                "hr" => div().h(px(1.)).bg(self.line()),
                "li" => div().pl(px(14.)).child(format!("•   {text}")),
                "pre" => div()
                    .font_family("Menlo")
                    .text_size(px(13.))
                    .p(px(14.))
                    .bg(self.side())
                    .child(text),
                "blockquote" => div()
                    .border_l_2()
                    .border_color(self.line())
                    .pl(px(16.))
                    .italic()
                    .child(text),
                _ => div().line_height(px(25.)).child(text),
            });
        }
        reader
    }
    // Parent editors keep their fields and scroll handles while a child
    // is open. Compose them below the active modal, outside its focus order.
    fn editor_background(
        &mut self,
        index: usize,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use std::mem::swap;
        let exchange = |app: &mut Desktop| {
            let p = &mut app.parents[index];
            swap(app.modal.as_mut().unwrap(), &mut p.modal);
            swap(&mut app.editing, &mut p.id);
            swap(&mut app.form, &mut p.fields);
            swap(&mut app.editor, &mut p.editor);
            swap(&mut app.panel.section, &mut p.section);
            swap(&mut app.panel.wide_editor, &mut p.wide);
            swap(&mut app.panel.max, &mut p.max);
            swap(&mut app.panel.dialog_scroll, &mut p.dialog_scroll);
            swap(&mut app.panel.grant_scroll, &mut p.grant_scroll);
        };
        self.panel.behind_dialog = true;
        exchange(self);
        let m = self.modal.unwrap();
        let mut frame = div().absolute().inset_0().id(("parent-editor", index));
        if m == Modal::Project && self.panel.section == "Manage connections" {
            frame = frame.child(self.project_under_picker(width, height, cx));
        }
        let background = frame.child(self.dialog(m, width, height, cx));
        exchange(self);
        background
    }
    fn project_under_picker(&mut self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let section = std::mem::take(&mut self.panel.section);
        self.panel.behind_dialog = true;
        let background = self.dialog(Modal::Project, width, height, cx);
        self.panel.section = section;
        background
    }
    fn dialog(&self, m: Modal, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        if m == Modal::Demo {
            return self.playback(width, height, cx);
        }
        if m == Modal::Delete {
            return self.removal_dialog(width, height, cx);
        }
        if m == Modal::Project && self.panel.section == "Manage connections" {
            return self.project_connections_dialog(width, height, cx);
        }
        if m == Modal::Chat && !self.yes("rename_chat") {
            return self.chat_actions(width, height, cx);
        }
        let exists = self.data.agents.iter().any(|v| v.id == self.editing)
            || self.data.projects.iter().any(|v| v.id == self.editing)
            || self.data.configured(&self.editing).is_some()
            || self.data.pages.iter().any(|v| v.id == self.editing);
        let tool = m == Modal::Tool;
        let tool_title = format!(
            "Edit {}",
            self.data
                .identity(&self.editing)
                .map(|s| s.name)
                .unwrap_or_else(|| tool_name(&self.editing).to_owned())
        );
        let saved_title = self
            .data
            .configured(&self.editing)
            .map(|c| format!("Edit {}", c.name));
        let title = match m {
            Modal::Agent => {
                if exists {
                    "Agent Settings"
                } else {
                    "New agent"
                }
            }
            Modal::Chat => "Rename chat",
            Modal::Project => {
                if !self.panel.section.is_empty() {
                    self.panel.section.as_str()
                } else if exists {
                    "Edit project"
                } else {
                    "New project"
                }
            }
            Modal::Connection => saved_title.as_deref().unwrap_or("New project connection"),
            Modal::Page => {
                if exists {
                    "Edit page"
                } else {
                    "New page"
                }
            }
            Modal::Demo => "Computer Use demo",
            Modal::Tool => &tool_title,
            Modal::Delete => "Remove this item?",
        };
        let connection = m == Modal::Connection;
        let short_connection = connection
            && matches!(
                self.get("connection_type"),
                "Local model API" | "YouTube API"
            )
            && height >= 680.;
        let google = m == Modal::Tool && self.editing == "search";
        let scroll = self.panel.dialog_scroll.clone();
        let auto_gutter = tool && !google;
        let gutter = if short_connection || auto_gutter && scroll.max_offset().y <= px(0.) {
            0.
        } else {
            15.
        };
        let project_editor = m == Modal::Project && self.panel.section.is_empty();
        let yaml_panel = m == Modal::Agent && self.yaml;
        let resizable = connection || project_editor || tool;
        let max = resizable && self.panel.max;
        let wide = resizable && self.panel.wide_editor;
        let scroll_all = google && !max && !wide;
        // The normal tool form scrolls under its action bar. Reserve the
        // bottom margin inside the scroll content so the last field clears
        // the bar. Moving the bar never changes the viewport height.
        let normal_tool = auto_gutter && !wide && !max;
        let bottom_pad = px(if !normal_tool {
            0.
        } else if width <= 600. {
            20.
        } else {
            28.
        });
        let footer_offset = footer_lift(&scroll, bottom_pad);
        let mut frame = col()
            .relative()
            .w(px((width
                - if max {
                    0.
                } else if connection || google || width > 600. {
                    32.
                } else {
                    20.
                })
            .min(if max {
                width
            } else if wide {
                960.
            } else if google {
                580.
            } else if tool && self.editing == "search_engine" {
                760.
            } else if tool {
                460.
            } else if connection {
                680.
            } else if m == Modal::Project {
                560.
            } else if m == Modal::Agent {
                660.
            } else if m == Modal::Page {
                820.
            } else {
                620.
            })))
            .max_h(px(height
                - if max {
                    0.
                } else if width <= 600. {
                    24.
                } else if m == Modal::Agent || connection || tool {
                    48.
                } else {
                    40.
                }))
            .bg(self.surface())
            .rounded(px(if max {
                0.
            } else if width <= 600. {
                13.
            } else {
                16.
            }))
            .when(max || wide, |d| {
                d.h(px(if max {
                    height
                } else {
                    (height - 48.).min(860.)
                }))
            })
            .when(!max, |d| d.shadow(self.dialog_shadow()))
            .p(px(if connection || m == Modal::Agent || tool {
                if width <= 600. { 21. } else { 29. }
            } else {
                20.
            }))
            .when(
                matches!(
                    m,
                    Modal::Agent | Modal::Project | Modal::Connection | Modal::Tool
                ),
                |d| d.pb(px(12.)),
            )
            .when(auto_gutter, |d| d.pb(px(13.)))
            .when(yaml_panel, |d| {
                d.pb(px(if width <= 600. { 32. } else { 40. }))
            })
            .when(connection, |d| {
                d.pb(px(if short_connection {
                    if width <= 600. { 33. } else { 41. }
                } else if width <= 600. {
                    5.
                } else {
                    13.
                }))
            })
            .when(project_editor && !max, |d| {
                d.px(px(21.)).pt(px(15.)).pb(px(13.)).rounded(px(12.))
            })
            .when(project_editor && !max, |d| {
                d.max_h(px((height - 48.).max(1.)))
            })
            .when(project_editor && max, |d| d.pt(px(14.)).pb(px(60.)))
            .gap(px(if m == Modal::Project { 20. } else { 16. }));
        let heading = row()
            .flex_none()
            .when(m == Modal::Agent && !yaml_panel, |d| d.pr(px(15.)))
            .when(m == Modal::Project, |d| {
                d.pb(px(14.))
                    .mx(px(-20.))
                    .pl(px(20.))
                    .pr(px(20.))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(self.line())
            })
            .when(connection || tool, |d| {
                d.pr(px(gutter))
                    .min_h(px(if connection && width < 600. { 48. } else { 40. }))
                    .mb(px(if width < 600. { 4. } else { 8. }))
            })
            .child(
                bold(if connection && !exists && width <= 430. {
                    title.replace("project connection", "project\nconnection")
                } else {
                    title.to_owned()
                })
                .when(connection || tool, |d| {
                    d.flex_1().min_w_0().line_height(px(24.))
                })
                .when(tool || connection && exists, |d| d.mr(px(16.)))
                // Leave room for the wider advances of untracked native glyphs.
                .text_size(px(if m == Modal::Project {
                    17.
                } else if width <= 600. {
                    20.
                } else {
                    21.
                }))
                .font_weight(FontWeight(650.)),
            )
            .when(!connection && !tool, |d| d.child(space()))
            .when(connection || tool, |d| {
                d.child(
                    row()
                        .gap(px(4.))
                        .flex_none()
                        .child(self.size_button(
                            if google {
                                "Google Search editor"
                            } else if tool {
                                "tool editor"
                            } else {
                                "connection editor"
                            },
                            false,
                            self.panel.wide_editor,
                            self.panel.max,
                            cx,
                        ))
                        .child(self.size_button(
                            if google {
                                "Google Search editor"
                            } else if tool {
                                "tool editor"
                            } else {
                                "connection editor"
                            },
                            true,
                            self.panel.wide_editor,
                            self.panel.max,
                            cx,
                        ))
                        .child(
                            self.hit(
                                if google {
                                    "Close Google Search editor"
                                } else if tool {
                                    "Close tool editor"
                                } else {
                                    "Close connection editor"
                                },
                                Close,
                                cx,
                            )
                            .size(px(40.))
                            .justify_center()
                            .child(self.mark(Mark::Close, 20.)),
                        ),
                )
            })
            .when(project_editor, |d| {
                d.child(self.size_button(
                    "project editor",
                    false,
                    self.panel.wide_editor,
                    self.panel.max,
                    cx,
                ))
                .child(self.size_button(
                    "project editor",
                    true,
                    self.panel.wide_editor,
                    self.panel.max,
                    cx,
                ))
            })
            .when(!connection && !tool, |d| {
                d.child(
                    self.hit(
                        match m {
                            Modal::Agent => "Close agent editor".to_owned(),
                            Modal::Project => "Close project editor".to_owned(),
                            _ => format!("Close {title}"),
                        },
                        Close,
                        cx,
                    )
                    .text_size(px(20.))
                    .size(px(40.))
                    .justify_center()
                    .child(self.mark(Mark::Close, 20.)),
                )
            });
        let mut body = col()
            .gap(px(if connection { 12. } else { 16. }))
            .when(connection, |d| d.line_height(px(16.)))
            .flex_none();
        let agent_scroll = m == Modal::Agent && !yaml_panel;
        let mut agent_top = None;
        let scrolling_header = if agent_scroll {
            frame = frame.pt(px(0.));
            agent_top = Some(
                col()
                    .flex_none()
                    .pt(px(if width <= 600. { 21. } else { 29. }))
                    .gap(px(16.))
                    .child(heading.pr(px(0.))),
            );
            None
        } else if scroll_all {
            Some(heading)
        } else if tool && !max && !wide {
            // Standard tool editors scroll the title with the fields.
            // Keep the footer outside that viewport for Save and Cancel.
            frame = frame.pt(px(0.));
            body = body
                .pt(px(if width <= 600. { 21. } else { 29. }))
                .child(heading.pr(px(0.)));
            None
        } else {
            frame = frame.child(heading);
            None
        };
        let mut actions = group().flex_none().when(
            matches!(m, Modal::Agent | Modal::Project | Modal::Connection) || tool && !google,
            |d| {
                d.pt(px(12.))
                    .border_t_1()
                    .border_color(self.line())
                    .when(project_editor, |d| d.mx(px(-20.)).px(px(20.)).mt(px(4.)))
            },
        );
        if m == Modal::Agent {
            let mut tabs = row()
                .id("agent-editor-tabs")
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::TabList).aria_label("Agent settings")
                })
                .mr(px(if yaml_panel { 0. } else { 15. }))
                .mt(px(if width <= 600. { 4. } else { 8. }))
                .gap(px(20.))
                .flex_none()
                .border_b_1()
                .border_color(self.line());
            for (name, active) in [("Form", !self.yaml), ("YAML", self.yaml)] {
                let button = self
                    .tab_button(
                        name,
                        if active {
                            Choose("form".into(), String::new())
                        } else {
                            TabYaml
                        },
                        format!("#agent-tab/{name}"),
                        cx,
                    )
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Tab).aria_selected(active)
                    })
                    .h(px(36.))
                    .text_size(px(16.))
                    .text_color(if active { self.ink() } else { self.muted() })
                    .px(px(2.))
                    .rounded_none()
                    .when(active, |d| {
                        d.border_b_2()
                            .border_color(self.ink())
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .child(name);
                tabs = tabs.child(button);
            }
            if let Some(header) = agent_top.take() {
                agent_top = Some(header.child(tabs.mr(px(0.))));
            } else {
                frame = frame.child(tabs);
            }
        }
        if m == Modal::Agent && self.yaml {
            body = body.pt(px(2.)).child(self.input(
                "yaml",
                "Agent settings YAML",
                "",
                (height * 0.52).max(180.),
                cx,
            ));
        } else {
            if !matches!(
                m,
                Modal::Tool | Modal::Delete | Modal::Agent | Modal::Project
            ) {
                body =
                    body.child(self.field("name", "Name", if connection { 44. } else { 42. }, cx));
            }
            match m {
                Modal::Project => {
                    body = self.project_form(width, cx);
                }
                Modal::Chat => {
                    if self
                        .data
                        .chats
                        .iter()
                        .any(|c| c.id == self.editing && !c.agent.is_empty())
                    {
                        actions = actions.child(self.link_button(
                            "Settle run",
                            Archive(self.editing.clone()),
                            cx,
                        ));
                    }
                }
                Modal::Connection => {
                    if exists {
                        body = body.child(
                            col()
                                .gap(px(6.))
                                .child(bold("Type").text_size(px(13.)))
                                .child(
                                    row()
                                        .flex_none()
                                        .h(px(45.))
                                        .px(px(13.))
                                        .rounded(px(6.))
                                        .border_1()
                                        .border_color(self.control_line())
                                        .text_color(self.muted())
                                        .child(self.get("connection_type").to_string())
                                        .child(space())
                                        .child("⌄"),
                                ),
                        );
                    } else {
                        body = body.child(self.dropdown(
                            "connection_type",
                            "Type",
                            &[
                                "Project Files",
                                "Execution",
                                "Repository",
                                "YouTube API",
                                "OpenAI API (disabled)",
                                "Local model API",
                                "Cloudflare Pages",
                            ],
                            cx,
                        ));
                    }
                    if matches!(self.get("connection_type"), "Execution" | "Repository") {
                        body = body.child(self.execution_form(width < 600., cx));
                    } else if self.get("connection_type") == "Local model API" {
                        body = body.child(
                            self.connection_fields("Local model API")
                                .child(self.field("local_endpoint", "API URL", 44., cx))
                                .child(self.field("password", "API key", 44., cx)),
                        );
                    } else if self.get("connection_type") == "YouTube API" {
                        body=body.child(self.connection_group("YouTube API")
                            .child(self.field("password","API key",44.,cx))
                            .child(self.service_link("Enable YouTube Data API v3","https://console.cloud.google.com/apis/library/youtube.googleapis.com",cx)));
                    } else if self.get("connection_type") == "Cloudflare Pages" {
                        body = body.child(
                            self.connection_fields("Cloudflare Pages")
                                .child(self.field("cf_account", "Account ID", 44., cx))
                                .child(self.field("cf_project", "Pages project", 44., cx))
                                .child(self.field("cf_branch", "Branch", 44., cx))
                                .child(self.field("password", "API token", 44., cx))
                                .child(self.service_link(
                                    "Manage API tokens",
                                    "https://dash.cloudflare.com/profile/api-tokens",
                                    cx,
                                )),
                        );
                        for (_, _, r) in self
                            .data
                            .handoffs(None)
                            .filter(|(_, _, r)| r["connectionId"] == self.editing)
                        {
                            if let Some(key) = r["id"].as_str() {
                                body = body.child(
                                    bar()
                                        .child(
                                            bold(
                                                r["title"].as_str().unwrap_or_default().to_string(),
                                            )
                                            .flex_1(),
                                        )
                                        .child(self.label(publish::status_label(&r)))
                                        .child(self.button(
                                            "Review public posts",
                                            show(Layer::Publishing, key),
                                            cx,
                                        )),
                                );
                            }
                        }
                    } else {
                        body = body
                            .child(
                                self.connection_fields("Paths")
                                    .child(self.field("folder", "Project folder", 44., cx))
                                    .child(self.field(
                                        "readable",
                                        "Readable paths (one per line)",
                                        if width < 600. { 103. } else { 93. },
                                        cx,
                                    ))
                                    .child(self.field(
                                        "write_paths",
                                        "Writable paths (one per line)",
                                        if width < 600. { 103. } else { 93. },
                                        cx,
                                    ))
                                    .child(self.field(
                                        "immutable",
                                        "Immutable source paths (one per line)",
                                        if width < 600. { 77. } else { 71. },
                                        cx,
                                    )),
                            )
                            .child(group().child(self.button("Choose folder", PickFolder, cx)))
                            .child(self.field(
                                "check_command",
                                "Project Checks executable",
                                44.,
                                cx,
                            ))
                            .child(self.field(
                                "check_args",
                                "Check arguments (one per line)",
                                84.,
                                cx,
                            ))
                            .child(self.field(
                                "check_outputs",
                                "Check output paths (one per line)",
                                84.,
                                cx,
                            ))
                            .child(self.check(
                                "auto_save_files",
                                "Allow Project Files to save without review",
                                self.yes("auto_save_files"),
                                cx,
                            ))
                            .child(self.check(
                                "shell",
                                "Allow a local terminal with full user access",
                                self.yes("shell"),
                                cx,
                            ))
                            .child(self.check(
                                "releases",
                                "Allow local release drafts",
                                self.yes("releases"),
                                cx,
                            ));
                        if self.yes("releases") {
                            body = body
                                .child(self.check(
                                    "draft_pages",
                                    "Allow HTML pages in release drafts",
                                    self.yes("draft_pages"),
                                    cx,
                                ))
                                .child(self.check(
                                    "draft_files",
                                    "Allow Project Files edits in release drafts",
                                    self.yes("draft_files"),
                                    cx,
                                ))
                                .child(self.field("report", "Report path", 44., cx))
                                .child(self.field("manifest", "Manifest path", 44., cx));
                        }
                    }
                    body = body.child(
                        self.check(
                            "connection_enabled",
                            "Enabled",
                            self.yes("connection_enabled"),
                            cx,
                        )
                        .h(px(44.))
                        .mt(px(4.))
                        .mb(px(24.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .gap(px(10.)),
                    );
                }
                Modal::Agent => {
                    body = agent_top
                        .take()
                        .unwrap_or_else(col)
                        .child(self.agent_form(width <= 600., cx));
                }
                Modal::Page => {
                    body = body.child(self.field("html", "HTML", (height - 350.).max(150.), cx));
                }
                Modal::Tool if google => {
                    body = self.google_form(width <= 480., cx);
                    actions = row().flex_none().flex_wrap().gap(px(6.)).child(
                        self.button(
                            "Restore defaults",
                            Choose("google_defaults".into(), String::new()),
                            cx,
                        )
                        .h(px(44.))
                        .w(px(if width <= 600. { 129. } else { 137. }))
                        .px(px(8.))
                        .justify_center()
                        .text_size(px(13.))
                        .font_weight(FontWeight::SEMIBOLD),
                    );
                }
                Modal::Tool => {
                    body = body
                        .line_height(px(16.))
                        .child(self.field("name", "Name", 44., cx))
                        .child(self.tool_id(&self.editing, cx))
                        .child(self.field("summary", "Seven-word summary", 44., cx))
                        .child(self.field(
                            "tool_description",
                            "When to use this tool",
                            if self.panel.mobile { 103. } else { 93. },
                            cx,
                        ));
                    if self.editing == "save_page" {
                        body = body.child(self.dropdown(
                            "page_mode",
                            "Time limit",
                            &["Set limit", "No limit"],
                            cx,
                        ));
                        if self.get("page_mode") == "Set limit" {
                            body = body.child(self.field(
                                "page_timeout",
                                "Timeout (seconds)",
                                44.,
                                cx,
                            ));
                        }
                    }
                    if self.editing == "email_processor" {
                        body = body.child(self.field(
                            "email_instructions",
                            "Processing instructions",
                            if self.panel.mobile { 103. } else { 93. },
                            cx,
                        ));
                    }
                    if self.editing == "search_engine" {
                        body = body.child(self.engine_table(height, cx)).child(self.field(
                            "limit",
                            "Results per search",
                            44.,
                            cx,
                        ));
                    }
                    if self.editing != "save_page" {
                        body = body.child(self.field("tool_seconds", "Timeout (seconds)", 44., cx));
                    }
                    if self.editing == "computer" {
                        body = body.child(group().child(self.button(
                            "Demo",
                            Open(Modal::Demo, String::new()),
                            cx,
                        )));
                    }
                }
                _ => {}
            }
        }
        if exists
            && m == Modal::Agent
            && self
                .data
                .agents
                .iter()
                .any(|a| a.id == self.editing && a.settings.kind == "Research")
        {
            actions = actions.child(
                self.button("Family tree", show(Layer::Tree, &self.editing), cx)
                    .h(px(44.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
                    .px(px(if width <= 600. { 12. } else { 16. })),
            );
        }
        if exists && m == Modal::Agent {
            actions = actions
                .child(
                    self.button("Contexts", op(EditContexts), cx)
                        .h(px(44.))
                        .text_size(px(13.))
                        .font_weight(FontWeight(525.))
                        .px(px(if width <= 600. { 12. } else { 16. })),
                )
                .child(
                    self.button("Research database", show(Layer::Library, &self.editing), cx)
                        .h(px(44.))
                        .text_size(px(13.))
                        .font_weight(FontWeight(525.))
                        .px(px(if width <= 600. { 12. } else { 16. })),
                );
        }
        if exists
            && m != Modal::Delete
            && (m != Modal::Chat
                || self
                    .data
                    .chats
                    .iter()
                    .any(|c| c.id == self.editing && !c.agent.is_empty()))
        {
            if m == Modal::Agent {
                actions = actions
                    .child(
                        self.button("Delete agent", Remove, cx)
                            .font_weight(FontWeight(525.))
                            .h(px(44.))
                            .text_size(px(13.))
                            .px(px(if width <= 600. { 12. } else { 16. }))
                            .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 })),
                    )
                    .child(space());
            } else if project_editor {
                actions = actions.child(
                    self.button("Remove project", Remove, cx)
                        .h(px(44.))
                        .px(px(16.))
                        .text_size(px(13.))
                        .font_weight(FontWeight(525.))
                        .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 })),
                );
            } else if connection {
                actions = actions.child(
                    self.button("Disconnect", Remove, cx)
                        .mr(auto())
                        .h(px(44.))
                        .px(px(if width <= 600. { 12. } else { 16. }))
                        .font_weight(FontWeight(525.))
                        .text_size(px(13.))
                        .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 })),
                );
            } else {
                actions = actions.child(self.link_button("Remove", Remove, cx));
            }
        }
        let action_gap = px(if !project_editor && width <= 600. {
            6.
        } else {
            8.
        });
        let cancel = self
            .button("Cancel", Close, cx)
            .when(project_editor, |d| {
                d.h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
            })
            .when(m == Modal::Agent || connection || tool, |d| {
                d.h(px(44.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
                    .w(px(if width <= 600. { 69. } else { 77. }))
            });
        let save = if m == Modal::Delete {
            self.primary("Remove", Remove, cx)
        } else if m == Modal::Agent && self.needs_file_selection() {
            row()
                .id("agent-save-unavailable")
                .role(Role::Button)
                .aria_label("Save unavailable. Select a file path or clear File paths.")
                .flex_none()
                .justify_center()
                .rounded(px(8.))
                .h(px(44.))
                .w(px(if width <= 600. { 56. } else { 64. }))
                .bg(self.accent())
                .text_color(self.bg())
                .opacity(0.5)
                .text_size(px(13.))
                .font_weight(FontWeight(525.))
                .child("Save")
        } else {
            self.primary(
                if tool {
                    "Save tool"
                } else if connection {
                    "Save connection"
                } else {
                    "Save"
                },
                Save,
                cx,
            )
            .when(project_editor, |d| {
                d.h(px(44.))
                    .px(px(16.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
            })
            .when(m == Modal::Agent, |d| {
                d.h(px(44.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
                    .w(px(if width <= 600. { 56. } else { 64. }))
            })
            .when(connection || tool, |d| {
                d.h(px(44.))
                    .text_size(px(13.))
                    .font_weight(FontWeight(525.))
                    .px(px(if width <= 600. { 12. } else { 16. }))
            })
        };
        if connection || m == Modal::Agent {
            actions = actions
                .justify_end()
                .gap(action_gap)
                .when(!yaml_panel, |d| d.mr(px(gutter)))
                .when(yaml_panel, |d| d.mt(px(8.)))
                .child(cancel)
                .child(save);
        } else {
            let save_actions = row().gap(action_gap).flex_none().child(cancel).child(save);
            actions = actions
                .when(!project_editor, |d| d.child(space()))
                .when(project_editor, |d| d.gap(px(12.)).justify_end())
                .child(if project_editor {
                    row()
                        .min_w(px(152.))
                        .flex_1()
                        .justify_end()
                        .child(save_actions)
                } else {
                    save_actions
                })
                .when(tool, |d| d.mr(px(gutter)));
        }
        if m == Modal::Project && !self.panel.section.is_empty() {
            actions =
                bar()
                    .child(space())
                    .child(self.primary("Done", op(Section(String::new())), cx));
        }
        if normal_tool {
            body = body.pb(bottom_pad + px(24.));
            actions = actions.relative().bottom(footer_offset).bg(self.surface());
        }
        if let Some(heading) = scrolling_header {
            let pad = if width <= 600. { 21. } else { 29. };
            let content = col()
                .id("google-editor")
                .track_scroll(&self.panel.dialog_scroll)
                .overflow_y_scroll()
                .min_h_0()
                .p(px(pad))
                .child(heading)
                .child(body.pr(px(gutter)).mt(px(16.)))
                .when(!self.error.is_empty(), |d| d.child(self.problem()))
                .child(actions.mt(px(24.)));
            return row()
                .absolute()
                .inset_0()
                .occlude()
                .justify_center()
                .bg(self.overlay_color())
                .child(
                    frame
                        .p_0()
                        .id("editor-dialog")
                        .when(!self.panel.behind_dialog, |d| {
                            d.role(Role::Dialog).aria_label(title.to_owned())
                        })
                        .child(content)
                        .child(self.scrollbar(&self.panel.dialog_scroll, cx).right(px(2.))),
                );
        }
        frame = frame.child(
            col()
                .relative()
                .flex_shrink(1.)
                .on_children_prepainted(move |_, w, _| {
                    if footer_offset != footer_lift(&scroll, bottom_pad)
                        || auto_gutter && (gutter > 0.) != (scroll.max_offset().y > px(0.))
                    {
                        w.request_animation_frame();
                    }
                })
                .when(
                    connection || google || m == Modal::Agent && !yaml_panel,
                    |d| d.mb(px(-15.)),
                )
                .when(auto_gutter, |d| d.mb(px(-16.)))
                .when(max || wide, |d| d.flex_1().min_h_0())
                .child(
                    col()
                        .id(SharedString::from(format!("dialog-{m:?}-{}", self.yaml)))
                        .track_scroll(&self.panel.dialog_scroll)
                        .when(
                            project_editor
                                && (max
                                    || wide
                                    || self.yes("show_context")
                                    || self.yes("show_memory")
                                    || self.yes("show_groups")
                                    || self.panel.dialog_scroll.max_offset().y > px(0.)),
                            |d| d.pr(px(15.)),
                        )
                        .when(
                            (m == Modal::Agent && !yaml_panel) || connection || tool,
                            |d| d.pr(px(gutter)),
                        )
                        .overflow_y_scroll()
                        .flex_shrink(1.)
                        .child(body),
                )
                .when(
                    !matches!(m, Modal::Connection | Modal::Agent | Modal::Tool),
                    |d| {
                        d.child(
                            self.scrollbar(&self.panel.dialog_scroll, cx)
                                .when(project_editor, |d| {
                                    d.right(px(-19.)).top(px(-20.)).bottom(px(-24.))
                                }),
                        )
                    },
                ),
        );
        if m == Modal::Agent
            && let Ok(agent) = self.agent()
            && agent.policy.reply_to_chat
            && let Ok(account) = automatic::account(&agent.policy, &self.data)
            && !self
                .data
                .ext
                .automatic
                .get(&agent.id)
                .is_some_and(|rule| rule.matches(account))
        {
            let key = format!("confirm_replies/{}", account.id);
            frame = frame.child(
                self.check(
                    &key,
                    &format!(
                        "Send model replies without review{}{}",
                        if width <= 600. { "\n" } else { " · " },
                        account.email
                    ),
                    self.yes(&key),
                    cx,
                )
                .flex_none()
                .py(px(4.)),
            );
        }
        if !self.error.is_empty() {
            frame = frame.child(self.problem());
        }
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                frame
                    .child(actions)
                    .id("editor-dialog")
                    .when(!self.panel.behind_dialog, |d| {
                        d.role(Role::Dialog).aria_label(title.to_owned())
                    })
                    .when(
                        matches!(m, Modal::Connection | Modal::Agent | Modal::Tool),
                        |d| d.child(self.scrollbar(&self.panel.dialog_scroll, cx).right(px(2.))),
                    ),
            )
    }
    pub fn problem(&self) -> Div {
        div()
            .flex_none()
            .px(px(16.))
            .py(px(8.))
            .bg(rgb(0xffefeb))
            .text_color(rgb(0x982517))
            .child(self.error.clone())
    }
    #[cfg(feature = "snapshots")]
    pub fn snapshot_route(&mut self, cx: &mut Context<Self>) {
        let mut v = std::env::var("BB_VIEW").unwrap_or_default();
        self.data.theme = if let Some(route) = v.strip_prefix("dark-") {
            v = route.to_string();
            "Dark".into()
        } else {
            "Light".into()
        };
        if matches!(
            v.as_str(),
            "architecture"
                | "roadmap"
                | "connections"
                | "tools"
                | "tools-computer"
                | "branding"
                | "script"
                | "tooltype"
                | "python"
                | "python-markdown"
                | "groups"
                | "group"
        ) {
            self.go(View::Settings);
        }
        match v.as_str() {
            "flow-limit" | "flow-empty-error" => {
                self.data.new_chat(String::new(), String::new());
                let c = &mut self.data.chats[0];
                let run = if v == "flow-limit" {
                    json!({"status":"failed","error":"The model did not complete the tool request.","exchanges":[{"kind":"Model","request":{"body":{"model":"local"}},"response":{"events":[{"done":false},{"done":true,"done_reason":"length"}]}}]})
                } else {
                    json!({"status":"failed","error":"Run time limit reached after 1 minute.","exchanges":[]})
                };
                c.events = vec![json!({"scope":"legacy","historicalRun":run})];
                self.go(View::Chat);
                self.dispatch(op(Show(Layer::Flow, self.data.current.clone())), cx);
            }
            "imported-limit" | "stream-limit" => {
                self.data.new_chat(String::new(), String::new());
                let c = &mut self.data.chats[0];
                c.messages
                    .push(Message::new("user", "Review the plan.".into()));
                let reason = crate::engine::incomplete("length");
                let frames = json!([{"done":false},{"done":true,"done_reason":"length"}]);
                if v == "imported-limit" {
                    c.events = vec![
                        json!({"scope":"legacy","historicalRun":{"error":reason,"exchanges":[{"kind":"Model","request":{"body":{"model":"local"}},"response":{"events":frames}}]}}),
                    ];
                    self.go(View::Chat);
                    self.dispatch(op(Show(Layer::Flow, self.data.current.clone())), cx);
                    self.dispatch(op(Detail(0, "error".into())), cx);
                } else {
                    c.events = vec![
                        json!({"request":{"model":"local"}}),
                        json!({"modelStream":{"count":2,"omitted":0,"events":frames}}),
                        json!({"response":"Partial answer."}),
                        json!({"error":reason,"failure":{"source":"done_reason","reason":reason}}),
                    ];
                    c.error = reason.into();
                    self.go(View::Chat);
                    self.dispatch(op(ShowFailure(self.data.current.clone(), false)), cx);
                }
            }
            "chat-failure" | "failed-turn" | "failure-json" => {
                self.data.new_chat(String::new(), String::new());
                let c = &mut self.data.chats[0];
                c.messages
                    .push(Message::new("user", "Review the plan.".into()));
                c.error = "The model returned an invalid action.".into();
                c.events = vec![
                    json!({"request":{"model":"local"}}),
                    json!({"response":"Incomplete action"}),
                    json!({"error":c.error}),
                ];
                self.go(View::Chat);
                if v != "chat-failure" {
                    self.dispatch(
                        op(ShowFailure(self.data.current.clone(), v == "failed-turn")),
                        cx,
                    );
                }
            }
            "save-failed" | "save-restore" => {
                self.recovery.failure = "Disk full.".into();
                self.recovery.confirm = v == "save-restore";
                self.dirty = true;
            }
            "offline" | "online-empty" | "offline-settings" => {
                let ticket = self.health.begin(&self.data.server);
                let reply = if v == "online-empty" {
                    Ok(vec![])
                } else {
                    self.data.model = "demo".into();
                    Err("Server unavailable".into())
                };
                let _ = self.health.complete(&mut self.data, ticket, reply, false);
                if v == "offline-settings" {
                    self.go(View::Model);
                    self.sample_stats_failure();
                }
            }
            "dictation" => {
                self.data.model = "local-preview:latest".into();
                self.put("prompt", "Review the latest draft");
                self.show_listening("prompt");
            }
            "dictate-instructions" => {
                self.open(Modal::Agent, String::new());
                self.put("instructions", "Review the new records");
                self.show_listening("instructions");
            }
            "multiline" | "long-prompt" | "connected-chat" => {
                self.data.model = "local-preview:latest".into();
                if v != "connected-chat" {
                    let draft = if v == "multiline" {
                        "Review the current draft.\nKeep the title.\nList the changes.".into()
                    } else {
                        (1..=24)
                            .map(|i| format!("Review item {i}"))
                            .collect::<Vec<_>>()
                            .join("\n")
                    };
                    self.put("prompt", draft);
                }
                self.focus_field("prompt");
            }
            "chat-waiting" | "chat-working" | "chat-stream" | "chat-thinking" | "chat-metrics"
            | "chat-failed-import" | "mail-expanded" | "mail-collapsed" | "chat-long"
            | "chat-short" => {
                let project = "p";
                self.data.projects.push(Project {
                    id: project.into(),
                    name: "General".into(),
                    ..Default::default()
                });
                self.data.new_chat(project.into(), String::new());
                let c = &mut self.data.chats[0];
                c.title = "New chat".into();
                let mut question=Message::new("user",match v.as_str() {
                    "chat-long"=>"Please compare the layout of this page on a wide desktop display and a narrow phone display. Include the settings and project views.",
                    "chat-short"|"chat-waiting"|"chat-working"|"chat-stream"|"chat-thinking"|"chat-metrics"|"chat-failed-import"=>"Review the draft.",
                    _=>"Review the saved messages."
                }.into());
                question.time = 1700000000;
                if v.starts_with("mail") {
                    question.mail_sources = archive::mail_sources(
                        &json!({"projectId":project,"folder":"INBOX","query":"Design","searchedAt":"Nov 14","messages":[{"subject":"Draft","from":"Team","date":"Nov 13"}]}),
                        project,
                    );
                }
                let mut answer = Message::new(
                    "assistant",
                    "Review the title and the first paragraph.".into(),
                );
                answer.time = 1700000002;
                answer.duration_ms = 2000;
                answer.model = "local-preview:latest".into();
                self.data.model = answer.model.clone();
                c.updated = answer.time;
                if v == "chat-thinking" {
                    self.data.options[2] = true;
                    answer.reasoning = "Check the heading.\nCompare the opening paragraph.".into()
                } else if v == "chat-metrics" {
                    self.data.options[3] = true;
                    answer.response_metrics = crate::response_metrics::saved(&json!([
                        {"timestamp":1700000001000i64,"completedAt":1700000001000i64,"tokensPerSecond":45.4},
                        {"timestamp":1700000002000i64,"completedAt":1700000002000i64,"tokensPerSecond":20,"average":true}
                    ]));
                } else if v == "chat-failed-import" {
                    answer.incomplete = true;
                    answer.saved_error =
                        "The model stopped before it finished the response.".into();
                }
                if matches!(v.as_str(), "chat-waiting" | "chat-working" | "chat-stream") {
                    c.messages = vec![question];
                    let mut job = Pending::fixture(answer.time, v == "chat-working");
                    if v == "chat-stream" {
                        job.output = "## Draft review\n\n**Start** with the title.".into();
                    }
                    self.jobs.insert(c.id.clone(), job);
                } else {
                    c.messages = vec![question, answer];
                }
                let key = format!("mail-disclosure/{}/0", c.id);
                self.load_draft();
                if v == "mail-expanded" {
                    self.put(&key, "true");
                }
                self.scroll = true;
            }
            "populated" | "rich" | "chat-fields" => {
                let p = Project {
                    id: id(),
                    name: "Design".into(),
                    ..Default::default()
                };
                self.data.projects.push(p.clone());
                self.data.new_chat(p.id, String::new());
                self.data.model = "local-preview:latest".into();
                self.data.chats[0].title = "Sketch review".into();
                self.data.chats[0].messages=vec![Message::new("user","What should we review first?".into()),Message::new("assistant","## Sketches\n\n- Check alignment\n- Review the colors\n\n```rust\nlet done = true;\n```".into())];
                self.data.chats[0].updated = 1700000002;
                self.data.chats[0].messages[0].time = 1700000000;
                self.data.chats[0].messages[1].time = 1700000002;
                if v == "chat-fields" {
                    self.data.chats[0].messages[1].content="Review: Title: Design notes | Status: Ready | Next step: Check the narrow layout".into();
                }
                if v == "rich" {
                    self.data.chats[0].messages[1].content="## Sketch review\n\n**Start with alignment.** Compare the *edges* at both widths.\n\nLayout | Width | Status\n---|---|---\nDesktop | 1180 | Ready\nMobile | 390 | Review\n\n1. Check the heading.\n2. Open the [design notes](https://example.org/notes).\n\n```rust\nlet size = 390;\n```".into();
                }
                self.load_draft();
            }
            "private-tree" | "private-tree-full" => {
                let (mut s, mut c) = crate::tree_preview::sample();
                c.updated = now();
                c.title = "Family tree".into();
                let scope = s.scoped(&c).unwrap();
                let (_, page) = crate::tree_preview::page(
                    &scope,
                    &json!({"tool":"save_page","action":"familyPreview","theme":"forest"}),
                    &c.agent,
                    false,
                )
                .unwrap();
                let page = page.unwrap();
                self.page = page.id.clone();
                c.preview_page = page.id.clone();
                s.pages.push(page);
                s.current = c.id.clone();
                s.chats.push(c);
                self.data = s;
                self.tab = Tab::Agents;
                self.go(View::Page);
                self.panel.full = v == "private-tree-full";
            }
            "page" | "page-failed" | "mobile-page" | "desktop-page" | "page-options" | "checks" => {
                self.page = id();
                self.data.pages.push(Page {
                    assets: if v == "page-failed" {
                        "invalid".into()
                    } else {
                        String::new()
                    },
                    private_tree: false,
                    id: self.page.clone(),
                    owner: String::new(),
                    title: "Studio".into(),
                    html: "<h1>Studio notes</h1><p>A private preview.</p>".into(),
                });
                self.go(View::Page);
                if v == "page-options" {
                    self.put("page_options", "true");
                }
                if v == "mobile-page" {
                    self.put("device", "Mobile")
                } else if v == "desktop-page" {
                    self.put("device", "Desktop")
                } else if v == "checks" {
                    self.dispatch(show(Layer::InspectionReport, &self.page), cx);
                    self.panel.message = json!([{"width":1440,"height":900,"issues":[],"samples":[["H1 #1",8,21,1424,38,32]]},{"width":390,"height":844,"issues":["Horizontal document overflow"],"samples":[["H1 #1",8,21,520,38,32]]}]);
                }
            }
            "chat-files" | "chat-subfolder" => {
                self.data.new_chat(String::new(), String::new());
                let owner = self.data.current.clone();
                let folder = self.profile.as_ref().unwrap().code_folder(&owner).unwrap();
                std::fs::create_dir(folder.join("src")).unwrap();
                std::fs::write(folder.join("src/main.rs"), "fn main() {}").unwrap();
                std::fs::write(folder.join("README.md"), "Example").unwrap();
                self.go(View::Files);
                if v == "chat-subfolder" {
                    self.dispatch(ChatDirectory(owner, "src".into(), 0), cx);
                }
            }
            "delivered-goal" => {
                self.data.projects.push(Project {
                    id: "example".into(),
                    name: "Example".into(),
                    ..Default::default()
                });
                let mut a = Agent {
                    name: "Source review".into(),
                    ..Default::default()
                };
                a.policy.delivery_project = "example".into();
                self.data.new_chat(String::new(), a.id.clone());
                self.data.agents.push(a.into());
                let c = &mut self.data.chats[0];
                c.title = "Source review".into();
                c.updated = 1700000000;
                c.checkpoint.goal = "Confirm the number of records.".into();
                c.messages = vec![
                    Message {
                        role: "user".into(),
                        time: c.updated - 2,
                        content: "Check the catalog.".into(),
                        ..Default::default()
                    },
                    Message {
                        role: "assistant".into(),
                        time: c.updated,
                        content: "The catalog lists three records.".into(),
                        model: "local".into(),
                        duration_ms: 2000,
                        ..Default::default()
                    },
                ];
                c.events.push(json!({"goalAssessment":{"met":true,"reason":"The count matches the catalog."}}));
                let run = c.id.clone();
                self.data.deliver_run(&run, "example");
                self.data.current = format!("delivery/{run}");
                self.data.project = "example".into();
                self.data.chats[0].unread = false;
                assert!(self.data.delivery_goal(&self.data.chats[0]).is_some());
                self.go(View::Chat);
            }
            "source-answer" => {
                self.data.new_chat(String::new(), String::new());
                let c = &mut self.data.chats[0];
                c.updated = 1700000000;
                c.events = vec![
                    json!({"scope":"project","project":"","request":{"model":"local"}}),
                    json!({"action":{"tool":"read_sources"},"result":{"sources":[{"source":"Library","url":"https://example.org/","status":"Changed","records":3,"changes":[{"title":"Index","url":"https://example.org/index","kind":"Changed","fields":{"Edition":{"from":"I","to":"II"}}}]}]}}),
                ];
                let mut m = Message::new("assistant", "I checked the library.".into());
                m.time = c.updated;
                m.event_range = Some([0, 2]);
                m.duration_ms = 1250;
                c.messages.push(m);
                self.go(View::Chat);
            }
            "program" | "program-answer" | "program-files" | "program-source"
            | "generated-tool" | "cli-tool" => {
                self.data.new_chat(String::new(), String::new());
                self.go(View::Chat);
                if v != "generated-tool" {
                    self.data.chats[0].events.push(json!({"action":{"tool":"code"},"result":{"program":{"name":"Outline","description":"Print an outline.","runInstructions":"Build with `rustc main.rs`. Run `./main` to print an outline.","language":"Rust","filename":"main.rs","source":"fn main() {\n    println!(\"Outline\");\n}"}}}));
                    let key = self.data.current.clone();
                    self.profile
                        .as_ref()
                        .unwrap()
                        .save_program(&key, &mut self.data.chats[0].events[0])
                        .unwrap();
                    match v.as_str() {
                        "program-answer" => {
                            let c = &mut self.data.chats[0];
                            c.events.insert(0,json!({"scope":"project","project":c.project,"request":{"model":"local"}}));
                            let mut m = Message::new("assistant", "The program is ready.".into());
                            c.updated = 1700000000;
                            m.time = c.updated;
                            m.event_range = Some([0, c.events.len()]);
                            m.duration_ms = 1250;
                            c.messages.push(m);
                        }
                        "cli-tool" => {
                            let id = self.data.new_tool_id("Outline");
                            let tool = self
                                .profile
                                .as_ref()
                                .unwrap()
                                .cli_definition(id.clone(), &self.data.chats[0].events[0])
                                .unwrap();
                            self.data.ext.catalog.push(tool);
                            self.dispatch(show(Layer::Script, &id), cx);
                        }
                        "program-source" => self.dispatch(op(OpenProgram(0)), cx),
                        "program-files" => {
                            self.tab = Tab::Code;
                            self.go(View::Files)
                        }
                        _ => self.dispatch(show(Layer::Program, "0"), cx),
                    }
                } else {
                    self.data.ext.catalog.push(Definition {
                        id: "example".into(),
                        name: "Double".into(),
                        description: "Double an integer".into(),
                        python: "import json, sys\nprint(2*json.load(sys.stdin))".into(),
                        input_type: "integer".into(),
                        seconds: 10,
                        ..Default::default()
                    });
                    self.dispatch(show(Layer::Python, "example"), cx);
                }
            }
            "project-actions"
            | "chat-actions"
            | "delete-chat"
            | "remove-project"
            | "edit-project"
            | "project-tools-empty"
            | "enabled-tools"
            | "disabled-tools"
            | "rename-chat" => {
                self.data.projects.push(Project {
                    id: "example".into(),
                    name: "Example".into(),
                    tools: vec!["search".into(), "code".into()],
                    ..Default::default()
                });
                self.data.new_chat("example".into(), String::new());
                self.data.chats[0].updated = 1700000000;
                self.go(View::Chat);
                if v == "delete-chat" {
                    self.open(Modal::Chat, self.data.current.clone());
                    self.dispatch(Remove, cx);
                } else if matches!(v.as_str(), "remove-project" | "edit-project") {
                    self.data.projects.push(Project {
                        id: "draft".into(),
                        name: "Draft".into(),
                        context: "Example".into(),
                        ..Default::default()
                    });
                    self.open(Modal::Project, "draft".into());
                    if v == "remove-project" {
                        self.dispatch(Remove, cx);
                    }
                } else if v == "project-actions" {
                    self.panel.dropdown = "project/example".into();
                    self.menu = true;
                } else if v == "chat-actions" {
                    self.open(Modal::Chat, self.data.current.clone());
                } else if v == "rename-chat" {
                    self.dispatch(RenameChat(self.data.current.clone()), cx);
                } else {
                    if v == "project-tools-empty" {
                        self.data.projects[0].tools.clear();
                    }
                    self.data.options[0] = v == "disabled-tools";
                    self.dispatch(show(Layer::Enabled, ""), cx);
                }
            }
            "new-folder" | "folder-draft" => {
                self.go(View::Files);
                if v == "folder-draft" {
                    self.dispatch(show(Layer::NewDraft, "fixture"), cx);
                    self.put("ext_is_folder", "true");
                    self.put("ext_path", "src/components");
                } else {
                    self.dispatch(show(Layer::NewFolder, ""), cx);
                }
            }
            "new-draft" => {
                self.go(View::Files);
                self.dispatch(show(Layer::NewDraft, "fixture"), cx);
                self.put("ext_path", "src/outline.rs");
                self.put(
                    "ext_draft",
                    "fn main() {\n    println!(\"New outline\");\n}\n",
                );
            }
            "context-new" | "context-records" | "context-add" | "context-empty-review" => {
                self.tab = Tab::Agents;
                self.data.ext.contexts.push(ContextRecord {
                    id: "notes".into(),
                    name: "Project outline".into(),
                    kind: "knowledge".into(),
                    text: if v == "context-add" {
                        "[]".into()
                    } else {
                        json!([{"id":"outline","text":"Review the first draft."}]).to_string()
                    },
                    revision: 2,
                    saved: 1700000001,
                    ..Default::default()
                });
                self.go(View::Contexts);
                self.panel.section = match v.as_str() {
                    "context-new" => "New",
                    "context-empty-review" => "Review",
                    _ => "Records",
                }
                .into();
            }
            "context-evidence" => {
                self.tab = Tab::Agents;
                self.show_evidence_example();
            }
            "context-people"
            | "context-relationships"
            | "context-people-review"
            | "context-link-new"
            | "context-people-access"
            | "context-pending" => {
                self.tab = Tab::Agents;
                let (mut s, mut input) = family_context::fixture();
                s.theme = self.data.theme.clone();
                if v == "context-people-access" {
                    s.ext.contexts.pop();
                    s.agents[0].settings.policy.contexts.pop();
                }
                if v == "context-pending" {
                    input["evidence"].as_array_mut().unwrap().pop();
                    s.propose_family("archive", &input).unwrap();
                }
                self.data = s;
                self.go(View::Contexts);
                match v.as_str() {
                    "context-relationships" => self.load_context("links"),
                    "context-people-review" | "context-pending" => {
                        self.panel.section = "Review".into()
                    }
                    "context-link-new" => {
                        self.panel.section = "New".into();
                        self.put("record_kind", "relationships");
                    }
                    "context-people-access" => self.panel.section = "Access".into(),
                    _ => {}
                }
            }
            "context-tree" => {
                self.tab = Tab::Agents;
                let (mut s, chat) = tree_preview::sample();
                s.agents[1].settings.policy.record_limit = 8000;
                s.theme = self.data.theme.clone();
                self.data = s;
                self.go(View::Contexts);
                self.load_access(chat.agent);
                self.panel.section = "Access".into();
            }
            "context-history" | "context-review" | "context-access" | "context-runs"
            | "context-preview" => {
                self.tab = Tab::Agents;
                let mut agent = Agent {
                    name: "Document review".into(),
                    instructions: "Review the project outline.".into(),
                    tools: vec!["context_record".into()],
                    ..Default::default()
                };
                agent.policy.contexts.push("notes".into());
                agent.policy.record_limit = 8000;
                if v != "context-review" {
                    agent.policy.context_rights.insert("notes".into(), vec![]);
                }
                self.data.ext.contexts.push(ContextRecord {
                    id: "notes".into(),
                    name: "Project outline".into(),
                    text: "Review the first draft.".into(),
                    revision: 2,
                    ..Default::default()
                });
                self.data.new_chat(String::new(), agent.id.clone());
                self.data.agents.push(agent.into());
                self.data.chats[0].title = "Document review".into();
                self.data.chats[0].events.push(json!({"action":{"tool":"context_record","action":"append","text":"Check the new illustrations."},"result":{"context":"notes","revision":2,"proposal":"sample"}}));
                self.go(View::Contexts);
                if v == "context-access" || v == "context-preview" {
                    self.panel.section = "Access".into();
                    if v == "context-preview" {
                        let _ = self.preview_access();
                    }
                } else if v == "context-runs" {
                    self.panel.section = "Runs".into();
                    self.data.chats[0].updated = 1700000001;
                    self.data.chats[0]
                        .events
                        .push(json!({"contextDelivery":{"records":[{"id":"notes","revision":2}]}}));
                } else if v == "context-history" {
                    self.panel.section = "History".into();
                    self.data.ext.contexts[0].saved = 1700000001;
                    self.data.ext.history.push(Revision {
                        version: 1,
                        saved: 1700000000,
                        time: 1700000001,
                        owner: "notes".into(),
                        key: "Notes".into(),
                        text: "Earlier draft.".into(),
                    });
                } else {
                    self.panel.section = "Review".into();
                }
            }
            "project-paths" | "project-browse" | "project-readonly" | "project-file"
            | "project-new-file" => {
                use project_paths::Action;
                self.data.projects.push(Project {
                    id: "studio".into(),
                    name: "Studio".into(),
                    ..Default::default()
                });
                self.go(View::Connections);
                self.put("project_account", "studio");
                self.path_action(Action::Open, cx).unwrap();
                if v != "project-paths" {
                    let folder = self.profile.as_ref().unwrap().code_folder(&id()).unwrap();
                    let file = folder.join("Notes.md");
                    std::fs::write(&file, "# Project notes").unwrap();
                    std::fs::create_dir(folder.join("drafts")).unwrap();
                    let single = v == "project-readonly";
                    let target = if single {
                        self.put("file_access", "Read only");
                        file
                    } else {
                        folder
                    };
                    self.put("path_input", target.to_str().unwrap());
                    self.path_action(Action::Add, cx).unwrap();
                    let key = self.data.connections.last().unwrap().id.clone();
                    self.path_action(Action::Browse(key.clone(), String::new(), 0), cx)
                        .unwrap();
                    if single || v == "project-file" {
                        self.path_action(Action::Read(key, "Notes.md".into()), cx)
                            .unwrap();
                        if !single {
                            self.put("file_text", "# Project notes\n\nReview layout.");
                        }
                    }
                    if v == "project-new-file" {
                        self.path_action(Action::New, cx).unwrap();
                    }
                }
            }
            "connections" => self.go(View::Connections),
            "tools" => self.go(View::Tools),
            "tools-computer" => {
                self.go(View::Tools);
                self.focus_and_reveal("#demo-open");
            }
            "summary"
            | "summary-timing"
            | "agent-contexts"
            | "agent-actions"
            | "eval-overview"
            | "eval-history"
            | "eval-scorecard"
            | "eval-cases"
            | "eval-trials"
            | "eval-tests"
            | "eval-costs"
            | "tree"
            | "tree-settings"
            | "tree-matches"
            | "tree-long"
            | "evidence"
            | "queue"
            | "sources"
            | "identity-review"
            | "imports"
            | "edit-agent"
            | "delete-agent"
            | "run-records"
            | "agent-running"
            | "agent-run"
            | "agent-run-metrics"
            | "agent-run-mail"
            | "inspector"
            | "run-goal"
            | "run-mail"
            | "run-mail-open"
            | "run-files"
            | "run-pages"
            | "run-requests"
            | "run-messages"
            | "run-messages-end"
            | "run-responses"
            | "run-no-request"
            | "run-no-response"
            | "run-json"
            | "flow"
            | "flow-search"
            | "flow-expanded"
            | "flow-imported"
            | "flow-imported-search"
            | "flow-imported-raw"
            | "flow-fields"
            | "flow-matches"
            | "flow-tools"
            | "flow-messages"
            | "flow-data"
            | "formatted"
            | "raw"
            | "error-detail"
            | "model-response"
            | "json-detail"
            | "retry"
            | "library"
            | "passage"
            | "findings"
            | "candidates"
            | "questions"
            | "coverage"
            | "timeline" => {
                let agent = Agent {
                    name: "Source review".into(),
                    kind: "Research".into(),
                    instructions: "Review the selected source.".into(),
                    ..Default::default()
                };
                let id = agent.id.clone();
                self.data.agents.push(agent.into());
                self.tab = Tab::Agents;
                self.data.new_chat(String::new(), id.clone());
                let c = &mut self.data.chats[0];
                c.title = "Source review".into();
                c.messages = vec![Message::new(
                    "assistant",
                    "## Source review\n\nThe report is ready.".into(),
                )];
                c.events = vec![
                    json!({"request":{"model":"local","messages":[]},"scope":"agent","agent":id}),
                    json!({"response":"The report is ready."}),
                ];
                if v == "agent-running" {
                    c.updated = 1_700_000_002;
                    c.run_task = "Run the saved task.".into();
                    c.messages = vec![Message::new("user", "Run the saved task.".into())];
                    c.messages[0].time = c.updated - 2;
                    c.events = vec![
                        json!({"request":{"model":"local","think":true},"time":1700000000}),
                        json!({"response":"Reviewing results","thinking":"Check the publisher.","recordedAt":1700000001}),
                        json!({"action":{"tool":"search"},"result":{"results":[{},{}]}}),
                        json!({"request":{"model":"local"},"time":1700000001}),
                        json!({"response":"Reading the document.","recordedAt":1700000002}),
                    ];
                    let mut job = Pending::fixture(c.updated - 2, true);
                    job.progress = run_steps::Live {
                        tool: Some("open_page".into()),
                        saved: Some(c.updated),
                        ..Default::default()
                    };
                    self.jobs.insert(c.id.clone(), job);
                }
                if v == "agent-run-mail" {
                    c.events.extend([
                        json!({"action":{"tool":"read_mail"},"result":{"checkpoint":"fixture","subject":"Chat","body":"When is the review?"},"recordedAt":1700000002}),
                        json!({"mailThread":{"key":"fixture","answer":"The review is on Friday.","model":"local","seconds":1.5,"recordedAt":1700000004}})
                    ]);
                    c.messages[0].event_range = Some([0, 4]);
                    c.messages[0].time = 1700000005;
                    c.messages[0].duration_ms = 5000;
                    c.updated = 1700000005;
                }
                if v == "agent-run-metrics" {
                    self.data.options[3] = true;
                    c.events = vec![
                        json!({"request":{"model":"local","think":true},"scope":"agent"}),
                        json!({"usage":{"seconds":0.4,"output":10,"generationMs":400,"completedAt":1700000000400i64}}),
                        json!({"thinking":"Review the original source.","response":"Review"}),
                        json!({"action":{"tool":"run_progress","action":"record","key":"source"},"result":{"recorded":{"key":"source","status":"supported"}}}),
                        json!({"request":{"model":"local"},"scope":"agent"}),
                        json!({"usage":{"seconds":0.5,"output":20,"generationMs":500,"completedAt":1700000001000i64}}),
                        json!({"response":"The report is ready."}),
                    ];
                }
                if matches!(v.as_str(), "agent-run" | "agent-run-metrics") {
                    c.updated = 1_700_000_001;
                    c.run_task = if v == "agent-run-metrics" {
                        "Run the saved task."
                    } else {
                        "Review the selected source."
                    }
                    .into();
                    c.messages[0].event_range = Some([0, c.events.len()]);
                    c.messages[0].time = c.updated;
                    c.messages[0].duration_ms = 1000;
                    c.messages.insert(
                        0,
                        Message {
                            role: "user".into(),
                            time: c.updated - 1,
                            content: "Run the saved task.".into(),
                            ..Default::default()
                        },
                    );
                }
                self.go(View::Chat);
                match v.as_str() {
                    x if x.starts_with("eval-") => {
                        let c = &mut self.data.chats[0];
                        c.updated = 1_700_000_001;
                        c.messages[0].duration_ms = 1000;
                        c.messages[0].time = c.updated;
                        c.events[0]["time"] = json!(1_700_000_000);
                        if x == "eval-trials" {
                            self.data.ext.evals.example_trials(&id, "Research");
                        }
                        self.data.model = "local".into();
                        self.go(View::Evals);
                        if x == "eval-trials" {
                            self.put(&format!("trial/{id}/1700000060/0/0"), "true");
                            self.put(&format!("trial/{id}/1700000060/0/0/0"), "true");
                        }
                        self.put(
                            "eval_tab",
                            match x {
                                "eval-history" => "History",
                                "eval-scorecard" => "Scorecard",
                                "eval-cases" => "Reference cases",
                                "eval-costs" => "Costs",
                                "eval-tests" | "eval-trials" => "Model tests",
                                _ => "Overview",
                            },
                        );
                    }
                    "flow"
                    | "flow-search"
                    | "flow-expanded"
                    | "flow-imported"
                    | "flow-imported-search"
                    | "flow-imported-raw"
                    | "flow-fields"
                    | "flow-matches"
                    | "flow-tools"
                    | "flow-messages"
                    | "flow-data"
                    | "formatted"
                    | "raw"
                    | "error-detail"
                    | "model-response"
                    | "json-detail" => {
                        if v == "error-detail" {
                            self.data.chats[0]
                                .events
                                .push(json!({"error":"The connection closed."}));
                        }
                        if v.starts_with("flow-imported") {
                            self.tab = Tab::Chats;
                            let chat = &mut self.data.chats[0];
                            chat.agent.clear();
                            chat.events = vec![
                                json!({"scope":"legacy","historicalRun":{"status":"completed","startedAt":1700000000000i64,"finishedAt":1700000003000i64,"exchanges":[
                                    {"kind":"Tool","startedAt":1700000000120i64,"finishedAt":1700000002900i64,"request":{"name":"Page review"},"response":{"result":"Ready"},"nestedExchanges":1},
                                    {"kind":"Model","startedAt":1700000000220i64,"finishedAt":1700000002800i64,"request":{"body":{"model":"local","messages":[]}},"response":{"text":"Check the controls."}}
                                ]}}),
                            ];
                        }
                        if v == "flow-tools" {
                            self.data.chats[0].events = vec![
                                json!({"action":{"tool":"search","query":"Research"},"result":{"matches":[{"title":"Example","url":"https://example.org"}]},"durationMs":314}),
                            ];
                        }
                        if matches!(
                            v.as_str(),
                            "flow-fields" | "flow-matches" | "flow-messages" | "flow-data"
                        ) {
                            self.data.chats[0].events[0]["request"]["messages"] = json!([{"role":"system","content":"Review records."},{"role":"user","content":"Check the index."}]);
                            self.data.chats[0].events.insert(1,json!({"usage":{"input":320,"output":50,"fresh":80,"seconds":2.1,"promptMs":200}}));
                        }
                        self.dispatch(show(Layer::Flow, &self.data.current), cx);
                        match v.as_str() {
                            "flow-fields" => self.put("ext_step/0/request/fields", "true"),
                            "flow-messages" => self.put("ext_step/0/request/messages", "true"),
                            "flow-data" => self.put("ext_format", "Formatted"),
                            "flow-matches" => self.dispatch(
                                op(Detail(
                                    0,
                                    serde_json::to_string(&flow::Selection {
                                        root: "/request".into(),
                                        block: None,
                                        path: vec![
                                            Some("messages".into()),
                                            None,
                                            Some("content".into()),
                                        ],
                                        decoded: false,
                                    })
                                    .unwrap(),
                                )),
                                cx,
                            ),
                            "flow-imported-search" => self.put("ext_query", "controls"),
                            "flow-imported-raw" => self.dispatch(
                                op(Detail(
                                    0,
                                    serde_json::to_string(&flow::Selection {
                                        root: "/historicalRun/exchanges/1/response/text".into(),
                                        block: None,
                                        decoded: false,
                                        path: vec![],
                                    })
                                    .unwrap(),
                                )),
                                cx,
                            ),
                            "flow-search" => self.put("ext_query", "report"),
                            "flow-expanded" => self.dispatch(op(Expand), cx),
                            "formatted" => self.put("ext_format", "Formatted"),
                            "raw" => self.put("ext_format", "Raw JSON"),
                            "error-detail" => self.dispatch(op(Detail(2, "error".into())), cx),
                            "model-response" => self.dispatch(op(Detail(1, "response".into())), cx),
                            "json-detail" => self.dispatch(op(Detail(0, "raw".into())), cx),
                            _ => {}
                        }
                    }
                    "inspector" | "run-goal" | "run-mail" | "run-mail-open" | "run-files"
                    | "run-pages" | "run-requests" | "run-messages" | "run-messages-end"
                    | "run-responses" | "run-no-request" | "run-no-response" | "run-json" => {
                        if v.starts_with("run-no-") {
                            let entry = if v == "run-no-request" {
                                json!({"kind":"Model","response":{"text":"The report is ready."}})
                            } else {
                                json!({"kind":"Model","request":{"body":{"model":"local","messages":[]}}})
                            };
                            self.data.chats[0].events =
                                vec![json!({"historicalRun":{"exchanges":[entry]}})];
                        }
                        if matches!(v.as_str(), "run-messages" | "run-messages-end") {
                            self.data.chats[0].events[0]["request"]["messages"] = json!([{"role":"system","content":"Check the draft.\nTools:\n[{\"id\":\"review\",\"inputType\":\"text\"}]"},{"role":"user","content":"Review the draft."},{"role":"assistant","content":"The draft is ready."},{"role":"tool","content":"{\"exitCode\":0,\"stdout\":\"Complete\"}"}]);
                        }
                        self.data.chats[0].messages[0].content = "The report is ready.".into();
                        if v == "run-goal" {
                            self.data.chats[0].checkpoint.goal = "Cite each source.".into();
                            self.data.chats[0].events.push(json!({"goalAssessment":{"met":true,"reason":"The report lists the sources."}}));
                        }
                        if v == "run-mail" || v == "run-mail-open" {
                            self.data.chats[0].events.extend([json!({"action":{"tool":"search_mail","account":"sample","input":""},"result":{"mailboxFolder":"INBOX","messages":[{"id":"1"}]}}),json!({"action":{"tool":"read_mail","account":"sample","input":"1"},"result":{"subject":"Project review","from":"Team","date":"Monday","body":"The updated index is ready.","truncated":true}})]);
                        }
                        if v == "run-files" {
                            self.data.chats[0].events.extend([json!({"action":{"tool":"list_files","path":"Documents"},"result":{"entries":[["Drafts",true],["Notes.txt",false]],"entryCount":2}}),json!({"action":{"tool":"list_files","path":"Archive"},"result":{"entries":[["Index.md",false]],"next_offset":1}})]);
                        }
                        if v == "run-pages" {
                            for key in ["overview", "details"] {
                                self.data.chats[0].events.push(
                                    json!({"action":{"tool":"save_page"},"workspacePage":key}),
                                );
                                self.data.pages.push(Page {
                                    id: key.to_string(),
                                    title: key.to_string(),
                                    owner: id.clone(),
                                    assets: String::new(),
                                    private_tree: true,
                                    html: "<main>Review</main>".to_owned(),
                                });
                            }
                        }
                        self.dispatch(show(Layer::Inspect, &self.data.current), cx);
                        if !matches!(
                            v.as_str(),
                            "inspector"
                                | "run-goal"
                                | "run-mail"
                                | "run-mail-open"
                                | "run-files"
                                | "run-pages"
                        ) {
                            self.put(
                                "ext_tab",
                                if matches!(
                                    v.as_str(),
                                    "run-requests"
                                        | "run-no-request"
                                        | "run-messages"
                                        | "run-messages-end"
                                ) {
                                    "request"
                                } else {
                                    "response"
                                },
                            );
                        }
                        if v == "run-messages-end" {
                            self.panel.overlay_scroll.scroll_to_bottom();
                        }
                        if v == "run-mail-open" {
                            self.put("ext_read_sources", "true");
                        }
                        if v == "run-json" {
                            self.put("ext_format", "Raw JSON");
                        }
                    }
                    "run-records" => {
                        self.data.chats[0].updated = 1700000000;
                        self.dispatch(show(Layer::Runs, &id), cx)
                    }
                    "retry" => self.dispatch(show(Layer::RetryRun, &self.data.current), cx),
                    scenario @ ("summary" | "summary-timing") => {
                        let c = &mut self.data.chats[0];
                        c.id = "one".into();
                        self.data.current = c.id.clone();
                        c.updated = 1_700_000_001;
                        c.events[0]["time"] = json!(1_700_000_000);
                        c.messages[0].time = c.updated;
                        c.messages[0].model = "local".into();
                        c.messages[0].duration_ms = 1700;
                        self.data.chats[0].events.insert(1,json!({"usage":{"input":280,"output":31,"fresh":240,"contextLength":8192,"seconds":1.7,"promptMs":240,"generationMs":1340,"firstTokenMs":320}}));
                        self.dispatch(Summary(self.data.current.clone()), cx);
                        if scenario == "summary-timing" {
                            self.panel.page_scroll.set_offset(point(px(0.), px(-1980.)));
                        }
                    }
                    "agent-contexts" => {
                        self.data.agents.push(
                            Agent {
                                id: "reports".into(),
                                name: "Archive research".into(),
                                kind: "Research".into(),
                                instructions: "Check the archive.".into(),
                                ..Default::default()
                            }
                            .into(),
                        );
                        self.data.ext.contexts.push(ContextRecord {
                            id: "style".into(),
                            name: "Style guide".into(),
                            revision: 1,
                            ..Default::default()
                        });
                        let p = &mut self.data.agents[0].settings.policy;
                        p.contexts.push("style".into());
                        p.context_rights.insert("style".into(), Vec::new());
                        p.record_limit = 8000;
                        self.open(Modal::Agent, id.clone());
                        self.dispatch(op(EditContexts), cx);
                    }
                    "agent-actions" => {
                        self.data.chats[0].updated = 1700000000;
                        self.dispatch(op(AgentPage(String::new())), cx);
                        self.panel.dropdown = format!("agent/{id}");
                        self.menu = true;
                    }
                    "delete-agent" => {
                        self.data.chats[0].updated = 1700000000;
                        self.dispatch(op(AgentPage(id.clone())), cx);
                        self.open(Modal::Agent, id.clone());
                        self.dispatch(Remove, cx);
                    }
                    "edit-agent" => {
                        self.data.agents.push(
                            Agent {
                                id: "reports".into(),
                                name: "Archive research".into(),
                                kind: "Research".into(),
                                instructions: "Check the archive.".into(),
                                ..Default::default()
                            }
                            .into(),
                        );
                        self.data.chats[0].updated = 1700000000;
                        self.dispatch(op(AgentPage(id.clone())), cx);
                        self.open(Modal::Agent, id.clone());
                    }
                    "tree" | "tree-long" | "tree-matches" | "tree-settings" | "evidence"
                    | "queue" | "sources" | "identity-review" | "imports" => {
                        let mut lib = family::fixture();
                        if v == "tree-long" {
                            for key in ["p2", "p4"] {
                                lib.people.get_mut(key).unwrap().name =
                                    "Alexandra Dominique Marie van den Berg-Santiago".into();
                            }
                        }
                        if v == "tree-matches" {
                            lib.people.get_mut("p1").unwrap().name = "Robin Park".into();
                            let mut other = lib.people["p1"].clone();
                            other.name = "Robin T. Park".into();
                            other.detail = "1907".into();
                            other.confirmed = false;
                            lib.people.insert("p5".into(), other);
                        }
                        if v == "evidence" {
                            lib.apply(&json!({"kind":"citation","version":"new","id":"new","entry":{"target":"p1","source":"https://example.org/register","quote":"Morgan was born in 1907.","stance":"contradicts","reason":"The dates differ by one year."}})).unwrap();
                        }
                        if v == "identity-review" {
                            lib.people.get_mut("p1").unwrap().name = "Morgan West".into();
                            lib.people.get_mut("p2").unwrap().name = "Alex West".into();
                            self.data.ext.imports.insert(id.clone(), gedcom::parse("0 HEAD\n0 @I1@ INDI\n1 NAME Morgan /West/\n1 BIRT\n2 DATE 1907\n0 @I2@ INDI\n1 NAME Alex /West/\n0 TRLR").unwrap());
                        }
                        if v == "imports" {
                            let bytes = gedcom::export(&lib, true).unwrap();
                            self.data.ext.imports.insert(
                                id.clone(),
                                gedcom::parse(std::str::from_utf8(&bytes).unwrap()).unwrap(),
                            );
                        }
                        self.data.ext.families.insert(id.clone(), lib);
                        self.dispatch(show(Layer::Tree, &id), cx);
                        if v == "tree-matches" {
                            self.put("ext_root", "Robin Park");
                            self.put("ext_aliases", "Robin Park | Robyn Park");
                        } else {
                            self.put("ext_root", "Morgan");
                        }
                        self.put("ext_enabled", "true");
                        self.save_tree(&id).unwrap();
                        self.put(
                            "ext_tab",
                            match v.as_str() {
                                "imports" => "Imports",
                                "queue" => "Queue",
                                "sources" | "identity-review" => "Sources",
                                "tree-settings" => "Settings",
                                "evidence" => "Evidence",
                                _ => "Tree",
                            },
                        );
                        if v == "identity-review" {
                            self.put("ext_query", "West");
                            self.panel.identity = gedcom::identity::Review::build(
                                vec![],
                                &id,
                                &self.data.ext.families[&id],
                                &self.data.ext.imports[&id],
                                &Default::default(),
                            );
                            self.panel
                                .overlay_scroll
                                .set_offset(point(px(0.), px(-4000.)));
                        } else if v == "sources" {
                            self.review_sources(cx);
                        }
                    }
                    "library" | "passage" | "findings" | "candidates" | "questions"
                    | "timeline" | "coverage" => {
                        let mut lib = family::fixture();
                        let url = "https://example.org/index";
                        let text = if v == "candidates" {
                            "Morgan Park was born to Dale Park and Jamie Quinn. The next volume includes an updated register."
                        } else {
                            "The index lists Morgan (1906) and Alex (1880). The next volume includes an updated register."
                        };
                        let version = engine::version(text);
                        lib.apply(&json!({"id":"f1","kind":"finding","version":version,"entry":{"source":url,"text":"An updated register is available.","quote":"The next volume includes an updated register."}})).unwrap();
                        self.data.ext.families.insert(id.clone(), lib);
                        self.data.chats[0].events.push(json!({"action":{"tool":"open_page"},"result":{"url":url,"text":text,"matched":["register"]}}));
                        if v == "questions" {
                            self.data.chats[0].events.push(json!({"action":{"tool":"research_plan","action":"question"},"result":{"saved":true,"updates":[{"action":"question","key":"entry","text":"Which year is in the original register?","nextStep":"Compare both editions.","revision":1}]}}));
                        }
                        if matches!(v.as_str(), "coverage" | "timeline") {
                            self.data.agents[0].settings.instructions =
                                "Alex Bryant was born in 1880.".into();
                            self.data.chats[0].events.push(json!({"action":{"tool":"open_page"},"result":{"url":"https://example.org/register","text":"Alex Bryant\n1878–1941"}}));
                        }
                        self.dispatch(show(Layer::Library, &id), cx);
                        if v == "coverage" {
                            self.put("ext_group/Coverage", "true");
                        }
                        if v == "questions" || v == "timeline" {
                            self.put("ext_group/Open questions", "true");
                        }
                        if v == "candidates" {
                            self.put("ext_query", "Morgan");
                            self.dispatch(op(SearchLibrary), cx);
                        }
                        if v == "passage" {
                            self.put("ext_doc", format!("{version}:{url}"));
                        }
                        if v == "findings" {
                            self.put("ext_group/Findings", "true");
                        }
                    }
                    _ => {}
                }
            }
            "folder"
            | "project-access"
            | "project-picker-long"
            | "project-picker-empty"
            | "project-tool" => {
                self.open(Modal::Project, String::new());
                self.put("name", "Design");
                if v == "project-tool" {
                    self.dispatch(self.tool_editor("search"), cx);
                } else {
                    self.panel.section = "Manage connections".into();
                    if v == "folder" {
                        self.open(Modal::Connection, String::new());
                    } else if v == "project-picker-long" {
                        for i in 1..=24 {
                            self.data.connections.push(Connection {
                                id: format!("docs{i}"),
                                name: format!("Document collection {i}"),
                                ..Default::default()
                            });
                        }
                    } else if v != "project-picker-empty" {
                        self.data.connections.push(Connection {
                            id: "docs".into(),
                            name: "Documents".into(),
                            ..Default::default()
                        });
                        self.put("conn/docs", "true");
                    }
                }
            }
            "benchmark" | "benchmark-report" | "benchmark-models" => {
                self.go(View::Model);
                self.put("bench", "true");
                if v == "benchmark-models" {
                    self.data.models = vec!["example".into(), "example-local".into()];
                    self.focus_field("bench_model");
                    self.panel.dropdown = "bench_model".into();
                }
                if v == "benchmark-report" {
                    self.data.ext.benchmarks.insert("MLX".into(),json!({"model":"example","server":"http://127.0.0.1:8080/v1","timestamp":1700000000,"elapsed":1200,"passed":2,"toolsCorrect":1,"toolCount":2,"tasksPerHour":6000,"samples":[{}, {}, {"name":"Search selection","passed":false}]}));
                }
                self.panel.page_scroll.set_offset(point(px(0.), px(-850.)));
            }
            "file-import" => {
                self.data.new_chat(String::new(), String::new());
                let c = &mut self.data.chats[0];
                c.title = "Review changes".into();
                c.updated = 1700000000;
                let saved = json!({"usedPaths":[{
                    "connectionId":"old","workspaceId":"draft","path":"calc.rs",
                    "changes":[{"status":"M","operationStartedAt":1700000001000_i64,"changedAt":1700000002000_i64,
                    "oldStart":1,"newStart":1,
                    "lines":[{"type":"context","oldLine":1,"newLine":1,"text":"fn total() {"},
                        {"type":"removed","oldLine":2,"text":"    let n = 1;"},
                        {"type":"added","newLine":2,"text":"    let n = 2;"},
                        {"type":"added","newLine":3,"text":"    println!(\"{n}\");"},
                        {"type":"context","oldLine":3,"newLine":4,"text":"}","noNewline":true}]}]}]});
                c.historical_resources = crate::archive_resources::Resources::collect(&saved, &[]);
                c.historical_resources.restore_markers(&saved, &[], 0);
                self.go(View::Chat);
                self.open_changes(changes::FileRef::Archive(0));
            }
            "file-history" | "tools-used" | "file-read-only" => {
                self.data.new_chat(String::new(), String::new());
                self.data.connections.push(Connection {
                    id: "folder".into(),
                    name: "Source files".into(),
                    ..Default::default()
                });
                let c = &mut self.data.chats[0];
                c.title = "Review changes".into();
                c.updated = 1700000000;
                c.events
                    .push(json!({"action":{"tool":"project_files","action":"patch","connection":"folder","path":"calc.rs"}}));
                c.edits.push(changes::Saved::capture(
                    0,
                    "fn total() {\n    let n = 1;\n}\n",
                    "fn total() {\n    let n = 2;\n}\n",
                    false,
                ));
                c.edits[0].time = 1700000002;
                if v == "file-read-only" {
                    c.checkpoint.first_event = c.events.len();
                    c.events.push(json!({"action":{"tool":"project_files","action":"read","connection":"folder","path":"calc.rs"}}));
                }
                self.go(View::Chat);
                if v == "file-history" {
                    self.open_changes(changes::FileRef::Event(0));
                }
            }
            "history-import" => {
                self.go(View::History);
                self.panel.import = Some(archive::sample());
                self.dispatch(show(Layer::ImportHistory, "history"), cx);
            }
            "history" => self.go(View::History),
            "memory" => {
                self.data.ext.legacy_memory = "Archived project note".into();
                self.go(View::Settings);
                self.dispatch(show(Layer::ArchiveMemory, ""), cx);
            }
            "preview" | "preview-last" | "preview-legacy" | "records" | "records-selected"
            | "records-archived" => {
                let p = Project {
                    id: id(),
                    name: "Design".into(),
                    ..Default::default()
                };
                self.data.projects.push(p.clone());
                self.data.new_chat(p.id.clone(), String::new());
                self.data.chats[0].title = "Sketch review".into();
                if v.starts_with("preview") {
                    self.data.chats[0].updated = 1_700_000_000;
                    self.data.chats[0].draft = "Review the layout.".into();
                    self.open(Modal::Project, p.id.clone());
                    self.put("context", "Design notes");
                    self.dispatch(show(Layer::ScopePreview, &p.id), cx);
                    if v == "preview-last" || v == "preview-legacy" {
                        let legacy = v == "preview-legacy";
                        self.data.chats[0].events.push(json!({"scope":if legacy{"legacy"}else{"project"},"project":p.id,"projectName":p.name,"beforeIsolation":legacy,"sharedMemory":legacy,"request":{"model":"Example","input":[{"role":"system","content":if legacy{"The user saved this memory for use across chats:\n\nExample"}else{"Project memory:\n\nExample"}},{"role":"user","content":"Earlier request"}]}}));
                        self.put("ext_mode", "Last request");
                    }
                } else {
                    self.dispatch(show(Layer::Records, &p.id), cx);
                    if v == "records-selected" {
                        self.put(&format!("ext_record/{}", self.data.current), "true");
                    }
                    if v == "records-archived" {
                        self.put("ext_archived", "true");
                    }
                }
            }
            "branding" => self.go(View::Brand),
            "inbox" | "message" | "mail-empty" | "mail-truncated" => {
                self.data.projects.push(Project {
                    id: "example".into(),
                    name: "Studio".into(),
                    ..Default::default()
                });
                self.go(View::Connections);
                self.put("project_account", "example");
                self.data.ext.mail.push(Account {
                    id: "example-mail".into(),
                    provider: "Gmail".into(),
                    project: "example".into(),
                    ..Default::default()
                });
                self.dispatch(show(Layer::Inbox, "example-mail"), cx);
                self.panel.list = if v == "mail-empty" {
                    json!({"messages":[]})
                } else {
                    json!({"messages":[{"id":"fixture","subject":"Design review","from":"team@example.org"}],"folder":"INBOX","query":""})
                };
                if v == "message" || v == "mail-truncated" {
                    self.panel.message = json!({"id":"fixture","truncated":v=="mail-truncated","date":"Mar 5, 2026, 10:30 AM","from":"team@example.org","subject":"Design review","body":"Please review the new project outline."});
                }
            }
            "release" => {
                self.open(Modal::Connection, String::new());
                self.put("releases", "true");
                self.put("draft_pages", "true");
                self.put("check_command", "/usr/bin/true");
                self.put("check_outputs", "build");
                self.editor = Editor::default();
                self.panel.dialog_scroll.scroll_to_bottom();
            }
            "cloudflare" | "publishing" | "public-copy" | "published-site" => {
                let destination = publish::Destination {
                    project: "journal".into(),
                    branch: "main".into(),
                    revision: "fixture".into(),
                    ..Default::default()
                };
                self.data.connections.push(Connection {
                    id: "cloud".into(),
                    name: "Studio".into(),
                    pages: Some(destination),
                    ..Default::default()
                });
                let copy=publish::bundle(&json!({"title":"Field notes","posts":[{"id":"a","title":"Workshop","body":"The new studio opens on Saturday.","published":true}]}),&[json!("a")]).unwrap();
                self.data.chats.push(Chat{events:vec![json!({"action":{"tool":"site_publishing","action":"prepare"},"result":{"id":"handoff","status":"awaiting-review","connectionId":"cloud","title":"Field notes"}})],..Default::default()});
                self.go(View::Connections);
                self.open(Modal::Connection, "cloud".into());
                if v != "cloudflare" {
                    if v == "public-copy" {
                        self.put("ext_public_preview", "true");
                    }
                    if v == "published-site" {
                        self.data.ext.deployments.insert("handoff".into(),json!({"status":"published","deploymentId":"example","url":"https://example.pages.dev/"}));
                    }
                    self.panel.key = "handoff".into();
                    self.panel.overlay = Some(Layer::Publishing);
                    self.panel.public_copy = Some(copy);
                }
            }
            "local-api" => {
                self.go(View::Model);
                self.dispatch(Choose("provider".into(), "add-local-model".into()), cx);
            }
            "saved-server" => {
                self.data.connections.push(Connection {
                    id: "one".into(),
                    name: "Local server".into(),
                    local: Some(local_api::Local::new("http://localhost:8888/v1").unwrap()),
                    ..Default::default()
                });
                let server = self
                    .data
                    .connections
                    .last()
                    .unwrap()
                    .local
                    .as_ref()
                    .unwrap()
                    .reference();
                self.data
                    .select_provider(&server, vec!["alpha".into()])
                    .unwrap();
                self.go(View::Model);
                self.sample_stats();
            }
            "youtube" => {
                self.open(Modal::Connection, String::new());
                self.put("connection_type", "YouTube API");
            }
            "repository" | "execution" | "execution-list" => {
                self.go(View::Connections);
                self.data.connections.push(Connection {
                    id: "files".into(),
                    name: "Example files".into(),
                    folder: "/sample".into(),
                    ..Default::default()
                });
                self.open(Modal::Connection, String::new());
                self.put("connection_type", "Execution");
                self.put("exec_files", "files");
                if v == "repository" {
                    self.data.connections.push(Connection {
                        id: "commands".into(),
                        name: "Example checks".into(),
                        execution: Some(execution::Execution {
                            files: "files".into(),
                            commands: vec![execution::Command {
                                id: "verify".into(),
                                executable: "/usr/bin/printf".into(),
                                args: vec![],
                                outputs: vec![],
                                timeout: 300,
                            }],
                        }),
                        ..Default::default()
                    });
                    self.put("connection_type", "Repository");
                    self.put("required/commands/verify", "true");
                }
                if v == "execution-list" {
                    self.put("name", "Example checks");
                    self.put("cmd_id0", "verify");
                    self.put("cmd_exe0", "/usr/bin/printf");
                    self.put("cmd_args0", "ok");
                    self.edit_commands("add");
                }
            }
            "disabled-connection" | "disabled-list" => {
                self.go(View::Connections);
                self.data.put_connection(
                    Connection {
                        id: "sample".into(),
                        name: "Example files".into(),
                        folder: "/sample".into(),
                        ..Default::default()
                    },
                    false,
                );
                if v == "disabled-connection" {
                    self.open(Modal::Connection, "sample".into());
                }
            }
            "connection" => {
                self.go(View::Connections);
                self.open(Modal::Connection, String::new());
            }
            "settings" => self.go(View::Settings),
            "demo" | "demo-entry" | "demo-pressed" | "demo-done" => {
                self.open(Modal::Demo, String::new());
                self.demo.seek(match v.as_str() {
                    "demo-entry" => 4.8,
                    "demo-pressed" => 7.,
                    "demo-done" => 12.,
                    _ => 0.,
                });
            }
            "agent-accounts" | "automatic-reply" | "mail-threads" => {
                self.dispatch(Nav(Tab::Agents), cx);
                self.data.projects.push(Project {
                    id: "studio".into(),
                    ..Default::default()
                });
                self.data.ext.mail.push(Account {
                    id: "box".into(),
                    project: "studio".into(),
                    email: "team@example.org".into(),
                    provider: "Zoho".into(),
                    oauth: true,
                    host: "eu".into(),
                });
                self.data.ext.reply_accounts.insert("box".into());
                self.open(Modal::Agent, String::new());
                self.put("name", "Inbox");
                for k in [
                    "tool/search_mail",
                    "tool/read_mail",
                    "account/box",
                    "new_mail_only",
                ] {
                    self.put(k, "true");
                }
                if v == "agent-accounts" {
                    self.data.ext.mail.push(Account {
                        id: "design".into(),
                        email: "design@example.org".into(),
                        provider: "Gmail".into(),
                        ..Default::default()
                    });
                    self.put("account/design", "true");
                    self.panel
                        .dialog_scroll
                        .set_offset(point(px(0.), px(-478.)));
                } else if v == "mail-threads" {
                    self.data.projects.last_mut().unwrap().name = "Design".into();
                    self.put("delivery", "studio");
                    self.put("mail_threads", "true");
                    self.panel.dialog_scroll.scroll_to_bottom();
                } else {
                    self.put("reply_to_chat", "true");
                }
            }
            "agent-continuous" => {
                self.dispatch(Nav(Tab::Agents), cx);
                self.open(Modal::Agent, String::new());
                self.put("kind", "Research");
                self.dispatch(op(ResearchTools), cx);
                self.put("repeat", "Continuous");
                self.put("scheduled", "true");
                self.panel.dialog_scroll.scroll_to_bottom();
            }
            "agent" | "agent-connectors" | "agent-tools" | "agent-research" | "agent-paths"
            | "agent-no-paths" => {
                self.dispatch(Nav(Tab::Agents), cx);
                self.open(Modal::Agent, String::new());
                if v == "agent-paths" {
                    for (key, name, path, leaf, writable) in [
                        ("notes", "Notes", "/example", "Notes.md", false),
                        ("out", "Output", "/example/Output", ".", true),
                    ] {
                        self.data.connections.push(Connection {
                            id: key.into(),
                            name: name.into(),
                            folder: path.into(),
                            project_path: Some(leaf.into()),
                            writable,
                            ..Default::default()
                        });
                    }
                }
                if matches!(v.as_str(), "agent-paths" | "agent-no-paths") {
                    self.dispatch(op(Provider("files".into())), cx);
                }
                if v == "agent-research" {
                    self.put("kind", "Research");
                    self.dispatch(Toggle("tool/read_sources".into()), cx);
                    self.dispatch(op(ResearchTools), cx);
                }
                if v != "agent" {
                    self.panel.dialog_scroll.set_offset(point(
                        px(0.),
                        px(
                            if matches!(
                                v.as_str(),
                                "agent-connectors" | "agent-paths" | "agent-no-paths"
                            ) {
                                -478.
                            } else {
                                -704.
                            },
                        ),
                    ));
                }
            }
            "open-path" => {
                self.go(View::Files);
                self.dispatch(show(Layer::OpenPath, ""), cx);
            }
            "changes" => {
                self.go(View::Files);
                self.file = "review.py".into();
                self.panel.single = Some(PathBuf::from("/example/review.py"));
                self.track_file();
                self.original =
                    "def total(values):\n    return len(values)\n\nprint(total([3, 4]))\n".into();
                self.put(
                    "source",
                    "def total(values):\n    return sum(values)\n\nprint(total([3, 4, 5]))",
                );
                self.put("diff", "true");
            }
            "open-files" | "file-actions" | "chat-file-actions" | "file-share-actions"
            | "file-share" | "file-shared" => {
                self.data.new_chat(String::new(), String::new());
                let owner = self.data.current.clone();
                let folder = self.profile.as_ref().unwrap().code_folder(&owner).unwrap();
                std::fs::write(folder.join("review.py"), "print(1)").unwrap();
                self.go(View::Files);
                if v == "open-files" {
                    for name in ["index.html", "notes.md"] {
                        std::fs::write(folder.join(name), "Test").unwrap();
                        self.dispatch(ChatFile(owner.clone(), name.into(), false), cx);
                    }
                }
                self.dispatch(
                    ChatFile(owner, "review.py".into(), v == "chat-file-actions"),
                    cx,
                );
                if v == "open-files" {
                    self.dispatch(op(Dropdown("open_files".into())), cx);
                } else if v == "file-actions" {
                    self.dispatch(Toggle("filemenu".into()), cx);
                } else if v.starts_with("file-share") {
                    self.share = Some(sharing::fixture(&Store::default()));
                    self.dispatch(Toggle("filemenu".into()), cx);
                    if v != "file-share-actions" {
                        self.file_menu_key("end", false, cx);
                        self.file_menu_key("enter", false, cx);
                        assert_eq!(self.view, View::Network);
                        if v == "file-shared" {
                            self.share.as_mut().unwrap().share_fixture_file(&self.data);
                        }
                    }
                }
            }
            "project" => self.open(Modal::Project, String::new()),
            "project-groups" | "project-memory" => {
                self.open(Modal::Project, String::new());
                if v == "project-groups" {
                    self.data.ext.groups.push(Group {
                        id: "research".into(),
                        name: "Research".into(),
                        tools: vec!["search".into()],
                    });
                    self.put("show_groups", "true");
                } else {
                    self.put("show_context", "true");
                    self.dispatch(Toggle("show_memory".into()), cx);
                }
            }
            "zoom-settings" => self.go(View::Settings),
            "zoom-out" | "zoom-chat" => self.go(View::Chat),
            "model" => self.go(View::Model),
            "model-testing" | "model-passed" | "model-failed" => {
                use crate::model_health::Probe;
                self.go(View::Model);
                self.health.probe = match v.as_str() {
                    "model-testing" => Probe::Running(Default::default()),
                    "model-passed" => Probe::Passed,
                    _ => Probe::Failed(
                        "The server listed the model, but the model did not complete a text reply."
                            .into(),
                    ),
                };
            }
            "model-requests" | "model-unlimited" | "model-generation" => {
                self.go(View::Model);
                if v == "model-unlimited" {
                    self.put("request_mode", "No limit");
                }
                if v == "model-generation" {
                    self.put("generation", "true");
                    self.panel.page_scroll.scroll_to_bottom();
                } else {
                    self.panel.page_scroll.set_offset(point(px(0.), px(-1000.)));
                }
            }
            "provider" | "provider-add" => {
                self.data.connections.push(Connection {
                    id: id(),
                    name: "Test server".into(),
                    local: Some(local_api::Local::new("http://localhost:8888/v1").unwrap()),
                    ..Default::default()
                });
                self.go(View::Model);
                if v == "provider" {
                    self.panel.dropdown = "provider".into();
                } else {
                    self.dispatch(Choose("provider".into(), "add-local-model".into()), cx);
                }
            }
            "connect-server" | "add-model" | "pull-model" => {
                self.data.server = "http://localhost:11434".into();
                let ticket = self.health.begin(&self.data.server);
                let online = v != "connect-server";
                let result = if online {
                    Ok(vec![])
                } else {
                    Err("Offline".into())
                };
                let _ = self.health.complete(&mut self.data, ticket, result, false);
                self.dispatch(SetupModel, cx);
                if !online {
                    // A subsequent refresh can succeed while the URL editor stays open.
                    let ticket = self.health.begin(&self.data.server);
                    let _ = self
                        .health
                        .complete(&mut self.data, ticket, Ok(vec![]), false);
                }
                if v == "pull-model" {
                    self.put("ext_name", "example:latest");
                    self.panel.download = Some(model_download::Download {
                        progress: model_download::Progress {
                            status: "Downloading".into(),
                            percent: Some(58),
                        },
                        stop: engine::Stop::default(),
                    });
                }
            }
            "model-missing" => {
                self.data.model = "previous".into();
                self.data.models = vec!["example".into(), "local-preview:latest".into()];
                self.go(View::Model);
                self.sample_stats_failure();
                self.panel.dropdown = "model".into();
            }
            "model-loaded" => {
                self.data.model = "local-preview:latest".into();
                self.data.models = vec![self.data.model.clone()];
                self.go(View::Model);
                self.sample_stats();
            }
            "agents" => self.dispatch(Nav(Tab::Agents), cx),
            "agent-index"
            | "agent-info"
            | "agent-expanded"
            | "agent-workspace"
            | "agent-workspace-page" => {
                self.data.paused_until = 0;
                let mut a = Agent {
                    id: "example".into(),
                    name: "Weekly report".into(),
                    instructions: "Review the saved reports.".into(),
                    ..Default::default()
                };
                self.data.agents.push(a.clone().into());
                a.id = "second".into();
                a.name = "Notes".into();
                a.repeat = "Hourly".into();
                a.scheduled = true;
                self.data.agents.push(a.into());
                self.data.new_chat(String::new(), "example".into());
                self.data.chats[0].updated = 1700000000;
                self.data.chats[0]
                    .messages
                    .push(Message::new("assistant", "Report ready.".into()));
                self.dispatch(Nav(Tab::Agents), cx);
                if v != "agent-index" {
                    self.dispatch(op(AgentPage("example".into())), cx);
                }
                if v.starts_with("agent-workspace") {
                    self.data.pages.push(Page {
                        id: "report".into(),
                        title: "Weekly report".into(),
                        owner: "example".into(),
                        html: "<h1>Weekly report</h1>".into(),
                        ..Default::default()
                    });
                    self.dispatch(ToggleWorkspace, cx);
                    if v == "agent-workspace-page" {
                        self.dispatch(Choose("workspace_page".into(), "page/report".into()), cx);
                    }
                }
                if v == "agent-expanded" {
                    self.dispatch(op(AgentDetails("example".into())), cx);
                }
            }
            "code" => self.dispatch(Nav(Tab::Code), cx),
            "page-assets" => {
                let (root, conn, a) = crate::assets::fixture();
                let html = conn.read("site/index.html").unwrap();
                let assets =
                    crate::assets::collect(&conn, "site/index.html", &a, || Ok(())).unwrap();
                std::fs::remove_dir_all(root).unwrap();
                self.data.new_chat(String::new(), String::new());
                self.page = id();
                self.data.pages.push(Page {
                    id: self.page.clone(),
                    title: "Style check".into(),
                    owner: self.data.current.clone(),
                    assets,
                    html,
                    ..Default::default()
                });
                self.go(View::Page);
            }
            "page-return" | "browser-picker" | "browser-list" => {
                self.data.new_chat(String::new(), String::new());
                self.data.chats[0].updated = 1_700_000_000;
                self.data.chats[0].preview_page = id();
                self.data.pages.push(Page {
                    assets: String::new(),
                    private_tree: false,
                    id: self.data.chats[0].preview_page.clone(),
                    owner: self.data.current.clone(),
                    title: "Review".into(),
                    html: "<h1>Review</h1><p>Updated page.</p>".into(),
                });
                if v != "page-return" {
                    self.platform.locations.remember(
                        self.profile.as_ref().unwrap(),
                        &self.data,
                        Some("https://example.org/library"),
                    );
                }
                if v == "browser-list" {
                    self.go(View::Workspace);
                } else {
                    assert!(self.open_preview());
                }
            }
            "workspace-full" | "workspace-chat" => {
                self.data.new_chat(String::new(), String::new());
                self.dispatch(ToggleWorkspace, cx);
                self.panel.full = v == "workspace-full";
            }
            "source-reader" | "source-history" => {
                self.data.new_chat(String::new(), String::new());
                let chat = &mut self.data.chats[0];
                for (suffix, title) in [
                    ("library", "Public library"),
                    ("library/floor-plan", "Reading room"),
                ] {
                    let event = json!({"action":{"tool":"open_page"},"result":{"url":format!("https://example.org/{suffix}"),"title":title,"text":"The reading room is on the second floor. The information desk is across from the stairs.\n\nThe map collection is available during library hours.","links":[{"title":"Library hours","url":"https://example.org/library/hours"}]}});
                    assert!(chat.track_source(&event));
                    chat.events.push(event);
                }
                assert!(self.open_source(None));
                self.panel.full = v == "source-reader";
            }
            "reopen-failed" | "reopening" => {
                self.data.new_chat(String::new(), String::new());
                self.data.chats[0].updated = 1_700_000_000;
                self.platform.locations.remember(
                    self.profile.as_ref().unwrap(),
                    &self.data,
                    Some("https://example.org/library"),
                );
                self.show_web_workspace();
                self.saved_page_fixture(v == "reopen-failed");
            }
            "browser-help" | "browser-review" => {
                self.data.new_chat(String::new(), String::new());
                self.data.chats[0].updated = 1_700_000_000;
                let url = String::from("https://example.org/library");
                self.panel.assistance.insert(
                    self.data.current.clone(),
                    browser::Help {
                        saves: true,
                        url: url.clone(),
                        answer: std::sync::mpsc::channel().0,
                    },
                );
                self.go(View::Workspace);
                self.put("address", url);
            }
            "workspace" => self.dispatch(ToggleWorkspace, cx),
            "email-processor" | "search-engines" => {
                self.go(View::Tools);
                self.open(
                    Modal::Tool,
                    if v == "email-processor" {
                        "email_processor"
                    } else {
                        "search_engine"
                    }
                    .into(),
                );
            }
            #[cfg(unix)]
            "terminal" | "terminal-bar" | "terminal-line" | "terminal-symbols" => {
                self.data.new_chat(String::new(), String::new());
                let owner = self.data.current.clone();
                let folder = self.profile.as_ref().unwrap().code_folder(&owner).unwrap();
                std::fs::write(folder.join("review.py"), "print(1)").unwrap();
                self.go(View::Files);
                let mut t = terminal::sample();
                self.editor = Editor::default();
                if v != "terminal" {
                    self.panel.full = true;
                    t.finished = false;
                    t.status = "Chat folder".into();
                    t.process(if v == "terminal-bar" {
                        b"prompt> \x1b[6 q"
                    } else {
                        b"prompt> \x1b[4 q"
                    });
                    self.editor = Editor::new("terminal", 0);
                }
                if v == "terminal-symbols" {
                    t.process("\x1bc12345678901234567890\r\nA🙂B🌟C⚡D   | check\r\nA1B2C3D   | check\r\n東京🙂🏳️‍🌈   | marks\r\n🇨🇦👍🏻 👨‍👩‍👧‍👦 | text\r\nprompt> \x1b[6 q".as_bytes());
                }
                self.terminal = Some(t);
            }
            "files" => self.go(View::Files),
            "flow-assistance" => {
                self.data.new_chat(String::new(), String::new());
                self.data.chats[0].events = vec![
                    json!({"action":{"tool":"research_browser","action":"assist","url":"https://example.org/archive"},"result":{"status":"resumed","verified":false},"durationMs":4350,"browserCheckEvents":[{"event":"requested","at":1700000000000i64},{"event":"completed","at":1700000004350i64}]}),
                ];
                self.dispatch(show(Layer::Flow, &self.data.current.clone()), cx);
            }
            "flow-stream" | "stream-events" | "stream-field" => {
                self.data.new_chat(String::new(), String::new());
                let mut log = crate::stream_record::Recorder::default();
                for i in 0..66 {
                    log.record(&json!({"message":{"content":"."},"done":i==65}), false);
                }
                self.data.chats[0].events = vec![
                    json!({"request":{"model":"local","stream":true}}),
                    json!({"usage":{"complete":true},"modelStream":log.finish()}),
                    json!({"response":".".repeat(66)}),
                ];
                self.dispatch(show(Layer::Flow, &self.data.current.clone()), cx);
                if v != "flow-stream" {
                    self.dispatch(op(Detail(1, "stream".into())), cx);
                    if v == "stream-field"
                        && let Some((key, _)) = self.panel.model_stream.as_ref().and_then(|s| {
                            s.field_choices()
                                .into_iter()
                                .find(|(_, name)| name == "message.content")
                        })
                    {
                        self.put("ext_stream_field", key);
                    }
                    self.put("ext_match", "1");
                    if v == "stream-field" {
                        self.put("ext_stream_occurrence", "1");
                    }
                }
            }
            "project-names" | "move-destination" => {
                self.data.ext.legacy_sections = vec![
                    json!({"id":"archive","name":"Archive"}),
                    json!({"id":"field","name":"Field"}),
                ];
                for (id, section) in [
                    ("one", "archive"),
                    ("two", "field"),
                    ("third", ""),
                    ("code", ""),
                ] {
                    self.data.projects.push(Project {
                        id: id.into(),
                        legacy_section: section.into(),
                        code: id == "code",
                        name: "Research".into(),
                        ..Default::default()
                    });
                }
                self.data.new_chat("one".into(), String::new());
                self.data.chats[0].updated = 1_700_000_000;
                self.go(View::Chat);
                if v == "move-destination" {
                    self.open(Modal::Chat, self.data.current.clone());
                } else {
                    self.menu = std::env::var("BB_WIDTH")
                        .ok()
                        .and_then(|s| s.parse::<u32>().ok())
                        .is_some_and(|w| w <= 600);
                }
            }
            "activity" => self.go(View::Activity),
            "unread" => {
                for (days, title) in [
                    (0, "Review the design brief"),
                    (1, "Check the project files"),
                    (12, "Draft the release notes"),
                ] {
                    self.data.chats.push(Chat {
                        id: id(),
                        updated: now() - days * 86400,
                        unread: true,
                        title: title.into(),
                        ..Default::default()
                    });
                }
                self.go(View::Activity);
            }
            "network-file-request"
            | "network-login"
            | "network-access"
            | "network-projects"
            | "network-runs"
            | "network-run-once" => {
                self.data.new_chat(String::new(), String::new());
                self.data.chats[0].title = "Design notes".into();
                self.data.pages.push(Page {
                    assets: String::new(),
                    private_tree: false,
                    id: id(),
                    owner: String::new(),
                    title: "Studio".into(),
                    html: "<h1>Studio</h1>".into(),
                });
                self.share = Some(sharing::fixture(&self.data));
                if v == "network-file-request" {
                    self.share
                        .as_mut()
                        .unwrap()
                        .show_request_fixture(&self.data);
                }
                if matches!(v.as_str(), "network-runs" | "network-run-once") {
                    self.data.agents.push(
                        Agent {
                            id: "sample".into(),
                            name: "Weekly report".into(),
                            ..Default::default()
                        }
                        .into(),
                    );
                    self.data.chats.push(Chat {
                        id: "run".into(),
                        agent: "sample".into(),
                        updated: 1_700_000_000,
                        messages: vec![Message::new("assistant", "Sample answer".into())],
                        ..Default::default()
                    });
                    if v == "network-run-once" {
                        self.data.agents[0].settings.instructions = "Review the draft.".into();
                        self.data.model = "local-preview".into();
                        self.data.paused_until = 0;
                    }
                    sharing::permission_fixture(self.share.as_mut().unwrap(), &self.data);
                }
                if v == "network-projects" {
                    self.data.projects.push(Project {
                        id: "studio".into(),
                        name: "Design".into(),
                        ..Default::default()
                    });
                    sharing::permission_fixture(self.share.as_mut().unwrap(), &self.data);
                }
                self.go(View::Network);
                if v == "network-login" {
                    if let Some(share) = &mut self.share {
                        share.password = "••••".repeat(8);
                        share.fingerprint = ["00"; 32].join(":");
                    }
                    self.dispatch(show(Layer::NetworkLogin, ""), cx);
                }
            }
            "network-offline" => {
                self.data.network_enabled = true;
                self.panel.network_error = "Connect to a private local network.".into();
                self.go(View::Network);
            }
            "network" => self.go(View::Network),
            "architecture" => self.go(View::Architecture),
            "roadmap" => self.go(View::Roadmap),
            "tooltype" => {
                self.go(View::Tools);
                self.dispatch(show(Layer::ToolType, ""), cx);
            }
            "python" | "python-markdown" => {
                self.go(View::Tools);
                self.dispatch(show(Layer::Python, ""), cx);
                if v == "python-markdown" {
                    self.dispatch(
                        Choose("ext_template".into(), python_tools::MARKDOWN.into()),
                        cx,
                    );
                }
            }
            "contexts" => {
                self.tab = Tab::Agents;
                self.go(View::Contexts)
            }
            "evals" => {
                self.tab = Tab::Agents;
                self.go(View::Evals)
            }
            "wide-script" | "max-script" | "wide-project" | "max-project" => {
                if v.ends_with("script") {
                    self.go(View::Tools);
                    self.dispatch(show(Layer::Script, ""), cx);
                } else {
                    self.open(Modal::Project, String::new());
                }
                self.dispatch(op(if v.starts_with("wide") { Widen } else { Expand }), cx);
            }
            "delete-tool" => {
                self.go(View::Tools);
                self.data.ext.catalog.push(Definition {
                    id: "demo".into(),
                    name: "Report".into(),
                    command: "/usr/bin/true".into(),
                    seconds: 30,
                    ..Default::default()
                });
                self.dispatch(show(Layer::Script, "demo"), cx);
                self.dispatch(op(ArchiveItem), cx);
            }
            "script-files" | "markdown-result" | "markdown-chat" => {
                self.go(View::Tools);
                let profile = self.profile.as_ref().unwrap();
                profile
                    .create_script(
                        &mut self.data,
                        "script",
                        "Archive",
                        python_tools::MARKDOWN,
                        "",
                    )
                    .unwrap();
                if v == "script-files" {
                    self.dispatch(show(Layer::Script, "script"), cx);
                    self.panel.overlay_scroll.scroll_to_bottom();
                } else {
                    self.data.new_chat(String::new(), String::new());
                    let tool = self
                        .data
                        .ext
                        .catalog
                        .iter()
                        .find(|d| d.id == "script")
                        .unwrap();
                    let file = tool.output_folder().unwrap().join("example.md");
                    std::fs::write(&file, "# Sample").unwrap();
                    self.data.chats[0].events.push(json!({"action":{"tool":tool.id},"result":{"revision":tool.revision(),"template":tool.template,"status":0,"output":json!({"file":file}).to_string()}}));
                    let key = self.data.current.clone();
                    profile
                        .copy_markdown(&key, tool, &mut self.data.chats[0].events[0])
                        .unwrap();
                    if v == "markdown-chat" {
                        self.tab = Tab::Code;
                        self.go(View::Files);
                    } else {
                        self.go(View::Chat);
                        self.dispatch(show(Layer::Flow, &key), cx);
                        self.dispatch(op(Expand), cx);
                    }
                }
            }
            "script" | "command-input" => {
                self.go(View::Tools);
                self.dispatch(show(Layer::Script, ""), cx);
                if v == "command-input" {
                    self.put("ext_input_type", "argv");
                    self.panel.overlay_scroll.scroll_to_bottom();
                }
            }
            "page-builder" | "page-unlimited" => {
                self.go(View::Tools);
                self.dispatch(self.tool_editor("save_page"), cx);
                if v == "page-unlimited" {
                    self.put("page_mode", "No limit");
                }
                self.panel.dialog_scroll.scroll_to_bottom();
            }
            "google" | "google-limits" => {
                self.go(View::Tools);
                self.dispatch(self.tool_editor("search"), cx);
                if v == "google-limits" {
                    self.panel.dialog_scroll.scroll_to_bottom();
                }
            }
            "builtin-tool" => {
                self.go(View::Tools);
                self.dispatch(self.tool_editor("research_plan"), cx);
            }
            "groups" | "group" | "edit-group" | "delete-group" => {
                self.go(View::Tools);
                self.panel.section = "Groups".into();
                if v != "groups" {
                    self.dispatch(
                        show(Layer::Group, if v == "group" { "" } else { "web-research" }),
                        cx,
                    );
                }
                if v == "delete-group" {
                    self.dispatch(op(ArchiveItem), cx);
                }
            }
            "reply-authorization"
            | "reply-draft"
            | "reply-saved"
            | "reply-review"
            | "reply-delivery" => {
                let account = Account {
                    id: "test".into(),
                    project: "example".into(),
                    provider: "Zoho".into(),
                    oauth: true,
                    email: "inbox@example.org".into(),
                    host: "com".into(),
                };
                self.go(View::Connections);
                self.data.projects.push(Project {
                    id: "example".into(),
                    name: "Studio".into(),
                    ..Default::default()
                });
                self.data.ext.mail.push(account.clone());
                self.put("project_account", "example");
                self.dispatch(op(MailSettings("Talk2Machine".into(), "test".into())), cx);
                if v != "reply-authorization" {
                    self.dispatch(show(Layer::Inbox, "test"), cx);
                    self.data.ext.reply_accounts.insert("test".into());
                    self.panel.message = json!({"id":"12.34.56","subject":"Chat","from":"sender@example.org","body":"What is the next step?"});
                    self.put("ext_reply", "Review the updated design.");
                    if v == "reply-saved" || v == "reply-draft" {
                        let draft = self.get("ext_reply").to_owned();
                        self.put(
                            "ext_answer_stamp",
                            zoho::replies::approval(&account, &self.panel.message, &draft),
                        );
                        self.put("ext_trace",json!({"request":{"messages":[{"content":zoho::replies::prompt(&self.panel.message).unwrap()}]},"response":{"message":{"content":draft}},"answer":draft}).to_string());
                        if v == "reply-saved" {
                            self.dispatch(op(SaveAnswer), cx);
                        }
                    }
                    if v == "reply-review" {
                        self.dispatch(op(ReviewReply(true)), cx);
                    }
                    if v == "reply-delivery" {
                        self.data.ext.deliveries.insert(
                            zoho::replies::key(&account, &self.panel.message),
                            json!({"status":"Sent"}),
                        );
                    }
                }
            }
            "zoho" | "zoho-imap" | "mail" | "mail-connected" | "mail-check" | "mail-oauth"
            | "mail-pending" => {
                self.go(View::Connections);
                self.data.projects.push(Project {
                    id: "example".into(),
                    name: "Studio".into(),
                    ..Default::default()
                });
                self.put("project_account", "example");
                let provider = match v.as_str() {
                    "zoho" => "Talk2Machine",
                    "zoho-imap" => "Zoho",
                    _ => "Gmail",
                };
                let saved = matches!(v.as_str(), "mail-connected" | "mail-check");
                if saved {
                    self.data.ext.mail.push(Account {
                        id: "mail".into(),
                        project: "example".into(),
                        provider: "Gmail".into(),
                        email: "inbox@example.org".into(),
                        host: "imap.gmail.com".into(),
                        ..Default::default()
                    });
                }
                self.dispatch(
                    op(MailSettings(
                        provider.into(),
                        if saved { "mail".into() } else { String::new() },
                    )),
                    cx,
                );
                if v == "mail-check" {
                    self.put("ext_change", "true");
                }
                if v == "mail-oauth" {
                    self.put("ext_oauth", "true");
                    self.panel.page_scroll.scroll_to_bottom();
                }
                if v == "mail-pending" {
                    self.panel.sign_in = Some(Cancel::default());
                }
            }
            "mailboxes" => {
                self.data.projects.push(Project {
                    id: "studio".into(),
                    name: "Studio".into(),
                    ..Default::default()
                });
                self.data.project = "studio".into();
                self.go(View::Connections);
                for name in ["work", "research"] {
                    self.data.ext.mail.push(Account {
                        id: name.into(),
                        email: format!("{name}@example.org"),
                        provider: "Gmail".into(),
                        project: "studio".into(),
                        host: "imap.gmail.com".into(),
                        oauth: true,
                    });
                }
            }
            "yaml" => {
                self.dispatch(Nav(Tab::Agents), cx);
                self.open(Modal::Agent, String::new());
                self.dispatch(TabYaml, cx);
            }
            "skip" => self.focus_field("#skip"),
            "reflection" => {
                self.data.new_chat(REFLECTION.into(), String::new());
                self.data.reflection = Some(PathBuf::from("/example/src/desktop"));
                self.data.chats[0].title = "Reflection".into();
                self.go(View::Chat);
            }
            "menu" => self.menu = true,
            _ => {}
        }
    }
}
impl Render for Desktop {
    fn render(&mut self, w: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.panel.fade_chat != self.data.current {
            self.panel.message_fades.clear();
            self.panel.fade_chat.clone_from(&self.data.current);
        }
        self.panel.message_fades.retain(|_, (start, _, on)| {
            let animating = start.elapsed().as_millis() < 160;
            if animating {
                w.request_animation_frame();
            }
            *on || animating
        });

        if SMOKE_HOME.get().is_some() {
            assert!(
                !self.blocked && self.profile.is_some(),
                "Clean profile did not open"
            );
            w.on_next_frame(|window, cx| {
                let size = window.viewport_size();
                assert!(size.width > px(300.) && size.height > px(300.));
                println!("Koala frame ready");
                cx.quit();
            });
            w.request_animation_frame();
        }
        self.sync_panel_screen(w, cx);
        if self.model_selector_disabled(&self.panel.dropdown) {
            self.panel.dropdown.clear();
            self.panel.picker.get_mut().take();
            self.panel.picker_start.get_mut().take();
        }
        if let Some(t) = &mut self.terminal {
            let active = w.is_window_active();
            // The offscreen macOS process never receives key-window events.
            // Supply only the platform input to these two focused fixtures.
            #[cfg(feature = "snapshots")]
            let active = active
                || matches!(
                    std::env::var("BB_VIEW").as_deref(),
                    Ok("terminal-bar" | "terminal-line")
                );
            t.focus_changed(
                active
                    && self.view == View::Files
                    && self.editor.key == "terminal"
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && !self.menu
                    && self.panel.file_menu.is_none()
                    && self.panel.dropdown.is_empty(),
            );
        }
        if !cx.has_active_drag() {
            self.panel.drop_target = None;
        }
        if self.view == View::Page {
            let address = self
                .scoped_page(&self.page)
                .map(Page::preview_address)
                .unwrap_or_default();
            if self.get("preview_address") != address {
                if self.editor.key == "preview_address" {
                    self.editor = Editor::default();
                }
                self.put("preview_address", address);
            }
        }
        self.search_streams(cx);
        // GPUI tests render on worker threads. WebKit requires the main thread.
        // The snapshot application exercises the native views on that thread.
        if !cfg!(test) {
            self.website(w, cx);
        }
        self.dark = self.data.theme == "Dark"
            || (self.data.theme == "System"
                && matches!(
                    w.appearance(),
                    WindowAppearance::Dark | WindowAppearance::VibrantDark
                ));
        self.fields.borrow_mut().clear();
        self.panel.focused_code.set(None);
        self.keyboard_action.borrow_mut().take();
        let width = logical(w.viewport_size().width);
        let height = logical(w.viewport_size().height);
        let mobile = width <= 600.;
        if !mobile && self.panel.mobile && self.menu {
            self.menu = false;
            self.dismiss_row_menu(false);
        }
        if mobile != self.panel.mobile
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.panel.full
        {
            if mobile && !self.menu && self.editor.key.starts_with("#area-tab/") {
                self.focus_field("#open-navigation");
            } else if !mobile && self.editor.key == "#open-navigation" {
                self.focus_field(&format!("#area-tab/{:?}", self.tab));
            }
        }
        self.panel.mobile = mobile;
        self.panel.touch_seen |= w.last_input_was_touch();
        self.panel.keyboard_focus = w.last_input_was_keyboard();
        self.panel.single_column = width <= 480.;
        self.panel.viewport_height = height;
        self.panel.viewport_width = width;
        if self.panel.dropdown.is_empty() {
            self.panel.picker.get_mut().take();
        }
        let sidebar = if mobile || self.panel.full || self.data.reflection.is_some() {
            0.
        } else {
            self.navigation_width(width)
        };
        let main = width - sidebar;
        // Read the current offset before layout. A deferred scroll from
        // the previous frame can overwrite a wheel or scrollbar gesture.
        let transcript = self.view == View::Chat
            || (!self.panel.full
                && !self.showing_agents()
                && matches!(self.view, View::Files | View::Page | View::Workspace));
        let at_bottom = self.history.offset().y <= -self.history.max_offset().y;
        if self.scroll || at_bottom && transcript {
            self.history.scroll_to_bottom();
            self.scroll = false;
        }
        let has_sheet = matches!(self.view, View::Evals | View::Contexts | View::Activity);
        let has_overlay = self.panel.overlay.is_some();
        let has_dialog = self.modal.is_some() || has_overlay || self.panel.pick_chat_project;
        self.panel.behind_dialog = (mobile && self.menu) || has_sheet || has_dialog;
        let reader =
            if self.panel.overlay == Some(Layer::Flow) && !self.get("ext_detail").is_empty() {
                Some(format!(
                    "record/{}/{}/{}",
                    self.panel.key,
                    self.get("ext_index"),
                    self.get("ext_detail")
                ))
            } else {
                None
            };
        self.panel.reading.get_mut().begin(
            reader.as_deref().unwrap_or(&self.data.current),
            self.editor.key == "#reading" && (reader.is_some() || !self.panel.behind_dialog),
        );
        self.panel.summary_reading.get_mut().begin(
            &self.data.current,
            self.editor.key == "#summary" && !self.panel.behind_dialog,
        );
        self.panel.focus_announced.set(false);
        self.panel.screen_reader = w.is_a11y_active();
        let mut root =
            desktop_menu::attach(row().id("desktop-root"), self.open_summary().is_some(), cx)
                .role(Role::Application)
                .aria_label("Koala")
                .size_full()
                .relative()
                .track_focus(&self.focus)
                .on_action(cx.listener(|app, _: &QuitApp, w, cx| {
                    app.close_desktop(true, w, cx);
                }))
                .on_action(cx.listener(|app, _: &OpenReflection, _, cx| {
                    if app.modal.is_none() && app.panel.overlay.is_none() {
                        app.dispatch(op(Reflection), cx);
                    }
                }))
                .on_action(cx.listener(|app, _: &SettingsWindow, _, cx| {
                    if app.modal.is_none() && app.panel.overlay.is_none() {
                        app.dispatch(Go(View::Settings), cx)
                    }
                }))
                .on_action(cx.listener(|app, _: &NewConversation, _, cx| {
                    if app.modal.is_none() && app.panel.overlay.is_none() {
                        app.dispatch(PickChatProject, cx)
                    }
                }))
                .on_action(cx.listener(|app, _: &ShowHistory, _, cx| {
                    if app.modal.is_none() && app.panel.overlay.is_none() {
                        app.dispatch(Go(View::History), cx)
                    }
                }))
                .on_action(cx.listener(|app, _: &ShowWorkspace, _, cx| {
                    if app.modal.is_none() && app.panel.overlay.is_none() {
                        app.dispatch(ToggleWorkspace, cx)
                    }
                }))
                .bg(self.bg())
                .text_color(self.ink())
                .text_size(px(15.))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|app, _, _, cx| {
                        if app.panel.provider_menu {
                            app.panel.provider_menu = false;
                            cx.notify();
                        }
                        if matches!(app.editor.key.as_str(), "#reading" | "#summary") {
                            app.panel.summary_reading.get_mut().clear();
                            app.panel.reading.get_mut().clear();
                            app.editor = Editor::default();
                            cx.notify();
                        }
                    }),
                )
                .on_key_down(cx.listener(Self::keys))
                .on_mouse_move(cx.listener(Self::drag))
                .on_mouse_up(MouseButton::Left, cx.listener(Self::release));
        self.mascot.begin_render(w.scale_factor());
        if self.blocked {
            self.mascot.pause();
            #[cfg(feature = "snapshots")]
            if let Ok(path) = std::env::var("BB_SNAPSHOT") {
                w.on_next_frame(move |window, cx| {
                    window.render_to_image().unwrap().save(path).unwrap();
                    cx.quit();
                });
            }
            return root.child(self.startup_panel(cx));
        }
        self.read_visible_activity();
        let skip =
            (!self.panel.behind_dialog).then(|| self.hit("Skip to content", SkipContent, cx));
        if sidebar > 0. {
            root = root.child(self.sidebar(sidebar, cx));
            self.fields.borrow_mut().push("#sidebar-divider".into());
        }
        self.panel.content_start = self.fields.borrow().len();
        let workspace = matches!(self.view, View::Files | View::Workspace | View::Page);
        self.panel.narrow = main <= 640.;
        let mut body = col().h_full().flex_1();
        if !workspace {
            body = body.child(self.header(main, mobile, cx));
        }
        if !self.recovery.failure.is_empty() {
            body = body.child(self.sync_bar(cx));
        }
        if !self.error.is_empty() && self.modal.is_none() {
            body = body.child(self.problem());
        }
        let content = if matches!(self.view, View::Files | View::Workspace | View::Page) {
            self.panel.available = main;
            let split = main > 640.;
            if !split && self.panel.drag_width {
                self.workspace_key("escape", false);
            }
            let pane_width = if split && !self.panel.full {
                self.workspace_width()
            } else {
                main
            };
            let pane_height = if split || self.panel.full {
                height
            } else {
                height * if self.view == View::Files { 0.30 } else { 0.40 }
            };
            self.panel.pane_height =
                (pane_height - if self.panel.narrow { 123. } else { 146. }).max(80.);
            if let Some(t) = &mut self.terminal {
                t.resize(
                    pane_width - 30.,
                    (self.panel.pane_height * self.panel.terminal_fraction()
                        - if self.panel.narrow { 53. } else { 67. })
                    .max(48.),
                );
            }
            let panel = self.workspace(pane_width, pane_height, cx);
            if self.panel.full {
                panel
            } else if split {
                row()
                    .flex_1()
                    .min_h_0()
                    .child(
                        col()
                            .h_full()
                            .flex_1()
                            .child(self.header(main - pane_width, mobile, cx))
                            .child(self.beside_workspace(main - pane_width, mobile, cx)),
                    )
                    .child(col().w(px(pane_width)).flex_none().h_full().child(panel))
                    .child(
                        div()
                            .absolute()
                            .right(px(pane_width - 7.))
                            .w(px(14.))
                            .h_full()
                            .cursor(CursorStyle::ResizeLeftRight)
                            .occlude()
                            .id("workspace-resize")
                            .map(|d| self.accessible_splitter(d, false, cx))
                            .when(self.editor.key == "#workspace-divider", |d| {
                                d.child(div().ml(px(6.)).w(px(2.)).h_full().bg(rgb(0x2985ff)))
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|a, e: &MouseDownEvent, _, cx| {
                                    cx.stop_propagation();
                                    a.editor = Editor::new("#workspace-divider", 0);
                                    a.begin_workspace_resize(logical(e.position.x), e.click_count);
                                    cx.notify();
                                }),
                            ),
                    )
            } else {
                col()
                    .flex_1()
                    .child(self.header(main, mobile, cx))
                    .child(self.beside_workspace(main, mobile, cx))
                    .child(
                        col()
                            .h(px(pane_height))
                            .border_t_1()
                            .border_color(self.line())
                            .child(panel),
                    )
            }
        } else if matches!(self.view, View::Chat | View::Activity) {
            self.chat(main, mobile, cx)
        } else {
            self.page_view(main, cx)
        };
        self.mascot.schedule(
            self.window_active && !self.panel.behind_dialog && !has_overlay,
            cx,
        );
        root = root.child(body.child(content));
        if sidebar > 0. {
            root = root.child(self.sidebar_control(sidebar, width, cx));
        }
        if self.editor.key == "#skip"
            && let Some(skip) = skip
        {
            root = root.child(
                skip.absolute()
                    .top(px(8.))
                    .left(px(8.))
                    .p(px(12.))
                    .occlude()
                    .bg(self.ink())
                    .text_color(self.bg())
                    .hover(|d| d.bg(self.ink()))
                    .text_size(px(16.))
                    .line_height(px(19.))
                    .underline()
                    .role(Role::Link)
                    .child("Skip to content")
                    .child(
                        div()
                            .absolute()
                            .left(px(-5.))
                            .top(px(-5.))
                            .right(px(-5.))
                            .bottom(px(-5.))
                            .rounded(px(13.))
                            .border_2()
                            .border_color(self.focus_color()),
                    ),
            );
        }
        if !self.panel.behind_dialog
            && !self.panel.full
            && let Some(preview) = self.file_changes_popover(width, height, cx)
        {
            root = root.child(preview);
        }
        if mobile && self.menu {
            self.panel.behind_dialog = has_sheet || has_dialog;
            self.fields.borrow_mut().clear();
            self.keyboard_action.borrow_mut().take();
            root = root.child(
                row()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(self.overlay_color())
                    .child(self.sidebar((width - 32.).min(310.), cx))
                    .child(
                        self.tab_button("Close navigation", Close, "#close-navigation".into(), cx)
                            .h_full()
                            .flex_1()
                            .rounded_none()
                            .hover(|s| s.bg(rgba(0))),
                    ),
            );
        }
        #[cfg(all(target_os = "macos", not(test)))]
        {
            let owner = SceneOwner {
                tab: self.tab,
                view: self.view,
                chat: self.data.current.clone(),
                project: self.data.project.clone(),
                agent: self.data.browser_agent.clone(),
                page: self.page.clone(),
                folder: self.folder.clone(),
                dark: self.dark,
                menu: self.menu,
                size: w.viewport_size(),
                scale: w.scale_factor(),
            };
            self.panel.backdrop.begin(w, owner);
        }
        // Render the same stack for interactive and captured windows.
        macro_rules! cover {
            ($plane:expr) => {
                #[cfg(all(target_os = "macos", not(test)))]
                {
                    let plane = $plane;
                    let backdrop = &mut self.panel.backdrop;
                    if backdrop.prepare() {
                        w.request_animation_frame();
                        // Block the parent until the foreground sheet is ready.
                        self.fields.borrow_mut().clear();
                        self.keyboard_action.borrow_mut().take();
                        return root.child(div().absolute().inset_0().occlude());
                    }
                    if let Some(image) = backdrop.layer(w, plane) {
                        root = root.child(image);
                    }
                }
            };
        }
        if self.modal == Some(Modal::Demo) && self.demo.playing() {
            w.request_animation_frame();
        }
        if self.context_parent.is_some() {
            self.panel.behind_dialog = true;
            cover!(Plane::ContextParent);
            self.swap_context_parent();
            root = root.child(
                div()
                    .absolute()
                    .inset_0()
                    .id("contexts-origin")
                    .child(self.dialog(Modal::Agent, width, height, cx)),
            );
            self.swap_context_parent();
        }
        if matches!(self.view, View::Evals | View::Contexts | View::Activity) {
            self.fields.borrow_mut().clear();
            self.keyboard_action.borrow_mut().take();
            self.panel.behind_dialog = has_dialog;
            cover!(Plane::Sheet);
            root = root.child(self.sheet(width, height, cx));
        }
        if let Some(m) = self.modal {
            for index in 0..self.parents.len() {
                cover!(Plane::Editor(
                    self.parents[index].modal,
                    self.parents[index].id.clone()
                ));
                root = root.child(self.editor_background(index, width, height, cx));
            }
            if m == Modal::Project && self.panel.section == "Manage connections" {
                cover!(Plane::Editor(Modal::Project, self.editing.clone()));
                root = root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("picker-origin")
                        .child(self.project_under_picker(width, height, cx)),
                );
            }
            if m == Modal::Delete
                && let Some(parent) = self.return_modal
            {
                self.panel.behind_dialog = true;
                cover!(Plane::Editor(parent, self.editing.clone()));
                root = root.child(
                    div()
                        .absolute()
                        .inset_0()
                        .id("removal-origin")
                        .child(self.dialog(parent, width, height, cx)),
                );
            }
            self.fields.borrow_mut().clear();
            self.keyboard_action.borrow_mut().take();
            self.panel.behind_dialog = has_overlay;
            cover!(
                if m == Modal::Project && self.panel.section == "Manage connections" {
                    Plane::Connections
                } else {
                    Plane::Editor(m, self.editing.clone())
                }
            );
            root = root.child(self.dialog(m, width, height, cx));
        }
        if let Some(layer) = self.panel.overlay {
            if layer == Layer::Flow
                && !self.get("ext_detail").is_empty()
                && !self.yes("ext_direct_error")
            {
                self.panel.behind_dialog = true;
                cover!(Plane::Panel(layer, self.panel.key.clone()));
                root = root.child(self.exchange_dialog(&self.panel.key, width, height, cx));
            }
            self.fields.borrow_mut().clear();
            self.keyboard_action.borrow_mut().take();
            let removing = self.removing_tool();
            self.panel.behind_dialog = removing;
            cover!(if layer == Layer::Flow
                && !self.get("ext_detail").is_empty()
                && !self.yes("ext_direct_error")
            {
                Plane::Detail
            } else {
                Plane::Panel(layer, self.panel.key.clone())
            });
            root = root.child(self.layer(layer, width, height, cx));
            if removing {
                self.fields.borrow_mut().clear();
                self.keyboard_action.borrow_mut().take();
                self.panel.behind_dialog = false;
                cover!(Plane::Confirmation);
                root = root.child(self.confirm_tool_removal(width, height, cx));
            }
        }
        if self.panel.pick_chat_project {
            self.panel.behind_dialog = false;
            self.fields.borrow_mut().clear();
            self.keyboard_action.borrow_mut().take();
            root = root.child(self.chat_palette(width, height, cx));
        }
        #[cfg(all(target_os = "macos", not(test)))]
        self.panel.backdrop.finish(w);
        if let Some(picker) = self.panel.picker.get_mut()
            && (picker.key != self.panel.dropdown
                || !self.fields.borrow().contains(&if matches!(
                    picker.key.as_str(),
                    "bench_model" | "ext_host" | "eval_model"
                ) {
                    picker.key.clone()
                } else {
                    format!("#combo/{}", picker.key)
                }))
        {
            self.panel.picker.get_mut().take();
        }
        if self.panel.picker.get_mut().is_none()
            && !self.panel.dropdown.is_empty()
            && !self.panel.dropdown.starts_with("project/")
            && !self.panel.dropdown.starts_with("agent/")
        {
            self.panel.dropdown.clear();
            w.request_animation_frame();
        }
        self.panel.reading.get_mut().finish();
        self.panel.summary_reading.get_mut().finish();
        #[cfg(feature = "snapshots")]
        if let Ok(path) = std::env::var("BB_SNAPSHOT") {
            if self.panel.overlay == Some(panels::Layer::Library)
                && self.panel.evidence_cache.pending.is_some()
            {
                return root;
            }
            #[cfg(target_os = "macos")]
            if std::env::var("BB_VIEW").as_deref() == Ok("browser-review")
                && !self.fixture_review(cx)
            {
                w.request_animation_frame();
                return root;
            }
            // Caret tracking and scroll bars need the first paint pass.
            if (has_sheet
                || self.view == View::Files
                || self.panel.overlay == Some(Layer::Flow)
                || self.path_page()
                || self.view == View::Tools && self.panel.section == "Groups"
                || !self.panel.field_scrolls.borrow().is_empty()
                || self.panel.overlay == Some(Layer::ScopePreview)
                || self.panel.file_preview.open.is_some()
                || self.modal == Some(Modal::Tool)
                || self.modal == Some(Modal::Project) && self.panel.section == "Manage connections"
                || self.editor.revealing() && self.fields.borrow().contains(&self.editor.key)
                || self.data.chat().is_some_and(|c| !c.messages.is_empty()))
                && self.snapshot_frames
                    < if has_sheet && !self.panel.field_scrolls.borrow().is_empty() {
                        2
                    } else {
                        1
                    }
            {
                // A new sheet gutter can reflow its nested text fields.
                self.snapshot_frames += 1;
                w.request_animation_frame();
                return root;
            }
            #[cfg(target_os = "macos")]
            let embedded = if (self.panel.overlay == Some(Layer::Publishing)
                && self.platform.public_preview.is_some())
                || self.view == View::Page
                    && self.platform.page.is_some()
                    && self.platform.history & 4 == 0
                    && self.panel.overlay.is_none()
                    && self.modal.is_none()
                    && !self.menu
            {
                let Some(rect) = platform::capture(&path) else {
                    w.request_animation_frame();
                    return root;
                };
                Some(rect)
            } else {
                None
            };
            w.on_next_frame(move |window, cx| {
                let mut image = window.render_to_image().unwrap();
                #[cfg(target_os = "macos")]
                if let Some([x, y, w, h]) = embedded {
                    let scale = f64::from(image.width()) / f64::from(f32::from(px(width)));
                    let site = image::open(format!("{path}.site.png"))
                        .unwrap()
                        .resize_exact(
                            (w * scale).round() as u32,
                            (h * scale).round() as u32,
                            image::imageops::FilterType::Triangle,
                        )
                        .into_rgba8();
                    image::imageops::overlay(
                        &mut image,
                        &site,
                        (x * scale).round() as i64,
                        (y * scale).round() as i64,
                    );
                }
                image.save(&path).unwrap();
                cx.quit();
            });
        }
        root
    }
}
impl Desktop {
    fn failure_banner(&self, c: &Chat, mobile: bool, cx: &mut Context<Self>) -> Div {
        let danger = rgb(if self.dark { 0xff817d } else { 0xba2623 });
        let mut banner = row()
            .w_full()
            .flex_none()
            .flex_wrap()
            .gap(px(12.))
            .mb(px(14.))
            .border_1()
            .rounded(px(8.))
            .px(px(14.))
            .py(px(12.))
            .text_size(px(13.))
            .line_height(px(20.8))
            .text_color(danger)
            .border_color(rgb(if self.dark { 0x714446 } else { 0xeac8c8 }))
            .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }));
        let mut message = div()
            .id("chat-failure-message")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Alert).aria_label(c.error.clone())
            })
            .min_w_0()
            .when(mobile, |d| d.w_full().flex_none())
            .when(!mobile, |d| d.flex_1());
        if let Some(i) = c.failure_index() {
            let mut summary = col().min_w_0().child(c.error.clone());
            if let Some(reason) = c.banner_reason(i) {
                summary = summary.child(
                    div()
                        .mt(px(3.9))
                        .text_size(px(11.05))
                        .line_height(px(17.68))
                        .child(format!("Reason: {reason}")),
                );
            }
            message = message.child(
                self.hit("View error JSON", op(ShowFailure(c.id.clone(), false)), cx)
                    .w_full()
                    .child(summary),
            );
        } else {
            message = message.child(c.error.clone());
        }
        banner = banner.child(message).child(self.copy_error_button(
            &c.id,
            ErrorSource::Banner(c.failure_index()),
            &c.error,
            danger,
            cx,
        ));
        if c.failed_response().is_some() {
            banner = banner.child(
                self.hit(
                    "View model response",
                    op(ShowFailure(c.id.clone(), true)),
                    cx,
                )
                .min_h(px(40.8))
                .text_color(danger)
                .underline()
                .child("View model response"),
            );
        }
        banner
            .child(
                self.hit(
                    "Retry",
                    if c.agent.is_empty() {
                        Retry
                    } else {
                        show(Layer::RetryRun, &c.id)
                    },
                    cx,
                )
                .min_h(px(40.8))
                .text_color(danger)
                .underline()
                .child("Retry"),
            )
            .child(
                self.hit("Dismiss error", op(DismissFailure(c.id.clone())), cx)
                    .size(px(40.))
                    .justify_center()
                    .child(self.tinted_mark(Mark::Close, 20., danger)),
            )
    }
}
