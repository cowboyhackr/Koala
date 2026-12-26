// The editor has a stable external schema. Storage, runtime identity and
// checkpoints are independent of the spelling and ordering used here.
use crate::{capabilities::Policy, contexts::Rights, store::*};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Completion {
    require_checks: bool,
    evidence_keys: Vec<String>,
    validated_draft: bool,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Recovery {
    repair_attempts: u32,
    transport_retries: u32,
    retry_delay_ms: u32,
    unchanged_results: u32,
}
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Workspace {
    retrieval: String,
    record_limit: u32,
    on_context_change: bool,
    context_rights: Rights,
    new_mail_only: bool,
    mail_threads: bool,
    reply_to_chat: bool,
    delivery_project: String,
    contexts: Vec<String>,
    upstream: Vec<String>,
    #[serde(default)]
    agent_contexts: Vec<String>,
    update_preview: bool,
    private_tree: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mail: Option<Vec<String>>,
    require_page: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    inactive_tool_limit: Option<u32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    inactive_timeout: Option<u32>,
}
#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Document {
    name: String,
    instructions: String,
    think: bool,
    tool_ids: Vec<String>,
    frequency: String,
    time: String,
    enabled: bool,
    agent_type: String,
    connection_ids: Vec<String>,
    completion_policy: Completion,
    recovery_policy: Recovery,
    run_timeout_minutes: u32,
    tool_decision_format: String,
    context_length: Option<u32>,
    tool_call_limit: Option<u32>,
    source_list: String,
    source_terms: String,
    require_source_check: bool,
    goal_threshold: String,
    query: String,
    folder: String,
    #[serde(default)]
    connectors: Vec<String>,
    #[serde(default)]
    file_endpoints: Vec<String>,
    #[serde(default)]
    connector_accounts: Accounts,
    workspace: Workspace,
}

