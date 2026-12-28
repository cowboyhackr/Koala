use super::*;
use panels::MoveRow;

#[derive(Clone, PartialEq)]
pub struct Target {
    pub project: String,
    pub anchor: Option<String>,
    pub after: bool,
}

// Project names are unique within one legacy section and one area.
// Keep IDs as selection values. Labels must never modify stored names or model context.
#[derive(Default)]
pub struct ProjectLabels {
    counts: std::collections::HashMap<String, [usize; 2]>,
    sections: std::collections::HashMap<String, String>,
}
impl ProjectLabels {
    pub fn label(&self, p: &Project, mixed: bool) -> String {
        let counts = self
            .counts
            .get(&p.name.to_lowercase())
            .copied()
            .unwrap_or_default();
        let mut name = String::new();
        if mixed && counts[usize::from(!p.code)] > 0 {
            name.push_str(if p.code { "Code · " } else { "Chats · " });
        }
        name.push_str(&p.name);
        if counts[usize::from(p.code)] > 1
            && let Some(section) = self.sections.get(&p.legacy_section)
        {
            name.push_str(&format!(" ({section})"));
        }
        name
    }
}
impl Store {
    pub fn section_name(&self, p: &Project) -> String {
        let sections = &self.ext.legacy_sections;
        sections
            .iter()
            .find(|s| s["id"] == p.legacy_section)
            .and_then(|s| s["name"].as_str())
            .filter(|s| !s.is_empty())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                let mut name = String::from("Unfiled projects");
                while sections.iter().any(|s| {
                    s["name"]
                        .as_str()
                        .is_some_and(|n| n.eq_ignore_ascii_case(&name))
                }) {
                    name.push_str(" (default)");
                }
                name
            })
    }
    pub fn project_labels(&self) -> ProjectLabels {
        let mut labels = ProjectLabels::default();
        for p in &self.projects {
            labels.counts.entry(p.name.to_lowercase()).or_default()[usize::from(p.code)] += 1;
        }
        for p in &self.projects {
            if labels.counts[&p.name.to_lowercase()][usize::from(p.code)] > 1 {
                labels
                    .sections
                    .entry(p.legacy_section.clone())
                    .or_insert_with(|| self.section_name(p));
            }
        }
        labels
    }
    pub fn project_choices(&self, mixed: bool) -> Vec<(String, String)> {
        let labels = self.project_labels();
        self.projects
            .iter()
            .filter(|p| mixed || !p.code)
            .map(|p| (p.id.clone(), labels.label(p, mixed)))
            .collect()
    }
    pub fn check_project_name(&self, p: &Project, name: &str) -> Result<()> {
        if p.name == name {
            return Ok(());
        }
        if name.encode_utf16().count() > 60 {
            return Err("Use no more than 60 characters.".into());
        }
        let lower = name.to_lowercase();
        if self.projects.iter().any(|other| {
            other.id != p.id
                && other.code == p.code
                && other.legacy_section == p.legacy_section
                && other.name.to_lowercase() == lower
        }) {
            return Err("This name is already in use.".into());
        }
        Ok(())
    }

    pub fn project_position(&self, id: &str, code: bool) -> usize {
        self.projects
            .iter()
            .filter(|p| p.code == code)
            .take_while(|p| p.id != id)
            .count()
    }
    pub fn position_project(&mut self, id: &str, to: usize) {
        let Some(p) = self.projects.iter().find(|p| p.id == id) else {
            return;
        };
        let indices = self
            .projects
            .iter()
            .enumerate()
            .filter(|(_, v)| v.code == p.code)
            .map(|(n, _)| n)
            .collect::<Vec<_>>();
        let from = self.project_position(id, p.code);
        let to = to.min(indices.len() - 1);
        // Keep slots belonging to the other workspace in their original places.
        if from < to {
            for n in from..to {
                self.projects.swap(indices[n], indices[n + 1]);
            }
        } else {
            for n in (to..from).rev() {
                self.projects.swap(indices[n], indices[n + 1]);
            }
        }
    }
    pub fn move_chat(&mut self, id: &str, target: &Target) -> Result<()> {
        let from = self
            .chats
            .iter()
            .position(|c| c.id == id && c.agent.is_empty() && !c.archived)
            .ok_or("Chat unavailable.")?;
        let dest = &target.project;
        let source = &self.chats[from].project;
        let code = |id: &str| -> Result<bool> {
            if id.is_empty() {
                return Ok(false);
            }
            self.projects
                .iter()
                .find(|p| p.id == id)
                .map(|p| p.code)
                .ok_or_else(|| "Project unavailable.".into())
        };
        if code(source)? != code(dest)? {
            return Err("Select a project in the same workspace.".into());
        }
        let slot = if let Some(anchor) = &target.anchor {
            if id == anchor {
                return Ok(());
            }
            let n = self
                .chats
                .iter()
                .position(|c| {
                    c.id == *anchor && c.project == *dest && c.agent.is_empty() && !c.archived
                })
                .ok_or("The destination chat moved.")?;
            n + usize::from(target.after)
        } else {
            self.chats
                .iter()
                .rposition(|c| c.project == *dest && c.agent.is_empty())
                .map_or(0, |n| n + 1)
        };
        let mut chat = self.chats.remove(from);
        if chat.project != *dest {
            let mut drafts = self.ext.moved_drafts.remove(id).unwrap_or_default();
            if !chat.draft.is_empty() {
                drafts.insert(chat.project.clone(), std::mem::take(&mut chat.draft));
            } else {
                drafts.remove(&chat.project);
            }
            chat.move_to(dest);
            chat.draft = drafts.remove(dest).unwrap_or_default();
            if !drafts.is_empty() {
                self.ext.moved_drafts.insert(id.to_owned(), drafts);
            }
        }
        self.chats.insert(slot - usize::from(from < slot), chat);
        if let Some(p) = self.projects.iter_mut().find(|p| p.id == *dest) {
            p.folded = false;
        }
        if self.current == id {
            self.project = dest.clone();
        }
        Ok(())
    }
}
impl Desktop {
    pub fn remember_conversation(&mut self) {
        if self.data.current.is_empty()
            || self.tab == Tab::Agents
            || self.data.project == REFLECTION
        {
            return;
        }
        let slot = usize::from(self.tab == Tab::Code);
        if self.panel.area_chat[slot] != self.data.current
            && self
                .data
                .chat()
                .is_some_and(|c| !c.archived && c.agent.is_empty() && c.project != REFLECTION)
        {
            self.panel.area_chat[slot].clone_from(&self.data.current);
        }
    }
    pub fn restore_conversation(&mut self, code: bool) {
        let preferred = &self.panel.area_chat[usize::from(code)];
        let mut candidates = self.data.chats.iter().filter(|c| {
            !c.archived
                && c.agent.is_empty()
                && c.project != REFLECTION
                && if c.project.is_empty() {
                    !code
                } else {
                    self.data
                        .projects
                        .iter()
                        .any(|p| p.id == c.project && p.code == code)
                }
        });
        let first = candidates.next();
        let c = if first.is_some_and(|c| c.id == *preferred) || preferred.is_empty() {
            first
        } else {
            candidates.find(|c| c.id == *preferred).or(first)
        };
        self.data.current = c.map(|c| c.id.clone()).unwrap_or_default();
        self.data.project = c.map(|c| c.project.clone()).unwrap_or_default();
    }
    pub fn project_area(&self) -> bool {
        self.data
            .projects
            .iter()
            .find(|p| p.id == self.editing)
            .map_or(self.tab == Tab::Code, |p| p.code)
    }
    pub fn relocate(&mut self, id: &str, target: &Target) -> Result<()> {
        if self.jobs.contains_key(id) {
            return Err("Stop the current request before moving this chat.".into());
        }
        let changing = self.data.current == id && self.data.project != target.project;
        if changing && self.view == View::Files && self.get("source") != self.original {
            return Err("Save or discard the file changes first.".into());
        }
        self.data.move_chat(id, target)?;
        if changing {
            self.stop_speech();
            self.load_draft();
            self.sync_workbench(self.view);
            self.page.clear();
            if matches!(self.view, View::Page | View::Workspace) {
                self.go(View::Chat);
            }
        }
        Ok(())
    }
    fn place(&mut self, item: &MoveRow, t: &Target) -> Result<()> {
        if item.project {
            let code = self.tab == Tab::Code;
            if !self
                .data
                .projects
                .iter()
                .any(|p| p.id == item.id && p.code == code)
                || !self
                    .data
                    .projects
                    .iter()
                    .any(|p| p.id == t.project && p.code == code)
            {
                return Err("Project unavailable.".into());
            }
            let src = self.data.project_position(&item.id, code);
            let dst = self.data.project_position(&t.project, code);
            if src != dst {
                self.data.position_project(
                    &item.id,
                    dst + usize::from(t.after) - usize::from(src < dst),
                );
            }
        } else {
            self.relocate(&item.id, t)?;
        }
        self.persist();
        Ok(())
    }
    pub fn drop_row(
        &self,
        row: Div,
        project: &str,
        anchor: Option<String>,
        cx: &mut Context<Self>,
    ) -> Div {
        let target = Target {
            project: project.into(),
            anchor,
            after: false,
        };
        let hovered = self
            .panel
            .drop_target
            .as_ref()
            .filter(|t| t.project == target.project && t.anchor == target.anchor);
        row.relative()
            .when_some(hovered, |d, t| {
                d.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .h(px(2.))
                        .bg(rgb(0x2985ff))
                        .when(t.after, |v| v.bottom_0())
                        .when(!t.after, |v| v.top_0()),
                )
            })
            .on_drag_move(cx.listener({
                let target = target.clone();
                move |app, event: &DragMoveEvent<MoveRow>, _, cx| {
                    if !event.bounds.contains(&event.event.position) {
                        return;
                    }
                    let mut dest = target.clone();
                    dest.after = event.drag(cx).project == dest.anchor.is_some()
                        || event.event.position.y >= event.bounds.center().y;
                    if app.panel.drop_target.as_ref() != Some(&dest) {
                        app.panel.drop_target = Some(dest);
                        cx.notify();
                    }
                }
            }))
            .on_drop(cx.listener(move |app, info: &MoveRow, _, cx| {
                let t = app
                    .panel
                    .drop_target
                    .take()
                    .filter(|v| v.project == target.project && v.anchor == target.anchor)
                    .unwrap_or_else(|| target.clone());
                if let Err(e) = app.place(info, &t) {
                    app.error = e;
                }
                cx.notify();
            }))
    }
    pub fn nudge_row(&mut self, down: bool) -> bool {
        let active = self.keyboard_action.borrow().clone();
        let (is_project, id) = match active {
            Some(Fold(id)) => (true, id),
            Some(Select(id)) => (false, id),
            _ => return false,
        };
        let mut t = Target {
            project: String::new(),
            anchor: None,
            after: down,
        };
        let ids: Vec<_> = if is_project {
            self.data
                .projects
                .iter()
                .filter(|p| p.code == (self.tab == Tab::Code))
                .map(|p| p.id.clone())
                .collect()
        } else {
            let Some(c) = self
                .data
                .chats
                .iter()
                .find(|c| c.id == id && c.agent.is_empty())
            else {
                return false;
            };
            t.project = c.project.clone();
            self.data
                .chats
                .iter()
                .filter(|v| !v.archived && v.agent.is_empty() && v.project == t.project)
                .map(|v| v.id.clone())
                .collect()
        };
        if let Some(i) = ids.iter().position(|v| v == &id)
            && let Some(other) = ids.get(if down { i + 1 } else { i.wrapping_sub(1) })
        {
            if is_project {
                t.project = other.clone();
            } else {
                t.anchor = Some(other.clone());
            }
            if let Err(e) = self.place(
                &MoveRow {
                    project: is_project,
                    id,
                    title: String::new(),
                },
                &t,
            ) {
                self.error = e;
            }
        }
        true
    }
}
impl Desktop {
    fn row_items(&self, key: &str) -> Vec<(&'static str, Cmd)> {
        use panels::{Layer, show};
        if let Some(id) = key.strip_prefix("project/")
            && self.tab != Tab::Agents
            && self
                .data
                .projects
                .iter()
                .any(|p| p.id == id && p.code == (self.tab == Tab::Code))
        {
            vec![
                ("Edit project", Open(Modal::Project, id.into())),
                ("Manage chats", show(Layer::Records, id)),
            ]
        } else if let Some(id) = key.strip_prefix("agent/")
            && self.tab == Tab::Agents
            && self.data.agents.iter().any(|a| a.id == id)
        {
            vec![
                ("Run Now", Run(id.into())),
                ("Agent Settings", Open(Modal::Agent, id.into())),
                ("Manage runs", show(Layer::Runs, id)),
            ]
        } else {
            Vec::new()
        }
    }
    pub fn agent_busy(&self, id: &str) -> bool {
        self.data
            .chats
            .iter()
            .any(|c| c.agent == id && self.jobs.contains_key(&c.id))
    }
    pub fn first_menu_item(&self, k: &str) -> usize {
        usize::from(
            k.strip_prefix("agent/")
                .is_some_and(|id| self.agent_busy(id)),
        )
    }
    pub fn dismiss_row_menu(&mut self, focus: bool) -> bool {
        let k = &self.panel.dropdown;
        if !(k.starts_with("project/") || k.starts_with("agent/")) {
            return false;
        }
        if focus || self.editor.key == "#row-menu-active" {
            self.focus_field(&format!("#row-menu/{k}"));
        }
        self.panel.dropdown.clear();
        true
    }
    pub fn tab_from_menu(&mut self, shift: bool) {
        let next = {
            let fields = self.fields.borrow();
            fields
                .iter()
                .position(|f| *f == self.editor.key)
                .map(|index| {
                    fields[if shift {
                        (index + fields.len() - 1) % fields.len()
                    } else {
                        (index + 1) % fields.len()
                    }]
                    .clone()
                })
        };
        if let Some(next) = next {
            self.focus_and_reveal(&next);
        }
    }
    pub fn row_menu_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) -> bool {
        if self.panel.dropdown.is_empty() {
            return false;
        }
        let items = self.row_items(&self.panel.dropdown);
        let n = items.len();
        if n == 0 {
            return false;
        }
        let first = self.first_menu_item(&self.panel.dropdown);
        let i = self.panel.row_choice.clamp(first, n - 1);
        match key {
            "up" => self.panel.row_choice = if i == first { n - 1 } else { i - 1 },
            "down" => self.panel.row_choice = if i == n - 1 { first } else { i + 1 },
            "home" => self.panel.row_choice = first,
            "end" => self.panel.row_choice = n - 1,
            "enter" | "space" => self.dispatch(items[i].1.clone(), cx),
            "escape" | "tab" => {
                self.dismiss_row_menu(true);
                if key == "tab" {
                    self.tab_from_menu(shift);
                }
            }
            _ => {}
        }
        cx.notify();
        true
    }
    pub fn row_actions(
        &self,
        project: bool,
        id: &str,
        name: &str,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        use panels::{Operation::Dropdown, op};
        use widgets::*;
        let key = format!("{}/{id}", if project { "project" } else { "agent" });
        let open = self.panel.dropdown == key;
        let kind = if project {
            "Project actions"
        } else {
            "Agent actions"
        };
        let focus = self.editor.key == format!("#row-menu/{key}")
            || self
                .keyboard_action
                .borrow()
                .as_ref()
                .is_some_and(|cmd| match cmd {
                    Fold(k) | New(k) => project && k == id,
                    Extra(panels::Operation::AgentPage(k) | panels::Operation::FoldAgent(k)) => {
                        !project && k == id
                    }
                    Open(Modal::Agent, k) => !project && k == id,
                    Extra(Dropdown(k)) => k == &key,
                    _ => false,
                });
        let trigger = self
            .hit(kind, op(Dropdown(key.clone())), cx)
            .aria_label(format!("{kind} for {name}"))
            .tooltip(screens::tip(format!("Actions for {name}")))
            .aria_expanded(open)
            .w(px(if self.panel.mobile {
                44.
            } else if project {
                30.
            } else {
                32.
            }))
            .h(px(if self.panel.mobile { 44. } else { 32. }))
            .flex_none()
            .justify_center()
            .relative()
            .when(
                !open && !focus && !self.menu && !self.panel.show_actions(),
                |d| d.invisible().group_hover("project", |s| s.visible()),
            )
            .child("···");
        if !open {
            return trigger;
        }
        let mut menu = col()
            .id("row-actions-menu")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Menu).aria_label(format!("Actions for {name}"))
            })
            .occlude()
            .rounded(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(self.line())
            .shadow(vec![BoxShadow {
                inset: false,
                color: rgba(0x00000022).into(),
                offset: point(px(0.), px(4.)),
                blur_radius: px(8.),
                spread_radius: px(0.),
            }])
            .p(px(4.))
            .w(px(144.))
            .text_size(px(16.))
            .line_height(px(18.))
            .on_mouse_down_out(cx.listener(|a, _, _, cx| {
                if a.dismiss_row_menu(false) {
                    cx.notify();
                }
            }));
        let first = self.first_menu_item(&key);
        for (i, (label, action)) in self.row_items(&key).into_iter().enumerate() {
            let selected = self.panel.row_choice.max(first) == i;
            let hover = self.hover();
            let item = row()
                .id(("row-action", i))
                .min_h(px(34.))
                .rounded(px(5.))
                .px(px(12.))
                .child(label)
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::MenuItem)
                        .aria_label(label)
                        .aria_selected(selected)
                        .when(selected && !self.panel.focus_announced.replace(true), |d| {
                            d.aria_active_descendant()
                        })
                })
                .when(i < first, |d| {
                    d.opacity(0.5).aria_description("Already running")
                })
                .when(i >= first, |d| {
                    d.cursor_pointer()
                        .when(selected, |d| d.bg(hover))
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.dispatch(action.clone(), cx);
                        }))
                });
            menu = menu.child(item);
        }
        trigger.child(
            div()
                .absolute()
                .right_0()
                .top(px(if self.panel.mobile { 46. } else { 34. }))
                .child(deferred(
                    anchored()
                        .anchor(Anchor::TopRight)
                        .snap_to_window_with_margin(px(6.))
                        .child(menu),
                )),
        )
    }
}

