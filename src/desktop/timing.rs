//! A recurring timer has one persisted deadline. The deadline belongs to the
//! record, never to editable agent YAML. Only a normal start consumes it.
use crate::store::{Agent, AgentRecord, Store};
use time::{OffsetDateTime, PrimitiveDateTime, Time, UtcOffset};

pub fn local_date(stamp: time::OffsetDateTime) -> String {
    let t =
        stamp.to_offset(time::UtcOffset::local_offset_at(stamp).unwrap_or(time::UtcOffset::UTC));
    format!(
        "{}/{}/{}, {}:{:02}:{:02} {}",
        u8::from(t.month()),
        t.day(),
        t.year(),
        (t.hour() + 11) % 12 + 1,
        t.minute(),
        t.second(),
        if t.hour() < 12 { "AM" } else { "PM" }
    )
}

fn offset(at: i64) -> Option<i32> {
    let stamp = OffsetDateTime::from_unix_timestamp(at).ok()?;
    UtcOffset::local_offset_at(stamp)
        .ok()
        .map(|o| o.whole_seconds())
}

// Match local calendar rules. At a fold choose the earlier occurrence, and
// in a gap move forward by the jump in the clock.
fn resolve(local: PrimitiveDateTime, zone: impl Fn(i64) -> Option<i32>) -> Option<i64> {
    let wall = local.assume_utc().unix_timestamp();
    let mut first = None;
    let mut after_gap = None;
    for sample in [wall - 86400, wall, wall + 86400] {
        let candidate = wall - i64::from(zone(sample)?);
        let delta = candidate + i64::from(zone(candidate)?) - wall;
        if delta == 0 {
            first = Some(candidate.min(first.unwrap_or(candidate)));
        } else if delta > 0 {
            after_gap = Some(candidate.min(after_gap.unwrap_or(candidate)));
        }
    }
    first.or(after_gap)
}

fn daily(after: i64, time: Time, zone: impl Fn(i64) -> Option<i32>) -> Option<i64> {
    let current = OffsetDateTime::from_unix_timestamp(after + i64::from(zone(after)?))
        .ok()?
        .date();
    let today = resolve(current.with_time(time), &zone)?;
    if today > after {
        Some(today)
    } else {
        resolve(current.next_day()?.with_time(time), zone)
    }
}

pub fn next_midnight(t: OffsetDateTime) -> i64 {
    daily(t.unix_timestamp(), Time::MIDNIGHT, offset)
        .unwrap_or_else(|| (t.replace_time(Time::MIDNIGHT) + time::Duration::DAY).unix_timestamp())
}

impl Agent {
    pub fn continuous_research(&self) -> bool {
        self.tools.iter().any(|t| t == "research_plan")
            && self.tools.iter().all(|t| {
                matches!(
                    t.as_str(),
                    "research_plan"
                        | "search"
                        | "search_engine"
                        | "read_sources"
                        | "open_page"
                        | "document"
                        | "research_browser"
                        | "hyper_web_crawler"
                        | "census_reader"
                        | "research"
                        | "family"
                        | "save_finding"
                        | "calculate"
                )
            })
            && self.connections.is_empty()
            && self.policy.mail.is_empty()
            && self.policy.delivery_project.is_empty()
            && !self.policy.update_preview
            && !self.policy.on_context_change
    }
    fn deadline(&self, after: i64) -> Option<i64> {
        if !self.scheduled {
            return None;
        }
        let (h, m) = self.clock()?;
        match self.repeat.as_str() {
            "Every minute" => after.checked_add(60),
            "Continuous" if self.continuous_research() => after.checked_add(60),
            "Hourly" => after.checked_add(3600),
            "Daily" => daily(after, Time::from_hms(h, m, 0).ok()?, offset),
            _ => None,
        }
    }
}

