use crate::{
    capabilities::Definition,
    store::{Profile, Result, Store, id},
    tool_settings::Identity,
};
use std::{
    fs,
    path::{Path, PathBuf},
};

pub const BLANK: &str = "Blank script";
pub const MARKDOWN: &str = "Website to Markdown";
pub fn download_inputs(text: &str) -> std::collections::HashSet<String> {
    static URL: std::sync::LazyLock<regex::Regex> =
        std::sync::LazyLock::new(|| regex::Regex::new(r#"(?i)https?://[^\s<>"\x60]+"#).unwrap());
    URL.find_iter(text)
        .map(|m| m.as_str().trim_end_matches(['.', ',', ';', ')', ']']))
        .filter(|u| u.len() <= 8000)
        .map(str::to_owned)
        .collect()
}
pub fn check_download(scope: &crate::store::Scope, def: &Definition, input: &str) -> Result<()> {
    if def.template != MARKDOWN
        || !scope
            .tools
            .iter()
            .any(|k| matches!(k.as_str(), "search" | "search_engine"))
    {
        return Ok(());
    }
    if !scope.grants.downloads.borrow().contains(input) {
        return Err("Choose a page returned by search or a URL supplied in this request.".into());
    }
    Ok(())
}
const STARTER: &str =
    "def main():\n    print(\"Hello world\")\n\n\nif __name__ == \"__main__\":\n    main()\n";

#[cfg(windows)]
pub(crate) fn interpreter() -> Result<PathBuf> {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .filter(|dir| dir.is_absolute())
        .map(|dir| dir.join("python.exe"))
        .find(|file| file.is_file())
        .ok_or_else(|| "Add Python 3 to PATH to create a script.".into())
}

#[cfg(unix)]
pub(crate) fn interpreter() -> Result<PathBuf> {
    [
        "/opt/homebrew/bin/python3",
        "/usr/local/bin/python3",
        "/usr/bin/python3",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|p| p.is_file())
    .ok_or_else(|| "Install Python 3 to create a script.".into())
}

fn create_file(folder: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf> {
    let stem = name
        .strip_suffix(".py")
        .unwrap_or(name)
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .take(48)
        .collect::<String>();
    let stem = stem.trim_matches('_');
    let stem = if stem.is_empty() { "tool" } else { stem };
    let mut path = folder.join(format!("{stem}.py"));
    if path.symlink_metadata().is_ok() {
        path = folder.join(format!("{stem}-{}.py", id()));
    }
    crate::store::create_private(&path, bytes)?;
    Ok(path)
}

impl Profile {
    pub fn create_script(
        &self,
        data: &mut Store,
        key: &str,
        name: &str,
        template: &str,
        output: &str,
    ) -> Result<PathBuf> {
        if key.is_empty() || data.ext.catalog.iter().any(|d| d.id == key) {
            return Err("This tool changed. Open it again.".into());
        }
        let (source,description)=match template{
            BLANK=>(STARTER,format!("Run the {name} Python script.")),
            MARKDOWN=>(include_str!("../../platform/website_to_markdown.py"),"Save visible text from one public website as Markdown. Supply a full HTTP or HTTPS URL as text. Report the saved file path.".to_owned()),
            _=>return Err("Choose a script template.".into()),
        };
        let identity = Identity::read(name, "", &description, "")?;
        let command = interpreter()?;
        let root = self.dir.join("scripts");
        match fs::create_dir(&root) {
            Ok(()) => {}
            Err(e)
                if e.kind() == std::io::ErrorKind::AlreadyExists
                    && root.symlink_metadata().is_ok_and(|m| m.is_dir()) => {}
            Err(e) => return Err(e.to_string()),
        }
        let markdown = template == MARKDOWN;
        let directory = if !markdown {
            root.clone()
        } else if !output.trim().is_empty() {
            PathBuf::from(output.trim())
        } else {
            let downloads = if cfg!(any(test, feature = "snapshots")) {
                self.dir.clone()
            } else {
                PathBuf::from(std::env::var_os("HOME").ok_or("Choose an output folder.")?)
                    .join("Downloads")
            }
            .join("Koala Scrapes");
            fs::create_dir_all(&downloads).map_err(|e| e.to_string())?;
            downloads
        };
        if !directory.is_absolute() || !directory.is_dir() {
            return Err("Choose an existing output folder.".into());
        }
        let path = create_file(&root, &identity.name, source.as_bytes())?;
        let tool = Definition {
            template: template.into(),
            id: key.into(),
            name: identity.name,
            description: identity.description,
            command: command.to_string_lossy().into_owned(),
            arguments: vec!["-I".into(), path.to_string_lossy().into_owned()],
            directory: directory.to_string_lossy().into_owned(),
            seconds: if markdown { 60 } else { 30 },
            input_type: if markdown { "text" } else { "none" }.into(),
            enabled: true,
            ..Default::default()
        };
        let persist = || {
            tool.validate_launch()?;
            let mut next = data.clone();
            next.ext.catalog.push(tool);
            if markdown {
                next.refresh_web_group();
            }
            self.save(&next)?;
            *data = next;
            Ok(())
        };
        if let Err(e) = persist() {
            let _ = fs::remove_file(&path);
            return Err(e);
        }
        Ok(path)
    }
}

pub fn open_editor(path: &Path) -> Result<()> {
    if cfg!(any(test, feature = "snapshots")) {
        return Ok(());
    }
    #[cfg(target_os = "macos")]
    let mut command = {
        let mut open = std::process::Command::new("/usr/bin/open");
        open.args(["-a", "Visual Studio Code"]);
        open
    };
    #[cfg(target_os = "linux")]
    let mut command = std::process::Command::new("code");
    #[cfg(windows)]
    let mut command = {
        let exe = ["LOCALAPPDATA", "ProgramFiles"]
            .into_iter()
            .filter_map(std::env::var_os)
            .map(PathBuf::from)
            .flat_map(|base| [base.join("Programs"), base])
            .map(|p| p.join("Microsoft VS Code").join("Code.exe"))
            .find(|p| p.is_file())
            .ok_or("Install Visual Studio Code.")?;
        std::process::Command::new(exe)
    };
    command.arg(path);
    #[cfg(windows)]
    {
        command.spawn().map_err(|e| e.to_string())?;
        Ok(())
    }
    #[cfg(unix)]
    let status = command.status().map_err(|e| e.to_string())?;
    #[cfg(unix)]
    if status.success() {
        Ok(())
    } else {
        Err("Could not open Visual Studio Code.".into())
    }
}
impl Definition {
    pub fn working_directory(&self) -> PathBuf {
        // Keep the launch location of already enabled GPUI commands unchanged.
        if self.directory.is_empty() {
            std::env::temp_dir()
        } else {
            PathBuf::from(&self.directory)
        }
    }
    pub fn script_paths(&self) -> Vec<PathBuf> {
        self.files_in(&self.working_directory())
    }
    fn files_in(&self, working_directory: &Path) -> Vec<PathBuf> {
        use std::io::Read;
        let mut paths = Vec::new();
        if !self.python.is_empty() || self.archived {
            return paths;
        }
        let script = PathBuf::from(&self.command);
        let valid = |p: &Path| {
            p.is_absolute()
                && p.symlink_metadata().is_ok_and(|m| m.is_file())
                && p.canonicalize().ok().as_deref() == Some(p)
        };
        if valid(&script) {
            let ext = script
                .extension()
                .and_then(|s| s.to_str())
                .unwrap_or_default()
                .to_ascii_lowercase();
            let mut prefix = [0; 2];
            if matches!(
                ext.as_str(),
                "py" | "pyw"
                    | "js"
                    | "ts"
                    | "cjs"
                    | "mjs"
                    | "sh"
                    | "bash"
                    | "zsh"
                    | "ps1"
                    | "cmd"
                    | "bat"
                    | "rb"
                    | "pl"
            ) || (fs::File::open(&script)
                .and_then(|mut f| f.read_exact(&mut prefix))
                .is_ok()
                && &prefix == b"#!")
            {
                paths.push(script);
            }
        }
        let mut args = self.arguments.iter();
        while let Some(arg) = args.next() {
            if matches!(arg.as_str(), "-c" | "-e" | "--eval" | "--command") {
                args.next();
                continue;
            }
            if arg.is_empty() || arg.starts_with('-') {
                continue;
            }
            let path = working_directory.join(arg);
            if !paths.contains(&path) && valid(&path) {
                paths.push(path);
            }
        }
        paths
    }
}
impl Definition {
    pub fn output_folder(&self) -> Result<PathBuf> {
        let folder = Path::new(&self.directory);
        if self.template != MARKDOWN
            || self.archived
            || !folder.is_absolute()
            || !folder.symlink_metadata().is_ok_and(|m| m.is_dir())
        {
            return Err("Choose an existing output folder.".into());
        }
        folder.canonicalize().map_err(|e| e.to_string())
    }
    pub fn markdown_result(&self, event: &serde_json::Value) -> Result<PathBuf> {
        let result = &event["result"];
        if event["action"]["tool"] != self.id
            || self.template != MARKDOWN
            || !event["error"].is_null()
            || result["status"] != 0
            || result["template"] != MARKDOWN
            || result["revision"] != self.revision()
        {
            return Err("Choose a successful result from this tool version.".into());
        }
        self.verified_markdown(result)
    }
    pub fn verified_markdown(&self, result: &serde_json::Value) -> Result<PathBuf> {
        if result["status"] != 0 || self.template != MARKDOWN {
            return Err("No successful Markdown output.".into());
        }
        let output: serde_json::Value =
            serde_json::from_str(result["output"].as_str().unwrap_or_default())
                .map_err(|_| "Invalid result.")?;
        let file = Path::new(output["file"].as_str().ok_or("No saved Markdown file.")?);
        let folder = self.output_folder()?;
        if !file.is_absolute()
            || file.extension().is_none_or(|ext| ext != "md")
            || file.parent() != Some(folder.as_path())
            || !file
                .symlink_metadata()
                .is_ok_and(|m| m.is_file() && m.len() > 0)
        {
            return Err("The Markdown file is empty, missing or outside the output folder.".into());
        }
        if !file
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(markdown_name)
            || file.canonicalize().ok().as_deref() != Some(file)
        {
            return Err("Invalid Markdown filename.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            if file.symlink_metadata().map_err(|e| e.to_string())?.nlink() != 1 {
                return Err("Choose an unlinked Markdown file.".into());
            }
        }
        Ok(file.into())
    }
}
// A file reference from a script is untrusted. Check both the live tool
// revision and the opened file, then publish a new private file in this
// chat. Never follow an existing destination, even when the name collides.
pub fn markdown_name(name: &str) -> bool {
    name.len() <= 250
        && !name.starts_with('.')
        && name.ends_with(".md")
        && !name.contains(['/', '\\', ':'])
        && !name.chars().any(char::is_control)
}
impl Profile {
    pub fn copy_markdown(
        &self,
        chat: &str,
        tool: &Definition,
        event: &mut serde_json::Value,
    ) -> Result<PathBuf> {
        use std::io::Read;
        let source = tool.markdown_result(event)?;
        let name = source
            .file_name()
            .and_then(|s| s.to_str())
            .filter(|s| markdown_name(s))
            .ok_or("Invalid Markdown filename.")?;
        let input = fs::File::open(&source).map_err(|e| e.to_string())?;
        let info = input.metadata().map_err(|e| e.to_string())?;
        if !info.is_file() || source.canonicalize().ok().as_ref() != Some(&source) {
            return Err("The Markdown output moved.".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let disk = source.symlink_metadata().map_err(|e| e.to_string())?;
            if info.nlink() != 1 || (info.dev(), info.ino()) != (disk.dev(), disk.ino()) {
                return Err("Choose an unlinked Markdown file.".into());
            }
        }
        const MAX: u64 = 16 * 1024 * 1024;
        let mut data = String::new();
        input
            .take(MAX + 1)
            .read_to_string(&mut data)
            .map_err(|e| e.to_string())?;
        if data.is_empty() || data.contains('\0') || data.len() as u64 > MAX {
            return Err("Expected a Markdown file up to 16 MiB.".into());
        }
        let root = self.code_folder(chat)?;
        let mut target = root.join(name);
        if source != target {
            if target.symlink_metadata().is_ok() {
                target = root.join(if name.len() <= 210 {
                    format!("{}-{name}", id())
                } else {
                    format!("{}.md", id())
                });
            }
            crate::store::create_private(&target, data.as_bytes())?;
        }
        event["result"]["chatFile"] =
            serde_json::json!(target.file_name().and_then(|s| s.to_str()));
        Ok(target)
    }
    pub fn recognize_templates(&self, data: &mut Store) {
        let root = self.dir.join("scripts");
        let source = include_bytes!("../../platform/website_to_markdown.py");
        for tool in &mut data.ext.catalog {
            if tool.template.is_empty()
                && tool.arguments.len() == 2
                && tool.arguments[0] == "-I"
                && tool.input_type == "text"
            {
                let path = Path::new(&tool.arguments[1]);
                if path.parent() == Some(root.as_path())
                    && path
                        .symlink_metadata()
                        .is_ok_and(|m| m.is_file() && m.len() == source.len() as u64)
                    && path.canonicalize().ok().as_deref() == Some(path)
                    && fs::read(path).ok().as_deref() == Some(source)
                {
                    tool.template = MARKDOWN.into();
                }
            }
        }
    }
}

#[cfg(all(test, unix))]
#[test]
fn editor_paths_exclude_command_text_symlinks_and_unrelated_files() {
    use serde_json::json;
    let root = std::env::temp_dir().join(id());
    let (profile, _) = Profile::open(root.clone()).unwrap();
    let dir = profile.dir.join("examples");
    fs::create_dir(&dir).unwrap();
    let script = dir.join("test.py");
    fs::write(&script, "print(1)").unwrap();
    let result = dir.join("report.md");
    fs::write(&result, "# Test").unwrap();
    let escaped = profile.dir.join("outside.md");
    fs::write(&escaped, "# Other").unwrap();
    let link = dir.join("alias.md");
    std::os::unix::fs::symlink(&escaped, &link).unwrap();
    let mut tool = Definition {
        id: "saved".into(),
        template: MARKDOWN.into(),
        command: "/usr/bin/python3".into(),
        directory: dir.to_string_lossy().into(),
        arguments: vec![
            "test.py".into(),
            "-c".into(),
            "report.md".into(),
            "alias.md".into(),
            "test.py".into(),
        ],
        ..Default::default()
    };
    assert_eq!(tool.script_paths(), vec![script.clone()]);
    let mut other = tool.clone();
    other.directory.clear();
    assert_eq!(other.working_directory(), std::env::temp_dir());
    assert_eq!(other.files_in(&dir), vec![script]);
    let rev = tool.revision();
    let event = |p: &Path| json!({"action":{"tool":"saved"},"result":{"status":0,"revision":rev,"template":MARKDOWN,"output":json!({"file":p}).to_string()}});
    assert_eq!(tool.markdown_result(&event(&result)).unwrap(), result);
    for path in [&link, &escaped, &dir.join("test.py")] {
        assert!(tool.markdown_result(&event(path)).is_err());
    }
    let mut scope = crate::store::Scope {
        tools: vec![tool.id.clone()],
        ..Default::default()
    };
    let mut fixture = tool.clone();
    fixture.enabled = true;
    fixture.seconds = 5;
    fixture.input_type = "text".into();
    fixture.arguments = vec![
        "-I".into(),
        "-c".into(),
        "import json,sys; print(json.dumps({'file':json.load(sys.stdin)}))".into(),
    ];
    scope.grants.commands.push(fixture);
    let receipt = |path: &Path| {
        crate::services::extra(&scope, &[], &json!({"tool":tool.id,"input":path})).unwrap()
    };
    assert_eq!(receipt(&result)["savedFile"], json!(result));
    for path in [&link, &escaped, &dir.join("absent.md")] {
        let rejected = receipt(path);
        assert!(rejected.get("savedFile").is_none());
        assert!(crate::progress::failed(&rejected, None));
    }
    let mut record = event(&result);
    let copy = profile.copy_markdown("chat", &tool, &mut record).unwrap();
    assert_eq!(copy, profile.code_folder("chat").unwrap().join("report.md"));
    assert_eq!(profile.program_file("chat", &record).unwrap(), copy);
    assert!(profile.program_file("other", &record).is_err());
    fs::write(&copy, "local edits").unwrap();
    let next = profile.copy_markdown("chat", &tool, &mut record).unwrap();
    assert_ne!(next, copy);
    assert_eq!(fs::read_to_string(&copy).unwrap(), "local edits");
    assert_eq!(fs::read_to_string(next).unwrap(), "# Test");
    for name in [
        "../outside.md",
        "/outside.md",
        ".backbone/chat.json",
        "malformed.rs",
    ] {
        record["result"]["chatFile"] = json!(name);
        assert!(profile.program_file("chat", &record).is_err());
    }
    assert!(
        profile
            .copy_markdown("chat", &tool, &mut event(&link))
            .is_err()
    );
    tool.name = "changed".into();
    assert!(
        profile
            .copy_markdown("chat", &tool, &mut event(&result))
            .is_err()
    );
    assert!(tool.markdown_result(&event(&result)).is_err());
    tool.name.clear();
    fs::write(&result, "").unwrap();
    assert!(tool.markdown_result(&event(&result)).is_err());
    drop(profile);
    fs::remove_dir_all(root).unwrap();
}
