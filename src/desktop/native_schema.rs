// Build generation hints from the same per-request grants as the inspector.
// Execution, path resolution and review still validate the complete model call.
use crate::{
    capabilities::tool_schema,
    store::{Connection, Scope},
};
use serde_json::{Value, json};

pub fn proposal_fields(fields: &mut Value, scope: &Scope) {
    let mut record = json!({});
    for c in &scope.grants.contexts {
        if c.archived
            || !c.family()
            || !crate::contexts::permits(&scope.grants.policy, &c.id, "propose")
        {
            continue;
        }
        record["id"] = json!("lowercase record ID");
        if c.kind == "people" {
            record["name"] = json!("person name");
            for k in ["birth", "death"] {
                record[k] = json!("optional YYYY or YYYY-MM-DD");
            }
        } else {
            record["subject"] = json!("existing person ID");
            record["role"] = json!("parent, spouse or sibling");
            record["object"] = json!("another existing person ID");
        }
    }
    if record.get("id").is_some() {
        fields["record"] = record;
        fields["evidence"] = json!([{"versionId":1,"offset":0,"quote":"exact quotation of at least 12 characters","original":true}]);
    }
}

fn property(v: &Value) -> Value {
    if let Some(obj) = v.as_object() {
        let props: serde_json::Map<_, _> =
            obj.iter().map(|(k, v)| (k.clone(), property(v))).collect();
        json!({"type":"object","properties":props,"additionalProperties":false})
    } else if v.is_array() {
        json!({"type":"array","items":property(&v[0])})
    } else if v.is_boolean() {
        json!({"type":"boolean"})
    } else if v.is_number() {
        json!({"type":"integer","minimum":0})
    } else {
        json!({"type":"string","description":v})
    }
}
fn choices<'a>(fields: &mut Value, name: &str, values: impl IntoIterator<Item = &'a str>) {
    if let Some(p) = fields.get_mut(name) {
        let mut values: Vec<_> = values.into_iter().filter(|s| !s.is_empty()).collect();
        values.sort_unstable();
        values.dedup();
        if !values.is_empty() {
            p["enum"] = json!(values);
        }
    }
}
fn connections_for(key: &str, scope: &Scope, all: &[Connection], fields: &mut Value) {
    let granted = || all.iter().filter(|c| scope.connections.contains(&c.id));
    let checks = |c: &Connection| c.check_parent(all, &scope.connections).is_some();
    let release = |c: &Connection| {
        (c.repository.is_none() || scope.tools.iter().any(|k| k == "project_checks"))
            && c.release_grant(all, &scope.connections).is_ok()
    };
    if fields.get("connection").is_some() {
        choices(
            fields,
            "connection",
            granted()
                .filter(|c| match key {
                    "repository_release" => release(c),
                    "save_page" => c.draft_pages && release(c),
                    "project_checks" => checks(c) || c.folder_connection() && !c.check.is_empty(),
                    "code" => {
                        c.folder_connection() && c.writable && !scope.grants.managed.contains(&c.id)
                    }
                    _ => c.folder_connection(),
                })
                .map(|c| c.id.as_str()),
        );
    }
    match key {
        "project_checks" => choices(
            fields,
            "commandId",
            granted()
                .filter(|c| checks(c))
                .filter_map(|c| c.execution.as_ref())
                .flat_map(|e| &e.commands)
                .map(|c| c.id.as_str()),
        ),
        "site_publishing" => {
            choices(
                fields,
                "connectionId",
                granted()
                    .filter(|c| c.pages.is_some())
                    .map(|c| c.id.as_str()),
            );
            choices(
                &mut fields["source"]["properties"],
                "connectionId",
                granted()
                    .filter(|c| c.folder_connection())
                    .map(|c| c.id.as_str()),
            );
            fields["source"]["required"] = json!(["connectionId", "path"]);
        }
        "youtube" => choices(
            fields,
            "connectionId",
            granted()
                .filter(|c| c.youtube.is_some())
                .map(|c| c.id.as_str()),
        ),
        _ => {}
    }
}
pub fn function(key: &str, scope: &Scope, all: &[Connection]) -> Value {
    let schema = tool_schema(key, scope);
    let mut fields = json!({});
    for (field, value) in schema.as_object().into_iter().flatten() {
        if matches!(field.as_str(), "tool" | "description" | "accounts") {
            continue;
        }
        fields[field] = match field.as_str() {
            "steps"
                if matches!(
                    key,
                    "browser_checks" | "save_page" | "code" | "local_preview"
                ) =>
            {
                crate::browser_checks::schema(value)
            }
            "ids" if key == "read_mail" => {
                json!({"type":"array","items":property(&value[0]),"minItems":1,"maxItems":25,"uniqueItems":true})
            }
            "sheet" if key == "census_reader" => {
                json!({"type":"integer","minimum":1,"maximum":9999,"default":2})
            }
            "state" if key == "census_reader" => {
                json!({"type":"string","pattern":"^[A-Za-z]{2}$","description":value})
            }
            "district" if key == "census_reader" => {
                json!({"type":"string","pattern":"^[0-9]{1,4}-[0-9A-Za-z-]{1,12}$","description":value})
            }
            "delta" => json!({"type":"integer","minimum":-3000,"maximum":3000}),
            _ => property(value),
        };
    }
    connections_for(key, scope, all, &mut fields);
    let g = &scope.grants;
    let required: &[&str] = match key {
        "context_record" => {
            choices(
                &mut fields,
                "context",
                g.contexts
                    .iter()
                    .filter(|c| !c.archived)
                    .map(|c| c.id.as_str()),
            );
            if let Some(e) = fields.get_mut("evidence") {
                e["minItems"] = json!(2);
                e["maxItems"] = json!(10);
                e["items"]["required"] = json!(["versionId", "quote"]);
                e["items"]["properties"]["versionId"]["minimum"] = json!(1);
                e["items"]["properties"]["quote"]["minLength"] = json!(12);
                let rec = &mut fields["record"];
                let props = &mut rec["properties"];
                choices(props, "role", ["parent", "spouse", "sibling"]);
                rec["required"] = if props.get("role").is_none() {
                    json!(["id", "name"])
                } else if props.get("name").is_none() {
                    json!(["id", "subject", "role", "object"])
                } else {
                    json!(["id"])
                };
            }
            &["context", "action", "revision"]
        }
        "project_files" => {
            choices(
                &mut fields,
                "action",
                ["list", "read", "search", "mkdir", "create", "patch"],
            );
            &["connection", "action"]
        }
        "project_checks" => {
            choices(&mut fields, "action", ["run", "log", "status", "cancel"]);
            &["connection", "action"]
        }
        "repository_release" => &["connection", "action"],
        "search_engine" => {
            choices(
                &mut fields,
                "engine",
                g.engines.iter().map(|e| e.name.as_str()),
            );
            &["engine", "query"]
        }
        "search" | "research" => &["query"],
        "list_files" => &["connection"],
        "read_file" => &["connection", "path"],
        "site_publishing" | "youtube" => &["action", "connectionId"],
        "read_mail" | "search_mail" => {
            choices(&mut fields, "account", g.mail.iter().map(|a| a.id.as_str()));
            &["account"]
        }
        "save_page" if g.update_page.is_some() => {
            fields["edits"]["items"]["required"] = json!(["find", "replace"]);
            fields["edits"]["minItems"] = json!(1);
            fields["edits"]["maxItems"] = json!(16);
            &["title", "edits"]
        }
        "save_page" if g.policy.private_tree => {
            choices(&mut fields, "action", ["familyPreview"]);
            choices(&mut fields, "theme", ["forest", "indigo", "clay"]);
            &["action", "theme"]
        }
        "census_reader" => {
            choices(&mut fields, "action", ["districts", "read"]);
            &[]
        }
        "computer" => {
            choices(
                &mut fields,
                "action",
                ["inspect", "press", "scroll", "fill"],
            );
            choices(&mut fields, "direction", ["up", "down"]);
            fields["ref"]["minimum"] = json!(1);
            fields["ref"]["description"] =
                json!("A current control reference for press, fill or scroll. Omit for inspect.");
            fields["offset"]["maximum"] = json!(1000);
            fields["value"]["maxLength"] = json!(240);
            &["action"]
        }
        "calculate" => &["expression"],
        "open_page" | "webcrawler" => &["url"],
        "research_plan" | "run_progress" | "hyper_web_crawler" | "research_browser" => &["action"],
        _ => &[],
    };
    let description = schema["description"].as_str().unwrap_or("Authorized tool");
    let mut params = json!({"type":"object","properties":fields,"additionalProperties":false});
    if !required.is_empty() {
        params["required"] = json!(required);
    }
    json!({"type":"function","function":{"name":key,"description":description,"parameters":params}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decisions::{Call, normalize};
    #[test]
    fn computer_controls_use_the_same_fields_for_native_and_catalog_decisions() {
        let mut scope = Scope::default();
        scope.tools.push("computer".into());
        scope
            .grants
            .tool_ids
            .insert("builtin-computer-use".into(), "computer".into());
        let schema = function("computer", &scope, &[]);
        let props = &schema["function"]["parameters"]["properties"];
        assert_eq!(props["ref"]["minimum"], 1);
        assert!(props.get("token").is_none());
        for args in [
            json!({"action":"inspect","app":"org.example.notes","offset":20}),
            json!({"action":"fill","ref":42,"value":"Notes"}),
            json!({"action":"scroll","ref":6,"direction":"up"}),
            json!({"action":"press","ref":4}),
        ] {
            assert!(
                args.as_object()
                    .unwrap()
                    .keys()
                    .all(|k| props.get(k).is_some())
            );
            let mut direct = json!({"toolId":"builtin-computer-use","input":args});
            normalize(&mut direct, &scope).unwrap();
            for compatible in [false, true] {
                let mut call = Call::default();
                let arguments = if compatible {
                    json!(args.to_string())
                } else {
                    args.clone()
                };
                call.push(
                    &json!([{"id":"entry","function":{"name":"computer","arguments":arguments}}]),
                )
                .unwrap();
                assert_eq!(call.finish(compatible).unwrap().unwrap(), direct);
            }
        }
    }
    #[test]
    fn census_lookup_is_the_same_model_decision_for_both_protocols() {
        let mut scope = Scope::default();
        scope.tools.push("census_reader".into());
        let f = function("census_reader", &scope, &[]);
        let fields = &f["function"]["parameters"]["properties"];
        assert_eq!(fields["sheet"]["maximum"], 9999);
        assert_eq!(fields["action"]["enum"], json!(["districts", "read"]));
        for args in [
            json!({"action":"districts","state":"AA","place":"Lake Town"}),
            json!({"action":"read","state":"AA","district":"1-2","sheet":9}),
        ] {
            let mut direct = json!({"toolId":"census_reader","input":args});
            normalize(&mut direct, &scope).unwrap();
            for compatible in [false, true] {
                let mut call = Call::default();
                let arguments = if compatible {
                    json!(args.to_string())
                } else {
                    args.clone()
                };
                call.push(&json!([{"id":"record","function":{"name":"census_reader","arguments":arguments}}])).unwrap();
                assert_eq!(call.finish(compatible).unwrap().unwrap(), direct);
            }
        }
    }
    #[test]
    fn nested_evidence_survives_each_model_protocol_but_needs_review() {
        let (mut s, expected) = crate::family_context::fixture();
        let mut scope = s.scoped(&s.chats[0]).unwrap();
        let mut args = expected.clone();
        args.as_object_mut().unwrap().remove("tool");
        let f = function("context_record", &scope, &[]);
        let props = &f["function"]["parameters"]["properties"];
        assert_eq!(
            props["evidence"]["items"]["properties"]["original"]["type"],
            "boolean"
        );
        assert_eq!(
            props["evidence"]["items"]["properties"]["versionId"]["minimum"],
            1
        );
        assert_eq!(
            props["record"]["properties"]["role"]["enum"],
            json!(["parent", "sibling", "spouse"])
        );
        for compatible in [false, true] {
            let mut call = Call::default();
            let arguments = if compatible {
                json!(args.to_string())
            } else {
                args.clone()
            };
            call.push(
                &json!([{"id":"one","function":{"name":"context_record","arguments":arguments}}]),
            )
            .unwrap();
            assert_eq!(call.finish(compatible).unwrap().unwrap(), expected);
        }
        let mut envelope = json!({"toolId":"context_record","input":args});
        let mut direct = envelope.clone();
        normalize(&mut direct, &scope).unwrap();
        assert_eq!(direct, expected);
        let id = s.current.clone();
        assert!(s.context_action(&id, &direct).unwrap()["proposal"].is_string());
        assert_eq!(s.ext.contexts[0].text, "[]");
        scope.grants.policy.contexts.clear();
        assert!(normalize(&mut envelope, &scope).is_err());
        assert!(crate::contexts::direct(&scope, &expected).is_err());
        let f = function("context_record", &scope, &[]);
        let props = &f["function"]["parameters"]["properties"];
        for k in ["record", "evidence"] {
            assert!(props.get(k).is_none());
        }
    }

    #[test]
    fn connection_and_command_choices_stay_inside_the_project() {
        let folder = |key: &str| Connection {
            id: key.into(),
            folder: "/example".into(),
            ..Default::default()
        };
        let echo = if cfg!(windows) {
            r"C:\Tools\echo.exe"
        } else {
            "/bin/echo"
        };
        let exec = |id: &str, key: &str, cmd: &str| Connection {
            id: id.into(),
            execution: Some(crate::execution::Execution {
                files: key.into(),
                commands: vec![crate::execution::Command {
                    id: cmd.into(),
                    executable: echo.into(),
                    args: vec![],
                    timeout: 60,
                    outputs: vec![],
                }],
            }),
            ..Default::default()
        };
        let all = [
            folder("notes"),
            folder("other"),
            exec("verify", "notes", "check"),
            exec("private", "other", "secret-command"),
            exec("orphan", "other", "blocked"),
        ];
        let mut scope = Scope {
            connections: vec!["notes".into(), "verify".into(), "orphan".into()],
            tools: vec!["project_files".into(), "project_checks".into()],
            ..Default::default()
        };
        scope.grants.policy.format = "Native tools".into();
        let mut body = json!({});
        crate::decisions::configure(&mut body, &scope, true, &all);
        let params = |i: usize| &body["tools"][i]["function"]["parameters"];
        assert_eq!(
            params(0)["properties"]["connection"]["enum"],
            json!(["notes"])
        );
        assert_eq!(params(0)["required"], json!(["connection", "action"]));
        assert_eq!(
            params(1)["properties"]["connection"]["enum"],
            json!(["verify"])
        );
        assert_eq!(
            params(1)["properties"]["commandId"]["enum"],
            json!(["check"])
        );
        for token in ["secret-command", "blocked", echo, "/example"] {
            assert!(!body.to_string().contains(token));
        }
        let invalid = json!({"tool":"project_files","connection":"other","action":"list"});
        assert!(crate::engine::tool(&scope, &all, &invalid, "owner").is_err());
    }
}
