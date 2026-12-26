//! Derive the review from this run's receipts, never from the current agent
//! configuration or a model's claim that it wrote an item.
use crate::{
    crawler, progress,
    run_report::{clean, counts, status},
    store::Chat,
};
use serde_json::Value;
use std::{
    collections::{BTreeMap, BTreeSet},
    fmt::Write,
};

fn text(v: &Value) -> String {
    match v {
        Value::Number(n) => n.to_string(),
        Value::String(s) if !s.is_empty() => clean(s).replace(['[', ']', '*', '\x60'], ""),
        _ => "—".into(),
    }
}
fn url(v: &Value) -> Option<String> {
    let mut u = url::Url::parse(v.as_str()?).ok()?;
    if !matches!(u.scheme(), "http" | "https") || !u.has_host() {
        return None;
    }
    let _ = u.set_username("");
    let _ = u.set_password(None);
    u.set_query(None);
    u.set_fragment(None);
    Some(clean(u.as_str()))
}
fn num(x: Option<f64>) -> String {
    x.filter(|n| n.is_finite())
        .map(|n| {
            let formatted = format!("{n:.2}");
            match formatted.trim_end_matches('0').trim_end_matches('.') {
                "-0" => "0".to_owned(),
                value => value.to_owned(),
            }
        })
        .unwrap_or_else(|| "—".into())
}
fn ratio(n: Option<f64>, d: Option<f64>, factor: f64) -> String {
    num(n
        .zip(d)
        .filter(|(_, v)| *v > 0.)
        .map(|(n, d)| n * factor / d))
}
fn pass(value: Option<bool>) -> &'static str {
    match value {
        Some(true) => "Pass",
        Some(false) => "Fail",
        None => "Unavailable",
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Comparison {
    owner: String,
    run: String,
    steps: u32,
    minutes: u32,
    computer: bool,
    pub next: Option<i64>,
    previous: Option<Previous>,
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
struct Previous {
    run: String,
    status: String,
    values: BTreeMap<String, f64>,
}
pub fn comparison(
    store: &crate::store::Store,
    c: &Chat,
    scope: &crate::store::Scope,
) -> Comparison {
    // Freeze numeric results only, never prior prompts, tool results or drafts.
    let previous = store
        .chats
        .iter()
        .filter(|p| {
            p.agent == c.agent
                && !p.id.is_empty()
                && p.id != c.id
                && !p.archived
                && !p.checkpoint.running
                && p.updated > 0
                && p.updated <= c.updated
                && crate::run_report::available(p)
        })
        .max_by_key(|p| p.updated)
        .map(|p| Previous {
            run: p.id.clone(),
            status: status(p, false).into(),
            values: measure(p)
                .into_iter()
                .filter_map(|(key, n)| n.map(|v| (key.to_owned(), v)))
                .collect(),
        });
    Comparison {
        owner: c.agent.clone(),
        run: c.id.clone(),
        steps: scope.steps,
        minutes: scope.minutes,
        computer: scope.tools.iter().any(|t| t == "computer"),
        next: None,
        previous,
    }
}
fn measure(c: &Chat) -> Vec<(&'static str, Option<f64>)> {
    let (requests, calls, errors) = counts(c);
    let usage = c
        .events
        .iter()
        .filter_map(|e| e.get("usage"))
        .collect::<Vec<_>>();
    let total = |key: &str| -> Option<f64> {
        if requests == 0 || requests != usage.len() {
            return None;
        }
        usage.iter().map(|u| u[key].as_f64()).sum()
    };
    let input = total("input");
    let fresh = total("fresh");
    let cached = input.zip(fresh).filter(|(a, b)| a >= b).map(|(a, b)| a - b);
    let elapsed = c.messages.iter().map(|m| m.duration_ms as f64).sum::<f64>();
    let elapsed = (elapsed > 0.).then_some(elapsed);
    let tools = c.events.iter().filter(|e| e["action"]["tool"].is_string());
    let duration: Option<f64> = tools.clone().map(|e| e["durationMs"].as_f64()).sum();
    let prompt = total("promptMs");
    let generation = total("generationMs");
    let share = |a: Option<f64>, b: Option<f64>, scale: f64| {
        a.zip(b)
            .filter(|(_, b)| *b > 0.)
            .map(|(a, b)| scale * a / b)
    };
    let mut values = Vec::new();
    let mut set = |key: &'static str, n: Option<f64>| {
        values.push((key, n.filter(|n| n.is_finite())));
    };
    set("Elapsed seconds", elapsed.map(|n| n / 1000.));
    set("Model requests", Some(requests as f64));
    set(
        "Initial input tokens",
        usage.first().and_then(|u| u["input"].as_f64()),
    );
    set(
        "Initial prompt seconds",
        usage
            .first()
            .and_then(|u| u["promptMs"].as_f64())
            .map(|v| v / 1000.),
    );
    set(
        "Peak input tokens",
        usage
            .iter()
            .filter_map(|u| u["input"].as_f64())
            .reduce(f64::max),
    );
    set("Total input tokens", input);
    set("Cached tokens", cached);
    set("New input tokens", fresh);
    set("Generated tokens", total("output"));
    set("Cache reuse %", share(cached, input, 100.));
    set("New tokens/s", share(fresh, prompt, 1000.));
    set("Prompt seconds", prompt.map(|n| n / 1000.));
    set("Prompt share %", share(prompt, elapsed, 100.));
    set("Generation seconds", generation.map(|n| n / 1000.));
    set("Generation share %", share(generation, elapsed, 100.));
    set("Tool seconds", duration.map(|n| n / 1000.));
    set("Tool share %", share(duration, elapsed, 100.));
    set("Tool calls", Some(calls as f64));
    set(
        "Successful tool calls",
        Some(
            tools
                .clone()
                .filter(|e| {
                    e["durationMs"].is_number()
                        && !progress::failed(&e["result"], e["error"].as_str())
                })
                .count() as f64,
        ),
    );
    set("Failed tool calls", Some(errors as f64));
    set(
        "Computer Use calls",
        Some(
            tools
                .clone()
                .filter(|e| e["action"]["tool"] == "computer")
                .count() as f64,
        ),
    );
    set(
        "Human assistance requests",
        Some(
            tools
                .clone()
                .flat_map(|e| e["browserCheckEvents"].as_array().into_iter().flatten())
                .filter(|e| e["event"] == "requested")
                .count() as f64,
        ),
    );
    set(
        "Searches",
        Some(
            tools
                .clone()
                .filter(|e| {
                    matches!(
                        e["action"]["tool"].as_str(),
                        Some("search" | "search_engine")
                    )
                })
                .count() as f64,
        ),
    );
    set(
        "Saved sources reused",
        Some(
            tools
                .filter(|e| {
                    e["result"]["cached"] == true
                        && e["result"]["live"] == false
                        && !progress::failed(&e["result"], e["error"].as_str())
                })
                .count() as f64,
        ),
    );
    let mut seen = BTreeSet::new();
    let (mut all, mut repeats, mut repeated) = (Some(0.), Some(0.), 0usize);
    for (i, e) in c.events.iter().enumerate() {
        let r = &e["result"];
        if e["action"]["tool"] != "research_browser" || progress::failed(r, e["error"].as_str()) {
            continue;
        }
        let elapsed = next_prompt(&c.events[i + 1..]);
        all = all.zip(elapsed).map(|(a, b)| a + b);
        if r["cached"] != true
            && let Some(version) = browser_version(e)
            && !seen.insert(version)
        {
            repeated += 1;
            repeats = repeats.zip(elapsed).map(|(a, b)| a + b);
        }
    }
    set("Repeat browser captures", Some(repeated as f64));
    set("Prompt seconds after browser reads", all);
    set("Prompt seconds after repeated versions", repeats);
    values
}

fn browser_version(event: &Value) -> Option<u64> {
    event["result"]["versionId"]
        .as_u64()
        .filter(|v| *v > 0)
        .or_else(|| crawler::pages(event).next().map(crawler::version_id))
}
fn next_prompt(tail: &[Value]) -> Option<f64> {
    let mut sent = false;
    for event in tail {
        if event["action"]["tool"].is_string() || event["error"].is_string() {
            return None;
        }
        if event.get("request").is_some() {
            if sent {
                return None;
            }
            sent = true;
        }
        if sent && let Some(usage) = event.get("usage") {
            return usage["promptMs"]
                .as_f64()
                .filter(|v| *v >= 0.)
                .map(|n| n / 1000.);
        }
    }
    None
}

pub fn review(s: &mut String, c: &Chat, live: bool) {
    let (requests, calls, failures) = counts(c);
    let mut usage = vec![];
    let mut tools = vec![];
    let mut browser = String::new();
    let mut captures = BTreeSet::new();
    let mut contexts = BTreeSet::new();
    let mut queries = 0;
    let mut matches = 0;
    let mut links = BTreeMap::new();
    let mut versions = BTreeSet::new();
    let mut findings = BTreeMap::new();
    let mut questions = BTreeMap::new();
    let mut people = BTreeSet::new();
    let mut relations = BTreeSet::new();
    let mut confirmed = BTreeSet::new();
    let mut identities = BTreeMap::new();
    let mut invalid = 0;
    let mut retries = 0;
    let mut research = false;
    let mut goal = None;
    let mut failures_text = String::new();
    let mut models = BTreeSet::new();
    for (i, e) in c.events.iter().enumerate() {
        if let Some(u) = e.get("usage") {
            usage.push(u);
        }
        if let Some(a) = e["request"]["model"].as_str() {
            models.insert(clean(a));
        }
        if let Some(met) = e["goalAssessment"]["met"].as_bool() {
            goal = Some(met);
        }
        if e["retry"].is_string() {
            retries += 1;
        }
        if e["error"].is_string() && e.get("tool_calls").is_some() {
            invalid += 1;
        }
        if let Some(records) = e["contextDelivery"]["records"].as_array() {
            for r in records {
                contexts.insert((text(&r["id"]), text(&r["revision"])));
            }
        }
        let a = &e["action"];
        let r = &e["result"];
        let Some(id) = a["tool"].as_str() else {
            continue;
        };
        tools.push(e);
        let failed = progress::failed(r, e["error"].as_str());
        let counts = identities.entry(clean(id)).or_insert((0usize, 0usize));
        counts.0 += 1;
        counts.1 += usize::from(failed);
        let index = i + 1;
        if failed {
            let message = e
                .get("error")
                .or_else(|| r.get("error"))
                .map(text)
                .unwrap_or_else(|| "Failed".into());
            let _ = write!(failures_text, "\n| {index} | {} | {message} |", clean(id));
        }
        if id == "research_plan" {
            research = true;
        }
        if matches!(id, "search" | "search_engine") {
            queries += 1;
            if !failed && let Some(items) = r["results"].as_array() {
                matches += items.len();
                for v in items {
                    if let Some(address) = url(&v["url"]) {
                        links.entry(address).or_insert_with(|| text(&v["title"]));
                    }
                }
            }
        }
        if id == "research_browser" {
            let address = url(&r["url"])
                .or_else(|| url(&a["url"]))
                .unwrap_or_else(|| "—".into());
            let v = browser_version(e);
            let outcome = if failed {
                "Failed"
            } else if r["cached"] == true {
                "Saved source"
            } else if v.is_some_and(|id| !captures.insert(id)) {
                "Repeat"
            } else if v.is_some() {
                "Captured"
            } else {
                "No version"
            };
            let _ = write!(
                browser,
                "\n| {index} | {} | {address} | {} | {outcome} | {} | {} |",
                text(&a["action"]),
                v.map_or_else(|| "—".into(), |n| n.to_string()),
                num(r["controls"].as_array().map(|a| a.len() as f64)),
                num(next_prompt(&c.events[index..]))
            );
        }
        if failed {
            continue;
        }
        versions.extend(crawler::pages(e).map(crawler::version_id));
        if id == "research_plan" {
            let receipt = &r["citation"];
            if let (Some(key), Some(address)) = (receipt["key"].as_str(), url(&receipt["url"]))
                && receipt["quote"]
                    .as_str()
                    .is_some_and(|q| !q.trim().is_empty())
                && receipt["versionId"].as_u64().is_some_and(|n| n > 0)
            {
                let conflict = r["conflict"].is_object()
                    || r["comparison"].as_array().is_some_and(|vs| vs.len() > 1);
                let row = format!(
                    "| {} | {} | {} | {address} | {} | {} |",
                    text(&receipt["key"]),
                    text(&receipt["text"]),
                    text(&receipt["quote"]),
                    text(&receipt["versionId"]),
                    if conflict { "Conflict" } else { "—" }
                );
                findings.insert(key, row);
            }
            if r["saved"] == true {
                for row in r["updates"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter(|u| u["action"] == "question")
                {
                    if let Some(key) = row["key"].as_str() {
                        if row["resolvedBy"].is_string() {
                            questions.remove(key);
                        } else {
                            questions.insert(key, (text(&row["text"]), text(&row["nextStep"])));
                        }
                    }
                }
            }
        }
        if matches!(id, "family" | "research_plan") {
            for change in r["graph"]
                .as_array()
                .into_iter()
                .flatten()
                .chain(std::iter::once(r))
            {
                let Some(key) = change["id"].as_str() else {
                    continue;
                };
                if !change["entry"].is_object() {
                    continue;
                }
                match change["kind"].as_str() {
                    Some("person") => {
                        people.insert(key);
                    }
                    Some("relationship") => {
                        relations.insert(key);
                        if change["entry"]["confirmed"] == true {
                            confirmed.insert(key);
                        }
                    }
                    _ => {}
                }
            }
        }
    }
    let total = |key: &str| -> Option<f64> {
        if requests == 0 || requests != usage.len() {
            return None;
        }
        usage.iter().map(|v| v[key].as_f64()).sum()
    };
    let elapsed = c.messages.iter().map(|m| m.duration_ms as f64).sum::<f64>();
    let elapsed = (elapsed > 0.).then_some(elapsed);
    let cached = total("input")
        .zip(total("fresh"))
        .filter(|(a, b)| a >= b)
        .map(|(a, b)| a - b);
    let tool_ms: Option<f64> = tools.iter().map(|v| v["durationMs"].as_f64()).sum();
    let partial = research && !live && status(c, live) != "Complete";
    if partial {
        s.push_str("\n\n## Partial research report");
    }
    if !findings.is_empty() || partial {
        s.push_str(if partial {
            "\n\nSaved evidence"
        } else {
            "\n\n### Research evidence"
        });
        if findings.is_empty() {
            s.push_str("\n\nNone recorded.");
        } else {
            s.push_str("\n\n| Key | Finding | Matching quote | Source | Version | Review |\n| --- | --- | --- | --- | --- | --- |");
            for line in findings.values() {
                let _ = write!(s, "\n{line}");
            }
        }
    }
    if partial {
        s.push_str("\n\nUnverified leads");
        if links.is_empty() {
            s.push_str("\n\nNone recorded.");
        } else {
            s.push_str("\n\n| Title | URL |\n| --- | --- |");
            for (address, title) in &links {
                let _ = write!(s, "\n| {title} | {address} |");
            }
        }
        s.push_str("\n\nOutstanding issues");
        if failures_text.is_empty() {
            s.push_str("\n\nNone recorded.");
        } else {
            let _ = write!(
                s,
                "\n\n| Exchange | Operation | Error |\n| --- | --- | --- |{failures_text}"
            );
        }
    }
    if !people.is_empty() || !relations.is_empty() {
        let _ = write!(
            s,
            "\n\n## Family research productivity\n\n| People recorded | Links recorded | Verified links | Fresh tokens/relative | Seconds/relative | Seconds/verified link |\n| --- | --- | --- | --- | --- | --- |\n| {} | {} | {} | {} | {} | {} |",
            people.len(),
            relations.len(),
            confirmed.len(),
            ratio(total("fresh"), Some(people.len() as f64), 1.),
            ratio(elapsed, Some(people.len() as f64), 0.001),
            ratio(elapsed, Some(confirmed.len() as f64), 0.001)
        );
    }
    s.push_str("\n\n## Run comparison\n\n| Setting | Value |\n| --- | --- |");
    let settings = c
        .checkpoint
        .comparison
        .as_deref()
        .filter(|p| p.run == c.id && p.owner == c.agent);
    let previous = settings.and_then(|s| s.previous.as_ref());
    let stamp = |at: Option<i64>| {
        at.filter(|n| *n > 0 && *n < 253402300800)
            .map(|t| crate::task_clock::report_time(c.task_clock.as_ref(), t))
            .unwrap_or_else(|| "—".into())
    };
    let limit = |value: Option<u32>, unlimited: u32| {
        value
            .map(|n| {
                if n == unlimited {
                    "Unlimited".into()
                } else {
                    n.to_string()
                }
            })
            .unwrap_or_else(|| "—".into())
    };
    let names = models.into_iter().collect::<Vec<_>>().join(", ");
    for (name, value) in [
        (
            "Started",
            stamp(c.events.iter().find_map(|e| e["time"].as_i64())),
        ),
        ("Finished", stamp((!live).then_some(c.updated))),
        (
            "Next scheduled at completion",
            stamp(settings.and_then(|s| s.next)),
        ),
        ("Tool limit", limit(settings.map(|s| s.steps), u32::MAX)),
        ("Time limit (min)", limit(settings.map(|s| s.minutes), 0)),
        (
            "Computer Use enabled",
            settings
                .map_or("—", |s| if s.computer { "Yes" } else { "No" })
                .to_owned(),
        ),
        (
            "Model",
            if names.is_empty() {
                "Not recorded".into()
            } else {
                names
            },
        ),
        ("Distinct search URLs", links.len().to_string()),
    ] {
        let _ = write!(s, "\n| {name} | {value} |");
    }
    if let Some(p) = previous {
        let _ = write!(
            s,
            "\n\nPrevious run {} · {}\n\n| Measurement | Previous | Current | Change |\n| --- | --- | --- | --- |",
            clean(&p.run),
            clean(&p.status)
        );
    } else {
        s.push_str("\n\n| Measurement | Current |\n| --- | --- |");
    }
    for (name, n) in measure(c) {
        if let Some(p) = previous {
            let old = p.values.get(name).copied();
            let _ = write!(
                s,
                "\n| {name} | {} | {} | {} |",
                num(old),
                num(n),
                num(n.zip(old).map(|(a, b)| a - b))
            );
        } else {
            let _ = write!(s, "\n| {name} | {} |", num(n));
        }
    }
    if !identities.is_empty() {
        s.push_str("\n\n| Tool | Calls | Errors |\n| --- | --- | --- |");
        for (name, (count, errors)) in identities {
            let _ = write!(s, "\n| {name} | {count} | {errors} |");
        }
    }
    if !browser.is_empty() {
        let _ = write!(
            s,
            "\n\n### Browser activity\n\n| Exchange | Action | URL | Version | Result | Controls available | Next prompt (s) |\n| --- | --- | --- | --- | --- | --- | --- |{browser}"
        );
    }
    if !questions.is_empty() {
        s.push_str(
            "\n\n### Conflicts and open questions\n\n| Question | Next step |\n| --- | --- |",
        );
        for (q, next) in questions.values() {
            let _ = write!(s, "\n| {q} | {next} |");
        }
    }
    if !contexts.is_empty() {
        s.push_str("\n\n### Agent contexts\n\n| Context | Version |\n| --- | --- |");
        for (id, version) in contexts {
            let _ = write!(s, "\n| {id} | {version} |");
        }
    }
    s.push_str("\n\n## Run evaluation\n\n| Measurement | Result |\n| --- | --- |");
    for (name, value) in [
        (
            "Run completed",
            pass((!live).then_some(status(c, live) == "Complete")).into(),
        ),
        (
            "No malformed tool calls recorded",
            pass((requests > 0).then_some(invalid == 0)).into(),
        ),
        (
            "All tool calls completed without errors",
            pass((calls > 0).then_some(failures == 0)).into(),
        ),
        ("Goal assessment passed", pass(goal).into()),
        ("Elapsed ms", num(elapsed)),
        ("Model ms", num(total("seconds").map(|v| v * 1000.))),
        (
            "Input tokens reused (%)",
            ratio(cached, total("input"), 100.),
        ),
        (
            "New prompt tokens/s",
            ratio(total("fresh"), total("promptMs"), 1000.),
        ),
        ("Prompt processing ms", num(total("promptMs"))),
        ("Generation ms", num(total("generationMs"))),
        (
            "Context limit",
            num(usage.iter().find_map(|u| u["contextLength"].as_f64())),
        ),
        ("Malformed tool calls", invalid.to_string()),
        ("Recovery requests", retries.to_string()),
        ("Tool calls", calls.to_string()),
        ("Failed calls", failures.to_string()),
        ("Tool ms including assistance", num(tool_ms)),
        ("Search attempts", queries.to_string()),
        ("Search matches", matches.to_string()),
        ("Source versions read", versions.len().to_string()),
        ("Distinct citation receipts", findings.len().to_string()),
    ] {
        let _ = write!(s, "\n| {name} | {value} |");
    }
}
#[cfg(test)]
#[test]
fn zero_tool_time_and_rounded_deltas_have_no_negative_sign() {
    let mut text = String::new();
    review(&mut text, &Chat::default(), false);
    assert!(text.contains("| Tool ms including assistance | 0 |"));
    assert_eq!(num(Some(-0.004)), "0");
    assert_eq!(num(Some(-0.008)), "-0.01");
    assert_eq!(num(None), "—");
}
#[cfg(test)]
#[test]
fn receipts_do_not_inherit_failed_or_unverified_leads() {
    use serde_json::json;
    let citation = json!({"versionId":17,"key":"note","text":"Saved fact","quote":"Exact words","url":"https://user:pass@example.org/article?secret=private#here"});
    let mut c = Chat {
        agent: "agent".into(),
        error: "Stopped".into(),
        events: vec![
            json!({"request":{"model":"demo"}}),
            json!({"usage":{"input":100,"fresh":75,"output":20,"promptMs":250,"seconds":2}}),
            json!({"action":{"tool":"search"},"result":{"results":[{"title":"Candidate","url":"https://example.org/lead?key=private"}]}}),
            json!({"action":{"tool":"research_plan"},"result":{"saved":true,"citation":citation,"updates":[{"action":"question","key":"q","text":"Where?","nextStep":"Read ledger"}]}}),
            json!({"action":{"tool":"research_plan"},"result":{"citation":citation,"comparison":[1,2]}}),
            json!({"action":{"tool":"research_plan"},"error":"Check source","result":{"citation":{"key":"bad","versionId":141,"quote":"Invalid proof","url":"https://example.org/"}}}),
            json!({"action":{"tool":"research_browser","action":"open"},"result":{"cached":true,"live":false,"url":"https://example.org/lead"}}),
            json!({"contextDelivery":{"records":[{"id":"reference","revision":3}]}}),
        ],
        ..Default::default()
    };
    let mut s = String::new();
    review(&mut s, &c, false);
    for token in [
        "Partial research report",
        "Unverified leads",
        "Candidate",
        "Outstanding issues",
        "Check source",
        "Where?",
        "Conflict",
        "| reference | 3 |",
        "Saved source",
        "| Cached tokens | 25 |",
        "| New prompt tokens/s | 300 |",
        "| Failed calls | 1 |",
    ] {
        assert!(s.contains(token), "{token}");
    }
    assert_eq!(s.matches("Exact words").count(), 1);
    for secret in ["user:pass", "private", "Invalid proof", "#here"] {
        assert!(!s.contains(secret));
    }
    c.error.clear();
    c.messages
        .push(crate::store::Message::new("assistant", "Done".into()));
    c.events.push(json!({"request":{"model":"demo"}}));
    s.clear();
    review(&mut s, &c, false);
    assert!(!s.contains("Partial research report"));
    assert!(s.contains("| Cached tokens | — |") && s.contains("Research evidence"));
}

#[test]
fn comparisons_capture_only_earlier_finished_runs_from_this_agent() {
    use crate::store::{Scope, Store};
    use serde_json::json;
    let make = |agent: &str, id: &str, updated: i64, n: u64| Chat {
        agent: agent.to_owned(),
        id: id.to_owned(),
        updated,
        events: vec![
            json!({"request":{"model":"example","messages":["Private prompt"]}}),
            json!({"usage":{"input":n,"fresh":40,"output":5}}),
        ],
        ..Default::default()
    };
    let mut c = make("example", "current", 100, 95);
    let mut s = Store::default();
    let mut live = make("example", "active", 99, 300);
    live.checkpoint.running = true;
    let mut archived = make("example", "archived", 98, 301);
    archived.archived = true;
    s.chats = vec![
        make("other", "private", 97, 500),
        make("example", "earlier", 90, 100),
        make("example", "future", 102, 302),
        make("example", "old", 73, 45),
        live,
        archived,
        c.clone(),
    ];
    let scope = Scope {
        steps: u32::MAX,
        minutes: 10,
        tools: vec!["computer".into()],
        ..Default::default()
    };
    c.checkpoint.comparison = Some(Box::new(comparison(&s, &c, &scope)));
    s.chats.clear();
    let c: Chat = serde_json::from_value(json!(c)).unwrap();
    let mut out = String::new();
    review(&mut out, &c, false);
    assert!(out.contains("Previous run earlier"));
    assert!(out.contains("| Total input tokens | 100 | 95 | -5 |"));
    assert!(out.contains("| Initial prompt seconds | — | — | — |"));
    assert!(
        out.contains("| Computer Use enabled | Yes |")
            && out.contains("| Tool limit | Unlimited |")
    );
    assert!(!out.contains("Private prompt"));
    let mut moved = c;
    moved.agent = "other".into();
    out.clear();
    review(&mut out, &moved, false);
    assert!(!out.contains("Previous run") && !out.contains("earlier"));
}

#[test]
fn browser_times_use_the_immediately_following_request_only() {
    use serde_json::json;
    let read =
        json!({"action":{"tool":"research_browser","action":"inspect"},"result":{"versionId":40}});
    let cached = json!({"action":{"tool":"research_browser","action":"open"},"result":{"versionId":40,"cached":true,"live":false}});
    let request = json!({"request":{"model":"example"}});
    let usage = json!({"usage":{"promptMs":250}});
    let mut chat = Chat {
        agent: "one".into(),
        events: vec![
            cached,
            request.clone(),
            usage.clone(),
            read.clone(),
            request.clone(),
            usage.clone(),
            read.clone(),
            request.clone(),
            usage.clone(),
        ],
        ..Default::default()
    };
    let mut s = String::new();
    review(&mut s, &chat, false);
    assert!(s.contains("| Repeat browser captures | 1 |"));
    assert!(s.contains("| Prompt seconds after repeated versions | 0.25 |"));
    assert!(s.contains("| Prompt seconds after browser reads | 0.75 |"));
    chat.events.extend([read, request.clone(), request, usage]);
    s.clear();
    review(&mut s, &chat, false);
    assert!(s.contains("| Prompt seconds after repeated versions | — |"));
}
