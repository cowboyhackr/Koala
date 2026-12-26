// Project checks use the saved executable, a private scratch directory and a
// restricted child process. There is no unrestricted retry on launch failure.
use crate::store::*;
use serde_json::Value;
use std::path::Path;

#[cfg(not(target_os = "macos"))]
pub fn run_timed(_: &Connection, _: &Path, _: u64, _: impl FnMut() -> Result<()>) -> Result<Value> {
    Err("Restricted project checks require macOS.".into())
}

#[cfg(target_os = "macos")]
pub use mac::run_timed;
pub fn run(c: &Connection, root: &Path, checkpoint: impl FnMut() -> Result<()>) -> Result<Value> {
    run_timed(c, root, 120, checkpoint)
}
#[cfg(target_os = "macos")]
mod mac {
    use super::*;
    use serde_json::json;
    use std::{
        fs,
        io::Read,
        os::unix::{fs::DirBuilderExt, process::CommandExt},
        path::PathBuf,
        process::{Command, Stdio},
        thread,
        time::{Duration, Instant},
    };
    struct Scratch(PathBuf);
    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn quoted(p: &Path) -> Result<String> {
        let value = p
            .to_str()
            .filter(|s| !s.chars().any(char::is_control))
            .ok_or("Invalid check path.")?;
        serde_json::to_string(value).map_err(|e| e.to_string())
    }
    fn profile(c: &Connection, root: &Path, temp: &Path, exe: &Path) -> Result<String> {
        let mut reads = String::new();
        let mut writes = String::new();
        let mut grant = c.clone();
        grant.folder = root.to_str().ok_or("Use a UTF-8 path.")?.into();
        grant.path_config()?;
        if grant.readable.is_empty() {
            grant.readable.push(".".into());
        }
        for p in &grant.readable {
            let path = grant.checked(p, false)?;
            reads += &format!(" (subpath {})", quoted(&path)?);
        }
        for p in &grant.check_outputs {
            grant.writing(p, false)?;
            // A new output needs an existing, approved parent. Never follow links.
            let path = if root.join(p).exists() {
                grant.checked(p, false)?
            } else {
                grant.new_file(p)?
            };
            writes += &format!(" (subpath {})", quoted(&path)?);
        }
        let scratch = quoted(temp)?;
        let program = quoted(exe)?;
        let git = quoted(&root.join(".git"))?;
        Ok(format!(
            r#"(version 1)
(deny default)
(allow process* sysctl-read mach-lookup file-read-metadata)
(allow file-read-data (literal "/"))
(allow file-read* file-map-executable
 (subpath "/System") (subpath "/usr") (subpath "/bin") (subpath "/sbin")
 (subpath "/Library/Apple") (subpath "/Library/Frameworks") (subpath "/Library/Developer")
 (subpath "/Applications/Xcode.app/Contents/Developer") (subpath "/private/var/db/timezone")
 (subpath "/opt/homebrew") (literal "/dev/null") (literal "/dev/random") (literal "/dev/urandom")
 (subpath {scratch}) (literal {program}) {reads})
(allow file-write* (literal "/dev/null") (subpath {scratch}) {writes})
(deny file-write* (subpath {git}))
(deny network*)
"#
        ))
    }
    fn drain(pipe: impl Read + Send + 'static) -> thread::JoinHandle<std::io::Result<Vec<u8>>> {
        thread::spawn(move || {
            let mut bytes = vec![];
            pipe.take(65537).read_to_end(&mut bytes)?;
            Ok(bytes)
        })
    }

