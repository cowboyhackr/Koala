//! A mailbox period is fixed for the original turn and never supplied by
//! the model. Compare server delivery times, never the sender Date header.
use super::{Account, Chat, Result, Store, Value, json};
use crate::capabilities::Policy;
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Window {
    binding: String,
    pub since: i64,
    pub until: i64,
}
pub type Checkpoints = BTreeMap<String, BTreeMap<String, Window>>;
fn binding(account: &Account, policy: &Policy) -> String {
    crate::engine::version(&json!([account, policy.mailbox, policy.query]).to_string())
}
pub struct Selection {
    pub ids: std::collections::BTreeSet<String>,
    pub generation: Option<u64>,
}

pub fn for_run(
    s: &Store,
    c: &Chat,
    account: &Account,
    policy: &Policy,
) -> Result<(Window, Option<Selection>)> {
    let until = c.messages.first().map_or_else(super::now, |m| m.time);
    if !c.retry_of.is_empty() {
        // Use the first complete search only. Later follow-ups may search
        // unrelated messages and do not use the original delivery period.
        let previous = s
            .chats
            .iter()
            .find(|old| {
                old.id == c.retry_of
                    && old.id != c.id
                    && old.agent == c.agent
                    && !old.archived
                    && !old.checkpoint.running
            })
            .ok_or("The original mail run is unavailable.")?;
        let (period, selection) = search(previous, 0, account, policy, false)
            .filter(|(w, _)| w.until <= until)
            .ok_or("There is no complete search for this mailbox and query. Start a new run.")?;
        return Ok((period, Some(selection)));
    }
    let binding = binding(account, policy);
    let since = s
        .ext
        .mail_windows
        .get(&c.agent)
        .and_then(|m| m.get(&account.id))
        .filter(|w| w.binding == binding && w.until <= until)
        .map_or_else(|| until.saturating_sub(86400), |w| w.until);
    Ok((
        Window {
            binding,
            since,
            until,
        },
        None,
    ))
}
impl Window {
    pub fn includes(&self, v: &Value) -> Result<bool> {
        let millis = v
            .as_i64()
            .or_else(|| v.as_str()?.parse().ok())
            .ok_or("Missing server receipt time.")?;
        let time = millis.div_euclid(1000);
        Ok(time >= self.since && time < self.until)
    }
    pub fn gmail(&self, query: &str) -> String {
        // Widen the lower bound because Gmail after: can be exclusive.
        format!(
            "{query} after:{} before:{}",
            self.since.saturating_sub(1),
            self.until
        )
        .trim()
        .to_owned()
    }
    pub fn imap(&self, query: &str) -> Result<String> {
        // IMAP compares whole days in the server timezone.
        let day = |time: i64| -> Result<String> {
            let date = time::OffsetDateTime::from_unix_timestamp(time)
                .map_err(|_| "Invalid mail period.")?;
            Ok(format!(
                "{}-{}-{}",
                date.day(),
                &date.month().to_string()[..3],
                date.year()
            ))
        };
        Ok(format!(
            "{query} SINCE {} BEFORE {}",
            day(self.since.saturating_sub(86400))?,
            day(self.until.saturating_add(172800))?
        ))
    }
}

// Advance only after an unbroken search and a successful read of every
// offered message. A changed grant or incomplete run cannot skip messages.
pub fn finished(
    c: &Chat,
    start: usize,
    account: &Account,
    policy: &Policy,
) -> Option<(Window, usize)> {
    search(c, start, account, policy, true).map(|(w, s)| (w, s.ids.len()))
}

