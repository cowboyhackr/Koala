//! Validate only a complete response from the selected model. A correction
//! receives the same evidence and cannot request tools or repeat a write.
use super::{Result, Value, json, nested_body};
use crate::capabilities::Grants;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Verdict {
    pub met: bool,
    pub reason: String,
}

pub(super) fn parse(input: &str) -> Option<Verdict> {
    let text = input.trim();
    let candidate = if serde_json::from_str::<Value>(text).is_ok() {
        text
    } else {
        // Accept one final object after prose or a Markdown fence. Never
        // select between decisions or interpret an incomplete response.
        let start = text.find('{')?;
        if text[..start].trim_end().ends_with('[') {
            return None;
        }
        let mut stream = serde_json::Deserializer::from_str(&text[start..]).into_iter::<Value>();
        stream.next()?.ok()?;
        let end = start + stream.byte_offset();
        if !matches!(text[end..].trim(), "" | "```") {
            return None;
        }
        &text[start..end]
    };
    if !candidate.starts_with('{') {
        return None;
    }
    let mut verdict: Verdict = serde_json::from_str(candidate).ok()?;
    if verdict.reason.encode_utf16().count() > 4000 {
        return None;
    }
    verdict.reason = verdict.reason.trim().into();
    (!verdict.reason.is_empty()).then_some(verdict)
}

pub(super) struct Evidence<'a> {
    pub sources: &'a crate::source_receipts::Index,
    pub calls: &'a crate::progress::Ledger,
}
impl Grants {
    pub fn assessment_prompt(&self, shown: &str, calls: &crate::progress::Ledger) -> String {
        let mut prompt = super::goal_prompt(&self.goal, shown);
        if !self.research_task.is_empty() {
            prompt.push_str("\nSaved task and threshold: ");
            prompt.push_str(&json!(self.research_task).to_string());
        }
        if let Some(clock) = &self.task_clock {
            prompt.push('\n');
            prompt.push_str(clock);
        }
        let length = self.budget.length;
        let room = if length == 0 {
            12000
        } else {
            length.saturating_mul(2).saturating_sub(prompt.len() + 512) / 2
        };
        if let Some(records) = calls.assessment(room.min(12000)) {
            prompt.push('\n');
            prompt.push_str(&records);
        }
        prompt
    }
}
pub(crate) fn request(
    server: &str,
    model: &str,
    prompt: &str,
    parent: &Value,
    g: &Grants,
) -> Result<Value> {
    let mut body = nested_body(server, model, prompt, "assessment", parent)?;
    if g.policy.format == "Prompted JSON"
        && let Some(fields) = body.as_object_mut()
    {
        fields.remove("format");
        fields.remove("response_format");
    }
    Ok(body)
}

pub(super) fn correct(body: &mut Value, answer: &str, context: usize) -> Result<()> {
    let excerpt =
        json!({"role":"assistant","content":answer.chars().take(8000).collect::<String>()});
    let retry = json!({"role":"user","content":"Your previous assessment had invalid JSON or fields. Reassess the same evidence. Return only one object with boolean met and a brief nonempty reason string of at most 4000 characters. No extra fields. Missing or uncertain required work means met=false."});
    let limit = if context == 0 {
        128 * 1024
    } else {
        context.saturating_mul(2).min(128 * 1024)
    };
    let fits =
        body.to_string().len() + excerpt.to_string().len() + retry.to_string().len() + 512 <= limit;
    let messages = body["messages"]
        .as_array_mut()
        .ok_or("Missing assessment evidence.")?;
    if fits {
        messages.push(excerpt);
    }
    messages.push(retry);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn verdict_is_exact_even_after_prose() {
        let good = json!({"met":false,"reason":" A } and a { "}).to_string();
        for sample in [
            good.clone(),
            format!("Result: {good}"),
            format!("```json\n{good}\n```"),
        ] {
            let v = parse(&sample).unwrap();
            assert!(!v.met);
            assert!(v.reason.starts_with("A }"));
        }
        for bad in [
            format!("[{good}]"),
            format!("{good} {good}"),
            format!("{good} yes"),
            json!({"met":true,"reason":" "}).to_string(),
            json!({"met":true,"reason":"yes","extra":true}).to_string(),
            json!({"met":"true","reason":"yes"}).to_string(),
            json!({"met":true,"reason":"🧪".repeat(2001)}).to_string(),
            r#"{"met":true,"met":false,"reason":"yes"}"#.into(),
        ] {
            assert!(parse(&bad).is_none(), "{bad}");
        }
    }
    #[test]
    fn prompted_review_has_no_provider_format_or_tools() {
        for server in ["http://127.0.0.1:1234", "http://127.0.0.1:1234/v1"] {
            let mut grants = Grants::default();
            grants.policy.format = "Prompted JSON".into();
            let mut body = request(
                server,
                "selected",
                "evidence",
                &json!({"tools":["private"]}),
                &grants,
            )
            .unwrap();
            correct(&mut body, "bad", 8000).unwrap();
            for key in ["format", "response_format", "tools"] {
                assert!(body.get(key).is_none());
            }
            assert_eq!(body["model"], "selected");
            assert_eq!(body["messages"][0]["content"], "evidence");
            assert_eq!(body["messages"][1]["role"], "assistant");
            assert_eq!(body["messages"][2]["role"], "user");
        }
    }
}
