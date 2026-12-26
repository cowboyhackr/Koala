use crate::store::*;

impl Chat {
    pub fn pending_browser_message(&self) -> bool {
        self.request_history()
            .next_back()
            .is_some_and(|m| m.role == "user" && m.from_browser)
    }
    pub fn run_model<'a>(&'a self, m: &'a Message) -> Option<&'a str> {
        if !m.model.is_empty() {
            return Some(&m.model);
        }
        let [start, end] = m.event_range?;
        let mut selected = None;
        let mut pending = None;
        for e in self.events.get(start..end)? {
            if let Some(body) = e.get("request") {
                pending = body["model"].as_str().filter(|s| !s.is_empty());
            }
            if e.get("response").is_some() {
                let model = pending.take();
                if e["response"].is_string()
                    && e.get("purpose").is_none()
                    && e["assessment"] != true
                {
                    selected = model;
                }
            }
        }
        selected
    }
    pub fn can_retry(&self, index: usize) -> bool {
        self.agent.is_empty()
            && index >= self.context_start.unwrap_or_default()
            && self
                .messages
                .get(index)
                .is_some_and(|m| m.role == "user" && !m.content.trim().is_empty())
    }
    pub fn failed_question(&self) -> Option<usize> {
        let index = self.messages.len().checked_sub(2)?;
        let response = &self.messages[index + 1];
        (response.role == "assistant"
            && response.incomplete
            && !response.saved_error.is_empty()
            && self.can_retry(index)
            && !self.messages[index].incomplete)
            .then_some(index)
    }
    pub fn retries_failure(&self, index: usize) -> bool {
        self.failed_question() == Some(index)
            || (!self.error.is_empty()
                && self.messages.len().checked_sub(1) == Some(index)
                && self.can_retry(index))
    }
    pub fn prepare_reply(&mut self) {
        // Only retire a partial answer once its replacement can start. Keep
        // the failed exchange in the inspector, even if the retry succeeds.
        if self.failed_question().is_some() {
            self.messages.pop();
        }
        self.error.clear();
    }
    pub fn repeat_message(&mut self, index: usize) -> Result<()> {
        if !self.can_retry(index) {
            return Err("Choose a message from the current project.".into());
        }
        if self.retries_failure(index) {
            // Keep the failed user message in place. Before dispatch the
            // saved request is checked against the current project and grants.
            return Ok(());
        }
        let mut repeated = Message::new("user", self.messages[index].content.clone());
        repeated.from_browser = self.messages[index].from_browser;
        self.messages.push(repeated);
        self.updated = now();
        self.error.clear();
        Ok(())
    }
    pub fn timing(&self, m: &Message, details: bool) -> String {
        let seconds = m.duration_ms as f64 / 1000.;
        if m.duration_ms == 0 {
            return "Time not recorded".into();
        }
        let duration = if m.duration_ms < 10 {
            "<0.01".to_string()
        } else {
            format!("{seconds:.2}")
                .trim_end_matches('0')
                .trim_end_matches('.')
                .to_string()
        };
        let label = format!("Answered in {duration} s");
        if details {
            return label;
        }
        let average = |output: u64| {
            format!(
                "{label} · {} tokens/s avg",
                crate::response_metrics::speed(output as f64 / seconds)
            )
        };
        if let Some(output) = m.output_tokens {
            return average(output);
        }
        let Some([from, to]) = m.event_range else {
            return label;
        };
        let Some(events) = self.events.get(from..to) else {
            return label;
        };
        let calls = crate::exchanges::inspector(events);
        let mut usage = calls.iter().filter(|t| t.model()).peekable();
        if usage.peek().is_none() {
            return label;
        }
        let total = usage.try_fold(0u64, |n, t| n.checked_add(t.usage()?["output"].as_u64()?));
        if let Some(n) = total {
            average(n)
        } else {
            label
        }
    }
}

