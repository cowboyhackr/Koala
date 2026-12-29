//! A user-initiated model check. The only prompt is the diagnostic itself.
//! Discovery and background health refreshes never request a completion.
use super::{Stop, check_status, discover, endpoint, secret, valid};
use crate::store::Result;
use serde_json::{Value, json};
use std::{
    io::Read,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};

fn read_reply(input: impl Read, compatible: bool, stop: &Stop) -> Result<()> {
    let mut text = false;
    let mut ended = false;
    let mut done = false;
    for line in super::stream::frames(input.take(1024 * 1024), compatible) {
        if stop.load(Ordering::Acquire) {
            return Err("Test cancelled.".into());
        }
        let line = line.map_err(|_| "Could not read the model stream.")?;
        let line = line.trim();
        if line.is_empty() || line.starts_with(':') {
            continue;
        }
        if ended {
            return Err("Unexpected data after the model reply.".into());
        }
        if compatible && line == "[DONE]" {
            ended = true;
            continue;
        }
        let v: Value = serde_json::from_str(line).map_err(|_| "Invalid model response.")?;
        if !v["error"].is_null() {
            return Err(super::provider_failure(200, line));
        }
        if done {
            if compatible
                && v["usage"].is_object()
                && v["choices"].as_array().is_none_or(Vec::is_empty)
            {
                continue;
            }
            return Err("Unexpected data after the model reply.".into());
        }
        let part = if compatible {
            &v["choices"][0]["delta"]
        } else {
            &v["message"]
        };
        if part["tool_calls"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err("The model requested a tool during the test.".into());
        }
        text |= part["content"]
            .as_str()
            .is_some_and(|s| !s.trim().is_empty());
        let reason = if compatible {
            v["choices"][0]["finish_reason"].as_str()
        } else {
            v["done_reason"].as_str()
        };
        if let Some(reason) = reason
            && reason != "stop"
        {
            return Err(super::incomplete(reason).into());
        }
        done = if compatible {
            reason == Some("stop")
        } else {
            v["done"] == true
        };
        if done && !compatible {
            break;
        }
    }
    if !text || !done || (compatible && !ended) {
        return Err(
            "The server listed the model, but the model did not complete a text reply.".into(),
        );
    }
    Ok(())
}

