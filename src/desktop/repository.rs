use crate::{execution::Command, store::*};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::path::Path;

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Required {
    pub execution: String,
    pub command: String,
}
impl Required {
    pub fn key(&self) -> String {
        format!("required/{}/{}", self.execution, self.command)
    }
}
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Repository {
    pub files: String,
    pub checks: Vec<Required>,
    pub passes: u8,
}
#[derive(Clone, Serialize)]
pub struct Step {
    files: String,
    execution: String,
    command: Command,
    passes: u8,
}
impl Connection {
    // Resolve by stable IDs on every use. The saved Repository connection
    // has no folder access of its own.
    pub fn release_grant(&self, all: &[Connection], granted: &[String]) -> Result<Connection> {
        if !granted.contains(&self.id) {
            return Err("Grant Repository Release access.".into());
        }
        let Some(repo) = &self.repository else {
            if self.releases && self.folder_connection() {
                return Ok(self.clone());
            }
            return Err("Select a Repository connection.".into());
        };
        if repo.checks.is_empty() || !(1..=5).contains(&repo.passes) {
            return Err("Select required checks and one to five successful passes.".into());
        }
        let parent = all
            .iter()
            .find(|p| {
                p.id == repo.files
                    && granted.contains(&p.id)
                    && p.folder_connection()
                    && !p.releases
            })
            .ok_or("Grant the linked Project Files connection.")?;
        let mut c = parent.clone();
        c.id = self.id.clone();
        c.name = self.name.clone();
        c.releases = true;
        c.draft_pages = self.draft_pages;
        c.draft_files = self.draft_files;
        c.report = self.report.clone();
        c.manifest = self.manifest.clone();
        c.shell = false;
        c.check.clear();
        c.check_outputs.clear();
        c.validation.clear();
        for (i, r) in repo.checks.iter().enumerate() {
            if repo.checks[..i].contains(r) {
                return Err("Select each command once.".into());
            }
            let exec = all
                .iter()
                .find(|e| e.id == r.execution && granted.contains(&e.id))
                .and_then(|e| e.execution.as_ref())
                .ok_or("Grant all required Execution connections.")?;
            exec.validate(parent)?;
            let cmd = exec
                .commands
                .iter()
                .find(|cmd| cmd.id == r.command)
                .ok_or("A required command is unavailable.")?;
            c.validation.push(Step {
                files: parent.id.clone(),
                execution: r.execution.clone(),
                command: cmd.clone(),
                passes: repo.passes,
            });
        }
        Ok(c)
    }
}
pub fn managed(all: &[Connection], id: &str) -> bool {
    all.iter()
        .any(|c| c.repository.as_ref().is_some_and(|r| r.files == id))
}
pub fn for_check(parent: &Connection, all: &[Connection], scope: &Scope) -> Result<Connection> {
    let mut repos = all
        .iter()
        .filter(|c| c.repository.as_ref().is_some_and(|r| r.files == parent.id));
    if let Some(repo) = repos.next() {
        if repos.next().is_some() {
            return Err("Select one Repository connection for this folder.".into());
        }
        return repo.release_grant(all, &scope.connections);
    }
    if scope.grants.managed.contains(&parent.id) {
        return Err("Grant the Repository connection for this folder.".into());
    }
    Ok(parent.clone())
}
pub fn validate_all(
    c: &Connection,
    root: &Path,
    mut checkpoint: impl FnMut() -> Result<()>,
) -> Result<Value> {
    if c.validation.is_empty() {
        return crate::checks::run(c, root, checkpoint);
    }
    let mut receipts = vec![];
    for step in &c.validation {
        let mut program = step.command.apply(c);
        program.validation.clear();
        for pass in 1..=step.passes {
            checkpoint()?;
            let result =
                crate::checks::run_timed(&program, root, step.command.timeout, &mut checkpoint)?;
            checkpoint()?;
            receipts.push(json!({"connection":step.execution,"commandId":step.command.id,"pass":pass,"status":result["status"]}));
            if result["status"] != 0 {
                return Ok(json!({"status":result["status"],"results":receipts,"failure":result}));
            }
        }
    }
    Ok(json!({"status":0,"results":receipts}))
}

