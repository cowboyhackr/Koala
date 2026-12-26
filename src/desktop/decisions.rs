// Keep native tool calls separate from free-form assistant text. All three
// formats go through the same scope checks and the same execution code.
use super::store::*;
use crate::capabilities::tool_schema;
use serde_json::{Value, json};

pub fn configure(body: &mut Value, scope: &Scope, compatible: bool, connections: &[Connection]) {
    if scope.tools.is_empty() {
        return;
    }
    match scope.grants.policy.format.as_str() {
        "Enforced JSON" => {
            if compatible {
                body["response_format"] = json!({"type":"json_object"});
            } else {
                body["format"] = json!("json");
            }
        }
        "Native tools" => {
            let functions: Vec<_> = scope
                .tools
                .iter()
                .map(|key| crate::native_schema::function(key, scope, connections))
                .collect();
            body["tools"] = json!(functions);
            if compatible {
                body["parallel_tool_calls"] = json!(false);
            }
        }
        _ => {}
    }
}
#[derive(Default)]
pub struct Call {
    pub raw: Vec<Value>,
    name: String,
    id: String,
    arguments: String,
    object: Option<Value>,
}
impl Call {
    pub fn push(&mut self, delta: &Value) -> Result<()> {
        if delta.is_null() {
            return Ok(());
        }
        let calls = delta.as_array().ok_or("Invalid tool call array.")?;
        self.raw.push(delta.clone());
        if calls.is_empty() {
            return Ok(());
        }
        if calls.len() != 1 || calls[0]["index"].as_u64().unwrap_or_default() != 0 {
            return Err("Choose one tool at a time.".into());
        }
        let call = &calls[0];
        if let Some(id) = call["id"].as_str() {
            if !self.id.is_empty() && id != self.id {
                return Err("Multiple call identifiers.".into());
            }
            self.id = id.into();
        }
        let function = &call["function"];
        if let Some(s) = function["name"].as_str() {
            self.name.push_str(s);
        }
        match &function["arguments"] {
            Value::Object(_) if self.object.is_none() && self.arguments.is_empty() => {
                self.object = Some(function["arguments"].clone())
            }
            Value::String(s) if self.object.is_none() => self.arguments.push_str(s),
            Value::Null => {}
            _ => return Err("Invalid tool argument fragments.".into()),
        }
        Ok(())
    }
    pub fn finish(&self, compatible: bool) -> Result<Option<Value>> {
        if self
            .raw
            .iter()
            .all(|v| v.as_array().is_some_and(Vec::is_empty))
        {
            return Ok(None);
        }
        if self.name.is_empty() || compatible && self.id.is_empty() {
            return Err("Incomplete tool call.".into());
        }
        let mut args = match &self.object {
            Some(v) => v.clone(),
            None => {
                serde_json::from_str(&self.arguments).map_err(|_| "Invalid native arguments.")?
            }
        };
        if !args.is_object() || args.get("tool").is_some() {
            return Err("Invalid tool arguments.".into());
        }
        args["tool"] = json!(self.name);
        Ok(Some(args))
    }
    pub fn append(&self, messages: &mut Vec<Value>, text: &str, result: &Value, compatible: bool) {
        let args = if compatible {
            json!(self.arguments)
        } else {
            self.object
                .clone()
                .unwrap_or_else(|| serde_json::from_str(&self.arguments).unwrap_or_default())
        };
        let mut call = json!({"type":"function","function":{"name":self.name,"arguments":args}});
        let mut answer = json!({"role":"tool","content":result.to_string()});
        if compatible {
            call["id"] = json!(self.id);
            answer["tool_call_id"] = json!(self.id);
        } else {
            answer["tool_name"] = json!(self.name);
        }
        messages.push(json!({"role":"assistant","content":text,"tool_calls":[call]}));
        messages.push(answer);
    }
}
// A complete tool choice may be followed by redundant closing braces.
// Do not infer missing fields, combine objects or repair partial responses.
pub fn redundant_closers(text: &str) -> Option<(&str, usize)> {
    if !text.starts_with('{')
        || !text
            .strip_suffix('}')
            .is_some_and(|s| s.trim_end().ends_with('}'))
    {
        return None;
    }
    let mut stream = serde_json::Deserializer::from_str(text).into_iter::<Value>();
    let decision = stream.next()?.ok()?;
    let end = stream.byte_offset();
    let mut count = 0;
    for c in text[end..].chars().filter(|c| !c.is_whitespace()) {
        if c != '}' || count == 4 {
            return None;
        }
        count += 1;
    }
    if count == 0
        || decision.get("tool").is_some() == decision.get("toolId").is_some()
        || decision.get("answer").is_some()
        || decision.get("blocked").is_some()
    {
        return None;
    }
    let clean = &text[..end];
    if !unique_fields(clean, &decision) {
        return None;
    }
    enforce_value(&decision).ok()?;
    Some((clean, count))
}
pub fn unique_fields(clean: &str, decision: &Value) -> bool {
    // serde_json keeps the last occurrence of a repeated field. A
    // correction must not choose between conflicting tools or arguments.
    // In valid JSON each unquoted colon must survive as one object field.
    fn fields(value: &Value) -> usize {
        match value {
            Value::Object(m) => m.len() + m.values().map(fields).sum::<usize>(),
            Value::Array(a) => a.iter().map(fields).sum(),
            _ => 0,
        }
    }
    let mut quoted = false;
    let mut bytes = clean.bytes();
    let mut separators = 0;
    while let Some(b) = bytes.next() {
        match b {
            b'\\' if quoted => {
                bytes.next();
            }
            b'"' => quoted = !quoted,
            b':' if !quoted => separators += 1,
            _ => {}
        }
    }
    separators == fields(decision)
}
pub fn enforced(text: &str) -> Result<Option<String>> {
    let response: Value = serde_json::from_str(text).map_err(|_| "Expected a JSON decision.")?;
    enforce_value(&response)
}
pub fn enforce_value(response: &Value) -> Result<Option<String>> {
    if envelope(response)
        && response
            .as_object()
            .is_some_and(|o| o.keys().all(|k| matches!(k.as_str(), "toolId" | "input")))
    {
        return Ok(None);
    }
    if envelope(response) {
        return Err("Expected one tool action or one answer.".into());
    }
    match (response.get("tool"), response.get("answer")) {
        (Some(Value::String(k)), None) if !k.is_empty() => Ok(None),
        (None, Some(Value::String(s)))
            if !s.trim().is_empty() && response.as_object().is_some_and(|m| m.len() == 1) =>
        {
            Ok(Some(s.clone()))
        }
        _ => Err("Expected one tool action or one answer.".into()),
    }
}

