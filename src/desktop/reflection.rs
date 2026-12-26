// Reflection is desktop-only. Its temporary source grant is never serialized,
// offered to an agent, or available in a different chat.
use super::*;
use crate::store::Scope;
pub const REFLECTION: &str = "backbone-gpui-reflection";

impl Store {
    pub fn folders(&self, scope: &Scope) -> Vec<Connection> {
        if let Some(root) = scope.grants.reflection.as_ref() {
            return vec![Connection {
                id: REFLECTION.into(),
                name: "Reflection Codebase".into(),
                folder: root.to_string_lossy().to_string(),
                writable: true,
                shell: false,
                ..Default::default()
            }];
        }
        self.connections
            .iter()
            .filter(|c| scope.connections.contains(&c.id))
            .cloned()
            .collect()
    }
    pub fn enter_source(&mut self, project: PathBuf) -> Result<()> {
        let folder = project.join("src/desktop");
        let path = folder
            .canonicalize()
            .map_err(|_| "Choose the Koala source repository.")?;
        if !project.join("Cargo.toml").is_file()
            || !path.join("main.rs").is_file()
            || !path.join("store.rs").is_file()
            || !path.starts_with(project.canonicalize().map_err(|e| e.to_string())?)
        {
            return Err("Choose the Koala source repository.".into());
        }
        let key = format!(
            "{}-{}",
            REFLECTION,
            engine::version(&path.to_string_lossy())
        );
        if !self.chats.iter().any(|c| c.id == key) {
            self.chats.push(Chat {
                id: key.clone(),
                title: "Reflection".into(),
                project: REFLECTION.into(),
                updated: now(),
                ..Default::default()
            });
        }
        self.reflection = Some(path);
        self.current = key;
        self.project = REFLECTION.into();
        Ok(())
    }
    pub fn source_scope(&self, c: &Chat) -> Result<Scope> {
        if !c.agent.is_empty() || c.id != self.current || c.project != REFLECTION {
            return Err("Open Reflection from the app menu.".into());
        }
        let root = self.reflection.as_ref().ok_or("Reflection is closed.")?;
        if c.id
            != format!(
                "{}-{}",
                REFLECTION,
                engine::version(&root.to_string_lossy())
            )
        {
            return Err("Different source checkout.".into());
        }
        let mut scope=Scope{minutes:10,steps:self.ext.inference.tools,think:c.options.unwrap_or(self.options)[1],connections:vec![REFLECTION.into()],instructions:vec!["This private Reflection chat reviews the native Koala desktop sources. List Rust modules and read relevant .rs files before proposing changes. Limit changes to the user request. Do not read secrets. The Code Tool creates review drafts. Saving a draft does not rebuild the app.".into()],..Default::default()};
        scope.grants.reflection = Some(root.clone());
        scope.grants.budget =
            crate::history_budget::Budget::new(c, self.context_length(&scope.grants.policy));
        if !c.options.unwrap_or(self.options)[0] {
            scope.tools = ["list_files", "read_file", "code"]
                .into_iter()
                .filter(|k| self.available(k))
                .map(String::from)
                .collect();
        }
        Ok(scope)
    }
}
fn source(root: &std::path::Path, path: &str, directory: bool) -> Result<PathBuf> {
    let invalid = "Choose a Rust module in the selected source folder.";
    let root_text = root.to_str().ok_or(invalid)?;
    let conn = Connection {
        folder: root_text.into(),
        ..Default::default()
    };
    if root.canonicalize().ok().as_deref() != Some(root) {
        return Err(invalid.into());
    }
    if directory && matches!(path, "" | ".") {
        return Ok(root.to_path_buf());
    }
    let mut parts = path.split('/').peekable();
    let mut base = root.to_path_buf();
    let mut rel = String::new();
    while let Some(part) = parts.next() {
        let is_dir = directory || parts.peek().is_some();
        let name = if is_dir {
            part
        } else {
            part.strip_suffix(".rs").ok_or(invalid)?
        };
        if name.is_empty() || !name.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'_') {
            return Err(invalid.into());
        }
        if !rel.is_empty() {
            rel.push('/');
        }
        rel.push_str(part);
        let next = conn.checked(&rel, is_dir)?;
        if next != base.join(part) || next.is_dir() != is_dir {
            return Err(invalid.into());
        }
        if is_dir
            && ![base.join(format!("{part}.rs")), next.join("mod.rs")]
                .iter()
                .any(|p| p.is_file() && !p.is_symlink())
        {
            return Err(invalid.into());
        }
        base = next;
    }
    Ok(base)
}
pub fn file(root: &std::path::Path, path: &str) -> Result<PathBuf> {
    source(root, path, false)
}
pub fn modules(root: &std::path::Path, path: &str) -> Result<Vec<(String, bool)>> {
    let dir = source(root, path, true)?;
    Ok(engine::list(dir.to_str().ok_or("Invalid folder.")?, "")?
        .into_iter()
        .filter(|(name, d)| {
            let rel = if matches!(path, "" | ".") {
                name.clone()
            } else {
                format!("{path}/{name}")
            };
            source(root, &rel, *d).is_ok()
        })
        .collect())
}

