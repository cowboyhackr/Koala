//! Session credentials contain no serialization or disk backend. Keep the
//! sharing boundary between workers at the connection or credential revision.
use crate::store::Result;
use std::{
    collections::HashMap,
    sync::{LazyLock, Mutex},
};
use zeroize::Zeroizing;

#[derive(Clone, Copy, Hash, Eq, PartialEq)]
pub(crate) enum Service {
    Mail,
    YouTube,
    Pages,
}

#[derive(Default)]
struct Session(HashMap<(Service, String), Zeroizing<String>>);
static CURRENT: LazyLock<Mutex<Session>> = LazyLock::new(Default::default);

impl Session {
    fn access(&mut self, service: Service, id: &str, update: Option<&str>) -> Result<String> {
        if id.is_empty() {
            return Err("Select a connection.".into());
        }
        let key = (service, id.to_owned());
        match update {
            Some("") => { self.0.remove(&key); Ok(String::new()) }
            Some(value) => {
                self.0.insert(key,Zeroizing::new(value.to_owned()));
                Ok(String::new())
            }
            None => self.0.get(&key).map(|s|s.to_string()).ok_or_else(|| {
                let message=match service {
                    Service::Mail => "Sign in to this mailbox again in Connectors.",
                    Service::YouTube => "Edit the YouTube connection and enter its API key for this session.",
                    Service::Pages => "Edit the Cloudflare Pages connection and enter its API token for this session.",
                };
                message.to_owned()
            }),
        }
    }
}

impl Service {
    pub(crate) fn access(self, id: &str, update: Option<&str>) -> Result<String> {
        CURRENT
            .lock()
            .map_err(|_| "Session credentials unavailable.")?
            .access(self, id, update)
    }
    pub(crate) fn missing(self, id: &str) -> bool {
        CURRENT
            .lock()
            .map_or(true, |s| !s.0.contains_key(&(self, id.to_owned())))
    }
}

#[cfg(test)]
#[test]
fn credentials_expire_between_sessions_and_never_cross_connections() {
    use Service::*;
    let mut current = Session::default();
    for (service, text) in [(Mail, "first"), (Pages, "second"), (YouTube, "third")] {
        current.access(service, "same", Some(text)).unwrap();
        assert!(current.access(service, "other", None).is_err());
    }
    assert_eq!(current.access(Mail, "same", None).unwrap(), "first");
    assert_eq!(current.access(Pages, "same", None).unwrap(), "second");
    assert_eq!(current.access(YouTube, "same", None).unwrap(), "third");
    current.access(Mail, "same", Some("")).unwrap();
    assert!(current.access(Mail, "same", None).is_err());
    assert!(current.access(Pages, "same", None).is_ok());
    drop(current);
    for kind in [Mail, YouTube, Pages] {
        assert!(Session::default().access(kind, "same", None).is_err());
    }
}