fn search(
    c: &Chat,
    start: usize,
    account: &Account,
    policy: &Policy,
    require_reads: bool,
) -> Option<(Window, Selection)> {
    let binding = binding(account, policy);
    let mut result = None;
    let mut offered = std::collections::HashMap::new();
    let mut next = Some(0);
    let mut generation = None;
    for e in c
        .events
        .iter()
        .skip(start)
        .filter(|e| e["action"]["account"] == account.id)
    {
        let action = &e["action"];
        let r = &e["result"];
        match action["tool"].as_str() {
            Some("search_mail") => {
                let period: Window = serde_json::from_value(r["window"].clone()).ok()?;
                if period.binding != binding
                    || period.since > period.until
                    || result.as_ref().is_some_and(|w| w != &period)
                    || next != Some(action["offset"].as_u64().unwrap_or(0))
                    || e.get("error").is_some()
                {
                    return None;
                }
                if !account.oauth {
                    let uid = r["uidValidity"].as_u64()?;
                    if generation
                        .replace(uid)
                        .is_some_and(|previous| previous != uid)
                    {
                        return None;
                    }
                }
                for row in r["messages"].as_array()? {
                    offered.entry(row["id"].as_str()?).or_insert(false);
                }
                next = match r.get("next") {
                    None | Some(Value::Null) => None,
                    Some(n) => Some(
                        n.as_u64()
                            .filter(|v| *v > next.unwrap_or(0) && *v <= 1_000_000)?,
                    ),
                };
                result = Some(period);
                if !require_reads && next.is_none() {
                    break;
                }
            }
            Some("read_mail") => {
                for (id, _) in super::batches::receipts(e) {
                    if let Some(read) = offered.get_mut(id?) {
                        *read = true;
                    }
                }
            }
            _ => {}
        }
    }
    if require_reads && offered.values().any(|read| !read) || next.is_some() {
        None
    } else {
        result.map(|period| {
            (
                period,
                Selection {
                    generation,
                    ids: offered.into_keys().map(str::to_owned).collect(),
                },
            )
        })
    }
}