impl Desktop {
    pub(super) fn check_reflection(&self) -> Result<()> {
        if self.blocked
            || self.modal.is_some()
            || self.panel.overlay.is_some()
            || self.jobs.contains_key(&self.data.current)
            || self.path_dirty()
            || self.view == View::Files
                && !self.file.is_empty()
                && self.get("source") != self.original
        {
            return Err("Finish the current reply or close the open editor first.".into());
        }
        Ok(())
    }
    pub(super) fn open_reflection(&mut self, path: PathBuf) -> Result<()> {
        // Recheck when the native picker returns. Focus or an edit may have changed.
        self.check_reflection()?;
        let prior = (
            self.tab,
            self.data.current.clone(),
            self.data.project.clone(),
        );
        self.data.enter_source(path)?;
        if prior.2 != REFLECTION {
            self.panel.reflection_return = Some(prior);
        }
        self.tab = Tab::Chats;
        self.go(View::Chat);
        self.persist();
        Ok(())
    }
    pub(super) fn source_folder(&self) -> Result<PathBuf> {
        let c = self.data.chat().ok_or("Open Reflection first.")?;
        let scope = self.data.source_scope(c)?;
        let path = scope.grants.reflection.ok_or("Reflection is closed.")?;
        if !path.is_dir() || path.canonicalize().ok().as_ref() != Some(&path) {
            return Err("Open the source folder again.".into());
        }
        Ok(path)
    }
    pub(super) fn stop_reflection(&self) {
        for c in self.data.chats.iter().filter(|c| c.project == REFLECTION) {
            if let Some(job) = self.jobs.get(&c.id) {
                job.cancel(failure::StopCause::Access);
            }
        }
    }
    pub(super) fn close_reflection(&mut self) -> Result<()> {
        if self.data.project != REFLECTION || self.data.reflection.is_none() {
            return Err("Reflection is closed.".into());
        }
        let (area, chat, project) = self.panel.reflection_return.take().unwrap_or((
            Tab::Chats,
            String::new(),
            String::new(),
        ));
        self.tab = area;
        if !chat.is_empty()
            && self.data.chats.iter().any(|c| {
                c.id == chat
                    && !c.archived
                    && c.project == project
                    && project != REFLECTION
                    && if area == Tab::Agents {
                        !c.agent.is_empty()
                    } else {
                        c.agent.is_empty()
                    }
            })
        {
            self.data.current = chat;
            self.data.project = project;
        } else if area == Tab::Agents {
            self.go(View::Agents);
            return Ok(());
        } else {
            self.data.current.clear();
            self.data.project = if self
                .data
                .projects
                .iter()
                .any(|p| p.id == project && p.code == (area == Tab::Code))
            {
                project
            } else {
                String::new()
            };
        }
        self.go(View::Chat);
        if !self.data.current.is_empty() {
            self.restore_selected_workspace(false);
        }
        Ok(())
    }
}
