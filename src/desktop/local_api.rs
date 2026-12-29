use crate::{engine, store::*};
use serde::{Deserialize, Serialize};
use url::{Host, Url};

pub const KEY_ERROR: &str = "Use HTTPS for API keys on a network server.";
const INVALID: &str =
    "Enter an HTTP or HTTPS URL for localhost or a private IP address, with an optional /v1 path.";

// Accept literal private addresses only. No hostname lookup or automatic LAN scanning.
// Reject URL rewrites such as numeric host aliases and path traversal before routing.
pub(crate) fn base(server: &str) -> Result<Url> {
    let (_, address) = parts(server)?;
    let mut url = Url::parse(address).map_err(|_| INVALID)?;
    let raw = address.split_once("://").ok_or(INVALID)?.1;
    let (authority, path) = raw.split_once('/').unwrap_or((raw, ""));
    if !matches!(url.scheme(), "http" | "https")
        || !matches!(path, "" | "v1" | "v1/")
        || url.port() == Some(0)
        || address.chars().any(|c| c.is_control() || c.is_whitespace())
        || authority.contains(['@', '\\', '%', '?', '#'])
        || url.query().is_some()
        || url.fragment().is_some()
        || url.password().is_some()
        || !url.username().is_empty()
    {
        return Err(INVALID.into());
    }
    let host = match authority.rsplit_once(':') {
        Some((name, port)) if !authority.ends_with(']') => {
            if port.parse::<u16>().is_err() {
                return Err(INVALID.into());
            }
            name
        }
        _ => authority,
    };
    match url.host() {
        Some(Host::Domain("localhost")) => {
            url.set_host(Some("127.0.0.1")).map_err(|_| INVALID)?;
        }
        Some(Host::Ipv4(ip))
            if (ip.is_private() || ip == std::net::Ipv4Addr::LOCALHOST)
                && host == ip.to_string() => {}
        Some(Host::Ipv6(ip)) if ip.is_loopback() || ip.is_unique_local() => {}
        _ => return Err(INVALID.into()),
    }
    Ok(url)
}

pub fn network(server: &str) -> bool {
    base(server).is_ok_and(|url| !matches!(url.host_str(), Some("127.0.0.1" | "[::1]")))
}

pub fn plain_network(server: &str) -> bool {
    base(server).is_ok_and(|url| {
        url.scheme() == "http" && !matches!(url.host_str(), Some("127.0.0.1" | "[::1]"))
    })
}

#[derive(Clone, Serialize, Deserialize, PartialEq)]
pub struct Local {
    pub endpoint: String,
    pub revision: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub last_model: String,
}
impl Local {
    pub fn new(address: &str) -> Result<Self> {
        if address.starts_with('@') {
            return Err(INVALID.into());
        }
        Ok(Self {
            endpoint: base(address)?.as_str().trim_end_matches('/').to_owned(),
            revision: id(),
            last_model: String::new(),
        })
    }
    pub fn reference(&self) -> String {
        format!("@{}|{}", self.revision, self.endpoint)
    }
}
pub fn parts(server: &str) -> Result<(&str, &str)> {
    if let Some(value) = server.strip_prefix('@') {
        let (tag, address) = value.split_once('|').ok_or("Invalid model connection.")?;
        if uuid::Uuid::parse_str(tag).is_err() || address.starts_with('@') {
            return Err("Invalid model connection.".into());
        }
        return Ok((tag, address));
    }
    Ok(("", server))
}
impl Store {
    // The Network tab only discovers models. A selection commits the new provider.
    pub fn network_target(&self, address: &str) -> Result<String> {
        let url = Local::new(address.trim())?.endpoint;
        if self.server.trim_end_matches('/') == url {
            return self.selected_server();
        }
        let mut matches = self
            .connections
            .iter()
            .filter_map(|c| c.local.as_ref())
            .filter(|s| s.endpoint == url);
        match (matches.next(), matches.next()) {
            (Some(saved), None) => Ok(saved.reference()),
            (None, _) => Ok(url),
            _ => Err("Choose a saved provider in Model settings for this address.".into()),
        }
    }

