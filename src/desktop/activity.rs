use crate::{REFLECTION, store::*};
use time::{Date, OffsetDateTime, UtcOffset};

fn period(date: Date, today: Date) -> String {
    let age = (today - date).whole_days();
    let monday = i64::from(today.weekday().number_days_from_monday());
    if age <= 0 {
        "Today".into()
    } else if age == 1 {
        "Yesterday".into()
    } else if age <= monday {
        "This week".into()
    } else if age <= monday + 7 {
        "Last week".into()
    } else {
        format!("{} {}", date.month(), date.year())
    }
}

impl Chat {
    pub fn in_activity(&self) -> bool {
        self.unread && !self.archived && self.project != REFLECTION
    }
    pub fn period(&self, today: Date) -> String {
        let Ok(t) = OffsetDateTime::from_unix_timestamp(self.updated) else {
            return "Date unavailable".into();
        };
        if self.updated <= 0 {
            return "Date unavailable".into();
        }
        let local = t.to_offset(UtcOffset::local_offset_at(t).unwrap_or(UtcOffset::UTC));
        period(local.date(), today)
    }
    pub fn activity_title(&self) -> String {
        if self.agent.is_empty() {
            return self.title.clone();
        }
        if self.checkpoint.running {
            return "Running…".into();
        }
        if self.agent_stop().is_some() {
            return "Stopped".into();
        }
        if crate::run_report::source_interruption(self) {
            return "Interrupted".into();
        }
        if !self.error.is_empty() {
            return "Failed".into();
        }
        self.messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.content.trim().is_empty())
            .map_or_else(
                || "Completed".into(),
                |m| m.content.trim().chars().take(240).collect(),
            )
    }
}
impl crate::Desktop {
    pub fn activity_visible(&self) -> bool {
        use crate::View;
        self.window_active
            && !self.blocked
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && !(self.menu && self.panel.mobile)
            && match self.view {
                View::Chat => true,
                View::Files | View::Page | View::Workspace => {
                    !self.panel.full && !self.showing_agents()
                }
                _ => false,
            }
    }
    // The regular save tick combines this flag with draft and navigation changes.
    pub fn read_visible_activity(&mut self) {
        if self.activity_visible()
            && self.recovery.failure.is_empty()
            && !self.data.current.is_empty()
            && let Some(c) = self
                .data
                .chats
                .iter_mut()
                .find(|c| c.id == self.data.current)
            && c.in_activity()
        {
            c.unread = false;
            self.dirty = true;
        }
    }
    pub fn more_unread(&mut self) {
        let limit = self.panel.activity_limit;
        self.panel.activity_limit = limit.saturating_add(50);
        if let Some(next) = self.data.unread().get(limit) {
            let token = if self.locked_during_reply(&crate::Cmd::Select(next.id.clone())) {
                format!("#activity/read/{}", next.id)
            } else {
                format!("#chat/{}", next.id)
            };
            self.focus_field(&token);
        }
    }
    pub fn read_and_focus(&mut self, key: Option<&str>) -> crate::Result<()> {
        let index = key.and_then(|k| self.data.unread().iter().position(|c| c.id == k));
        if let Err(error) = self.mark_activity(key) {
            self.focus_field(
                &key.map_or_else(|| "#activity/all".into(), |k| format!("#activity/read/{k}")),
            );
            return Err(error);
        }
        let next = index.and_then(|i| {
            let unread = self.data.unread();
            let row = unread.get(i).or_else(|| unread.last())?;
            Some(format!("#activity/read/{}", row.id))
        });
        self.focus_field(next.as_deref().unwrap_or("#activity/close"));
        Ok(())
    }
    pub fn mark_activity(&mut self, key: Option<&str>) -> crate::Result<()> {
        let pending: Vec<_> = self
            .data
            .chats
            .iter()
            .enumerate()
            .filter(|(_, c)| c.in_activity() && key.is_none_or(|k| k == c.id))
            .map(|(i, _)| i)
            .collect();
        if pending.is_empty() {
            return Ok(());
        }
        // Navigation and pending draft changes set dirty before the next save tick.
        // Persist them with the read flags. A failed save still blocks further edits.
        if self.profile.is_none() || !self.recovery.failure.is_empty() {
            return Err("Could not save read status.".into());
        }
        self.data.read_activity(key);
        self.persist();
        if self.dirty {
            for index in pending {
                self.data.chats[index].unread = true;
            }
            return Err("Could not save read status.".into());
        }
        Ok(())
    }
    pub fn activity_label(&self, c: &Chat) -> String {
        if !c.agent.is_empty()
            && let Some(job) = self.jobs.get(&c.id)
        {
            if job.stop.load(std::sync::atomic::Ordering::Acquire) {
                return "Stopping…".into();
            }
            if job.paused.load(std::sync::atomic::Ordering::Acquire) {
                return "Paused".into();
            }
        }
        c.activity_title()
    }
}
impl Store {
    pub fn unread(&self) -> Vec<&Chat> {
        let mut items: Vec<_> = self.chats.iter().filter(|c| c.in_activity()).collect();
        items.sort_by(|a, b| b.updated.cmp(&a.updated).then_with(|| a.id.cmp(&b.id)));
        items
    }
    pub fn read_activity(&mut self, key: Option<&str>) {
        for c in self
            .chats
            .iter_mut()
            .filter(|c| c.in_activity() && key.is_none_or(|k| k == c.id))
        {
            c.unread = false;
        }
    }
    pub fn activity_owner(&self, c: &Chat, labels: &crate::navigation::ProjectLabels) -> String {
        if !c.agent.is_empty() {
            let name = self
                .agents
                .iter()
                .find(|a| a.id == c.agent)
                .map_or(c.title.as_str(), |a| a.settings.name.as_str());
            format!("Agents · {name}")
        } else if let Some(p) = self.projects.iter().find(|p| p.id == c.project) {
            format!(
                "{} · {}",
                if p.code { "Code" } else { "Chats" },
                labels.label(p, false)
            )
        } else {
            "Chats · General".into()
        }
    }
}

#[test]
fn activity_calendar_and_read_state() {
    use time::{Duration, Month};
    let monday = Date::from_calendar_date(2026, Month::March, 9).unwrap();
    for (days, expected) in [
        (0, "Today"),
        (1, "Yesterday"),
        (2, "Last week"),
        (7, "Last week"),
        (8, "March 2026"),
        (9, "February 2026"),
    ] {
        assert_eq!(period(monday - Duration::days(days), monday), expected);
    }
    assert_eq!(period(monday, monday + Duration::days(2)), "This week");
    let mut s = Store::default();
    for (id, project, archived, updated) in [
        ("a", "", false, 4),
        ("b", "", false, 6),
        ("c", REFLECTION, false, 7),
        ("d", "", true, 8),
    ] {
        s.chats.push(Chat {
            id: id.into(),
            project: project.into(),
            unread: true,
            archived,
            updated,
            ..Default::default()
        });
    }
    assert_eq!(
        s.unread().iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
        ["b", "a"]
    );
    s.read_activity(Some("b"));
    assert_eq!(s.unread()[0].id, "a");
    s.read_activity(None);
    assert!(s.unread().is_empty());
    assert!(s.chats[2].unread && s.chats[3].unread);
}