#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum Selection {
    Single(String),
    Multiple(Vec<String>),
}
impl Default for Selection {
    fn default() -> Self {
        Self::Single(String::new())
    }
}
impl Selection {
    fn ids(&self) -> &[String] {
        match self {
            Self::Single(s) if s.is_empty() => &[],
            Self::Single(s) => std::slice::from_ref(s),
            Self::Multiple(ids) => ids,
        }
    }
    fn add(&mut self, id: String) {
        match self {
            Self::Single(s) if s.is_empty() => *s = id,
            Self::Single(s) => *self = Self::Multiple(vec![std::mem::take(s), id]),
            Self::Multiple(ids) => ids.push(id),
        }
    }
}
#[derive(Serialize, Deserialize, Default)]
#[serde(deny_unknown_fields)]
struct Accounts {
    gmail: Selection,
    zoho: Selection,
}
impl Accounts {
    fn groups(&self) -> [(&'static str, &[String]); 2] {
        [("gmail", self.gmail.ids()), ("zoho", self.zoho.ids())]
    }
}
pub fn show(a: &Agent, store: &Store) -> Result<String> {
    let a = a.clone();
    let p = a.policy;
    let delay = p.delay_seconds * 1000.;
    if !delay.is_finite()
        || delay < 0.
        || delay > u32::MAX as f64
        || (delay - delay.round()).abs() > 1e-6
    {
        return Err("Use a nonnegative retry delay in whole milliseconds.".into());
    }
    let tool_call_limit = match p.step_mode.as_str() {
        "Use workspace setting" => None,
        "No limit" => Some(0),
        _ => Some(a.steps),
    };
    let no_timeout = p.time_mode == "No limit";
    let mut accounts = Accounts::default();
    for id in p.mail {
        let account = store
            .ext
            .mail
            .iter()
            .find(|row| row.id == id)
            .ok_or("Remove the unavailable mailbox first.")?;
        if crate::agent_form::provider(account) == "gmail" {
            accounts.gmail.add(id)
        } else {
            accounts.zoho.add(id)
        }
    }
    let (file_endpoints, other): (Vec<_>, Vec<_>) = a.connections.into_iter().partition(|id| {
        store
            .connections
            .iter()
            .any(|c| c.id == *id && c.folder_connection())
    });
    let mut connectors = accounts
        .groups()
        .into_iter()
        .filter(|(_, ids)| !ids.is_empty())
        .map(|(name, _)| name.to_string())
        .collect::<Vec<_>>();
    if !file_endpoints.is_empty() {
        connectors.push("files".into());
    }
    let doc = Document {
        name: a.name,
        instructions: a.instructions,
        think: a.thinking,
        tool_ids: a
            .tools
            .iter()
            .map(|k| store.tool_id(k).to_owned())
            .collect(),
        frequency: match a.repeat.as_str() {
            "Every minute" => "minute",
            "Continuous" => "continuous",
            "Hourly" => "hourly",
            _ => "daily",
        }
        .into(),
        time: a.time,
        enabled: a.scheduled,
        agent_type: a.kind.to_lowercase(),
        connection_ids: other,
        connectors,
        connector_accounts: accounts,
        file_endpoints,
        completion_policy: Completion {
            require_checks: p.require_checks,
            evidence_keys: p.evidence,
            validated_draft: p.validated_draft,
        },
        recovery_policy: Recovery {
            repair_attempts: p.repairs,
            transport_retries: p.retries,
            retry_delay_ms: delay.round() as u32,
            unchanged_results: p.unchanged,
        },
        run_timeout_minutes: if no_timeout { 0 } else { a.timeout_minutes },
        tool_decision_format: match p.format.as_str() {
            "Native tools" => "native",
            "Enforced JSON" => "json",
            _ => "prompt",
        }
        .into(),
        context_length: (p.context_tokens > 0).then_some(p.context_tokens),
        tool_call_limit,
        source_list: p.sources.join("\n"),
        source_terms: p.terms.join("\n"),
        require_source_check: p.check_sources,
        goal_threshold: a.goal,
        query: p.query,
        folder: p.mailbox,
        workspace: Workspace {
            retrieval: p.retrieval,
            record_limit: p.record_limit,
            on_context_change: p.on_context_change,
            context_rights: p.context_rights,
            new_mail_only: p.new_mail_only,
            mail_threads: p.mail_threads,
            reply_to_chat: p.reply_to_chat,
            delivery_project: p.delivery_project,
            contexts: p.contexts,
            upstream: p.upstream,
            agent_contexts: p.agent_contexts,
            update_preview: p.update_preview,
            private_tree: p.private_tree,
            mail: None,
            require_page: p.require_page,
            inactive_tool_limit: (tool_call_limit.unwrap_or(0) == 0).then_some(a.steps),
            inactive_timeout: no_timeout.then_some(a.timeout_minutes),
        },
    };
    let yaml = serde_yaml_ng::to_string(&doc).map_err(|_| "Cannot show YAML.")?;
    // Make the clock value unambiguous for readers that support YAML 1.1.
    if doc.time.len() == 5
        && doc.time.as_bytes()[2] == b':'
        && doc.time.bytes().all(|b| b.is_ascii_digit() || b == b':')
    {
        Ok(yaml.replacen(
            &format!("\ntime: {}\n", doc.time),
            &format!("\ntime: '{}'\n", doc.time),
            1,
        ))
    } else {
        Ok(yaml)
    }
}
pub fn read(text: &str, store: &Store) -> Result<Agent> {
    if text.len() > 1_048_576 {
        return Err("Agent YAML exceeds 1 MiB.".into());
    }
    let yaml: serde_yaml_ng::Value =
        serde_yaml_ng::from_str(text).map_err(|e| format!("Invalid YAML. {e}"))?;
    let raw = serde_json::to_value(yaml).map_err(|_| "Use plain YAML settings.")?;
    if raw.get("policy").is_some() {
        return serde_json::from_value(raw).map_err(|e| format!("Invalid legacy YAML. {e}"));
    }
    for field in ["toolCallLimit", "contextLength"] {
        if raw.get(field).is_none() {
            return Err(format!("Missing setting “{field}”."));
        }
    }
    let legacy = raw.get("workspace").and_then(|w| w.get("mail")).is_some();
    for key in ["connectors", "fileEndpoints", "connectorAccounts"] {
        if raw.get(key).is_some() == legacy {
            return Err(format!("Check YAML setting “{key}”."));
        }
    }
    let mut d: Document =
        serde_json::from_value(raw).map_err(|e| format!("Invalid agent YAML. {e}"))?;
    if d.context_length == Some(0) {
        return Err("Set contextLength to a token count or null.".into());
    }
    for id in &mut d.tool_ids {
        *id = store.tool_key(id).to_owned();
    }
    let w = d.workspace;
    let mut mail = w.mail.unwrap_or_default();
    if !legacy {
        let selected = |key: &str| d.connectors.iter().any(|k| k == key);
        if d.connectors
            .iter()
            .any(|k| !matches!(k.as_str(), "gmail" | "zoho" | "files"))
        {
            return Err("Unknown connector.".into());
        }
        if selected("files") == d.file_endpoints.is_empty()
            || d.file_endpoints.iter().any(|id| {
                !store
                    .connections
                    .iter()
                    .any(|c| c.id == *id && c.folder_connection())
            })
            || d.connection_ids.iter().any(|id| {
                store
                    .connections
                    .iter()
                    .any(|c| c.id == *id && (c.local.is_some() || c.folder_connection()))
            })
        {
            return Err("Check fileEndpoints and connectionIds.".into());
        }
        d.connection_ids.extend(d.file_endpoints);
        for (group, ids) in d.connector_accounts.groups() {
            if selected(group) == ids.is_empty()
                || ids.iter().any(|id| {
                    !store
                        .ext
                        .mail
                        .iter()
                        .any(|m| m.id == *id && crate::agent_form::provider(m) == group)
                })
            {
                return Err(format!("Check connectorAccounts.{group}."));
            }
            mail.extend_from_slice(ids);
        }
    }
    for values in [
        &d.connectors,
        &d.tool_ids,
        &d.connection_ids,
        &w.contexts,
        &w.upstream,
        &w.agent_contexts,
        &mail,
        &d.completion_policy.evidence_keys,
    ] {
        if values
            .iter()
            .any(|k| k.trim().is_empty() || k.contains(['\n', '\r']))
            || values
                .iter()
                .collect::<std::collections::BTreeSet<_>>()
                .len()
                != values.len()
        {
            return Err("Use unique, nonempty entries in YAML lists.".into());
        }
    }
    let step_mode = match d.tool_call_limit {
        None => "Use workspace setting",
        Some(0) => "No limit",
        Some(_) => "Set limit",
    };
    let time_mode = if d.run_timeout_minutes == 0 {
        "No limit"
    } else {
        "Set limit"
    };
    let repeat = match d.frequency.as_str() {
        "minute" => "Every minute",
        "continuous" => "Continuous",
        "hourly" => "Hourly",
        "daily" => "Daily",
        _ => return Err("Invalid frequency.".into()),
    };
    let kind = match d.agent_type.as_str() {
        "general" => "General",
        "coding" => "Coding",
        "research" => "Research",
        _ => return Err("Invalid agent type.".into()),
    };
    let format = match d.tool_decision_format.as_str() {
        "native" => "Native tools",
        "prompt" => "Prompted JSON",
        "json" => "Enforced JSON",
        _ => return Err("Invalid tool decision format.".into()),
    };
    let a = Agent {
        name: d.name,
        instructions: d.instructions,
        thinking: d.think,
        tools: d.tool_ids,
        repeat: repeat.into(),
        time: d.time,
        scheduled: d.enabled,
        kind: kind.into(),
        connections: d.connection_ids,
        goal: d.goal_threshold,
        steps: d
            .tool_call_limit
            .filter(|n| *n != 0)
            .or(w.inactive_tool_limit)
            .unwrap_or(crate::model_defaults::TOOL_CALLS),
        timeout_minutes: if d.run_timeout_minutes == 0 {
            w.inactive_timeout.unwrap_or(10)
        } else {
            d.run_timeout_minutes
        },
        policy: Policy {
            retrieval: w.retrieval,
            record_limit: w.record_limit,
            on_context_change: w.on_context_change,
            context_rights: w.context_rights,
            new_mail_only: w.new_mail_only,
            mail_threads: w.mail_threads,
            reply_to_chat: w.reply_to_chat,
            delivery_project: w.delivery_project,
            require_checks: d.completion_policy.require_checks,
            format: format.into(),
            step_mode: step_mode.into(),
            time_mode: time_mode.into(),
            query: d.query,
            mailbox: d.folder,
            evidence: d.completion_policy.evidence_keys,
            repairs: d.recovery_policy.repair_attempts,
            retries: d.recovery_policy.transport_retries,
            delay_seconds: d.recovery_policy.retry_delay_ms as f64 / 1000.,
            unchanged: d.recovery_policy.unchanged_results,
            sources: d.source_list.lines().map(str::to_string).collect(),
            terms: d.source_terms.lines().map(str::to_string).collect(),
            check_sources: d.require_source_check,
            contexts: w.contexts,
            upstream: w.upstream,
            agent_contexts: w.agent_contexts,
            update_preview: w.update_preview,
            private_tree: w.private_tree,
            mail,
            require_page: w.require_page,
            validated_draft: d.completion_policy.validated_draft,
            context_tokens: d.context_length.unwrap_or(0),
        },
        ..Default::default()
    };
    Ok(a)
}

#[test]
fn desktop_tool_ids_and_native_keys_refer_to_one_grant() {
    let mut data = Store::default();
    let a = Agent {
        name: "Builder".into(),
        tools: vec![
            "save_page".into(),
            "code".into(),
            "list_files".into(),
            "project_files".into(),
        ],
        ..Default::default()
    };
    let text = show(&a, &data).unwrap();
    assert!(text.contains("builtin-project-files") && text.contains("list_files"));
    assert!(text.contains("builtin-page-app-builder") && text.contains("builtin-word-to-code"));
    assert_eq!(read(&text, &data).unwrap().tools, a.tools);
    let prior = text
        .replace("builtin-page-app-builder", "save_page")
        .replace("builtin-word-to-code", "code");
    assert_eq!(read(&prior, &data).unwrap().tools, a.tools);
    assert!(read(&text.replace("builtin-word-to-code", "save_page"), &data).is_err());
    data.ext.catalog.push(crate::capabilities::Definition {
        id: "builtin-page-app-builder".into(),
        ..Default::default()
    });
    assert_eq!(data.tool_id("save_page"), "save_page");
    assert_eq!(
        data.tool_key("builtin-page-app-builder"),
        "builtin-page-app-builder"
    );
}
#[test]
fn editable_fields_round_trip_without_checkpoints() {
    for (frequency, format, limit) in [
        ("Hourly", "Native tools", "No limit"),
        ("Every minute", "Enforced JSON", "Use workspace setting"),
        ("Daily", "Prompted JSON", "Set limit"),
        ("Continuous", "Prompted JSON", "Set limit"),
    ] {
        let agent = Agent {
            name: "Review".into(),
            instructions: "First line\nsecond line".into(),
            goal: "A complete report".into(),
            kind: "Research".into(),
            time: "09:05".into(),
            repeat: frequency.into(),
            thinking: true,
            tools: vec!["calculate".into()],
            connections: vec!["folder".into()],
            scheduled: true,
            steps: 23,
            timeout_minutes: 32,
            last: 100,
            policy: Policy {
                format: format.into(),
                step_mode: limit.into(),
                time_mode: "No limit".into(),
                delay_seconds: 0.125,
                context_tokens: 2048,
                upstream: vec!["input".into()],
                agent_contexts: vec!["source".into()],
                sources: vec!["first".into(), "second".into()],
                ..Default::default()
            },
            ..Default::default()
        };
        let store = Store::default();
        let yaml = show(&agent, &store).unwrap();
        let value = read(&yaml, &store).unwrap();
        assert_eq!(
            serde_json::to_value(&agent).unwrap(),
            serde_json::to_value(&value).unwrap()
        );
        assert_ne!(agent.id, value.id);
        assert_eq!(value.last, 0);
        let old = serde_yaml_ng::to_string(&agent).unwrap();
        assert_eq!(show(&read(&old, &store).unwrap(), &store).unwrap(), yaml);
        for invalid in [
            format!("{yaml}id: injected"),
            yaml.replace("think: true", "think: 'false'"),
            yaml.replace("think: true", ""),
            yaml.replace("frequency:", "invalid:"),
            yaml.replace("retryDelayMs: 125", "retryDelayMs: -1"),
        ] {
            assert!(read(&invalid, &store).is_err());
        }
    }
}

#[test]
fn connector_fields_use_scoped_ids_and_keep_older_drafts_readable() {
    let mut store = Store::default();
    store.connections.push(Connection {
        id: "folder".into(),
        folder: ".".into(),
        ..Default::default()
    });
    store.connections.push(Connection {
        id: "video".into(),
        youtube: Some("revision".into()),
        ..Default::default()
    });
    for (key, provider) in [("one", "Gmail"), ("two", "Gmail"), ("three", "Zoho")] {
        store.ext.mail.push(crate::Account {
            id: key.into(),
            provider: provider.into(),
            email: "private@example.invalid".into(),
            ..Default::default()
        });
    }
    let agent = Agent {
        connections: vec!["video".into(), "folder".into()],
        policy: Policy {
            mail: vec!["one".into(), "two".into(), "three".into()],
            ..Default::default()
        },
        ..Default::default()
    };
    let text = show(&agent, &store).unwrap();
    assert!(!text.contains("private@example.invalid"));
    let mut yaml: serde_json::Value = serde_yaml_ng::from_str(&text).unwrap();
    assert_eq!(yaml["connectionIds"], serde_json::json!(["video"]));
    assert_eq!(yaml["fileEndpoints"], serde_json::json!(["folder"]));
    assert_eq!(yaml["connectorAccounts"]["zoho"], "three");
    assert_eq!(read(&text, &store).unwrap().policy.mail, agent.policy.mail);
    for (key, invalid) in [
        (
            "connectorAccounts",
            serde_json::json!({"zoho":"one","gmail":"three"}),
        ),
        (
            "connectorAccounts",
            serde_json::json!({"zoho":"three","gmail":["one","one"]}),
        ),
        ("fileEndpoints", serde_json::json!(["video"])),
        ("connectors", serde_json::json!(["gmail", "zoho"])),
        ("connectionIds", serde_json::json!(["folder"])),
    ] {
        let mut edited = yaml.clone();
        edited[key] = invalid;
        assert!(read(&edited.to_string(), &store).is_err(), "{key}");
    }
    for key in ["connectors", "connectorAccounts", "fileEndpoints"] {
        yaml.as_object_mut().unwrap().remove(key);
    }
    yaml["connectionIds"] = serde_json::json!(agent.connections);
    yaml["workspace"]["mail"] = serde_json::json!(agent.policy.mail);
    let old = read(&yaml.to_string(), &store).unwrap();
    assert_eq!(old.connections, agent.connections);
    assert_eq!(old.policy.mail, agent.policy.mail);
    store.ext.mail.remove(0);
    assert!(read(&text, &store).is_err());
}