#[test]
fn retry_preserves_draft_history_and_scope() {
    let mut chat = Chat {
        draft: "work in progress".into(),
        context_start: Some(1),
        messages: vec![
            Message::new("user", "earlier project".into()),
            Message::new("user", "review".into()),
            Message::new("assistant", "answer".into()),
            Message::new("user", "failed turn".into()),
        ],
        error: "Stopped".into(),
        ..Default::default()
    };
    for index in [0, 2, 4] {
        assert!(chat.repeat_message(index).is_err());
    }
    chat.repeat_message(3).unwrap();
    assert_eq!(chat.messages.len(), 4);
    chat.repeat_message(1).unwrap();
    assert_eq!(chat.messages.len(), 5);
    assert_eq!(chat.messages.last().unwrap().content, "review");
    assert_eq!(chat.draft, "work in progress");
    assert_eq!(chat.active_history().len(), 4);
    chat.agent = "agent".into();
    assert!(chat.repeat_message(1).is_err());
}

#[test]
fn timing_excludes_other_turns_and_incomplete_usage() {
    use serde_json::json;
    let chat = Chat {
        events: vec![
            json!({"usage":{"output":99}}),
            json!({"request":{}}),
            json!({"usage":{"input":8,"fresh":4,"output":10}}),
            json!({"request":{}}),
            json!({"usage":{"input":2,"fresh":1,"output":2}}),
            json!({"request":{}}),
        ],
        ..Default::default()
    };
    let mut reply = Message {
        event_range: Some([1, 5]),
        duration_ms: 2000,
        ..Default::default()
    };
    assert_eq!(
        chat.timing(&reply, false),
        "Answered in 2 s · 6 tokens/s avg"
    );
    assert_eq!(chat.timing(&reply, true), "Answered in 2 s");
    reply.event_range = Some([1, 6]);
    assert_eq!(chat.timing(&reply, true), "Answered in 2 s");
}

#[test]
fn run_labels_use_only_the_saved_turn_and_skip_assessment() {
    use serde_json::json;
    let mut c = Chat {
        agent: "test".into(),
        run_task: "Earlier instructions".into(),
        events: vec![
            json!({"request":{"model":"previous"}}),
            json!({"response":"earlier"}),
            json!({"request":{"model":"first"}}),
            json!({"response":"choose"}),
            json!({"request":{"model":"final"}}),
            json!({"response":"answer"}),
            json!({"request":{"model":"review"}}),
            json!({"response":"check","purpose":"assessment"}),
        ],
        ..Default::default()
    };
    let mut m = Message::new("assistant", "answer".into());
    assert_eq!(c.run_model(&m), None);
    m.event_range = Some([2, 8]);
    assert_eq!(c.run_model(&m), Some("final"));
    c.events[4]["request"] = json!({});
    assert_eq!(c.run_model(&m), None);
    m.event_range = Some([2, 9]);
    assert_eq!(c.run_model(&m), None);
    let mut data = Store::default();
    data.agents.push(
        Agent {
            id: c.agent.clone(),
            name: "Test".into(),
            instructions: "Current instructions".into(),
            ..Default::default()
        }
        .into(),
    );
    c.messages.push(Message::new("user", "Continue".into()));
    let request = data.request(&c).unwrap().to_string();
    assert!(request.contains("Current instructions") && !request.contains("Earlier instructions"));
}

