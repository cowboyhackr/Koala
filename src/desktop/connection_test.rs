#[cfg(test)]
use crate::execution;
use crate::{Desktop, engine, publish, releases, store::*, youtube};
use gpui::Context;

// Test only on an explicit click. Do not load a project, run a command or
// modify the selected model. The UI discards late results after edits.
fn probe(key: &str, all: &[Connection]) -> Result<()> {
    let c = all
        .iter()
        .find(|c| c.id == key)
        .ok_or("Connection unavailable.")?;
    if let Some(d) = &c.pages {
        return publish::test_destination(d);
    }
    if let Some(local) = &c.local {
        return engine::models(&local.reference(), None, false)
            .map(|_| ())
            .map_err(|_| "Cannot load the local model list.".into());
    }
    if let Some(revision) = &c.youtube {
        return youtube::test_connection(revision);
    }
    let ids = all.iter().map(|c| c.id.clone()).collect::<Vec<_>>();
    let root = if c.repository.is_some() {
        let resolved = c.release_grant(all, &ids)?;
        releases::validate(&resolved)?;
        resolved.folder
    } else if c.execution.is_some() {
        let parent = c
            .check_parent(all, &ids)
            .ok_or("Check the Project Files connection and output paths.")?;
        if !cfg!(target_os = "macos") || !std::path::Path::new("/usr/bin/sandbox-exec").is_file() {
            return Err("Execution sandbox unavailable.".into());
        }
        parent.folder.clone()
    } else {
        c.path_config()?;
        c.folder.clone()
    };
    if engine::resolve(&root, "")? != std::path::Path::new(&root) {
        return Err("Reconnect the project folder.".into());
    }
    Ok(())
}
impl Desktop {
    pub fn test_connection(&mut self, key: String, cx: &mut Context<Self>) -> Result<()> {
        if self.data.inactive(&key) {
            return Err("This connection is disabled.".into());
        }
        if self
            .connection_status
            .get(&key)
            .is_some_and(|(token, _)| !token.is_empty())
        {
            return Ok(());
        }
        if let Some(c) = self.data.configured(&key)
            && (c
                .youtube
                .as_deref()
                .is_some_and(|rev| crate::session_keys::Service::YouTube.missing(rev))
                || c.pages
                    .as_ref()
                    .is_some_and(|d| crate::session_keys::Service::Pages.missing(&d.revision)))
        {
            self.open(crate::Modal::Connection, key);
            self.focus_field("password");
            return Ok(());
        }
        let token = id();
        self.connection_status
            .insert(key.clone(), (token.clone(), "Testing…".into()));
        let all = self.data.connections.clone();
        let other = key.clone();
        let task = cx
            .background_executor()
            .spawn(async move { probe(&other, &all) });
        cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |a, cx| {
                if let Some((t, status)) = a.connection_status.get_mut(&key)
                    && *t == token
                {
                    t.clear();
                    *status = result
                        .err()
                        .unwrap_or_else(|| "Connection available.".into());
                    cx.notify();
                }
            });
        })
        .detach();
        Ok(())
    }
}

#[test]
fn test_access_does_not_execute_an_approved_program() {
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir(&root).unwrap();
    let parent = Connection {
        id: "files".into(),
        folder: root.canonicalize().unwrap().display().to_string(),
        ..Default::default()
    };
    let child = Connection {
        id: "exec".into(),
        execution: Some(execution::Execution {
            files: parent.id.clone(),
            commands: vec![execution::Command {
                id: "check".into(),
                executable: "/example/program/does-not-exist".into(),
                args: vec![],
                timeout: 1,
                outputs: vec![],
            }],
        }),
        ..Default::default()
    };
    assert!(probe("exec", std::slice::from_ref(&child)).is_err());
    let all = [parent, child];
    probe("files", &all).unwrap();
    #[cfg(target_os = "macos")]
    probe("exec", &all).unwrap();
    std::fs::remove_dir(root).unwrap();
    assert!(probe("files", &all).is_err());
}