    pub fn run_timed(
        c: &Connection,
        root: &Path,
        seconds: u64,
        mut checkpoint: impl FnMut() -> Result<()>,
    ) -> Result<Value> {
        checkpoint()?;
        let (exe, args) = c.check.split_first().ok_or("No check configured.")?;
        if !Path::new(exe).is_absolute() || !root.is_absolute() || root.is_symlink() {
            return Err("Choose an absolute check path.".into());
        }
        let program = fs::canonicalize(exe).map_err(|_| "Check executable unavailable.")?;
        let root = root.canonicalize().map_err(|_| "Project unavailable.")?;
        let directory = std::env::temp_dir()
            .canonicalize()
            .map_err(|_| "Temporary folder unavailable.")?
            .join(id());
        fs::DirBuilder::new()
            .mode(0o700)
            .create(&directory)
            .map_err(|e| e.to_string())?;
        let scratch = Scratch(directory);
        let rules = profile(c, &root, &scratch.0, &program)?;
        checkpoint()?;
        let mut child = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &rules])
            .arg(program)
            .args(args)
            .current_dir(&root)
            .env_clear()
            .env(
                "PATH",
                "/usr/bin:/bin:/usr/sbin:/sbin:/opt/homebrew/bin:/usr/local/bin",
            )
            .env("HOME", &scratch.0)
            .env("TMPDIR", &scratch.0)
            .env("LANG", "en_US.UTF-8")
            .process_group(0)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|_| "Cannot launch restricted Project Checks.")?;
        let pid = child.id();
        let stdout = drain(child.stdout.take().unwrap());
        let stderr = drain(child.stderr.take().unwrap());
        let start = Instant::now();
        let result = (|| {
            loop {
                if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
                    break Ok(status);
                }
                checkpoint()?;
                if start.elapsed() >= Duration::from_secs(seconds) {
                    break Err("Project check timed out.".to_string());
                }
                thread::sleep(Duration::from_millis(25));
            }
        })();
        stop_group(pid);
        let _ = child.wait();
        let status = result?;
        checkpoint()?;
        let limit = Instant::now() + Duration::from_secs(2);
        while !stdout.is_finished() || !stderr.is_finished() {
            if Instant::now() >= limit {
                return Err("Project check output did not close.".into());
            }
            thread::sleep(Duration::from_millis(10));
        }
        let collect = |reader: thread::JoinHandle<std::io::Result<Vec<u8>>>| -> Result<String> {
            let bytes = reader
                .join()
                .map_err(|_| "Check output unavailable.")?
                .map_err(|e| e.to_string())?;
            if bytes.len() > 65536 {
                return Err("Check output exceeds 64 KiB.".into());
            }
            Ok(String::from_utf8_lossy(&bytes).into_owned())
        };
        Ok(
            json!({"status":status.code(),"output":collect(stdout)?,"error":collect(stderr)?,"restricted":true,"durationMs":start.elapsed().as_millis()}),
        )
    }
}

#[cfg(all(test, target_os = "macos"))]
#[test]
fn fixed_checks_read_only_granted_files_and_write_only_to_outputs() {
    use std::fs;
    let project = std::env::temp_dir().join(id());
    fs::create_dir_all(project.join("src")).unwrap();
    fs::create_dir(project.join("out")).unwrap();
    fs::write(project.join("src/input"), "sample").unwrap();
    fs::write(project.join("other"), "unrelated").unwrap();
    let mut c = Connection {
        folder: project.display().to_string(),
        writable: true,
        readable: vec!["src".into(), "out".into()],
        write_paths: vec!["out".into()],
        check_outputs: vec!["out".into()],
        check: vec![
            "/bin/sh".into(),
            "-c".into(),
            r#"set -e
/bin/cat src/input > out/report
if /bin/cat other; then exit 21; fi
if /usr/bin/touch src/modified; then exit 22; fi
printf ok > "$TMPDIR/allowed"
printf done"#
                .into(),
        ],
        ..Default::default()
    };
    let result = run(&c, &project, || Ok(())).unwrap();
    assert_eq!(result["status"], 0, "{result}");
    assert_eq!(result["output"], "done");
    assert!(!project.join("src/modified").exists());
    assert_eq!(
        fs::read_to_string(project.join("out/report")).unwrap(),
        "sample"
    );
    c.immutable = vec!["out/doc".into()];
    assert!(run(&c, &project, || Ok(())).is_err());
    c.immutable.clear();
    c.check_outputs = vec!["src".into()];
    assert!(run(&c, &project, || Ok(())).is_err());
    c.check_outputs.clear();
    c.check = vec!["/bin/sleep".into(), "5".into()];
    let mut calls = 0;
    let stopped = run(&c, &project, || {
        calls += 1;
        if calls >= 3 {
            Err("Stopped".into())
        } else {
            Ok(())
        }
    });
    assert_eq!(stopped.unwrap_err(), "Stopped");
    fs::remove_dir_all(project).unwrap();
}

#[cfg(unix)]
pub(crate) fn stop_group(pid: u32) {
    unsafe extern "C" {
        fn kill(pid: i32, signal: i32) -> i32;
    }
    // The child starts a fresh process group with its own PID. Never target our group.
    if let Ok(group) = i32::try_from(pid)
        && group > 1
    {
        unsafe {
            kill(-group, 9);
        }
    }
}
