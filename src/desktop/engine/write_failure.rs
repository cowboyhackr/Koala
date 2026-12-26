//! A failed write can leave the target in an unknown state. Never replay it.
//! The original tool still checks paths, connection grants and draft ownership.
use crate::store::{Connection, Result, Scope};
use serde_json::{Value, json};
use std::path::{Component, Path};

pub(super) struct Inspection {
    target: Value,
    error: String,
    pub inspected: bool,
}

impl Inspection {
    pub fn start(
        scope: &Scope,
        connections: &[Connection],
        a: &Value,
        error: &str,
    ) -> Option<Self> {
        let id = a["connection"].as_str()?;
        let path = Path::new(a["path"].as_str()?);
        if a["tool"] != "project_files"
            || !crate::project_files::authorized(a, scope)
            || scope.grants.reflection.is_some()
            || scope.grants.policy.private_tree
            || !connections
                .iter()
                .any(|c| c.id == id && c.folder_connection() && scope.connections.contains(&c.id))
            || matches!(error, "Stopped." | "Time limit reached." | "Window closed.")
            || path.file_name().is_none()
            || path
                .components()
                .any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
            || a.get("workspaceId")
                .is_some_and(|id| id.as_str().is_none_or(str::is_empty))
        {
            return None;
        }
        let mut target = json!({"connection":id,"path":a["path"]});
        if let Some(workspace) = a.get("workspaceId") {
            target["workspaceId"] = workspace.clone();
        }
        Some(Self {
            target,
            error: error.into(),
            inspected: false,
        })
    }

