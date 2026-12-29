use super::*;
use panels::{Operation::*, *};
use widgets::*;
fn heading(text: &str) -> Div {
    bold(text.to_owned()).text_size(px(16.)).mt(px(12.))
}
pub struct Picker {
    pub key: String,
    items: Vec<(String, String)>,
    active: Option<usize>,
    disabled: Option<String>,
    pub(super) scroll: ScrollHandle,
    prefix: String,
    typed: Option<std::time::Instant>,
}

impl Picker {
    fn new(
        key: &str,
        selected: &str,
        items: Vec<(String, String)>,
        disabled: Option<String>,
    ) -> Self {
        let active = items
            .iter()
            .position(|(id, _)| id == selected && Some(id) != disabled.as_ref())
            .or_else(|| {
                items
                    .iter()
                    .position(|(id, _)| Some(id) != disabled.as_ref())
            });
        let scroll = ScrollHandle::new();
        if let Some(i) = active {
            scroll.scroll_to_item(i);
        }
        Self {
            key: key.into(),
            items,
            active,
            disabled,
            scroll,
            prefix: String::new(),
            typed: None,
        }
    }
    fn advance(&mut self, key: &str) {
        let Some(i) = self.active else { return };
        let mut enabled = self
            .items
            .iter()
            .enumerate()
            .filter(|(_, (id, _))| Some(id) != self.disabled.as_ref())
            .map(|(index, _)| index);
        let next = match key {
            "home" => enabled.next(),
            "end" => enabled.next_back(),
            "up" => enabled.rev().find(|j| *j < i),
            "down" => enabled.find(|j| *j > i),
            _ if key.chars().count() == 1 => {
                let now = std::time::Instant::now();
                if self
                    .typed
                    .is_none_or(|t| now.duration_since(t).as_millis() > 750)
                {
                    self.prefix.clear();
                }
                self.typed = Some(now);
                let letter = key.to_lowercase();
                let repeat = self.prefix == letter;
                if !repeat {
                    self.prefix.push_str(&letter);
                }
                let start = if self.prefix == letter { i + 1 } else { i };
                (start..start + self.items.len())
                    .map(|j| j % self.items.len())
                    .find(|&j| {
                        let (id, label) = &self.items[j];
                        Some(id) != self.disabled.as_ref()
                            && label.to_lowercase().starts_with(&self.prefix)
                    })
            }
            _ => None,
        };
        if key.len() > 1 {
            self.prefix.clear();
        }
        if let Some(j) = next {
            self.active = Some(j);
            self.scroll.scroll_to_item(j);
        }
    }
}

impl Desktop {
    fn unavailable_option(&self, key: &str, value: &str) -> bool {
        match key {
            "connection_type" => value == "OpenAI API (disabled)",
            "model" | "routine" => {
                !value.is_empty() && !self.data.models.iter().any(|m| m == value)
            }
            "provider" => {
                !matches!(value, "" | "add-local-model")
                    && !self
                        .data
                        .connections
                        .iter()
                        .any(|c| c.id == value && c.local.is_some())
            }
            _ => false,
        }
    }
    fn pick_value(&mut self, key: String, value: String, cx: &mut Context<Self>) {
        if self.panel.dropdown != key || self.unavailable_option(&key, &value) {
            return;
        }
        if key == "open_files" {
            self.panel.dropdown.clear();
            if self.view == View::Files && self.modal.is_none() && self.panel.overlay.is_none() {
                let target = value.strip_prefix("close:").unwrap_or(&value);
                if let Some(index) = self
                    .panel
                    .tabs
                    .iter()
                    .position(|tab| tab.option_id(&self.data.current) == target)
                {
                    let active = self.panel.tabs[index].active(self);
                    if target == value && !active {
                        self.dispatch(op(SwitchFile(index)), cx);
                    } else if target != value && active {
                        self.dispatch(op(CloseFile(index)), cx);
                    }
                }
            }
            cx.notify();
            return;
        }
        if matches!(key.as_str(), "bench_model" | "ext_host" | "eval_model") {
            if self.suggestion_key() == Some(key.as_str())
                && (if key == "ext_host" {
                    crate::mail::ZOHO_IMAP.contains(&value.as_str())
                } else if key == "eval_model" {
                    self.rate_models().contains(&value)
                } else {
                    self.data.models.contains(&value)
                })
            {
                self.panel.dropdown.clear();
                let old = self.get(&key).to_owned();
                self.editor.remember(&old, 0..old.len(), &value, false);
                let end = value.len();
                self.editor.after_insert(end, end);
                self.update_field(&key, value);
                cx.notify();
            }
            return;
        }
        let parent = (self.view, self.modal, self.panel.overlay);
        self.dispatch(Choose(key.clone(), value), cx);
        if parent == (self.view, self.modal, self.panel.overlay) && self.editor.key.is_empty() {
            self.focus_field(&format!("#combo/{key}"));
        }
    }
    pub fn picker_key(&mut self, key: &str, held: bool, cx: &mut Context<Self>) -> bool {
        let k = if let Some(field) = self.suggestion_key() {
            if self.editor.marked.is_some() {
                return false;
            }
            if self.panel.dropdown.is_empty() {
                if !matches!(key, "down" | "up") {
                    return false;
                }
                self.panel.dropdown = field.into();
                self.panel.picker.get_mut().take();
                self.panel
                    .picker_start
                    .replace((key == "up").then(|| "end".into()));
                return true;
            }
            if !matches!(key, "enter" | "tab" | "escape" | "up" | "down") {
                return false;
            }
            field
        } else if let Some(k) = self.editor.key.strip_prefix("#combo/") {
            k
        } else {
            return false;
        };
        if !self.fields.borrow().contains(&self.editor.key) {
            return false;
        }
        if self.panel.dropdown.is_empty() {
            if !matches!(key, "up" | "down" | "home" | "end" | "enter" | "space")
                && key.chars().count() != 1
            {
                return false;
            }
            if held {
                return true;
            }
            let k = k.to_owned();
            self.dispatch(op(Dropdown(k)), cx);
            if matches!(key, "home" | "end") || key.chars().count() == 1 {
                self.panel.picker_start.replace(Some(key.into()));
            }
            return true;
        }
        if self.panel.dropdown != k {
            return false;
        }
        match key {
            "escape" | "tab" => {
                self.panel.dropdown.clear();
                self.panel.picker.get_mut().take();
                cx.notify();
                return key != "tab";
            }
            "enter" | "space" if !held => {
                if let Some(picker) = self.panel.picker.get_mut()
                    && picker.key == k
                    && let Some(i) = picker.active
                {
                    let value = picker.items[i].0.clone();
                    self.pick_value(k.to_owned(), value, cx);
                }
            }
            _ => {
                if let Some(picker) = self.panel.picker.get_mut() {
                    picker.advance(key)
                }
            }
        }
        true
    }

