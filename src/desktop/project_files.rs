//! A separate grant for the Project Files tool. Never widen List Files,
//! Read File or Code Tool. Keep the raw model response in the inspector.
use crate::{
    changes, engine,
    store::{self, Result, Scope, Store},
};
use serde_json::{Value, json};

pub fn schema() -> Value {
    json!({"tool":"project_files","connection":"Selected Project Files connection ID","workspaceId":"Only for an authorized Repository Release draft. Omit for the connected checkout. Draft edits require draftFiles. Use the designated report or other .md, .txt, .csv, .tsv or .json data files. Stage generates the manifest. Use Page App Builder for HTML.","action":"list, read, search, mkdir, create or patch. Supply only fields for this action. Outside a draft, edits require review unless the connection has projectFilesAutoSave.","path":"relative path. For list use a directory, defaulting to the root. Read and search require a text file.","offset":0,"limit":12000,"query":"search only, literal text","text":"create only, entire file","version":"patch only, version from read","find":"patch only, exact unique text","replace":"patch only, replacement text"})
}

pub fn normalize(a: &mut Value, scope: &Scope) -> Result<()> {
    if a["tool"] != "project_files" {
        return Ok(());
    }
    if !scope.tools.iter().any(|k| k == "project_files")
        || scope.grants.reflection.is_some()
        || scope.grants.policy.private_tree
    {
        return Err("Project Files is not authorized.".into());
    }
    let mut request = a.clone();
    let fields = request
        .as_object_mut()
        .ok_or("Missing Project Files action.")?;
    if let Some(id) = fields.remove("connectionId")
        && fields.insert("connection".into(), id).is_some()
    {
        return Err("Choose only one connection.".into());
    }
    if fields
        .get("connection")
        .and_then(Value::as_str)
        .is_none_or(str::is_empty)
    {
        return Err("Select a Project Files connection.".into());
    }
    let extras: &[&str] = match fields.get("action").and_then(Value::as_str) {
        Some("list" | "read") => &["offset", "limit"],
        Some("search")
            if fields
                .get("query")
                .and_then(Value::as_str)
                .is_some_and(|q| !q.is_empty()) =>
        {
            &["query", "offset"]
        }
        Some("create") => &["text"],
        Some("patch") => &["version", "find", "replace"],
        Some("mkdir") => &[],
        _ => return Err("Choose list, read, search with a query, mkdir, create or patch.".into()),
    };
    if fields.keys().any(|k| {
        !matches!(
            k.as_str(),
            "tool" | "action" | "connection" | "path" | "workspaceId"
        ) && !extras.contains(&k.as_str())
    }) {
        return Err("Unexpected Project Files argument.".into());
    }
    if request["action"] == "create" {
        let text = request
            .as_object_mut()
            .unwrap()
            .remove("text")
            .ok_or("Supply the new file text.")?;
        request["content"] = text;
        request["create"] = json!(true);
    }
    *a = request;
    Ok(())
}

pub fn listing(a: &Value) -> bool {
    a["tool"] == "list_files" || a["tool"] == "project_files" && a["action"] == "list"
}
pub fn editor(a: &Value) -> bool {
    a["tool"] == "code"
        || a["tool"] == "project_files"
            && matches!(a["action"].as_str(), Some("mkdir" | "create" | "patch"))
}
pub fn authorized(a: &Value, scope: &Scope) -> bool {
    editor(a) && scope.tools.iter().any(|k| a["tool"] == *k)
}

impl Store {
    pub fn commit_project_file(&self, key: &str, record: &mut Value) -> Result<changes::Saved> {
        let chat = self
            .chats
            .iter()
            .find(|c| c.id == key && !c.archived)
            .ok_or("Conversation unavailable.")?;
        let scope = self.scoped(chat)?;
        let a = &record["action"];
        let r = &record["result"];
        if !authorized(a, &scope)
            || a["tool"] != "project_files"
            || scope.grants.reflection.is_some()
            || scope.grants.policy.private_tree
            || r["draft"] != true
            || r["rejected"] == true
            || r["path"] != a["path"]
        {
            return Err("Project Files authorization changed.".into());
        }
        let conn = self
            .connections
            .iter()
            .find(|c| {
                c.id == a["connection"]
                    && scope.connections.contains(&c.id)
                    && !scope.grants.managed.contains(&c.id)
                    && c.auto_save_files
                    && !c.releases
                    && c.folder_connection()
            })
            .ok_or("Automatic saving is not authorized.")?;
        conn.path_config()?;
        let path = a["path"].as_str().ok_or("Missing path.")?;
        let target_version = r["targetVersion"]
            .as_str()
            .ok_or("Missing target version.")?;
        let create = a["action"] == "create";
        let directory = a["action"] == "mkdir";
        let index = chat.events.len();
        let (edit, version) = if directory {
            changes::folder_request(a)?;
            conn.create_folder(path, Some(target_version))?;
            (changes::Saved::capture(index, "", "", true), None)
        } else {
            conn.writing(path, create)?;
            let (target, old) = if create {
                (conn.new_file(path)?, String::new())
            } else {
                (conn.checked(path, false)?, conn.read(path)?)
            };
            if engine::target_version(&target) != target_version
                || r["version"] != engine::version(&old)
                || create != (a["create"] == true)
            {
                return Err("The file changed. Read it again.".into());
            }
            let new = changes::proposal(a, &old, true)?;
            let edit = changes::Saved::capture(index, &old, &new, create);
            store::write_private(&target, new.as_bytes(), create, |temp| {
                if create {
                    if conn.new_file(path)? != target {
                        return Err("Target changed before save.".into());
                    }
                    return Ok(());
                }
                if conn.checked(path, false)? != target || conn.read(path)? != old {
                    return Err("File changed before save.".into());
                }
                let permissions = std::fs::metadata(&target)
                    .map_err(|_| "File unavailable.")?
                    .permissions();
                if permissions.readonly() {
                    return Err("This file is read-only.".into());
                }
                #[cfg(unix)]
                let permissions = {
                    use std::os::unix::fs::PermissionsExt;
                    std::fs::Permissions::from_mode(permissions.mode() & 0o777)
                };
                temp.set_permissions(permissions)
                    .map_err(|_| "Cannot preserve file permissions.".into())
            })?;
            (edit, Some(engine::version(&new)))
        };
        let result = &mut record["result"];
        result["draft"] = json!(false);
        result["requires_user_review"] = json!(false);
        result["saved"] = json!(true);
        if let Some(v) = version {
            result["version"] = json!(v)
        }
        Ok(edit)
    }
}
