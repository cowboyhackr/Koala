use super::*;
use panels::FileTab;

// Keep open tabs and live terminal handles in memory, never in the profile.
// Returning to a chat reopens its selected file under the current folder grant.
#[derive(Default)]
pub struct Workbench {
    chat_path: String,
    folder: String,
    path: String,
    file: String,
    single: Option<PathBuf>,
    tabs: Vec<FileTab>,
    terminal: Option<terminal::Terminal>,
}
#[derive(Default)]
pub struct Sessions {
    owner: Option<(String, String)>,
    generated: HashMap<(String, String), String>,
    parked: HashMap<(String, String), Workbench>,
}
impl Sessions {
    pub fn running_terminal(&self) -> bool {
        self.parked
            .values()
            .filter_map(|ws| ws.terminal.as_ref())
            .any(terminal::Terminal::running)
    }
    pub fn has_terminal(&self) -> bool {
        self.parked.values().any(|s| s.terminal.is_some())
    }
    pub fn revoke(&mut self, id: &str) {
        for ws in self.parked.values_mut() {
            ws.tabs.retain(|t| t.folder != id);
            if ws.folder == id {
                ws.terminal = None;
                ws.folder.clear();
                ws.path.clear();
                ws.file.clear();
                ws.single = None;
            }
        }
    }
    pub fn terminal(&mut self, id: &str) -> Option<&mut terminal::Terminal> {
        self.parked
            .values_mut()
            .filter_map(|ws| ws.terminal.as_mut())
            .find_map(|t| t.session(id))
    }
}
impl Desktop {
    // Follow new local output once per conversation, even if the user later
    // closes that tab. Never change a connected folder or a running terminal.
    pub fn follow_generated(&mut self) {
        if self.view != View::Files
            || self.tab != Tab::Code
            || self.menu
            || self.modal.is_some()
            || self.panel.overlay.is_some()
            || self.panel.approving.is_some()
            || !self.panel.dropdown.is_empty()
            || self.panel.file_preview.open.is_some()
            || self.editor.marked.is_some()
            || !self.folder.is_empty()
            || self.get("source") != self.original
            || self.data.chat().is_none_or(|c| !c.agent.is_empty())
        {
            return;
        }
        let Some((owner, i, folder)) = self.generated_candidate() else {
            return;
        };
        let key = (self.data.project.clone(), owner.clone());
        if self.panel.sessions.generated.get(&key) == Some(&folder) {
            return;
        }
        let Some(event) = self.data.chat().and_then(|c| c.events.get(i)) else {
            return;
        };
        let Some(profile) = self.profile.as_ref() else {
            return;
        };
        let Ok(path) = profile.program_file(&owner, event) else {
            return;
        };
        let parent = if event["result"]["chatFile"].is_string() {
            String::new()
        } else {
            folder.clone()
        };
        let keep_focus = self.editor.key != "source";
        let editor = std::mem::take(&mut self.editor);
        let opened = self.open_one(&path).is_ok();
        if !opened || keep_focus {
            self.editor = editor;
        }
        if opened {
            self.panel.sessions.generated.insert(key, folder);
            let _ = self.load_chat_files(&owner, parent, 0);
        }
    }

