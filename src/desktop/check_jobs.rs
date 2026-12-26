// Active jobs belong to a single model task. Dropping its grants cancels
// remaining work. Completed receipts can be read again in the same chat.
use crate::{
    checks,
    engine::{self, Stop},
    execution::Target,
    releases,
    store::*,
};
use serde_json::{Value, json};
use std::{
    cell::RefCell, collections::BTreeMap, path::Path, sync::atomic::Ordering, thread::JoinHandle,
};

struct Active {
    id: String,
    binding: String,
    stop: Stop,
    thread: Option<JoinHandle<Result<Value>>>,
}
impl Drop for Active {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
#[derive(Default)]
pub struct Jobs {
    task_stop: Stop,
    current: RefCell<Option<Active>>,
    finished: RefCell<BTreeMap<String, Value>>,
}
pub fn binding(owner: &str, c: &Connection) -> Result<String> {
    if owner.is_empty() || c.check.is_empty() || !c.folder_connection() {
        return Err("Choose a saved project check.".into());
    }
    Ok(engine::version(
        &serde_json::to_string(&(owner, c)).map_err(|_| "Invalid connection.")?,
    ))
}
fn execute(
    target: &Target,
    workspace: Option<&str>,
    owner: &str,
    checkpoint: impl FnMut() -> Result<()>,
) -> Result<Value> {
    if let Some(key) = workspace {
        releases::check_draft(target, key, owner, checkpoint)
    } else {
        let result = checks::run_timed(
            &target.program,
            Path::new(&target.files.folder),
            target.seconds,
            checkpoint,
        )?;
        Ok(json!({"passed":result["status"]==0,"check":result,"scope":"connected folder on disk"}))
    }
}
fn finish(id: &str, binding: &str, mut result: Value) -> Value {
    result["jobId"] = json!(id);
    result["binding"] = json!(binding);
    result["status"] = json!(if result["passed"] == true {
        "succeeded"
    } else if result["canceled"] == true {
        "canceled"
    } else {
        "failed"
    });
    result
}

impl Jobs {
    pub fn attach(&mut self, stop: Stop, c: &Chat) {
        self.task_stop = stop;
        for event in c.events.iter().rev() {
            let r = &event["result"];
            if event["action"]["tool"] == "project_checks"
                && r["binding"].is_string()
                && r["status"].is_string()
                && let Some(id) = r["jobId"].as_str()
            {
                self.finished.get_mut().entry(id.into()).or_insert_with(||if r["status"]=="running"{
                    json!({"status":"interrupted","jobId":id,"binding":r["binding"],"passed":false})
                }else{r.clone()});
            }
        }
    }
    pub fn observes(&self, a: &Value) -> bool {
        a["action"] == "status"
            && self
                .current
                .borrow()
                .as_ref()
                .is_some_and(|job| a["jobId"] == job.id)
    }
    pub fn pending(&self) -> bool {
        self.current.borrow().is_some()
    }
    #[cfg(test)]
    fn action(
        &self,
        c: &Connection,
        owner: &str,
        a: &Value,
        check: impl FnMut() -> Result<()>,
    ) -> Result<Value> {
        let mut scope = Scope::default();
        scope.connections.push(c.id.clone());
        self.dispatch(c, &scope, &[], owner, a, check)
    }
    pub fn dispatch(
        &self,
        c: &Connection,
        scope: &Scope,
        all: &[Connection],
        owner: &str,
        a: &Value,
        mut check: impl FnMut() -> Result<()>,
    ) -> Result<Value> {
        let target = Target::resolve(c, scope, all, owner, a)?;
        if target.files.releases && !scope.tools.iter().any(|t| t == "repository_release") {
            return Err("Grant Repository Release to check a draft.".into());
        }
        let binding = target.binding.clone();
        let action = match a.get("action") {
            None => "run",
            Some(v) => v.as_str().ok_or("Invalid check action.")?,
        };
        let fields: &[&str] = match action {
            "run" if c.execution.is_some() => &["workspaceId", "background", "commandId"],
            "run" => &["workspaceId", "background"],
            "status" | "cancel" => &["jobId"],
            "log" => &["jobId", "offset"],
            _ => return Err("Choose run, status, log or cancel.".into()),
        };
        if a.as_object().is_none_or(|o| {
            o.keys().any(|k| {
                !matches!(k.as_str(), "tool" | "action" | "connection")
                    && !fields.contains(&k.as_str())
            })
        }) {
            return Err("Use only fields for this check action.".into());
        }
        check()?;
        if action != "run" {
            let key = a["jobId"].as_str().ok_or("Select a job ID.")?;
            return self.lookup(&binding, key, action, a);
        }
        if self.pending() {
            return Err("Read the active check status or cancel it first.".into());
        }
        let workspace = if target.files.releases {
            Some(
                a["workspaceId"]
                    .as_str()
                    .filter(|s| !s.is_empty())
                    .ok_or("Select a private draft for project checks.")?,
            )
        } else {
            if a.get("workspaceId").is_some() {
                return Err("Select an authorized release connection.".into());
            }
            None
        };
        let job = id();
        if !match a.get("background") {
            Some(v) => v.as_bool().ok_or("Use a boolean for background.")?,
            None => false,
        } {
            let receipt = finish(&job, &binding, execute(&target, workspace, owner, check)?);
            self.finished.borrow_mut().insert(job, receipt.clone());
            return Ok(receipt);
        }
        let parent = self.task_stop.clone();
        let stop = Stop::default();
        let canceled = stop.clone();

        let owner = owner.to_owned();
        let key = workspace.map(str::to_owned);
        let thread = std::thread::Builder::new()
            .name("Project Checks".into())
            .spawn(move || {
                execute(&target, key.as_deref(), &owner, || {
                    if parent.load(Ordering::Acquire) || canceled.load(Ordering::Acquire) {
                        Err("Canceled.".into())
                    } else {
                        Ok(())
                    }
                })
            })
            .map_err(|_| "Could not start project check.")?;
        self.current.replace(Some(Active {
            id: job.clone(),
            binding: binding.clone(),
            stop,
            thread: Some(thread),
        }));
        Ok(json!({"jobId":job,"status":"running","binding":binding}))
    }

