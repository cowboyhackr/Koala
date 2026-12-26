//! Server reachability is transient. A saved model name never proves the
//! server is reachable. An old discovery reply cannot change a new provider.
use crate::{
    Desktop, engine,
    store::{Result, Store},
};
use gpui::Context;

#[derive(Default)]
pub struct Health {
    server: String,
    revision: u64,
    checking: bool,
    online: Option<bool>,
    pub probe: Probe,
}

impl Health {
    pub fn begin(&mut self, server: &str) -> u64 {
        self.revision = self.revision.wrapping_add(1);
        if self.server != server {
            self.online = None;
            self.server = server.to_owned();
        }
        self.checking = true;
        self.revision
    }
    pub fn connected(&mut self, server: &str) {
        self.begin(server);
        self.online = Some(true);
        self.checking = false;
    }
    pub fn state(&self, s: &Store) -> Option<bool> {
        if s.selected_server().as_deref().ok() != Some(&self.server) {
            return None;
        }
        self.online
    }
    fn pending(&self, s: &Store) -> bool {
        self.checking && s.selected_server().as_deref().ok() == Some(&self.server)
    }
    pub fn label(&self, s: &Store) -> String {
        match (self.state(s), s.model.is_empty()) {
            (None, _) if self.pending(s) => "Connecting…".into(),
            (Some(true), true) => "Select model".into(),
            (_, true) => "No connection".into(),
            (Some(false), false) => format!("{} · Offline", s.model),
            _ => s.model.clone(),
        }
    }
    pub(crate) fn complete(
        &mut self,
        s: &mut Store,
        ticket: u64,
        models: Result<Vec<String>>,
        busy: bool,
    ) -> Result<bool> {
        if ticket != self.revision || !self.pending(s) {
            return Ok(false);
        }
        self.checking = false;
        self.online = Some(models.is_ok());
        let names = models?;
        if busy {
            return Ok(false);
        }
        let previous = (s.model.clone(), s.models.clone());
        if names.is_empty() {
            s.models.clear();
        } else {
            s.select_provider(&self.server, names)?;
        }
        Ok(previous.0 != s.model || previous.1 != s.models)
    }
}
impl Desktop {
    pub fn discover_models(&mut self, manual: bool, cx: &mut Context<Self>) {
        if cfg!(any(test, feature = "snapshots")) || self.blocked || self.server_check {
            return;
        }
        let server = match self.data.selected_server() {
            Ok(server) => server,
            Err(e) => {
                if manual {
                    self.error = e;
                }
                return;
            }
        };
        if self.health.pending(&self.data) {
            return;
        }
        let ticket = self.health.begin(&server);
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(engine::list_models(&server, None, false));
        });
        cx.spawn(async move |this, cx| {
            let Ok(result) = rx.recv().await else {
                return;
            };
            let _ = this.update(cx, |d, cx| {
                if d.blocked {
                    return;
                }
                if d.server_check {
                    if ticket == d.health.revision {
                        d.health.checking = false;
                        cx.notify();
                    }
                    return;
                }
                let report = manual && d.view == crate::View::Model;
                match d
                    .health
                    .complete(&mut d.data, ticket, result, !d.jobs.is_empty())
                {
                    Ok(changed) => {
                        if changed {
                            d.cancel_model_test();
                            d.dirty = true;
                        }
                        if report
                            && ticket == d.health.revision
                            && d.health.state(&d.data) == Some(true)
                            && !d.data.model.is_empty()
                            && !d.data.models.contains(&d.data.model)
                        {
                            d.error = format!(
                                "The server did not list the selected model: {}.",
                                d.data.model
                            );
                        }
                    }
                    Err(e) if report => d.error = e,
                    Err(_) => {}
                }
                cx.notify();
            });
        })
        .detach();
    }
    pub fn model_online(&self) -> bool {
        self.health
            .state(&self.data)
            .unwrap_or({ cfg!(any(test, feature = "snapshots")) && !self.data.model.is_empty() })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn startup_refresh_handles_empty_offline_and_reordered_responses() {
        let mut s = Store::default();
        let mut h = Health::default();
        let old = h.begin(&s.server);
        assert_eq!(h.label(&s), "Connecting…");
        let ticket = h.begin(&s.server);
        h.complete(&mut s, ticket, Ok(vec![]), false).unwrap();
        assert_eq!(h.label(&s), "Select model");
        assert!(
            !h.complete(&mut s, old, Ok(vec!["old".into()]), false)
                .unwrap()
        );
        assert!(s.model.is_empty());
        let ticket = h.begin(&s.server);
        assert!(
            h.complete(&mut s, ticket, Ok(vec!["demo".into()]), false)
                .unwrap()
        );
        let ticket = h.begin(&s.server);
        assert!(
            h.complete(&mut s, ticket, Err("Offline".into()), false)
                .is_err()
        );
        assert_eq!(h.label(&s), "demo · Offline");
        assert_eq!(s.models, ["demo"]);
        let ticket = h.begin(&s.server);
        h.complete(&mut s, ticket, Ok(vec!["other".into()]), true)
            .unwrap();
        assert_eq!(s.models, ["demo"]);
        assert_eq!(h.label(&s), "demo");
        let ticket = h.begin(&s.server);
        h.complete(&mut s, ticket, Ok(vec!["other".into()]), false)
            .unwrap();
        assert_eq!(s.model, "demo");
        assert_eq!(s.models, ["other"]);
        let ticket = h.begin(&s.server);
        s.server = "http://127.0.0.1:9001/v1".into();
        assert!(
            !h.complete(&mut s, ticket, Ok(vec!["stale".into()]), false)
                .unwrap()
        );
        assert!(h.state(&s).is_none());
        assert_eq!(s.models, ["other"]);
    }
}

