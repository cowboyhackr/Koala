// A draft is a private repository in the Koala profile. Only committed source
// files are copied. The connected working tree, index and remotes are untouched.
use crate::store::*;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::{
    fs,
    path::{Component, Path, PathBuf},
    process::{Command, Stdio},
};

pub fn directory() -> PathBuf {
    #[cfg(test)]
    {
        thread_local! { static SANDBOX:PathBuf=std::env::temp_dir().join(id());}
        SANDBOX.with(Clone::clone)
    }
    #[cfg(not(test))]
    {
        crate::home().join("drafts")
    }
}
fn git(dir: &Path, args: &[&str]) -> Result<String> {
    let result = Command::new("git")
        .env_clear()
        .env("PATH", "/usr/bin:/bin:/opt/homebrew/bin:/usr/local/bin")
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("GIT_ALLOW_PROTOCOL", "file")
        .env("GIT_CONFIG_NOSYSTEM", "1")
        .env("GIT_CONFIG_GLOBAL", "/dev/null")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env("GIT_NO_LAZY_FETCH", "1")
        .current_dir(dir)
        .args([
            "-c",
            "core.hooksPath=/dev/null",
            "-c",
            "core.fsmonitor=false",
            "-c",
            "maintenance.auto=false",
            "-c",
            "gc.auto=0",
            "-c",
            "commit.gpgSign=false",
            "-c",
            "user.name=Koala",
            "-c",
            "user.email=koala@localhost",
        ])
        .args(args)
        .stdin(Stdio::null())
        .output()
        .map_err(|_| "Install Git to create a draft.")?;
    if !result.status.success() {
        return Err(format!(
            "Git {} failed.",
            args.first().unwrap_or(&"operation")
        ));
    }
    String::from_utf8(result.stdout)
        .map(|s| s.trim_end().to_owned())
        .map_err(|_| "Use UTF-8 paths.".to_string())
}
fn valid_date(value: &str) -> bool {
    if value.len() != 10
        || !value.is_ascii()
        || !value.bytes().enumerate().all(|(i, c)| {
            if i == 4 || i == 7 {
                c == b'-'
            } else {
                c.is_ascii_digit()
            }
        })
    {
        return false;
    }
    let Ok(month) = time::Month::try_from(value[5..7].parse::<u8>().unwrap_or_default()) else {
        return false;
    };
    time::Date::from_calendar_date(
        value[..4].parse().unwrap_or_default(),
        month,
        value[8..].parse().unwrap_or_default(),
    )
    .is_ok()
}
fn safe(path: &str, extensions: &[&str]) -> bool {
    let p = Path::new(path);
    !path.is_empty()
        && path.len() < 512
        && path
            .bytes()
            .all(|v| v.is_ascii_alphanumeric() || b"-_./".contains(&v))
        && !path.contains("//")
        && p.components()
            .all(|s| matches!(s,Component::Normal(v) if !v.to_string_lossy().starts_with('.')))
        && p.extension()
            .and_then(|v| v.to_str())
            .is_some_and(|v| extensions.contains(&v))
}
pub fn validate(c: &Connection) -> Result<()> {
    if !c.releases {
        return Ok(());
    }
    if !c.writable
        || (c.check.is_empty() && c.validation.is_empty())
        || !safe(&c.report.replace("{date}", "2000-01-01"), &["md", "txt"])
        || !safe(&c.manifest.replace("{date}", "2000-01-01"), &["json"])
    {
        return Err("Set a Markdown or text report path, a JSON manifest path, file edits and Project Checks.".into());
    }
    let root = Path::new(&c.folder);
    if !root.is_absolute()
        || !root.join(".git").is_dir()
        || git(root, &["rev-parse", "--show-toplevel"])? != c.folder
    {
        return Err("Choose a Git repository root.".into());
    }
    Ok(())
}
fn write(root: &Path, file: &str, data: &[u8]) -> Result<()> {
    let mut path = root.to_owned();
    for name in Path::new(file).components() {
        path.push(name);
        if path.is_symlink() {
            return Err("Release paths cannot contain symbolic links.".into());
        }
    }
    let parent = path.parent().ok_or("Invalid release path.")?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    if path.exists() && !path.is_file() {
        return Err("Invalid release path.".into());
    }
    crate::store::atomic_write(&path, data)
}
fn field<'a>(v: &'a Value, key: &str, max: usize) -> Result<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= max && !s.contains('\0'))
        .ok_or_else(|| format!("Check {key}."))
}
#[derive(serde::Serialize, serde::Deserialize)]
struct Draft {
    key: String,
    grant: String,
    date: String,
    revises: String,
    original: String,
    parent: String,
    commit: String,
    hash: String,
    tree: String,
    #[serde(default)]
    pages: std::collections::BTreeMap<String, String>,
    #[serde(default)]
    files: std::collections::BTreeMap<String, String>,
}
pub(super) fn digest(bytes: impl AsRef<[u8]>) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
impl Draft {
    fn save(&self, base: &Path) -> Result<()> {
        atomic_write(
            &base.join(format!("{}.json", self.key)),
            &serde_json::to_vec(self).map_err(|e| e.to_string())?,
        )
    }
    fn load(base: &Path, key: &str, grant: &str) -> Result<Self> {
        if uuid::Uuid::parse_str(key).is_err() || key.len() != 36 {
            return Err("Invalid workspace ID.".into());
        }
        let path = base.join(format!("{key}.json"));
        if path.is_symlink() {
            return Err("Invalid draft record.".into());
        }
        let d: Draft = fs::read(path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .ok_or("Draft unavailable.")?;
        if d.grant != grant
            || d.key != key
            || !valid_date(&d.date)
            || d.files.len() > 80
            || d.files.keys().any(|p| !data_path(p))
            || d.pages.len() > 40
            || d.pages.keys().any(|p| !html_path(p))
        {
            return Err("Draft unavailable.".into());
        }
        let root = base.join(key);
        if root.is_symlink()
            || root.join(".git").is_symlink()
            || !root.join(".git").is_dir()
            || git(&root, &["rev-parse", "--show-toplevel"])? != root.to_string_lossy()
            || git(&root, &["rev-parse", "HEAD"])?
                != *if d.commit.is_empty() {
                    &d.parent
                } else {
                    &d.commit
                }
            || git(&root, &["write-tree"])? != d.tree
            || !git(&root, &["diff", "--name-only"])?.is_empty()
            || !git(&root, &["ls-files", "--others", "--exclude-standard"])?.is_empty()
            || !git(&root, &["remote"])?.is_empty()
        {
            return Err("The draft changed outside Koala.".into());
        }
        Ok(d)
    }
    fn save_change(
        &mut self,
        base: &Path,
        name: &str,
        target: &Path,
        old: Option<&str>,
        text: &str,
    ) -> Result<()> {
        let root = base.join(&self.key);
        if root.join(name) != target {
            return Err("Draft path changed.".into());
        }
        if let Some(previous) = old {
            if target.canonicalize().ok().as_deref() != Some(target)
                || fs::read(target).ok().as_deref() != Some(previous.as_bytes())
            {
                return Err("Read the changed draft file again.".into());
            }
            atomic_write(target, text.as_bytes())?;
        } else {
            create_private(target, text.as_bytes())?;
        }
        let before = self.tree.clone();
        let stage = (|| -> Result<()> {
            git(&root, &["add", "--", name])?;
            if git(&root, &["hash-object", "--no-filters", "--", name])?
                != git(&root, &["rev-parse", &format!(":{name}")])?
            {
                return Err("A filter changed the draft.".into());
            }
            self.tree = git(&root, &["write-tree"])?;
            let entries = if html_path(name) {
                &mut self.pages
            } else {
                &mut self.files
            };
            if git(&root, &["diff", "--cached", "--name-only", "--", name])?.is_empty() {
                entries.remove(name);
            } else {
                entries.insert(name.into(), digest(text));
            }
            self.save(base)
        })();
        if let Err(error) = stage {
            let _ = git(&root, &["read-tree", &before]);
            if let Some(previous) = old {
                atomic_write(target, previous.as_bytes())?;
            } else {
                fs::remove_file(target).map_err(|e| e.to_string())?;
            }
            return Err(error);
        }
        Ok(())
    }
    fn receipt(&self, report: &str, manifest: &str) -> Value {
        let state = if !self.commit.is_empty() {
            "validated-draft"
        } else if self.hash.is_empty() {
            "draft"
        } else {
            "staged"
        };
        json!({"workspaceId":self.key,"date":self.date,"revises":self.revises,"base":self.parent,"commit":self.commit,"status":state,"reportPath":report,"manifestPath":manifest,"reportSha256":self.hash,"pages":self.pages,"files":self.files,"passed":!self.commit.is_empty()})
    }
}
pub fn draft(
    c: &Connection,
    a: &Value,
    base: PathBuf,
    owner: &str,
    checkpoint: impl FnMut() -> Result<()>,
) -> Result<Value> {
    draft_inner(c, a, base, owner, checkpoint, None)
}

fn html_path(name: &str) -> bool {
    safe(&name.to_ascii_lowercase(), &["html"])
        && !name.contains("/./")
        && name.to_ascii_lowercase().ends_with(".html")
}

// Only the page builder can supply this capability, after running its layout checks.
pub struct PageTarget<'a> {
    connection: Connection,
    owner: &'a str,
    operation: Value,
    base: PathBuf,
}
impl<'a> PageTarget<'a> {
    pub fn prepare(
        scope: &Scope,
        connections: &'a [Connection],
        owner: &'a str,
        base: PathBuf,
        a: &Value,
        check: impl FnMut() -> Result<()>,
    ) -> Result<Option<Self>> {
        if a["tool"] != "save_page"
            || !["connection", "workspaceId", "path", "version"]
                .iter()
                .any(|k| a.get(*k).is_some())
        {
            return Ok(None);
        }
        if scope.grants.reflection.is_some()
            || !["save_page", "repository_release"]
                .iter()
                .all(|t| scope.tools.iter().any(|v| v == t))
        {
            return Err("Grant Page App Builder and Repository Release.".into());
        }
        let connection = connections
            .iter()
            .find(|c| c.id == a["connection"] && scope.connections.contains(&c.id) && c.draft_pages)
            .ok_or("Draft pages are not authorized for this connection.")?;
        if connection.repository.is_some() && !scope.tools.iter().any(|t| t == "project_checks") {
            return Err("Grant Project Checks to use the repository.".into());
        }
        let connection = connection.release_grant(connections, &scope.connections)?;
        let mut operation = json!({"action":"page","connection":connection.id,"workspaceId":a["workspaceId"],"path":a["path"]});
        if let Some(v) = a.get("version") {
            operation["version"] = v.clone();
        }
        draft_inner(
            &connection,
            &operation,
            base.clone(),
            owner,
            check,
            Some(DraftOperation::Inspect),
        )?;
        Ok(Some(Self {
            connection,
            owner,
            operation,
            base,
        }))
    }
    pub fn request(&self, a: &Value) -> Value {
        let mut request = a.clone();
        if let Some(obj) = request.as_object_mut() {
            for k in ["connection", "workspaceId", "path", "version"] {
                obj.remove(k);
            }
        }
        request
    }
    pub fn store(
        self,
        html: &str,
        metrics: &Value,
        check: impl FnMut() -> Result<()>,
    ) -> Result<Value> {
        if !crate::engine::layout_passed(metrics) {
            return Err("The draft must pass desktop and mobile checks.".into());
        }
        draft_inner(
            &self.connection,
            &self.operation,
            self.base,
            self.owner,
            check,
            Some(DraftOperation::Save(html)),
        )
    }
}
pub fn check_draft(
    target: &crate::execution::Target,
    key: &str,
    owner: &str,
    checkpoint: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let c = &target.files;
    draft_inner(
        c,
        &json!({"action":"check","connection":c.id,"workspaceId":key}),
        directory(),
        owner,
        checkpoint,
        Some(DraftOperation::Check(target)),
    )
}
type InspectFiles<'a> =
    dyn FnMut(&Connection, &mut dyn FnMut() -> Result<()>) -> Result<Value> + 'a;