pub fn test(
    server: &str,
    model: &str,
    context: u32,
    key: Option<String>,
    stop: &Stop,
) -> Result<()> {
    if !valid(model) {
        return Err("Select a model before testing.".into());
    }
    if !(1024..=262144).contains(&context) {
        return Err("Enter a context length from 1,024 to 262,144 tokens.".into());
    }
    let (url, compatible) = endpoint(server, true)?;
    let deadline = Instant::now() + Duration::from_secs(90);
    let credential = match key {
        Some(k) => Some(k),
        None => secret(server, None)?,
    };
    if stop.load(Ordering::Acquire) {
        return Err("Test cancelled.".into());
    }
    let listed = discover(server, credential.as_deref(), stop)?;
    if !listed.iter().any(|name| name == model) {
        return Err("The server did not list the selected model.".into());
    }
    let mut body = json!({"model":model,"messages":[{"role":"user","content":"Reply with OK."}],"stream":true});
    if compatible {
        body["stream_options"] = json!({"include_usage":true});
        body["chat_template_kwargs"] = json!({"enable_thinking":false});
        body["max_tokens"] = json!(16);
        body["temperature"] = json!(0.7);
        body["top_p"] = json!(0.8);
        body["top_k"] = json!(20);
        body["min_p"] = json!(0);
        if server.starts_with('@') {
            body["enable_tools"] = json!(false)
        }
    } else {
        body["think"] = json!(false);
        body["options"] = json!({"num_ctx":context,"num_predict":16});
    }
    let remaining = deadline
        .checked_duration_since(Instant::now())
        .ok_or("Connection test timed out.")?;
    let http = stop.client(remaining)?;
    let mut req = http.post(url).header("Content-Type", "application/json");
    if let Some(k) = credential {
        req = req.header("Authorization", format!("Bearer {k}"))
    }
    if stop.load(Ordering::Acquire) {
        return Err("Test cancelled.".into());
    }
    let mut res = req
        .send(body.to_string())
        .map_err(|_| "The model request failed or timed out.")?;
    check_status(&mut res, None)?;
    read_reply(res.body_mut().as_reader(), compatible, stop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        io::{BufRead, BufReader, Write},
        net::TcpListener,
    };
    #[test]
    fn isolated_list_and_stream_for_each_protocol() {
        for (compatible, named) in [(false, false), (false, true), (true, false), (true, true)] {
            let listener = TcpListener::bind("127.0.0.1:0").unwrap();
            let url = format!(
                "http://{}{}",
                listener.local_addr().unwrap(),
                if compatible { "/v1" } else { "" }
            );
            let url = if named {
                crate::local_api::Local::new(&url).unwrap().reference()
            } else {
                url
            };
            let thread = std::thread::spawn(move || {
                for post in [false, true] {
                    let (mut stream, _) = listener.accept().unwrap();
                    stream
                        .set_read_timeout(Some(Duration::from_secs(3)))
                        .unwrap();
                    let mut r = BufReader::new(&stream);
                    let mut headers = String::new();
                    while !headers.ends_with("\r\n\r\n") {
                        assert_ne!(r.read_line(&mut headers).unwrap(), 0);
                    }
                    let headers = headers.to_lowercase();
                    assert!(headers.contains("authorization: bearer example"));
                    let reply = match (compatible, post) {
                        (true, false) => {
                            assert!(headers.starts_with("get /v1/models "));
                            r#"{"data":[{"id":"local"}]}"#
                        }
                        (false, false) => {
                            assert!(headers.starts_with("get /api/tags "));
                            r#"{"models":[{"name":"local"}]}"#
                        }
                        (true, true) => {
                            assert!(headers.starts_with("post /v1/chat/completions "));
                            "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"},\"finish_reason\":\"stop\"}]}\n\ndata: [DONE]\n\n"
                        }
                        (false, true) => {
                            assert!(headers.starts_with("post /api/chat "));
                            r#"{"message":{"content":"OK"},"done":true}"#
                        }
                    };
                    if post {
                        let n = headers
                            .lines()
                            .find_map(|l| l.strip_prefix("content-length: "))
                            .unwrap()
                            .parse::<usize>()
                            .unwrap();
                        let mut buf = vec![0; n];
                        r.read_exact(&mut buf).unwrap();
                        let body: Value = serde_json::from_slice(&buf).unwrap();
                        assert_eq!(body["model"], "local");
                        assert_eq!(body.get("enable_tools").is_some(), named && compatible);
                        assert_eq!(
                            body["messages"],
                            json!([{"role":"user","content":"Reply with OK."}])
                        );
                        assert!(body["tools"].is_null() && body["stream"] == true);
                        assert!(!body.to_string().contains("example"));
                        if compatible {
                            assert_eq!(body["max_tokens"], 16);
                            assert_eq!(body["chat_template_kwargs"]["enable_thinking"], false);
                        } else {
                            assert_eq!(body["options"], json!({"num_ctx":4096,"num_predict":16}));
                            assert_eq!(body["think"], false);
                        }
                    }
                    write!(
                        stream,
                        "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Length: {}\r\n\r\n{reply}",
                        reply.len()
                    )
                    .unwrap();
                }
            });
            let result = test(
                &url,
                "local",
                4096,
                Some("example".into()),
                &Stop::default(),
            );
            assert_eq!(result, Ok(()));
            thread.join().unwrap();
        }
    }
    #[test]
    fn incomplete_empty_cancelled_and_tool_replies_fail() {
        let stop = Stop::default();
        for (compat, data) in [
            (false, r#"{"message":{"content":"OK"}}"#),
            (false, r#"{"message":{"content":"   "},"done":true}"#),
            (
                false,
                r#"{"message":{"content":"OK"},"done":true,"done_reason":"length"}"#,
            ),
            (true, "data: [DONE]"),
            (true, "data: invalid"),
            (
                true,
                r#"data: {"choices":[{"delta":{"content":"OK"},"finish_reason":"stop"}]}"#,
            ),
            (
                true,
                "data: {\"choices\":[{\"delta\":{\"content\":\"OK\"}}]}\n\ndata: [DONE]",
            ),
            (
                true,
                r#"data: {"choices":[{"delta":{"content":"OK","tool_calls":[{}]},"finish_reason":"stop"}]}"#,
            ),
            (true, r#"data: {"choices":[{"delta":{"content":"OK"}}]}"#),
        ] {
            assert!(read_reply(data.as_bytes(), compat, &stop).is_err());
        }
        stop.store(true, Ordering::Release);
        assert!(
            read_reply(
                br#"{"message":{"content":"OK"},"done":true}"#.as_slice(),
                false,
                &stop
            )
            .is_err()
        );
    }
}