    fn lookup(&self, binding: &str, key: &str, action: &str, a: &Value) -> Result<Value> {
        let mut live = self.current.borrow_mut();
        if let Some(job) = live
            .as_mut()
            .filter(|j| j.id == key && j.binding == binding)
        {
            let thread = job.thread.as_ref().ok_or("Job unavailable.")?;
            if action == "log" && thread.is_finished() {
                return Ok(json!({"jobId":key,"status":"finished","nextAction":"status"}));
            }
            if !thread.is_finished() {
                if action == "cancel" {
                    job.stop.store(true, Ordering::Release);
                }
                if action != "cancel" && !job.stop.load(Ordering::Acquire) {
                    return Ok(json!({"jobId":key,"status":"running"}));
                }
            }
            let result = job
                .thread
                .take()
                .unwrap()
                .join()
                .map_err(|_| "Check worker interrupted.")?;
            let result = match result {
                Ok(v) => v,
                Err(e) => {
                    json!({"passed":false,"error":e,"canceled":job.stop.load(Ordering::Acquire)})
                }
            };
            self.finished
                .borrow_mut()
                .insert(key.into(), finish(key, binding, result));
            *live = None;
        }
        let jobs = self.finished.borrow();
        let receipt = jobs
            .get(key)
            .filter(|v| v["binding"] == binding)
            .ok_or("Job unavailable for this connection.")?;
        if action != "log" {
            return Ok(receipt.clone());
        }
        let offset = match a.get("offset") {
            None => 0,
            Some(v) => v
                .as_u64()
                .filter(|i| *i <= 1_048_576)
                .ok_or("Invalid log offset.")? as usize,
        };
        let log = [
            &receipt["check"]["output"],
            &receipt["check"]["error"],
            &receipt["error"],
        ]
        .into_iter()
        .filter_map(Value::as_str)
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
        let n = log.chars().count();
        if offset > n {
            return Err("Invalid log offset.".into());
        }
        let text = log.chars().skip(offset).take(12000).collect::<String>();
        Ok(
            json!({"jobId":key,"status":receipt["status"],"text":text,"next":(offset+12000<n).then_some(offset+12000)}),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn folder() -> Connection {
        Connection {
            id: "project".into(),
            folder: "/sample".into(),
            check: vec!["/usr/bin/printf".into(), "ok".into()],
            ..Default::default()
        }
    }
    #[test]
    fn history_is_scoped_and_does_not_restart_workers() {
        let mut conn = folder();
        let key = binding("one", &conn).unwrap();
        let mut c = Chat::default();
        c.events.push(json!({"action":{"tool":"project_checks"},"result":{"binding":key,"jobId":"busy","status":"running"}}));
        c.events.push(json!({"action":{"tool":"project_checks"},"result":finish("done",&key,json!({"passed":true,"check":{"output":"é".repeat(12002),"restricted":true}}))}));
        let mut jobs = Jobs::default();
        jobs.attach(Stop::default(), &c);
        let status = json!({"action":"status","jobId":"busy"});
        assert_eq!(
            jobs.action(&conn, "one", &status, || Ok(())).unwrap()["status"],
            "interrupted"
        );
        assert!(!jobs.pending() && !jobs.observes(&status));
        let mut log = json!({"action":"log","jobId":"done"});
        let first = jobs.action(&conn, "one", &log, || Ok(())).unwrap();
        assert_eq!(first["next"], 12000);
        log["offset"] = first["next"].clone();
        assert_eq!(
            jobs.action(&conn, "one", &log, || Ok(())).unwrap()["text"],
            "éé"
        );
        assert!(jobs.action(&conn, "other", &log, || Ok(())).is_err());
        conn.check.push("changed".into());
        assert!(jobs.action(&conn, "one", &log, || Ok(())).is_err());
    }
    #[cfg(target_os = "macos")]
    #[test]
    fn completion_and_cancellation_drop_every_worker() {
        let mut c = folder();
        let tmp = std::env::temp_dir().join(id());
        std::fs::create_dir(&tmp).unwrap();
        c.folder = tmp.to_string_lossy().into_owned();
        let jobs = Jobs::default();
        let start = json!({"action":"run","background":true});
        let id = jobs.action(&c, "one", &start, || Ok(())).unwrap()["jobId"].clone();
        assert!(jobs.action(&c, "one", &start, || Ok(())).is_err());
        let status = json!({"action":"status","jobId":id});
        assert!(jobs.observes(&status));
        for _ in 0..200 {
            let r = jobs.action(&c, "one", &status, || Ok(())).unwrap();
            if r["status"] != "running" {
                assert_eq!(r["status"], "succeeded", "{r}");
                assert_eq!(r["check"]["output"], "ok");
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(!jobs.pending() && !jobs.observes(&status));
        c.check = vec!["/bin/sleep".into(), "1".into()];
        let id = jobs.action(&c, "one", &start, || Ok(())).unwrap()["jobId"].clone();
        let cancel = json!({"action":"cancel","jobId":id});
        assert!(jobs.action(&c, "other", &cancel, || Ok(())).is_err());
        let r = jobs.action(&c, "one", &cancel, || Ok(())).unwrap();
        assert_eq!(r["status"], "canceled", "{r}");
        assert!(!jobs.pending());
        std::fs::remove_dir_all(tmp).unwrap();
    }
}