#[test]
fn only_complete_runs_advance_a_scoped_delivery_window() {
    use crate::store::{Agent, Message};
    let mut s = Store::default();
    let a = Account {
        id: "inbox".into(),
        provider: "Example".into(),
        oauth: true,
        ..Default::default()
    };
    let mut agent = Agent {
        name: "Mail".into(),
        instructions: "Check messages".into(),
        tools: vec!["search_mail".into(), "read_mail".into()],
        ..Default::default()
    };
    agent.policy.new_mail_only = true;
    agent.policy.mail = vec![a.id.clone()];
    let owner = agent.id.clone();
    let policy = agent.policy.clone();
    s.agents.push(agent.into());
    s.ext.mail.push(a.clone());
    let mut c = Chat {
        id: "run".into(),
        agent: owner.clone(),
        messages: vec![Message::new("user", "Check mail".into())],
        ..Default::default()
    };
    c.messages[0].time = 1728000000;
    let scope = s.scoped(&c).unwrap();
    let window = &scope.grants.mail_progress.windows[&a.id];
    assert_eq!(window.since, 1727913600);
    assert_eq!(window.until, 1728000000);
    assert_eq!(
        window.gmail("subject:sample"),
        "subject:sample after:1727913599 before:1728000000"
    );
    assert_eq!(
        window.imap("ALL").unwrap(),
        "ALL SINCE 2-Oct-2024 BEFORE 6-Oct-2024"
    );
    let search = json!({"account":a.id,"tool":"search_mail","input":""});
    let read = json!({"account":a.id,"tool":"read_mail","input":"selected"});
    let result=super::model_access(&scope.grants,&a,&search,|_,op,_,offset,_|{
        assert_eq!(op,"search_mail");
        match offset{
            0=>Ok(json!({"messages":[{"id":"early","receivedMs":window.since*1000-1}],"next":20})),
            20=>Ok(json!({"messages":[],"next":40})),
            40=>Ok(json!({"messages":[{"id":"selected","receivedMs":(window.since*1000).to_string()},{"id":"late","receivedMs":window.until*1000}]})),
            _=>panic!(),
        }
    }).unwrap();
    assert_eq!(result["outsideWindow"], 2);
    assert_eq!(result["messages"].as_array().unwrap().len(), 1);
    assert_eq!(result["mailPages"].as_array().unwrap().len(), 3);
    for id in ["late", "early"] {
        let mut outside = read.clone();
        outside["input"] = json!(id);
        assert!(
            super::model_access(&scope.grants, &a, &outside, |_, _, _, _, _| panic!()).is_err()
        );
    }
    c.events.push(json!({"action":search,"result":result}));
    c.messages.push(Message::new("assistant", "Done".into()));
    s.chats.push(c.clone());
    s.complete_mail("run", 0, "");
    assert!(s.ext.mail_windows.is_empty());
    let answer = super::model_access(&scope.grants, &a, &read, |_, _, _, _, _| {
        Ok(json!({"body":"Sample"}))
    })
    .unwrap();
    s.chats[0]
        .events
        .push(json!({"action":read,"result":answer}));
    s.chats[0].error = "Failed".into();
    s.complete_mail("run", 0, "");
    assert!(s.ext.mail_windows.is_empty());
    s.chats[0].error.clear();
    s.chats[0].events[0]["result"]["next"] = json!(60);
    s.complete_mail("run", 0, "");
    assert!(s.ext.mail_windows.is_empty());
    assert_eq!(s.chats[0].matched_email_count, None);
    s.chats[0].events[0]["result"]["next"] = Value::Null;
    // A duplicate in the returned set is still one message.
    let duplicate = s.chats[0].events[0]["result"]["messages"][0].clone();
    s.chats[0].events[0]["result"]["messages"]
        .as_array_mut()
        .unwrap()
        .push(duplicate);
    s.complete_mail("run", 0, "");
    let saved: Store = serde_json::from_value(json!(s)).unwrap();
    assert_eq!(saved.chats[0].matched_email_count, Some(1));
    let mut next = Chat {
        agent: owner,
        messages: vec![c.messages[0].clone()],
        ..Default::default()
    };
    next.messages[0].time += 7200;
    assert_eq!(
        for_run(&saved, &next, &a, &policy).unwrap().0.since,
        window.until
    );
    for change in [
        Policy {
            mailbox: "Archive".into(),
            ..policy.clone()
        },
        Policy {
            query: "report".into(),
            ..policy.clone()
        },
    ] {
        assert_eq!(
            for_run(&saved, &next, &a, &change).unwrap().0.since,
            next.messages[0].time - 86400
        );
    }
    let another = Account {
        email: "new@example.invalid".into(),
        ..a.clone()
    };
    assert_eq!(
        for_run(&saved, &next, &another, &policy).unwrap().0.since,
        next.messages[0].time - 86400
    );
    next.retry_of = "run".into();
    let (original, selection) = for_run(&saved, &next, &a, &policy).unwrap();
    assert_eq!(&original, window);
    assert_eq!(selection.unwrap().ids.len(), 1);
    assert!(for_run(&saved, &next, &another, &policy).is_err());
}
#[test]
fn a_bad_mail_continuation_or_missing_receipt_time_never_authorizes_reads() {
    let a = Account {
        id: "mail".into(),
        ..Default::default()
    };
    let mut grants = crate::capabilities::Grants::default();
    grants.mail_progress.enabled = true;
    grants.mail_progress.windows.insert(
        a.id.clone(),
        Window {
            binding: "test".into(),
            since: 1,
            until: 10,
        },
    );
    let search = json!({"tool":"search_mail","account":a.id,"input":""});
    let read = json!({"tool":"read_mail","account":a.id,"input":"1"});
    let mut invalid = search.clone();
    invalid["offset"] = json!(1000000);
    assert!(super::model_access(&grants, &a, &invalid, |_, _, _, _, _| panic!()).is_err());
    for second in [
        json!({"messages":[],"uidValidity":2}),
        json!({"messages":[{"id":"1","receivedMs":1500}],"uidValidity":1}),
        json!({"messages":[{"id":"2","date":"header"}],"uidValidity":1}),
        json!({"messages":[],"uidValidity":1,"next":20}),
    ] {
        assert!(
            super::model_access(&grants, &a, &search, |_, _, _, offset, _| {
                if offset == 0 {
                    Ok(json!({"messages":[{"id":"1","receivedMs":1500}],"uidValidity":1,"next":20}))
                } else {
                    Ok(second.clone())
                }
            })
            .is_err()
        );
        assert!(super::model_access(&grants, &a, &read, |_, _, _, _, _| panic!()).is_err());
    }
}

