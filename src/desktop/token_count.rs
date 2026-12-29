//! Optional tokenizer check for an explicitly saved, loopback GGUF server.
//! A status change, unsupported route or malformed result never grants extra room.
use crate::{engine, local_api, store::Result};
use serde_json::{Value, json};
use std::{
    io::Read,
    time::{Duration, Instant},
};

pub fn payload(server: &str, body: &Value, size: usize, length: usize) -> Option<Value> {
    if size <= length.saturating_mul(2)
        || size > 4_194_304
        || local_api::network(server)
        || local_api::parts(server).ok()?.0.is_empty()
        || !engine::endpoint(server, true).ok()?.1
        || body["max_tokens"].as_u64()? == 0
        || body["model"].as_str()?.is_empty()
        || ["thread_id", "session_id", "rag_scope"]
            .iter()
            .any(|k| !body[*k].is_null())
    {
        return None;
    }
    let mut request = body.clone();
    request["enable_tools"] = json!(false);
    request["breakdown"] = json!(false);
    Some(request)
}

fn identity(s: &Value, model: &Value) -> Option<(String, u64)> {
    let loaded = s["loaded"] == true || s["loaded"].as_array().is_some_and(|ms| ms.contains(model));
    let idle = matches!(&s["loading"], Value::Null | Value::Bool(false))
        || s["loading"].as_array().is_some_and(Vec::is_empty);
    let name = s["model_identifier"].as_str()?;
    let length = s["context_length"].as_u64()?;
    (loaded
        && idle
        && s["is_gguf"] == true
        && &s["active_model"] == model
        && !name.is_empty()
        && length > 0)
        .then(|| (name.to_owned(), length))
}

#[derive(Debug, PartialEq)]
pub struct Measurement {
    pub tokens: u64,
    pub length: u64,
    pub fits: bool,
}

enum Reply {
    Data(Value),
    Busy,
    Unavailable,
}
fn verify(
    body: &Value,
    configured: usize,
    mut read: impl FnMut(bool) -> Result<Reply>,
    mut wait: impl FnMut() -> Result<bool>,
) -> Result<Option<Measurement>> {
    let Reply::Data(before) = read(false)? else {
        return Ok(None);
    };
    let Some(id) = identity(&before, &body["model"]) else {
        return Ok(None);
    };
    let count = loop {
        match read(true)? {
            Reply::Data(count) => break count,
            Reply::Busy if wait()? => {
                let Reply::Data(state) = read(false)? else {
                    return Ok(None);
                };
                if identity(&state, &body["model"]).as_ref() != Some(&id) {
                    return Ok(None);
                }
            }
            _ => return Ok(None),
        }
    };
    let Some(tokens) = count["input_tokens"].as_u64().filter(|&n| n > 0) else {
        return Ok(None);
    };
    if count["model"] != id.0 {
        return Ok(None);
    }
    let Reply::Data(after) = read(false)? else {
        return Ok(None);
    };
    if identity(&after, &body["model"]).as_ref() != Some(&id) {
        return Ok(None);
    }
    let length = id.1.min(configured as u64);
    let fits = body["max_tokens"].as_u64().is_some_and(|output| {
        output > 0 && tokens.saturating_add(output).saturating_add(512) <= length
    });
    Ok(Some(Measurement {
        tokens,
        length,
        fits,
    }))
}

