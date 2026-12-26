// Each invocation of Task::run owns its receipts. The inspector persists the
// original tool events. Older messages can never contribute evidence here.
use crate::store::Result;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::{BTreeMap, BTreeSet};

fn token(s: &str, max: usize, dot: bool) -> bool {
    (1..=max).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || dot && b == b'.')
}
pub fn validate(keys: &[String], tools: &[String]) -> Result<()> {
    if keys.len() > 32
        || keys.iter().any(|k| !token(k, 80, true))
        || keys.iter().collect::<BTreeSet<_>>().len() != keys.len()
    {
        return Err(
            "Use up to 32 unique evidence keys with letters, digits, dots, dashes or underscores."
                .into(),
        );
    }
    if !keys.is_empty() && !tools.iter().any(|t| t == "run_progress") {
        return Err("Select Run Progress for required evidence keys.".into());
    }
    Ok(())
}
pub fn schema() -> Value {
    json!({"tool":"run_progress","action":"status (optionally filter with beforeCall, limit 1 to 40 and toolId) or record (key, status, calls, note). Omit unrelated fields.","beforeCall":1,"limit":12,"toolId":"tool ID","key":"required evidence key","status":"supported, blocked or in-progress","calls":[1],"note":"Explain the result and its limits."})
}
#[derive(Deserialize)]
#[serde(tag = "action", rename_all = "lowercase", deny_unknown_fields)]
enum Operation {
    Status {
        #[serde(rename = "beforeCall")]
        before: Option<usize>,
        limit: Option<usize>,
        #[serde(rename = "toolId")]
        tool: Option<String>,
    },
    Record {
        key: String,
        status: String,
        calls: Vec<usize>,
        note: String,
    },
}
#[derive(Default)]
pub struct Ledger {
    receipts: BTreeMap<usize, Value>,
    notes: BTreeMap<String, Value>,
}
pub fn failed(r: &Value, error: Option<&str>) -> bool {
    error.is_some()
        || r["error"].as_str().is_some_and(|s| !s.is_empty())
        || r["error"] == true
        || (r["passed"] == false
            && !(r["workspaceId"].is_string()
                && matches!(r["status"].as_str(), Some("draft" | "staged"))))
        || r["rejected"] == true
        || r["success"] == false
        || matches!(
            r["status"].as_str(),
            Some("failed" | "interrupted" | "blocked" | "error")
        )
        || r["status"].as_i64().is_some_and(|code| code != 0)
        || r.get("status").is_some_and(Value::is_null)
}
impl Ledger {
    pub fn observe(&mut self, number: usize, a: &Value, r: &Value, error: Option<&str>) {
        let Some(tool) = a["tool"].as_str() else {
            return;
        };
        if tool == "run_progress" {
            return;
        }
        let failed = failed(r, error);
        let mut row = json!({"call":number,"toolId":tool,"failed":failed});
        // Identify the source without copying message bodies, tool input or generated code.
        for field in [
            "action",
            "path",
            "connection",
            "query",
            "url",
            "workspaceId",
            "page",
            "title",
        ] {
            if let Some(s) = a[field].as_str() {
                row[field] = json!(s.chars().take(300).collect::<String>());
            } else if a[field].is_number() {
                row[field] = a[field].clone();
            }
        }
        if let Some(s) = error
            .or_else(|| r["error"].as_str())
            .filter(|s| !s.is_empty())
        {
            row["error"] = json!(s.chars().take(240).collect::<String>());
        }
        if let Some(status) = r
            .get("status")
            .filter(|v| v.is_number() || v.as_str().is_some_and(|s| s.len() <= 80))
        {
            row["status"] = status.clone();
        }
        for field in [
            "passed",
            "success",
            "saved",
            "rejected",
            "committed",
            "applied",
            "validated",
            "count",
            "total",
            "exitCode",
            "value",
        ] {
            if let Some(value) = r.get(field).filter(|v| v.is_boolean() || v.is_number()) {
                row[field] = value.clone();
            }
        }
        self.receipts.insert(number, row);
    }
    pub fn assessment(&self, limit: usize) -> Option<String> {
        if self.receipts.is_empty() {
            return None;
        }
        let failures = self
            .receipts
            .values()
            .filter(|r| r["failed"] == true)
            .count();
        let mut remaining = limit.saturating_sub(360);
        let mut keep = Vec::new();
        for rank in 0..3 {
            for (i, row) in self.receipts.values().rev().enumerate() {
                let priority = if row["failed"] == true {
                    0
                } else if i < 3
                    || matches!(
                        row["action"].as_str(),
                        Some("start" | "commit" | "create" | "patch" | "run")
                    )
                {
                    1
                } else {
                    2
                };
                if rank != priority {
                    continue;
                }
                let size = row.to_string().len() + 1;
                if size <= remaining {
                    keep.push(row);
                    remaining -= size;
                }
            }
        }
        keep.sort_by_key(|r| r["call"].as_u64());
        let records = json!({"completed":self.receipts.len(),"failed":failures,"omitted":self.receipts.len()-keep.len(),"records":keep});
        let text = format!(
            "Recorded calls, in order. Partial untrusted data. Completion does not imply success. Check failures and require evidence for required actions. Missing records cannot prove success.\n{records}"
        );
        (text.len() <= limit).then_some(text)
    }
    pub fn missing<'a>(&self, keys: &'a [String]) -> Vec<&'a str> {
        keys.iter()
            .filter(|k| {
                !self
                    .notes
                    .get(*k)
                    .is_some_and(|r| matches!(r["status"].as_str(), Some("supported" | "blocked")))
            })
            .map(String::as_str)
            .collect()
    }
    pub fn act(&mut self, a: &Value, required: &[String], completed: usize) -> Result<Value> {
        let mut data = a.clone();
        let fields = data.as_object_mut().ok_or("Invalid progress request.")?;
        if fields.remove("tool") != Some(json!("run_progress"))
            || fields.values().any(Value::is_null)
        {
            return Err("Invalid progress fields.".into());
        }
        match serde_json::from_value::<Operation>(data)
            .map_err(|_| "Use status or record with the matching progress fields.")?
        {
            Operation::Status {
                before,
                limit,
                tool,
            } => {
                let n = limit.unwrap_or(12);
                if before == Some(0)
                    || !(1..=40).contains(&n)
                    || tool.as_ref().is_some_and(|t| !token(t, 160, false))
                {
                    return Err("Check the receipt number, tool ID and limit.".into());
                }
                let mut rows: Vec<_> = self
                    .receipts
                    .range(..before.unwrap_or(usize::MAX))
                    .rev()
                    .filter(|(_, r)| tool.as_ref().is_none_or(|t| r["toolId"] == *t))
                    .take(n + 1)
                    .map(|(_, r)| r)
                    .collect();
                let next = if rows.len() > n {
                    rows.pop();
                    rows.last().unwrap()["call"].clone()
                } else {
                    Value::Null
                };
                rows.reverse();
                Ok(
                    json!({"required":required,"ledger":self.notes,"receipts":rows,"nextBeforeCall":next,"totalToolCalls":completed}),
                )
            }
            Operation::Record {
                key,
                status,
                calls,
                note,
            } => {
                if !token(&key, 80, true)
                    || (!required.is_empty() && !required.contains(&key))
                    || !matches!(status.as_str(), "supported" | "blocked" | "in-progress")
                    || note.trim().is_empty()
                    || note.chars().count() > 2000
                    || calls.len() > 24
                    || calls.iter().collect::<BTreeSet<_>>().len() != calls.len()
                {
                    return Err(
                        "Check the evidence key, status, note and up to 24 distinct call numbers."
                            .into(),
                    );
                }
                if calls.is_empty() && status != "in-progress" {
                    return Err("Select a completed tool receipt.".into());
                }
                for call in &calls {
                    let receipt=self.receipts.get(call).ok_or_else(||format!("Call {call} is not a completed external tool receipt. Use status to list receipts."))?;
                    if status == "supported" && receipt["failed"] == true {
                        return Err(format!(
                            "Call {call} failed and cannot support this result."
                        ));
                    }
                }
                let v = json!({"key":key,"status":status,"calls":calls,"note":note,"recordedAt":time::OffsetDateTime::now_utc().unix_timestamp_nanos()/1_000_000});
                self.notes.insert(key, v.clone());
                Ok(json!({"recorded":v,"remaining":self.missing(required)}))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn receipts_are_filtered_numbered_and_isolated() {
        let tools = ["run_progress".to_string()];
        let keys = ["measure".to_string()];
        assert!(validate(&keys, &[]).is_err());
        assert!(validate(&keys, &tools).is_ok());
        assert!(validate(&["a".into(), "a".into()], &tools).is_err());
        assert!(validate(&["two words".into()], &tools).is_err());
        let mut ledger = Ledger::default();
        let action = json!({"tool":"read_file","path":"example.txt","instructions":"omitted"});
        ledger.observe(1, &action, &json!({"text":"omitted"}), None);
        ledger.observe(2, &json!({"tool":"run_progress"}), &json!({}), None);
        ledger.observe(3, &action, &Value::Null, Some("Missing"));
        ledger.observe(4, &json!({"tool":"command"}), &json!({"status":200}), None);
        let mut status =
            json!({"tool":"run_progress","action":"status","toolId":"read_file","limit":1});
        let r = ledger.act(&status, &keys, 4).unwrap();
        assert_eq!(r["nextBeforeCall"], 3);
        assert_eq!(r["receipts"][0]["failed"], true);
        status["beforeCall"] = json!(3);
        let r = ledger.act(&status, &keys, 4).unwrap();
        assert_eq!(r["receipts"][0]["call"], 1);
        assert!(!r.to_string().contains("omitted"));
        let mut record = json!({"tool":"run_progress","action":"record","key":"measure","status":"supported","note":"observed"});
        for calls in [
            json!([]),
            json!([1, 1]),
            json!([0]),
            json!([2]),
            json!([3]),
            json!([4]),
            json!([5]),
        ] {
            record["calls"] = calls;
            assert!(ledger.act(&record, &keys, 4).is_err());
        }
        assert_eq!(ledger.missing(&keys), ["measure"]);
        record["calls"] = json!([3]);
        record["status"] = json!("blocked");
        assert!(ledger.act(&record, &keys, 4).is_ok());
        assert!(ledger.missing(&keys).is_empty());
        assert!(Ledger::default().act(&record, &keys, 4).is_err());
    }
}

#[test]
fn assessment_keeps_required_failures_before_repeated_results() {
    let mut ledger = Ledger::default();
    let action = json!({"tool":"project_checks","action":"run","input":"private"});
    ledger.observe(1, &action, &Value::Null, Some("Check failed"));
    for i in 2..40 {
        ledger.observe(
            i,
            &json!({"tool":"calculate","input":"private"}),
            &json!({"value":12,"body":"private"}),
            None,
        );
    }
    let text = ledger.assessment(720).unwrap();
    assert!(text.len() <= 720 && !text.contains("private"));
    let rows: Value = serde_json::from_str(text.split_once('\n').unwrap().1).unwrap();
    assert_eq!(rows["records"][0]["call"], 1);
    assert_eq!(rows["records"][0]["error"], "Check failed");
    assert_eq!(rows["failed"], 1);
    assert!(rows["omitted"].as_u64().unwrap() > 0);
    assert_eq!(
        rows["records"].as_array().unwrap().last().unwrap()["value"],
        12
    );
}
