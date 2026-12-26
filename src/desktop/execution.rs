use crate::store::*;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Execution {
    pub files: String,
    pub commands: Vec<Command>,
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Command {
    pub id: String,
    pub executable: String,
    pub args: Vec<String>,
    pub timeout: u64,
    pub outputs: Vec<String>,
}
impl Execution {
    pub fn validate(&self, files: &Connection) -> Result<()> {
        if !files.folder_connection() || self.files != files.id || self.files.is_empty() {
            return Err("Select a Project Files connection.".into());
        }
        if !(1..=20).contains(&self.commands.len()) {
            return Err("Add one to twenty named commands.".into());
        }
        for (i, cmd) in self.commands.iter().enumerate() {
            if !(1..=60).contains(&cmd.id.len())
                || !cmd
                    .id
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
                || self.commands[..i].iter().any(|p| p.id == cmd.id)
            {
                return Err(
                    "Use a unique command ID with letters, numbers, underscores or hyphens.".into(),
                );
            }
            if !(1..=1800).contains(&cmd.timeout) {
                return Err("Set a timeout of 1 to 1800 seconds.".into());
            }
            if !Path::new(&cmd.executable).is_absolute()
                || cmd.executable.chars().any(char::is_control)
                || cmd.args.len() > 64
                || cmd.args.iter().any(|a| a.contains(['\r', '\n', '\0']))
            {
                return Err("Use an absolute executable path and up to 64 arguments.".into());
            }
            cmd.apply(files).path_config()?;
        }
        Ok(())
    }
}
impl Command {
    pub fn apply(&self, c: &Connection) -> Connection {
        let mut grant = c.clone();
        grant.check = std::iter::once(self.executable.clone())
            .chain(self.args.iter().cloned())
            .collect();
        grant.check_outputs = self.outputs.clone();
        grant
    }
}
impl Connection {
    pub fn check_parent<'a>(
        &self,
        all: &'a [Connection],
        grants: &[String],
    ) -> Option<&'a Connection> {
        let exec = self.execution.as_ref()?;
        if !grants.contains(&self.id) || !grants.contains(&exec.files) {
            return None;
        }
        all.iter()
            .find(|p| p.id == exec.files && exec.validate(p).is_ok())
    }
}
// The original file grant identifies an existing release draft. A named
// command restricts its outputs further and never changes the draft grant.
#[derive(Clone)]
pub struct Target {
    pub files: Connection,
    pub program: Connection,
    pub seconds: u64,
    pub binding: String,
}
impl Target {
    pub fn resolve(
        connection: &Connection,
        scope: &Scope,
        all: &[Connection],
        owner: &str,
        action: &Value,
    ) -> Result<Self> {
        if owner.is_empty() || !scope.connections.contains(&connection.id) {
            return Err("Connection not granted.".into());
        }
        // Resolve before dispatch so background checks use the same bound.
        // Legacy commands can have a longer limit until a tool limit is saved.
        let maximum = scope
            .grants
            .tool_limits
            .get("project_checks")
            .map_or(1800, |s| (*s).clamp(1, 300));
        let Some(exec) = &connection.execution else {
            let files = crate::repository::for_check(connection, all, scope)?;
            let binding = crate::check_jobs::binding(owner, connection)?;
            let binding = if files.id != connection.id {
                crate::engine::version(
                    &serde_json::to_string(&(binding, &files))
                        .map_err(|_| "Invalid draft settings.")?,
                )
            } else {
                binding
            };
            return Ok(Self {
                files,
                program: connection.clone(),
                seconds: 120.min(maximum),
                binding,
            });
        };
        let files = connection
            .check_parent(all, &scope.connections)
            .ok_or("Grant the matching Project Files connection and check its output paths.")?;
        let draft = crate::repository::for_check(files, all, scope)?;
        let key = if draft.id == files.id {
            serde_json::to_string(&(owner, files, connection))
        } else {
            serde_json::to_string(&(owner, files, connection, &draft))
        };
        let binding = crate::engine::version(&key.map_err(|_| "Invalid connection.")?);
        let mut target = Self {
            files: draft,
            program: files.clone(),
            seconds: 120,
            binding,
        };
        if action.get("action").is_none() || action["action"] == "run" {
            let command = exec
                .commands
                .iter()
                .find(|c| action["commandId"] == c.id)
                .ok_or("Select a saved command ID.")?;
            target.program = command.apply(files);
            target.seconds = command.timeout.min(maximum);
        }
        Ok(target)
    }
}

