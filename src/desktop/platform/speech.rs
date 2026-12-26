//! Native speech recognition returns the full phrase for every partial update.
//! Replace only the current phrase. Cancel if the editor or its owner changes.
use crate::{Desktop, Modal, Tab, View, store::Result};
use std::ops::Range;
pub(super) struct SpeechEdit {
    field: String,
    chat: String,
    project: String,
    editing: String,
    tab: Tab,
    view: View,
    modal: Option<Modal>,
    selection: Range<usize>,
    expected: String,
    range: Range<usize>,
    started: bool,
}

fn insert(before: &str, words: &str, after: &str) -> String {
    let mut value = String::new();
    let punctuation = |c: char| ".,!?;:".contains(c);
    if !before.is_empty()
        && !before.ends_with(char::is_whitespace)
        && !words.starts_with(punctuation)
    {
        value.push(' ');
    }
    value.push_str(words);
    if !after.is_empty()
        && !after.starts_with(char::is_whitespace)
        && !after.starts_with(punctuation)
    {
        value.push(' ');
    }
    value
}
impl SpeechEdit {
    pub(super) fn begin(app: &mut Desktop, k: &str) -> Result<Self> {
        if app.panel.overlay.is_some()
            || !match k {
                "prompt" => {
                    app.modal.is_none() && app.data.chat().is_none_or(|c| c.agent.is_empty())
                }
                "instructions" => app.modal == Some(Modal::Agent) && !app.yaml,
                _ => false,
            }
        {
            return Err("Select the message or instructions field.".into());
        }
        if k == "prompt" && app.tab == Tab::Code && app.data.project.is_empty() {
            return Err("Create a Code project first.".into());
        }
        if app.editor.key != k {
            app.focus_field(k);
        }
        if app.editor.marked.is_some() {
            return Err("Finish the current text entry first.".into());
        }
        let range = app.editor.range();
        Ok(Self {
            field: k.into(),
            chat: app.data.current.clone(),
            project: app.data.project.clone(),
            editing: app.editing.clone(),
            tab: app.tab,
            view: app.view,
            modal: app.modal,
            selection: range.clone(),
            range,
            expected: app.get(k).to_string(),
            started: false,
        })
    }
    pub(super) fn update(&mut self, app: &mut Desktop, text: &str) -> Result<bool> {
        let k = self.field.as_str();
        if app.tab != self.tab
            || app.view != self.view
            || app.modal != self.modal
            || app.panel.overlay.is_some()
            || app.data.current != self.chat
            || app.data.project != self.project
            || app.editing != self.editing
            || app.editor.key != k
            || app.editor.marked.is_some()
            || app.editor.range() != self.selection
            || !app.fields.borrow().iter().any(|s| s == k)
            || app.get(k) != self.expected
            || (k == "instructions" && app.yaml)
        {
            return Ok(false);
        }
        let words = text.trim();
        if words.is_empty() {
            return Ok(true);
        }
        let Some(before) = self.expected.get(..self.range.start) else {
            return Ok(false);
        };
        let Some(after) = self.expected.get(self.range.end..) else {
            return Ok(false);
        };
        let segment = insert(before, words, after);
        if self.expected.get(self.range.clone()) == Some(segment.as_str()) && self.started {
            return Ok(true);
        }
        if before.len() + segment.len() + after.len() > 1_048_576 {
            return Err("Text exceeds 1 MiB.".into());
        }
        app.editor
            .remember(&self.expected, self.range.clone(), &segment, self.started);
        self.started = true;
        self.expected.replace_range(self.range.clone(), &segment);
        self.range.end = self.range.start + segment.len();
        self.selection = self.range.end..self.range.end;
        app.commit_input(k, self.expected.clone())?;
        self.chat = app.data.current.clone();
        app.editor.after_insert(self.range.end, self.expected.len());
        Ok(true)
    }
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use super::*;
    use gpui::{EntityInputHandler, TestAppContext};

    #[gpui::test]
    fn partial_results_preserve_surrounding_text_and_create_one_undo(cx: &mut TestAppContext) {
        let (a, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        a.update_in(cx, |app, w, cx| {
            app.data.new_chat(String::new(), String::new());
            app.focus_field("prompt");
            app.commit_input("prompt", "🎨 one, now".into()).unwrap();
            app.fields.borrow_mut().push("prompt".into());
            app.set_selected_text_range(3..6, w, cx);
            let mut edit = SpeechEdit::begin(app, "prompt").unwrap();
            assert!(edit.update(app, "blue").unwrap());
            assert_eq!(app.get("prompt"), "🎨 blue, now");
            assert!(edit.update(app, " blue green ").unwrap());
            assert_eq!(app.data.chat().unwrap().draft, "🎨 blue green, now");
            assert_eq!(app.selected_text_range(false, w, cx).unwrap().range, 13..13);

            app.replace_text_in_range(None, "!", w, cx);
            assert!(!edit.update(app, "late").unwrap());
            assert_eq!(app.get("prompt"), "🎨 blue green!, now");
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-z");
        a.update_in(cx, |app, _, _| {
            assert_eq!(app.get("prompt"), "🎨 blue green, now")
        });
        cx.simulate_keystrokes("ctrl-z");
        a.update_in(cx, |app, _, _| {
            assert_eq!(app.data.chat().unwrap().draft, "🎨 one, now")
        });
    }
    #[gpui::test]
    fn changing_owners_cancels_speech_even_for_identical_drafts(cx: &mut TestAppContext) {
        let (a, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        a.update_in(cx, |app, w, cx| {
            app.fields.borrow_mut().push("prompt".into());
            let mut edit = SpeechEdit::begin(app, "prompt").unwrap();
            app.data.new_chat("another".into(), String::new());
            assert!(!edit.update(app, "late").unwrap());
            assert!(app.data.chat().unwrap().draft.is_empty());
            app.open(Modal::Agent, String::new());
            app.put("instructions", "Reviewrecords");
            app.focus_field("instructions");
            app.fields.borrow_mut().push("instructions".into());
            app.set_selected_text_range(6..6, w, cx);
            let mut edit = SpeechEdit::begin(app, "instructions").unwrap();
            assert!(edit.update(app, "all").unwrap());
            assert_eq!(app.get("instructions"), "Review all records");
            app.editing = "another".into();
            assert!(!edit.update(app, "new text").unwrap());
            assert!(SpeechEdit::begin(app, "password").is_err());
        });
    }
}
