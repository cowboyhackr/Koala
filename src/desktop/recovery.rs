use super::widgets::{col, row};
use super::*;
use serde_json::Value;

#[derive(Default)]
pub struct Recovery {
    pub failure: String,
    pub confirm: bool,
    pub copied: bool,
    pub close_pending: bool,
}

// A JSON Patch against the on-disk profile. Do not put unrelated projects,
// credentials from the editor, or a copy of the whole workspace on the clipboard.
fn changes(old: &Value, new: &Value, path: &str, out: &mut Vec<Value>) {
    if old == new {
        return;
    }
    match (old, new) {
        (Value::Object(a), Value::Object(b)) => {
            let at = |k: &str| format!("{path}/{}", k.replace('~', "~0").replace('/', "~1"));
            for k in a.keys().filter(|k| !b.contains_key(*k)) {
                out.push(json!({"op":"remove","path":at(k)}));
            }
            for (k, v) in b {
                if let Some(o) = a.get(k) {
                    changes(o, v, &at(k), out)
                } else {
                    out.push(json!({"op":"add","path":at(k),"value":v}));
                }
            }
        }
        (Value::Array(a), Value::Array(b)) => {
            let start = a.iter().zip(b).take_while(|(x, y)| x == y).count();
            let tail = a[start..]
                .iter()
                .rev()
                .zip(b[start..].iter().rev())
                .take_while(|(x, y)| x == y)
                .count();
            let common = a.len().min(b.len()) - tail;
            for i in start..common {
                changes(&a[i], &b[i], &format!("{path}/{i}"), out);
            }
            for i in (common..a.len() - tail).rev() {
                out.push(json!({"op":"remove","path":format!("{path}/{i}")}));
            }
            for (i, v) in b.iter().enumerate().take(b.len() - tail).skip(common) {
                out.push(json!({"op":"add","path":format!("{path}/{i}"),"value":v}));
            }
        }
        _ => out.push(json!({"op":"replace","path":path,"value":new})),
    }
}

impl Desktop {
    pub(super) fn retry_open(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        if !self.blocked || self.profile.is_some() {
            return;
        }
        let Some(root) = self.retry_root.take() else {
            return;
        };
        self.error.clear();
        cx.notify();
        let path = root.clone();
        let open = cx
            .background_executor()
            .spawn(async move { Profile::open(path) });
        cx.spawn_in(w, async move |this, cx| {
            let result = open.await;
            // A closed window cannot be resumed by a late unlock.
            let _ = cx.update(|w, cx| {
                this.update(cx, |app, cx| {
                    if app.blocked && app.profile.is_none() && app.retry_root.is_none() {
                        *app = Self::from_profile(root, result, w, cx);
                        cx.notify();
                    }
                })
            });
        })
        .detach();
    }
    pub(super) fn startup_panel(&self, cx: &mut Context<Self>) -> Div {
        let panel = col()
            .flex_1()
            .h_full()
            .items_center()
            .justify_center()
            .p(px(24.))
            .gap(px(16.));
        if self.retry_root.is_none() {
            return panel.child(
                div()
                    .id("opening")
                    .role(Role::Status)
                    .child("Opening workspace…"),
            );
        }
        panel
            .child(
                div()
                    .id("startup-error")
                    .role(Role::Alert)
                    .max_w(px(520.))
                    .child(self.problem()),
            )
            .child(
                row()
                    .id("retry-startup")
                    .role(Role::Button)
                    .aria_label("Retry")
                    .aria_active_descendant()
                    .justify_center()
                    .rounded(px(8.))
                    .h(px(44.))
                    .px(px(20.))
                    .bg(self.accent())
                    .text_color(self.bg())
                    .cursor_pointer()
                    .child("Retry")
                    .on_click(cx.listener(|app, _, w, cx| app.retry_open(w, cx))),
            )
    }
    fn unfinished_work(&self) -> bool {
        use panels::Layer;
        !self.jobs.is_empty()
            || self.panel.download.is_some()
            || self.panel.sign_in.is_some()
            || self.panel.bench_stop.is_some()
            || self.panel.busy
            || self
                .terminal
                .as_ref()
                .is_some_and(terminal::Terminal::running)
            || self.panel.sessions.running_terminal()
            || self
                .panel
                .unsent
                .values()
                .any(|draft| !draft.text.trim().is_empty())
            || !self.get("key").is_empty()
            || self.unsaved_mail_setup()
            || self.context_parent.is_some()
            || !self.parents.is_empty()
            || matches!(
                self.modal,
                Some(Modal::Agent | Modal::Tool | Modal::Project | Modal::Page | Modal::Connection)
            )
            || matches!(
                self.return_modal,
                Some(Modal::Agent | Modal::Tool | Modal::Project | Modal::Connection)
            ) && self.modal == Some(Modal::Delete)
            || matches!(
                self.panel.overlay,
                Some(
                    Layer::Script
                        | Layer::Python
                        | Layer::Group
                        | Layer::NewDraft
                        | Layer::NewFolder
                )
            )
    }