impl crate::Desktop {
    pub fn cmd_count(&self) -> usize {
        self.get("cmd_count").parse::<usize>().unwrap_or(1).min(20)
    }
    pub fn edit_commands(&mut self, action: &str) {
        let n = self.cmd_count();
        if action == "add" && n < 20 {
            self.put(&format!("cmd_timeout{n}"), "300");
            self.put("cmd_count", (n + 1).to_string());
        } else if let Ok(i) = action.parse::<usize>()
            && i < n
        {
            for key in ["id", "exe", "args", "timeout", "outputs"] {
                for j in i..n {
                    let value = self
                        .form
                        .remove(&format!("cmd_{key}{}", j + 1))
                        .unwrap_or_default();
                    self.put(&format!("cmd_{key}{j}"), value);
                }
            }
            self.put("cmd_count", (n - 1).to_string());
            self.focus_field("name");
        }
    }
    pub fn load_execution(&mut self, exec: Execution) {
        self.put("exec_files", exec.files);
        self.put("cmd_count", exec.commands.len().to_string());
        for (i, c) in exec.commands.into_iter().enumerate() {
            self.put(&format!("cmd_id{i}"), c.id);
            self.put(&format!("cmd_exe{i}"), c.executable);
            self.put(&format!("cmd_args{i}"), c.args.join("\n"));
            self.put(&format!("cmd_timeout{i}"), c.timeout.to_string());
            self.put(&format!("cmd_outputs{i}"), c.outputs.join("\n"));
        }
    }
    pub fn read_execution(&self, key: &str) -> Result<Execution> {
        let files = self
            .data
            .connections
            .iter()
            .find(|f| f.id != key && f.id == self.get("exec_files") && f.folder_connection())
            .ok_or("Select a Project Files connection.")?;
        let mut commands = vec![];
        for i in 0..self.cmd_count() {
            let value = |field: &str| self.get(&format!("cmd_{field}{i}"));
            commands.push(Command {
                id: value("id").into(),
                executable: value("exe").trim().into(),
                args: value("args")
                    .lines()
                    .filter(|a| !a.is_empty())
                    .map(str::to_string)
                    .collect(),
                timeout: value("timeout")
                    .trim()
                    .parse()
                    .map_err(|_| "Set a timeout in seconds.")?,
                outputs: crate::paths::parse(value("outputs"), false)?,
            });
        }
        let exec = Execution {
            files: files.id.clone(),
            commands,
        };
        exec.validate(files)?;
        Ok(exec)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    const PRINT: &str = if cfg!(windows) {
        r"C:\Tools\printf.exe"
    } else {
        "/usr/bin/printf"
    };
    fn sample() -> (Scope, Vec<Connection>) {
        let command = Command {
            id: "verify".into(),
            executable: PRINT.into(),
            args: vec!["private argument".into()],
            timeout: 3,
            outputs: vec![],
        };
        let files = Connection {
            id: "files".into(),
            folder: "/sample".into(),
            writable: true,
            write_paths: vec!["out".into()],
            immutable: vec!["out/locked".into()],
            ..Default::default()
        };
        let child = Connection {
            id: "checks".into(),
            execution: Some(Execution {
                files: files.id.clone(),
                commands: vec![command],
            }),
            ..Default::default()
        };
        (
            Scope {
                connections: vec![files.id.clone(), child.id.clone()],
                tools: vec!["project_checks".into()],
                ..Default::default()
            },
            vec![files, child],
        )
    }
    #[test]
    fn grants_and_request_use_only_named_commands() {
        let (mut scope, connections) = sample();
        let s = Store {
            connections,
            ..Default::default()
        };
        s.grant(&Chat::default(), &mut scope).unwrap();
        let prompt = scope.instructions.join(" ");
        assert!(
            prompt.contains("verify")
                && !prompt.contains("private argument")
                && !prompt.contains(PRINT)
        );
        assert!(!s.connections[1].folder_connection());
        let action = json!({"tool":"project_checks","connection":"checks","commandId":"verify"});
        let target =
            Target::resolve(&s.connections[1], &scope, &s.connections, "test", &action).unwrap();
        assert_eq!(target.seconds, 3);
        for (seconds, expected) in [(2, 2), (4, 3)] {
            scope
                .grants
                .tool_limits
                .insert("project_checks".into(), seconds);
            let other = Target::resolve(&s.connections[1], &scope, &s.connections, "test", &action)
                .unwrap();
            assert_eq!(other.seconds, expected);
        }
        assert!(target.files.check.is_empty());
        assert_eq!(target.program.check, [PRINT, "private argument"]);
        scope.connections.remove(0);
        assert!(crate::engine::tool(&scope, &s.connections, &action, "test").is_err());
        scope.instructions.clear();
        s.grant(&Chat::default(), &mut scope).unwrap();
        assert!(!scope.instructions.join(" ").contains("verify"));
    }
    #[test]
    fn outputs_and_commands_cannot_widen_parent_access() {
        let (_, all) = sample();
        let original = all[1].execution.clone().unwrap();
        let mut e = original.clone();
        e.commands.push(e.commands[0].clone());
        assert!(e.validate(&all[0]).is_err());
        e.commands[1].id = "check2".into();
        e.commands[1].outputs = vec!["out/cache".into()];
        e.validate(&all[0]).unwrap();
        for path in [
            "out",
            "out/locked/result",
            "out/../sibling",
            "elsewhere",
            ".git",
        ] {
            e.commands[1].outputs = vec![path.into()];
            assert!(e.validate(&all[0]).is_err());
        }
        for t in [0, 1801] {
            let mut e = original.clone();
            e.commands[0].timeout = t;
            assert!(e.validate(&all[0]).is_err());
        }
        let legacy = serde_json::to_string(&all[0]).unwrap();
        assert!(!legacy.contains("execution"));
        assert_eq!(
            serde_json::to_string(&serde_json::from_str::<Connection>(&legacy).unwrap()).unwrap(),
            legacy
        );
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn run_by_id_and_recheck_access_on_status() {
        let (scope, mut all) = sample();
        let root = std::env::temp_dir().join(id());
        std::fs::create_dir(&root).unwrap();
        all[0].folder = root.to_string_lossy().into_owned();
        let run = |all: &[Connection], a: Value| {
            crate::engine::tool(&scope, all, &a, "task").map(|r| r.0)
        };
        let mut action =
            json!({"tool":"project_checks","connection":"checks","commandId":"invalid"});
        assert!(run(&all, action.clone()).is_err());
        action["commandId"] = json!("verify");
        action["args"] = json!(["override"]);
        assert!(run(&all, action.clone()).is_err());
        action.as_object_mut().unwrap().remove("args");
        let result = run(&all, action.clone()).unwrap();
        assert_eq!(result["check"]["output"], "private argument");
        let status = json!({"tool":"project_checks","connection":"checks","action":"status","jobId":result["jobId"]});
        assert_eq!(run(&all, status.clone()).unwrap()["passed"], true);
        all[1].execution.as_mut().unwrap().commands[0].timeout = 5;
        assert!(run(&all, status.clone()).is_err());
        all[1].execution.as_mut().unwrap().commands[0].timeout = 3;
        all[0].readable = vec!["out".into()];
        assert!(run(&all, status).is_err());
        all[0].releases = true;
        assert!(run(&all, action).is_err());
        std::fs::remove_dir(root).unwrap();
    }
}
