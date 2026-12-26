//! Project-bound file and folder settings. All reads use the same path grants as chat.
use super::*;
use panels::{bar, op};
use std::path::Path;
use widgets::*;
#[derive(Clone, Debug)]
pub enum Action {
    Open,
    Pick(bool),
    Add,
    Remove(String),
    Refresh,
    Browse(String, String, usize),
    Read(String, String),
    New,
    Discard,
    SaveFile,
}
#[derive(Default)]
pub struct Browser {
    pub id: String,
    pub folder: String,
    entries: Vec<(String, bool)>,
    offset: usize,
    editing: Option<Document>,
}
struct Document {
    name: Option<String>,
    original: String,
    target: String,
}
pub(super) fn endpoint_path(raw: &str, home: Option<&Path>) -> Result<PathBuf> {
    let Some(rest) = raw.strip_prefix("~/") else {
        return Ok(PathBuf::from(raw));
    };
    let home = home
        .filter(|p| p.is_absolute())
        .ok_or("Home folder unavailable.")?;
    if rest.starts_with(['/', '\\']) || Path::new(rest).is_absolute() {
        return Err("Enter a path relative to the home folder.".into());
    }
    Ok(home.join(rest))
}
fn grant(raw: &str, writable: bool) -> Result<Connection> {
    let expanded = endpoint_path(raw, std::env::home_dir().as_deref())?;
    let path = expanded.as_path();
    if !path.is_absolute()
        || path.is_symlink()
        || path.components().any(|v| {
            v.as_os_str()
                .eq_ignore_ascii_case(std::ffi::OsStr::new(".git"))
        })
    {
        return Err("Choose an absolute file or folder path outside .git.".into());
    }
    let full = path
        .canonicalize()
        .map_err(|_| "Choose an existing file or folder.")?;
    if full.components().any(|v| {
        v.as_os_str()
            .eq_ignore_ascii_case(std::ffi::OsStr::new(".git"))
    }) {
        return Err("Choose a path outside .git.".into());
    }
    let name = full
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Choose a named file or folder.")?;
    let (base, leaf) = if full.is_file() {
        (full.parent().ok_or("Missing parent folder.")?, name)
    } else if full.is_dir() {
        (full.as_path(), ".")
    } else {
        return Err("Choose a regular file or folder.".into());
    };
    let c = Connection {
        id: id(),
        name: name.into(),
        folder: base.to_str().ok_or("Invalid folder name.")?.into(),
        readable: vec![leaf.to_string()],
        write_paths: if writable { vec![leaf.into()] } else { vec![] },
        writable,
        project_path: Some(leaf.into()),
        ..Default::default()
    };
    c.path_config()?;
    c.checked(leaf, leaf == ".")?;
    Ok(c)
}
pub(super) fn display(c: &Connection) -> String {
    match c.project_path.as_deref() {
        Some(s) if s != "." => Path::new(&c.folder).join(s).display().to_string(),
        _ => c.folder.clone(),
    }
}
// Keep both ends visible, including the file extension. The full path
// remains the accessible name and tooltip. Never use this value for I/O.
fn path_label(value: &str, narrow: bool) -> String {
    use unicode_segmentation::UnicodeSegmentation;
    let mut chars = value.graphemes(true);
    let (head, tail) = if narrow { (7, 23) } else { (20, 45) };
    if chars.clone().nth(head + tail + 1).is_none() {
        return value.into();
    }
    let start = chars.by_ref().take(head).collect::<String>();
    let end = chars.rev().take(tail).collect::<Vec<_>>();
    format!("{start}…{}", end.into_iter().rev().collect::<String>())
}
#[::core::prelude::v1::test]
fn path_labels_preserve_graphemes_and_extensions() {
    let path = "/home/demo/projects/workspace/archive/📂/cafe\u{301}.txt";
    let label = path_label(path, true);
    assert!(label.starts_with("/home/d…") && label.ends_with("/📂/cafe\u{301}.txt"));
    assert_eq!(path_label(path, false), path);
    assert_eq!(path_label("/tmp", true), "/tmp");
}
impl Browser {
    fn listing(c: &Connection, path: &str, offset: usize) -> Result<Self> {
        let entries = c.list(path)?;
        let offset = offset.min(entries.len().saturating_sub(1) / 100 * 100);
        Ok(Self {
            id: c.id.clone(),
            folder: path.into(),
            offset,
            entries,
            editing: None,
        })
    }
    fn open(&mut self, c: &Connection, name: &str) -> Result<String> {
        if c.id != self.id {
            return Err("Open the selected connection again.".into());
        }
        let text = c.read_editor(name)?;
        self.editing = Some(Document {
            name: Some(name.into()),
            original: text.clone(),
            target: engine::target_version(&c.checked(name, false)?),
        });
        Ok(text)
    }
    fn save(&mut self, c: &Connection, name: &str, text: &str) -> Result<()> {
        let doc = self.editing.as_ref().ok_or("Open a file first.")?;
        engine::check_editor_text(text)?;
        if c.id != self.id {
            return Err("Select this connection.".into());
        }
        let target = if let Some(file) = &doc.name {
            if name != file {
                return Err("Reopen the file.".into());
            }
            c.writing(file, false)?;
            let target = c.checked(file, false)?;
            if engine::target_version(&target) != doc.target || c.read_editor(file)? != doc.original
            {
                return Err("File changed on disk. Open it again.".into());
            }
            let mode = target
                .metadata()
                .map_err(|_| "Cannot check permissions.")?
                .permissions();
            atomic_write(&target, text.as_bytes())?;
            std::fs::set_permissions(&target, mode).map_err(|_| "Cannot restore permissions.")?;
            target
        } else {
            if engine::target_version(&c.checked(&self.folder, true)?) != doc.target {
                return Err("Reopen the folder.".into());
            }
            let target = c.new_file(name)?;
            create_private(&target, text.as_bytes())?;
            target
        };
        self.editing = Some(Document {
            name: Some(name.into()),
            original: text.into(),
            target: engine::target_version(&target),
        });
        if let Ok(entries) = c.list(&self.folder) {
            self.entries = entries;
        }
        Ok(())
    }
}
fn action(a: Action) -> Cmd {
    op(panels::Operation::ProjectPath(a))
}
impl Desktop {
    pub fn prune_project_paths(&mut self, keys: &[String]) {
        for key in keys {
            if self
                .data
                .projects
                .iter()
                .any(|p| p.connections.contains(key))
                || self
                    .data
                    .agents
                    .iter()
                    .any(|a| a.settings.connections.contains(key))
            {
                continue;
            }
            if self
                .data
                .connections
                .iter()
                .any(|c| c.id == *key && c.project_path.is_some())
            {
                self.data.connections.retain(|c| c.id != *key);
                self.panel.sessions.revoke(key);
            }
        }
    }
    fn path_grant(&self, id: &str) -> Result<&Connection> {
        let project = self.get("project_account");
        let p = self
            .data
            .projects
            .iter()
            .find(|p| p.id == project && p.connections.iter().any(|k| k == id))
            .ok_or("Select a path in this project.")?;
        self.data
            .connections
            .iter()
            .find(|c| c.id == id && c.folder_connection() && p.connections.contains(&c.id))
            .ok_or_else(|| "Path unavailable.".into())
    }
    pub fn path_page(&self) -> bool {
        self.view == View::Connections && !self.get("paths_form").is_empty()
    }
    pub fn path_dirty(&self) -> bool {
        self.path_page()
            && self.panel.paths.editing.as_ref().is_some_and(|d| {
                self.get("file_text") != d.original
                    || d.name.is_none() && !self.get("file_name").is_empty()
            })
    }
    pub fn path_editable(&self, key: &str) -> bool {
        self.path_page()
            && self.panel.paths.editing.as_ref().is_some_and(|d| {
                self.path_grant(&self.panel.paths.id).is_ok_and(|c| {
                    c.writable
                        && d.name
                            .as_deref()
                            .is_none_or(|v| key == "file_text" && c.writing(v, false).is_ok())
                })
            })
    }
    pub fn path_action(&mut self, cmd: Action, cx: &mut Context<Self>) -> Result<()> {
        use self::Action::{
            Add, Browse, Discard, New, Open, Pick, Read, Refresh, Remove, SaveFile,
        };
        let project = self.get("project_account").to_owned();
        if self.view != View::Connections
            || !self.data.projects.iter().any(|p| p.id == project)
            || !matches!(cmd, Open) && !self.path_page()
        {
            return Err("Select a project.".into());
        }
        if self.path_dirty() && !matches!(cmd, SaveFile | Discard) {
            return Err("Save or discard the file changes first.".into());
        }
        match cmd {
            Open => {
                self.back_to_connectors();
                self.put("paths_form", id());
                self.put("file_access", "Read and write");
            }
            Pick(file) => {
                let form = self.get("paths_form").to_owned();
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: file,
                    directories: !file,
                    multiple: false,
                    prompt: Some(if file { "Choose file" } else { "Choose folder" }.into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first().and_then(|p| p.to_str())
                    {
                        let _ = this.update(cx, |app, cx| {
                            if app.path_page()
                                && app.get("paths_form") == form
                                && app.get("project_account") == project
                            {
                                app.put("path_input", path);
                                app.focus_field("path_input");
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
            Add => {
                let c = grant(
                    self.get("path_input"),
                    self.get("file_access") == "Read and write",
                )?;
                let p = self
                    .data
                    .projects
                    .iter_mut()
                    .find(|p| p.id == project)
                    .ok_or("Select a project.")?;
                if self.data.connections.iter().any(|v| {
                    p.connections.contains(&v.id)
                        && v.folder_connection()
                        && display(v) == display(&c)
                }) {
                    return Err("This path is already connected.".into());
                }
                p.connections.push(c.id.clone());
                self.data.connections.push(c);
                self.put("path_input", "");
                self.editor = Default::default();
                self.persist();
            }
            Remove(key) => {
                if self.jobs.values().any(|j| j.connections.contains(&key)) {
                    return Err("Stop the active request first.".into());
                }
                let own = self.path_grant(&key)?.project_path.is_some();
                if let Some(p) = self.data.projects.iter_mut().find(|p| p.id == project) {
                    p.connections.retain(|v| v != &key);
                }
                if own {
                    self.prune_project_paths(&[key]);
                }
                self.panel.paths = Browser::default();
                self.editor = Default::default();
                self.persist();
            }
            Refresh => {
                self.panel.paths = Browser::default();
                self.editor = Default::default();
            }
            Browse(key, path, offset) => {
                let c = self.path_grant(&key)?;
                // A file endpoint's root listing contains only the granted
                // leaf. Never read contents until the entry is selected.
                self.panel.paths = Browser::listing(c, &path, offset)?;
                self.editor = Default::default();
                self.put("file_name", "");
                self.put("file_text", "");
            }
            Read(key, file) => {
                let c = self.path_grant(&key)?.clone();
                let text = self.panel.paths.open(&c, &file)?;
                self.put(
                    "file_name",
                    if c.project_path.as_deref() == Some(file.as_str()) {
                        display(&c)
                    } else {
                        file
                    },
                );
                self.put("file_text", text);
                self.editor = Default::default();
                self.panel.page_scroll.scroll_to_bottom();
            }
            New => {
                let b = &self.panel.paths;
                let c = self.path_grant(&b.id)?;
                if !c.writable || c.project_path.as_ref().is_some_and(|p| p != ".") {
                    return Err("Choose a writable folder.".into());
                }
                let folder = b.folder.clone();
                self.panel.paths.editing = Some(Document {
                    name: None,
                    original: String::new(),
                    target: engine::target_version(&c.checked(&folder, true)?),
                });
                self.put(
                    "file_name",
                    if folder.is_empty() {
                        String::new()
                    } else {
                        format!("{folder}/")
                    },
                );
                self.put("file_text", "");
                self.focus_field("file_name");
                self.panel.page_scroll.scroll_to_bottom();
            }
            Discard => {
                self.editor = Default::default();
                self.panel.paths.editing = None;
                self.put("file_text", "");
                self.put("file_name", "");
            }
            SaveFile => {
                let c = self.path_grant(&self.panel.paths.id)?.clone();
                let name = if let Some(leaf) = c.project_path.as_ref().filter(|s| s.as_str() != ".")
                {
                    if self.get("file_name") != display(&c) {
                        return Err("Reopen the file.".into());
                    }
                    leaf.clone()
                } else {
                    self.get("file_name").to_owned()
                };
                let text = self.get("file_text").to_owned();
                self.panel.paths.save(&c, &name, &text)?;
                self.focus_field("file_text");
            }
        }
        Ok(())
    }
    pub fn project_paths_page(&self, cx: &mut Context<Self>) -> Div {
        use self::Action::{Add, Browse, Discard, New, Pick, Read, Refresh, Remove, SaveFile};
        let Some(p) = self
            .data
            .projects
            .iter()
            .find(|p| p.id == self.get("project_account"))
        else {
            return self.label("Select a project.");
        };
        let b = &self.panel.paths;
        let button = |label: &str, key: Action, primary: bool, cx: &mut Context<Self>| {
            let cmd = action(key);
            (if primary {
                self.primary(label, cmd, cx)
            } else {
                self.button(label, cmd, cx)
            })
            .h(px(44.))
            .px(px(16.))
            .text_size(px(13.))
            .font_weight(FontWeight::SEMIBOLD)
        };
        let mut card = col()
            .flex_none()
            .border_1()
            .border_color(self.line())
            .rounded(px(12.))
            .p(px(if self.panel.mobile { 20. } else { 24. }))
            .child(
                row()
                    .child(bold("Connected paths").text_size(px(16.)))
                    .child(space())
                    .child(
                        self.hit("Refresh file paths", action(Refresh), cx)
                            .size(px(40.))
                            .justify_center()
                            .child(self.mark(Mark::Refresh, 20.)),
                    ),
            );
        let mut any = false;
        for c in self
            .data
            .connections
            .iter()
            .filter(|c| c.folder_connection() && p.connections.contains(&c.id))
        {
            let gap = if any { 12. } else { 18. };
            any = true;
            let name = display(c);
            let access = if c.writable {
                "Read and write"
            } else {
                "Read only"
            };
            card = card.child(
                bar()
                    .gap(px(12.))
                    .border_1()
                    .border_color(self.line())
                    .p(px(12.))
                    .mt(px(gap))
                    .bg(self.control())
                    .rounded(px(8.))
                    .child(
                        self.hit(
                            format!("{name}, {access}"),
                            action(Browse(c.id.clone(), String::new(), 0)),
                            cx,
                        )
                        .tooltip(screens::tip(name.clone()))
                        .min_w_0()
                        .flex_1()
                        .when(self.panel.mobile, |d| d.flex_none().w_full())
                        .px(px(16.))
                        .py(px(10.))
                        .border_1()
                        .border_color(self.control_line())
                        .child(
                            col()
                                .flex_1()
                                .min_w_0()
                                .child(
                                    div()
                                        .text_size(px(13.))
                                        .line_height(px(16.))
                                        .font_weight(FontWeight::MEDIUM)
                                        .child(path_label(&name, self.panel.mobile)),
                                )
                                .child(
                                    self.label(access)
                                        .mt(px(6.))
                                        .text_size(px(12.))
                                        .line_height(px(15.)),
                                ),
                        ),
                    )
                    .child(
                        button("Disconnect", Remove(c.id.clone()), false, cx)
                            .aria_label(format!("Disconnect path {}", display(c))),
                    ),
            );
        }
        if !any {
            card = card.child(
                self.label("No connected paths")
                    .text_size(px(14.))
                    .line_height(px(22.4))
                    .mt(px(18.))
                    .py(px(18.)),
            );
        }
        let section = || {
            col()
                .flex_none()
                .gap(px(12.))
                .mt(px(24.))
                .pt(px(24.))
                .border_t_1()
                .border_color(self.line())
        };
        card = card.child(
            section()
                .child(
                    bold("Add path")
                        .line_height(px(19.))
                        .text_size(px(16.))
                        .mb(px(4.)),
                )
                .child(
                    self.field("path_input", "File or folder path", 44., cx)
                        .gap(px(12.))
                        .line_height(px(16.)),
                )
                .child(
                    bar()
                        .child(button("Choose file", Pick(true), false, cx))
                        .child(button("Choose folder", Pick(false), false, cx)),
                )
                .child(
                    self.dropdown(
                        "file_access",
                        "Access",
                        &["Read and write", "Read only"],
                        cx,
                    )
                    .gap(px(12.))
                    .line_height(px(16.)),
                )
                .child(row().child(button("Add path", Add, true, cx))),
        );
        if let Ok(c) = self.path_grant(&b.id) {
            let directory = if b.folder.is_empty() {
                display(c)
            } else {
                b.folder.clone()
            };
            let mut heading = bar()
                .child(
                    bold(path_label(&directory, self.panel.mobile))
                        .id("open-directory")
                        .aria_label(directory.clone())
                        .tooltip(screens::tip(directory))
                        .text_size(px(15.))
                        .min_w_0()
                        .when(self.panel.mobile, |d| d.w_full()),
                )
                .when(!self.panel.mobile, |d| d.child(space()));
            let mut rows = col()
                .flex_none()
                .mt(px(28.))
                .pt(px(24.))
                .border_t_1()
                .border_color(self.line());
            let key = &b.id;
            let disabled = |name: &'static str| {
                row()
                    .id(name)
                    .role(Role::Button)
                    .aria_label(name)
                    .aria_description("Unavailable")
                    .opacity(0.48)
                    .flex_none()
                    .rounded(px(8.))
                    .h(px(44.))
                    .px(px(16.))
                    .border_1()
                    .border_color(self.control_line())
                    .bg(self.control())
                    .text_size(px(13.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .child(name)
            };
            if b.folder.is_empty() {
                heading = heading.child(disabled("Parent folder"));
            } else {
                heading = heading.child(button(
                    "Parent folder",
                    Browse(
                        key.clone(),
                        b.folder
                            .rsplit_once('/')
                            .map(|(s, _)| s)
                            .unwrap_or("")
                            .to_string(),
                        0,
                    ),
                    false,
                    cx,
                ));
            }
            if c.writable && c.project_path.as_deref().is_none_or(|v| v == ".") {
                heading = heading.child(button("New file", New, false, cx));
            } else {
                heading = heading.child(disabled("New file"));
            }
            rows = rows.child(heading.mb(px(16.)));
            if b.entries.is_empty() {
                rows = rows.child(self.label("Empty folder"));
            }
            for (name, dir) in b.entries.iter().take(b.offset + 100) {
                let file = if b.folder.is_empty() {
                    name.clone()
                } else {
                    format!("{}/{name}", b.folder)
                };
                let cmd = if *dir {
                    Browse(key.clone(), file, 0)
                } else {
                    Read(key.clone(), file)
                };
                rows = rows.child(
                    self.hit(name, action(cmd), cx)
                        .flex_none()
                        .min_h(px(44.))
                        .px(px(10.))
                        .py(px(10.))
                        .mt(px(4.))
                        .rounded(px(0.))
                        .border_b_1()
                        .border_color(self.line())
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(if *dir {
                            format!("{name}/")
                        } else {
                            name.clone()
                        }),
                );
            }
            if b.entries.len() > b.offset + 100 {
                rows = rows.child(row().child(button(
                    "Load more",
                    Browse(key.clone(), b.folder.clone(), b.offset + 100),
                    false,
                    cx,
                )));
            }
            card = card.child(rows);
        }
        if b.editing.is_some() {
            let mut editor = section()
                .child(
                    self.field("file_name", "File name", 44., cx)
                        .gap(px(12.))
                        .line_height(px(16.)),
                )
                .child(
                    self.field("file_text", "Content", 275., cx)
                        .gap(px(12.))
                        .line_height(px(16.)),
                );
            if self.path_editable("file_text") {
                editor = editor.child(
                    bar()
                        .child(button("Save file", SaveFile, true, cx))
                        .when(self.path_dirty(), |d| {
                            d.child(button("Discard changes", Discard, false, cx))
                        }),
                );
            }
            card = card.child(editor);
        }
        col()
            .flex_none()
            .child(
                row()
                    .gap(px(14.))
                    .child(
                        gpui::img(screens::connector_logo(
                            include_bytes!("../../platform/files.svg"),
                            cx,
                        ))
                        .size(px(40.)),
                    )
                    .child(self.screen_title("File paths")),
            )
            .child(
                self.label(self.data.project_labels().label(p, true))
                    .line_height(px(20.8))
                    .mt(px(6.))
                    .mb(px(14.)),
            )
            .child(card)
    }
}

#[::core::prelude::v1::test]
fn file_grants_stay_with_one_file_and_detect_changes() {
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir(&root).unwrap();
    let leaf = root.join("note.md");
    std::fs::write(&leaf, "first").unwrap();
    std::fs::write(root.join("private.md"), "private").unwrap();
    let c = grant(leaf.to_str().unwrap(), true).unwrap();
    let c: Connection = serde_json::from_value(json!(c)).unwrap();
    assert_eq!(c.list("").unwrap(), vec![("note.md".into(), false)]);
    assert!(c.read("private.md").is_err());
    assert!(c.new_file("new.md").is_err());
    let mut browser = Browser::listing(&c, "", 0).unwrap();
    assert_eq!(browser.open(&c, "note.md").unwrap(), "first");
    browser.save(&c, "note.md", "second").unwrap();
    assert_eq!(std::fs::read_to_string(&leaf).unwrap(), "second");
    std::fs::write(&leaf, "changed").unwrap();
    assert!(browser.save(&c, "note.md", "overwrite").is_err());
    assert_eq!(std::fs::read_to_string(&leaf).unwrap(), "changed");
    let locked = grant(leaf.to_str().unwrap(), false).unwrap();
    assert!(locked.writing("note.md", false).is_err());
    std::fs::remove_file(&leaf).unwrap();
    std::fs::create_dir(&leaf).unwrap();
    std::fs::write(leaf.join("other.txt"), "secret").unwrap();
    assert!(c.list("note.md").is_err());
    assert!(c.read("note.md/other.txt").is_err());
    std::fs::remove_dir_all(root).unwrap();
}

#[::core::prelude::v1::test]
fn typed_home_paths_resolve_before_grant_checks() {
    let root = tempfile::tempdir().unwrap();
    let home = root.path();
    let target = home.join("My notes.md");
    std::fs::write(&target, "sample").unwrap();
    let path = endpoint_path("~/My notes.md", Some(home)).unwrap();
    assert_eq!(path, target);
    let c = grant(path.to_str().unwrap(), false).unwrap();
    assert_eq!(c.read_editor("My notes.md").unwrap(), "sample");
    assert!(c.writing("My notes.md", false).is_err());
    assert!(c.read_editor("elsewhere.md").is_err());
    assert!(endpoint_path("~//tmp", Some(home)).is_err());
    assert!(endpoint_path("~/unknown", None).is_err());
    let blocked = endpoint_path("~/.git", Some(home)).unwrap();
    std::fs::create_dir(&blocked).unwrap();
    assert!(grant(blocked.to_str().unwrap(), true).is_err());
}

#[cfg(all(test, feature = "snapshots"))]
mod file_tests {
    use super::{Action, Desktop, Project, View, display};
    use gpui::TestAppContext;
    #[gpui::test]
    fn single_file_settings_list_only_the_granted_leaf_before_reading(cx: &mut TestAppContext) {
        let root = tempfile::tempdir().unwrap();
        let file = root.path().join("selected.txt");
        std::fs::write(&file, "first").unwrap();
        let sibling = root.path().join("other.txt");
        std::fs::write(&sibling, "separate").unwrap();
        cx.add_window(Desktop::new)
            .update(cx, |d, _, cx| {
                d.data.projects.push(Project {
                    id: "owner".into(),
                    name: "Test".into(),
                    ..Default::default()
                });
                d.go(View::Connections);
                d.put("project_account", "owner");
                d.path_action(Action::Open, cx).unwrap();
                for write in [false, true] {
                    d.put(
                        "file_access",
                        if write { "Read and write" } else { "Read only" },
                    );
                    d.put("path_input", file.to_str().unwrap());
                    d.path_action(Action::Add, cx).unwrap();
                    let c = d.data.connections.last().unwrap().clone();
                    d.path_action(Action::Browse(c.id.clone(), "".into(), 0), cx)
                        .unwrap();
                    assert_eq!(d.panel.paths.entries, vec![("selected.txt".into(), false)]);
                    assert!(d.panel.paths.editing.is_none() && d.get("file_text").is_empty());
                    assert!(d.path_action(Action::New, cx).is_err());
                    assert!(
                        d.path_action(Action::Read(c.id.clone(), "other.txt".into()), cx)
                            .is_err()
                    );
                    d.path_action(Action::Read(c.id.clone(), "selected.txt".into()), cx)
                        .unwrap();
                    assert_eq!(d.get("file_text"), "first");
                    assert_eq!(d.get("file_name"), display(&c));
                    assert!(!d.path_editable("file_name"));
                    assert_eq!(d.path_editable("file_text"), write);
                    d.put("file_text", "second");
                    d.put("file_name", sibling.to_str().unwrap());
                    assert!(d.path_action(Action::SaveFile, cx).is_err());
                    d.put("file_name", display(&c));
                    assert_eq!(d.path_action(Action::SaveFile, cx).is_ok(), write);
                    if !write {
                        d.path_action(Action::Discard, cx).unwrap();
                    }
                    d.path_action(Action::Remove(c.id), cx).unwrap();
                }
                assert_eq!(std::fs::read_to_string(&file).unwrap(), "second");
                assert_eq!(std::fs::read_to_string(&sibling).unwrap(), "separate");
            })
            .unwrap();
    }
}