/// Reconstruct only completed mail exchanges in this message's saved tool range.
/// These rows never enter the conversation, summary or subsequent requests.
pub(super) fn mail_exchanges<'a>(c: &'a Chat, m: &Message) -> Vec<(Message, Message, &'a str)> {
    if c.agent.is_empty() || m.role != "assistant" {
        return vec![];
    }
    let Some([start, end]) = m.event_range else {
        return vec![];
    };
    let Some(events) = c.events.get(start..end) else {
        return vec![];
    };
    let mut questions = std::collections::HashMap::new();
    let mut result = Vec::new();
    for e in events {
        if e.get("error").is_some()
            || e.get("agent").is_some_and(|owner| owner != &c.agent)
            || e.get("scope").is_some_and(|s| s != "agent")
        {
            continue;
        }
        if let Some((key, text)) = crate::mail::question(&e["action"], &e["result"]) {
            let read = (text, e["recordedAt"].as_i64().unwrap_or_default());
            questions
                .entry(key)
                .and_modify(|previous: &mut Option<(&str, i64)>| {
                    if previous.is_some_and(|(body, _)| body != text) {
                        *previous = None;
                    }
                })
                .or_insert(Some(read));
        }
        let a = &e["mailThread"];
        let Some(key) = a["key"].as_str() else {
            continue;
        };
        let Some(answer) = a["answer"].as_str().filter(|s| !s.trim().is_empty()) else {
            continue;
        };
        let Some(Some((body, at))) = questions.remove(key) else {
            continue;
        };
        result.push((
            Message {
                role: "user".into(),
                content: body.into(),
                time: at,
                ..Default::default()
            },
            Message {
                role: "assistant".into(),
                content: answer.into(),
                time: a["recordedAt"].as_i64().unwrap_or_default(),
                duration_ms: (a["seconds"].as_f64().unwrap_or_default() * 1000.).round() as u64,
                ..Default::default()
            },
            a["model"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or("Model"),
        ));
    }
    result
}

#[test]
fn inbox_pairs_are_display_only_and_require_the_same_run_turn_and_checkpoint() {
    use serde_json::json;
    let mut c = Chat {
        agent: "demo".into(),
        events: vec![
            json!({"action":{"tool":"read_mail"},"result":{"checkpoint":"earlier","subject":"Chat","body":"Old"}}),
            json!({"action":{"tool":"read_mail"},"result":{"checkpoint":"first","subject":"Chat","body":"A"},"recordedAt":10}),
            json!({"action":{"tool":"read_mail"},"result":{"checkpoint":"second","subject":"Chat","body":"B","truncated":true}}),
            json!({"mailThread":{"key":"second","answer":"Incomplete"}}),
            json!({"mailThread":{"key":"earlier","answer":"Old answer"}}),
            json!({"mailThread":{"key":"first","answer":"Reply","model":"local","seconds":2.5,"recordedAt":14}}),
            json!({"mailThread":{"key":"first","answer":"Duplicate"}}),
        ],
        ..Default::default()
    };
    let m = Message {
        role: "assistant".into(),
        event_range: Some([1, 7]),
        ..Default::default()
    };
    let pairs = mail_exchanges(&c, &m);
    assert_eq!(pairs.len(), 1);
    assert_eq!(pairs[0].0.content, "A");
    assert_eq!(pairs[0].1.content, "Reply");
    assert_eq!(pairs[0].1.duration_ms, 2500);
    assert_eq!(pairs[0].2, "local");
    assert!(c.messages.is_empty());
    let mut poll = m.clone();
    poll.content = "Saved aggregate".into();
    c.messages.push(poll);
    c.messages.push(Message::new("user", "Follow up".into()));
    c.messages
        .push(Message::new("assistant", "New answer".into()));
    let summary = crate::run_report::markdown(&c, false);
    assert_eq!(summary.matches("Saved aggregate").count(), 1);
    assert!(summary.contains("New answer") && !summary.contains("Old answer"));
    c.events[1]["scope"] = json!("project");
    assert!(mail_exchanges(&c, &m).is_empty());
    c.events[1]["scope"] = json!("agent");
    c.events[1]["agent"] = json!("other");
    assert!(mail_exchanges(&c, &m).is_empty());
}

#[test]
fn retry_with_saved_context_belongs_to_the_current_failure_only() {
    let mut c = Chat::default();
    c.messages.push(Message::new("user", "Previous".into()));
    c.messages.push(Message::new("assistant", "Done".into()));
    c.messages.push(Message::new("user", "Latest".into()));
    c.error = "Connection closed.".into();
    assert!(c.retries_failure(2));
    assert!(!c.retries_failure(0));
    let mut reply = Message::new("assistant", "Partial".into());
    reply.incomplete = true;
    reply.saved_error = c.error.clone();
    c.messages.push(reply);
    assert!(c.retries_failure(2));
    assert!(!c.retries_failure(0));
    c.context_start = Some(4);
    assert!(!c.retries_failure(2));
}