pub fn with_files(
    scope: &Scope,
    connections: &[Connection],
    owner: &str,
    a: &Value,
    check: impl FnMut() -> Result<()>,
    mut inspect: impl FnMut(&Connection, &mut dyn FnMut() -> Result<()>) -> Result<Value>,
) -> Result<Value> {
    let (files, repo) = file_grant(scope, connections, a)?;
    let op = json!({"action":"files","connection":repo.id,"workspaceId":a["workspaceId"]});
    draft_inner(
        &repo,
        &op,
        directory(),
        owner,
        check,
        Some(DraftOperation::Files(files, &mut inspect)),
    )
}

fn file_grant<'a>(
    scope: &Scope,
    connections: &'a [Connection],
    a: &Value,
) -> Result<(&'a Connection, Connection)> {
    if !scope.tools.iter().any(|s| s == "repository_release")
        || scope.grants.reflection.is_some()
        || scope.grants.policy.private_tree
    {
        return Err("Grant Repository Release for this draft.".into());
    }
    let files = connections
        .iter()
        .find(|c| {
            c.id == a["connection"] && scope.connections.contains(&c.id) && c.folder_connection()
        })
        .ok_or("Select the draft's Project Files connection.")?;
    let repo = crate::repository::for_check(files, connections, scope)?;
    if !repo.releases || repo.id != files.id && !scope.tools.iter().any(|s| s == "project_checks") {
        return Err("Grant the linked repository and required checks.".into());
    }
    Ok((files, repo))
}