// Do not write a transient drag to the profile. Escape and window resize restore
// the saved preference even if another command saves the profile mid-drag.
pub struct SidebarDrag {
    offset: f32,
    preview: Option<f32>,
}

fn sidebar_max(viewport: f32) -> f32 {
    (viewport - 360.).clamp(220., 520.)
}

pub fn sidebar_width(preference: f32, viewport: f32) -> f32 {
    let preferred = if (220. ..=520.).contains(&preference) {
        preference
    } else if viewport <= 760. {
        232.
    } else {
        252.
    };
    preferred.min(sidebar_max(viewport)).round()
}

impl Desktop {
    pub fn navigation_width(&self, viewport: f32) -> f32 {
        sidebar_width(
            self.dragging
                .as_ref()
                .and_then(|d| d.preview)
                .unwrap_or(self.data.sidebar),
            viewport,
        )
    }

    fn set_sidebar(&mut self, value: f32) {
        if self.data.sidebar != value {
            self.data.sidebar = value;
            self.dirty = true;
        }
    }
    pub fn start_sidebar(&mut self, x: f32, viewport: f32, reset: bool) {
        if self.panel.behind_dialog || self.blocked || self.panel.full || viewport <= 600. {
            return;
        }
        self.focus_field("#sidebar-divider");
        self.dragging = None;
        if reset {
            self.set_sidebar(0.);
        } else {
            self.dragging = Some(SidebarDrag {
                offset: self.navigation_width(viewport) - x,
                preview: None,
            });
        }
    }
    pub fn drag_sidebar(&mut self, x: f32, viewport: f32) {
        if let Some(d) = self.dragging.as_mut() {
            d.preview = Some((x + d.offset).clamp(220., sidebar_max(viewport)).round());
        }
    }
    pub fn end_sidebar(&mut self, cancel: bool) -> bool {
        if let Some(drag) = self.dragging.take() {
            if !cancel && let Some(value) = drag.preview {
                self.set_sidebar(value)
            }
            return true;
        }
        false
    }
    pub fn sidebar_key(&mut self, key: &str, shift: bool, viewport: f32) -> bool {
        if key == "escape" {
            return self.end_sidebar(true);
        }
        if self.panel.behind_dialog || self.blocked || self.panel.full || viewport <= 600. {
            return false;
        }
        let width = self.navigation_width(viewport);
        let step = if shift { 50. } else { 10. };
        let max = sidebar_max(viewport);
        let value = match key {
            "home" => 220.,
            "end" => max,
            "left" => width - step,
            "right" => width + step,
            _ => return false,
        };
        self.end_sidebar(true);
        self.set_sidebar(value.clamp(220., max).round());
        true
    }
    pub fn sidebar_control(
        &self,
        width: f32,
        viewport: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let focus = self.editor.key == "#sidebar-divider";
        let active = focus || self.dragging.is_some();
        let highlight = rgb(0x2985ff);
        let mut divider = div()
            .id("sidebar-divider")
            .absolute()
            .top_0()
            .left(px(width - 4.))
            .w(px(8.))
            .h_full()
            .cursor(CursorStyle::ResizeLeftRight)
            .group("sidebar-divider")
            .child(
                div()
                    .absolute()
                    .left(px(3.))
                    .w(px(2.))
                    .h_full()
                    .when(active, |d| d.bg(highlight))
                    .group_hover("sidebar-divider", move |s| s.bg(highlight)),
            );
        if self.panel.behind_dialog {
            return divider;
        }
        divider = divider
            .role(Role::Splitter)
            .aria_label("Resize navigation")
            .aria_orientation(Orientation::Vertical)
            .aria_numeric_value(width as f64)
            .aria_min_numeric_value(220.)
            .aria_max_numeric_value(sidebar_max(viewport) as f64)
            .aria_numeric_value_step(10.)
            .when(focus && !self.panel.focus_announced.replace(true), |d| {
                d.aria_active_descendant()
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|a, e: &MouseDownEvent, w, cx| {
                    cx.stop_propagation();
                    a.start_sidebar(
                        logical(e.position.x),
                        logical(w.viewport_size().width),
                        e.click_count == 2,
                    );
                    cx.notify();
                }),
            );
        for (action, key) in [
            (AccessibleAction::Increment, "right"),
            (AccessibleAction::Decrement, "left"),
        ] {
            let entity = cx.weak_entity();
            divider = divider.on_a11y_action(action, move |_, w, cx| {
                let _ = entity.update(cx, |a, cx| {
                    if a.sidebar_key(key, false, logical(w.viewport_size().width)) {
                        cx.notify()
                    }
                });
            });
        }
        divider
    }
}
