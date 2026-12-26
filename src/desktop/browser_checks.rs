use super::store::Result;
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::Value;

pub const PLAN: &str = "Only when Browser Checks is granted, for HTML drafts. Supply an array of browser_checks steps for interactive behavior. Original assertions rerun on revisions.";
pub fn validate(steps: &Value) -> Result<()> {
    let list = steps
        .as_array()
        .filter(|v| (1..=100).contains(&v.len()))
        .ok_or("Supply 1–100 browser steps.")?;
    if steps.to_string().len() > 6 * 1024 * 1024 {
        return Err("The step list exceeds 6 MB.".into());
    }
    let mut assertion = false;
    let mut snapshots = std::collections::HashSet::new();
    let mut backups = std::collections::HashSet::new();
    for s in list {
        let fields = s.as_object().ok_or("Expected a browser step.")?;
        let action = s["action"].as_str().ok_or("Missing browser action.")?;
        let allowed: &[&str] = match action {
            "click" | "reload" => &[],
            "assert" => &["count", "text", "value", "visible"],
            "fill" => &["value"],
            "upload" => &["name", "mime", "text", "base64"],
            "canvasSnapshot" | "canvasChanged" | "download" | "restore" => &["key"],
            "draw" => &["points"],
            _ => return Err("Unknown browser action.".into()),
        };
        if fields.keys().any(|k| {
            k != "action"
                && !(k == "selector" && action != "reload")
                && !allowed.contains(&k.as_str())
        }) {
            return Err("Unexpected browser step argument.".into());
        }
        if action != "reload"
            && s["selector"]
                .as_str()
                .is_none_or(|v| v.trim().is_empty() || v.len() > 1000)
        {
            return Err("Supply a CSS selector.".into());
        }
        let text = |k: &str| s[k].as_str().is_some_and(|v| v.len() <= 100000);
        match action {
            "assert" => {
                if !allowed.iter().any(|k| fields.contains_key(*k))
                    || allowed.iter().any(|k| {
                        fields.contains_key(*k)
                            && !match *k {
                                "count" => s[*k].is_u64(),
                                "visible" => s[*k].is_boolean(),
                                _ => text(k),
                            }
                    })
                {
                    return Err(
                        "Supply an explicit text, value, count or visibility assertion.".into(),
                    );
                }
                assertion = true;
            }
            "fill" if !text("value") => return Err("Supply a field value.".into()),
            "upload" => {
                if s["name"].as_str().is_none_or(|n| {
                    n.is_empty()
                        || n.len() > 120
                        || n.contains(['/', '\\'])
                        || n.chars().any(char::is_control)
                }) || fields.get("mime").is_some_and(|m| {
                    m.as_str()
                        .is_none_or(|t| t.len() > 120 || t.chars().any(char::is_control))
                }) || fields.contains_key("text") == fields.contains_key("base64")
                    || !(s["text"].as_str().is_some_and(|v| v.len() <= 4194304)
                        || s["base64"]
                            .as_str()
                            .is_some_and(|v| STANDARD.decode(v).is_ok_and(|b| b.len() <= 4194304)))
                {
                    return Err(
                        "Supply a file name and up to 4 MB of text or base64 fixture data.".into(),
                    );
                }
            }
            "draw" => {
                if s["points"].as_array().is_none_or(|p| {
                    !(2..=500).contains(&p.len())
                        || p.iter().any(|pair| {
                            pair.as_array().is_none_or(|xy| {
                                xy.len() != 2
                                    || xy.iter().any(|n| n.as_f64().is_none_or(|v| v < 0.))
                            })
                        })
                }) {
                    return Err("Supply 2–500 pairs of canvas coordinates.".into());
                }
            }
            "canvasSnapshot" | "canvasChanged" | "download" | "restore" => {
                let key = s["key"]
                    .as_str()
                    .filter(|v| {
                        !v.is_empty()
                            && v.len() <= 80
                            && v.bytes()
                                .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-'))
                    })
                    .ok_or("Supply a snapshot key.")?;
                match action {
                    "canvasSnapshot" => {
                        snapshots.insert(key);
                    }
                    "download" => {
                        backups.insert(key);
                    }
                    "canvasChanged" if snapshots.contains(key) => assertion = true,
                    "restore" if backups.contains(key) => {}
                    _ => return Err("Capture the matching snapshot or backup first.".into()),
                }
            }
            _ => {}
        }
    }
    assertion
        .then_some(())
        .ok_or_else(|| "Include an assertion or canvas change check.".into())
}
pub fn verify_steps(plan: &Value, check: &Value) -> Result<()> {
    let incomplete = "Incomplete interaction report.";
    let actions = plan.as_array().ok_or(incomplete)?;
    let steps = check["steps"].as_array().ok_or(incomplete)?;
    let passed = check["passed"].as_bool().ok_or(incomplete)?;
    if steps.is_empty()
        || steps.len() > actions.len()
        || passed && steps.len() != actions.len()
        || check["completed"] != steps.len() - usize::from(!passed)
        || check["skipped"] != actions.len() - steps.len()
        || check["storage"] != "isolated-test"
    {
        return Err(incomplete.into());
    }
    for (n, s) in steps.iter().enumerate() {
        let failed = !passed && n + 1 == steps.len();
        if s["index"] != n
            || s["action"] != actions[n]["action"]
            || s["status"] != if failed { "failed" } else { "passed" }
            || failed && !s["error"].is_string()
            || s["startedAt"]
                .as_u64()
                .zip(s["finishedAt"].as_u64())
                .is_none_or(|(a, b)| b < a)
        {
            return Err(incomplete.into());
        }
    }
    Ok(())
}