// All requests are metadata reads. The caller receives only static labels
// and booleans, never a provider error, identifier, URL, or account data.
pub(super) fn audit(data: &Store) -> Vec<(&'static str, bool)> {
    let mut results = Vec::new();
    if !data.model.is_empty() || !data.model_connection.is_empty() {
        let available = data
            .selected_server()
            .and_then(|s| engine::list_models(&s, None, false))
            .is_ok_and(|models| data.model.is_empty() || models.contains(&data.model));
        results.push(("Selected local model", available));
    }
    for c in &data.connections {
        if data.inactive(&c.id) || c.id == data.model_connection || c.id.is_empty() {
            continue;
        }
        let label = if c.pages.is_some() {
            "Cloudflare Pages"
        } else if c.local.is_some() {
            "Local model API"
        } else if c.youtube.is_some() {
            "YouTube"
        } else {
            continue;
        };
        results.push((label, probe(&c.id, &data.connections).is_ok()));
    }
    results.extend(audit_mailboxes(data));
    results
}

pub(super) fn audit_mailboxes(data: &Store) -> Vec<(&'static str, bool)> {
    mailbox_results(data, |a| crate::mail::probe(a, crate::mail::access))
}

fn mailbox_results(
    data: &Store,
    mut check: impl FnMut(&crate::capabilities::Account) -> bool,
) -> Vec<(&'static str, bool)> {
    let mut results = Vec::new();
    for a in &data.ext.mail {
        if a.id.is_empty()
            || a.project.is_empty()
            || !data.projects.iter().any(|p| p.id == a.project)
            || data
                .ext
                .mail
                .iter()
                .filter(|other| other.id == a.id)
                .count()
                != 1
            || crate::mail::check_binding(a).is_err()
        {
            results.push(("Unavailable mailbox", false));
            continue;
        }
        let kind = match (a.provider.as_str(), a.oauth) {
            ("Gmail", true) => "Gmail OAuth",
            ("Gmail", false) => "Gmail IMAP",
            ("Zoho", true) => "Zoho OAuth",
            ("Zoho" | "Talk2Machine", false) => "Zoho IMAP",
            _ => {
                results.push(("Unknown mailbox", false));
                continue;
            }
        };
        results.push((kind, check(a)));
    }
    results
}

#[test]
fn connection_check_requires_a_sealed_profile_and_does_not_create_or_change_files() {
    use crate::vault::{Vault, WORKSPACE};
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("workspace.json");
    assert!(read_for_connection_check(dir.path(), || panic!("unexpected unlock")).is_err());
    assert!(!path.exists());
    let mut data = Store::default();
    data.connections.push(Connection {
        id: "local-files".into(),
        folder: "/missing/folder".into(),
        ..Default::default()
    });
    data.ext.disabled_connections.push(Connection {
        id: "disabled".into(),
        youtube: Some("inactive".into()),
        ..Default::default()
    });
    let raw = serde_json::to_vec(&data).unwrap();
    std::fs::write(&path, &raw).unwrap();
    assert!(read_for_connection_check(dir.path(), || panic!("unexpected unlock")).is_err());
    assert_eq!(std::fs::read(&path).unwrap(), raw);
    let vault = Vault::from_key(&[0x63; 32]).unwrap();
    let sealed = vault.encode(WORKSPACE, raw).unwrap();
    std::fs::write(&path, &sealed).unwrap();
    let restored = read_for_connection_check(dir.path(), || Ok(vault)).unwrap();
    assert!(audit(&restored).is_empty());
    assert_eq!(std::fs::read(&path).unwrap(), sealed);
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 1);
}

#[test]
fn mailbox_audit_requires_unique_project_bindings_and_only_reports_provider_status() {
    let mut data = Store::default();
    data.projects.push(Project {
        id: "studio".into(),
        ..Default::default()
    });
    let account = crate::capabilities::Account {
        id: "mail".into(),
        project: "studio".into(),
        email: "sample@example.test".into(),
        provider: "Gmail".into(),
        host: "imap.gmail.com".into(),
        oauth: true,
    };
    data.ext.mail.push(account.clone());
    assert_eq!(
        mailbox_results(&data, |_| true),
        vec![("Gmail OAuth", true)]
    );
    data.ext.mail.push(account);
    assert_eq!(mailbox_results(&data, |_| panic!()).len(), 2);
    data.ext.mail.pop();
    data.projects.clear();
    assert_eq!(
        mailbox_results(&data, |_| panic!()),
        vec![("Unavailable mailbox", false)]
    );
}
