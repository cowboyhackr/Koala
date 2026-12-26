use super::*;
use std::io::{BufRead, BufReader};

// Ollama sends newline-delimited JSON. Compatible servers send event-stream
// frames. Transport chunks and lines are not necessarily whole JSON events.
pub(super) fn frames(input: impl Read, compatible: bool) -> impl Iterator<Item = Result<String>> {
    let mut lines = BufReader::new(input).lines();
    std::iter::from_fn(move || {
        let mut event = String::new();
        for line in lines.by_ref() {
            let line = match line {
                Ok(line) => line,
                Err(_) => return Some(Err("Could not read the model stream.".into())),
            };
            if line.trim().is_empty() {
                if !event.is_empty() {
                    break;
                }
                continue;
            }
            if line.starts_with(':') {
                continue;
            }
            if !compatible {
                return Some(Ok(line));
            }
            if let Some(field) = line.strip_prefix("data:") {
                if !event.is_empty() {
                    event.push('\n');
                }
                event.push_str(field.strip_prefix(' ').unwrap_or(field));
                if event.len() > 4 * 1024 * 1024 {
                    return Some(Err("The model stream event is too large.".into()));
                }
            } else if ["event:", "id:", "retry:"]
                .iter()
                .any(|s| line.starts_with(s))
            {
                continue;
            } else if event.is_empty() {
                return Some(Ok(line));
            } else {
                return Some(Err("Invalid model stream event.".into()));
            }
        }
        (!event.is_empty()).then_some(Ok(event))
    })
}

#[test]
fn event_stream_preserves_multiline_json_unicode_end_and_usage() {
    let input = ": heartbeat\r\nid: 5\r\nevent: chunk\r\ndata: {\"choices\":\r\ndata: [{\"delta\":{\"reasoning\":\"✓\"}}]}\r\n\r\ndata: {\"usage\":{}}\n\ndata: [DONE]";
    let events = frames(input.as_bytes(), true)
        .collect::<Result<Vec<_>>>()
        .unwrap();
    assert_eq!(events.len(), 3);
    assert_eq!(
        serde_json::from_str::<Value>(&events[0]).unwrap()["choices"][0]["delta"]["reasoning"],
        "✓"
    );
    assert_eq!(events[2], "[DONE]");
    assert_eq!(frames("{}\n{}\n".as_bytes(), false).count(), 2);
}
