use crate::{capabilities::Account, store::*};
use serde_json::{Value, json};
#[path = "replies.rs"]
pub mod replies;
pub const REGIONS: &[&str] = &[
    "com", "eu", "in", "com.au", "jp", "ca", "sa", "com.cn", "ae",
];
fn domain(region: &str) -> Result<String> {
    if !REGIONS.contains(&region) {
        return Err("Select a Zoho region.".into());
    }
    Ok(if region == "ca" {
        "zohocloud.ca".into()
    } else {
        format!("zoho.{region}")
    })
}
fn numeric(s: &str) -> bool {
    (1..=30).contains(&s.len()) && s.bytes().all(|b| b.is_ascii_digit())
}
fn field<'a>(v: &'a Value, k: &str) -> Result<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty() && s.len() < 4096 && !s.chars().any(char::is_control))
        .ok_or_else(|| format!("Missing Zoho {k}."))
}
fn token(host: &str, client: &str, secret: &str, code: &str, refresh: bool) -> Result<Value> {
    if [client, secret, code]
        .iter()
        .any(|s| s.trim().is_empty() || s.len() > 4096)
    {
        return Err("Enter the Zoho client ID, secret and authorization code.".into());
    }
    let grant = if refresh {
        "refresh_token"
    } else {
        "authorization_code"
    };
    let param = if refresh { "refresh_token" } else { "code" };
    let body = url::form_urlencoded::Serializer::new(String::new())
        .extend_pairs([
            ("client_id", client),
            ("client_secret", secret),
            ("grant_type", grant),
            (param, code),
        ])
        .finish();
    let mut r = crate::mail::https()
        .post(format!("https://accounts.{host}/oauth/v2/token"))
        .header("Content-Type", "application/x-www-form-urlencoded")
        .send(body.as_bytes())
        .map_err(|_| "Zoho authorization failed.")?;
    if !r.status().is_success() {
        return Err("Zoho authorization failed.".into());
    }
    let bytes = r
        .body_mut()
        .with_config()
        .limit(32768)
        .read_to_vec()
        .map_err(|_| "Invalid Zoho response.")?;
    serde_json::from_slice(&bytes).map_err(|_| "Invalid Zoho authorization.".into())
}
fn get(host: &str, access: &str, path: &str) -> Result<Value> {
    let mut r = crate::mail::https()
        .get(format!("https://mail.{host}/api/accounts{path}"))
        .header("Authorization", format!("Zoho-oauthtoken {access}"))
        .call()
        .map_err(|_| "Zoho denied mailbox access.")?;
    if !r.status().is_success() {
        return Err("Zoho denied mailbox access.".into());
    }
    let max = if path.ends_with("/content") {
        16 * 1024 * 1024
    } else {
        2 * 1024 * 1024
    };
    let bytes = r
        .body_mut()
        .with_config()
        .limit(max)
        .read_to_vec()
        .map_err(|_| "Invalid Zoho response.")?;
    let mut v: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid Zoho response.")?;
    if v["status"]["code"] != 200 && v["status"]["code"] != "200" || v["data"].is_null() {
        return Err("Check Zoho mailbox read permissions.".into());
    }
    Ok(v["data"].take())
}
pub fn connect(a: &mut Account, client: &str, secret: &str, code: &str) -> Result<String> {
    let host = domain(&a.host)?;
    let auth = token(&host, client, secret, code, false)?;
    let access = field(&auth, "access_token")?;
    let refresh = field(&auth, "refresh_token")?;
    let accounts = get(&host, access, "")?;
    let rows = accounts.as_array().ok_or("Invalid Zoho mailbox list.")?;
    let account = rows
        .iter()
        .find(|v| v["type"] == "ZOHO_ACCOUNT")
        .or_else(|| rows.first().filter(|_| rows.len() == 1))
        .ok_or("Select one Zoho mailbox.")?;
    let id = field(account, "accountId")?;
    if !numeric(id) {
        return Err("Invalid Zoho account.".into());
    }
    let address = ["primaryEmailAddress", "mailboxAddress", "incomingUserName"]
        .iter()
        .find_map(|k| field(account, k).ok().filter(|s| s.contains('@')))
        .ok_or("Missing mailbox address.")?;
    let folders = get(&host, access, &format!("/{id}/folders"))?;
    let inbox = folders
        .as_array()
        .into_iter()
        .flatten()
        .find(|r| {
            r["folderType"]
                .as_str()
                .is_some_and(|s| s.eq_ignore_ascii_case("inbox"))
        })
        .and_then(|f| f["folderId"].as_str())
        .filter(|s| numeric(s))
        .ok_or("Missing Zoho inbox.")?;
    a.email = address.into();
    Ok(
        json!({"client":client,"secret":secret,"refresh":refresh,"account":id,"inbox":inbox})
            .to_string(),
    )
}
fn query(
    account: &str,
    inbox: &str,
    folder: &str,
    op: &str,
    input: &str,
    offset: usize,
    mut read: impl FnMut(&str) -> Result<Value>,
) -> Result<Value> {
    let selected = if folder == "INBOX" { inbox } else { folder };
    if !numeric(account) || !numeric(selected) || !numeric(inbox) {
        return Err("Invalid Zoho mailbox or folder.".into());
    }
    match op {
        "folders" => {
            let rows = read(&format!("/{account}/folders"))?;
            let mut out = vec![];
            for f in rows.as_array().ok_or("Invalid Zoho folders.")? {
                if let Some(folder) = f["folderId"].as_str().filter(|s| numeric(s)) {
                    let name = f["path"]
                        .as_str()
                        .or_else(|| f["folderName"].as_str())
                        .unwrap_or(folder)
                        .trim_start_matches('/');
                    out.push(json!({"id":if folder==inbox{"INBOX"}else{folder},"name":name}));
                }
            }
            Ok(json!(out))
        }
        "read_mail" => {
            let parts = input.split('.').collect::<Vec<_>>();
            if parts.len() != 3 || parts[0] != account || parts[1] != selected || !numeric(parts[2])
            {
                return Err("Select a message from the authorized Zoho folder.".into());
            }
            let path = format!("/{account}/folders/{selected}/messages/{}", parts[2]);
            let details = read(&format!("{path}/details"))?;
            if details.get("folderId").is_some_and(|v| v != selected) {
                return Err("Message moved out of the authorized folder.".into());
            }
            let data = read(&format!("{path}/content"))?;
            let html = data["content"].as_str().ok_or("Missing message body.")?;
            let body = crate::document::parse(html)
                .0
                .into_iter()
                .map(|(_, s)| s)
                .collect::<Vec<_>>()
                .join("\n");
            Ok(
                json!({"subject":details["subject"],"from":details["fromAddress"].as_str().or_else(||details["sender"].as_str()).unwrap_or_default(),"date":details["receivedTime"],"truncated":body.chars().nth(64000).is_some(),"body":body.chars().take(64000).collect::<String>()}),
            )
        }
        "search_mail" => {
            if offset > 1_000_000 {
                return Err("Invalid mail offset.".into());
            }
            let mut params = url::form_urlencoded::Serializer::new(String::new());
            params
                .append_pair("start", &(offset + 1).to_string())
                .append_pair("limit", "20");
            let route = if input.is_empty() {
                params.append_pair("folderId", selected);
                "view"
            } else {
                params
                    .append_pair("searchKey", input)
                    .append_pair("receivedTime", &(now() * 1000).to_string());
                "search"
            };
            let data = read(&format!("/{account}/messages/{route}?{}", params.finish()))?;
            let rows = data.as_array().ok_or("Invalid Zoho message list.")?;
            let mut messages = vec![];
            for m in rows.iter().filter(|m| m["folderId"] == selected) {
                let uid = field(m, "messageId")?;
                if !numeric(uid) {
                    return Err("Invalid message ID.".into());
                }
                messages.push(json!({"id":format!("{account}.{selected}.{uid}"),"subject":m["subject"],"receivedMs":m["receivedTime"],"date":m["receivedTime"],"from":m["fromAddress"].as_str().or_else(||m["sender"].as_str()).unwrap_or_default()}));
            }
            Ok(json!({"messages":messages,"next":(rows.len()==20).then_some(offset+20)}))
        }
        _ => Err("Unknown mail request.".into()),
    }
}
pub fn access(
    a: &Account,
    value: &str,
    op: &str,
    input: &str,
    offset: usize,
    folder: &str,
) -> Result<Value> {
    let host = domain(&a.host)?;
    let v: Value = serde_json::from_str(value).map_err(|_| "Reconnect Zoho.")?;
    let auth = token(
        &host,
        field(&v, "client")?,
        field(&v, "secret")?,
        field(&v, "refresh")?,
        true,
    )?;
    let access = field(&auth, "access_token")?;
    query(
        field(&v, "account")?,
        field(&v, "inbox")?,
        folder,
        op,
        input,
        offset,
        |path| get(&host, access, path),
    )
}
#[test]
fn scopes_messages_to_the_selected_mailbox_before_returning_content() {
    assert!(domain("invalid.example.org").is_err());
    assert_eq!(domain("ca").unwrap(), "zohocloud.ca");
    let data=query("11","22","INBOX","search_mail","x&limit=500",0,|path|{
        assert!(path.starts_with("/11/messages/search?")&&path.contains("x%26limit%3D500"));
        Ok(json!([{"messageId":"1","folderId":"22","subject":"ok"},{"messageId":"2","folderId":"33","subject":"private"}]))
    }).unwrap();
    assert_eq!(data["messages"][0]["id"], "11.22.1");
    assert!(!data.to_string().contains("private"));
    for id in ["12.22.1", "11.33.1", "11.1", "11.22.1/other"] {
        assert!(
            query("11", "22", "INBOX", "read_mail", id, 0, |_| panic!(
                "unexpected access"
            ))
            .is_err()
        );
    }
    let r = query("11", "22", "INBOX", "read_mail", "11.22.1", 0, |p| {
        if p.ends_with("details") {
            Ok(json!({"subject":"sample","folderId":"22"}))
        } else {
            Ok(json!({"content":"<p>hello</p><script>hidden</script>"}))
        }
    })
    .unwrap();
    assert_eq!(r["body"], "hello");
}