// Return the earliest failed step, or the desktop run when both pass.
// Both complete timelines remain in review for inspection.
pub fn report(metrics: Value) -> Value {
    use serde_json::json;
    let passed = crate::engine::layout_passed(&metrics);
    let mut result = json!({"passed":passed,"status":if passed{"passed"}else{"failed"},"storage":"isolated-test"});
    if let Some(size) = metrics
        .as_array()
        .into_iter()
        .flatten()
        .filter(|v| v["interactions"].is_object())
        .min_by_key(|v| {
            (
                v["interactions"]["passed"] == true,
                v["interactions"]["completed"].as_u64(),
            )
        })
    {
        let check = &size["interactions"];
        result["steps"] = check["steps"].clone();
        result["skipped"] = check["skipped"].clone();
        result["width"] = size["width"].clone();
    }
    result["review"] = metrics;
    result
}

pub fn receipt(action: &Value) -> [u8; 32] {
    use sha2::{Digest, Sha256};
    Sha256::digest(
        serde_json::json!([
            action["connection"],
            action["workspaceId"],
            action["path"],
            action["artifactId"],
            action["files"],
            action["steps"]
        ])
        .to_string()
        .as_bytes(),
    )
    .into()
}
pub fn schema(description: &Value) -> Value {
    serde_json::json!({"type":"array","description":description,"minItems":1,"maxItems":100,"items":{
        "type":"object","additionalProperties":false,"required":["action"],"properties":{
            "action":{"type":"string","enum":["click","fill","assert","upload","download","restore","draw","canvasSnapshot","canvasChanged","reload"]},
            "selector":{"type":"string"},"name":{"type":"string"},"text":{"type":"string"},"base64":{"type":"string"},"mime":{"type":"string"},"value":{"type":"string"},"key":{"type":"string"},"visible":{"type":"boolean"},"count":{"type":"integer","minimum":0},
            "points":{"type":"array","items":{"type":"array","items":{"type":"number","minimum":0},"minItems":2,"maxItems":2}}
        }
    }})
}
#[test]
fn validate_before_render() {
    use serde_json::json;
    for invalid in [
        json!([{"action":"click","selector":"button"}]),
        json!([{"action":"assert","selector":"form","script":"x","count":1}]),
        json!([{"action":"canvasChanged","selector":"canvas","key":"x"}]),
        json!([{"action":"upload","name":"../out","selector":"input","text":"a"},{"action":"assert","selector":"form","count":1}]),
    ] {
        assert!(validate(&invalid).is_err());
    }
    let a = json!({"path":"x.html","connection":"one","steps":[{"action":"assert","selector":"h1","text":"Hello"}]});
    assert!(validate(&a["steps"]).is_ok());
    let mut b = a.clone();
    b["steps"][0]["text"] = json!("Other");
    assert_ne!(receipt(&a), receipt(&b));
}
#[cfg(target_os = "macos")]
#[test]
#[ignore = "Requires a standalone macOS snapshot worker"]
fn interactive_documents() {
    use serde_json::json;
    let broken = r#"<!doctype html><style>button{position:absolute;left:10px;top:10px;width:140px;height:44px}p{color:rgb(245,245,245);margin-top:80px}@media(max-width:500px){button{height:18px}}</style><button id="covered">Hidden</button><button>Front</button><p>Light text</p><div id="same">One</div><div id="same">Two</div>"#;
    let metrics = crate::platform::audit(broken).unwrap();
    for (idx, row) in metrics.as_array().unwrap().iter().enumerate() {
        let problems = row["issues"].to_string();
        for expected in ["duplicate element ID", "covered by", "text contrast"] {
            assert!(problems.contains(expected), "{problems}");
        }
        assert_eq!(problems.contains("small touch target"), idx == 1);
    }
    let html = r#"<!doctype html><style>button,input{width:150px;height:44px}canvas{display:block}</style><input id="field"><button onclick="localStorage.setItem('test',document.querySelector('#field').value);document.querySelector('output').textContent=localStorage.getItem('test')">Save</button><output></output><script>document.querySelector('output').textContent=localStorage.getItem('test')||'Empty'</script>
    <input type="file" onchange="this.files[0].text().then(t=>document.querySelector('output').textContent=t)">
    <a href="data:text/plain,Backup" download="copy.txt">Backup</a>
    <canvas width="80" height="60" onpointermove="this.getContext('2d').fillRect(0,0,6,6)"></canvas>"#;
    let steps = json!([
        {"action":"fill","selector":"#field","value":"Outline"},
        {"action":"click","selector":"button"},
        {"action":"assert","selector":"output","text":"Outline","visible":true},
        {"action":"upload","selector":"[type=file]","text":"Paper","name":"notes.txt"},
        {"action":"assert","selector":"output","text":"Paper"},
        {"action":"canvasSnapshot","selector":"canvas","key":"before"},
        {"action":"draw","selector":"canvas","points":[[1,3],[4,8]]},
        {"action":"canvasChanged","selector":"canvas","key":"before"},
        {"action":"download","selector":"a","key":"backup"},
        {"action":"reload"},
        {"action":"assert","selector":"output","text":"Outline"},
        {"action":"restore","selector":"[type=file]","key":"backup"},
        {"action":"assert","selector":"output","text":"Backup"}
    ]);
    let report = crate::platform::web_report(html, None, Some(&steps)).unwrap();
    assert!(crate::engine::layout_passed(&report), "{report}");
    for size in report.as_array().unwrap() {
        let steps = &size["interactions"]["steps"];
        assert_eq!(steps[9]["action"], "reload");
        assert_eq!(steps[9]["status"], "passed");
        assert_eq!(steps[12]["action"], "assert");
        assert!(steps[3].get("text").is_none());
    }
    // The application can replace its entire document after a click. Keep
    // the check cursor and values in the same disposable test session.
    use base64::Engine as _;
    let start = r#"<!doctype html><style>button,input{height:44px;width:120px}</style>
        <button onclick="sessionStorage.setItem('flag','active');location.assign('steps/next.html?q=abc')">Start</button>"#;
    let next = r#"<!doctype html><style>input,a{display:block;height:48px;width:148px}</style>
        <output></output>
        <script>
        setTimeout(()=>{
          const field=document.createElement('input');
          field.oninput=()=>{document.querySelector('output').textContent=
              field.value+location.search+sessionStorage.getItem('flag')};
          document.body.append(field);
        },550);
        </script>
        <a id="absent" href="/missing.html">Missing</a>
        <a id="escape" href="bb-asset://other/index.html">Other</a>
        <a id="back" href="../start%20here.htm">Return</a>"#;
    let files=json!({"":"start here.htm","steps/next.html":["text/html",base64::engine::general_purpose::STANDARD.encode(next)]}).to_string();
    let plan = json!([
        {"action":"click","selector":"button"},
        {"action":"fill","selector":"input","value":"OK"},
        {"action":"assert","selector":"output","text":"OK?q=abcactive"},
        {"action":"click","selector":"#absent"},
        {"action":"click","selector":"#escape"},
        {"action":"click","selector":"#back"},
        {"action":"assert","selector":"button","text":"Start"}
    ]);
    let checked = crate::platform::asset_report(start, None, Some(&plan), &files).unwrap();
    for size in checked.as_array().unwrap() {
        verify_steps(&plan, &size["interactions"]).unwrap();
        assert_eq!(size["interactions"]["passed"], true, "{size}");
    }
    let lazy = r#"<!doctype html><button style="width:90px;height:44px" onclick="setTimeout(()=>document.querySelector('output').outerHTML='<output>Loaded</output>',250)">Start</button><output>Waiting</output>"#;
    let delayed = json!([{"action":"click","selector":"button"},{"action":"assert","selector":"output","text":"Loaded"}]);
    let delayed = crate::platform::web_report(lazy, None, Some(&delayed)).unwrap();
    assert!(crate::engine::layout_passed(&delayed), "{delayed}");
    let failed = json!([{"action":"assert","selector":"output","text":"Empty"},{"action":"assert","selector":"output","text":"Outline"},{"action":"click","selector":"button"}]);
    let report = crate::platform::web_report(html, None, Some(&failed)).unwrap();
    assert!(!crate::engine::layout_passed(&report));
    for size in report.as_array().unwrap() {
        assert_eq!(size["interactions"]["completed"], 1);
        assert_eq!(size["interactions"]["skipped"], 1);
        assert_eq!(size["interactions"]["steps"][1]["error"], "Text differs");
    }
}

