//! Build the run dialog and clipboard from the same saved records.
//! Never consult today's mailbox, connection or agent configuration.
use crate::{crawler, store::Chat};
use serde_json::Value;

#[derive(Default)]
pub(super) struct Evidence {
    pub goal: String,
    pub assessment: String,
    pub searches: Vec<String>,
    pub messages: Vec<Letter>,
    pub has_mail: bool,
    pub more: bool,
    pub empty: bool,
}

pub(super) struct Letter {
    pub subject: String,
    pub author: String,
    pub body: String,
    pub truncated: bool,
}
fn text(v: &Value) -> &str {
    v.as_str().unwrap_or_default().trim()
}

fn date(v: &Value) -> String {
    let timestamp = v.as_i64().or_else(|| text(v).parse().ok());
    if let Some(ms) = timestamp.filter(|n| (1_000_000_000_000..=253_402_300_799_999).contains(n)) {
        return crate::views::stamp(ms / 1000);
    }
    text(v).to_owned()
}
impl Evidence {
    pub fn from_run(c: &Chat, expanded: bool) -> Self {
        let mut out = Self::default();
        if c.agent.is_empty() {
            return out;
        }
        out.goal = c.checkpoint.goal.clone();
        if let Some(v) = c
            .events
            .iter()
            .skip(c.checkpoint.first_event)
            .rev()
            .find_map(|e| e.get("goalAssessment").filter(|v| v["met"].is_boolean()))
        {
            out.assessment = format!(
                "Model assessment: {}. {}",
                if v["met"] == true { "Met" } else { "Not met" },
                text(&v["reason"])
            );
        } else if !out.goal.trim().is_empty() {
            out.assessment = "Not assessed".into()
        }
        let mut seen = std::collections::HashSet::new();
        let mut pending = std::collections::HashMap::new();
        let mut matched = false;
        for e in crawler::scoped_events(c) {
            let a = &e["action"];
            let r = &e["result"];
            let account = text(&a["account"]);
            let folder = text(&r["mailboxFolder"]);
            match a["tool"].as_str() {
                Some("search_mail") if e.get("error").is_none() && r["messages"].is_array() => {
                    let filter = text(&a["input"]);
                    let label = [
                        folder,
                        if filter.is_empty() {
                            "All messages"
                        } else {
                            filter
                        },
                    ]
                    .into_iter()
                    .filter(|s| !s.is_empty())
                    .collect::<Vec<_>>()
                    .join(" · ");
                    if !out.searches.contains(&label) {
                        out.searches.push(label);
                    }
                    matched |= r["messages"].as_array().is_some_and(|v| !v.is_empty());
                    pending.insert(
                        (account, folder, filter),
                        !r["next"].is_null() || r["truncated"] == true,
                    );
                }
                Some("read_mail") if r.is_object() || e["error"].is_string() => {
                    out.has_mail = true;
                    if !expanded {
                        continue;
                    }
                    let id = text(&a["input"]);
                    if !id.is_empty() && !seen.insert((account, folder, id)) {
                        continue;
                    }
                    let when = date(&r["date"]);
                    let author = [text(&r["from"]), &when]
                        .into_iter()
                        .filter(|s| !s.is_empty())
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let body = e["error"]
                        .as_str()
                        .or_else(|| r["error"].as_str())
                        .or_else(|| r["body"].as_str())
                        .filter(|t| !t.trim().is_empty())
                        .unwrap_or("No plain-text body");
                    out.messages.push(Letter {
                        subject: text(&r["subject"]).into(),
                        author,
                        body: body.to_owned(),
                        truncated: r["truncated"] == true,
                    });
                }
                _ => {}
            }
        }
        out.more = pending.values().any(|&v| v);
        out.empty = !out.searches.is_empty() && !matched && !out.has_mail && !out.more;
        out
    }
    pub fn copy(&self) -> String {
        let mut lines = vec![];
        if !self.assessment.is_empty() {
            lines.extend([
                "Goal threshold".to_owned(),
                self.goal.clone(),
                self.assessment.clone(),
            ]);
        }
        lines.extend(self.searches.iter().cloned());
        if self.has_mail {
            lines.push("Email sources".to_owned());
        }
        for m in &self.messages {
            lines.extend([m.subject.clone(), m.author.clone(), m.body.clone()]);
            if m.truncated {
                lines.push("Excerpt".into())
            }
        }
        if self.empty {
            lines.push("No matching messages".into());
        }
        if self.more {
            lines.push("More matches are available. Refine the search.".into());
        }
        lines
            .into_iter()
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("\n")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn copy_matches_visible_mail_and_never_crosses_the_recorded_agent_scope() {
        let mut c = Chat {
            agent: "active".into(),
            events: vec![
                json!({"action":{"tool":"search_mail","account":"example","input":"report"},"result":{"mailboxFolder":"Reviews","messages":[{"id":"1"}],"next":20}}),
                json!({"action":{"tool":"read_mail","account":"example","input":"1"},"result":{"subject":"Test report","from":"Team","body":"Reviewed items","truncated":true}}),
                json!({"action":{"tool":"search_mail","account":"example","input":"report","offset":20},"result":{"mailboxFolder":"Reviews","messages":[],"next":null}}),
                json!({"request":{},"scope":"agent","agent":"other"}),
                json!({"action":{"tool":"read_mail","account":"other","input":"1"},"result":{"body":"Unrelated content"}}),
            ],
            ..Default::default()
        };
        let collapsed = Evidence::from_run(&c, false);
        assert!(collapsed.has_mail && !collapsed.more && !collapsed.empty);
        assert_eq!(collapsed.copy(), "Reviews · report\nEmail sources");
        let open = Evidence::from_run(&c, true).copy();
        assert!(open.contains("Test report\nTeam\nReviewed items\nExcerpt"));
        assert!(!open.contains("Unrelated content"));
        c.events.truncate(1);
        assert!(Evidence::from_run(&c, false).more);
        c.events[0]["result"] = json!({"messages":[]});
        assert!(Evidence::from_run(&c, true).empty);
    }
    #[test]
    fn previous_goal_decisions_do_not_score_a_later_turn() {
        let mut c = Chat {
            agent: "a".into(),
            events: vec![json!({"goalAssessment":{"met":true,"reason":"Previous."}})],
            ..Default::default()
        };
        c.checkpoint.first_event = 1;
        c.checkpoint.goal = "Supply a count.".into();
        let text = Evidence::from_run(&c, false).copy();
        assert!(text.contains("Supply a count.\nNot assessed") && !text.contains("Previous"));
        c.events
            .push(json!({"goalAssessment":{"met":false,"reason":"Count missing."}}));
        assert!(
            Evidence::from_run(&c, false)
                .copy()
                .contains("Not met. Count missing.")
        );
    }
}
