//! Corrections go to the same model with the original task and grants.
//! An invalid response is evidence only. Do not select a replacement tool.
use crate::{
    decisions,
    store::{Result, Scope},
};
use serde_json::{Value, json};
use std::collections::HashSet;

#[derive(Default)]
pub(super) struct Attempts(HashSet<String>);
impl Attempts {
    pub fn record(
        &mut self,
        text: &str,
        used: &mut u32,
        limit: u32,
        available: bool,
    ) -> Option<u32> {
        if !available || *used >= limit {
            return None;
        }
        if *used == 0 {
            self.0.clear();
        }
        if !self.0.insert(crate::engine::version(text)) {
            return None;
        }
        *used += 1;
        Some(*used)
    }
}
pub(super) struct Problem {
    pub reason: String,
    contract: Option<Value>,
}
impl Problem {
    fn format(reason: String) -> Self {
        Self {
            reason,
            contract: None,
        }
    }
    pub fn event(&self, attempt: Option<u32>) -> Value {
        json!({"purpose":"decision-validation","rejected":true,"error":self.reason,
            "failure":{"source":"decision","reason":self.reason},
            "correction":attempt.is_some(),"attempt":attempt})
    }
    pub fn append(&self, body: &mut Value, answer: &str) -> Result<()> {
        let mut prompt = format!(
            "The last model decision was invalid. No tool ran. {} Return one valid JSON decision using only the tools and permissions already listed, or give the final answer as {{\"answer\":\"...\"}}. Do not repeat the invalid decision.",
            self.reason
        );
        if let Some(contract) = &self.contract {
            prompt.push_str(&format!("\nSelected tool input contract: {contract}"));
        }
        let messages = body["messages"].as_array_mut().ok_or("Missing messages.")?;
        messages.push(json!({"role":"assistant","content":answer}));
        messages.push(json!({"role":"user","content":prompt}));
        Ok(())
    }
}
pub(super) fn validate(
    scope: &Scope,
    text: &str,
    parsed: Option<&Value>,
    strict: bool,
) -> Option<Problem> {
    if !strict
        && !(text.starts_with('{') && (text.contains("\"tool\"") || text.contains("\"toolId\"")))
    {
        return None;
    }
    let Some(action) = parsed else {
        return Some(Problem::format(
            if strict {
                "Expected a JSON decision."
            } else {
                "Invalid model action."
            }
            .into(),
        ));
    };
    if !decisions::unique_fields(text, action) {
        return Some(Problem::format("Use each JSON field only once.".into()));
    }
    if strict && let Err(reason) = decisions::enforce_value(action) {
        return Some(Problem::format(reason));
    }
    let key = if decisions::envelope(action) {
        let id = action["toolId"].as_str()?;
        scope.grants.tool_ids.get(id).map_or(id, String::as_str)
    } else {
        action["tool"].as_str()?
    };
    if !scope.tools.iter().any(|k| k == key) {
        return None;
    }
    let contract = || {
        let mut schema = crate::capabilities::tool_schema(key, scope);
        // Repeat only argument information, not the command, instructions,
        // account list or connection details.
        if let Some(m) = schema.as_object_mut() {
            m.remove("description");
            m.remove("accounts");
        }
        Some(schema)
    };
    if let Some(def) = scope.grants.commands.iter().find(|d| d.id == key) {
        if let Err(reason) = crate::fabrication::stdin(&def.input_type, action.get("input")) {
            return Some(Problem {
                reason,
                contract: contract(),
            });
        }
    } else if decisions::envelope(action) {
        let mut check = action.clone();
        if let Err(reason) = decisions::normalize(&mut check, scope)
            && matches!(
                reason.as_str(),
                "Supply the fields in the tool schema."
                    | "Unexpected tool input field."
                    | "Missing tool input."
            )
        {
            return Some(Problem {
                reason,
                contract: contract(),
            });
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capabilities::Definition,
        engine::{Event, Task},
        tests::answer_fixture,
    };
    fn fixture() -> Scope {
        let mut scope = Scope {
            tools: vec!["example".into(), "calculate".into()],
            steps: 1,
            minutes: 1,
            ..Default::default()
        };
        scope.grants.commands.push(Definition {
            id: "example".into(),
            input_type: "integer".into(),
            description: "PRIVATE".into(),
            command: "PRIVATE".into(),
            ..Default::default()
        });
        scope
    }
    #[test]
    fn distinct_decision_errors_reach_the_selected_model_without_tool_receipts() {
        for chat in [false, true] {
            let mut scope = fixture();
            if chat {
                scope.grants.chat_retry = Some(Default::default());
            } else {
                scope.grants.policy.format = "Enforced JSON".into();
                scope.grants.policy.repairs = 2;
            }
            let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
            let server = format!("http://{}", listener.local_addr().unwrap());
            let scripted = std::thread::spawn(move || {
                for (i, text) in [
                    r#"{"toolId":"example","input":}"#,
                    r#"{"toolId":"example","input":"wrong"}"#,
                    r#"{"toolId":"calculate","input":{"expression":"3+4"}}"#,
                    r#"{"answer":"Seven."}"#,
                ]
                .into_iter()
                .enumerate()
                {
                    answer_fixture(&listener, |body| {
                        assert_eq!(body["model"], "selected");
                        assert_eq!(body["messages"][0]["content"], "Add.");
                        let last = body["messages"].as_array().unwrap().last().unwrap()["content"]
                            .as_str()
                            .unwrap();
                        assert!(!last.contains("PRIVATE"));
                        match i {
                            1 => assert!(last.contains("No tool ran")),
                            2 => assert!(
                                last.contains("Selected tool input contract")
                                    && last.contains("integer")
                            ),
                            3 => assert!(last.contains("7")),
                            _ => {}
                        }
                        text.into()
                    });
                }
            });
            let (tx, rx) = async_channel::unbounded();
            let task = Task {
                server,
                body: json!({"model":"selected","messages":[{"role":"user","content":"Add."}]}),
                scope,
                connections: vec![],
                owner: "example".into(),
                paused: Default::default(),
            };
            task.run(&tx, Default::default()).unwrap();
            scripted.join().unwrap();
            let (mut problems, mut calls, mut responses, mut requests) = (0, 0, 0, 0);
            let mut answer = None;
            while let Ok(e) = rx.try_recv() {
                match e {
                    Event::Tool(receipt, _) => {
                        assert_eq!(receipt["action"]["tool"], "calculate");
                        calls += 1;
                    }
                    Event::Response(..) => responses += 1,
                    Event::Request(_) | Event::ChatRequest(..) => requests += 1,
                    Event::Decision(v) if v["rejected"] == true => {
                        assert_eq!(v["correction"], true);
                        assert!(v["error"].is_string());
                        problems += 1;
                    }
                    Event::Final(text) => answer = Some(text),
                    _ => {}
                }
            }
            assert_eq!((problems, calls, responses, requests), (2, 1, 4, 4));
            assert_eq!(answer.as_deref(), Some("Seven."));
        }
    }
    #[test]
    fn repeat_and_budget_limits_fail_closed_and_do_not_rewrite_permissions() {
        let scope = fixture();
        let mut attempts = Attempts::default();
        let mut used = 0;
        for (s, limit, room, result) in [
            ("bad", 0, true, None),
            ("bad", 2, true, Some(1)),
            ("bad", 2, true, None),
            ("other", 2, false, None),
            ("other", 2, true, Some(2)),
            ("third", 2, true, None),
        ] {
            assert_eq!(attempts.record(s, &mut used, limit, room), result);
        }
        let validate = |scope: &Scope, s: &str, strict| {
            validate(
                scope,
                s,
                serde_json::from_str::<Value>(s).ok().as_ref(),
                strict,
            )
        };
        assert!(
            validate(
                &scope,
                r#"{"tool":"calculate","tool":"example","input":1}"#,
                false
            )
            .is_some()
        );
        let denied = r#"{"toolId":"other","input":"wrong"}"#;
        assert!(validate(&scope, denied, true).is_none());
        let mut v = serde_json::from_str(denied).unwrap();
        assert!(decisions::normalize(&mut v, &scope).is_err());
        assert!(validate(&scope, r#"{"toolId":"example","input":7}"#, true).is_none());
        assert!(validate(&scope, "plain answer", false).is_none());
    }
}