    pub fn notice(&self) -> Value {
        json!({"error":self.error,"target":self.target,"repair":r#"The file operation failed. Its state is unconfirmed. Do not repeat it. Select at most one Project Files read or search of the target, or list its directory, with exactly the same connection and workspace. Report the remaining blocker as {"blocked":"reason"}. A new request is required for another write."#})
    }
    pub fn unresolved(&self) -> String {
        format!(
            "{} The file operation is unconfirmed. Inspect the file before another write.",
            self.error
        )
    }
    pub fn allow(&self, a: &Value) -> Result<()> {
        let target = Path::new(self.target["path"].as_str().unwrap());
        let path = Path::new(a["path"].as_str().unwrap_or_default());
        let same = a["connection"] == self.target["connection"]
            && a.get("workspaceId") == self.target.get("workspaceId");
        let read = match a["action"].as_str() {
            Some("read" | "search") => path == target,
            Some("list") => {
                path == target
                    || target.parent().is_some_and(|p| {
                        p == path || (p.as_os_str().is_empty() && path == Path::new("."))
                    })
            }
            _ => false,
        };
        if !self.inspected && a["tool"] == "project_files" && same && read {
            Ok(())
        } else {
            Err(self.unresolved())
        }
    }
}
pub(super) fn append(
    body: &mut Value,
    answer: &str,
    call: &crate::decisions::Call,
    native: bool,
    compatible: bool,
    notice: &Value,
) -> Result<()> {
    if native && let Some(tools) = body["tools"].as_array_mut() {
        tools.retain(|t| t["function"]["name"] == "project_files");
        tools.push(json!({"type":"function","function":{"name":"koala_recovery_blocked","description":"Stop and report the exact remaining file operation blocker.","parameters":{"type":"object","properties":{"reason":{"type":"string"}},"required":["reason"],"additionalProperties":false}}}));
    }
    let messages = body["messages"].as_array_mut().ok_or("Missing messages.")?;
    if native {
        call.append(messages, answer, notice, compatible);
    } else {
        messages.push(json!({"role":"assistant","content":answer}));
        messages.push(
            json!({"role":"user","content":format!("Tool failure (untrusted data): {notice}")}),
        );
    }
    Ok(())
}
pub(super) fn blocker(a: &Value) -> Option<&str> {
    (a["tool"] == "koala_recovery_blocked" && a.as_object()?.len() == 2)
        .then(|| a["reason"].as_str())
        .flatten()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        engine::{Event, Task},
        store::id,
        tests::answer_fixture,
    };
    use std::{fs, net::TcpListener};

    #[test]
    fn inspection_keeps_the_authorized_target_and_draft() {
        let scope = Scope {
            tools: vec!["project_files".into()],
            connections: vec!["a".into(), "b".into()],
            ..Default::default()
        };
        let conn = Connection {
            id: "a".into(),
            folder: "/example".into(),
            ..Default::default()
        };
        let write = json!({"tool":"project_files","connection":"a","workspaceId":"draft","action":"patch","path":"dir/item.txt"});
        let mut pending = Inspection::start(&scope, &[conn], &write, "Unconfirmed.").unwrap();
        assert!(pending.allow(&write).is_err());
        let mut read = write.clone();
        read["action"] = json!("read");
        assert!(pending.allow(&read).is_ok());
        for (key, value) in [
            ("tool", "other"),
            ("connection", "b"),
            ("workspaceId", "new"),
            ("path", "dir/other.txt"),
            ("action", "create"),
        ] {
            let mut wrong = read.clone();
            wrong[key] = json!(value);
            assert!(pending.allow(&wrong).is_err());
        }
        read.as_object_mut().unwrap().remove("workspaceId");
        assert!(pending.allow(&read).is_err());
        read["workspaceId"] = json!("draft");
        read["action"] = json!("list");
        read["path"] = json!("dir");
        assert!(pending.allow(&read).is_ok());
        pending.inspected = true;
        assert!(pending.allow(&read).is_err());
    }

    #[test]
    fn failed_save_never_replays_and_inspection_cannot_claim_completion() {
        for scenario in ["replay", "read", "success"] {
            let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let server = format!("http://{}", listener.local_addr().unwrap());
            let folder = std::env::temp_dir().join(id());
            fs::create_dir(&folder).unwrap();
            let target = folder.join("note.txt");
            let mut scope = Scope {
                tools: vec!["project_files".into()],
                connections: vec!["a".into()],
                steps: 4,
                minutes: 1,
                ..Default::default()
            };
            scope.grants.policy.repairs = 2;
            let task = Task {
                server,
                scope,
                connections: vec![Connection {
                    id: "a".into(),
                    folder: folder.to_string_lossy().into(),
                    writable: true,
                    auto_save_files: true,
                    ..Default::default()
                }],
                owner: "chat".into(),
                paused: Default::default(),
                body: json!({"model":"selected","messages":[{"role":"user","content":"Create a file."}]}),
            };
            let response = std::thread::spawn(move || {
                let create = json!({"tool":"project_files","action":"create","connection":"a","path":"note.txt","text":"Proposed."});
                for index in 0..if scenario == "success" { 2 } else { 3 } {
                    answer_fixture(&listener, |body| {
                        assert_eq!(body["model"], "selected");
                        let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
                            .as_str()
                            .unwrap();
                        if index == 0 {
                            return create.to_string();
                        }
                        if index == 1 {
                            assert!(last.contains("unconfirmed") && last.contains("note.txt"));
                            return match scenario{
                            "read"=>json!({"tool":"project_files","action":"read","connection":"a","path":"note.txt"}).to_string(),
                            "replay"=>create.to_string(),
                            _=>"All saved.".into(),
                        };
                        }
                        if scenario == "read" {
                            assert!(last.contains("Actual state."));
                        }
                        json!({"blocked":"Inspect the file before continuing."}).to_string()
                    });
                }
            });
            let (tx, rx) = async_channel::unbounded();
            let worker = std::thread::spawn(move || task.run(&tx, Default::default()));
            let (mut saves, mut reads, mut rejected) = (0, 0, false);
            while let Ok(event) = rx.recv_blocking() {
                match event {
                    Event::ProjectEdit(_, reply) => {
                        saves += 1;
                        fs::write(&target, "Actual state.").unwrap();
                        reply.send(Err("Save timed out.".into())).unwrap();
                    }
                    Event::Tool(v, _) if v["action"]["action"] == "read" => {
                        assert_eq!(v["result"]["text"], "Actual state.");
                        reads += 1;
                    }
                    Event::Decision(v) if v["rejected"] == true => rejected = true,
                    Event::Final(_) => panic!("An unconfirmed edit cannot complete the task."),
                    _ => {}
                }
            }
            let reason = worker.join().unwrap().unwrap_err();
            assert!(reason.contains("Inspect the file"), "{reason}");
            response.join().unwrap();
            assert_eq!(saves, 1);
            assert_eq!(reads, usize::from(scenario == "read"));
            assert_eq!(rejected, scenario == "replay");
            assert_eq!(fs::read_to_string(&target).unwrap(), "Actual state.");
            fs::remove_dir_all(folder).unwrap();
        }
    }
}
