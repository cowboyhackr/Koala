//! Private manual navigation. Browser addresses are not model input or workspace exports.
use super::{Chat, Page, Profile, REFLECTION, Result, Store, atomic_write, services};
use crate::vault::Vault;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Eq, Hash)]
pub enum Owner {
    Chat { id: String, project: String },
    Agent(String),
}
impl Owner {
    fn from_chat(c: &Chat) -> Option<Self> {
        if c.id.is_empty() || c.project == REFLECTION || c.archived {
            return None;
        }
        Some(if c.agent.is_empty() {
            Self::Chat {
                id: c.id.clone(),
                project: c.project.clone(),
            }
        } else {
            Self::Agent(c.agent.clone())
        })
    }
    pub fn current(data: &Store) -> Option<Self> {
        if let Some(id) = data.overview_agent() {
            return Some(Self::Agent(id.into()));
        }
        Self::from_chat(data.chat()?)
    }
}
impl Page {
    // A stable local origin, independent of titles, filesystem paths, content
    // and credentials. Only the selected view can resolve this address.
    pub fn preview_address(&self) -> String {
        use sha2::{Digest, Sha256};
        let mut digest = Sha256::new();
        digest.update(b"koala-preview-v1");
        for value in [&self.owner, &self.id] {
            digest.update((value.len() as u64).to_be_bytes());
            digest.update(value.as_bytes());
        }
        let hex: String = digest.finalize()[..20]
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("koala-preview://{hex}/index.html")
    }
}

#[test]
fn preview_origin_is_scoped_and_independent_of_renames_and_edits() {
    let mut page = Page {
        id: "one".into(),
        owner: "private/path".into(),
        ..Default::default()
    };
    let url = page.preview_address();
    assert!(
        url.starts_with("koala-preview://")
            && url.ends_with("/index.html")
            && !url.contains("private")
    );
    page.title = "New name".into();
    page.html = "Updated".into();
    assert_eq!(url, page.preview_address());
    page.owner = "private".into();
    page.id = "/pathone".into();
    assert_ne!(url, page.preview_address());
    page.id = "one".into();
    assert_ne!(url, page.preview_address());
    page.owner = "private/path".into();
    page.id = "two".into();
    assert_ne!(url, page.preview_address());
}

