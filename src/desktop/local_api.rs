use crate::{engine, store::*};
use serde::{Deserialize, Serialize};

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Local {
    pub endpoint: String,
    pub revision: String,
}
impl Local {
    pub fn new(address: &str) -> Result<Self> {
        let (url, compat) = engine::endpoint(address, false)?;
        if address.starts_with('@') || !compat {
            return Err("Use a loopback HTTP URL ending in /v1.".into());
        }
        Ok(Self {
            endpoint: url.trim_end_matches("/models").to_string(),
            revision: id(),
        })
    }
    pub fn reference(&self) -> String {
        format!("@{}|{}", self.revision, self.endpoint)
    }
}
pub fn parts(server: &str) -> Result<(&str, &str)> {
    if let Some(value) = server.strip_prefix('@') {
        let (tag, address) = value.split_once('|').ok_or("Invalid model connection.")?;
        if uuid::Uuid::parse_str(tag).is_err() || !address.trim_end_matches('/').ends_with("/v1") {
            return Err("Invalid model connection.".into());
        }
        return Ok((tag, address));
    }
    Ok(("", server))
}
impl Store {
    pub fn custom_server(&self) -> (&str, &str) {
        if self.model_connection.is_empty() && !self.server.is_empty() {
            (&self.server, &self.model)
        } else {
            self.last_local
                .as_ref()
                .map(|(url, name)| (url.as_str(), name.as_str()))
                .unwrap_or(("http://127.0.0.1:11434", ""))
        }
    }

    pub fn select_provider(&mut self, server: &str, mut models: Vec<String>) -> Result<()> {
        let (_, compat) = engine::endpoint(server, false)?;
        let (tag, address) = parts(server)?;
        let connection = if tag.is_empty() {
            String::new()
        } else {
            self.connections
                .iter()
                .find(|c| {
                    c.local
                        .as_ref()
                        .is_some_and(|d| d.revision == tag && d.endpoint == address)
                })
                .ok_or("Reconnect the selected model.")?
                .id
                .clone()
        };
        models.sort_by_cached_key(|model| {
            let name = model.to_lowercase();
            (!name.contains("qwen"), name)
        });
        models.dedup();
        if compat && models.is_empty() {
            return Err("No local models found.".into());
        }
        let changed = connection != self.model_connection
            || address.trim_end_matches('/') != self.server.trim_end_matches('/');
        let selected = if !changed && !self.model.is_empty() {
            self.model.clone()
        } else if let Some(first) = models.first() {
            if connection.is_empty() && address == self.custom_server().0 {
                let wanted = self.custom_server().1;
                models
                    .iter()
                    .find(|n| n.as_str() == wanted || n.strip_suffix(":latest") == Some(wanted))
                    .unwrap_or(first)
                    .clone()
            } else {
                first.clone()
            }
        } else {
            String::new()
        };
        if changed {
            self.ext.inference.routine.clear();
            if self.model_connection.is_empty()
                && !connection.is_empty()
                && engine::endpoint(&self.server, false).is_ok()
            {
                self.last_local = Some((self.server.clone(), self.model.clone()));
            }
        }
        self.model_connection = connection;
        self.server = address.into();
        self.model = selected;
        self.models = models;
        Ok(())
    }

    pub fn selected_server(&self) -> Result<String> {
        self.server_ref(&self.model_connection, &self.server)
    }
    pub fn server_ref(&self, connection: &str, address: &str) -> Result<String> {
        if connection.is_empty() {
            if address.starts_with('@') {
                return Err("Choose the saved model connection.".into());
            }
            return Ok(address.into());
        }
        let local = self
            .connections
            .iter()
            .find(|c| c.id == connection)
            .and_then(|c| c.local.as_ref())
            .filter(|c| c.endpoint == address)
            .ok_or("Reconnect the selected local model API.")?;
        Ok(local.reference())
    }
}
#[test]
fn aliases_are_isolated_and_cannot_redirect_saved_keys() {
    for addr in [
        "https://example.org/v1",
        "http://localhost:80/",
        "http://localhost:8888/v1?x=1",
        "http://user@localhost:8888/v1",
    ] {
        assert!(Local::new(addr).is_err());
    }
    let a = Local::new("http://localhost:8888/v1/").unwrap();
    let b = Local::new(&a.endpoint).unwrap();
    assert_ne!(a.reference(), b.reference());
    let mut store = Store {
        server: a.endpoint.clone(),
        model_connection: "first".into(),
        ..Default::default()
    };
    store.connections.push(Connection {
        id: "first".into(),
        local: Some(a.clone()),
        ..Default::default()
    });
    assert_eq!(
        engine::endpoint(&store.selected_server().unwrap(), true)
            .unwrap()
            .0,
        "http://127.0.0.1:8888/v1/chat/completions"
    );
    store.server = "http://127.0.0.1:9999/v1".into();
    assert!(store.selected_server().is_err());
    store.connections.clear();
    assert!(store.selected_server().is_err());
    assert!(store.server_ref("", &b.reference()).is_err());
}

#[test]
fn switching_providers_restores_local_choice_and_rejects_stale_results() {
    let mut store = Store {
        server: "http://127.0.0.1:11111".into(),
        model: "prior".into(),
        ..Default::default()
    };
    let local = Local::new("http://localhost:8888/v1").unwrap();
    let conn = Connection {
        id: "custom".into(),
        local: Some(local.clone()),
        ..Default::default()
    };
    store.put_connection(conn.clone(), true);
    store.ext.inference.routine = "small".into();
    assert!(store.select_provider(&local.reference(), vec![]).is_err());
    assert_eq!(store.model, "prior");
    assert_eq!(store.ext.inference.routine, "small");
    store
        .select_provider(&local.reference(), vec!["new".into(), "another".into()])
        .unwrap();
    assert_eq!(store.model, "another");
    assert_eq!(store.model_connection, "custom");
    assert!(store.ext.inference.routine.is_empty());
    let mut reopened: Store =
        serde_json::from_value(serde_json::to_value(&store).unwrap()).unwrap();
    let address = reopened.custom_server().0.to_owned();
    assert_eq!(address, "http://127.0.0.1:11111");
    reopened
        .select_provider(&address, vec!["a".into(), "prior:latest".into()])
        .unwrap();
    assert_eq!(reopened.model, "prior:latest");
    assert_eq!(reopened.selected_server().unwrap(), address);
    reopened.put_connection(conn, false);
    assert!(
        reopened
            .select_provider(&local.reference(), vec!["new".into()])
            .is_err()
    );
    reopened
        .select_provider(&address, vec!["a".into()])
        .unwrap();
    assert_eq!(reopened.model, "prior:latest");
}