    pub fn sync_workbench(&mut self, view: View) {
        let next =
            (view == View::Files).then(|| (self.data.project.clone(), self.data.current.clone()));
        if next == self.panel.sessions.owner {
            return;
        }
        if let Some(previous) = self.panel.sessions.owner.take() {
            if let Some(t) = &mut self.terminal {
                t.focus_changed(false);
                t.reset_pointer();
            }
            let parked = Workbench {
                chat_path: std::mem::take(&mut self.panel.chat_files.path),
                folder: std::mem::take(&mut self.folder),
                path: std::mem::take(&mut self.path),
                file: std::mem::take(&mut self.file),
                tabs: std::mem::take(&mut self.panel.tabs),
                terminal: self.terminal.take(),
                single: self.panel.single.take(),
            };
            self.files.clear();
            self.form.remove("source");
            self.original.clear();
            if previous.0 != REFLECTION
                && (!parked.tabs.is_empty()
                    || !parked.folder.is_empty()
                    || !parked.chat_path.is_empty()
                    || parked.terminal.is_some())
            {
                self.panel.sessions.parked.insert(previous, parked);
            }
        }
        self.panel.sessions.parked.retain(|(p, k), _| {
            k.is_empty()
                || self
                    .data
                    .chats
                    .iter()
                    .any(|c| &c.id == k && &c.project == p && !c.archived)
        });
        self.panel.sessions.owner = next.clone();
        self.panel.chat_files = Default::default();
        if let Some(key) = &next
            && !key.1.is_empty()
            && key.0 != REFLECTION
            && self.profile.is_some()
        {
            let path = self
                .panel
                .sessions
                .parked
                .get(key)
                .map(|w| w.chat_path.clone())
                .unwrap_or_default();
            if self.load_chat_files(&key.1, path, 0).is_err() {
                let _ = self.load_chat_files(&key.1, String::new(), 0);
            }
        }
        if let Some(key) = next
            && let Some(ws) = self.panel.sessions.parked.remove(&key)
        {
            self.panel.tabs = ws.tabs;
            let reopened: Result<()> = (|| {
                if ws.folder.is_empty() {
                    // A chat terminal belongs to the chat even if an open file
                    // has moved or was removed while this view was hidden.
                    if self.local_terminal() {
                        self.terminal = ws.terminal;
                    }
                    if !ws.file.is_empty()
                        && let Some(path) = ws.single
                    {
                        self.reopen_file(&path)?;
                    }
                } else {
                    let c = self
                        .data
                        .connections
                        .iter()
                        .find(|c| c.id == ws.folder)
                        .ok_or("Reconnect the folder.")?;
                    self.files = c.list(&ws.path)?;
                    self.folder = ws.folder;
                    self.path = ws.path;
                    if c.shell {
                        self.terminal = ws.terminal;
                    }
                    if !ws.file.is_empty() {
                        self.original = c.read_editor(&ws.file)?;
                        self.file = ws.file;
                        self.put("source", self.original.clone());
                    }
                }
                Ok(())
            })();
            if let Err(e) = reopened {
                self.error = e;
            }
        }
    }
    pub fn begin_divider(&mut self, y: f32, clicks: usize) {
        self.panel.start_split = self.panel.terminal_fraction();
        self.panel.divider_origin = y;
        self.panel.divider_height = self.panel.pane_height;
        self.panel.resizing = clicks == 1;
        if clicks == 2 {
            self.set_divider(0.5);
        }
    }
    pub fn drag_divider(&mut self, y: f32) {
        if self.panel.resizing && self.panel.divider_height > 0. {
            let change = (y - self.panel.divider_origin) / self.panel.divider_height;
            self.set_divider(self.panel.start_split - change);
        }
    }
    pub fn set_divider(&mut self, fraction: f32) {
        let percent = (fraction.clamp(0.20, 0.80) * 100.).round() as u8;
        self.panel.split = f32::from(percent) / 100.;
        if !self.panel.resizing && self.data.terminal_percent != percent {
            self.data.terminal_percent = percent;
            self.dirty = true;
        }
    }
    // A background save must never capture an unfinished drag.
    pub fn finish_pane_drag(&mut self) {
        if std::mem::take(&mut self.panel.resizing) {
            self.set_divider(self.panel.terminal_fraction());
        }
        if std::mem::take(&mut self.panel.drag_width) {
            self.set_workspace_fraction(self.panel.pending_fraction);
        }
    }
    pub fn divider_key(&mut self, key: &str) -> bool {
        let current = self.panel.terminal_fraction();
        let fraction = match key {
            "up" => current + 0.02,
            "down" => current - 0.02,
            "home" => 0.80,
            "end" => 0.20,
            "escape" if self.panel.resizing => {
                self.panel.resizing = false;
                self.panel.split = self.panel.start_split;
                return true;
            }
            _ => return false,
        };
        self.set_divider(fraction);
        true
    }
}