#[test]
fn incomplete_or_misordered_checks_are_rejected_and_mobile_failure_wins() {
    use serde_json::json;
    let plan = json!([{"action":"click"},{"action":"assert"}]);
    let mut ok = json!({"passed":true,"completed":2,"skipped":0,"storage":"isolated-test","steps":[
        {"index":0,"action":"click","status":"passed","startedAt":100,"finishedAt":130},
        {"index":1,"action":"assert","status":"passed","startedAt":130,"finishedAt":241}]});
    verify_steps(&plan, &ok).unwrap();
    let mut mobile = ok.clone();
    mobile["steps"][1]["status"] = json!("failed");
    mobile["steps"][1]["error"] = json!("Text differs");
    mobile["passed"] = json!(false);
    mobile["completed"] = json!(1);
    verify_steps(&plan, &mobile).unwrap();
    let result = report(
        json!([{"width":1440,"interactions":ok,"issues":[]},{"width":390,"interactions":mobile,"issues":["Interaction check failed"]}]),
    );
    assert_eq!(result["width"], 390);
    assert_eq!(result["steps"][1]["error"], "Text differs");
    assert_eq!(result["status"], "failed");
    ok["steps"][0]["index"] = json!(1);
    assert!(verify_steps(&plan, &ok).is_err());
    mobile["steps"].as_array_mut().unwrap().pop();
    assert!(verify_steps(&plan, &mobile).is_err());
}
