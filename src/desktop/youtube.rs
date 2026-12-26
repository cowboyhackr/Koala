// Read-only YouTube metadata. The API key is scoped to a connection revision
// and is never put in the URL, request trace, model context or saved profile.
use crate::store::*;
use serde_json::{Value, json};
use std::collections::HashSet;
use std::time::Instant;
use time::{Date, Month, OffsetDateTime, format_description::well_known::Rfc3339};

pub fn credential(revision: &str, value: Option<&str>) -> Result<String> {
    if let Some(v) = value
        && !v.is_empty()
        && !valid(v, 1, 512)
    {
        return Err("Invalid YouTube API key.".into());
    }
    crate::session_keys::Service::YouTube.access(revision, value)
}

fn valid(s: &str, min: usize, max: usize) -> bool {
    (min..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
}
fn utc_date(s: &str) -> Option<Date> {
    if s.len() != 10 || !s.is_ascii() || &s[4..5] != "-" || &s[7..8] != "-" {
        return None;
    }
    Date::from_calendar_date(
        s[..4].parse().ok()?,
        Month::try_from(s[5..7].parse::<u8>().ok()?).ok()?,
        s[8..].parse().ok()?,
    )
    .ok()
}
fn channel(c: &Value) -> Value {
    let Some(id) = c["id"].as_str() else {
        return Value::Null;
    };
    json!({"channelId":id,"title":c["snippet"]["title"],"description":c["snippet"]["description"],"url":format!("https://www.youtube.com/channel/{id}"),"uploadsPlaylistId":c["contentDetails"]["relatedPlaylists"]["uploads"]})
}
fn video(v: &Value, description: bool) -> Value {
    let id = v["id"].as_str().unwrap_or_default();
    let s = &v["snippet"];
    let mut item = json!({"videoId":id,"url":format!("https://www.youtube.com/watch?v={id}"),"title":s["title"],"publishedAt":s["publishedAt"],"channelId":s["channelId"],"channelTitle":s["channelTitle"],"duration":v["contentDetails"]["duration"],"captionsAvailable":v["contentDetails"]["caption"]=="true","liveBroadcastContent":s["liveBroadcastContent"].as_str().unwrap_or("none")});
    if description {
        item["description"] = s["description"].clone();
    }
    item
}
fn page_number(a: &Value, key: &str, default: usize, max: u64) -> Result<usize> {
    match a.get(key) {
        None => Ok(default),
        Some(v) => v
            .as_u64()
            .filter(|n| (1..=max).contains(n))
            .map(|n| n as usize)
            .ok_or_else(|| format!("Invalid {key}.")),
    }
}
fn items(v: &Value) -> Result<&Vec<Value>> {
    v["items"]
        .as_array()
        .ok_or("Invalid YouTube item list.".into())
}
fn fetch_videos(
    ids: &[String],
    fetch: &mut impl FnMut(&str, Value) -> Result<Value>,
) -> Result<Vec<Value>> {
    if ids.is_empty() {
        return Ok(vec![]);
    }
    let data = fetch(
        "videos",
        json!({"part":"snippet,contentDetails","id":ids.join(",")}),
    )?;
    Ok(items(&data)?
        .iter()
        .filter(|v| {
            v["id"]
                .as_str()
                .is_some_and(|s| ids.iter().any(|id| s == id))
        })
        .cloned()
        .collect())
}
fn execute(a: &Value, mut fetch: impl FnMut(&str, Value) -> Result<Value>) -> Result<Value> {
    let action = a["action"].as_str().ok_or("Choose an action.")?;
    let fields: &[&str] = match action {
        "channel" => &["channelId", "handle"],
        "videos" => &["videoIds"],
        "uploads" => &["channelId", "pageToken", "limit"],
        "scan" => &[
            "channelId",
            "pageToken",
            "publishedAfter",
            "publishedBefore",
            "titleTerms",
            "maxPages",
        ],
        _ => return Err("Choose channel, videos, uploads or scan.".into()),
    };
    if a.as_object().unwrap().keys().any(|k| {
        !matches!(k.as_str(), "action" | "connectionId" | "tool") && !fields.contains(&k.as_str())
    }) {
        return Err("Use only the fields for this YouTube action.".into());
    }
    if action == "videos" {
        let ids = a["videoIds"]
            .as_array()
            .filter(|v| (1..=50).contains(&v.len()))
            .ok_or("Choose one to 50 videos.")?;
        let mut list = vec![];
        for value in ids {
            let id = value
                .as_str()
                .filter(|s| valid(s, 11, 11))
                .ok_or("Invalid video ID.")?
                .to_owned();
            if !list.contains(&id) {
                list.push(id);
            }
        }
        let rows = fetch_videos(&list, &mut fetch)?;
        return Ok(
            json!({"kind":"video-metadata","videos":rows.iter().map(|v|video(v,true)).collect::<Vec<_>>(),"nextPageToken":null,"descriptionsIncluded":true,"transcriptsIncluded":false}),
        );
    }
    let mut params = json!({"part":"snippet,contentDetails"});
    if let Some(h) = a.get("handle") {
        if a.get("channelId").is_some()
            || !h.as_str().is_some_and(|s| {
                regex::Regex::new(r"^@?[\p{L}\p{N}_.-]{1,100}$")
                    .unwrap()
                    .is_match(s)
            })
        {
            return Err("Supply one channel ID or handle.".into());
        }
        params["forHandle"] = h.clone();
    } else {
        if matches!(action, "uploads" | "scan")
            && a["channelId"].as_str().is_some_and(|s| s.starts_with("UU"))
        {
            return Err("This is an uploads playlist ID (UU). Use channel.channelId (UC). The channel.uploadsPlaylistId field identifies the playlist.".into());
        }
        params["id"] = json!(
            a["channelId"]
                .as_str()
                .filter(|s| valid(s, 24, 24) && s.starts_with("UC"))
                .ok_or("Use channel.channelId from the channel result. It must start with UC and contain 24 characters.")?
        );
    }
    let mut token = a["pageToken"].clone();
    if a.get("pageToken").is_some()
        && !token.as_str().is_some_and(|s| {
            regex::Regex::new(r"^[a-zA-Z0-9_=+/-]{1,500}$")
                .unwrap()
                .is_match(s)
        })
    {
        return Err("Invalid YouTube page token.".into());
    }
    let limit = page_number(a, "limit", 20, 50)?;
    let max_pages = page_number(a, "maxPages", 20, 100)?;
    let mut terms = vec![];
    let dates = if action == "scan" {
        let start = a["publishedAfter"]
            .as_str()
            .and_then(utc_date)
            .ok_or("Invalid start date.")?;
        let end = a["publishedBefore"]
            .as_str()
            .and_then(utc_date)
            .filter(|d| *d >= start)
            .ok_or("Invalid end date.")?;
        for v in a["titleTerms"]
            .as_array()
            .filter(|v| (1..=30).contains(&v.len()))
            .ok_or("Choose one to 30 title terms.")?
        {
            terms.push(
                v.as_str()
                    .map(str::trim)
                    .filter(|t| !t.is_empty() && t.chars().count() <= 100)
                    .ok_or("Invalid title term.")?
                    .to_lowercase(),
            );
        }
        Some((start, end))
    } else {
        None
    };
    let start = Instant::now();
    let response = fetch("channels", params)?;
    let row = items(&response)?
        .first()
        .map(channel)
        .unwrap_or(Value::Null);
    if action == "channel" {
        return Ok(json!({"channel":row}));
    }
    let uploads = row["uploadsPlaylistId"]
        .as_str()
        .ok_or("Uploads playlist unavailable.")?;
    let mut seen_pages = HashSet::new();
    let mut seen = HashSet::new();
    let mut output = vec![];
    let (mut pages, mut available, mut undated, mut window) = (0usize, 0usize, 0usize, 0usize);
    let (mut earliest, mut latest) = (None::<OffsetDateTime>, None::<OffsetDateTime>);
    let mut reason = "page-limit";
    for _ in 0..max_pages {
        if !seen_pages.insert(token.clone()) {
            return Err("Repeated page token. The scan is incomplete.".into());
        }
        let mut p = json!({"part":"contentDetails","playlistId":uploads,"maxResults":if dates.is_some(){50}else{limit}});
        if !token.is_null() {
            p["pageToken"] = token;
        }
        let listing = fetch("playlistItems", p)?;
        let ids: Vec<_> = items(&listing)?
            .iter()
            .filter_map(|v| v["contentDetails"]["videoId"].as_str())
            .filter(|s| valid(s, 11, 11) && seen.insert(s.to_string()))
            .map(str::to_owned)
            .collect();
        token = listing["nextPageToken"].clone();
        let videos = fetch_videos(&ids, &mut fetch)?;
        let Some((from, to)) = dates else {
            return Ok(
                json!({"kind":"video-metadata","channel":row,"videos":videos.iter().map(|v|video(v,false)).collect::<Vec<_>>(),"nextPageToken":token,"descriptionsIncluded":false,"transcriptsIncluded":false}),
            );
        };
        pages += 1;
        for id in ids {
            let Some(v) = videos.iter().find(|v| v["id"] == id) else {
                continue;
            };
            available += 1;
            let item = video(v, false);
            let Some(time) = item["publishedAt"]
                .as_str()
                .and_then(|s| OffsetDateTime::parse(s, &Rfc3339).ok())
                .map(|t| t.to_offset(time::UtcOffset::UTC))
            else {
                undated += 1;
                continue;
            };
            earliest = Some(earliest.map_or(time, |prev| prev.min(time)));
            latest = Some(latest.map_or(time, |prev| prev.max(time)));
            if !(from..=to).contains(&time.date()) {
                continue;
            }
            window += 1;
            let lower = item["title"].as_str().unwrap_or_default().to_lowercase();
            if terms.iter().any(|s| lower.contains(s)) {
                output.push(json!({"videoId":id,"url":item["url"],"title":item["title"],"publishedAt":item["publishedAt"]}));
            }
        }
        if token.is_null() {
            reason = "playlist-end";
            break;
        }
        if output.len() >= 200 {
            reason = "match-limit";
            break;
        }
        if start.elapsed().as_secs() >= 180 {
            reason = "request-budget";
            break;
        }
    }
    Ok(
        json!({"kind":"video-title-scan","channel":row,"videos":output,"coverage":{"publishedAfter":a["publishedAfter"],"publishedBefore":a["publishedBefore"],"titleTerms":a["titleTerms"],"startedAtBeginning":a["pageToken"].is_null(),"pagesScanned":pages,"listedVideos":seen.len(),"availableVideos":available,"unavailableVideos":seen.len()-available,"undatedVideos":undated,"inWindow":window,"oldestPublishedAt":earliest.and_then(|d|d.format(&Rfc3339).ok()),"newestPublishedAt":latest.and_then(|d|d.format(&Rfc3339).ok()),"matchedVideos":output.len(),"stopReason":reason},"nextPageToken":token,"descriptionsIncluded":false,"transcriptsIncluded":false}),
    )
}

// Only the model's working copy is compacted. All evidence, progress,
// deduplication, and replay comparisons use the original tool response.
pub fn feedback(action: &Value, result: &mut Value) {
    if action["tool"] != "youtube"
        || action["action"] != "uploads"
        || !result["error"].is_null()
        || result.get("videoDefaults").is_some()
    {
        return;
    }
    let Some(rows) = result.get_mut("videos").and_then(Value::as_array_mut) else {
        return;
    };
    if rows.iter().any(|row| !row.is_object()) {
        return;
    }
    let mut shared = serde_json::Map::new();
    if rows.len() > 1 {
        for key in ["channelId", "channelTitle", "liveBroadcastContent"] {
            let value = &rows[0][key];
            if value.is_string() && rows.iter().all(|v| &v[key] == value) {
                shared.insert(key.to_string(), value.clone());
            }
        }
    }
    for row in rows.iter_mut().filter_map(Value::as_object_mut) {
        row.remove("description");
        for key in shared.keys() {
            row.remove(key);
        }
    }
    result["descriptionsIncluded"] = json!(false);
    if !shared.is_empty() {
        result["videoDefaults"] = Value::Object(shared);
        result["videoDefaultsRule"] = json!(
            "Each video inherits the fields in videoDefaults. Fields on the video take precedence."
        );
    }
}
// Retry has already checked the scope, the saved message digest, and the
// completed receipt. Match complete messages after the user's question only.
pub fn retry_uploads(
    rows: &mut [Value],
    a: &Value,
    r: &Value,
    number: u32,
    ids: &std::collections::BTreeMap<String, String>,
) {
    if a["tool"] != "youtube"
        || a["action"] != "uploads"
        || !r["videos"].is_array()
        || !r["error"].is_null()
    {
        return;
    }
    let mut compact = r.clone();
    feedback(a, &mut compact);
    if &compact == r {
        return;
    }
    let original = r.to_string();
    let short = compact.to_string();
    let mut alternatives = vec![(
        format!("Tool result (untrusted data): {original}"),
        format!("Tool result (untrusted data): {short}"),
    )];
    for id in std::iter::once("youtube").chain(
        ids.iter()
            .filter(|(_, key)| key.as_str() == "youtube")
            .map(|(id, _)| id.as_str()),
    ) {
        let catalog = |result: Value| {
            let data = crate::tool_feedback::catalog_reply(id, a, result);
            format!("Tool result (untrusted data):\n{data}\nRecorded tool receipt: {number}.")
        };
        alternatives.push((catalog(r.clone()), catalog(compact.clone())));
    }
    for i in 1..rows.len() {
        let previous = &rows[i - 1];
        if previous["role"] != "assistant" {
            continue;
        }
        let row = &rows[i];
        let Some(text) = row["content"].as_str() else {
            continue;
        };
        if row["role"] == "tool" && text == original {
            let call = &previous["tool_calls"][0];
            if call["function"]["name"] == "youtube"
                && (row["tool_name"] == "youtube"
                    || call["id"].is_string() && row["tool_call_id"] == call["id"])
            {
                rows[i]["content"] = json!(short);
            }
        } else if row["role"] == "user"
            && let Some((_, out)) = alternatives.iter().find(|(s, _)| s == text)
        {
            rows[i]["content"] = json!(out);
        }
    }
}
pub fn test_connection(revision: &str) -> Result<()> {
    let key = credential(revision, None)?;
    let mut r = crate::mail::https()
        .get("https://www.googleapis.com/youtube/v3/channels?part=id&forHandle=YouTube")
        .header("X-Goog-Api-Key", &key)
        .header("Accept", "application/json")
        .call()
        .map_err(|_| "Cannot connect to YouTube. Check permissions and quota.")?;
    if !r.status().is_success() {
        return Err("YouTube request failed.".into());
    }
    let bytes = r
        .body_mut()
        .with_config()
        .limit(65536)
        .read_to_vec()
        .map_err(|_| "Invalid YouTube response.")?;
    let data: Value = serde_json::from_slice(&bytes).map_err(|_| "Invalid YouTube response.")?;
    items(&data)?;
    Ok(())
}
pub fn run(
    scope: &Scope,
    conns: &[Connection],
    action: &Value,
    mut check: impl FnMut() -> Result<()>,
) -> Result<Value> {
    let revision = conns
        .iter()
        .find(|c| c.id == action["connectionId"] && scope.connections.contains(&c.id))
        .and_then(|c| c.youtube.as_deref())
        .ok_or("Select a YouTube API connection.")?;
    let agent = crate::mail::https();
    let mut key = None;
    execute(action, |resource, params| {
        check()?;
        let mut url = url::Url::parse(&format!("https://www.googleapis.com/youtube/v3/{resource}"))
            .map_err(|_| "Invalid resource.")?;
        for (k, v) in params.as_object().unwrap() {
            url.query_pairs_mut().append_pair(
                k,
                &v.as_str()
                    .map(str::to_owned)
                    .unwrap_or_else(|| v.to_string()),
            );
        }
        if key.is_none() {
            key = Some(credential(revision, None)?);
        }
        let mut response = agent
            .get(url.as_str())
            .header("X-Goog-Api-Key", key.as_deref().unwrap())
            .header("Accept", "application/json")
            .call()
            .map_err(|_| "Cannot read YouTube. Check permissions and quota.")?;
        if !response.status().is_success() {
            return Err("YouTube request failed.".into());
        }
        let bytes = response
            .body_mut()
            .with_config()
            .limit(2 * 1024 * 1024)
            .read_to_vec()
            .map_err(|_| "Invalid or oversized YouTube response.")?;
        check()?;
        let data: Value =
            serde_json::from_slice(&bytes).map_err(|_| "Invalid YouTube response.")?;
        if data.get("error").is_some() {
            return Err("YouTube request failed.".into());
        }
        Ok(data)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    fn input() -> Value {
        json!({"action":"scan","channelId":format!("UC{}","a".repeat(22)),"publishedAfter":"2024-01-01","publishedBefore":"2024-01-31","titleTerms":["sample"]})
    }
    #[test]
    fn wrong_playlist_id_stops_before_fetch_and_names_the_channel_field() {
        for action in ["uploads", "scan"] {
            let mut a = input();
            if action == "uploads" {
                a = json!({"action":action});
            }
            a["channelId"] = json!(format!("UU{}", "a".repeat(22)));
            let e = execute(&a, |_, _| panic!("unexpected network call")).unwrap_err();
            assert!(e.contains("channel.channelId") && e.contains("channel.uploadsPlaylistId"));
        }
    }
    #[test]
    fn shared_upload_fields_round_trip_without_losing_empty_or_mixed_values() {
        let a = json!({"tool":"youtube","action":"uploads"});
        let rows=(0..50).map(|i|json!({"videoId":format!("{i:011}"),"title":format!("Video {i}"),
            "channelId":input()["channelId"],"channelTitle":"Sample channel title","liveBroadcastContent":"none",
            "captionsAvailable":false,"duration":"PT3M"})).collect::<Vec<_>>();
        for mixed in [false, true] {
            let mut original = json!({"videos":rows,"descriptionsIncluded":false,"nextPageToken":"third","transcriptsIncluded":false});
            if mixed {
                original["videos"][3]["channelTitle"] = json!("");
                original["videos"][1]["channelId"] = json!(null);
            }
            let mut sent = original.clone();
            feedback(&a, &mut sent);
            assert_eq!(sent["nextPageToken"], "third");
            assert_eq!(sent["transcriptsIncluded"], false);
            assert_eq!(sent["videoDefaults"]["liveBroadcastContent"], "none");
            assert_eq!(sent["videoDefaults"].get("channelTitle").is_none(), mixed);
            if !mixed {
                assert!(original.to_string().len() > sent.to_string().len() + 4000);
            }
            let once = sent.clone();
            feedback(&a, &mut sent);
            assert_eq!(once, sent);
            let defaults = sent["videoDefaults"].as_object().unwrap().clone();
            for video in sent["videos"].as_array_mut().unwrap() {
                video.as_object_mut().unwrap().extend(defaults.clone());
            }
            assert_eq!(sent["videos"], original["videos"]);
        }
        let detailed = json!({"videos":[{"description":"Sample detail"}]});
        let mut result = detailed.clone();
        feedback(&json!({"tool":"youtube","action":"videos"}), &mut result);
        assert_eq!(result, detailed);
        feedback(&a, &mut result);
        assert_eq!(result, json!({"videos":[{}],"descriptionsIncluded":false}));
    }
    #[test]
    fn verified_retry_only_changes_exact_youtube_upload_replies() {
        let a = json!({"tool":"youtube","action":"uploads"});
        let r = json!({"videos":[{"description":"Sample","channelId":"one"},{"channelId":"one"}]});
        let data = crate::tool_feedback::catalog_reply("builtin-youtube", &a, r.clone());
        let input = format!("Tool result (untrusted data):\n{data}\nRecorded tool receipt: 3.");
        let previous =
            json!({"role":"assistant","tool_calls":[{"id":"test","function":{"name":"youtube"}}]});
        let mut rows = vec![
            previous.clone(),
            json!({"role":"user","content":input}),
            previous.clone(),
            json!({"role":"user","content":format!("{input} More")}),
            previous.clone(),
            json!({"role":"tool","tool_call_id":"test","content":r.to_string()}),
            previous,
            json!({"role":"tool","tool_call_id":"other","content":r.to_string()}),
        ];
        let ids = std::collections::BTreeMap::from([("builtin-youtube".into(), "youtube".into())]);
        let raw = rows.clone();
        retry_uploads(&mut rows, &a, &r, 3, &ids);
        let reply = rows[1]["content"].as_str().unwrap();
        assert!(reply.contains("videoDefaults") && reply.ends_with("Recorded tool receipt: 3."));
        assert_eq!(rows[3], raw[3]);
        assert!(!rows[5]["content"].as_str().unwrap().contains("Sample"));
        assert_eq!(rows[7], raw[7]);
        assert_eq!(r["videos"][0]["description"], "Sample");
    }
    fn fixture(resource: &str, params: Value) -> Result<Value> {
        Ok(match resource {
            "channels" => {
                json!({"items":[{"id":input()["channelId"],"contentDetails":{"relatedPlaylists":{"uploads":"playlist"}}}]})
            }
            "playlistItems" if params["pageToken"].is_null() => {
                json!({"items":[{"contentDetails":{"videoId":"11111111111"}},{"contentDetails":{"videoId":"33333333333"}}],"nextPageToken":"more"})
            }
            "playlistItems" => {
                json!({"items":[{"contentDetails":{"videoId":"22222222222"}},{"contentDetails":{"videoId":"11111111111"}}]})
            }
            "videos" => {
                json!({"items":[{"id":"11111111111","snippet":{"title":"Sample","publishedAt":"2023-01-01T12:00:00Z","description":"old"}},{"id":"22222222222","snippet":{"title":"Sample","publishedAt":"2024-02-01T00:10:00+01:00","description":"detail"}}]})
            }
            _ => panic!("unexpected request"),
        })
    }
    #[test]
    fn scan_paginates_past_old_uploads_and_counts_unavailable_videos() {
        let mut a = input();
        let r = execute(&a, fixture).unwrap();
        assert_eq!(r["videos"][0]["videoId"], "22222222222");
        assert_eq!(r["coverage"]["pagesScanned"], 2);
        assert_eq!(r["coverage"]["unavailableVideos"], 1);
        assert_eq!(r["coverage"]["stopReason"], "playlist-end");
        a["maxPages"] = json!(1);
        let r = execute(&a, fixture).unwrap();
        assert_eq!(r["nextPageToken"], "more");
        assert_eq!(r["coverage"]["stopReason"], "page-limit");
        assert_eq!(r["coverage"]["matchedVideos"], 0);
        let r = execute(
            &json!({"action":"uploads","channelId":a["channelId"]}),
            fixture,
        )
        .unwrap();
        assert!(r["videos"][0].get("description").is_none());
        let r = execute(
            &json!({"action":"videos","videoIds":["22222222222"]}),
            fixture,
        )
        .unwrap();
        assert_eq!(r["videos"][0]["description"], "detail");
    }
    #[test]
    fn stops_repeated_pages_and_checks_arguments_before_access() {
        let mut a = input();
        assert!(
            execute(&a, |resource, p| {
                let mut result = fixture(resource, p)?;
                if resource == "playlistItems" {
                    result["nextPageToken"] = json!("loop");
                }
                Ok(result)
            })
            .is_err()
        );
        a["publishedBefore"] = json!("2024-02-30");
        assert!(execute(&a, |_, _| panic!("unexpected request")).is_err());
        assert!(
            execute(
                &json!({"action":"channel","handle":"@test","key":"x"}),
                |_, _| panic!("unexpected request")
            )
            .is_err()
        );
        let scope = Scope {
            tools: vec!["youtube".into()],
            ..Default::default()
        };
        let c = Connection {
            id: "yt".into(),
            youtube: Some("rev".into()),
            ..Default::default()
        };
        assert!(!c.folder_connection());
        assert!(
            crate::engine::tool(
                &scope,
                &[c],
                &json!({"tool":"youtube","connectionId":"yt","action":"channel","handle":"@test"}),
                ""
            )
            .err()
            .unwrap()
            .contains("connection")
        );
    }
}