pub fn measure(
    server: &str,
    key: Option<&str>,
    body: &Value,
    length: usize,
    stop: &engine::Stop,
    checkpoint: impl FnMut() -> Result<Duration>,
) -> Result<Option<Measurement>> {
    let (url, compat) = engine::endpoint(server, true)?;
    if !compat || local_api::network(server) || local_api::parts(server)?.0.is_empty() {
        return Ok(None);
    }
    let base = url
        .strip_suffix("/chat/completions")
        .ok_or("Invalid model connection.")?;
    let started = Instant::now();
    let checkpoint = std::cell::RefCell::new(checkpoint);
    let data = body.to_string();
    if data.len() > 4_194_304 {
        return Ok(None);
    }
    verify(
        body,
        length,
        |count| {
            let timeout = checkpoint.borrow_mut()()?.min(Duration::from_secs(15));
            let http = stop.client(timeout)?;
            let response = if count {
                let mut r = http
                    .post(format!("{base}/chat/count_tokens"))
                    .header("Content-Type", "application/json");
                if let Some(k) = key {
                    r = r.header("Authorization", format!("Bearer {k}"));
                }
                r.send(data.as_str())
            } else {
                let mut r = http.get(format!("{base}/status"));
                if let Some(k) = key {
                    r = r.header("Authorization", format!("Bearer {k}"));
                }
                r.call()
            };
            let Ok(mut r) = response else {
                return Ok(Reply::Unavailable);
            };
            match r.status().as_u16() {
                503 => Ok(Reply::Busy),
                200 => Ok(
                    serde_json::from_reader(r.body_mut().as_reader().take(262144))
                        .map(Reply::Data)
                        .unwrap_or(Reply::Unavailable),
                ),
                _ => Ok(Reply::Unavailable),
            }
        },
        || {
            if started.elapsed() >= Duration::from_secs(300) {
                return Ok(false);
            }
            for _ in 0..30 {
                let remaining = checkpoint.borrow_mut()()?;
                std::thread::sleep(remaining.min(Duration::from_millis(100)));
            }
            Ok(true)
        },
    )
}
#[cfg(test)]
mod tests {
    use super::*;
    fn state() -> Value {
        json!({"loaded":["model"],"loading":[],"is_gguf":true,"active_model":"model","model_identifier":"revision","context_length":8192})
    }
    fn body() -> Value {
        json!({"model":"model","max_tokens":1024,"messages":[{"role":"user","content":"字".repeat(4000)}],"tools":[{"name":"example"}]})
    }
    #[test]
    fn no_provider_tools_sessions_unsaved_endpoints_or_unbounded_output() {
        let host = "http://127.0.0.1:8080/v1";
        let saved = local_api::Local::new(host).unwrap().reference();
        let remote = local_api::Local::new("http://10.0.0.8:8080/v1").unwrap().reference();
        assert!(payload(&remote, &body(), 12000, 4096).is_none());
        assert!(payload(host, &body(), 12000, 4096).is_none());
        assert!(payload(&saved, &body(), 1000, 4096).is_none());
        let request = payload(&saved, &body(), 12000, 4096).unwrap();
        assert_eq!(request["enable_tools"], false);
        assert_eq!(request["breakdown"], false);
        assert_eq!(request["tools"], body()["tools"]);
        for field in ["thread_id", "session_id", "rag_scope", "max_tokens"] {
            let mut b = body();
            b[field] = json!("invalid");
            assert!(payload(&saved, &b, 12000, 4096).is_none());
        }
    }
    #[test]
    fn require_same_loaded_tokenizer_and_recheck_busy_status() {
        for key in [
            "active_model",
            "loading",
            "loaded",
            "is_gguf",
            "model_identifier",
            "context_length",
            "",
        ] {
            let mut after = state();
            if !key.is_empty() {
                after[key] = json!("changed");
            }
            let mut attempts = [
                Reply::Data(state()),
                Reply::Busy,
                Reply::Data(state()),
                Reply::Data(json!({"input_tokens":2560,"model":"revision"})),
                Reply::Data(after),
            ]
            .into_iter();
            let mut calls = vec![];
            let answer = verify(
                &body(),
                4096,
                |is_count| {
                    calls.push(is_count);
                    Ok(attempts.next().unwrap())
                },
                || Ok(true),
            )
            .unwrap();
            assert_eq!(calls, [false, true, false, true, false]);
            assert_eq!(
                answer,
                key.is_empty().then_some(Measurement {
                    tokens: 2560,
                    length: 4096,
                    fits: true
                })
            );
        }
        let result = verify(
            &body(),
            4095,
            |count| {
                Ok(Reply::Data(if count {
                    json!({"input_tokens":2560,"model":"revision"})
                } else {
                    state()
                }))
            },
            || Ok(false),
        )
        .unwrap()
        .unwrap();
        assert!(!result.fits);
        let result = verify(
            &body(),
            4096,
            |count| {
                Ok(if count {
                    Reply::Busy
                } else {
                    Reply::Data(state())
                })
            },
            || Err("Stopped.".into()),
        );
        assert_eq!(result.unwrap_err(), "Stopped.");
    }
    #[test]
    fn check_full_saved_request_on_loopback_without_generation() {
        use std::{
            io::{BufRead, BufReader, Write},
            net::TcpListener,
        };
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let saved = local_api::Local::new(&format!("http://{}/v1", listener.local_addr().unwrap()))
            .unwrap()
            .reference();
        let request = payload(&saved, &body(), 12000, 4096).unwrap();
        let expected = request.clone();
        let worker = std::thread::spawn(move || {
            for step in 0..3 {
                let (mut stream, _) = listener.accept().unwrap();
                let mut input = BufReader::new(&stream);
                let mut headers = String::new();
                while !headers.ends_with("\r\n\r\n") {
                    assert_ne!(input.read_line(&mut headers).unwrap(), 0);
                }
                assert!(headers.starts_with(if step == 1 {
                    "POST /v1/chat/count_tokens "
                } else {
                    "GET /v1/status "
                }));
                let response = if step == 1 {
                    let mut data = vec![0; expected.to_string().len()];
                    input.read_exact(&mut data).unwrap();
                    assert_eq!(serde_json::from_slice::<Value>(&data).unwrap(), expected);
                    json!({"input_tokens":2000,"model":"revision"})
                } else {
                    state()
                }
                .to_string();
                write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{response}",
                    response.len()
                )
                .unwrap();
            }
        });
        let result = measure(
            &saved,
            None,
            &request,
            4096,
            &engine::Stop::default(),
            || Ok(Duration::from_secs(2)),
        )
        .unwrap()
        .unwrap();
        assert!(result.fits);
        worker.join().unwrap();
    }
}
