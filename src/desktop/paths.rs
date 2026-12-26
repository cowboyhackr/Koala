// Path grants are relative to the canonical folder. Empty legacy grant
// vectors retain the old folder-wide policy and its original write switch.
use crate::{engine, store::*};
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};

#[cfg(windows)]
fn single_link(path: &Path) -> Result<()> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let file = fs::File::open(path).map_err(|_| "Path unavailable.")?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // The file handle stays open until the system finishes writing the metadata.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0
        || info.nNumberOfLinks != 1
    {
        return Err("Linked files are unavailable.".into());
    }
    Ok(())
}
// Saved grants and model paths always use forward slashes. Only convert
// values already produced by the filesystem, never untrusted path input.
pub(crate) fn display(path: &Path) -> String {
    path.to_string_lossy()
        .replace(std::path::MAIN_SEPARATOR, "/")
}

pub(crate) fn child(parent: &str, name: &str) -> String {
    if parent.is_empty() {
        name.to_owned()
    } else {
        format!("{parent}/{name}")
    }
}

fn clean(path: &str) -> Result<&str> {
    let name = path
        .strip_prefix("./")
        .unwrap_or(path)
        .trim_end_matches('/');
    #[cfg(windows)]
    if name.contains(':')
        || name
            .split('/')
            .any(|part| part != "." && part.ends_with([' ', '.']))
    {
        return Err("Use exact file names without drive prefixes or data streams.".into());
    }
    if path.starts_with('/')
        || path.contains('\\')
        || path.chars().any(char::is_control)
        || Path::new(path).is_absolute()
        || (!matches!(name, "." | "")
            && name.split('/').any(|p| {
                p.is_empty()
                    || p == "."
                    || p == ".."
                    || p.eq_ignore_ascii_case(".git")
                    || crate::vault::private_folder(p.as_ref())
            }))
    {
        return Err("Use a relative path outside .git and private chat folders.".into());
    }
    Ok(if name.is_empty() { "." } else { name })
}
pub fn parse(raw: &str, required: bool) -> Result<Vec<String>> {
    let mut out = vec![];
    for line in raw.lines().map(str::trim).filter(|s| !s.is_empty()) {
        let name = clean(line)?.to_owned();
        if !out.contains(&name) {
            out.push(name);
        }
    }
    if required && out.is_empty() {
        return Err("Enter at least one readable path.".into());
    }
    Ok(out)
}
fn within(base: &str, path: &str) -> bool {
    base == "." || path == base || path.strip_prefix(base).is_some_and(|s| s.starts_with('/'))
}
fn permits(paths: &[String], path: &str) -> bool {
    paths.iter().any(|prefix| within(prefix, path))
}
impl Connection {
    pub fn folder_connection(&self) -> bool {
        self.repository.is_none()
            && self.execution.is_none()
            && self.local.is_none()
            && self.youtube.is_none()
            && self.pages.is_none()
            && !self.folder.is_empty()
    }
    pub fn path_config(&self) -> Result<()> {
        if !self.folder_connection() {
            return Ok(());
        }
        if self.auto_save_files && (!self.writable || self.write_paths.is_empty() || self.releases)
        {
            return Err(
                "Automatic saves require writable paths outside release repositories.".into(),
            );
        }
        for name in &self.write_paths {
            if !self.readable.is_empty() && !permits(&self.readable, name) {
                return Err("Writable paths must be readable.".into());
            }
        }
        for name in &self.check_outputs {
            if self.check.is_empty()
                || self
                    .immutable
                    .iter()
                    .any(|p| within(name, p) || within(p, name))
            {
                return Err("Set a check and use output paths outside immutable sources.".into());
            }
            self.writing(name, false)?;
        }
        for name in &self.immutable {
            if !self.writable || !self.write_paths.is_empty() && !permits(&self.write_paths, name) {
                return Err("Immutable sources must be within a writable path.".into());
            }
        }
        Ok(())
    }
    pub fn writing(&self, path: &str, create: bool) -> Result<()> {
        let name = clean(path)?;
        if name == "."
            || !self.folder_connection()
            || !self.writable
            || !self.write_paths.is_empty() && !permits(&self.write_paths, name)
            || !self.allowed(name, false)
        {
            return Err("Path not writable through this connection.".into());
        }
        if !create && permits(&self.immutable, name) {
            return Err("Existing source files are immutable.".into());
        }
        Ok(())
    }
    pub fn permits_receipt(&self, path: &str) -> bool {
        clean(path).is_ok_and(|name| self.allowed(name, false))
    }
    fn allowed(&self, name: &str, list: bool) -> bool {
        if let Some(leaf) = self.project_path.as_deref().filter(|s| *s != ".")
            && !(name == leaf && !list || name == "." && list)
        {
            return false;
        }
        self.folder_connection()
            && (self.readable.is_empty()
                || permits(&self.readable, name)
                || list && self.readable.iter().any(|p| within(name, p)))
    }
    pub fn checked(&self, path: &str, list: bool) -> Result<PathBuf> {
        let name = clean(path)?;
        if !self.allowed(name, list) {
            return Err("Path not readable through this connection.".into());
        }
        let root = Path::new(&self.folder);
        if !root.is_absolute() || root.is_symlink() {
            return Err("Reconnect the project folder.".into());
        }
        let mut current = engine::resolve(&self.folder, "")?;
        if name != "." {
            for part in name.split('/') {
                current.push(part);
                let info = fs::symlink_metadata(&current).map_err(|_| "Path unavailable.")?;
                if !info.is_file() && !info.is_dir() {
                    return Err("Linked or special files are unavailable.".into());
                }
                #[cfg(windows)]
                {
                    use std::os::windows::fs::MetadataExt;
                    use windows_sys::Win32::Storage::FileSystem::FILE_ATTRIBUTE_REPARSE_POINT;
                    if info.file_attributes() & FILE_ATTRIBUTE_REPARSE_POINT != 0 {
                        return Err("Linked files are unavailable.".into());
                    }
                    if info.is_file() {
                        single_link(&current)?;
                    }
                }
                #[cfg(unix)]
                if info.is_file() && std::os::unix::fs::MetadataExt::nlink(&info) != 1 {
                    return Err("Linked files are unavailable.".into());
                }
                #[cfg(any(target_os = "macos", target_os = "windows"))]
                if !fs::read_dir(current.parent().unwrap())
                    .map_err(|_| "Path unavailable.")?
                    .flatten()
                    .any(|d| d.file_name() == part)
                {
                    return Err("Use the exact stored path spelling.".into());
                }
            }
        }
        if self.project_path.as_deref().is_some_and(|s| s != ".")
            && name != "."
            && !current.is_file()
        {
            return Err("Reconnect this file.".into());
        }
        Ok(current)
    }
    pub fn new_file(&self, path: &str) -> Result<PathBuf> {
        self.writing(path, true)?;
        self.checked(
            Path::new(path)
                .parent()
                .and_then(Path::to_str)
                .ok_or("Missing parent.")?,
            true,
        )?;
        engine::new_target(&self.folder, path)
    }
    pub fn create_folder(&self, path: &str, expected: Option<&str>) -> Result<()> {
        let target = self.new_file(path)?;
        if let Some(version) = expected
            && engine::target_version(&target) != version
        {
            return Err("The connection has changed.".into());
        }
        let mut builder = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            builder.mode(0o700);
        }
        builder
            .create(target)
            .map_err(|_| "Cannot create this folder. Check its name and permissions.".to_owned())
    }
    pub fn read_editor(&self, path: &str) -> Result<String> {
        self.checked(path, false)?;
        engine::read_editor(&self.folder, path)
    }
    pub fn read(&self, path: &str) -> Result<String> {
        self.checked(path, false)?;
        engine::read(&self.folder, path)
    }
    pub fn list(&self, path: &str) -> Result<Vec<(String, bool)>> {
        self.checked(path, true)?;
        let parent = clean(path)?;
        if let Some(name) = self.project_path.as_deref().filter(|s| *s != ".") {
            self.checked(name, false)?;
            return Ok(vec![(name.into(), false)]);
        }
        let mut rows = engine::list(&self.folder, path)?;
        rows.retain(|(n, dir)| {
            let name = if parent == "." {
                n.clone()
            } else {
                format!("{parent}/{n}")
            };
            clean(&name).is_ok() && self.allowed(&name, *dir)
        });
        Ok(rows)
    }
    pub fn read_page(&self, path: &str, a: &Value) -> Result<Value> {
        let file = self.checked(path, false)?;
        if !file.is_file() {
            return Err("Select a text file.".into());
        }
        let mut s = String::new();
        use std::io::Read;
        const LIMIT: u64 = 16 * 1024 * 1024;
        fs::File::open(file)
            .map_err(|_| "Cannot open file.")?
            .take(LIMIT + 1)
            .read_to_string(&mut s)
            .map_err(|_| "Cannot read text.")?;
        if s.len() as u64 > LIMIT || s.contains('\0') {
            return Err("Choose a UTF-8 text file up to 16 MB.".into());
        }
        let offset = match a.get("offset") {
            None => 0,
            Some(n) => n
                .as_u64()
                .filter(|n| *n <= LIMIT)
                .ok_or("Invalid offset.")? as usize,
        };
        let count = s.chars().count();
        let mut out = json!({"path":path,"version":engine::version(&s),"characters":count});
        if let Some(q) = a.get("query").filter(|v| v.as_str() != Some("")) {
            let q = q
                .as_str()
                .filter(|s| s.chars().count() <= 1000)
                .ok_or("Invalid literal search.")?;
            let start = s.char_indices().nth(offset).map_or(s.len(), |v| v.0);
            let mut matches = vec![];
            let mut next = offset;
            let mut last = start;
            for (i, _) in s[start..].match_indices(q).take(20) {
                let byte = start + i;
                let hit = next + s[last..byte].chars().count();
                let from = s[..byte].char_indices().rev().nth(99).map_or(0, |p| p.0);
                last = byte + q.len();
                let end = s[last..]
                    .char_indices()
                    .nth(200)
                    .map_or(s.len(), |p| last + p.0);
                matches.push(json!({"offset":hit,"text":&s[from..end]}));
                next = hit + q.chars().count();
            }
            out["next_offset"] = json!((matches.len() == 20 && next < count).then_some(next));
            out["matches"] = json!(matches);
        } else {
            let limit = match a.get("limit") {
                None => 12000,
                Some(n) => n
                    .as_u64()
                    .filter(|n| (1..=24000).contains(n))
                    .ok_or("Invalid page length.")? as usize,
            };
            out["text"] = json!(s.chars().skip(offset).take(limit).collect::<String>());
            out["next_offset"] = json!((offset + limit < count).then_some(offset + limit));
        }
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_grants_hide_siblings_protect_sources_and_page_unicode() {
        let dir = std::env::temp_dir().join(id());
        fs::create_dir_all(dir.join("logs/current/raw")).unwrap();
        fs::create_dir_all(dir.join("logs/old")).unwrap();
        fs::write(dir.join("logs/old/private.txt"), "private").unwrap();
        fs::write(dir.join("logs/current/raw/one.txt"), "🌐 café café").unwrap();
        let c = Connection {
            id: "c".into(),
            folder: dir.display().to_string(),
            writable: true,
            readable: parse("logs/current", true).unwrap(),
            write_paths: parse("logs/current/raw", false).unwrap(),
            immutable: parse("logs/current/raw", false).unwrap(),
            ..Default::default()
        };
        c.path_config().unwrap();
        assert_eq!(c.list("").unwrap(), [("logs".to_owned(), true)]);
        assert_eq!(c.list("logs").unwrap(), [("current".to_owned(), true)]);
        assert!(c.list("logs/old").is_err());
        assert!(c.read("logs/old/private.txt").is_err());
        let path = "logs/current/raw/one.txt";
        let mut scope = Scope {
            connections: vec!["c".into()],
            tools: vec!["read_file".into(), "code".into()],
            ..Default::default()
        };
        let request = json!({"tool":"read_file","connection":"c","path":path,"offset":2,"limit":4});
        let page = engine::tool(&scope, std::slice::from_ref(&c), &request, "")
            .unwrap()
            .0;
        assert_eq!(page["text"], "café");
        assert_eq!(page["next_offset"], 6);
        assert_eq!(
            c.read_page(path, &json!({"query":"café"})).unwrap()["matches"][1]["offset"],
            7
        );
        assert!(c.new_file("logs/current/raw/two.txt").is_ok());
        assert!(c.new_file("logs/current/other.txt").is_err());
        let draft = json!({"tool":"code","connection":"c","path":path,"content":"changed"});
        assert!(engine::tool(&scope, std::slice::from_ref(&c), &draft, "").is_err());
        scope.connections.clear();
        assert!(engine::tool(&scope, std::slice::from_ref(&c), &request, "").is_err());
        assert_eq!(fs::read_to_string(dir.join(path)).unwrap(), "🌐 café café");
        for invalid in ["/", "../x", "a/../c", "a/.Git/h", "a//b"] {
            assert!(parse(invalid, true).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
    #[test]
    fn key_directory_is_private_even_when_a_parent_folder_is_connected() {
        let temp = tempfile::tempdir().unwrap();
        let keys = temp.path().join(crate::vault::KEY_DIR);
        std::fs::create_dir(&keys).unwrap();
        std::fs::write(keys.join("workspace.key"), "fixture").unwrap();
        let parent = temp.path().to_str().unwrap();
        assert!(engine::list(parent, "").unwrap().is_empty());
        let path = format!("{}/workspace.key", crate::vault::KEY_DIR);
        assert!(clean(&path).is_err());
        assert!(engine::read(parent, &path).is_err());
        assert!(engine::read(keys.to_str().unwrap(), "workspace.key").is_err());
        assert!(engine::new_target(parent, &format!("{}/extra", crate::vault::KEY_DIR)).is_err());
    }

    #[test]
    fn legacy_paths_preserve_access_and_block_linked_files() {
        let dir = std::env::temp_dir().join(id());
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("a"), "test").unwrap();
        let c: Connection =
            serde_json::from_value(json!({"id":"legacy","folder":dir,"writable":true})).unwrap();
        assert_eq!(c.read("a").unwrap(), "test");
        assert!(c.new_file("b").is_ok());
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(dir.join("a"), dir.join("b")).unwrap();
            assert!(c.read("b").is_err());
        }
        fs::hard_link(dir.join("a"), dir.join("c")).unwrap();
        assert!(c.read("c").is_err());
        #[cfg(windows)]
        for alias in ["a:stream", "a.", "a ", "C:folder"] {
            assert!(clean(alias).is_err());
        }
        fs::remove_dir_all(dir).unwrap();
    }
}