impl AgentRecord {
    pub fn stop_continuous(&mut self) {
        if self.settings.repeat == "Continuous" {
            self.settings.scheduled = false;
            self.next_run = None;
        }
    }
    pub fn research_finished(
        &mut self,
        run: &crate::store::Chat,
        at: i64,
        cause: Option<crate::failure::StopCause>,
    ) {
        use crate::failure::StopCause;
        if self.settings.repeat != "Continuous"
            || !self.settings.scheduled
            || run.agent != self.id
            || run.agent_followup()
        {
            return;
        }
        if matches!(
            cause,
            Some(StopCause::Control | StopCause::Access | StopCause::Page | StopCause::Save)
        ) || (run.error == "Stopped." && cause.is_none())
        {
            self.stop_continuous();
            return;
        }
        // Start the interval at completion. A long run must never queue a backlog.
        let growth = run.events.iter().skip(run.checkpoint.first_event).any(|e| {
            e["treeAssessment"]["expanded"] == true
                && e["reportedCitations"].is_array()
                && e.get("reportError").is_none()
        });
        let delay = if !run.error.is_empty() {
            3600
        } else if growth {
            60
        } else {
            900
        };
        self.next_run = at.checked_add(delay);
    }
    pub fn reset_schedule(&mut self, at: i64) {
        self.next_run = self.settings.deadline(at);
    }
    pub fn due(&self, at: i64) -> bool {
        self.settings.scheduled && self.next_run.is_some_and(|due| due > 0 && due <= at)
    }
    pub fn started(&mut self, at: i64, consume: bool) {
        self.last = at;
        if consume {
            self.reset_schedule(at);
        }
    }
}

