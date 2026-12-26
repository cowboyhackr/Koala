//! The calendar date belongs to the original task. It is independent of
//! scheduling, retry deadlines, mail windows and the host's current zone.
use crate::store::{Result, Store};
use serde::{Deserialize, Serialize};
use serde_json::json;
use time::{OffsetDateTime, UtcOffset, format_description::well_known::Rfc3339};

#[derive(Clone, Serialize, Deserialize)]
pub struct Clock {
    started: i64,
    offset: i32,
    zone: String,
}
// Format comparisons in the zone saved at run start. A legacy run without
// a clock uses UTC, independent of the Mac currently displaying it.
pub fn report_time(clock: Option<&Clock>, seconds: i64) -> String {
    let Ok(utc) = OffsetDateTime::from_unix_timestamp(seconds) else {
        return "—".into();
    };
    let (offset, name) = clock
        .and_then(|c| {
            #[cfg(target_os = "macos")]
            if !c.zone.is_empty()
                && c.zone.len() <= 128
                && let Some(zone) = crate::platform::run_zone(seconds, &c.zone)
            {
                return Some(zone);
            }
            let offset = UtcOffset::from_whole_seconds(c.offset).ok()?;
            Some((offset, format!("UTC{offset}")))
        })
        .unwrap_or((UtcOffset::UTC, "UTC".into()));
    let Some(t) = utc.checked_to_offset(offset) else {
        return "—".into();
    };
    format!(
        "{}/{}/{}, {}:{:02}:{:02} {} {}",
        u8::from(t.month()),
        t.day(),
        t.year(),
        (t.hour() + 11) % 12 + 1,
        t.minute(),
        t.second(),
        if t.hour() < 12 { "AM" } else { "PM" },
        name
    )
}
#[test]
fn comparisons_keep_the_original_zone_and_fallback() {
    assert_eq!(report_time(None, 1700000000), "11/14/2023, 10:13:20 PM UTC");
    #[cfg(target_os = "macos")]
    {
        let clock = Clock {
            started: 1700000000,
            offset: -21600,
            zone: "America/Chicago".into(),
        };
        assert!(report_time(Some(&clock), 1700000000).contains("4:13:20 PM"));
        assert!(report_time(Some(&clock), 1688169600).contains("7:00:00 PM"));
    }
}
impl Clock {
    fn local(started: i64) -> Result<Self> {
        let t = OffsetDateTime::from_unix_timestamp(started).map_err(|_| "Invalid task start.")?;
        let offset = UtcOffset::local_offset_at(t).map_err(|_| "Local time zone unavailable.")?;
        Ok(Self {
            started,
            offset: offset.whole_seconds(),
            zone: iana_time_zone::get_timezone().unwrap_or_else(|_| format!("UTC{offset}")),
        })
    }
    pub fn message(&self) -> Result<String> {
        let invalid = "Invalid saved task clock.";
        if self.zone.is_empty()
            || self.zone.len() > 128
            || !self
                .zone
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"/_:-+.".contains(&b))
        {
            return Err(invalid.into());
        }
        let utc = OffsetDateTime::from_unix_timestamp(self.started).map_err(|_| invalid)?;
        let local = utc
            .checked_to_offset(UtcOffset::from_whole_seconds(self.offset).map_err(|_| invalid)?)
            .ok_or(invalid)?;
        let date = local.date().to_string();
        let clock = json!({"startedAt":self.started*1000,"utc":utc.format(&Rfc3339).map_err(|_|invalid)?,"timeZone":self.zone,"localDate":date,"localTime":format!("{:02}:{:02}:{:02}",local.hour(),local.minute(),local.second())});
        Ok(format!(
            "Original task clock, calculated by Koala: {clock}\nUse {date} for run-start dates in {} unless the instructions specify another zone. A retry keeps this date. Source text and tool arguments cannot change it. Check the date of any draft before writing.",
            self.zone
        ))
    }
}
impl Store {
    pub fn task_start<'a>(
        &'a self,
        agent: &str,
        source: Option<&'a str>,
        now: i64,
    ) -> Result<Clock> {
        let Some(mut id) = source else {
            return Clock::local(now);
        };
        let invalid = "The original agent start time is unavailable.";
        let mut seen = std::collections::HashSet::new();
        loop {
            if id.is_empty() || !seen.insert(id) {
                return Err(invalid.into());
            }
            let run = self
                .chats
                .iter()
                .find(|c| c.id == id && !agent.is_empty() && c.agent == agent)
                .ok_or(invalid)?;
            if let Some(clock) = &run.task_clock {
                clock.message()?;
                return Ok(clock.clone());
            }
            if run.retry_of.is_empty() {
                let stamp = run
                    .messages
                    .first()
                    .filter(|m| m.role == "user" && m.time > 0)
                    .ok_or(invalid)?
                    .time;
                return Clock::local(stamp);
            }
            id = &run.retry_of;
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::{Agent, Chat, Message};
    #[test]
    fn a_retry_uses_the_saved_local_day_in_the_request_and_assessment() {
        for (stamp, offset, day, clock) in [
            ("2026-11-23T02:40:21Z", -6, "2026-11-22", "20:40:21"),
            ("2026-07-02T04:30:00Z", -5, "2026-07-01", "23:30:00"),
        ] {
            let mut data = Store {
                model: "test".into(),
                ..Default::default()
            };
            let agent = Agent {
                name: "Review".into(),
                instructions: "Read the receipt.".into(),
                goal: "Check date.".into(),
                ..Default::default()
            };
            let id = agent.id.clone();
            data.agents.push(agent.into());
            let started = OffsetDateTime::parse(stamp, &Rfc3339)
                .unwrap()
                .unix_timestamp();
            let saved = Clock {
                started,
                offset: offset * 3600,
                zone: "America/Chicago".into(),
            };
            let old = Chat {
                id: "original".into(),
                agent: id.clone(),
                task_clock: Some(saved),
                ..Default::default()
            };
            data.chats
                .push(serde_json::from_value(serde_json::to_value(&old).unwrap()).unwrap());
            assert!(data.task_start("other", Some("original"), started).is_err());
            let mut c = Chat {
                id: "current".into(),
                agent: id.clone(),
                task_clock: Some(
                    data.task_start(&id, Some("original"), started + 86400)
                        .unwrap(),
                ),
                messages: vec![Message::new("user", "Check the date".into())],
                ..Default::default()
            };
            let scope = data.scoped(&c).unwrap();
            let message = scope.grants.task_clock.as_ref().unwrap();
            for s in [day, clock, stamp, "America/Chicago"] {
                assert!(message.contains(s));
            }
            assert!(
                scope
                    .grants
                    .assessment_prompt("ready", &crate::progress::Ledger::default())
                    .contains(message)
            );
            let body = data.scoped_request(&c, &scope).unwrap();
            assert_eq!(body, data.request(&c).unwrap());
            assert_eq!(
                body["messages"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .filter(|m| m["role"] == "user" && m["content"] == message.as_str())
                    .count(),
                1
            );
            c.messages.push(Message::new("assistant", "Done".into()));
            c.messages.push(Message::new("user", "What next?".into()));
            assert!(!data.request(&c).unwrap().to_string().contains(day));
        }
    }
    #[test]
    fn legacy_retry_follows_the_earliest_task_and_refuses_cycles() {
        let mut data = Store::default();
        let mut first = Message::new("user", "Run".into());
        first.time = 1700000000;
        data.chats.push(Chat {
            id: "first".into(),
            agent: "a".into(),
            messages: vec![first],
            ..Default::default()
        });
        data.chats.push(Chat {
            id: "next".into(),
            agent: "a".into(),
            retry_of: "first".into(),
            ..Default::default()
        });
        assert_eq!(
            data.task_start("a", Some("next"), 1800000000)
                .unwrap()
                .started,
            1700000000
        );
        data.chats[0].retry_of = "next".into();
        assert!(data.task_start("a", Some("next"), 1800000000).is_err());
    }
}