    // Return true only for an immediate close. A native sheet must veto
    // the initial window event and resume the same request asynchronously.
    pub fn request_close(&mut self, quit: bool, w: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.recovery.close_pending || !self.can_close(cx) {
            return false;
        }
        let reflection = !quit && self.data.project == REFLECTION && self.data.reflection.is_some();
        if reflection
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.jobs.contains_key(&self.data.current)
        {
            self.dispatch(panels::op(panels::Operation::CloseReflection), cx);
            return false;
        }
        if !self.unfinished_work() {
            return true;
        }
        self.recovery.close_pending = true;
        let answer = w.prompt(
            PromptLevel::Warning,
            "Close without saving unfinished work?",
            None,
            &[
                PromptButton::cancel("Keep open"),
                PromptButton::new("Close"),
            ],
            cx,
        );
        cx.spawn_in(w, async move |this, cx| {
            let discard = matches!(answer.await, Ok(1));
            let _ = cx.update(|w, cx| {
                this.update(cx, |app, cx| {
                    if !std::mem::take(&mut app.recovery.close_pending)
                        || !discard
                        || !app.can_close(cx)
                    {
                        return;
                    }
                    if quit {
                        cx.quit();
                    } else if reflection && app.data.project == REFLECTION {
                        app.dispatch(panels::op(panels::Operation::CloseReflection), cx);
                    } else {
                        w.remove_window();
                    }
                })
            });
        })
        .detach();
        false
    }
    pub fn close_desktop(&mut self, quit: bool, w: &mut Window, cx: &mut Context<Self>) {
        if self.request_close(quit, w, cx) {
            if quit {
                cx.quit();
            } else {
                w.remove_window();
            }
        }
    }
    pub fn can_close(&mut self, cx: &mut Context<Self>) -> bool {
        self.sync_preview_values();
        if self.dirty {
            self.persist();
        }
        if !self.recovery.failure.is_empty() {
            self.error = "Save or recover your changes before closing.".into();
            cx.notify();
            return false;
        }
        if self.path_dirty() || !self.file.is_empty() && self.get("source") != self.original {
            self.error = "Save or discard the file changes first.".into();
            cx.notify();
            return false;
        }
        true
    }
    pub fn sync_bar(&self, cx: &mut Context<Self>) -> Div {
        let notice = panels::bar()
            .py(px(10.))
            .px(px(20.))
            .gap(px(12.))
            .border_b_1()
            .border_color(self.line())
            .text_size(px(13.));
        let warning = |text: String| {
            div()
                .text_color(rgb(if self.dark { 0xff9589 } else { 0xb42318 }))
                .child(text)
        };
        if self.recovery.confirm {
            return notice
                .child(warning(
                    "Replace unsaved changes with the Mac version? A backup will stay on this Mac."
                        .into(),
                ))
                .child(self.button("Cancel", ConfirmRestore(false), cx))
                .child(self.button("Use Mac version", RestoreSaved, cx));
        }
        notice
            .child(warning(format!(
                "Changes are not saved to the Mac. {}",
                self.recovery.failure
            )))
            .child(self.button("Retry save", RetrySave, cx))
            .child(self.button(
                if self.recovery.copied {
                    "Copied"
                } else {
                    "Copy unsaved changes"
                },
                CopyUnsaved,
                cx,
            ))
            .child(self.button("Use Mac version", ConfirmRestore(true), cx))
    }
    pub fn unsaved(&self) -> Result<String> {
        let disk = self.profile.as_ref().ok_or("No workspace.")?.load()?;
        let mut diff = vec![];
        changes(
            &serde_json::to_value(disk).map_err(|e| e.to_string())?,
            &serde_json::to_value(&self.data).map_err(|e| e.to_string())?,
            "",
            &mut diff,
        );
        serde_json::to_string_pretty(&diff).map_err(|e| e.to_string())
    }
    pub fn restore_saved(&mut self) -> Result<()> {
        if !self.recovery.confirm || self.recovery.failure.is_empty() {
            return Err("Confirm the workspace replacement first.".into());
        }
        if !self.jobs.is_empty()
            || self.server_check
            || self.panel.busy
            || self.panel.bench_stop.is_some()
            || self.share.is_some()
            || self.terminal.is_some()
            || self.panel.sessions.has_terminal()
            || self.modal.is_some()
            || self.panel.overlay.is_some()
        {
            return Err("Finish active work and stop sharing before restoring.".into());
        }
        if !self.file.is_empty() && self.get("source") != self.original {
            return Err("Save or discard the file changes first.".into());
        }
        let p = self.profile.as_ref().ok_or("No workspace.")?;
        if !p.dir.join("workspace.json").is_file() {
            return Err("No saved workspace is available.".into());
        }
        let mut disk = p.load()?;
        let backup = p.dir.join(format!("recovery-{}.json", id()));
        create_private(
            &backup,
            &p.vault.encode(
                crate::vault::RECOVERY,
                serde_json::to_vec(&self.data).map_err(|e| e.to_string())?,
            )?,
        )?;
        // A reload must not resume a paused schedule or restore a network listener.
        disk.paused_until = disk.paused_until.max(self.data.paused_until);
        disk.network_enabled = false;
        if disk.project == REFLECTION {
            disk.project.clear();
            disk.current.clear();
        }
        p.save(&disk)?;
        self.data = disk;
        self.panel = Panel::default();
        self.panel.split = f32::from(self.data.terminal_percent.clamp(20, 80)) / 100.;
        self.form.clear();
        self.files.clear();
        self.folder.clear();
        self.path.clear();
        self.file.clear();
        self.page.clear();
        self.editing.clear();
        self.return_modal = None;
        self.tab = if self.data.chat().is_some_and(|c| !c.agent.is_empty()) {
            Tab::Agents
        } else if self.data.project().is_some_and(|p| p.code) {
            Tab::Code
        } else {
            Tab::Chats
        };
        self.go(if self.tab == Tab::Code {
            View::Files
        } else {
            View::Chat
        });
        self.recovery = Recovery::default();
        self.dirty = false;
        Ok(())
    }
}
