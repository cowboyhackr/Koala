use super::*;
use panels::{Operation::*, *};
use widgets::*;

fn outcome(text: &str) -> String {
    let mut lines = text.lines().map(str::trim).filter(|s| !s.is_empty());
    let first = lines.next().unwrap_or_default();
    let heading = |s: &str| {
        let n = s.bytes().take_while(|b| *b == b'#').count();
        (1..=6).contains(&n) && s[n..].starts_with(char::is_whitespace)
    };
    let lead = if heading(first) || first.trim_end_matches('*').ends_with(':') {
        lines.next().unwrap_or(first)
    } else {
        first
    };
    let lead = if heading(lead) {
        lead.trim_start_matches('#')
    } else {
        lead.strip_prefix("- ")
            .or_else(|| lead.strip_prefix("* "))
            .unwrap_or(lead)
    };
    let short = lead
        .trim_start()
        .chars()
        .take(512)
        .collect::<String>()
        .replace("**", "")
        .replace("__", "");
    let short = short.trim();
    if short.is_empty() {
        return "No outcome recorded.".into();
    }
    let end = short
        .char_indices()
        .find_map(|(i, c)| {
            (matches!(c, '.' | '!' | '?')
                && (short[i + 1..].is_empty() || short[i + 1..].starts_with(char::is_whitespace)))
            .then_some(i + 1)
        })
        .unwrap_or(short.len());
    let sentence = &short[..end];
    if sentence.chars().count() <= 84 {
        return sentence.into();
    }
    let clip = sentence.chars().take(83).collect::<String>();
    let whole = clip
        .rsplit_once(char::is_whitespace)
        .map_or(clip.as_str(), |(left, _)| left);
    format!("{}…", whole.trim_end())
}
#[::core::prelude::v1::test]
fn outcomes_prefer_the_first_sentence_after_the_heading() {
    assert_eq!(
        outcome("## Note\n\n- **Ready** for review. Read more."),
        "Ready for review."
    );
    assert_eq!(
        outcome("**Status:**\n* Version 2.1 passed! More."),
        "Version 2.1 passed!"
    );
    assert_eq!(outcome("# Only heading"), "Only heading");
    assert_eq!(outcome(&"é".repeat(85)), format!("{}…", "é".repeat(83)));
}
#[::core::prelude::v1::test]
fn only_recorded_mail_counts_replace_the_preview() {
    let mut c: Chat = serde_json::from_value(json!({"matchedEmailCount":0})).unwrap();
    assert_eq!(Desktop::recorded_preview(&c), "No new matching emails.");
    c.matched_email_count = Some(1);
    assert_eq!(Desktop::recorded_preview(&c), "Checked 1 matching email.");
    c.matched_email_count = Some(3);
    assert_eq!(Desktop::recorded_preview(&c), "Checked 3 matching emails.");
    c.error = "Disconnected.".into();
    assert_eq!(Desktop::recorded_preview(&c), "Failed · Disconnected.");
}
fn schedule(agent: &Agent) -> String {
    if !agent.scheduled && agent.policy.update_preview {
        return "On tree growth".into();
    }
    if agent.repeat == "Daily" {
        format!("Daily · {}", agent.time)
    } else {
        agent.repeat.clone()
    }
}
fn status(agent: &Agent, running: bool) -> &'static str {
    if running {
        "Running"
    } else if agent.scheduled {
        "Scheduled"
    } else if agent.policy.update_preview {
        "Active"
    } else {
        "Paused"
    }
}
pub(super) fn response_time(stamp: i64) -> String {
    let text = recorded_at(stamp);
    if let Some((day, time)) = text.rsplit_once(", ") {
        format!("{day} · {time} {}", platform::local_zone(stamp))
    } else {
        "Time not recorded".into()
    }
}
fn recorded_at(stamp: i64) -> String {
    let Ok(t) = time::OffsetDateTime::from_unix_timestamp(stamp) else {
        return String::new();
    };
    let t = t.to_offset(time::UtcOffset::local_offset_at(t).unwrap_or(time::UtcOffset::UTC));
    format!(
        "{} {}, {}, {}:{:02}:{:02} {}",
        &t.month().to_string()[..3],
        t.day(),
        t.year(),
        (t.hour() + 11) % 12 + 1,
        t.minute(),
        t.second(),
        if t.hour() < 12 { "AM" } else { "PM" }
    )
}
impl Desktop {
    pub(super) fn run_preview(&self, c: &Chat) -> String {
        if let Some(job) = self.jobs.get(&c.id) {
            return if job.paused.load(Ordering::Acquire) {
                "Paused"
            } else {
                "Running…"
            }
            .into();
        }
        Self::recorded_preview(c)
    }
    fn recorded_preview(c: &Chat) -> String {
        if c.agent_stop().is_some() {
            return "Stopped".into();
        }
        if crate::run_report::source_interruption(c) {
            return "Interrupted · Source unavailable".into();
        }
        if !c.error.is_empty() {
            return format!("Failed · {}", outcome(&c.error));
        }
        if let Some(count) = c.matched_email_count {
            return match count {
                0 => "No new matching emails.".into(),
                1 => "Checked 1 matching email.".into(),
                _ => format!("Checked {count} matching emails."),
            };
        }
        c.messages
            .iter()
            .rev()
            .find(|m| m.role == "assistant" && !m.content.trim().is_empty())
            .map(|m| outcome(&m.content))
            .unwrap_or_else(|| "No outcome recorded.".into())
    }
    fn badge(&self, name: &'static str) -> Div {
        let (bg, fg) = match (self.dark, name) {
            (false, "Completed") => (0xecf8ef, 0x176734),
            (false, "Failed") => (0xfff1f1, 0xb52a26),
            (false, "Running" | "Running…") => (0xfbf4e3, 0x755209),
            (true, "Completed") => (0x203427, 0x88db9e),
            (true, "Failed") => (0x3d2324, 0xff9f94),
            (true, "Running" | "Running…") => (0x383021, 0xeac67d),
            (true, _) => (0x303030, 0xcdcdcd),
            _ => (0xf0f0f1, 0x55575c),
        };
        row()
            .h(px(25.))
            .flex_none()
            .px(px(9.))
            .rounded(px(6.))
            .bg(rgb(bg))
            .text_color(rgb(fg))
            .text_size(px(12.))
            .font_weight(FontWeight::SEMIBOLD)
            .child(name)
    }
    fn agent_frame(&self) -> Div {
        col()
            .flex_none()
            .w_full()
            .border_1()
            .border_color(self.line())
            .rounded(px(12.))
            .overflow_hidden()
    }
    pub fn agent_rows(&self, cx: &mut Context<Self>) -> Div {
        let mut list = self.agent_frame();
        let mobile = self.panel.mobile;
        for (index, record) in self.data.agents.iter().enumerate() {
            let a = &record.settings;
            let title = || bold(a.name.clone()).text_size(px(16.)).truncate();
            let timing = self.label(schedule(a));
            let entry = self
                .tab_button(
                    &format!("Open {}", a.name),
                    op(AgentPage(record.id.clone())),
                    format!("#agent-list/{}", record.id),
                    cx,
                )
                .w_full()
                .flex_none()
                .min_h(px(if mobile { 65. } else { 53. }))
                .px(px(16.))
                .gap(px(14.))
                .rounded_none()
                .when(index > 0, |d| d.border_t_1().border_color(self.line()))
                .when(mobile, |d| {
                    d.child(
                        col()
                            .min_w_0()
                            .flex_1()
                            .gap(px(4.))
                            .child(title())
                            .child(self.label(schedule(a))),
                    )
                })
                .when(!mobile, |d| {
                    d.child(title().flex_1().min_w_0())
                        .child(timing.mr(px(18.)))
                })
                .child(self.badge(status(a, self.agent_busy(&record.id))))
                .child(self.tinted_mark(Mark::Forward, 16., self.muted()));
            list = list.child(entry);
        }
        list
    }
    pub fn agent_overview(&self, record: &AgentRecord, cx: &mut Context<Self>) -> Div {
        let key = &record.id;
        let agent = &record.settings;
        let mobile = self.panel.mobile;
        let runs = self.nav_entries(true, key);
        let live = runs.iter().find_map(|c| {
            self.jobs
                .get(&c.id)
                .map(|job| (c.id.clone(), job.paused.load(Ordering::Acquire)))
        });
        let running = self.agent_busy(key);
        let open = self.panel.expanded_agents.contains(key);
        let mut card = self
            .agent_frame()
            .p(px(if mobile { 18. } else { 24. }))
            .text_size(px(14.))
            .child(
                self.hit("Agent details", op(AgentDetails(key.clone())), cx)
                    .gap(px(8.))
                    .h(px(29.))
                    .child(
                        self.mark(if open { Mark::Down } else { Mark::Forward }, 16.)
                            .ml(px(-5.)),
                    )
                    .child(bold("Agent details")),
            );
        if open {
            let mut buttons = bar().gap(px(8.)).mt(px(12.)).child(
                self.button("Edit", Open(Modal::Agent, key.clone()), cx)
                    .aria_label(format!("Edit {}", agent.name))
                    .h(px(44.))
                    .text_size(px(13.))
                    .px(px(16.))
                    .font_weight(FontWeight::MEDIUM),
            );
            if agent.kind == "Research" {
                buttons = buttons.child(
                    self.button("Research library", show(Layer::Library, key), cx)
                        .h(px(44.))
                        .text_size(px(13.))
                        .px(px(16.))
                        .font_weight(FontWeight::MEDIUM),
                );
            }
            card = card.child(buttons);
            let names = agent
                .connections
                .iter()
                .chain(agent.policy.mail.iter())
                .map(|id| {
                    self.data
                        .connections
                        .iter()
                        .find(|c| &c.id == id)
                        .map(|c| c.name.clone())
                        .or_else(|| {
                            self.data
                                .ext
                                .mail
                                .iter()
                                .find(|a| &a.id == id)
                                .map(|a| a.email.clone())
                        })
                        .unwrap_or_else(|| "Disconnected".into())
                })
                .collect::<Vec<_>>();
            if !names.is_empty() {
                card = card.child(self.label(names.join(", ")).mt(px(14.)));
            }
            if !agent.tools.is_empty() {
                let tools = agent
                    .tools
                    .iter()
                    .map(|id| {
                        self.data
                            .identity(id)
                            .map(|t| t.name)
                            .or_else(|| {
                                self.data
                                    .ext
                                    .catalog
                                    .iter()
                                    .find(|t| &t.id == id)
                                    .map(|t| t.name.clone())
                            })
                            .unwrap_or_else(|| id.clone())
                    })
                    .collect::<Vec<_>>();
                card = card.child(
                    col()
                        .mt(px(16.))
                        .gap(px(6.))
                        .child(bold("Tools"))
                        .child(tools.join(", ")),
                );
            }
            card = card.child(
                col()
                    .mt(px(42.))
                    .border_t_1()
                    .border_color(self.line())
                    .pt(px(20.))
                    .gap(px(12.))
                    .child(bold("Instructions").line_height(px(17.)))
                    .child(div().line_height(px(23.)).child(agent.instructions.clone()))
                    .when(!agent.goal.is_empty(), |d| {
                        d.child(bold("Goal threshold")).child(agent.goal.clone())
                    }),
            );
            if agent.scheduled
                && !running
                && let Some(due) = record.next_run
            {
                card = card.child(
                    div()
                        .mt(px(14.))
                        .child(format!("Next run: {}", recorded_at(due))),
                );
            }
            if !agent.policy.mail.is_empty() {
                let mailbox = if agent.policy.mailbox.is_empty() {
                    "INBOX"
                } else {
                    &agent.policy.mailbox
                };
                let query = if agent.policy.query.is_empty() {
                    "All messages"
                } else {
                    &agent.policy.query
                };
                card = card.child(div().mt(px(14.)).child(format!("{mailbox} · {query}")));
            }
        }
        card = card.child(
            bar()
                .mt(px(if open { 24. } else { 18. }))
                .gap(px(12.))
                .child(schedule(agent))
                .child(self.badge(if running {
                    "Running…"
                } else {
                    status(agent, false)
                })),
        );
        let unavailable = |label: &'static str| {
            row()
                .h(px(44.))
                .text_size(px(13.))
                .px(px(16.))
                .font_weight(FontWeight::MEDIUM)
                .rounded(px(8.))
                .border_1()
                .border_color(self.control_line())
                .text_color(self.muted())
                .opacity(0.56)
                .child(label)
        };
        let mut actions = bar().gap(px(8.)).mt(px(20.));
        if running {
            actions = actions.child(unavailable("Running…"));
        } else {
            actions = actions.child(
                self.primary("Run now", Run(key.clone()), cx)
                    .aria_label(format!("Run {} now", agent.name))
                    .h(px(44.))
                    .text_size(px(13.))
                    .px(px(16.))
                    .font_weight(FontWeight::MEDIUM),
            );
        }
        if !running && let Some(last) = runs.first() {
            actions = actions.child(
                self.button("Retry", show(Layer::RetryRun, &last.id), cx)
                    .h(px(44.))
                    .text_size(px(13.))
                    .px(px(16.))
                    .font_weight(FontWeight::MEDIUM),
            );
        } else {
            actions = actions.child(unavailable("Retry"));
        }
        if let Some((run, paused)) = live {
            actions = actions.child(
                self.button(
                    if paused { "Resume" } else { "Pause" },
                    op(AgentPause(key.clone(), run)),
                    cx,
                )
                .h(px(44.))
                .text_size(px(13.))
                .px(px(16.))
                .font_weight(FontWeight::MEDIUM),
            );
        } else {
            actions = actions.child(unavailable("Pause"));
        }
        let mut body = col().flex_none().child(card.child(actions)).child(
            bold("Run history")
                .mt(px(20.))
                .mb(px(12.))
                .text_size(px(16.))
                .line_height(px(18.)),
        );
        if runs.is_empty() {
            return body.child(self.label("No active runs").text_size(px(14.)));
        }
        let count = self.panel.history_limit.get(key).copied().unwrap_or(24);
        let mut history = self.agent_frame();
        for (i, c) in runs.iter().take(count).enumerate() {
            let active = self.jobs.contains_key(&c.id);
            let status = crate::run_report::status(c, active);
            let preview = self.run_preview(c);
            let stamp = recorded_at(c.updated);
            let summary = col()
                .flex_1()
                .min_w_0()
                .line_height(px(16.))
                .gap(px(3.))
                .child(
                    div()
                        .text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .child(stamp.clone()),
                )
                .child(self.label(preview).truncate());
            let show_run = self
                .tab_button(
                    &format!("Open run {stamp}"),
                    op(Transcript(key.clone(), c.id.clone())),
                    format!("#run-history/{}", c.id),
                    cx,
                )
                .gap(px(12.))
                .px(px(14.))
                .py(px(10.))
                .min_h(px(55.))
                .min_w_0()
                .rounded_none()
                .when(mobile, |d| d.w_full())
                .when(!mobile, |d| d.flex_1())
                .child(summary)
                .child(self.badge(if status == "Complete" {
                    "Completed"
                } else {
                    status
                }))
                .child(self.tinted_mark(Mark::Forward, 16., self.muted()));
            let mut item = row()
                .flex_none()
                .when(mobile, |d| d.flex_col().items_start().pb(px(10.)))
                .when(i > 0, |d| d.border_t_1().border_color(self.line()))
                .child(show_run);
            if active {
                item = item.child(unavailable("Requests and responses"));
            } else {
                item = item.child(
                    self.button("Requests and responses", show(Layer::Flow, &c.id), cx)
                        .h(px(44.))
                        .text_size(px(13.))
                        .px(px(16.))
                        .font_weight(FontWeight::MEDIUM)
                        .mr(px(12.))
                        .when(mobile, |d| d.ml(px(14.))),
                );
            }
            history = history.child(item);
        }
        body = body.child(history);
        if count < runs.len() {
            body = body.child(row().mt(px(12.)).child(self.button(
                "Show older runs",
                op(AgentHistory(key.clone())),
                cx,
            )));
        }
        body
    }
}
