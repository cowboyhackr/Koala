//! Back navigation stores only view and object identifiers. Re-entering a
//! connector rechecks ownership and never restores credentials or draft text.
use super::{Context, Desktop, Tab, View, project_paths};
use View::*;

pub(super) struct Route {
    view: View,
    owner: (String, String),
    project: String,
    provider: String,
    mailbox: String,
    paths: bool,
    agent: String,
    eval_tab: String,
    trigger: String,
}

fn settings(v: View) -> bool {
    matches!(v, Settings | Model | Network)
}
fn root(v: View) -> bool {
    matches!(v, Chat | Agents | Workspace | Page | Files)
}

impl Route {
    fn label(&self, tab: Tab) -> &str {
        match self.view {
            Chat | Files | Workspace | Page if tab == Tab::Code => "Code",
            Chat | Files | Workspace | Page if tab == Tab::Agents => "Agents",
            Chat | Files | Workspace | Page => "Chat",
            Agents => "Agents",
            Evals => "Evals",
            Contexts => "Contexts",
            Settings | Network | Model => "Settings",
            Tools => "Tools",
            Brand => "Custom branding",
            Connections if self.paths => "File paths",
            Connections if !self.provider.is_empty() => &self.provider,
            Connections => "Connectors",
            Roadmap => "Product roadmap",
            Architecture => "Architecture",
            History => "History",
            Activity => "Activity",
        }
    }
}

impl Desktop {
    pub(super) fn back_label(&self) -> &str {
        if matches!(self.view, Chat | Page | Workspace)
            && self.data.chat().is_some_and(|c| !c.agent.is_empty())
        {
            return "Agent";
        }
        if self.showing_agents() && !self.panel.agent_page.is_empty() {
            return "All agents";
        }
        if self.mail_detail() || self.path_page() {
            return "Connectors";
        }
        self.trail.last().map_or("Chat", |r| r.label(self.tab))
    }

    pub(super) fn remember_route(&mut self, next: View) {
        if root(next) {
            self.trail.clear();
            return;
        }
        if next == self.view || settings(self.view) && settings(next) {
            return;
        }
        if self.trail.len() >= 64 {
            self.trail.remove(0);
        }
        let connector = self.view == Connections;
        let get = |key: &str| {
            if connector {
                self.get(key).to_owned()
            } else {
                String::new()
            }
        };
        // Keyboard focus tokens can contain the action. Only keep navigation
        // buttons, never labels, text input, file names or arbitrary commands.
        let trigger = if next == Activity {
            "#activity".to_owned()
        } else if self.editor.key.starts_with('#')
            && self.editor.key.ends_with(&format!("/Go({next:?})"))
        {
            self.editor.key.clone()
        } else {
            String::new()
        };
        self.trail.push(Route {
            view: self.view,
            owner: (self.data.current.clone(), self.data.project.clone()),
            project: get("project_account"),
            provider: get("mail_provider"),
            mailbox: get("mail_id"),
            paths: self.path_page(),
            agent: match self.view {
                Evals => self.get("eval_agent").into(),
                Contexts => self.get("access_agent").into(),
                _ => String::new(),
            },
            eval_tab: if self.view == Evals {
                self.get("eval_tab").to_owned()
            } else {
                String::new()
            },
            trigger,
        });
    }

    pub(super) fn restore_route(&mut self, cx: &mut Context<Self>) {
        let Some(r) = self.trail.pop() else { return };
        if r.owner.0 != self.data.current || r.owner.1 != self.data.project {
            self.go(if self.tab == Tab::Agents && self.data.current.is_empty() {
                Agents
            } else {
                Chat
            });
            return;
        }
        self.show_view(r.view);
        match r.view {
            Connections if self.data.projects.iter().any(|p| p.id == r.project) => {
                self.put("project_account", r.project);
                if r.paths {
                    let _ = self.path_action(project_paths::Action::Open, cx);
                } else if !r.provider.is_empty() {
                    let _ = self.open_mail_settings(&r.provider, &r.mailbox);
                }
            }
            Contexts if self.data.agents.iter().any(|a| a.id == r.agent) => {
                self.load_access(r.agent)
            }
            Evals if self.data.agents.iter().any(|a| a.id == r.agent) => {
                self.load_eval(r.agent);
                if !r.eval_tab.is_empty() {
                    self.put("eval_tab", r.eval_tab);
                }
            }
            _ => {}
        }
        if !r.trigger.is_empty() {
            self.editor.key = r.trigger;
        }
    }
}