fn data_path(name: &str) -> bool {
    safe(name, &["txt", "md", "csv", "tsv", "json"]) && !name.contains("/./")
}

// Preview and save both resolve the current grant and reopen the same draft.
// Only the engine can authorize a save after inspecting complete HTML templates.
pub fn edit_files(
    scope: &Scope,
    connections: &[Connection],
    owner: &str,
    a: &Value,
    reviewed: Option<&Value>,
    check: impl FnMut() -> Result<()>,
) -> Result<(Value, Option<crate::changes::Saved>)> {
    if a["tool"] != "project_files" || !scope.tools.iter().any(|k| k == "project_files") {
        return Err("Grant Project Files.".into());
    }
    let (_, repo) = file_grant(scope, connections, a)?;
    if !repo.draft_files {
        return Err("Enable Project Files edits in release drafts.".into());
    }
    let op = json!({"connection":repo.id,"workspaceId":a["workspaceId"],"action":"edit"});
    let mut saved = None;
    let result = draft_inner(
        &repo,
        &op,
        directory(),
        owner,
        check,
        Some(DraftOperation::Edit(a, reviewed, &mut saved)),
    )?;
    Ok((result, saved))
}

enum DraftOperation<'a> {
    Edit(
        &'a Value,
        Option<&'a Value>,
        &'a mut Option<crate::changes::Saved>,
    ),
    Files(&'a Connection, &'a mut InspectFiles<'a>),
    Check(&'a crate::execution::Target),
    Inspect,
    Save(&'a str),
}
fn draft_inner(
    c: &Connection,
    a: &Value,
    base: PathBuf,
    owner: &str,
    mut checkpoint: impl FnMut() -> Result<()>,
    page: Option<DraftOperation<'_>>,
) -> Result<Value> {
    static LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _lock = LOCK.lock().map_err(|_| "Release unavailable.")?;
    checkpoint()?;
    if !c.releases || a["connection"] != c.id || owner.is_empty() {
        return Err("Repository Release is disabled for this connection.".into());
    }
    let action = match a.get("action") {
        None => "create",
        Some(v) => v.as_str().ok_or("Invalid release action.")?,
    };
    let allowed: &[&str] = match action {
        "create" => &["report", "date", "message"],
        "start" => &["date"],
        "revise" | "status" | "diff" => &["workspaceId"],
        "edit" if matches!(page, Some(DraftOperation::Edit(..))) && c.draft_files => {
            &["workspaceId"]
        }
        "files" if matches!(page, Some(DraftOperation::Files(..))) => &["workspaceId"],
        "check" if matches!(page, Some(DraftOperation::Check(_))) => &["workspaceId"],
        "page"
            if matches!(
                page,
                Some(DraftOperation::Inspect | DraftOperation::Save(_))
            ) && c.draft_pages =>
        {
            &["workspaceId", "path", "version"]
        }
        "readPage" | "mkdir" if c.draft_pages => &["workspaceId", "path"],
        "stage" => &["workspaceId", "report"],
        "commit" => &["workspaceId", "message"],
        _ => return Err("Unsupported release action.".into()),
    };
    if a.as_object().is_none_or(|v| {
        v.keys().any(|k| {
            !matches!(k.as_str(), "tool" | "action" | "connection")
                && !allowed.contains(&k.as_str())
        })
    }) {
        return Err("Unsupported release field.".into());
    }
    validate(c)?;
    let repo = Path::new(&c.folder);
    let original = git(repo, &["rev-parse", "HEAD"])?;
    if base.starts_with(repo) {
        return Err("Use a repository outside the Koala profile.".into());
    }
    let mut builder = fs::DirBuilder::new();
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        builder.mode(0o700);
    }
    builder
        .recursive(true)
        .create(&base)
        .map_err(|e| e.to_string())?;
    if base.is_symlink() {
        return Err("Invalid draft directory.".into());
    }
    let base = base.canonicalize().map_err(|e| e.to_string())?;
    if base.starts_with(repo) {
        return Err("Use a repository outside the Koala profile.".into());
    }
    let grant = digest(serde_json::to_vec(&(owner, c)).map_err(|e| e.to_string())?);
    let mut source = repo.to_owned();
    let mut parent = original.clone();
    let mut revises = String::new();
    let mut prior = None;
    let date = if matches!(action, "create" | "start") {
        field(a, "date", 10)?.to_owned()
    } else {
        let item = Draft::load(&base, field(a, "workspaceId", 36)?, &grant)?;
        if item.original != original {
            return Err("The repository changed. Start a new draft.".into());
        }
        let date = item.date.clone();
        if action == "revise" {
            if item.commit.is_empty() {
                return Err("Select a validated draft.".into());
            }
            source = base.join(&item.key);
            revises = item.key;
            parent = item.commit;
        } else {
            prior = Some(item)
        }
        date
    };
    if !valid_date(&date) {
        return Err("Enter a valid date in YYYY-MM-DD format.".into());
    }
    let report = c.report.replace("{date}", &date);
    let manifest = c.manifest.replace("{date}", &date);
    c.writing(&report, false)?;
    c.writing(&manifest, false)?;
    if matches!(action, "start" | "revise") {
        for entry in fs::read_dir(&base).map_err(|e| e.to_string())?.flatten() {
            let path = entry.path();
            if path.extension().is_some_and(|e| e == "json")
                && let Some(k) = path.file_stem().and_then(|s| s.to_str())
                && let Ok(saved) = Draft::load(&base, k, &grant)
                && saved.date == date
                && saved.original == original
                && saved.revises == revises
            {
                let mut receipt = saved.receipt(&report, &manifest);
                receipt["reused"] = json!(true);
                return Ok(receipt);
            }
        }
    }
    let new = prior.is_none();
    let mut d = prior.unwrap_or_else(|| Draft {
        key: id(),
        grant,
        date,
        revises,
        original,
        parent,
        commit: String::new(),
        hash: String::new(),
        tree: String::new(),
        pages: Default::default(),
        files: Default::default(),
    });
    let root = base.join(&d.key);
    if new {
        builder
            .recursive(false)
            .create(&root)
            .map_err(|e| e.to_string())?;
    }
    let result = (|| {
        if new {
            git(&root, &["init", "--quiet"])?;
            git(
                &root,
                &[
                    "fetch",
                    "--no-tags",
                    "--depth=1",
                    "--no-recurse-submodules",
                    "--",
                    source.to_str().ok_or("Invalid source.")?,
                    "HEAD",
                ],
            )?;
            if git(&root, &["rev-parse", "FETCH_HEAD"])? != d.parent {
                return Err("Repository changed before checkout.".into());
            }
            git(&root, &["checkout", "--quiet", "--detach", &d.parent])?;
            d.tree = git(&root, &["write-tree"])?;
        }
        checkpoint()?;
        if action == "diff" {
            let mut receipt = d.receipt(&report, &manifest);
            let mut args = vec![
                "diff",
                "--no-ext-diff",
                "--no-textconv",
                "--no-renames",
                &d.parent,
                "--",
                &report,
                &manifest,
            ];
            args.extend(d.pages.keys().chain(d.files.keys()).map(String::as_str));
            let diff = git(&root, &args)?;
            receipt["diff"] = json!(diff.chars().take(24000).collect::<String>());
            receipt["truncated"] = json!(diff.chars().nth(24000).is_some());
            return Ok(receipt);
        }
        if matches!(action, "start" | "revise") {
            d.save(&base)?;
        }
        if matches!(action, "start" | "revise" | "status")
            || !d.commit.is_empty() && action == "commit"
        {
            return Ok(d.receipt(&report, &manifest));
        }
        if let Some(DraftOperation::Files(files, inspect)) = page {
            let mut folder = files.clone();
            folder.folder = root.to_str().ok_or("Invalid draft folder.")?.to_owned();
            let mut receipt = inspect(&folder, &mut checkpoint)?;
            checkpoint()?;
            Draft::load(&base, &d.key, &d.grant)?;
            if git(repo, &["rev-parse", "HEAD"])? != d.original {
                return Err("The repository changed during inspection.".into());
            }
            receipt["workspaceId"] = json!(d.key);
            receipt["tree"] = json!(d.tree);
            return Ok(receipt);
        }
        if !d.commit.is_empty() {
            return Err("Revise the validated draft before editing.".into());
        }
        if let Some(DraftOperation::Edit(request, reviewed, saved)) = page {
            let name = field(request, "path", 511)?;
            let directory = request["action"] == "mkdir";
            if directory && !data_path(&format!("{name}/entry.txt"))
                || !directory && !data_path(name)
                || name.eq_ignore_ascii_case(&manifest)
                || name.eq_ignore_ascii_case(&report) && name != report
                || directory && name == report
            {
                return Err("Select a draft data path. Stage creates the manifest.".into());
            }
            let mut folder = c.clone();
            folder.folder = root.to_str().ok_or("Invalid draft folder.")?.to_owned();
            let create = directory || request["action"] == "create";
            folder.writing(name, create)?;
            let (target, old) = if create {
                (folder.new_file(name)?, None)
            } else {
                if request["action"] != "patch"
                    || !git(&root, &["ls-files", "--stage", "--", name])?.starts_with("100644 ")
                {
                    return Err("Patch a tracked, non-executable data file.".into());
                }
                (folder.checked(name, false)?, Some(folder.read(name)?))
            };
            if d.files.len() >= 80 && !d.files.contains_key(name) {
                return Err("Edit at most 80 draft data files.".into());
            }
            let mut proposal =
                json!({"tree":d.tree,"workspaceId":d.key,"path":name,"directory":directory});
            let text = if directory {
                String::new()
            } else {
                let next =
                    crate::changes::proposal(request, old.as_deref().unwrap_or_default(), true)?;
                proposal["version"] = json!(crate::engine::version(&next));
                next
            };
            let Some(verified) = reviewed else {
                proposal["content"] = json!(text);
                return Ok(proposal);
            };
            if verified["tree"] != d.tree
                || verified["workspaceId"] != d.key
                || verified["path"] != name
                || verified["version"] != proposal["version"]
                || verified["directory"] != directory
            {
                return Err("Draft changed during review. Read the file again.".into());
            }
            let templates = crate::fabrication::embedded(&text)?;
            let layout = &verified["review"];
            let passed = match templates.len() {
                0 => true,
                1 => crate::engine::layout_passed(layout),
                n => layout
                    .as_array()
                    .is_some_and(|a| a.len() == n && a.iter().all(crate::engine::layout_passed)),
            };
            if !passed || verified["rejected"] == true {
                return Err("Review the draft layout at both widths.".into());
            }
            checkpoint()?;
            if directory {
                folder.create_folder(name, None)?;
            } else {
                if name == report {
                    d.hash.clear();
                }
                d.save_change(&base, name, &target, old.as_deref(), &text)?;
            }
            proposal["tree"] = json!(d.tree);
            proposal["savedFile"] = json!(name);
            proposal["created"] = json!(create);
            proposal["scope"] = json!("private draft");
            *saved = Some(crate::changes::Saved::capture(
                0,
                old.as_deref().unwrap_or_default(),
                &text,
                create,
            ));
            return Ok(proposal);
        }
        if let Some(DraftOperation::Check(target)) = page {
            let result =
                crate::checks::run_timed(&target.program, &root, target.seconds, &mut checkpoint)?;
            Draft::load(&base, &d.key, &d.grant)?;
            if git(repo, &["rev-parse", "HEAD"])? != d.original {
                return Err("Repository changed during checks.".into());
            }
            return Ok(
                json!({"workspaceId":d.key,"passed":result["status"]==0,"check":result,"tree":d.tree,"scope":"private draft"}),
            );
        }
        if matches!(action, "mkdir" | "page" | "readPage") {
            let name = field(a, "path", 512)?;
            let mut folder = c.clone();
            folder.folder = root.to_str().ok_or("Invalid draft folder.")?.to_owned();
            if action == "mkdir" {
                if !html_path(&format!("{name}/index.html")) {
                    return Err("Use a relative folder name.".into());
                }
                let path = folder.new_file(name)?;
                checkpoint()?;
                fs::create_dir(path).map_err(|_| "Cannot create draft folder.")?;
                return Ok(json!({"created":true,"workspaceId":d.key,"path":name}));
            }
            if !html_path(name) {
                return Err("Use a relative .html path.".into());
            }
            let create = action == "page" && a.get("version").is_none();
            let (target, old) = if create {
                (folder.new_file(name)?, None)
            } else {
                let contents = folder.read(name)?;
                let hash = digest(&contents);
                if !git(&root, &["ls-files", "--stage", "--", name])?.starts_with("100644 ") {
                    return Err("Select a tracked, non-executable draft page.".into());
                }
                if action == "readPage" {
                    return Ok(
                        json!({"workspaceId":d.key,"path":name,"version":hash,"content":contents}),
                    );
                }
                if a["version"] != hash {
                    return Err("Draft version changed. Read the current page.".into());
                }
                folder.writing(name, false)?;
                (folder.checked(name, false)?, Some(contents))
            };
            if d.pages.len() >= 40 && !d.pages.contains_key(name) {
                return Err("A draft can contain up to 40 changed pages.".into());
            }
            let Some(DraftOperation::Save(html)) = page else {
                return Ok(Value::Null);
            };
            if html.len() > 524288 || html.contains('\0') || !html.contains('<') {
                return Err("Use HTML up to 512 KiB.".into());
            }
            let hash = digest(html);
            if old.as_deref() != Some(html) {
                checkpoint()?;
                d.save_change(&base, name, &target, old.as_deref(), html)?;
            }
            return Ok(
                json!({"workspaceId":d.key,"path":name,"version":hash,"created":create,"staged":d.pages.contains_key(name)}),
            );
        }
        if matches!(action, "stage" | "create") {
            let saved;
            let text = if action == "stage" && a.get("report").is_none() {
                if !c.draft_files || !d.files.contains_key(&report) && d.hash.is_empty() {
                    return Err("Save the draft report first or supply its text.".into());
                }
                let mut folder = c.clone();
                folder.folder = root.to_str().ok_or("Invalid draft folder.")?.to_owned();
                saved = folder.read(&report)?;
                if saved.trim().is_empty() || saved.len() > 524288 {
                    return Err("Supply a report up to 512 KiB.".into());
                }
                saved.as_str()
            } else {
                field(a, "report", 524288)?
            };
            d.files.remove(&report);
            d.hash = digest(text);
            let metadata = serde_json::to_vec_pretty(
                &json!({"reportPath":report,"reportDate":d.date,"reportSha256":d.hash}),
            )
            .map_err(|e| e.to_string())?;
            write(&root, &report, text.as_bytes())?;
            write(&root, &manifest, &metadata)?;
            git(&root, &["add", "--", &report, &manifest])?;
            d.tree = git(&root, &["write-tree"])?;
            if action == "stage" {
                d.save(&base)?;
                return Ok(d.receipt(&report, &manifest));
            }
        }
        let msg = field(a, "message", 200)?;
        if d.hash.is_empty() {
            return Err("Stage the report before committing.".into());
        }
        let check = crate::repository::validate_all(c, &root, &mut checkpoint)?;
        if check["status"] != 0 {
            return Ok(json!({"status":"failed","passed":false,"check":check}));
        }
        checkpoint()?;
        if git(repo, &["rev-parse", "HEAD"])? != d.original
            || git(&root, &["rev-parse", "HEAD"])? != d.parent
            || git(&root, &["write-tree"])? != d.tree
            || !git(&root, &["ls-files", "--others", "--exclude-standard"])?.is_empty()
        {
            return Err("The repository changed during validation.".into());
        }
        let metadata = serde_json::to_vec_pretty(
            &json!({"reportPath":report,"reportDate":d.date,"reportSha256":d.hash}),
        )
        .map_err(|e| e.to_string())?;
        let mut expected = d.pages.clone();
        expected.extend(d.files.clone());
        expected.insert(report.clone(), d.hash.clone());
        expected.insert(manifest.clone(), digest(&metadata));
        for (name, hash) in &expected {
            let p = root.join(name);
            if p.canonicalize().ok().as_ref() != Some(&p)
                || digest(fs::read(&p).map_err(|e| e.to_string())?) != *hash
                || git(&root, &["hash-object", "--no-filters", "--", name])?
                    != git(&root, &["rev-parse", &format!(":{name}")])?
            {
                return Err("A release file changed during validation.".into());
            }
        }
        let names = git(&root, &["diff", "--cached", "--name-only", "--no-renames"])?;
        if names.lines().count() != expected.len()
            || !expected
                .keys()
                .all(|p| names.lines().any(|n| n == p.as_str()))
            || !git(&root, &["diff", "--name-only"])?.is_empty()
        {
            return Err(
                "Only checked pages, authorized data files, the report and manifest can change. The report and manifest must differ from the base revision."
                    .into(),
            );
        }
        git(&root, &["commit", "--quiet", "-m", msg])?;
        d.commit = git(&root, &["rev-parse", "HEAD"])?;
        if git(&root, &["rev-parse", "HEAD^{tree}"])? != d.tree {
            return Err("The commit changed during validation.".into());
        }
        d.save(&base)?;
        let mut receipt = d.receipt(&report, &manifest);
        receipt["check"] = check;
        Ok(receipt)
    })();
    if new && !base.join(format!("{}.json", d.key)).exists() {
        let _ = fs::remove_dir_all(root);
    }
    result
}
#[cfg(all(test, target_os = "macos", feature = "snapshots"))]
pub fn test_page(folder: &Path) -> (Connection, String) {
    git(folder, &["init", "--quiet"]).unwrap();
    git(folder, &["add", "sample.html"]).unwrap();
    git(folder, &["commit", "-qm", "Initial"]).unwrap();
    let c = Connection {
        id: "c".into(),
        folder: folder.canonicalize().unwrap().display().to_string(),
        writable: true,
        report: "report.md".into(),
        manifest: "manifest.json".into(),
        check: vec!["/usr/bin/true".into()],
        releases: true,
        draft_pages: true,
        ..Default::default()
    };
    let w = draft(
        &c,
        &json!({"action":"start","date":"2024-04-25","connection":"c"}),
        directory(),
        "isolated",
        || Ok(()),
    )
    .unwrap();
    (c, w["workspaceId"].as_str().unwrap().into())
}
#[cfg(all(test, target_os = "macos", feature = "snapshots"))]
#[test]
fn project_checks_require_the_owning_open_draft() {
    let root = std::env::temp_dir().join(id());
    fs::create_dir(&root).unwrap();
    fs::write(root.join("sample.html"), "Initial").unwrap();
    let (c, key) = test_page(&root);
    let scope = Scope {
        connections: vec![c.id.clone()],
        tools: vec!["project_checks".into(), "repository_release".into()],
        ..Default::default()
    };
    let call =
        |a: &Value, owner: &str| crate::engine::tool(&scope, std::slice::from_ref(&c), a, owner);
    let mut a = json!({"tool":"project_checks","action":"run","connection":"c"});
    assert!(call(&a, "isolated").is_err());
    a["workspaceId"] = json!(key);
    assert!(call(&a, "other").is_err());
    let result = call(&a, "isolated").unwrap().0;
    assert_eq!(result["scope"], "private draft");
    assert_eq!(result["check"]["restricted"], true);
    assert_eq!(result["passed"], true);
    fs::remove_dir_all(root).unwrap();
    fs::remove_dir_all(directory()).unwrap();
}
#[cfg(target_os = "macos")]
#[test]
fn release_validation_never_edits_the_connected_checkout() {
    let path = std::env::temp_dir().join(id());
    let repo = path.join("repo");
    let drafts = path.join("drafts");
    fs::create_dir_all(&repo).unwrap();
    let repo = repo.canonicalize().unwrap();
    git(&repo, &["init", "--quiet"]).unwrap();
    fs::write(repo.join("README"), "base").unwrap();
    git(&repo, &["add", "README"]).unwrap();
    git(&repo, &["commit", "-qm", "Initial"]).unwrap();
    let head = git(&repo, &["rev-parse", "HEAD"]).unwrap();
    fs::write(repo.join("README"), "private change").unwrap();
    let mut c = Connection {
        id: "c".into(),
        folder: repo.display().to_string(),
        writable: true,
        report: "reports/{date}.md".into(),
        manifest: "reports/{date}.json".into(),
        check: vec!["/usr/bin/true".into()],
        ..Default::default()
    };
    let a = json!({"tool":"repository_release","connection":"c","date":"2024-02-29","message":"Example","report":"Report"});
    assert!(draft(&c, &a, drafts.clone(), "user", || Ok(())).is_err());
    c.releases = true;
    assert!(!valid_date("2023-02-29"));
    assert!(!safe("../escape.md", &["md"]));
    let v = draft(&c, &a, drafts.clone(), "user", || Ok(())).unwrap();
    assert_eq!(v["status"], "validated-draft");
    let run = |mut action: Value, owner: &str| {
        action["connection"] = json!("c");
        draft(&c, &action, drafts.clone(), owner, || Ok(()))
    };
    let key = &v["workspaceId"];
    let revise = json!({"action":"revise","workspaceId":key});
    assert!(run(revise.clone(), "other").is_err());
    assert!(run(json!({"action":"publish","workspaceId":key}), "user").is_err());
    assert!(
        run(
            json!({"action":"stage","workspaceId":key,"report":"X"}),
            "user"
        )
        .is_err()
    );
    let fresh = run(revise.clone(), "user").unwrap();
    let k = &fresh["workspaceId"];
    assert_ne!(key, k);
    assert_eq!(run(revise, "user").unwrap()["workspaceId"], *k);
    assert_eq!(
        run(
            json!({"action":"stage","workspaceId":k,"report":"Corrected"}),
            "user"
        )
        .unwrap()["status"],
        "staged"
    );
    let changes = run(json!({"action":"diff","workspaceId":k}), "user").unwrap();
    assert!(changes["diff"].as_str().unwrap().contains("+Corrected"));
    let update = run(
        json!({"action":"commit","workspaceId":k,"message":"Revision"}),
        "user",
    )
    .unwrap();
    assert_eq!(update["base"], v["commit"]);
    assert_eq!(update["status"], "validated-draft");
    let revised = drafts.join(k.as_str().unwrap());
    fs::write(revised.join("README"), "changed").unwrap();
    assert!(run(json!({"action":"status","workspaceId":k}), "user").is_err());
    let root = drafts.join(v["workspaceId"].as_str().unwrap());
    assert_eq!(fs::read_to_string(root.join("README")).unwrap(), "base");
    assert_eq!(
        fs::read_to_string(root.join("reports/2024-02-29.md")).unwrap(),
        "Report"
    );
    assert_eq!(git(&root, &["remote"]).unwrap(), "");
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]).unwrap(), head);
    assert_eq!(
        fs::read_to_string(repo.join("README")).unwrap(),
        "private change"
    );
    assert!(!repo.join("reports").exists());
    c.check[0] = "/usr/bin/false".into();
    assert_eq!(
        draft(&c, &a, drafts.clone(), "user", || Ok(())).unwrap()["status"],
        "failed"
    );
    assert_eq!(fs::read_dir(&drafts).unwrap().count(), 4);
    c.check[0] = "/usr/bin/true".into();
    c.write_paths = vec!["reports".into(), "site".into()];
    assert!(
        serde_json::to_value(&c)
            .unwrap()
            .get("draft_pages")
            .is_none()
    );
    c.draft_pages = true;
    let start = json!({"connection":"c","action":"start","date":"2024-03-01"});
    let run = |mut a: Value| {
        a["connection"] = json!("c");
        draft(&c, &a, drafts.clone(), "user", || Ok(()))
    };
    let w = run(start).unwrap()["workspaceId"].clone();
    let folder = drafts.join(w.as_str().unwrap());
    let scope = Scope {
        connections: vec![c.id.clone()],
        tools: vec!["save_page".into(), "repository_release".into()],
        ..Default::default()
    };
    let target = |request: &Value| {
        PageTarget::prepare(
            &scope,
            std::slice::from_ref(&c),
            "user",
            drafts.clone(),
            request,
            || Ok(()),
        )
    };
    let mut request = json!({"tool":"save_page","connection":"c","workspaceId":w,"title":"Site","path":"site/index.html","html":"<h1>Title</h1>"});
    assert!(target(&request).is_err());
    for p in ["../site", "site/.git", "blocked", "site//bad"] {
        assert!(run(json!({"action":"mkdir","workspaceId":w,"path":p})).is_err());
    }
    run(json!({"action":"mkdir","workspaceId":w,"path":"site"})).unwrap();
    let page = target(&request).unwrap().unwrap();
    assert_eq!(
        page.request(&request),
        json!({"tool":"save_page","title":"Site","html":"<h1>Title</h1>"})
    );
    assert!(run(json!({"action":"page","workspaceId":w,"path":"site/index.html"})).is_err());
    assert!(page.store("<h1>Title</h1>", &json!([]), || Ok(())).is_err());
    let good =
        json!([{"width":1440,"height":900,"issues":[]},{"width":390,"height":844,"issues":[]}]);
    let page = target(&request).unwrap().unwrap();
    let stale = target(&request).unwrap().unwrap();
    let receipt = page.store("<h1>Title</h1>", &good, || Ok(())).unwrap();
    assert!(stale.store("<h1>Stale</h1>", &good, || Ok(())).is_err());
    let current =
        run(json!({"action":"readPage","workspaceId":w,"path":"site/index.html"})).unwrap();
    assert_eq!(current["version"], receipt["version"]);
    assert_eq!(current["content"], "<h1>Title</h1>");
    request["version"] = json!("stale");
    assert!(target(&request).is_err());
    request["version"] = current["version"].clone();
    target(&request)
        .unwrap()
        .unwrap()
        .store("<h1>Revised</h1>", &good, || Ok(()))
        .unwrap();
    let diff = run(json!({"action":"diff","workspaceId":w})).unwrap();
    assert!(diff["diff"].as_str().unwrap().contains("+<h1>Revised</h1>"));
    run(json!({"action":"stage","workspaceId":w,"report":"Complete"})).unwrap();
    let result = run(json!({"action":"commit","workspaceId":w,"message":"Review"})).unwrap();
    assert_eq!(result["status"], "validated-draft");
    assert_eq!(
        fs::read_to_string(folder.join("site/index.html")).unwrap(),
        "<h1>Revised</h1>"
    );
    assert!(!repo.join("site").exists());
    assert_eq!(git(&repo, &["rev-parse", "HEAD"]).unwrap(), head);
    assert!(target(&request).is_err());
    fs::remove_dir_all(path).unwrap();
}