impl Desktop {
    pub fn workspace_width(&self) -> f32 {
        let width = self.panel.available;
        if width <= 640. {
            return width;
        }
        let fraction = if self.panel.drag_width {
            self.panel.pending_fraction
        } else {
            self.data.chat_fraction
        };
        width - (width * fraction).clamp(320., width - 280.).round()
    }
    pub fn begin_workspace_resize(&mut self, x: f32, clicks: usize) {
        self.panel.pending_fraction = self.data.chat_fraction;
        self.panel.width_offset = self.panel.available - self.workspace_width() - x;
        self.panel.drag_width = clicks == 1;
        if clicks == 2 {
            self.set_workspace_fraction(0.56);
        }
    }
    pub fn resize_workspace(&mut self, left: f32) {
        let width = self.panel.available;
        if width > 640. {
            self.set_workspace_fraction(left.clamp(320., width - 280.) / width);
        }
    }
    fn set_workspace_fraction(&mut self, fraction: f32) {
        if self.panel.drag_width {
            self.panel.pending_fraction = fraction;
        } else if self.data.chat_fraction != fraction {
            self.data.chat_fraction = fraction;
            self.dirty = true;
        }
    }
    pub fn workspace_key(&mut self, key: &str, shift: bool) -> bool {
        let width = self.panel.available;
        let left = width - self.workspace_width();
        let step = if shift { 50. } else { 10. };
        let target = match key {
            "left" => left - step,
            "right" => left + step,
            "home" => 320.,
            "end" => width - 280.,
            "escape" if self.panel.drag_width => {
                self.panel.drag_width = false;
                return true;
            }
            _ => return false,
        };
        self.resize_workspace(target);
        true
    }
}

impl Desktop {
    pub fn accessible_splitter(
        &self,
        element: Stateful<Div>,
        terminal: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        if self.panel.behind_dialog {
            return element;
        }
        self.fields.borrow_mut().push(
            if terminal {
                "#terminal-divider"
            } else {
                "#workspace-divider"
            }
            .into(),
        );
        let (name, axis, value, min, max, step) = if terminal {
            (
                "Resize Files and Terminal",
                Orientation::Horizontal,
                100. - (self.panel.terminal_fraction() * 100.).round(),
                20.,
                80.,
                2.,
            )
        } else {
            (
                "Resize Workspace",
                Orientation::Vertical,
                self.panel.available - self.workspace_width(),
                320.,
                self.panel.available - 280.,
                10.,
            )
        };
        let mut control = element
            .role(Role::Splitter)
            .aria_label(name)
            .aria_orientation(axis)
            .when(terminal, |d| {
                d.aria_value(format!("Files {}%, Terminal {}%", value, 100. - value))
            })
            .when(!terminal, |d| {
                d.aria_value(format!("Workspace width {} pixels", self.workspace_width()))
            })
            .aria_numeric_value(value as f64)
            .aria_min_numeric_value(min)
            .aria_max_numeric_value(max as f64)
            .aria_numeric_value_step(step);
        for (action, increase) in [
            (AccessibleAction::Increment, true),
            (AccessibleAction::Decrement, false),
        ] {
            let entity = cx.weak_entity();
            control = control.on_a11y_action(action, move |_, _, cx| {
                let _ = entity.update(cx, |app, cx| {
                    if app.modal.is_some() || app.panel.overlay.is_some() || app.blocked {
                        return;
                    }
                    if terminal && app.view == View::Files {
                        app.divider_key(if increase { "down" } else { "up" });
                    } else if !terminal
                        && matches!(app.view, View::Workspace | View::Files | View::Page)
                    {
                        app.workspace_key(if increase { "right" } else { "left" }, false);
                    }
                    cx.notify();
                });
            });
        }
        control
    }
}