// A legacy model decision carries the catalog ID and one input. Only
// resolve IDs saved in this request. All execution still uses the native
// action validators, including the selected connection and file policy.
pub fn envelope(v: &Value) -> bool {
    v.get("toolId").is_some() && v.get("tool").is_none()
}
pub fn normalize(v: &mut Value, scope: &Scope) -> Result<()> {
    if !envelope(v) {
        if v.get("answer").is_some() || v.get("toolId").is_some() && v["tool"] != "run_progress" {
            return Err("Choose exactly one tool or one answer.".into());
        }
        return crate::project_files::normalize(v, scope);
    }
    let id = v["toolId"]
        .as_str()
        .filter(|s| !s.is_empty())
        .ok_or("Missing tool ID.")?;
    if v.as_object()
        .is_none_or(|o| o.keys().any(|k| !matches!(k.as_str(), "toolId" | "input")))
    {
        return Err("Choose a single tool ID and input.".into());
    }
    let key = scope.grants.tool_ids.get(id).map_or(id, String::as_str);
    if !scope.tools.iter().any(|t| t == key) {
        return Err("Tool not authorized.".into());
    }
    let input = v.get("input");
    let mut action = json!({"tool":key});
    if scope.grants.commands.iter().any(|d| d.id == key) {
        if let Some(input) = input {
            action["input"] = input.clone()
        }
    } else if let Some(Value::Object(fields)) = input {
        let schema = tool_schema(key, scope);
        for (field, value) in fields {
            let field = if field == "connectionId" && schema.get("connection").is_some() {
                "connection"
            } else {
                field.as_str()
            };
            if matches!(field, "tool" | "description" | "accounts")
                || schema.get(field).is_none()
                || action.get(field).is_some()
            {
                return Err("Unexpected tool input field.".into());
            }
            action[field] = value.clone()
        }
    } else if let Some(Value::String(text)) = input {
        let field = match key {
            "save_page" if !scope.grants.policy.private_tree => "instructions",
            "search" => "query",
            "read_sources" | "fab_lab" => "input",
            "open_page" | "webcrawler" => "url",
            "email_processor" => "text",
            _ => return Err("Supply the fields in the tool schema.".into()),
        };
        action[field] = json!(text);
    } else {
        return Err("Missing tool input.".into());
    }
    crate::project_files::normalize(&mut action, scope)?;
    *v = action;
    Ok(())
}

#[test]
fn only_a_complete_tool_object_can_drop_up_to_four_closers() {
    let valid = json!({"tool":"calculate","expression":"2+2","note":"quoted \" }"}).to_string();
    for n in 1..=4 {
        let s = format!("{valid}{}", " }".repeat(n));
        assert_eq!(redundant_closers(&s), Some((valid.as_str(), n)));
    }
    for s in [
        valid.clone(),
        format!("{valid}{}", "}".repeat(5)),
        format!("{valid}{valid}"),
        format!("{valid} explained"),
        r#"{"tool":"calculate""#.into(),
        r#"{"answer":"text"}}"#.into(),
        r#"{"toolId":"one","tool":"other"}}"#.into(),
        r#"{"tool":"one","t\u006fol":"other"}}"#.into(),
        r#"{"toolId":"one","input":{"list":[{"q":"a","q":"b"}]}}}"#.into(),
        r#"{"tool":"unknown","answer":"no"}}"#.into(),
    ] {
        assert!(redundant_closers(&s).is_none());
    }
    let unknown = r#"{"toolId":"unknown"}}"#;
    let mut v = serde_json::from_str(redundant_closers(unknown).unwrap().0).unwrap();
    assert!(normalize(&mut v, &Scope::default()).is_err());
}
