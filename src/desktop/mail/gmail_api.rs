//! Gmail reads and continuations use the active account and selected label.
use super::{Account, Cursor, Result, Value, json, limit_text, windows::Window};
use base64::prelude::*;
const PAGE: usize = 10;
const INVALID: &str = "Gmail returned an invalid message.";
fn valid_id(s: &str) -> bool {
    (1..=128).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_hexdigit())
}

fn plain(part: &Value, depth: usize, parts: &mut Vec<String>) -> Result<()> {
    if part["filename"]
        .as_str()
        .is_some_and(|name| !name.is_empty())
        || part["body"]["attachmentId"].is_string()
        || header(part, "Content-Disposition")
            .split(';')
            .next()
            .is_some_and(|v| v.trim().eq_ignore_ascii_case("attachment"))
    {
        return Ok(());
    }
    if depth > 30 {
        return Err("Too many nested message parts.".into());
    }
    if part["mimeType"] == "text/plain" {
        if let Some(encoded) = part["body"]["data"].as_str().filter(|s| !s.is_empty()) {
            let bytes = BASE64_URL_SAFE_NO_PAD
                .decode(encoded.trim_end_matches('='))
                .map_err(|_| INVALID)?;
            parts.push(String::from_utf8_lossy(&bytes).into_owned());
        }
    } else if part["mimeType"]
        .as_str()
        .is_some_and(|m| m.starts_with("multipart/"))
    {
        for item in part["parts"].as_array().into_iter().flatten() {
            plain(item, depth + 1, parts)?;
        }
    }
    Ok(())
}
fn header(part: &Value, name: &str) -> String {
    let s = part["headers"]
        .as_array()
        .into_iter()
        .flatten()
        .find(|v| {
            v["name"]
                .as_str()
                .is_some_and(|k| k.eq_ignore_ascii_case(name))
        })
        .and_then(|v| v["value"].as_str())
        .unwrap_or_default();
    limit_text(s.into(), 2000).0
}
fn message(data: Value, folder: &str, id: &str, full: bool) -> Result<Value> {
    if data["id"] != id
        || !data["labelIds"]
            .as_array()
            .is_some_and(|v| v.iter().any(|label| label == folder))
    {
        return Err("Message outside the selected folder.".into());
    }
    let root = &data["payload"];
    let subject = header(root, "Subject");
    let received = data["internalDate"]
        .as_i64()
        .or_else(|| data["internalDate"].as_str()?.parse::<i64>().ok());
    let mut msg = json!({"id":id,"subject":if subject.is_empty(){"(No subject)"}else{&subject},
        "from":header(root,"From"),"date":header(root,"Date"),"receivedMs":received,
        "snippet":limit_text(data["snippet"].as_str().unwrap_or_default().into(),2000).0});
    if full {
        let mut parts = Vec::new();
        plain(root, 0, &mut parts)?;
        let (body, truncated) = limit_text(parts.join("\n\n"), 100_000);
        msg["textAvailable"] = json!(!body.trim().is_empty());
        msg["body"] = json!(body);
        msg["truncated"] = json!(truncated);
    }
    Ok(msg)
}
pub(super) fn read(
    folder: &str,
    id: &str,
    get: &mut impl FnMut(&str) -> Result<Value>,
) -> Result<Value> {
    if !valid_id(id) {
        return Err("Select a Gmail message.".into());
    }
    message(
        get(&format!("messages/{id}?format=full"))?,
        folder,
        id,
        true,
    )
}
pub(super) fn list(
    a: &Account,
    folder: &str,
    input: &str,
    period: Option<&Window>,
    offset: usize,
    cursor: &mut Cursor,
    get: &mut impl FnMut(&str) -> Result<Value>,
) -> Result<Value> {
    let scope = crate::engine::version(&json!([a, folder, input, period]).to_string());
    if offset > 1_000_000
        || offset != 0
            && (cursor.offset != offset || cursor.binding != scope || cursor.token.is_empty())
    {
        return Err("Search again to load this page.".into());
    }
    let scoped = period.map(|w| w.gmail(input));
    let mut params = url::form_urlencoded::Serializer::new(String::new());
    params
        .append_pair("q", scoped.as_deref().unwrap_or(input))
        .append_pair("labelIds", folder)
        .append_pair("maxResults", &PAGE.to_string());
    if offset != 0 {
        params.append_pair("pageToken", &cursor.token);
    }
    let data = get(&format!("messages?{}", params.finish()))?;
    let next = match &data["nextPageToken"] {
        Value::Null => "",
        Value::String(s) if s.len() <= 2000 && !s.chars().any(char::is_control) => s.as_str(),
        _ => return Err("Invalid Gmail continuation.".into()),
    };
    if offset != 0 && !next.is_empty() && cursor.seen.contains(next) {
        return Err("Gmail repeated a continuation.".into());
    }
    let rows = match data.get("messages") {
        None => &[][..],
        Some(Value::Array(items)) if items.len() <= PAGE => items.as_slice(),
        _ => return Err(INVALID.into()),
    };
    let mut ids = std::collections::HashSet::new();
    let mut messages = vec![];
    for item in rows {
        let id = item["id"]
            .as_str()
            .filter(|s| valid_id(s) && ids.insert(*s))
            .ok_or(INVALID)?;
        let row = get(&format!(
            "messages/{id}?format=metadata&metadataHeaders=Subject&metadataHeaders=From&metadataHeaders=Date"
        ))?;
        messages.push(message(row, folder, id, false)?);
    }
    if offset == 0 {
        cursor.seen.clear();
    }
    cursor.binding = scope;
    cursor.token = next.to_owned();
    cursor.offset = offset + PAGE;
    if !next.is_empty() {
        cursor.seen.insert(next.to_owned());
    }
    Ok(json!({"messages":messages,"next":(!next.is_empty()).then_some(cursor.offset)}))
}

