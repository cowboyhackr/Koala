//! Fresh profile defaults and the local model request formats used by Koala.
use serde_json::{Value, json};

pub const CHAT_PROMPT: &str = r#"Work toward the user’s goal. At each turn, use the conversation, supplied context, and actual tool results to return one valid next action. When an enabled tool can supply information you need or carry out the requested task, call it yourself, even if the user did not name it. Use its result before answering. A public name is enough to begin a lookup. If results are irrelevant, try a different query or available source. If only the user can supply a necessary detail, ask one focused question and wait. When you have enough evidence, answer the request, distinguish confirmed facts from uncertainties, and offer one concrete next step that follows from this conversation. Present that follow-up as a suggestion. Follow the requested response format.

Write the final answer for easy scanning. Answer a single fact in a short paragraph. For two or more distinct facts, options, or recommendations, put each on its own Markdown bullet. Start each detail with a short bold label when it helps, for example "- **Hours:** …". Use a numbered list for steps, a table for a comparison with common fields, and fenced code blocks for code. Use headings only in longer answers. Put any suggested next step in a separate paragraph. Respect a format the user explicitly requests. In a tool conversation, put this Markdown inside the JSON answer string."#;
pub const TOOL_CALLS: u32 = 6;

// Apply the model-specific sampling profile to each model in a turn.
// Only the fields owned by these profiles are reset on a model switch.
fn sampling(body: &mut Value, thinking: bool, configured: bool) {
    use std::sync::LazyLock;
    static QWEN3: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|/)qwen3-[0-9]+(?:\.[0-9]+)?b(?:-|$)").unwrap()
    });
    static QWEN4: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?:^|[/_-])qwen4-[0-9]+(?:\.[0-9]+)?b(?:-|$)").unwrap()
    });
    let model = body["model"].as_str().unwrap_or_default();
    let fourth = QWEN4.is_match(model);
    let third = QWEN3.is_match(model);
    let Some(object) = body.as_object_mut() else {
        return;
    };
    for field in ["top_k", "min_p", "presence_penalty", "repeat_penalty"] {
        object.remove(field);
    }
    if !configured {
        object.remove("temperature");
        object.remove("top_p");
    }
    if !third && !fourth {
        return;
    }
    if !configured {
        body["temperature"] = json!(match (thinking, fourth) {
            (false, _) => 0.7,
            (true, true) => 1.0,
            (true, false) => 0.6,
        });
        body["top_p"] = json!(if thinking { 0.95 } else { 0.8 });
    }
    body["top_k"] = json!(20);
    body["min_p"] = json!(0);
    if fourth {
        body["presence_penalty"] = if thinking { json!(0) } else { json!(1.5) };
        body["repeat_penalty"] = json!(1);
    }
}

pub fn configure(
    body: &mut Value,
    compatible: bool,
    thinking: bool,
    agent: bool,
    configured: bool,
) {
    if compatible {
        body["stream_options"] = json!({"include_usage":true});
        body["chat_template_kwargs"] = json!({"enable_thinking":thinking});
        body["max_tokens"] = json!(if thinking { 8192 } else { 4096 });
        sampling(body, thinking, configured);
    } else {
        body["think"] = json!(thinking);
        body["options"] = json!({"num_ctx":32768});
        if agent {
            body["keep_alive"] = json!("15m");
        }
    }
}

pub fn select_completion(body: &mut Value, model: &str, configured: bool) {
    if body["model"] == model {
        return;
    }
    body["model"] = json!(model);
    if let Some(think) = body["chat_template_kwargs"]["enable_thinking"].as_bool() {
        sampling(body, think, configured);
    }
}

#[test]
fn model_switches_preserve_explicit_sampling_and_clear_inapplicable_defaults() {
    let mut body = json!({"model":"demo/Qwen3-1.5B-Preview"});
    configure(&mut body, true, true, false, false);
    assert_eq!(body["temperature"], 0.6);
    assert_eq!(body["top_p"], 0.95);
    assert_eq!(body["max_tokens"], 8192);
    select_completion(&mut body, "test_Qwen4-8b", false);
    assert_eq!(body["presence_penalty"], 0);
    assert_eq!(body["temperature"], 1.0);
    select_completion(&mut body, "other", false);
    for k in [
        "temperature",
        "top_p",
        "top_k",
        "min_p",
        "presence_penalty",
        "repeat_penalty",
    ] {
        assert!(body.get(k).is_none());
    }
    body["temperature"] = json!(0.2);
    body["top_p"] = json!(0.4);
    configure(&mut body, true, false, true, true);
    select_completion(&mut body, "qwen4-7B", true);
    assert_eq!(body["temperature"], 0.2);
    assert_eq!(body["top_p"], 0.4);
    assert_eq!(body["presence_penalty"], 1.5);
    assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
    assert_eq!(body["max_tokens"], 4096);
}