impl crate::Desktop {
    pub fn required_options(&self) -> Vec<(Required, String)> {
        let mut options = vec![];
        for c in &self.data.connections {
            if let Some(exec) = &c.execution
                && exec.files == self.get("exec_files")
                && c.id != self.editing
            {
                for cmd in &exec.commands {
                    options.push((
                        Required {
                            execution: c.id.clone(),
                            command: cmd.id.clone(),
                        },
                        format!("{} · {}", c.name, cmd.id),
                    ));
                }
            }
        }
        options
    }
    pub fn read_repository(&self, key: &str, name: String) -> Result<Connection> {
        let files = self.get("exec_files").to_string();
        if files == key
            || self
                .data
                .configured_connections()
                .any(|c| c.id != key && c.repository.as_ref().is_some_and(|r| r.files == files))
        {
            return Err("Use one Repository connection per Project Files connection.".into());
        }
        let options = self.required_options();
        for (k, v) in &self.form {
            if k.starts_with("required/")
                && v == "true"
                && !options.iter().any(|(r, _)| r.key() == *k)
            {
                return Err(
                    "A required command is unavailable. Select the Project Files connection again."
                        .into(),
                );
            }
        }
        let checks = options
            .into_iter()
            .filter_map(|(r, _)| self.yes(&r.key()).then_some(r))
            .collect();
        let passes = self
            .get("passes")
            .parse()
            .map_err(|_| "Set one to five successful passes.")?;
        let c = Connection {
            id: key.into(),
            name,
            report: self.get("report").trim().to_owned(),
            manifest: self.get("manifest").trim().to_owned(),
            draft_pages: self.yes("draft_pages"),
            draft_files: self.yes("draft_files"),
            repository: Some(Repository {
                files,
                checks,
                passes,
            }),
            ..Default::default()
        };
        let mut ids: Vec<_> = self.data.connections.iter().map(|c| c.id.clone()).collect();
        ids.push(key.to_owned());
        let resolved = c.release_grant(&self.data.connections, &ids)?;
        crate::releases::validate(&resolved)?;
        for path in [&c.report, &c.manifest] {
            resolved.writing(&path.replace("{date}", "2000-01-01"), false)?;
        }
        Ok(c)
    }
}