#[test]
fn retry_checks_the_original_set_without_new_delivery_or_checkpoint_changes() {
    use crate::store::{Agent, Message, Project};
    for oauth in [true, false] {
        let mut data = Store::default();
        let a = Account {
            id: "account".into(),
            project: "project".into(),
            provider: "Zoho".into(),
            email: "test@example.invalid".into(),
            oauth,
            host: if oauth { "com" } else { "imap.zoho.com" }.into(),
        };
        data.projects.push(Project {
            id: a.project.clone(),
            ..Default::default()
        });
        data.ext.mail.push(a.clone());
        let mut agent = Agent {
            name: "Check".into(),
            instructions: "Review".into(),
            tools: vec!["search_mail".into(), "read_mail".into()],
            ..Default::default()
        };
        agent.policy.mail = vec![a.id.clone()];
        agent.policy.delivery_project = a.project.clone();
        agent.policy.new_mail_only = true;
        agent.policy.mail_threads = true;
        if oauth {
            data.ext.reply_accounts.insert(a.id.clone());
            agent.policy.reply_to_chat = true;
            data.ext
                .automatic
                .insert(agent.id.clone(), crate::automatic::Consent::new(&a));
        }
        let owner = agent.id.clone();
        data.agents.push(agent.into());
        let mut original = Chat {
            id: "first".into(),
            agent: owner.clone(),
            messages: vec![Message::new("user", "Review".into())],
            ..Default::default()
        };
        let scope = data.scoped(&original).unwrap();
        assert_eq!(scope.grants.reply_rule.is_some(), oauth);
        let start = scope.grants.mail_progress.windows[&a.id].since * 1000;
        let search = json!({"tool":"search_mail","account":a.id,"input":""});
        let read = json!({"tool":"read_mail","account":a.id,"input":"7"});
        let row = |id: &str| json!({"id":id,"receivedMs":start+2});
        let call = |scope: &crate::store::Scope, action: &Value, answer: Value| {
            super::model_access(
                &scope.grants,
                &a,
                action,
                |_, _, _, _, _| Ok(answer.clone()),
            )
        };
        let page = call(
            &scope,
            &search,
            json!({"uidValidity":4,"messages":[row("7")]}),
        )
        .unwrap();
        let receipt = call(&scope, &read, json!({"uidValidity":4,"body":"Result"})).unwrap();
        original.events.push(json!({"action":search,"result":page}));
        original
            .events
            .push(json!({"action":read,"result":receipt}));
        original
            .messages
            .push(Message::new("assistant", "Complete".into()));
        data.chats.push(original);
        data.complete_mail("first", 0, "");
        assert_eq!(data.ext.processed_mail[&owner].len(), 1);
        let mut retry = Chat {
            id: "retry".into(),
            agent: owner.clone(),
            retry_of: "first".into(),
            messages: vec![Message::new("user", "Review again".into())],
            ..Default::default()
        };
        let scoped = data.scoped(&retry).unwrap();
        assert!(
            scoped.grants.reply_rule.is_none() && scoped.grants.policy.delivery_project.is_empty()
        );
        assert!(
            call(
                &scoped,
                &search,
                json!({"uidValidity":4,"messages":[row("8")]})
            )
            .is_err()
        );
        if !oauth {
            assert!(
                call(
                    &scoped,
                    &search,
                    json!({"uidValidity":5,"messages":[row("7")]})
                )
                .is_err()
            );
        }
        // A saved numeric UID can be matched again after a fresh
        // search, but the new read must use its scoped message ID.
        let bound = if oauth {
            "7".to_owned()
        } else {
            super::imap_search::message_id(&a, "INBOX", Some(4), 7).unwrap()
        };
        let result =
            super::model_access(
                &scoped.grants,
                &a,
                &search,
                |_, _, _, offset, _| match offset {
                    0 => Ok(json!({"uidValidity":4,"messages":[row("8")],"next":20})),
                    20 => Ok(json!({"uidValidity":4,"messages":[row(&bound)]})),
                    _ => panic!(),
                },
            )
            .unwrap();
        assert_eq!(result["messages"], json!([row(&bound)]));
        assert_eq!(result["outsideRetry"], 1);
        let mut other = read.clone();
        other["input"] = json!("8");
        assert!(super::model_access(&scoped.grants, &a, &other, |_, _, _, _, _| panic!()).is_err());
        let read = json!({"tool":"read_mail","account":a.id,"input":bound});
        let again = call(&scoped, &read, json!({"uidValidity":4,"body":"Result"})).unwrap();
        assert_eq!(again["checkpoint"], receipt["checkpoint"]);
        retry.events.push(json!({"action":search,"result":result}));
        retry.events.push(json!({"action":read,"result":again}));
        retry
            .messages
            .push(Message::new("assistant", "Reviewed".into()));
        data.chats.push(retry);
        data.ext.processed_mail.clear();
        data.ext.mail_windows.clear();
        data.complete_mail("retry", 0, "");
        data.deliver_run("retry", "project");
        assert!(data.deliver_threads("retry", 0, "project").is_err());
        assert_eq!(data.chats.len(), 2);
        assert_eq!(data.chats[1].matched_email_count, Some(1));
        assert!(data.ext.processed_mail.is_empty() && data.ext.mail_windows.is_empty());
        data.chats[0].events[0]["result"]["next"] = json!(20);
        data.chats[1].messages.truncate(1);
        assert!(data.scoped(&data.chats[1]).is_err());
    }
}