impl Store {
    // Add missing timers on upgrade without replaying a legacy agent's past.
    // Skip occurrences within a pause. Preserve an overdue post-pause timer.
    pub fn restore_schedules(&mut self, at: i64) -> bool {
        let mut changed = false;
        for agent in &mut self.agents {
            let old = agent.next_run;
            if !agent.settings.scheduled {
                agent.next_run = None;
            } else if old.is_none_or(|v| v <= 0 || OffsetDateTime::from_unix_timestamp(v).is_err())
            {
                agent.reset_schedule(at);
            }
            if agent.next_run.is_some_and(|v| v < self.paused_until) {
                agent.reset_schedule(self.paused_until - 1);
            }
            changed |= agent.next_run != old;
        }
        changed
    }
    pub fn pause_schedules(&mut self, at: i64, until: i64) {
        // Explicit early resume restarts intervals from the resume action.
        if self.paused_until > at && until == 0 {
            for agent in &mut self.agents {
                agent.reset_schedule(at);
            }
        }
        self.paused_until = until;
        self.restore_schedules(at);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn scheduled(repeat: &str) -> AgentRecord {
        Agent {
            scheduled: true,
            repeat: repeat.into(),
            ..Default::default()
        }
        .into()
    }

    #[test]
    fn continuous_research_respects_pauses_backoff_and_stop() {
        use crate::{failure::StopCause, store::Chat};
        let mut agent = scheduled("Continuous");
        agent.settings.tools = vec!["search".into(), "research_plan".into()];
        let mut run = Chat {
            agent: agent.id.clone(),
            ..Default::default()
        };
        let at = 1_700_000_045;
        agent.reset_schedule(at);
        assert!(agent.due(at + 60));
        agent.research_finished(&run, at + 240, None);
        assert_eq!(agent.next_run, Some(at + 1140));
        run.error = "model offline".into();
        agent.research_finished(&run, at, None);
        assert_eq!(agent.next_run, Some(at + 3600));
        run.error.clear();
        run.events.push(
            serde_json::json!({"treeAssessment":{"expanded":true},"reportedCitations":["saved"]}),
        );
        agent.research_finished(&run, at, None);
        assert_eq!(agent.next_run, Some(at + 60));
        let mut store = Store::default();
        store.agents.push(agent);
        store.pause_schedules(at, at + 600);
        assert!(!store.agents[0].due(at + 599));
        let mut restored: AgentRecord =
            serde_json::from_str(&serde_json::to_string(&store.agents[0]).unwrap()).unwrap();
        assert!(restored.due(at + 700));
        restored.research_finished(&run, at + 800, Some(StopCause::Control));
        restored.reset_schedule(at + 900);
        assert!(!restored.settings.scheduled && restored.next_run.is_none());
        restored.settings.scheduled = true;
        restored.settings.tools.push("save_page".into());
        restored.reset_schedule(at);
        assert!(restored.next_run.is_none());
    }

    #[test]
    fn intervals_are_elapsed_time_and_overdue_starts_never_replay() {
        let at = 1_700_000_045;
        for (repeat, seconds) in [("Hourly", 3600), ("Every minute", 60)] {
            let mut a = scheduled(repeat);
            a.reset_schedule(at);
            assert!(!a.due(at + seconds - 1));
            assert!(a.due(at + seconds));
            a.started(at + 5, false);
            assert_eq!(a.next_run, Some(at + seconds));
            let text = serde_json::to_string(&a).unwrap();
            let mut restored: AgentRecord = serde_json::from_str(&text).unwrap();
            let wake = at + 86400;
            assert!(restored.due(wake));
            restored.started(wake, true);
            assert!(!restored.due(wake));
            assert_eq!(restored.next_run, Some(wake + seconds));
            assert!(
                !serde_yaml_ng::to_string(&restored.agent())
                    .unwrap()
                    .contains("next_run")
            );
            restored.settings.scheduled = false;
            assert!(!restored.due(wake + seconds));
        }
    }

    #[test]
    fn upgrade_and_pause_do_not_create_an_unintended_start() {
        let at = 1_700_000_045;
        let mut raw = serde_json::to_value(scheduled("Hourly")).unwrap();
        raw.as_object_mut().unwrap().remove("next_run");
        raw["last"] = serde_json::json!(at - 86400);
        let mut store = Store {
            paused_until: 0,
            agents: vec![serde_json::from_value(raw).unwrap()],
            ..Store::default()
        };
        assert!(store.restore_schedules(at));
        assert_eq!(store.agents[0].next_run, Some(at + 3600));
        assert!(!store.restore_schedules(at + 3602));
        assert!(store.agents[0].due(at + 3602));
        store.pause_schedules(at + 3602, at + 5000);
        assert!(!store.agents[0].due(at + 5000));
        assert!(!store.restore_schedules(at + 9000));
        assert!(store.agents[0].due(at + 9000));
        store.pause_schedules(at + 9000, at + 20000);
        store.pause_schedules(at + 9010, 0);
        assert_eq!(store.agents[0].next_run, Some(at + 12610));
    }

    #[test]
    fn daily_time_uses_local_date_across_daylight_changes() {
        let day = 1_700_006_400; // 00:00 UTC
        let hour = 3600;
        let spring = |t| Some(if t < day + 8 * hour { -21600 } else { -18000 });
        let fall = |t| Some(if t < day + 7 * hour { -18000 } else { -21600 });
        let morning = Time::from_hms(9, 0, 0).unwrap();
        let scheduled = |h| Time::from_hms(h, 30, 0).unwrap();
        assert_eq!(
            daily(day - 9 * hour, morning, spring),
            Some(day + 14 * hour)
        );
        assert_eq!(daily(day - 10 * hour, morning, fall), Some(day + 15 * hour));
        assert_eq!(
            daily(day + 6 * hour, scheduled(2), spring),
            Some(day + 8 * hour + 1800)
        );
        assert_eq!(
            daily(day + 5 * hour, scheduled(1), fall),
            Some(day + 6 * hour + 1800)
        );
        assert_eq!(
            daily(day + 7 * hour, scheduled(1), fall),
            Some(day + 31 * hour + 1800)
        );
    }
}