#[cfg(all(test, feature = "snapshots", target_os = "macos"))]
mod tests {
    use super::*;
    use crate::{engine, execution::Execution, releases};
    use std::fs;
    #[test]
    fn validate_every_required_command_only_in_the_authorized_draft() {
        let root = std::env::temp_dir().join(id());
        fs::create_dir(&root).unwrap();
        fs::write(root.join("sample.html"), "test").unwrap();
        let (mut files, _) = releases::test_page(&root);
        files.releases = false;
        files.draft_pages = false;
        files.check.clear();
        let make = |id: &str| Command {
            id: id.into(),
            executable: "/usr/bin/true".to_string(),
            args: vec![],
            timeout: 5,
            outputs: vec![],
        };
        let checks = Connection {
            id: "exec".into(),
            execution: Some(Execution {
                files: files.id.clone(),
                commands: vec![make("verify"), make("build")],
            }),
            ..Default::default()
        };
        let repo = Connection {
            id: "repo".into(),
            report: "report.md".into(),
            manifest: "manifest.json".into(),
            repository: Some(Repository {
                files: files.id.clone(),
                checks: ["verify", "build"]
                    .into_iter()
                    .map(|name| Required {
                        execution: checks.id.clone(),
                        command: name.into(),
                    })
                    .collect(),
                passes: 2,
            }),
            ..Default::default()
        };
        assert!(!repo.folder_connection());
        let mut s = Store {
            connections: vec![files, checks, repo],
            ..Default::default()
        };
        let mut scope = Scope {
            connections: vec!["c".into(), "exec".into(), "repo".into()],
            tools: vec![
                "project_checks".into(),
                "project_files".into(),
                "local_preview".into(),
                "repository_release".into(),
                "code".into(),
            ],
            ..Default::default()
        };
        s.grant(&Chat::default(), &mut scope).unwrap();
        let action = json!({"tool":"repository_release","action":"start","connection":"repo","date":"2024-04-05"});
        let run = |s: &Store, scope: &Scope, a: &Value| {
            engine::tool(scope, &s.folders(scope), a, "example").map(|r| r.0)
        };
        let w = run(&s, &scope, &action).unwrap();
        let mut check = json!({"tool":"project_checks","action":"run","connection":"exec","commandId":"verify"});
        assert!(run(&s, &scope, &check).is_err());
        check["workspaceId"] = w["workspaceId"].clone();
        assert_eq!(run(&s, &scope, &check).unwrap()["scope"], "private draft");
        let read = json!({"tool":"project_files","connectionId":"c","action":"read","workspaceId":w["workspaceId"],"path":"report.md"});
        assert!(run(&s, &scope, &read).is_err());
        let list = json!({"tool":"project_files","connection":"c","workspaceId":w["workspaceId"],"action":"list","limit":1});
        assert_eq!(
            run(&s, &scope, &list).unwrap()["entries"],
            json!([["sample.html", false]])
        );
        assert!(engine::tool(&scope, &s.folders(&scope), &list, "another").is_err());
        let preview = json!({"tool":"local_preview","connection":"c","workspaceId":w["workspaceId"],"path":"sample.html"});
        let receipt = run(&s, &scope, &preview).unwrap();
        let reopen = json!({"tool":"local_preview","artifactId":receipt["artifactId"]});
        assert_eq!(
            run(&s, &scope, &reopen).unwrap()["workspaceId"],
            w["workspaceId"]
        );
        let write = json!({"tool":"code","connection":"c","path":"example.txt","content":"example","create":true});
        for i in 0..3 {
            let mut denied = Scope {
                tools: scope.tools.clone(),
                connections: scope.connections.clone(),
                ..Default::default()
            };
            denied.connections.remove(i);
            s.grant(&Chat::default(), &mut denied).unwrap();
            for item in [&action, &check, &write, &list, &preview] {
                assert!(run(&s, &denied, item).is_err())
            }
        }
        let stage = json!({"tool":"repository_release","connection":"repo","action":"stage","workspaceId":w["workspaceId"],"report":"Example"});
        run(&s, &scope, &stage).unwrap();
        assert_eq!(run(&s, &scope, &read).unwrap()["text"], "Example");
        let mut search = read.clone();
        search["action"] = json!("search");
        search["query"] = json!("amp");
        assert_eq!(run(&s, &scope, &search).unwrap()["matches"][0]["offset"], 2);
        let commit = json!({"tool":"repository_release","connection":"repo","action":"commit","workspaceId":w["workspaceId"],"message":"Example"});
        s.connections[1].execution.as_mut().unwrap().commands[1].executable =
            "/usr/bin/false".into();
        assert!(run(&s, &scope, &commit).is_err());
        let create = json!({"tool":"repository_release","connection":"repo","action":"create","date":"2024-04-06","report":"Test","message":"Example"});
        let failed = run(&s, &scope, &create).unwrap();
        assert_eq!(failed["passed"], false);
        assert_eq!(failed["check"]["results"].as_array().unwrap().len(), 3);
        s.connections[1].execution.as_mut().unwrap().commands[1].executable =
            "/usr/bin/true".into();
        let receipt = run(&s, &scope, &commit).unwrap();
        assert_eq!(receipt["check"]["results"].as_array().unwrap().len(), 4);
        assert_eq!(receipt["check"]["results"][3]["commandId"], "build");
        assert!(!root.join("report.md").exists());
        assert_eq!(
            fs::read_to_string(root.join("sample.html")).unwrap(),
            "test"
        );
        fs::remove_dir_all(root).unwrap();
        fs::remove_dir_all(releases::directory()).unwrap();
    }
}