#[cfg(all(test, target_os = "macos", feature = "snapshots"))]
#[test]
fn draft_edits_require_a_current_grant_and_the_reviewed_tree() {
    let repo = tempfile::tempdir().unwrap();
    fs::write(repo.path().join("sample.html"), "Initial").unwrap();
    let (mut c, old) = test_page(repo.path());
    let scope = Scope {
        tools: vec!["project_files".into(), "repository_release".into()],
        connections: vec![c.id.clone()],
        ..Default::default()
    };
    let prepare = |conn: &Connection, key: &str, path: &str, text: &str| {
        let a = json!({"tool":"project_files","action":"create","connection":conn.id,"workspaceId":key,"path":path,"text":text});
        crate::engine::tool(&scope, std::slice::from_ref(conn), &a, "isolated").map(|r| r.0)
    };
    assert!(prepare(&c, &old, "report.md", "Report").is_err());
    c.draft_files = true;
    c.immutable = vec!["sources".into()];
    assert!(prepare(&c, &old, "report.md", "Report").is_err());
    let release = |mut a: Value| {
        a["connection"] = json!(c.id);
        draft(&c, &a, directory(), "isolated", || Ok(()))
    };
    let draft = release(json!({"action":"start","date":"2024-04-25"})).unwrap();
    let key = draft["workspaceId"].as_str().unwrap();
    let edit = |mut a: Value, reviewed: Option<&Value>| {
        a["tool"] = json!("project_files");
        a["connection"] = json!(c.id);
        a["workspaceId"] = json!(key);
        crate::decisions::normalize(&mut a, &scope)?;
        edit_files(
            &scope,
            std::slice::from_ref(&c),
            "isolated",
            &a,
            reviewed,
            || Ok(()),
        )
        .map(|(receipt, edit)| {
            assert_eq!(edit.is_some(), reviewed.is_some());
            if let Some(change) = edit
                && a["action"] == "patch"
            {
                assert_eq!((change.removed, change.added), (1, 1));
                assert_eq!(change.lines[0].2, "Report");
                assert_eq!(change.lines[1].2, "Updated");
                assert!(!receipt.to_string().contains("Updated"));
            }
            receipt
        })
    };
    let apply = |a: Value| -> Result<Value> {
        let initial = edit(a.clone(), None)?;
        edit(a, Some(&initial))
    };
    for p in [
        "../report.md",
        "manifest.json",
        "site.html",
        "run.sh",
        ".git/data.txt",
        "./report.md",
    ] {
        assert!(prepare(&c, key, p, "New").is_err(), "{p}");
    }
    let pending = prepare(&c, key, "report.md", "Report").unwrap();
    assert!(pending.get("content").is_none());
    let report = json!({"action":"create","path":"report.md","text":"Report"});
    assert!(apply(json!({"action":"mkdir","path":"../elsewhere"})).is_err());
    apply(json!({"action":"mkdir","path":"sources"})).unwrap();
    let first =
        apply(json!({"action":"create","path":"sources/index.csv","text":"One,Two"})).unwrap();
    assert!(edit(report.clone(), Some(&pending)).is_err());
    assert!(apply(json!({"action":"patch","path":"sources/index.csv","find":"One","replace":"Three","version":first["version"]})).is_err());
    let staged = apply(report).unwrap();
    assert!(!repo.path().join("report.md").exists());
    let stage = json!({"action":"stage","workspaceId":key});
    assert_eq!(
        release(stage.clone()).unwrap()["reportSha256"],
        digest("Report")
    );
    let patch = json!({"action":"patch","path":"report.md","version":staged["version"],"find":"Report","replace":"Updated"});
    apply(patch.clone()).unwrap();
    assert!(apply(patch).is_err());
    let commit = json!({"action":"commit","workspaceId":key,"message":"Update"});
    assert!(release(commit.clone()).is_err());
    assert_eq!(release(stage).unwrap()["reportSha256"], digest("Updated"));
    assert!(apply(json!({"action":"create","path":"app.txt","text":"<html>Test</html>"})).is_err());
    let diff = release(json!({"action":"diff","workspaceId":key})).unwrap();
    assert!(diff["diff"].as_str().unwrap().contains("One,Two"));
    assert_eq!(release(commit).unwrap()["status"], "validated-draft");
    assert!(prepare(&c, key, "extra.txt", "No").is_err());
    assert!(!repo.path().join("sources").exists());
    assert!(
        git(repo.path(), &["status", "--porcelain"])
            .unwrap()
            .is_empty()
    );
    fs::remove_dir_all(directory()).unwrap();
}