    pub fn use_network_model(
        &mut self,
        server: &str,
        models: Vec<String>,
        model: String,
    ) -> Result<()> {
        if !models.contains(&model) || self.network_target(parts(server)?.1)? != server {
            return Err("Connect to the server again.".into());
        }
        // Keep the previous custom server available when moving to a new network host.
        if !server.starts_with('@') && server != self.server && network(server) {
            let local = Local::new(server)?;
            let reference = local.reference();
            self.connections.push(Connection {
                id: id(),
                name: local.endpoint.clone(),
                local: Some(local),
                ..Default::default()
            });
            if let Err(e) = self.select_provider(&reference, models) {
                self.connections.pop();
                return Err(e);
            }
        } else {
            self.select_provider(server, models)?;
        }
        self.model = model;
        Ok(())
    }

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
            return Err("No models found.".into());
        }
        let changed = connection != self.model_connection
            || address.trim_end_matches('/') != self.server.trim_end_matches('/');
        let selected = if !changed && !self.model.is_empty() {
            self.model.clone()
        } else if let Some(first) = models.first() {
            let wanted = if connection.is_empty() && address == self.custom_server().0 {
                self.custom_server().1
            } else {
                self.connections
                    .iter()
                    .find(|c| c.id == connection)
                    .and_then(|c| c.local.as_ref())
                    .map_or("", |s| s.last_model.as_str())
            };
            models
                .iter()
                .find(|n| n.as_str() == wanted || n.strip_suffix(":latest") == Some(wanted))
                .unwrap_or(first)
                .clone()
        } else {
            String::new()
        };
        if changed {
            if let Some(previous) = self
                .connections
                .iter_mut()
                .find(|c| c.id == self.model_connection)
                .and_then(|c| c.local.as_mut())
                .filter(|local| local.endpoint == self.server && !self.model.is_empty())
            {
                previous.last_model.clone_from(&self.model);
            }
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
            .ok_or("Reconnect the selected model server.")?;
        Ok(local.reference())
    }
}
#[test]
fn aliases_are_isolated_and_cannot_redirect_saved_keys() {
    for addr in [
        "https://example.org/v1",
        "http://localhost:0/",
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

#[test]
fn private_servers_preserve_the_protocol_and_reject_unsafe_addresses() {
    for root in [
        "http://10.1.2.3:11434",
        "http://172.16.0.5",
        "http://192.168.42.7:8080",
        "https://[fd00::7]:8443",
        "http://[::1]:11434",
    ] {
        for (path, list, chat) in [
            ("", "/api/tags", "/api/chat"),
            ("/v1", "/v1/models", "/v1/chat/completions"),
        ] {
            let address = format!("{root}{path}");
            let saved = Local::new(&format!("{address}/")).unwrap();
            assert_eq!(saved.endpoint, address);
            for value in [address, saved.reference()] {
                assert_eq!(
                    engine::endpoint(&value, false).unwrap().0,
                    format!("{root}{list}")
                );
                assert_eq!(
                    engine::endpoint(&value, true).unwrap().0,
                    format!("{root}{chat}")
                );
            }
        }
    }
    for invalid in [
        "http://172.15.0.1",
        "http://172.32.0.1",
        "http://192.169.1.1",
        "http://0.0.0.0",
        "http://169.254.169.254",
        "http://[fe80::2]",
        "http://[::ffff:10.1.2.3]",
        "http://[2001:db8::1]",
        "http://example.org/v1",
        "http://10.1.1.1.example.org",
        "http://10.0.0.9:0",
        "http://10.0.0.9:65536",
        "http://10.0.0.9/v1?key=bad",
        "http://10.0.0.9/#a",
        "http://10.0.0.9/api/chat",
        "http://10.0.0.9/x/../v1",
        "http://@10.0.0.9",
        "http://name@10.0.0.9",
        "http://10.0.0.9\\v1",
        "http://10.1",
        "http://0x0a000001",
        "file:///v1",
    ] {
        assert!(engine::endpoint(invalid, true).is_err(), "{invalid}");
        assert!(Local::new(invalid).is_err(), "{invalid}");
    }
    let insecure = Local::new("http://10.2.3.4:11434").unwrap();
    assert!(plain_network(&insecure.reference()));
    assert!(!plain_network("https://10.2.3.4:11434"));
    assert!(!plain_network("http://localhost:11434"));
    assert_eq!(
        engine::list_models(&insecure.reference(), Some("example".into()), false).unwrap_err(),
        KEY_ERROR
    );
}

#[test]
fn named_servers_restore_their_own_model_after_restart() {
    let mut s = Store::default();
    let local = s.server.clone();
    let a = Local::new("http://10.10.0.5:11434").unwrap();
    let b = Local::new("https://192.168.42.8:8443/v1").unwrap();
    for (name, server) in [("first", &a), ("second", &b)] {
        s.put_connection(
            Connection {
                id: name.into(),
                local: Some(server.clone()),
                ..Default::default()
            },
            true,
        );
    }
    let models = || vec!["alpha".into(), "beta".into(), "gamma".into()];
    s.select_provider(&local, models()).unwrap();
    s.model = "gamma".into();
    s.select_provider(&a.reference(), models()).unwrap();
    s.model = "beta".into();
    s.select_provider(&b.reference(), models()).unwrap();
    s.model = "gamma".into();
    let mut s: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
    s.select_provider(&a.reference(), models()).unwrap();
    assert_eq!(s.model, "beta");
    assert_eq!(s.selected_server().unwrap(), a.reference());
    s.select_provider(&b.reference(), models()).unwrap();
    assert_eq!(s.model, "gamma");
    s.select_provider(&local, models()).unwrap();
    assert_eq!(s.model, "gamma");
    assert_eq!(s.selected_server().unwrap(), local);
}
