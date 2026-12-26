//! Display only. Never append the derived measurements to a chat.
use super::Turn;
use serde_json::{Value, json};
use std::borrow::Cow;

pub(crate) fn instant(v: &Value) -> Option<i64> {
    v.as_i64().or_else(|| {
        let date = time::OffsetDateTime::parse(
            v.as_str()?,
            &time::format_description::well_known::Rfc3339,
        )
        .ok()?;
        (date.unix_timestamp_nanos() / 1_000_000).try_into().ok()
    })
}
impl<'a> Turn<'a> {
    pub fn recorded_ms(&self, sent: bool) -> Option<i64> {
        self.archived?;
        let e = &self.records[0];
        if sent {
            instant(&e["startedAt"])
                .or_else(|| instant(&e["request"]["sentAt"]))
                .or_else(|| instant(&e["request"]["scope"]["sentAt"]))
        } else {
            instant(&e["finishedAt"]).or_else(|| {
                self.model()
                    .then(|| instant(&e["response"]["receivedAt"]))
                    .flatten()
            })
        }
    }
    pub fn usage(&self) -> Option<Cow<'a, Value>> {
        if self.archived.is_none() {
            return self
                .records
                .iter()
                .find_map(|e| e.get("usage"))
                .map(Cow::Borrowed);
        }
        if !self.model() {
            return None;
        }
        let response = &self.records[0]["response"];
        let events = response["events"].as_array().map_or(&[][..], Vec::as_slice);
        let last = events
            .iter()
            .rev()
            .find(|e| e["done"] == true)
            .unwrap_or(&response["finalEvent"]);
        let count = |n: &Value| n.as_u64().filter(|v| *v <= 9_007_199_254_740_991);
        let input = count(&last["prompt_eval_count"]);
        let output = count(&last["eval_count"]);
        let timings = response
            .get("timings")
            .filter(|v| v.is_object())
            .or_else(|| {
                events
                    .iter()
                    .rev()
                    .find_map(|e| e.pointer("/providerEvent/timings"))
            })
            .unwrap_or(&Value::Null);
        let cached = count(&timings["cache_n"])
            .or_else(|| count(&last["usage"]["prompt_tokens_details"]["cached_tokens"]))
            .filter(|n| input.is_some_and(|total| *n <= total));
        let fresh = count(&timings["prompt_n"]).or_else(|| input?.checked_sub(cached?));
        let rate = timings["prompt_per_second"]
            .as_f64()
            .filter(|r| *r >= 0.)
            .or_else(|| {
                Some(fresh? as f64 * 1000. / timings["prompt_ms"].as_f64().filter(|m| *m > 0.)?)
            });
        Some(Cow::Owned(
            json!({"input":input,"output":output,"cached":cached,"fresh":fresh,"rate":rate}),
        ))
    }
}

#[test]
fn inspect_old_payloads_without_duplicating_nested_usage() {
    let events = [
        json!({"historicalRun":{"startedAt":1000,"finishedAt":6000,"exchanges":[
            {"kind":"Tool","request":{"name":"Review"},"startedAt":1130,"finishedAt":2950,"nestedExchanges":1,"response":{"finalEvent":{"eval_count":999}}},
            {"kind":"Model","request":{"body":{"messages":[{"content":"one"}]}},"startedAt":1240,"finishedAt":2200,"response":{"events":[{"done":true,"prompt_eval_count":40,"eval_count":3,"providerEvent":{"timings":{"cache_n":15,"prompt_ms":500}}}]}},
            {"kind":"Goal assessment","request":{"scope":{"sentAt":3000,"payload":{"messages":[{"content":"two"}]}}},"response":{"receivedAt":"1970-01-01T00:00:04Z","finalEvent":{"prompt_eval_count":20,"eval_count":4}}},
            {"kind":"Model","request":{"sentAt":5000},"response":{"receivedAt":4000,"events":[{"done":false,"eval_count":400}]}}
        ]}}),
    ];
    let list = super::inspector(&events);
    assert_eq!(super::totals(&list), "4 turns   67 tokens (partial)");
    assert_eq!(list[1].usage().unwrap()["rate"], 50.);
    assert_eq!(list[1].usage().unwrap()["cached"], 15);
    assert_eq!(list[0].elapsed(), Some(1820.));
    assert_eq!(list[1].longest, 2000.);
    assert_eq!(list[3].finish, Some((6000, 2000)));
    assert_eq!(list[1].before_ms, Some(110));
    assert_eq!(list[2].before_ms, Some(50));
    assert_eq!(list[2].elapsed(), Some(1000.));
    assert_eq!(list[3].elapsed(), None);
    for (index, text) in [(1, "one"), (2, "two")] {
        let sides = list[index].sides();
        let request = &sides[0];
        let path = format!("{}/messages/0/content", request.root());
        assert_eq!(events[0].pointer(&path).unwrap(), text);
        assert_eq!(request.payload["messages"][0]["content"], text);
    }
    assert_eq!(super::turns(&events).len(), 1);
}
