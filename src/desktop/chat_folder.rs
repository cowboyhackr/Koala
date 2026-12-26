use super::*;
use widgets::*;

const PAGE: usize = 100;
#[derive(Default)]
pub struct Listing {
    owner: String,
    root: PathBuf,
    pub path: String,
    entries: Vec<(String, bool)>,
    start: usize,
    more: bool,
    generation: String,
    loading: bool,
}
pub struct FileMenu {
    owner: String,
    // A listed file can be acted on without replacing the current editor.
    relative: Option<String>,
    target: PathBuf,
    version: String,
    command: Option<String>,
    run: bool,
    share: Option<String>,
    sharing: bool,
}
impl FileMenu {
    fn trigger(&self) -> String {
        match &self.relative {
            Some(path) => format!("#chat-file-actions/{path}"),
            None => "#selected-file-actions".into(),
        }
    }
}
impl Listing {
    pub fn belongs_to(&self, id: &str) -> bool {
        !id.is_empty() && id == self.owner
    }
    pub fn has_files(&self) -> bool {
        !self.entries.is_empty() || !self.path.is_empty()
    }
}
pub(crate) fn valid(name: &str) -> bool {
    name.split('/').all(|p| {
        !matches!(p, "." | ".." | "")
            && !crate::vault::private_folder(p.as_ref())
            && !p.eq_ignore_ascii_case(".git")
            && !p.contains('\\')
            && !p.chars().any(char::is_control)
    })
}
fn directory(root: &Connection, path: &str, start: usize) -> Result<Listing> {
    if !path.is_empty() && !valid(path) {
        return Err("Select a folder in this chat.".into());
    }
    let base = std::path::Path::new(&root.folder);
    if base.canonicalize().ok().as_deref() != Some(base) {
        return Err("Reopen this chat folder.".into());
    }
    let mut entries = root.list(path)?;
    entries.retain(|(name, _)| valid(name));
    let start = if start >= entries.len() { 0 } else { start };
    let more = entries.len() > start + PAGE;
    Ok(Listing {
        owner: root.id.clone(),
        root: PathBuf::from(&root.folder),
        path: path.into(),
        start,
        more,
        entries: entries.into_iter().skip(start).take(PAGE).collect(),
        generation: id(),
        loading: false,
    })
}
impl Desktop {
    pub(crate) fn chat_root(&self, key: &str) -> Result<Connection> {
        let chat = self
            .data
            .chat()
            .filter(|c| {
                !c.archived
                    && c.id == key
                    && c.project == self.data.project
                    && c.project != REFLECTION
            })
            .ok_or("Select the original chat.")?;
        let root = self
            .profile
            .as_ref()
            .ok_or("Open a local workspace.")?
            .code_folder(&chat.id)?;
        Ok(Connection {
            id: key.to_string(),
            folder: root.to_str().ok_or("Invalid chat folder.")?.into(),
            ..Default::default()
        })
    }
    pub fn load_chat_files(&mut self, key: &str, path: String, start: usize) -> Result<()> {
        let next = directory(&self.chat_root(key)?, &path, start)?;
        let previous = &self.panel.chat_files;
        if next.owner != previous.owner
            || next.path != previous.path
            || next.start != previous.start
        {
            self.panel.directory_scroll = ScrollHandle::new();
        }
        self.panel.chat_files = next;
        Ok(())
    }
    pub fn poll_chat_files(&mut self, cx: &mut Context<Self>) {
        let current = &self.panel.chat_files;
        if current.loading
            || current.owner.is_empty()
            || !self.folder.is_empty()
            || current.owner != self.data.current
        {
            return;
        }
        let root = Connection {
            id: current.owner.clone(),
            folder: current.root.to_string_lossy().into_owned(),
            ..Default::default()
        };
        let generation = current.generation.clone();
        let path = current.path.clone();
        let start = current.start;
        self.panel.chat_files.loading = true;
        let task = cx.background_executor().spawn(async move {
            directory(&root, &path, start).or_else(|_| directory(&root, "", 0))
        });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |app, cx| {
                let listing = &mut app.panel.chat_files;
                if listing.generation != generation || listing.owner != app.data.current {
                    return;
                }
                listing.loading = false;
                if let Ok(new) = result {
                    if new.entries != listing.entries
                        || new.path != listing.path
                        || new.more != listing.more
                        || new.start != listing.start
                    {
                        *listing = new;
                        if app
                            .panel
                            .file_menu
                            .as_ref()
                            .is_some_and(|m| m.relative.is_some())
                        {
                            app.panel.file_menu = None;
                        }
                        cx.notify();
                    }
                } else {
                    listing.entries.clear();
                    listing.more = false;
                    if app
                        .panel
                        .file_menu
                        .as_ref()
                        .is_some_and(|m| m.relative.is_some())
                    {
                        app.panel.file_menu = None;
                    }
                    cx.notify();
                }
            });
        })
        .detach();
    }
    pub fn open_chat_file(&mut self, key: &str, path: &str, actions: bool) -> Result<()> {
        if self.view != View::Files || !self.folder.is_empty() || !valid(path) {
            return Err("Select a file in this chat.".into());
        }
        let root = self.chat_root(key)?;
        if self.panel.chat_files.owner != key
            || self.panel.chat_files.root != std::path::Path::new(&root.folder)
        {
            return Err("Reopen this chat folder.".into());
        }
        let file = root.checked(path, false)?;
        if !file.is_file() {
            return Err("Select a text file.".into());
        }
        if actions {
            self.open_file_menu(Some(path.into()), file, &root.read_editor(path)?, true);
            return Ok(());
        }
        self.open_one(&file)?;
        self.panel.file_menu = None;
        Ok(())
    }
    fn open_file_menu(
        &mut self,
        relative: Option<String>,
        target: PathBuf,
        source: &str,
        execute: bool,
    ) {
        if self
            .panel
            .file_menu
            .take()
            .is_some_and(|m| m.relative == relative)
        {
            return;
        }
        let command = terminal::Terminal::preview(&target).filter(|_| {
            execute
                && self
                    .terminal
                    .as_ref()
                    .is_none_or(terminal::Terminal::can_run)
        });
        self.editor = Editor::default();
        self.panel.file_menu = Some(FileMenu {
            owner: self.data.current.clone(),
            share: relative
                .is_none()
                .then(|| self.file_share_option(&target))
                .flatten(),
            sharing: false,
            relative,
            target,
            version: engine::version(source),
            run: command.is_some(),
            command,
        });
    }
    pub fn selected_menu(&mut self) -> Result<()> {
        let target = self.selected_file()?;
        let execute = self.run_selected_allowed();
        self.open_file_menu(None, target, &self.original.clone(), execute);
        Ok(())
    }
    pub fn file_target(&self, run: bool) -> Result<PathBuf> {
        if run
            && self
                .panel
                .file_menu
                .as_ref()
                .is_none_or(|m| m.relative.is_none())
            && !self.run_selected_allowed()
        {
            return Err(
                "Select a program in this chat or a connected folder with terminal access.".into(),
            );
        }
        let Some(m) = &self.panel.file_menu else {
            if run {
                self.terminal_dir()?;
            }
            return self.selected_file();
        };
        if self.view != View::Files || self.data.current != m.owner || run && m.command.is_none() {
            return Err("Reopen the file menu.".into());
        }
        let (file, version) = if let Some(path) = &m.relative {
            if !self.folder.is_empty() || !valid(path) {
                return Err("Reopen the chat folder.".into());
            }
            let root = self.chat_root(&m.owner)?;
            (
                root.checked(path, false)?,
                engine::version(&root.read_editor(path)?),
            )
        } else {
            if run {
                self.terminal_dir()?;
            }
            (self.selected_file()?, engine::version(&self.original))
        };
        if file != m.target || version != m.version {
            return Err("The file changed. Reopen the file menu.".into());
        }
        Ok(file)
    }
    pub fn sharing_target(&self, token: &str) -> Result<PathBuf> {
        let menu = self
            .panel
            .file_menu
            .as_ref()
            .ok_or("Open file actions first.")?;
        if menu.relative.is_some() || menu.share.as_deref() != Some(token) {
            return Err("Reopen file actions.".into());
        }
        self.file_target(false)
    }
    pub fn dismiss_file_menu(&mut self, focus: bool) -> bool {
        let Some(menu) = self.panel.file_menu.take() else {
            return false;
        };
        if focus && menu.owner == self.data.current {
            self.focus_and_reveal(&menu.trigger());
        }
        true
    }
    pub fn file_menu_key(&mut self, key: &str, shift: bool, cx: &mut Context<Self>) {
        let Some(menu) = &mut self.panel.file_menu else {
            return;
        };
        match key {
            "escape" | "tab" => {
                self.dismiss_file_menu(true);
                if key == "tab" {
                    self.tab_from_menu(shift);
                }
            }
            "up" | "down" | "home" | "end" => {
                let first = usize::from(menu.command.is_none());
                let last = 1 + usize::from(menu.share.is_some());
                let selected = if menu.run {
                    0
                } else if menu.sharing {
                    2
                } else {
                    1
                };
                let next = match key {
                    "home" => first,
                    "end" => last,
                    "up" if selected == first => last,
                    "up" => selected - 1,
                    _ if selected == last => first,
                    _ => selected + 1,
                };
                menu.run = next == 0;
                menu.sharing = next == 2;
            }
            "enter" | "space" => {
                let cmd = if menu.run {
                    RunFile
                } else if let Some(id) = menu.share.as_ref().filter(|_| menu.sharing) {
                    PrepareFileShare(id.clone())
                } else {
                    ExternalEditor
                };
                self.dispatch(cmd, cx);
            }
            _ => {}
        }
        cx.notify();
    }
    pub fn file_trigger(
        &self,
        label: &str,
        cmd: Cmd,
        path: Option<&str>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let expanded = self.panel.file_menu.as_ref().filter(|m| {
            m.owner == self.data.current
                && m.relative.as_deref() == path
                && !self.panel.behind_dialog
        });
        let height = if self.panel.touch_seen {
            44.
        } else if path.is_some() {
            40.
        } else {
            30.
        };
        let trigger = self
            .hit(label.to_string(), cmd, cx)
            .when(!self.panel.behind_dialog, |d| {
                d.aria_expanded(expanded.is_some())
            })
            .flex_none()
            .w(px(if self.panel.touch_seen { 44. } else { 30. }))
            .h(px(height))
            .justify_center()
            .relative()
            .child(
                row()
                    .gap(px(2.))
                    .children((0..3).map(|_| div().size(px(2.)).rounded_full().bg(self.ink()))),
            );
        let Some(m) = expanded else {
            return trigger;
        };
        // Menu items use arrow navigation and do not enter the window's Tab sequence.
        let item = |name: &'static str, cmd: Cmd, selected: bool, cx: &mut Context<Self>| {
            let hover = self.hover();
            row()
                .id(name)
                .role(Role::MenuItem)
                .aria_label(name)
                .aria_selected(selected)
                .when(selected && !self.panel.focus_announced.replace(true), |d| {
                    d.aria_active_descendant()
                })
                .min_h(px(if self.panel.touch_seen { 44. } else { 34. }))
                .px(px(12.))
                .rounded(px(5.))
                .cursor_pointer()
                .when(
                    selected && (self.panel.keyboard_focus || self.panel.screen_reader),
                    |d| d.bg(hover),
                )
                .hover(move |s| s.bg(hover))
                .on_click(cx.listener(move |app, _, _, cx| {
                    cx.stop_propagation();
                    app.dispatch(cmd.clone(), cx);
                }))
        };
        let mut menu = col()
            .id("file-actions-menu")
            .role(Role::Menu)
            .aria_label(label.to_owned())
            .occlude()
            .rounded(px(8.))
            .bg(self.surface())
            .border_1()
            .border_color(self.line())
            .shadow_lg()
            .p(px(4.))
            .w(px(218.))
            .text_size(px(16.))
            .line_height(px(18.))
            .on_mouse_down_out(cx.listener(|app, _, _, cx| {
                if app.dismiss_file_menu(false) {
                    cx.notify();
                }
            }));
        if let Some(command) = &m.command {
            menu = menu.child(
                item("Run in Koala terminal", RunFile, m.run, cx)
                    .aria_description(command.clone())
                    .px(px(10.))
                    .text_size(px(15.5))
                    .flex_col()
                    .items_start()
                    .py(px(8.))
                    .child("Run in Koala terminal")
                    .child(
                        self.label(command.clone())
                            .text_size(px(12.))
                            .line_height(px(15.))
                            .font_family("Menlo")
                            .w_full(),
                    ),
            );
        } else {
            menu = menu.child(
                col()
                    .id("run-unavailable")
                    .role(Role::MenuItem)
                    .aria_label("Run in Koala terminal")
                    .aria_description("Unavailable")
                    .px(px(12.))
                    .py(px(8.))
                    .min_h(px(34.))
                    .text_color(self.muted())
                    .child("Run in Koala terminal")
                    .child(
                        self.label(if terminal::Terminal::preview(&m.target).is_none() {
                            "No run command for this file type"
                        } else if self.terminal.as_ref().is_some_and(|t| !t.can_run()) {
                            "A file is already running."
                        } else {
                            "Terminal access required."
                        })
                        .text_size(px(12.))
                        .line_height(px(15.)),
                    ),
            );
        }
        menu = menu.child(
            item("Open in VS Code", ExternalEditor, !m.run && !m.sharing, cx)
                .child("Open in VS Code"),
        );
        if let Some(token) = &m.share {
            menu = menu.child(
                item(
                    "Network sharing…",
                    PrepareFileShare(token.clone()),
                    m.sharing,
                    cx,
                )
                .child("Network sharing…"),
            );
        }
        trigger.child(
            div().absolute().right_0().top_0().child(deferred(
                anchored()
                    .position_mode(AnchoredPositionMode::Local)
                    .attach(
                        Bounds::new(point(px(-30.), px(0.)), size(px(30.), px(height))),
                        Anchor::BottomRight,
                    )
                    .offset(point(px(0.), px(2.)))
                    .anchor(Anchor::TopRight)
                    .snap_to_window_with_margin(px(6.))
                    .child(menu),
            )),
        )
    }
    pub fn chat_file_list(&self, cx: &mut Context<Self>) -> Div {
        let l = &self.panel.chat_files;
        let mut list = col().min_w_0().flex_none();
        if l.owner.is_empty() || l.owner != self.data.current {
            return list;
        }
        let cmd = |path: String, n| ChatDirectory(l.owner.clone(), path, n);
        let mut aliases = std::collections::HashMap::new();
        if let Some(chat) = self.data.chat() {
            for event in &chat.events {
                let result = &event["result"];
                if matches!(event["action"]["tool"].as_str(), Some("code" | "fab_lab"))
                    && let Some(dir) = result["folder"].as_str()
                    && uuid::Uuid::parse_str(dir).is_ok()
                    && let Some(name) = result["program"]["name"]
                        .as_str()
                        .or_else(|| result["definition"]["name"].as_str())
                    && !name.trim().is_empty()
                    && !name.chars().any(char::is_control)
                {
                    aliases.insert(dir, name);
                }
            }
        }
        let mut bar = row()
            .gap(px(8.))
            .line_height(px(15.))
            .text_size(px(12.))
            .text_color(self.muted())
            .flex_none();
        if !l.path.is_empty() {
            let parent = l.path.rsplit_once('/').map_or("", |p| p.0);
            bar = bar.child(self.link_button("Up one folder", cmd(parent.into(), 0), cx));
        }
        bar = bar.child(
            div()
                .flex_1()
                .min_w_0()
                .truncate()
                .child(if l.path.is_empty() {
                    "Chat folder".to_string()
                } else {
                    let (root, suffix) = l.path.split_once('/').unwrap_or((&l.path, ""));
                    let title = aliases.get(root).copied().unwrap_or(root);
                    if suffix.is_empty() {
                        title.to_owned()
                    } else {
                        format!("{title}/{suffix}")
                    }
                }),
        );
        let max = (self.panel.pane_height * (1. - self.panel.terminal_fraction()) * 0.45).max(60.);
        let parent = self
            .panel
            .code_pane
            .replace(Some(crate::panels::CodePane::Directory));
        let mut rows = col()
            .id("chat-directory")
            .track_scroll(&self.panel.directory_scroll)
            .max_h(px(max))
            .overflow_y_scroll();
        for (name, dir) in &l.entries {
            let path = if l.path.is_empty() {
                name.clone()
            } else {
                format!("{}/{name}", l.path)
            };
            let name = if *dir && l.path.is_empty() {
                aliases.get(name.as_str()).copied().unwrap_or(name)
            } else {
                name.as_str()
            }
            .to_owned();
            let (label, action, icon) = if *dir {
                (
                    format!("Open folder {name}"),
                    cmd(path.clone(), 0),
                    self.symbol("folder-muted", 15.),
                )
            } else {
                (
                    format!("Open file {name}"),
                    ChatFile(l.owner.clone(), path.clone(), false),
                    self.mark(Mark::Document, 15.),
                )
            };
            let selected = self
                .panel
                .single
                .as_ref()
                .is_some_and(|p| p == &l.root.join(&path));
            let mut line = row()
                .flex_none()
                .min_h(px(if *dir { 26. } else { 40. }))
                .child(
                    self.hit(label, action, cx)
                        .rounded(px(4.))
                        .when(!self.panel.behind_dialog && !dir, |d| {
                            d.aria_selected(selected)
                        })
                        .when(selected && !dir, |d| d.bg(self.side()))
                        .flex_1()
                        .min_w_0()
                        .px(px(6.))
                        .gap(px(6.))
                        .py(px(4.))
                        .text_size(px(16.))
                        .line_height(px(18.))
                        .child(icon.flex_none())
                        .child(div().flex_1().min_w_0().child(name.clone())),
                );
            if !dir {
                line = line.child(self.file_trigger(
                    &format!("Actions for {name}"),
                    ChatFile(l.owner.clone(), path.clone(), true),
                    Some(&path),
                    cx,
                ));
            }
            rows = rows.child(line);
        }
        self.panel.code_pane.set(parent);
        if l.start > 0 {
            bar = bar.child(self.link_button(
                "Previous",
                cmd(l.path.clone(), l.start.saturating_sub(PAGE)),
                cx,
            ));
        }
        if l.more {
            bar = bar.child(self.link_button("Next", cmd(l.path.clone(), l.start + PAGE), cx));
        }
        list = list.child(bar).child(rows);
        list
    }
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use crate::{Cmd::*, Desktop, TestAppContext, View, store::*};
    #[cfg(unix)]
    #[gpui::test]
    fn file_runs_keep_the_shell_and_output_with_the_originating_chat(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            let owner = a.data.current.clone();
            a.go(View::Files);
            let root = a.terminal_dir().unwrap();
            let source = root.join("test file.sh");
            std::fs::write(&source, "printf 'program'").unwrap();
            a.open_one(&source).unwrap();
            let mut shell = crate::terminal::sample();
            shell.finished = false;
            let shell_id = shell.id.clone();
            a.terminal = Some(shell);
            a.action(Toggle("filemenu".into()), cx).unwrap();
            assert!(a.panel.file_menu.as_ref().unwrap().run);
            a.action(RunFile, cx).unwrap();
            let program_id = a.terminal.as_ref().unwrap().id.clone();
            assert_ne!(shell_id, program_id);
            assert!(a.action(RunFile, cx).is_err());
            a.data.new_chat(String::new(), String::new());
            a.go(View::Files);
            assert!(a.terminal.is_none());
            a.panel
                .sessions
                .terminal(&shell_id)
                .unwrap()
                .process(b"private shell");
            a.panel
                .sessions
                .terminal(&program_id)
                .unwrap()
                .process(b"program output");
            std::fs::remove_file(&source).unwrap();
            a.data.current = owner;
            a.go(View::Files);
            let program = a.terminal.as_ref().unwrap();
            assert_eq!(program.id, program_id);
            assert!(!program.parser.screen().contents().contains("private shell"));
            a.action(StopTerminal, cx).unwrap();
            let shell = a.terminal.as_ref().unwrap();
            assert_eq!(shell.id, shell_id);
            assert!(shell.parser.screen().contents().contains("private shell"));
            assert!(!shell.parser.screen().contents().contains("program output"));
            a.action(StopTerminal, cx).unwrap();
            assert!(a.terminal.is_none());
        });
    }

    #[gpui::test]
    fn switching_chats_rechecks_links_and_restores_the_owned_subfolder(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |a, _, cx| {
            a.data = Store::default();
            a.data.new_chat(String::new(), String::new());
            let first = a.data.current.clone();
            let folder = a.profile.as_ref().unwrap().code_folder(&first).unwrap();
            std::fs::create_dir(folder.join("src")).unwrap();
            std::fs::create_dir(folder.join(".backbone")).unwrap();
            let target = folder.join("src/file.rs");
            std::fs::write(&target, "fn main() {}").unwrap();
            a.go(View::Files);
            assert_eq!(a.panel.chat_files.entries, vec![("src".into(), true)]);
            a.action(ChatDirectory(first.clone(), "src".into(), 0), cx)
                .unwrap();
            a.action(ChatFile(first.clone(), "src/file.rs".into(), false), cx)
                .unwrap();
            assert_eq!(a.get("source"), "fn main() {}");
            let script = folder.join("src/preview.py");
            std::fs::write(&script, "# original").unwrap();
            a.dispatch(ChatFile(first.clone(), "src/preview.py".into(), true), cx);
            assert_eq!(a.file_target(true).unwrap(), script);
            assert_eq!(a.get("source"), "fn main() {}");
            assert!(a.panel.file_menu.as_ref().unwrap().run);
            a.file_menu_key("end", false, cx);
            assert!(!a.panel.file_menu.as_ref().unwrap().run);
            a.file_menu_key("up", false, cx);
            assert!(a.panel.file_menu.as_ref().unwrap().run);
            std::fs::write(&script, "# changed").unwrap();
            assert!(a.file_target(true).is_err());
            assert!(a.file_target(false).is_err());
            a.file_menu_key("escape", false, cx);
            assert_eq!(a.editor.key, "#chat-file-actions/src/preview.py");
            assert!(a.panel.file_menu.is_none());
            a.dispatch(Toggle("filemenu".into()), cx);
            assert_eq!(a.file_target(true).unwrap(), target);
            assert_eq!(a.file_target(false).unwrap(), target);
            a.file_menu_key("tab", false, cx);
            a.dispatch(ChatFile(first.clone(), "src/preview.py".into(), true), cx);
            a.data.new_chat(String::new(), String::new());
            assert!(a.file_target(false).is_err());
            assert!(a.file_target(true).is_err());
            let other = a.data.current.clone();
            let second = a.profile.as_ref().unwrap().code_folder(&other).unwrap();
            for i in 0..102 {
                std::fs::write(second.join(format!("n{i}")), "example").unwrap();
            }
            a.go(View::Files);
            assert!(a.panel.chat_files.more && a.get("source").is_empty());
            a.action(ChatDirectory(other.clone(), String::new(), 100), cx)
                .unwrap();
            assert_eq!(a.panel.chat_files.entries.len(), 2);
            assert!(
                a.action(ChatFile(first.clone(), "src/file.rs".into(), false), cx)
                    .is_err()
            );
            for path in [
                "../src/file.rs",
                ".backbone/chat.json",
                ".git/config",
                "/etc/hosts",
            ] {
                assert!(
                    a.action(ChatFile(other.clone(), path.into(), false), cx)
                        .is_err()
                );
            }
            #[cfg(unix)]
            {
                std::os::unix::fs::symlink(&target, second.join("link")).unwrap();
                assert!(
                    a.action(ChatFile(other.clone(), "link".into(), false), cx)
                        .is_err()
                );
                std::fs::hard_link(&target, second.join("linked-file")).unwrap();
                assert!(
                    a.action(ChatFile(other.clone(), "linked-file".into(), false), cx)
                        .is_err()
                );
                std::fs::remove_file(second.join("linked-file")).unwrap();
            }
            a.data.current = first;
            a.go(View::Files);
            assert_eq!(a.panel.chat_files.path, "src");
            assert_eq!(a.get("source"), "fn main() {}");
            assert!(
                a.data
                    .scoped(a.data.chat().unwrap())
                    .unwrap()
                    .connections
                    .is_empty()
            );
        });
    }
}