#[derive(Default)]
pub enum Probe {
    #[default]
    Idle,
    Running(engine::Stop),
    Passed,
    Failed(String),
}

impl Desktop {
    pub(super) fn cancel_model_test(&mut self) {
        if let Probe::Running(stop) = std::mem::take(&mut self.health.probe) {
            stop.store(true, std::sync::atomic::Ordering::Release);
        }
    }
    fn finish_probe(&mut self, stop: &engine::Stop, reply: Result<()>) {
        if matches!(&self.health.probe,Probe::Running(current) if std::sync::Arc::ptr_eq(stop,current))
        {
            self.health.probe = match reply {
                Ok(()) => Probe::Passed,
                Err(e) => Probe::Failed(e),
            };
        }
    }
    pub(super) fn test_selected_model(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if self.server_check
            || matches!(self.health.probe, Probe::Running(_))
            || self.view != crate::View::Model
        {
            return Ok(());
        }
        self.cancel_model_test();
        let server = self
            .data
            .server_ref(self.get("saved_server"), self.get("server").trim())?;
        let model = self.data.model.clone();
        let key = (!self.get("key").is_empty()).then(|| self.get("key").to_owned());
        let context = self.get("ctx").trim().parse().unwrap_or_default();
        let stop = engine::Stop::default();
        self.health.probe = Probe::Running(stop.clone());
        let (tx, rx) = async_channel::bounded(1);
        let cancel = stop.clone();
        std::thread::spawn(move || {
            let _ = tx.send_blocking(engine::connection::test(
                &server, &model, context, key, &cancel,
            ));
        });
        cx.spawn(async move |this, cx| {
            let Ok(reply) = rx.recv().await else { return };
            let _ = this.update(cx, |app, cx| {
                app.finish_probe(&stop, reply);
                cx.notify();
            });
        })
        .detach();
        cx.notify();
        Ok(())
    }
}

#[cfg(all(test, feature = "snapshots"))]
#[gpui::test]
fn stale_status_is_discarded(cx: &mut gpui::TestAppContext) {
    cx.add_window(Desktop::new)
        .update(cx, |a, _, _| {
            a.go(crate::View::Model);
            for field in ["server", "key", "ctx", "saved_server"] {
                let old = engine::Stop::default();
                a.health.probe = Probe::Running(old.clone());
                a.put(field, "changed");
                assert!(old.load(std::sync::atomic::Ordering::Acquire));
                let current = engine::Stop::default();
                a.health.probe = Probe::Running(current.clone());
                a.finish_probe(&old, Ok(()));
                assert!(matches!(a.health.probe, Probe::Running(_)));
                a.finish_probe(&current, Err("offline".into()));
                assert!(matches!(a.health.probe, Probe::Failed(_)));
            }
            a.go(crate::View::Chat);
            assert!(matches!(a.health.probe, Probe::Idle));
        })
        .unwrap();
}