    pub(super) fn model_selector_disabled(&self, key: &str) -> bool {
        matches!(key, "model" | "provider" | "network_model")
            && (self.server_check
                || !self.jobs.is_empty()
                || key == "model" && self.data.models.is_empty())
    }
    pub fn combo(
        &self,
        k: &str,
        label: &str,
        value: &str,
        items: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let mut container = col()
            .gap(px(
                if k.starts_with("access_") || k.starts_with("record_") {
                    6.
                } else if k.starts_with("eval_") {
                    10.
                } else if k.starts_with("google_") || k == "page_mode" {
                    8.
                } else {
                    6.
                },
            ))
            .flex_none();
        if !label.is_empty() {
            container = container.child(
                bold(label.to_owned())
                    .text_size(px(13.))
                    .when(
                        matches!(
                            self.modal,
                            Some(Modal::Agent | Modal::Tool | Modal::Connection)
                        ) || matches!(
                            self.panel.overlay,
                            Some(
                                panels::Layer::Group
                                    | panels::Layer::Script
                                    | panels::Layer::Python
                            )
                        ),
                        |d| d.font_weight(FontWeight(525.)),
                    )
                    .when(k.starts_with("eval_"), |d| {
                        d.line_height(px(16.)).font_weight(FontWeight(550.))
                    }),
            )
        }
        let shown = items
            .iter()
            .find(|(i, _)| i == value)
            .map(|(_, v)| v.as_str())
            .unwrap_or(value)
            .to_owned();
        let disabled = self.model_selector_disabled(k);
        let title = if label.is_empty() {
            match k {
                "model" => "Active model",
                "ext_chat" => "Chat",
                "ext_match" => "Field occurrence",
                "ext_index" => "Event",
                "mailbox" => "Mailbox",
                "ext_mode" => "Context request",
                "ext_person" => "Person",
                "ext_lookup" => "Manual lookup",
                "workspace_page" => "Workspace tasks",
                "open_files" => "Open files",
                "request_mode" => "Tool-call limit",
                "routine" => "Connector and first tool decisions",
                "parallel" => "Concurrent scheduled agents",
                _ => k,
            }
        } else {
            label
        };
        let trigger = if disabled {
            row()
                .id(SharedString::from(format!("inactive-{k}")))
                .rounded(px(8.))
                .when(!self.panel.behind_dialog, |d| {
                    d.aria_label(title.to_owned())
                        .aria_description("Unavailable")
                })
                .opacity(0.6)
        } else {
            self.hit(title, op(Dropdown(k.into())), cx)
        };
        container = container.child(
            trigger
                .when(!self.panel.behind_dialog, |d| {
                    d.role(Role::ComboBox)
                        .aria_value(shown.to_owned())
                        .aria_expanded(self.panel.dropdown == k)
                })
                .h(px(if self.panel.mobile { 46. } else { 45. }))
                .px(px(13.))
                .when(self.modal == Some(Modal::Agent) || k == "position", |d| {
                    d.pl(px(17.))
                        .text_color(self.ink())
                        .font_weight(FontWeight::NORMAL)
                })
                .gap(px(if matches!(k, "ext_mode" | "ext_chat") {
                    0.
                } else {
                    8.
                }))
                .when(
                    matches!(k, "ext_mode" | "ext_chat" | "provider" | "model"),
                    |d| d.pl(px(17.)),
                )
                .border_1()
                .border_color(if self.panel.dropdown == k {
                    rgb(0x339cff)
                } else {
                    self.control_line()
                })
                .bg(self.control())
                .when(
                    k.starts_with("eval_")
                        || k.starts_with("access_")
                        || k.starts_with("record_")
                        || matches!(k, "ext_person" | "ext_lookup" | "ext_import_person"),
                    |d| {
                        d.h(px(44.))
                            .bg(self.side())
                            .rounded(px(6.))
                            .font_weight(FontWeight::MEDIUM)
                            .when(self.panel.dropdown != k, |d| d.border_color(self.line()))
                    },
                )
                .child(
                    div()
                        .text_size(px(
                            if k.starts_with("eval_")
                                || k.starts_with("access_")
                                || k.starts_with("record_")
                                || matches!(k, "ext_person" | "ext_lookup" | "ext_import_person")
                            {
                                13.
                            } else if self.panel.mobile {
                                16.
                            } else {
                                14.
                            },
                        ))
                        .truncate()
                        .child(shown.to_owned()),
                )
                .child(space())
                .pr(px(if self.modal.is_some() { 0. } else { 4. }))
                .child(if self.modal.is_some() {
                    self.symbol("chevron", 20.)
                } else {
                    self.symbol("chevron-muted", 16.)
                }),
        );
        self.option_popup(
            container,
            k,
            if label.is_empty() { &shown } else { label },
            value,
            items,
            cx,
        )
    }
    pub(super) fn suggestion_key(&self) -> Option<&'static str> {
        if self.editor.key == "eval_model"
            && self.view == View::Evals
            && self.get("eval_tab") == "Costs"
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.menu
        {
            return Some("eval_model");
        }
        if self.benchmark_editing() && !self.data.models.is_empty() {
            return Some("bench_model");
        }
        (self.editor.key == "ext_host"
            && self.mail_detail()
            && self.get("mail_provider") == "Zoho"
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.menu
            && self.panel.sign_in.is_none())
        .then_some("ext_host")
    }
    pub(super) fn imap_input(&self, cx: &mut Context<Self>) -> Div {
        let field = self
            .field("ext_host", "IMAP server", 44., cx)
            .gap(px(8.))
            .line_height(px(16.));
        if self.suggestion_key() != Some("ext_host") || self.panel.dropdown != "ext_host" {
            return field;
        }
        let current = self.get("ext_host");
        let filter = current.trim().to_ascii_lowercase();
        let all = crate::mail::ZOHO_IMAP.contains(&filter.as_str());
        let items = crate::mail::ZOHO_IMAP
            .iter()
            .copied()
            .filter(|host| all || host.contains(&filter))
            .map(|host| (host.to_owned(), host.to_owned()))
            .collect();
        self.option_popup(field, "ext_host", "IMAP server", current, items, cx)
    }
    pub(super) fn benchmark_editing(&self) -> bool {
        self.editor.key == "bench_model"
            && self.view == View::Model
            && self.yes("bench")
            && self.panel.bench_stop.is_none()
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.menu
    }
    pub(super) fn rate_input(&self, cx: &mut Context<Self>) -> Div {
        self.model_input("eval_model", "Model", cx)
    }
    pub(super) fn benchmark_input(&self, cx: &mut Context<Self>) -> Div {
        self.model_input("bench_model", "Model name", cx)
    }
    fn model_input(&self, key: &str, label: &str, cx: &mut Context<Self>) -> Div {
        let field = self.field(key, label, 44., cx);
        if self.panel.dropdown != key || self.suggestion_key() != Some(key) {
            return field;
        }
        let current = self.get(key);
        let rates;
        let models = if key == "eval_model" {
            rates = self.rate_models();
            &rates
        } else {
            &self.data.models
        };
        let needle = current.trim().to_lowercase();
        let filter = !models.iter().any(|m| m == current);
        let choices = models
            .iter()
            .filter(|m| !filter || m.to_lowercase().contains(&needle))
            .map(|m| (m.clone(), m.clone()))
            .collect();
        self.option_popup(field, key, label, current, choices, cx)
    }
    fn option_popup(
        &self,
        mut container: Div,
        k: &str,
        label: &str,
        value: &str,
        items: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Div {
        if !self.panel.behind_dialog && self.panel.dropdown == k && items.is_empty() {
            self.panel.picker.take();
        }
        if !self.panel.behind_dialog && self.panel.dropdown == k && !items.is_empty() {
            let disabled = match k {
                "connection_type" => Some("OpenAI API (disabled)".to_owned()),
                _ if self.unavailable_option(k, value) => Some(value.to_owned()),
                _ => None,
            };
            let mut picker = match self.panel.picker.take() {
                Some(picker)
                    if picker.key == k && picker.items == items && picker.disabled == disabled =>
                {
                    picker
                }
                _ => Picker::new(k, value, items, disabled),
            };
            if let Some(key) = self.panel.picker_start.take() {
                picker.advance(&key);
            }
            let bounds = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
            let trigger = bounds.clone();
            let owner = k.to_owned();
            let mut list = col()
                .id(SharedString::from(format!("menu-{k}")))
                .role(Role::ListBox)
                .aria_label(label.to_owned())
                .occlude()
                .w(px((self.panel.viewport_width - 16.).clamp(80., 336.)))
                .max_h(px((self.panel.viewport_height - 16.).clamp(44., 224.)))
                .track_scroll(&picker.scroll)
                .overflow_y_scroll()
                .border_1()
                .border_color(self.line())
                .shadow_md()
                .p(px(4.))
                .rounded(px(8.))
                .bg(self.bg())
                .on_mouse_down_out(cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    if app.panel.dropdown == owner && !trigger.get().contains(&e.position) {
                        app.panel.dropdown.clear();
                        cx.notify();
                    }
                }));
            for (i, (id, name)) in picker.items.iter().enumerate() {
                let selected = id == value;
                let active = picker.active == Some(i);
                let hover = self.hover();
                let item = row()
                    .id(("choice", i))
                    .role(Role::ListBoxOption)
                    .aria_label(name.clone())
                    .aria_selected(selected)
                    .flex_none()
                    .h(px(34.))
                    .px(px(10.))
                    .gap(px(6.))
                    .rounded(px(5.))
                    .child(div().flex_1().min_w_0().truncate().child(name.clone()))
                    .when(selected, |d| d.child("✓"))
                    .when(active, |d| d.bg(hover).aria_active_descendant());
                list = list.child(if picker.disabled.as_ref() != Some(id) {
                    let cmd = (k.to_owned(), id.clone());
                    item.cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .on_click(cx.listener(move |app, _, _, cx| {
                            cx.stop_propagation();
                            app.pick_value(cmd.0.clone(), cmd.1.clone(), cx);
                        }))
                } else {
                    item.text_color(self.muted())
                        .aria_description("Unavailable")
                });
            }
            self.panel.picker.replace(Some(picker));
            container = container
                .relative()
                .on_children_prepainted(move |children, _, _| {
                    if let Some(b) = children.iter().rev().find(|b| b.size.height > px(0.)) {
                        bounds.set(*b)
                    }
                })
                .child(div().absolute().left_0().bottom(px(-4.)).child(deferred(
                    anchored().snap_to_window_with_margin(px(6.)).child(list),
                )));
        }
        container
    }
    pub fn dropdown(&self, k: &str, label: &str, options: &[&str], cx: &mut Context<Self>) -> Div {
        self.combo(
            k,
            label,
            self.get(k),
            options
                .iter()
                .map(|s| (s.to_string(), s.to_string()))
                .collect(),
            cx,
        )
    }
    pub(super) fn tool_editor(&self, id: &str) -> Cmd {
        match self
            .data
            .ext
            .catalog
            .iter()
            .find(|d| d.id == id && !d.archived)
        {
            Some(d) => show(
                if d.python.is_empty() {
                    Layer::Script
                } else {
                    Layer::Python
                },
                id,
            ),
            None => ToolInfo(id.to_owned()),
        }
    }
    pub fn grants(&self, tools: bool, cx: &mut Context<Self>) -> Div {
        let project = self.modal == Some(Modal::Project);
        let manage = project && !tools && self.panel.section == "Manage connections";
        let mut body = col()
            .gap(px(if manage || project && tools { 0. } else { 4. }))
            .flex_none();
        let prefix = if tools { "tool/" } else { "conn/" };
        let mut items = if tools {
            self.data
                .definitions()
                .into_iter()
                .filter(|(id, _, _)| project || self.data.available(id))
                .map(|(id, name, _)| (id, name, true))
                .collect::<Vec<_>>()
        } else {
            self.data
                .connections
                .iter()
                .filter(|c| c.local.is_none())
                .map(|c| (c.id.clone(), c.name.clone(), true))
                .collect()
        };
        if project {
            for id in self.selected(prefix) {
                if !items.iter().any(|(k, _, _)| k == &id) {
                    items.push((
                        id,
                        if tools {
                            "Unavailable tool"
                        } else {
                            "Unavailable connection"
                        }
                        .into(),
                        false,
                    ));
                }
            }
            if !tools && !manage {
                items.retain(|(id, _, _)| self.yes(&format!("conn/{id}")));
            }
        }
        if manage {
            for c in self
                .data
                .ext
                .disabled_connections
                .iter()
                .filter(|c| c.local.is_none())
            {
                body = body.child(
                    row()
                        .gap(px(8.))
                        .child(self.label(c.name.clone()).flex_1().truncate())
                        .child(self.label("Disabled"))
                        .child(
                            self.button("Edit", Open(Modal::Connection, c.id.clone()), cx)
                                .aria_label(format!("Edit connection: {}", c.name))
                                .h(px(32.)),
                        ),
                );
            }
        }
        if items.is_empty()
            && !(manage
                && self
                    .data
                    .ext
                    .disabled_connections
                    .iter()
                    .any(|c| c.local.is_none()))
        {
            body = body.child(
                self.label("No project connections")
                    .when(manage, |d| d.text_color(self.ink()))
                    .when(!manage, |d| d.pl(px(2.)))
                    .text_size(px(14.))
                    .line_height(px(20.))
                    .py(px(if manage { 4.5 } else { 6. })),
            );
        }
        let mut first = true;
        for chunk in items.chunks(if project && (self.panel.single_column || !tools) {
            1
        } else {
            2
        }) {
            let mut r = row()
                .gap(px(if project && tools { 12. } else { 8. }))
                .flex_none();
            for (id, label, known) in chunk {
                if project && !tools && !manage {
                    r = r.child(div().py(px(6.)).text_size(px(13.)).child(label.clone()));
                    continue;
                }
                let key = format!("{prefix}{id}");
                let mut cell = row().flex_1().min_w_0().group("grant").child(
                    self.check(&key, label, self.yes(&key), cx)
                        .when(manage, |d| d.min_h(px(44.)).gap(px(10.)).text_size(px(14.)))
                        .when(project && tools, |d| {
                            d.min_h(px(36.))
                                .gap(px(10.))
                                .font_weight(FontWeight::MEDIUM)
                        })
                        .flex_1()
                        .min_w_0(),
                );
                if *known && project && tools {
                    let edit = self.hit(format!("Edit tool: {label}"), self.tool_editor(id), cx);
                    let focused = self
                        .fields
                        .borrow()
                        .iter()
                        .rev()
                        .take(2)
                        .any(|key| key == &self.editor.key);
                    cell = cell.child(
                        edit.w(px(24.))
                            .h(px(28.))
                            .flex_none()
                            .justify_center()
                            .child(self.mark(Mark::Edit, 16.))
                            .when(
                                !self.panel.touch_seen && !self.panel.screen_reader && !focused,
                                |d| d.invisible().group_hover("grant", |s| s.visible()),
                            ),
                    );
                } else if *known && manage {
                    cell = cell.child(
                        self.button("Edit", Open(Modal::Connection, id.clone()), cx)
                            .aria_label(format!("Edit connection: {label}"))
                            .text_size(px(13.))
                            .px(px(16.))
                            .h(px(44.)),
                    );
                }
                r = r.child(cell);
            }
            body = body.child(r.when(manage, |d| {
                d.py(px(8.))
                    .when(!first, |d| d.border_t_1().border_color(self.line()))
            }));
            first = false;
        }
        if manage {
            return body;
        }
        let scroll = &self.panel.grant_scroll[usize::from(tools)];
        col()
            .relative()
            .child(
                col()
                    .id(if tools {
                        "project-tools"
                    } else {
                        "project-connections"
                    })
                    .track_scroll(scroll)
                    .overflow_y_scroll()
                    .max_h(px(
                        if project && tools && (self.panel.wide_editor || self.panel.max) {
                            (self.panel.viewport_height * 0.36).min(360.)
                        } else {
                            152.
                        },
                    ))
                    .border_1()
                    .border_color(self.line())
                    .rounded(px(8.))
                    .px(px(12.))
                    .py(px(if project { 6. } else { 12. }))
                    .pr(px(if tools || scroll.max_offset().y > px(0.) {
                        27.
                    } else {
                        12.
                    }))
                    .child(body),
            )
            .child(self.scrollbar(scroll, cx).when(project && tools, |d| {
                d.w(px(15.))
                    .top(px(1.))
                    .right(px(1.))
                    .bottom(px(1.))
                    .rounded_tr(px(7.))
                    .rounded_br(px(7.))
                    .bg(self.control())
                    .border_l_1()
                    .border_color(self.line())
            }))
    }
    pub fn project_connections_dialog(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Div {
        let small = width <= 600.;
        let scroll = &self.panel.grant_scroll[0];
        let heading = self.popup_title(
            "Project connections",
            small,
            Some("project connections"),
            cx,
        );
        let create = self
            .button("New connection", Open(Modal::Connection, String::new()), cx)
            .h(px(44.))
            .w(px(135.))
            .text_size(px(13.));
        let done = self
            .primary("Done", Close, cx)
            .h(px(44.))
            .w(px(if small { 59. } else { 67. }))
            .text_size(px(13.));
        let padding = px(if small { 20. } else { 28. });
        let inset = padding + px(1.);
        let lift = footer_lift(scroll, padding);
        let gutter = scroll.max_offset().y > px(0.);
        let right = inset + px(if gutter { 15. } else { 0. });
        let handle = scroll.clone();
        let panel = col()
            .w(px((width - if small { 20. } else { 32. }).min(560.)))
            .max_h(px(height - if small { 24. } else { 48. }))
            .bg(self.surface())
            .rounded(px(if small { 13. } else { 16. }))
            .shadow(self.dialog_shadow())
            .relative()
            .py(px(1.))
            .on_children_prepainted(move |_, w, _| {
                if lift != footer_lift(&handle, padding)
                    || gutter != (handle.max_offset().y > px(0.))
                {
                    w.request_animation_frame();
                }
            })
            .id("project-connections-dialog")
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Dialog).aria_label("Project connections")
            })
            .child(
                col()
                    .id("project-picker")
                    .min_h_0()
                    .track_scroll(scroll)
                    .overflow_y_scroll()
                    .child(
                        col()
                            .flex_none()
                            .pl(inset)
                            .pr(right)
                            .pt(padding)
                            .pb(padding + px(24.))
                            .child(heading)
                            .child(row().flex_none().child(create).mb(px(8.)))
                            .child(self.grants(false, cx))
                            .when(!self.error.is_empty(), |d| d.child(self.problem())),
                    ),
            )
            .child(
                row()
                    .relative()
                    .bottom(lift)
                    .bg(self.surface())
                    .flex_none()
                    .ml(inset)
                    .mr(right)
                    .border_t_1()
                    .border_color(self.line())
                    .py(px(12.))
                    .justify_end()
                    .child(done),
            )
            .child(self.scrollbar(scroll, cx).right(px(2.)));
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(panel)
    }
    pub fn project_form(&self, width: f32, cx: &mut Context<Self>) -> Div {
        let content_field = |key: &str, label: &'static str, cx: &mut Context<Self>| {
            col()
                .flex_none()
                .mt(px(7.))
                .gap(px(8.))
                .child(bold(label).text_size(px(15.)).line_height(px(18.)))
                .child(self.input(
                    key,
                    label,
                    "",
                    if self.panel.mobile { 128. } else { 116. },
                    cx,
                ))
        };
        let mut body = col().gap(px(24.)).flex_none();
        let exists = self.data.projects.iter().any(|p| p.id == self.editing);
        let n = self
            .data
            .projects
            .iter()
            .filter(|p| p.code == self.project_area())
            .count()
            + usize::from(!exists);
        let identity = row()
            .line_height(px(16.))
            .text_color(self.muted())
            .items_start()
            .gap(px(12.))
            .child(self.field("name", "Name", 44., cx).flex_1())
            .child(
                self.combo(
                    "position",
                    "Order",
                    self.get("position"),
                    (1..=n).map(|i| (i.to_string(), i.to_string())).collect(),
                    cx,
                )
                .w(px(if self.panel.single_column { 80. } else { 96. })),
            );
        let caption = |s: &str| {
            // Individual glyphs already round up to pixel boundaries in GPUI.
            row()
                .id(SharedString::from(format!("caption-{s}")))
                .role(Role::Heading)
                .aria_label(s.to_owned())
                .gap(px(0.04))
                .line_height(px(16.))
                .text_color(self.muted())
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
                .children(s.chars().map(|c| {
                    div().child(if c == ' ' {
                        "\u{a0}".to_owned()
                    } else {
                        c.to_string()
                    })
                }))
        };
        body =
            body.child(identity)
                .child(
                    col()
                        .mt(px(-4.))
                        .gap(px(8.))
                        .child(
                            row()
                                .gap(px(8.))
                                .child(caption("TOOLS"))
                                .child(space())
                                .child(
                                    self.button("Tool groups", Toggle("show_groups".into()), cx)
                                        .h(px(32.))
                                        .px(px(10.))
                                        .text_size(px(12.))
                                        .font_weight(FontWeight(525.)),
                                )
                                .child(
                                    self.hit("New tool", show(Layer::ToolType, ""), cx)
                                        .size(px(if self.panel.mobile { 40. } else { 32. }))
                                        .justify_center()
                                        .child("＋"),
                                ),
                        )
                        .child(self.grants(true, cx))
                        .when(self.yes("show_groups"), |mut d| {
                            d = d.child(
                                bar()
                                    .child(bold("Tool groups"))
                                    .child(space())
                                    .child(self.button("New group", show(Layer::Group, ""), cx)),
                            );
                            for g in &self.data.ext.groups {
                                let added = !g.tools.is_empty()
                                    && g.tools.iter().all(|t| self.yes(&format!("tool/{t}")));
                                let info = col()
                                    .min_w_0()
                                    .gap(px(2.))
                                    .child(bold(g.name.clone()))
                                    .child(
                                        self.label(g.members(&self.data)).line_height(px(18.85)),
                                    );
                                let mut actions = bar();
                                if added || g.tools.is_empty() {
                                    actions = actions.child(self.label(if added {
                                        "Added"
                                    } else {
                                        "No available tools"
                                    }));
                                } else {
                                    actions = actions.child(
                                        self.button("Add group", op(ApplyGroup(g.id.clone())), cx)
                                            .aria_label(format!("Add group: {}", g.name)),
                                    );
                                }
                                actions = actions.child(
                                    self.button("Edit", show(Layer::Group, &g.id), cx)
                                        .aria_label(format!("Edit group: {}", g.name)),
                                );
                                let item = if self.panel.mobile {
                                    col().gap(px(8.)).child(info).child(actions)
                                } else {
                                    row().gap(px(12.)).child(info.flex_1()).child(actions)
                                };
                                let item = item
                                    .flex_none()
                                    .py(px(12.))
                                    .border_b_1()
                                    .border_color(self.line());
                                d = d.child(item);
                            }
                            d
                        }),
                )
                .child(
                    col()
                        .gap(px(8.))
                        .child(
                            bar().child(caption("CONNECTIONS")).child(space()).child(
                                self.hit(
                                    "Manage connections",
                                    op(Section("Manage connections".into())),
                                    cx,
                                )
                                .h(px(36.))
                                .w(px(180.))
                                .gap(px(8.))
                                .px(px(12.))
                                .border_1()
                                .border_color(self.control_line())
                                .bg(self.control())
                                .text_size(px(13.))
                                .font_weight(FontWeight(525.))
                                .child(self.symbol("plug", 16.))
                                .child("Manage connections"),
                            ),
                        )
                        .child(self.grants(false, cx)),
                )
                .child(
                    col()
                        .gap(px(9.))
                        .child(caption("CONTEXT & MEMORY"))
                        .child(
                            bar()
                                .children(["Context", "Memory"].map(|name| {
                                    self.button(
                                        name,
                                        Toggle(format!("show_{}", name.to_lowercase())),
                                        cx,
                                    )
                                    .h(px(44.))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight(525.))
                                    .px(px(if width < 370. { 10. } else { 16. }))
                                }))
                                .child(if exists {
                                    self.button(
                                        "Preview request",
                                        show(Layer::ScopePreview, &self.editing),
                                        cx,
                                    )
                                    .h(px(44.))
                                    .text_size(px(13.))
                                    .font_weight(FontWeight(525.))
                                    .px(px(16.))
                                    .into_any_element()
                                } else {
                                    row()
                                        .flex_none()
                                        .h(px(44.))
                                        .px(px(16.))
                                        .rounded(px(8.))
                                        .border_1()
                                        .border_color(self.control_line())
                                        .opacity(0.5)
                                        .text_size(px(13.))
                                        .font_weight(FontWeight(525.))
                                        .child("Preview request")
                                        .into_any_element()
                                }),
                        )
                        .when(self.yes("show_context"), |d| {
                            d.child(content_field("context", "Context", cx))
                        })
                        .when(self.yes("show_memory"), |d| {
                            d.child(content_field("memory", "Memory", cx))
                        }),
                );
        body
    }
    pub fn agent_form(&self, mobile: bool, cx: &mut Context<Self>) -> Div {
        let heading = |text: &str| {
            heading(text)
                .mt(px(24.))
                .mb(px(12.))
                .text_size(px(if mobile { 14. } else { 16. }))
        };
        let mut body = col()
            .flex_none()
            .gap(px(0.))
            .child(
                self.dropdown("kind", "Agent type", &["General", "Research", "Coding"], cx)
                    .line_height(px(20.)),
            )
            .child(self.field("name", "Name", 44., cx).line_height(px(18.)))
            .when(
                self.data.agents.iter().any(|a| a.id != self.editing)
                    || self.yes("preview")
                    || self.yes("private_tree"),
                |d| {
                    d.child(self.agent_sources(&self.editing, "", cx))
                        .child(self.check(
                            "preview",
                            "Update after a source agent finishes",
                            self.yes("preview"),
                            cx,
                        ))
                        .child(self.check(
                            "private_tree",
                            "Private family tree preview",
                            self.yes("private_tree"),
                            cx,
                        ))
                },
            )
            .child(
                col()
                    .child(
                        row()
                            .child(
                                bold("Instructions")
                                    .text_size(px(13.))
                                    .font_weight(FontWeight(550.)),
                            )
                            .child(space())
                            .when(cfg!(target_os = "macos"), |d| d.child(self.mic("instructions", cx))),
                    )
                    .child(self.input(
                        "instructions",
                        "Instructions",
                        "",
                        if mobile { 128. } else { 116. },
                        cx,
                    )),
            )
            .child(self.field(
                "goal",
                "Goal threshold (optional)",
                if mobile { 102. } else { 93. },
                cx,
            ))
            .child(
                self.check("thinking", "Thinking", self.yes("thinking"), cx)
                    .font_weight(FontWeight(550.))
                    .mt(px(21.)),
            )
            .child(self.agent_connectors(mobile, cx));
        if self.yes("reply_to_chat")
            || self
                .selected("account/")
                .iter()
                .any(|k| self.data.ext.reply_accounts.contains(k))
        {
            body = body.child(self.check(
                "reply_to_chat",
                "Automatically reply to new Chat emails",
                self.yes("reply_to_chat"),
                cx,
            ));
        }
        body = body
            .child(self.agent_tools(mobile, cx))
            .child(heading("Completion requirements"))
            .child(self.field("evidence", "Evidence keys (one per line)", 86., cx))
            .child(self.check(
                "validated_draft",
                "Require a validated draft commit",
                self.yes("validated_draft"),
                cx,
            ))
            .child(self.check(
                "require_page",
                "Require a saved Workspace page",
                self.yes("require_page"),
                cx,
            ))
            .child(self.check(
                "require_checks",
                "Require successful project checks",
                self.yes("require_checks"),
                cx,
            ))
            .child(heading("Recovery"));
        for (k, label) in [
            ("repairs", "Repair attempts"),
            ("retries", "Connection retries"),
            ("delay", "Retry delay (seconds)"),
            ("unchanged", "Unchanged results before recovery"),
        ] {
            body = body.child(self.field(k, label, 42., cx));
        }
        body = body.child(heading("Project connections"));
        let mut found = false;
        for c in self
            .data
            .connections
            .iter()
            .filter(|c| c.local.is_none() && !c.folder_connection())
        {
            let k = format!("conn/{}", c.id);
            body = body.child(self.check(&k, &c.name, self.yes(&k), cx));
            found = true;
        }
        if !found {
            body = body.child(self.label("No project connections"));
        }
        body = body
            .child(heading("Contexts"))
            .child(self.retrieval_controls("", cx));
        for c in self
            .data
            .ext
            .contexts
            .iter()
            .filter(|c| c.visible_to(&self.editing))
        {
            let k = format!("context/{}", c.id);
            body = body.child(self.check(&k, &c.name, self.yes(&k), cx));
            if self.yes(&k) {
                body = body.child(self.rights_form("", &c.id, cx));
            }
        }
        body = body
            .child(heading("Run limits"))
            .child(self.field("context_tokens", "Context tokens", 42., cx))
            .child(self.dropdown(
                "step_mode",
                "Tool-call limit",
                &["Use workspace setting", "Set limit", "No limit"],
                cx,
            ))
            .when(self.get("step_mode") == "Set limit", |d| {
                d.child(self.field("steps", "Tool calls", 42., cx))
            })
            .child(self.dropdown("time_mode", "Time limit", &["Set limit", "No limit"], cx))
            .when(self.get("time_mode") == "Set limit", |d| {
                d.child(self.field("minutes", "Time limit (minutes)", 42., cx))
            })
            .child(self.dropdown(
                "format",
                "Tool decision format",
                &["Prompted JSON", "Enforced JSON", "Native tools"],
                cx,
            ))
            .when(
                [
                    "read_sources",
                    "open_page",
                    "document",
                    "census_reader",
                    "hyper_web_crawler",
                    "webcrawler",
                    "research_browser",
                ]
                .iter()
                .any(|k| self.yes(&format!("tool/{k}")))
                    || !self.get("sources").is_empty()
                    || !self.get("terms").is_empty()
                    || self.yes("direct"),
                |d| {
                    d.child(heading("Sources"))
                        .child(self.field("sources", "Source URLs (one per line)", 158., cx))
                        .child(self.field(
                            "terms",
                            "Match terms (one required group per line, commas mean “or”)",
                            72.,
                            cx,
                        ))
                        .child(self.check(
                            "direct",
                            "Require a direct source check on every run",
                            self.yes("direct"),
                            cx,
                        ))
                },
            )
            .child(heading("Delivery"))
            .child(
                self.combo(
                    "delivery",
                    "Project",
                    self.get("delivery"),
                    std::iter::once((String::new(), "None".into()))
                        .chain(self.data.project_choices(false))
                        .collect(),
                    cx,
                ),
            )
            .when(
                !self.selected("account/").is_empty() && !self.get("delivery").is_empty(),
                |d| {
                    d.child(self.check(
                        "mail_threads",
                        "Create a project chat for each Chat email",
                        self.yes("mail_threads"),
                        cx,
                    ))
                },
            )
            .child(heading("Schedule"))
            .child(
                row()
                    .flex_none()
                    .gap(px(16.))
                    .items_start()
                    .child(
                        self.dropdown(
                            "repeat",
                            "Repeat",
                            if self.yes("tool/research_plan") || self.get("repeat") == "Continuous"
                            {
                                &["Daily", "Hourly", "Every minute", "Continuous"]
                            } else {
                                &["Daily", "Hourly", "Every minute"]
                            },
                            cx,
                        )
                        .flex_1(),
                    )
                    .when(self.get("repeat") == "Daily", |d| {
                        d.child(
                            self.field("time", "Time", if mobile { 49. } else { 47. }, cx)
                                .flex_1(),
                        )
                    }),
            )
            .child(
                self.label(
                    time::OffsetDateTime::now_local()
                        .map(|t| {
                            format!(
                                "Host local time · UTC{:+03}:{:02}",
                                t.offset().whole_hours(),
                                t.offset().minutes_past_hour().unsigned_abs()
                            )
                        })
                        .unwrap_or_else(|_| "Host local time".into()),
                )
                .text_size(px(12.))
                .mt(px(10.)),
            )
            .child(
                self.check("scheduled", "Run on schedule", self.yes("scheduled"), cx)
                    .mt(px(18.))
                    .min_h(px(32.)),
            );
        body
    }
    pub fn layer(&self, layer: Layer, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        if matches!(layer, Layer::Enabled | Layer::OpenPath) {
            return self.project_popup(layer, width, height, cx);
        }
        #[cfg(target_os = "macos")]
        if layer == Layer::Publishing && self.yes("ext_public_preview") {
            let mut content = col()
                .id("public-copy-dialog")
                .role(Role::Dialog)
                .aria_label("Preview public copy")
                .w(px((width - 20.).max(1.)))
                .h(px((height - 24.).max(1.)))
                .p(px(14.))
                .gap(px(12.))
                .rounded(px(12.))
                .bg(self.surface())
                .child(
                    row()
                        .flex_none()
                        .child(bold("Preview public copy"))
                        .child(space())
                        .child(self.button("Back", Close, cx)),
                );
            content = match self
                .platform
                .public_preview
                .as_ref()
                .filter(|(key, _)| key == &self.panel.key)
            {
                Some((_, page)) => {
                    content.child(div().flex_1().min_h_0().w_full().child(page.clone()))
                }
                None => content.child(self.label("Could not open the public copy.")),
            };
            return row()
                .absolute()
                .inset_0()
                .occlude()
                .justify_center()
                .bg(self.overlay_color())
                .child(content);
        }
        let k = &self.panel.key;
        let retry_title = if layer == Layer::RetryRun {
            self.data
                .chats
                .iter()
                .find(|c| c.id == *k)
                .and_then(|c| self.data.agents.iter().find(|a| a.id == c.agent))
                .map(|a| format!("Retry {}", a.settings.name))
        } else {
            None
        };
        let starter = layer == Layer::Python && self.get("ext_revision").is_empty();
        let editing_tool = self
            .data
            .ext
            .catalog
            .iter()
            .find(|v| layer == Layer::Script && v.id == *k)
            .map(|v| format!("Edit {}", v.name));
        let title = match layer {
            Layer::NetworkLogin => return self.network_login(width, height, cx),
            Layer::Publishing => "Review public copy",
            Layer::ImportHistory => "Import chat history",
            Layer::Program => "Code Tool",
            Layer::NewFolder => "New folder",
            Layer::NewDraft if self.yes("ext_is_folder") => "New folder",
            Layer::NewDraft => "New file",
            Layer::Context => "Context",
            Layer::ToolType => "Add tool",
            Layer::Python if starter => "New Python script",
            Layer::Python => "Python script",
            Layer::Script => editing_tool.as_deref().unwrap_or("Add tool"),
            Layer::Group => {
                if self.data.ext.groups.iter().any(|g| g.id == *k) {
                    "Edit group"
                } else {
                    "New group"
                }
            }
            Layer::Records | Layer::Runs => return self.history_dialog(layer, width, height, cx),
            Layer::Enabled => "Project tools",
            Layer::Inbox => return self.inbox(width, height, cx),
            Layer::Tree => return self.family_dialog(k, width, height, cx),
            Layer::Library => return self.library_dialog(k, width, height, cx),
            Layer::Model => return self.download_dialog(width, height, cx),
            Layer::OpenPath => "Open file",
            Layer::File => "New file",
            Layer::Flow if self.get("ext_detail").is_empty() => {
                return self.exchange_dialog(k, width, height, cx);
            }
            Layer::Flow => return self.record_dialog(k, width, height, cx),
            Layer::InspectionReport => "Browser checks",
            Layer::Inspect => return self.details(k, width, height, cx),
            Layer::ScopePreview => return self.preview_context(width, height, cx),
            Layer::ArchiveMemory => return self.memory_archive(width, height, cx),
            Layer::RetryRun => {
                return self.retry_dialog(
                    width,
                    height,
                    retry_title.as_deref().unwrap_or("Retry agent"),
                    cx,
                );
            }
        };
        let mut body = col().flex_none().gap(px(
            if self.panel.mobile && matches!(layer, Layer::Script | Layer::Python) {
                16.
            } else {
                14.
            },
        ));
        let mut actions = bar();
        let mut submit = Some("Save");
        match layer {
            Layer::Publishing => {
                submit = None;
                if let Some(copy) = self.panel.public_copy.as_ref()
                    && let Some((_, _, r)) =
                        self.data.handoffs(None).find(|(_, _, r)| r["id"] == *k)
                    && let Some(destination) = self
                        .data
                        .connections
                        .iter()
                        .find(|c| c.id == r["connectionId"])
                        .and_then(|c| c.pages.as_ref())
                {
                    body = body
                        .child(bold(copy.title.clone()).text_size(px(21.)))
                        .child(self.label(format!(
                            "{} / {} · {}",
                            destination.project,
                            destination.branch,
                            publish::status_label(&r)
                        )));
                    #[cfg(target_os = "macos")]
                    {
                        body = body.child(bar().child(self.button(
                            "Preview public copy",
                            Toggle("ext_public_preview".into()),
                            cx,
                        )));
                    }
                    for post in &copy.posts {
                        body = body.child(
                            self.card()
                                .child(bold(post["title"].as_str().unwrap_or_default().to_owned()))
                                .child(post["body"].as_str().unwrap_or_default().to_owned()),
                        );
                    }
                    for (i, file) in copy.files.iter().enumerate().skip(1) {
                        body = body.child(self.button(
                            &format!("Open media {i} · {}", file.mime),
                            op(ViewMedia(i)),
                            cx,
                        ));
                    }
                    if let Some(msg) = r["error"].as_str() {
                        body = body.child(self.label(msg.to_owned()));
                    }
                    if let Some(url) = publish::published_url(&r) {
                        body = body
                            .child(
                                bar()
                                    .child(self.button(
                                        "Open published site",
                                        op(OpenPublished(k.clone())),
                                        cx,
                                    ))
                                    .child(self.button("Copy verified URL", Copy(url.clone()), cx)),
                            )
                            .child(url);
                    } else if !self.panel.busy
                        && let Some(caption) = publish::review_action(&r)
                    {
                        actions = actions.child(self.primary(caption, op(Publish(k.clone())), cx));
                    }
                }
            }
            Layer::ImportHistory => {
                submit = Some("Import");
                if let Some(h) = &self.panel.import {
                    for p in &h.projects {
                        body = body.child(
                            self.card().child(bold(p.name.clone())).children(
                                h.chats
                                    .iter()
                                    .filter(|c| c.project == p.id)
                                    .map(|c| self.label(c.title.clone())),
                            ),
                        );
                    }
                }
            }
            Layer::Program => {
                submit = None;
                if let Ok(p) = self.program() {
                    let source = p["source"].as_str().unwrap_or("").to_owned();
                    body = body
                        .child(bold(p["name"].as_str().unwrap_or_default().to_owned()))
                        .child(self.prose(
                            p["description"].as_str().unwrap_or(""),
                            "program-use",
                            cx,
                        ))
                        .child(bold(p["filename"].as_str().unwrap_or("").to_owned()))
                        .child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(13.))
                                .p(px(10.))
                                .bg(self.side())
                                .rounded(px(6.))
                                .child(source.clone()),
                        );
                    if let Some(text) = p["runInstructions"].as_str() {
                        body = body.child(bold("Run instructions")).child(self.prose(
                            text,
                            "program-guide",
                            cx,
                        ));
                    } else if let Some(reason) = p["instructionsError"].as_str() {
                        body = body.child(format!("Run instructions unavailable. {reason}"));
                    }
                    if let Ok(index) = k.parse::<usize>()
                        && self
                            .data
                            .chat()
                            .and_then(|c| c.events.get(index))
                            .is_some_and(|event| event["result"]["folder"].is_string())
                    {
                        body = body.child(
                            row()
                                .flex_wrap()
                                .gap(px(8.))
                                .child(self.button("Open in Code", op(OpenProgram(index)), cx))
                                .child(self.button(if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in folder" }, op(RevealUsed(index)), cx)),
                        );
                    }
                    actions = actions
                        .child(self.button("Copy source", Copy(source), cx))
                        .child(self.primary("Save as…", op(ExportProgram), cx));
                }
            }
            Layer::NewDraft if self.yes("ext_is_folder") => {
                submit = Some("Create folder");
                body = body.child(bold(self.get("ext_path").to_owned()));
            }
            Layer::NewDraft => {
                submit = Some("Create file");
                body = body.child(bold(self.get("ext_path").to_string())).child(
                    div()
                        .font_family("Menlo")
                        .text_size(px(13.))
                        .bg(self.side())
                        .p(px(12.))
                        .rounded(px(8.))
                        .child(self.get("ext_draft").to_owned()),
                );
            }
            Layer::ToolType => {
                submit = None;
                body = col()
                    .gap(px(8.))
                    .child(
                        self.button("New Python script", show(Layer::Python, ""), cx)
                            .text_size(px(13.))
                            .font_weight(FontWeight(550.))
                            .px(px(16.))
                            .justify_start()
                            .h(px(44.)),
                    )
                    .child(
                        self.button("Existing command or script", show(Layer::Script, ""), cx)
                            .text_size(px(13.))
                            .font_weight(FontWeight(550.))
                            .px(px(16.))
                            .justify_start()
                            .h(px(44.)),
                    );
            }
            Layer::Python if starter => {
                submit = Some("Create and open");
                body = body
                    .gap(px(16.))
                    .line_height(px(18.))
                    .child(self.dropdown(
                        "ext_template",
                        "Template",
                        &[python_tools::BLANK, python_tools::MARKDOWN],
                        cx,
                    ))
                    .child(self.field("ext_name", "Tool name", 44., cx));
                if self.get("ext_template") == python_tools::MARKDOWN {
                    body = body.child(self.output_controls(
                        width <= 600. && !self.panel.wide_overlay,
                        "Downloads / Koala Scrapes",
                        cx,
                    ));
                }
            }
            Layer::Python | Layer::Script => {
                submit = Some("Save tool");
                let saved = self.data.ext.catalog.iter().any(|d| d.id == *k);
                let permission = |cx: &mut Context<Self>| {
                    self.check(
                        "ext_enabled",
                        "Allow this tool to run with full local access",
                        self.yes("ext_enabled"),
                        cx,
                    )
                };
                body = body
                    .gap(px(14.))
                    .line_height(px(20.))
                    .child(self.field("ext_name", "Name", 44., cx))
                    .when(saved, |d| {
                        d.child(self.tool_id(k, cx)).child(permission(cx))
                    })
                    .child(self.field("ext_summary", "Seven-word summary", 44., cx))
                    .child(self.field(
                        "ext_description",
                        "When to use this tool",
                        if self.panel.mobile { 103. } else { 93. },
                        cx,
                    ))
                    .when(layer == Layer::Script, |d| {
                        d.child(
                            col()
                                .mt(px(3.))
                                .gap(px(6.))
                                .flex_none()
                                .child(bold("Executable path").text_size(px(13.)))
                                .child(self.input(
                                    "ext_command",
                                    "Executable path",
                                    "/usr/bin/python3",
                                    44.,
                                    cx,
                                )),
                        )
                        .child(self.field(
                            "ext_arguments",
                            "Arguments (one per line)",
                            if self.panel.mobile { 128. } else { 116. },
                            cx,
                        ))
                    })
                    .child(
                        self.combo(
                            "ext_input_type",
                            "Model input",
                            self.get("ext_input_type"),
                            [
                                ("none", "None"),
                                ("integer", "Whole number"),
                                ("text", "Text"),
                                ("argv", "Argument list (JSON on stdin)"),
                                ("", "Plain text"),
                            ]
                            .into_iter()
                            .map(|(k, v)| (k.into(), v.into()))
                            .collect(),
                            cx,
                        ),
                    )
                    .child(if self.get("ext_template") == python_tools::MARKDOWN {
                        self.output_controls(width <= 600., "", cx)
                    } else {
                        self.field("ext_directory", "Working directory (optional)", 44., cx)
                    })
                    .when(layer == Layer::Python, |d| {
                        d.child(self.field("ext_python", "Python script", 220., cx))
                    });
                if layer == Layer::Script
                    && (!self.panel.script_paths.is_empty()
                        || self.get("ext_template") == python_tools::MARKDOWN)
                {
                    let mut files = bar().mt(px(-14.));
                    if !self.panel.script_paths.is_empty() {
                        files = files.child(
                            self.button("Open in VS Code", op(ToolFiles(false)), cx)
                                .h(px(44.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD),
                        );
                    }
                    if self.get("ext_template") == python_tools::MARKDOWN {
                        files = files.child(
                            self.button("Open folder", op(ToolFiles(true)), cx)
                                .h(px(44.))
                                .text_size(px(13.))
                                .font_weight(FontWeight::SEMIBOLD),
                        );
                    }
                    body = body.child(files);
                }
                body = body
                    .child(self.field("ext_timeout", "Timeout (seconds)", 44., cx))
                    .when(!saved, |d| d.child(permission(cx)));
                if saved {
                    actions = actions.child(self.remove_tool_button("Delete tool", cx));
                }
            }
            Layer::Group => {
                submit = Some("Save group");
                body = body
                    .child(self.field("ext_name", "Group name", 44., cx))
                    .child(bold("Tools").text_size(px(14.)).mt(px(4.)).mb(px(-4.)));
                for (id, name, desc) in self.data.definitions() {
                    let key = format!("member/{id}");
                    body = body.child(
                        col()
                            .child(
                                self.check(&key, &name, self.yes(&key), cx)
                                    .min_h(px(19.))
                                    .gap(px(10.))
                                    .font_weight(FontWeight::SEMIBOLD),
                            )
                            .child(
                                self.label(desc)
                                    .pl(px(28.))
                                    .line_height(px(19.5))
                                    .text_size(px(13.)),
                            ),
                    );
                }
                if self.data.ext.groups.iter().any(|v| v.id == *k) {
                    actions = actions.child(self.remove_tool_button("Delete group", cx));
                }
            }
            Layer::Context => {
                body = body
                    .child(self.field("ext_name", "Name", 44., cx))
                    .child(self.field("ext_text", "Context", 220., cx));
                if self.data.ext.contexts.iter().any(|v| v.id == *k) {
                    actions = actions.child(self.link_button("Archive", op(ArchiveItem), cx));
                }
                for r in self.data.ext.history.iter().filter(|r| r.owner == *k).rev() {
                    body = body.child(self.link_button(
                        &format!(
                            "Restore {}",
                            crate::layout::timestamp(&json!(r.time * 1000))
                        ),
                        Choose("ext_text".into(), r.text.clone()),
                        cx,
                    ));
                }
            }
            Layer::Records | Layer::Runs | Layer::RetryRun => unreachable!(),
            Layer::Enabled => unreachable!(),
            Layer::Inbox => unreachable!(),
            Layer::Model => unreachable!(),
            Layer::OpenPath => unreachable!(),
            Layer::NewFolder => {
                submit = Some("Create");
                body = body.child(self.field("ext_name", "Folder name", 44., cx));
            }
            Layer::File => {
                submit = Some("Create");
                body = body.child(self.field("ext_name", "File name", 44., cx));
            }
            Layer::InspectionReport => {
                submit = None;
                for item in self.panel.message.as_array().into_iter().flatten() {
                    let mut result = self
                        .card()
                        .child(bold(format!("{} × {}", item["width"], item["height"])));
                    if let Some(issues) = item["issues"].as_array() {
                        if issues.is_empty() {
                            result = result
                                .child(div().text_color(rgb(0x308454)).child("Checks passed"));
                        }
                        for issue in issues.iter().filter_map(|v| v.as_str()) {
                            result = result
                                .child(div().text_color(rgb(0xc56143)).child(issue.to_owned()));
                        }
                    }
                    for sample in item["samples"].as_array().into_iter().flatten() {
                        result = result.child(
                            bar()
                                .child(
                                    self.label(sample[0].as_str().unwrap_or_default().to_owned()),
                                )
                                .child(space())
                                .child(format!("{} × {} · {} px", sample[3], sample[4], sample[5])),
                        );
                    }
                    body = body.child(result);
                }
                if !self.panel.message.is_null() {
                    actions = actions.child(self.button(
                        "Copy JSON",
                        Copy(self.panel.message.to_string()),
                        cx,
                    ));
                }
            }
            Layer::ScopePreview | Layer::ArchiveMemory => unreachable!(),
            Layer::Flow | Layer::NetworkLogin => unreachable!(),
            Layer::Tree => unreachable!(),
            Layer::Inspect => unreachable!(),
            Layer::Library => unreachable!(),
        }
        let editor = matches!(layer, Layer::Script | Layer::Group | Layer::Python);
        let max = editor && self.panel.max_overlay;
        let wide = editor && self.panel.wide_overlay;
        let narrow_editor = width <= 600. && (editor || layer == Layer::ToolType);
        let enlarged = max || wide;
        let inset = if width <= 480. { 20. } else { 28. };
        let mut frame = col()
            .id("native-form-dialog")
            .role(Role::Dialog)
            .aria_label(title.to_owned())
            .w(px((width
                - if max {
                    0.
                } else if narrow_editor {
                    20.
                } else {
                    28.
                })
            .min(if max {
                width
            } else if wide {
                960.
            } else if starter || matches!(layer, Layer::ToolType | Layer::Group | Layer::Script) {
                460.
            } else if matches!(
                layer,
                Layer::ScopePreview | Layer::ArchiveMemory | Layer::Inspect | Layer::Flow
            ) {
                800.
            } else {
                620.
            })))
            .max_h(px(if max {
                height
            } else if narrow_editor {
                height - 24.
            } else {
                height - 48.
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
            .p(px(if narrow_editor {
                21.
            } else if width > 540. {
                28.
            } else {
                18.
            }))
            .relative()
            .when(starter && !narrow_editor, |d| d.px(px(29.)))
            .pb(px(if starter || layer == Layer::ToolType {
                if narrow_editor { 21. } else { 28. }
            } else {
                13.
            }))
            .gap(px(if starter || layer == Layer::ToolType {
                if narrow_editor { 20. } else { 24. }
            } else {
                16.
            }))
            .when(enlarged, |d| d.p(px(if max { 0. } else { 1. })).gap_0());
        let heading = row()
            .flex_none()
            .when(starter, |d| d.gap(px(4.)))
            .when(enlarged, |d| {
                d.px(px(inset))
                    .py(px(if width <= 480. { 14. } else { 20. }))
                    .gap(px(4.))
                    .border_b_1()
                    .border_color(self.line())
            })
            .when(editor && !starter && !enlarged, |d| {
                d.gap(px(4.)).mb(px(if narrow_editor { 2. } else { 6. }))
            })
            .child(
                bold(title.to_owned())
                    .text_size(px(if editor && narrow_editor { 20. } else { 21. }))
                    .when(editing_tool.is_some(), |d| d.line_clamp(2))
                    .min_w_0(),
            )
            .child(space())
            .when(
                matches!(layer, Layer::Script | Layer::Group | Layer::Python),
                |d| {
                    d.child(self.size_button(
                        match layer {
                            Layer::Group => "tool group editor",
                            Layer::Python => "Python tool editor",
                            _ => "tool editor",
                        },
                        false,
                        wide,
                        max,
                        cx,
                    ))
                    .child(self.size_button(
                        match layer {
                            Layer::Group => "tool group editor",
                            Layer::Python => "Python tool editor",
                            _ => "tool editor",
                        },
                        true,
                        wide,
                        max,
                        cx,
                    ))
                },
            )
            .child(
                self.hit(
                    match layer {
                        Layer::ToolType => "Close tool choices".into(),
                        Layer::Script => "Close tool editor".into(),
                        Layer::Python => "Close Python tool editor".into(),
                        Layer::Group => "Close tool group editor".into(),
                        _ => format!("Close {title}"),
                    },
                    Close,
                    cx,
                )
                .when(editor || layer == Layer::ToolType, |d| d.text_size(px(20.)))
                .h(px(if editor || layer == Layer::ToolType {
                    40.
                } else {
                    36.
                }))
                .w(px(if editor || enlarged { 40. } else { 36. }))
                .justify_center()
                .child(self.mark(Mark::Close, 20.)),
            );
        // Normal editors scroll from the title to the final setting. Keep
        // the actions visible and keep both bars fixed in expanded editors.
        let scrolling_title = editor && !starter && !enlarged;
        let sticky = scrolling_title && matches!(layer, Layer::Script | Layer::Group);
        let padding = if narrow_editor { 20. } else { 28. };
        let scroll = self.panel.overlay_scroll.clone();
        let inset_bottom = px(if sticky { padding } else { 0. });
        let lift = footer_lift(&scroll, inset_bottom);
        if scrolling_title {
            body = col()
                .flex_none()
                .pt(px(padding))
                .pb(px(14.) + inset_bottom)
                .gap(px(16.))
                .child(heading)
                .child(body);
            frame = frame
                .pt(px(1.))
                .pb(px(padding + 13.) - inset_bottom)
                .gap_0()
                .overflow_hidden();
        } else {
            frame = frame.child(heading);
        }
        frame = frame.child(
            col()
                .relative()
                .flex_shrink(1.)
                .when(scrolling_title, |d| d.min_h_0())
                .when(sticky, |d| {
                    d.on_children_prepainted(move |_, w, _| {
                        if lift != footer_lift(&scroll, inset_bottom) {
                            w.request_animation_frame();
                        }
                    })
                })
                .when(max || wide, |d| d.flex_1().min_h_0())
                .child(
                    col()
                        .id("extra-editor")
                        .when(!starter && layer != Layer::ToolType, |d| d.pr(px(15.)))
                        .track_scroll(&self.panel.overlay_scroll)
                        .when(enlarged, |d| {
                            d.flex_1()
                                .min_h_0()
                                .px(px(inset))
                                .pr(px(inset
                                    + if layer == Layer::Script
                                        || self.panel.overlay_scroll.max_offset().y > px(0.)
                                    {
                                        15.
                                    } else {
                                        0.
                                    }))
                                .pt(px(if layer == Layer::Script { 32. } else { 16. }))
                                .pb(px(20.))
                        })
                        .overflow_y_scroll()
                        .child(body),
                )
                .when(!editor || enlarged, |d| {
                    d.child(self.scrollbar(&self.panel.overlay_scroll, cx))
                }),
        );
        if !self.error.is_empty() {
            frame = frame.child(self.problem());
        }
        if self.panel.busy {
            frame = frame.child(self.label("Working…"))
        }
        actions = actions
            .when(narrow_editor, |d| d.gap(px(6.)))
            .when(editor, |d| d.justify_end())
            .when(!editor, |d| d.child(space()))
            .child(
                self.button(if submit.is_none() { "Close" } else { "Cancel" }, Close, cx)
                    .when(editor, |d| {
                        d.h(px(44.))
                            .text_size(px(13.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .px(px(if narrow_editor { 12. } else { 16. }))
                    }),
            );
        if let Some(name) = submit {
            actions = actions.child(self.primary(name, op(Commit), cx).when(editor, |d| {
                d.h(px(44.))
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .px(px(if narrow_editor { 12. } else { 16. }))
            }));
        }
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                frame
                    .when(editor && !enlarged, |d| {
                        d.child(self.scrollbar(&self.panel.overlay_scroll, cx).right(px(2.)))
                    })
                    .when(
                        !matches!(
                            layer,
                            Layer::ScopePreview
                                | Layer::ArchiveMemory
                                | Layer::Flow
                                | Layer::ToolType
                        ),
                        |d| {
                            d.child(
                                actions
                                    .when(editor && !starter && !enlarged, |d| d.mr(px(15.)))
                                    .when(sticky, |d| d.relative().bottom(lift).bg(self.surface()))
                                    .when(enlarged, |d| d.px(px(inset)).pb(px(12.)))
                                    .flex_none()
                                    .when(starter && narrow_editor, |d| d.pt(px(4.)))
                                    .when(!starter || enlarged, |d| {
                                        d.border_t_1().border_color(self.line()).pt(px(12.))
                                    }),
                            )
                        },
                    ),
            )
    }
}

impl Desktop {
    fn output_controls(&self, narrow: bool, placeholder: &str, cx: &mut Context<Self>) -> Div {
        let input = self.input("ext_directory", "Output folder", placeholder, 44., cx);
        let picker = self
            .button("Browse", op(ChooseOutputFolder), cx)
            .h(px(44.))
            .w(px(80.));
        let controls = if narrow {
            col()
                .gap(px(10.))
                .child(input)
                .child(row().child(space()).child(picker))
        } else {
            row()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(input))
                .child(picker)
        };
        col()
            .gap(px(6.))
            .child(bold("Output folder").text_size(px(13.)))
            .child(controls)
    }
    fn remove_tool_button(&self, label: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        self.button(label, op(ArchiveItem), cx)
            .mr(auto())
            .h(px(44.))
            .px(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .text_size(px(13.))
            .text_color(rgb(if self.dark { 0xff9292 } else { 0xb42318 }))
    }
    pub fn tool_id(&self, id: &str, cx: &mut Context<Self>) -> Div {
        let builtin = self.modal == Some(Modal::Tool) && self.panel.overlay.is_none();
        let id = self.data.tool_id(id);
        let open = self.yes("tool_availability");
        let label = bold("Tool ID").text_size(px(13.));
        col()
            .flex_none()
            .gap(px(if builtin { 8. } else { 6. }))
            .child(if builtin {
                self.hit(
                    "Tool ID and availability",
                    Toggle("tool_availability".into()),
                    cx,
                )
                .when(!self.panel.behind_dialog, |d| d.aria_expanded(open))
                .gap(px(6.))
                .child(label)
                .child(self.mark(if open { Mark::Down } else { Mark::Forward }, 12.))
                .when(!self.yes("enabled"), |d| {
                    d.child(space()).child(self.label("Disabled"))
                })
                .into_any_element()
            } else {
                label.into_any_element()
            })
            .child(
                self.hit("Copy tool ID", Copy(id.into()), cx)
                    .group("tool-identity")
                    .bg(self.side())
                    .min_h(px(44.))
                    .border_1()
                    .border_color(self.control_line())
                    .px(px(13.))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .font_family("Menlo")
                            .text_size(px(12.))
                            .child(id.to_owned()),
                    )
                    .child(
                        self.symbol("copy", 16.).when(
                            !self.panel.show_actions()
                                && !self
                                    .keyboard_action
                                    .borrow()
                                    .as_ref()
                                    .is_some_and(|cmd| matches!(cmd,Copy(s) if s==id)),
                            |d| d.invisible().group_hover("tool-identity", |s| s.visible()),
                        ),
                    ),
            )
            .when(builtin && open, |d| {
                d.child(self.check("enabled", "Enabled", self.yes("enabled"), cx))
            })
    }
}

impl Desktop {
    fn inbox(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let k = &self.panel.key;
        let small = width <= 600.;
        let account = self.data.ext.mail.iter().find(|a| a.id == *k);
        let gmail = account.is_some_and(|a| a.provider == "Gmail");
        let title = if gmail {
            account
                .filter(|a| !a.email.is_empty())
                .map(|a| mail::mailbox_name(a, &self.data.ext.mail))
                .unwrap_or("Gmail")
        } else {
            "Zoho Mail"
        };
        let mut body = col().child(self.popup_title(
            title,
            small,
            Some(if gmail { "Gmail" } else { "Zoho Mail" }),
            cx,
        ));
        if let Some(a) = account
            && let Some(project) = self.data.projects.iter().find(|p| p.id == a.project)
        {
            body = body.child(
                bold(self.data.project_labels().label(project, true))
                    .text_size(px(14.))
                    .line_height(px(22.4))
                    .mb(px(20.)),
            );
        }
        let zoho = self
            .data
            .ext
            .mail
            .iter()
            .find(|a| a.id == *k && a.provider == "Zoho" && a.oauth);
        let authorized = self.data.ext.reply_accounts.contains(k);
        if !gmail || self.get("ext_mailbox") != "INBOX" || self.yes("mail_folders") {
            let mut folders = self
                .panel
                .mail_folders
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|v| {
                    Some((v["id"].as_str()?.to_owned(), v["name"].as_str()?.to_owned()))
                })
                .collect::<Vec<_>>();
            if !folders.iter().any(|f| f.0 == "INBOX") {
                folders.insert(0, ("INBOX".to_string(), "Inbox".to_string()));
            }

            body = body.child(
                self.combo(
                    "ext_mailbox",
                    "Folder",
                    self.get("ext_mailbox"),
                    folders,
                    cx,
                )
                .mb(px(16.)),
            );
        }
        let pending = self.panel.inbox_request.as_deref();
        let label = if gmail { "Search Gmail" } else { "Search mail" };
        let input = self.input("ext_query", label, label, 44., cx);
        let search = self
            .button("Search", op(Mail(String::new(), 0)), cx)
            .when(pending.is_some(), |d| {
                d.opacity(0.5).aria_description("Loading messages")
            })
            .h(px(44.))
            .px(px(16.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD);
        body = body.child(if small {
            col()
                .gap(px(10.))
                .child(input)
                .child(row().justify_end().child(search))
        } else {
            row()
                .gap(px(10.))
                .child(div().flex_1().min_w_0().child(input))
                .child(search)
        });
        if self.panel.message["truncated"] == true {
            let error = "This message is too large to add.";
            body = body.child(
                div()
                    .id("mail-context-error")
                    .role(Role::Alert)
                    .aria_label(error)
                    .mt(px(14.))
                    .px(px(14.))
                    .py(px(12.))
                    .text_size(px(13.))
                    .line_height(px(20.8))
                    .border_1()
                    .rounded(px(8.))
                    .border_color(rgb(if self.dark { 0x714446 } else { 0xeac8c8 }))
                    .bg(rgb(if self.dark { 0x3d2324 } else { 0xfff1f1 }))
                    .text_color(rgb(if self.dark { 0xff928a } else { 0xb3261e }))
                    .child(error),
            );
        }
        let mut list = col()
            .id("inbox-list")
            .role(Role::List)
            .aria_label("Mail messages")
            .track_scroll(&self.panel.inbox_scroll)
            .overflow_y_scroll()
            .max_h(px(height * 0.30))
            .mt(px(16.))
            .mb(px(
                if self.panel.message.is_null() || self.panel.list["next"].is_number() {
                    16.
                } else {
                    0.
                },
            ))
            .rounded(px(8.))
            .border_1()
            .border_color(self.line());
        let status = |text: &'static str| div().text_size(px(16.)).line_height(px(18.)).child(text);
        if pending.is_some_and(|r| r.offset == 0 && r.uid.is_empty()) {
            list = list.child(status("Loading…"));
        } else if let Some(messages) = self.panel.list["messages"].as_array() {
            if messages.is_empty() {
                list = list.child(status("No messages"));
            }
            for (i, v) in messages.iter().enumerate() {
                let Some(id) = v["id"].as_str() else { continue };
                let subject = v["subject"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .unwrap_or("(No subject)");
                let selected = self.panel.message["id"] == id;
                let highlighted = selected || pending.is_some_and(|r| r.uid == id);
                list = list.child(
                    self.tab_button(
                        subject,
                        op(if selected {
                            BackMessages
                        } else {
                            Mail(id.into(), 0)
                        }),
                        format!("#inbox-message/{i}"),
                        cx,
                    )
                    .aria_expanded(selected)
                    .flex_none()
                    .rounded(px(0.))
                    .when(i == 0, |d| d.rounded_t(px(7.)))
                    .when(i + 1 == messages.len(), |d| d.rounded_b(px(7.)))
                    .py(px(12.))
                    .px(px(if highlighted { 11. } else { 14. }))
                    .when(i > 0, |d| d.border_t_1().border_color(self.line()))
                    .when(highlighted, |d| {
                        d.bg(if self.dark {
                            self.hover()
                        } else {
                            rgb(0xe7e8ea)
                        })
                        .border_l(px(3.))
                        .border_color(rgb(0x007aff))
                    })
                    .child(
                        col()
                            .flex_1()
                            .gap(px(4.))
                            .child(
                                bold(subject.to_owned())
                                    .text_size(px(16.))
                                    .line_height(px(18.)),
                            )
                            .child(
                                self.label(v["from"].as_str().unwrap_or_default().to_owned())
                                    .text_size(px(12.))
                                    .line_height(px(15.)),
                            ),
                    ),
                );
            }
        }
        body = body.child(list);
        if self.panel.busy || pending.is_some_and(|r| !r.uid.is_empty()) {
            body = body.child(self.label("Loading…"));
        }
        if let Some(next) = self.panel.list["next"].as_u64() {
            body = body.child(
                row().child(
                    self.button(
                        if pending.is_some_and(|r| r.offset > 0) {
                            "Loading…"
                        } else {
                            "Load more"
                        },
                        op(Mail(String::new(), next as usize)),
                        cx,
                    )
                    .h(px(44.))
                    .text_size(px(13.)),
                ),
            );
        }
        if !self.panel.message.is_null() {
            let v = &self.panel.message;
            let text = if v["textAvailable"] == false {
                ""
            } else {
                v["body"].as_str().unwrap_or_default()
            };
            let mut article = col()
                .border_t_1()
                .border_color(self.line())
                .mt(px(20.))
                .pt(px(20.))
                .gap(px(13.))
                .child(
                    bold(v["subject"].as_str().unwrap_or("(No subject)").to_owned())
                        .text_size(px(18.))
                        .line_height(px(21.)),
                )
                .child(
                    self.label(v["from"].as_str().unwrap_or_default().to_owned())
                        .line_height(px(20.8)),
                )
                .child(
                    self.label(
                        v["date"]
                            .as_str()
                            .map(str::to_owned)
                            .or_else(|| v["date"].as_u64().map(|n| n.to_string()))
                            .unwrap_or_default(),
                    )
                    .line_height(px(20.8)),
                )
                .child(
                    div()
                        .my(px(1.))
                        .id("mail-body")
                        .overflow_y_scroll()
                        .max_h(px(height * 0.35))
                        .text_size(px(14.))
                        .line_height(px(23.1))
                        .child(
                            if text.trim().is_empty() {
                                "No plain-text body"
                            } else {
                                text
                            }
                            .to_owned(),
                        ),
                );
            {
                let added = self.data.mail_added(k, v);
                let disabled = added
                    || text.trim().is_empty()
                    || v["truncated"] == true
                    || self.panel.busy
                    || pending.is_some();
                let action = if disabled {
                    let label = if added {
                        "Added"
                    } else {
                        "Add to project context"
                    };
                    row()
                        .id("mail-add-disabled")
                        .role(Role::Button)
                        .aria_label(label)
                        .aria_description("Unavailable")
                        .rounded(px(8.))
                        .border_1()
                        .border_color(rgb(if self.dark { 0x858585 } else { 0x999999 }))
                        .bg(rgb(if self.dark { 0x858585 } else { 0x999999 }))
                        .text_color(self.bg())
                        .child(label)
                } else {
                    self.primary("Add to project context", op(AddMessage), cx)
                };
                let mut choices = bar().child(
                    action
                        .px(px(16.))
                        .font_weight(FontWeight::SEMIBOLD)
                        .h(px(44.))
                        .text_size(px(13.)),
                );
                if authorized
                    && !text.trim().is_empty()
                    && v["truncated"] != true
                    && self.get("ext_mailbox") == "INBOX"
                    && self.get("ext_reply").is_empty()
                    && zoho.is_some_and(|a| self.data.saved_answer(a, v).is_some())
                {
                    choices = choices.child(
                        self.button("Reply with saved answer", op(UseAnswer), cx)
                            .px(px(16.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .h(px(44.))
                            .text_size(px(13.)),
                    );
                }
                article = article.child(choices);
            }
            body = body.child(article);
            if let Some(a) = zoho
                && self.get("ext_mailbox") == "INBOX"
                && zoho::replies::eligible(v)
            {
                let key = zoho::replies::key(a, v);
                if let Some(receipt) = self.data.ext.deliveries.get(&key) {
                    let status = receipt["status"].as_str().unwrap_or("Unconfirmed");
                    body = body.child(bold(format!("Email reply · {status}")));
                } else if authorized {
                    if self.get("ext_review")
                        == zoho::replies::approval(a, v, self.get("ext_reply"))
                    {
                        body = body
                            .child(heading("Re: Chat"))
                            .child(self.label(format!("From {}", a.email)))
                            .child(
                                self.label(format!(
                                    "To {}",
                                    v["from"].as_str().unwrap_or_default()
                                )),
                            )
                            .child(div().child(self.get("ext_reply").to_owned()))
                            .child(
                                bar()
                                    .child(self.button("Edit reply", op(ReviewReply(false)), cx))
                                    .child(self.primary("Send reply", op(SendReply), cx)),
                            );
                    } else {
                        body = body.child(
                            self.field(
                                "ext_reply",
                                "Reply",
                                if width <= 600. { 68. } else { 130. },
                                cx,
                            )
                            .mt(px(12.)),
                        );
                        let action = if self.get("ext_reply").is_empty() {
                            self.button("Draft reply", op(DraftReply), cx)
                        } else {
                            self.button("Review reply", op(ReviewReply(true)), cx)
                        };
                        let mut actions = bar().child(action);
                        let draft = self.get("ext_reply");
                        if self
                            .data
                            .ext
                            .saved_answers
                            .get(&key)
                            .is_some_and(|link| link.belongs_to(&a.id))
                        {
                            if draft.is_empty() {
                                actions = actions.child(self.link_button(
                                    "Unlink chat",
                                    op(UnlinkAnswer),
                                    cx,
                                ));
                            }
                        } else if !draft.is_empty()
                            && self.get("ext_answer_stamp") == zoho::replies::approval(a, v, draft)
                        {
                            actions =
                                actions.child(self.button("Save as chat", op(SaveAnswer), cx));
                        }
                        body = body.child(actions.mt(px(8.)));
                    }
                }
                if !self.get("ext_trace").is_empty() {
                    body = body.child(self.link_button(
                        "Requests and responses",
                        Toggle("ext_inspect".into()),
                        cx,
                    ));
                    if self.yes("ext_inspect") {
                        body = body.child(
                            div()
                                .font_family("Menlo")
                                .text_size(px(12.))
                                .child(self.get("ext_trace").to_owned()),
                        );
                    }
                }
            }
        }
        self.sized_popup(title, width, height, 800., 20., body)
    }
}