#[cfg(test)]
mod tests {
    use super::*;
    fn sample() -> Value {
        json!({"id":"aa31","labelIds":["INBOX"],"internalDate":"10102","snippet":"A preview","payload":{
        "mimeType":"multipart/mixed","headers":[{"name":"sUbJeCt","value":"Plan"},{"name":"Date","value":"Today"}],
        "parts":[
            {"mimeType":"text/plain","body":{"data":BASE64_URL_SAFE_NO_PAD.encode("First")}},
            {"mimeType":"text/html","body":{"data":BASE64_URL_SAFE_NO_PAD.encode("PRIVATE")}},
            {"mimeType":"text/plain","filename":"note.txt","body":{"data":BASE64_URL_SAFE_NO_PAD.encode("PRIVATE")}},
            {"mimeType":"multipart/mixed","headers":[{"name":"Content-Disposition","value":"Attachment; filename=other"}],"parts":[{"mimeType":"text/plain","body":{"data":BASE64_URL_SAFE_NO_PAD.encode("PRIVATE")}}]},
            {"mimeType":"text/plain","body":{"data":BASE64_URL_SAFE_NO_PAD.encode("Second")}}
        ]}})
    }
    #[test]
    fn selects_one_message_and_omits_attachments_and_html() {
        let msg = read("INBOX", "aa31", &mut |path| {
            assert_eq!(path, "messages/aa31?format=full");
            Ok(sample())
        })
        .unwrap();
        assert_eq!(msg["body"], "First\n\nSecond");
        assert_eq!(msg["subject"], "Plan");
        assert_eq!(msg["receivedMs"], 10102);
        assert_eq!(msg["date"], "Today");
        assert!(!msg.to_string().contains("PRIVATE"));
        for id in ["", "xyz", "aa/31", &"a".repeat(129)] {
            assert!(read("INBOX", id, &mut |_| panic!()).is_err());
        }
        assert!(read("Archive", "aa31", &mut |_| Ok(sample())).is_err());
        assert!(read("INBOX", "123", &mut |_| Ok(sample())).is_err());
    }
    #[test]
    fn next_page_uses_one_private_cursor_and_does_not_replay_search() {
        let a = Account {
            id: "account".into(),
            provider: "Gmail".into(),
            oauth: true,
            ..Default::default()
        };
        let mut c = Cursor::default();
        let first = list(&a, "INBOX", "one & two", None, 0, &mut c, &mut |p| {
            if p.starts_with("messages?") {
                assert!(
                    p.contains("maxResults=10")
                        && p.contains("q=one+%26+two")
                        && p.contains("labelIds=INBOX")
                );
                Ok(json!({"messages":[{"id":"aa31"}],"nextPageToken":"next/page"}))
            } else {
                assert!(p.contains("format=metadata") && p.contains("metadataHeaders=Date"));
                Ok(sample())
            }
        })
        .unwrap();
        assert!(!first.to_string().contains("next/page"));
        assert_eq!(first["next"], 10);
        assert!(first["messages"][0].get("body").is_none());
        for (folder, q, n) in [
            ("Other", "one & two", 10),
            ("INBOX", "changed", 10),
            ("INBOX", "one & two", 20),
        ] {
            assert!(list(&a, folder, q, None, n, &mut c, &mut |_| panic!()).is_err());
        }
        assert!(
            list(&a, "INBOX", "one & two", None, 10, &mut c, &mut |_| Ok(
                json!({"nextPageToken":"next/page"})
            ))
            .is_err()
        );
        let mut calls = 0;
        let page = list(&a, "INBOX", "one & two", None, 10, &mut c, &mut |p| {
            calls += 1;
            assert!(p.contains("pageToken=next%2Fpage"));
            Ok(json!({}))
        })
        .unwrap();
        assert_eq!(calls, 1);
        assert!(page["next"].is_null());
        assert!(page["messages"].as_array().unwrap().is_empty());
    }
}