// An in-session selection is never a navigation or file grant.
#[derive(Clone, Copy)]
pub enum Selection {
    Preview,
    Manual,
    Reader { index: usize, count: usize },
}
const FILE: &str = "browser-pages.json";
const PURPOSE: &[u8] = b"com.backbone.gpui/browser-pages/v1";
const MAX: usize = 16 * 1024 * 1024;
#[derive(Default)]
pub struct Locations {
    urls: HashMap<Owner, String>,
    pub error: Option<&'static str>,
}
fn transient(s: &str) -> bool {
    s.split(|c: char| !c.is_ascii_alphanumeric()).any(|part| {
        matches!(
            part.to_ascii_lowercase().as_str(),
            "auth"
                | "signin"
                | "login"
                | "logout"
                | "password"
                | "oauth"
                | "oauth2"
                | "callback"
                | "reset"
                | "token"
                | "verify"
                | "session"
                | "sso"
                | "authorize"
                | "signout"
                | "passcode"
                | "invite"
                | "magiclink"
        )
    })
}
fn safe_location(address: &str, private: bool) -> Option<String> {
    let url = services::public_url(address).ok()?;
    let host = url.domain()?.trim_end_matches('.');
    if address.len() > 8192
        || !host.contains('.')
        || host.ends_with(".local")
        || host.ends_with(".localhost")
        || transient(host)
        || transient(url.path())
        || url.path().split('/').any(|s| {
            s.contains('%')
                && url::form_urlencoded::parse(s.as_bytes()).any(|(name, value)| {
                    [name, value]
                        .iter()
                        .any(|s| s.contains('%') || transient(s))
                })
        })
    {
        return None;
    }
    if url.query().is_some() || url.fragment().is_some() {
        // Preserve ordinary search and navigation state only in the protected
        // address store. Never strip a parameter and visit a different URL.
        if !private
            || url.query_pairs().any(|(key, value)| {
                !matches!(
                    key.to_ascii_lowercase().as_str(),
                    "q" | "query"
                        | "search"
                        | "page"
                        | "p"
                        | "start"
                        | "offset"
                        | "lang"
                        | "sort"
                        | "order"
                        | "limit"
                        | "year"
                        | "view"
                        | "section"
                        | "s"
                ) || value.len() > 512
                    || value
                        .chars()
                        .any(|c| c.is_control() || "%&=@?#:/".contains(c))
            })
            || url.fragment().is_some_and(|part| {
                part.len() > 128
                    || transient(part)
                    || !part
                        .chars()
                        .all(|c| c.is_ascii_alphanumeric() || "-_.".contains(c))
            })
        {
            return None;
        }
    }
    Some(url.into())
}
fn save(profile: &Profile, bytes: Vec<u8>) -> Result<()> {
    if bytes.len() > MAX {
        return Err(SAVE_ERROR.into());
    }
    let payload = if profile.vault.protected() {
        let sealed = profile.vault.encode(PURPOSE, bytes.clone())?;
        if profile.vault.decode(PURPOSE, sealed.clone())? != bytes {
            return Err(SAVE_ERROR.into());
        }
        sealed
    } else {
        bytes
    };
    atomic_write(&profile.dir.join(FILE), &payload)
}
const LOAD_ERROR: &str = "Could not read saved browser pages.";
const SAVE_ERROR: &str = "Could not save browser pages.";
impl Locations {
    fn read(profile: &Profile) -> Result<HashMap<Owner, String>> {
        let file = profile.dir.join(FILE);
        match std::fs::symlink_metadata(&file) {
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(HashMap::new()),
            Ok(m) if m.is_file() && m.len() <= (MAX + 128) as u64 => (),
            _ => return Err(LOAD_ERROR.into()),
        }
        let bytes = std::fs::read(file).map_err(|_| LOAD_ERROR)?;
        let sealed = Vault::sealed(&bytes);
        let bytes = if sealed {
            profile.vault.decode(PURPOSE, bytes)?
        } else {
            bytes
        };
        if bytes.len() > MAX {
            return Err(LOAD_ERROR.into());
        }
        let entries: Vec<(Owner, String)> =
            serde_json::from_slice(&bytes).map_err(|_| LOAD_ERROR)?;
        let mut urls = HashMap::new();
        let count = entries.len();
        for (owner, url) in entries {
            if let Some(clean) = safe_location(&url, sealed) {
                urls.insert(owner, clean);
            }
        }
        if !sealed && profile.vault.protected() && urls.len() == count {
            // Only convert a complete, valid legacy list. A legacy file
            // cannot introduce a previously untrusted query or fragment.
            save(profile, bytes)?;
        }
        Ok(urls)
    }
    pub fn open(profile: &Profile, data: &Store) -> Self {
        match Self::read(profile) {
            Ok(urls) => {
                let mut s = Self { urls, error: None };
                s.prune(profile, data);
                s
            }
            Err(_) => Self {
                error: Some(LOAD_ERROR),
                ..Default::default()
            },
        }
    }
    fn flush(&mut self, profile: &Profile) {
        if self.error == Some(LOAD_ERROR) {
            return;
        }
        self.error = match serde_json::to_vec(&self.urls.iter().collect::<Vec<_>>()) {
            Ok(bytes) => save(profile, bytes).err().map(|_| SAVE_ERROR),
            _ => Some(SAVE_ERROR),
        };
    }
    pub fn prune(&mut self, profile: &Profile, data: &Store) {
        if self.urls.is_empty() && self.error != Some(SAVE_ERROR) {
            return;
        }
        let before = self.urls.len();
        let owners: std::collections::HashSet<_> = data
            .chats
            .iter()
            .filter_map(Owner::from_chat)
            .chain(data.agents.iter().map(|a| Owner::Agent(a.id.clone())))
            .collect();
        self.urls.retain(|owner, _| owners.contains(owner));
        if before != self.urls.len() || self.error == Some(SAVE_ERROR) {
            self.flush(profile);
        }
    }
    pub fn get(&self, data: &Store) -> Option<&str> {
        self.urls.get(&Owner::current(data)?).map(String::as_str)
    }
    pub fn remember(&mut self, profile: &Profile, data: &Store, address: Option<&str>) {
        let Some(owner) = Owner::current(data) else {
            return;
        };
        let value = address.and_then(|u| safe_location(u, profile.vault.protected()));
        if self.urls.get(&owner) == value.as_ref() {
            return;
        }
        if let Some(value) = value {
            self.urls.insert(owner, value);
        } else {
            self.urls.remove(&owner);
        }
        self.flush(profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const URL: &str = "https://example.org/reference";
    #[test]
    fn persisted_pages_are_private_and_never_cross_owners() {
        let tmp = tempfile::tempdir().unwrap();
        let (profile, mut data) = Profile::open(tmp.path().into()).unwrap();
        data.new_chat("first".into(), String::new());
        let mut locations = Locations::open(&profile, &data);
        locations.remember(&profile, &data, Some(URL));
        profile.save(&data).unwrap();
        assert!(!serde_json::to_string(&data).unwrap().contains(URL));
        drop(profile);
        let (profile, mut data) = Profile::open(tmp.path().into()).unwrap();
        let mut locations = Locations::open(&profile, &data);
        assert_eq!(locations.get(&data), Some(URL));
        data.new_chat("first".into(), String::new());
        assert_eq!(locations.get(&data), None);
        data.current = data.chats[1].id.clone();
        data.chats[1].move_to("second");
        locations.prune(&profile, &data);
        data.chats[1].move_to("first");
        assert!(Locations::open(&profile, &data).get(&data).is_none());
        data.new_chat(String::new(), "job".into());
        locations.remember(&profile, &data, Some(URL));
        data.new_chat(String::new(), "other".into());
        assert_eq!(locations.get(&data), None);
        data.new_chat(String::new(), "job".into());
        assert_eq!(locations.get(&data), Some(URL));
        locations.remember(&profile, &data, None);
        assert_eq!(Locations::open(&profile, &data).get(&data), None);
    }
    #[test]
    fn ignore_transient_addresses_and_preserve_unreadable_history() {
        for address in [
            "https://localhost/",
            "https://internal.local/a",
            "https://user@example.org/",
            "http://example.org",
            "https://example.org/?q=test",
            "https://example.org/#page",
            "https://example.org/auth/check",
            "https://[::1]",
            "file:///tmp/test",
        ] {
            assert_eq!(safe_location(address, false), None);
        }
        let tmp = tempfile::tempdir().unwrap();
        let (profile, mut data) = Profile::open(tmp.path().into()).unwrap();
        data.new_chat(String::new(), String::new());
        let path = tmp.path().join(FILE);
        std::fs::write(&path, b"[").unwrap();
        let mut locations = Locations::open(&profile, &data);
        locations.remember(&profile, &data, Some(URL));
        assert_eq!(locations.error, Some(LOAD_ERROR));
        assert_eq!(std::fs::read(path).unwrap(), b"[");
    }
}

#[cfg(test)]
mod protected_tests {
    use super::*;
    use std::fs;
    const QUERY: &str = "https://example.org/archive?q=Lake+Town&page=4#chapter-5";
    #[test]
    fn full_search_location_survives_a_private_restart_and_never_enters_the_workspace() {
        let tmp = tempfile::tempdir().unwrap();
        let open =
            || Profile::open_with(tmp.path().into(), |_| Vault::from_key(&[11; 32])).unwrap();
        let (profile, mut data) = open();
        data.new_chat(String::new(), String::new());
        let current = data.current.clone();
        let file = profile.dir.join(FILE);
        let initial = serde_json::to_vec(&vec![(
            Owner::current(&data).unwrap(),
            "https://example.org/archive",
        )])
        .unwrap();
        fs::write(&file, &initial).unwrap();
        let mut saved = Locations::open(&profile, &data);
        assert_eq!(saved.get(&data), Some("https://example.org/archive"));
        assert_eq!(
            profile
                .vault
                .decode(PURPOSE, fs::read(&file).unwrap())
                .unwrap(),
            initial
        );
        saved.remember(&profile, &data, Some(QUERY));
        profile.save(&data).unwrap();
        let bytes = fs::read(&file).unwrap();
        assert!(Vault::sealed(&bytes));
        assert!(!String::from_utf8_lossy(&bytes).contains("Lake"));
        assert!(!serde_json::to_string(&data).unwrap().contains("Lake"));
        assert!(
            !data
                .request(data.chat().unwrap())
                .unwrap()
                .to_string()
                .contains("Lake")
        );
        drop(profile);
        let (profile, mut data) = open();
        let mut saved = Locations::open(&profile, &data);
        assert_eq!(saved.get(&data), Some(QUERY));
        data.new_chat(String::new(), String::new());
        assert_eq!(saved.get(&data), None);
        data.current = current;
        saved.remember(&profile, &data, None);
        assert_eq!(Locations::open(&profile, &data).get(&data), None);
        let mut damaged = bytes;
        *damaged.last_mut().unwrap() ^= 1;
        fs::write(&file, &damaged).unwrap();
        let mut saved = Locations::open(&profile, &data);
        assert_eq!(saved.error, Some(LOAD_ERROR));
        saved.remember(&profile, &data, Some(QUERY));
        assert_eq!(fs::read(&file).unwrap(), damaged);
    }
    #[test]
    fn only_ordinary_navigation_is_eligible() {
        assert!(safe_location(QUERY, false).is_none());
        assert_eq!(safe_location(QUERY, true).as_deref(), Some(QUERY));
        for suffix in [
            "?token=x",
            "?q=x&code=123",
            "?q=foo%26token%3D123",
            "#access_token=abc",
            "/signIn?q=hi",
            "/%6Cogin",
            "/oauth2/callback",
            "?next=https://example.org",
            "?q=%00",
            "?X-Api-Key=x",
        ] {
            assert_eq!(
                safe_location(&format!("https://example.org{suffix}"), true),
                None,
                "{suffix}"
            );
        }
        assert!(safe_location("https://user@example.org/?page=4", true).is_none());
    }
}
