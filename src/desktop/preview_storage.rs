//! Private Workspace data is separate from Page. Exporting a document,
//! delivering it to a model, or sharing a page never includes this map.
use crate::store::Page;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Areas(BTreeMap<String, Area>);

#[derive(Clone, Serialize, Deserialize)]
struct Area {
    revision: String,
    entries: Vec<(String, String)>,
}

impl Areas {
    pub fn empty(&self) -> bool {
        self.0.is_empty()
    }
    pub fn remove(&mut self, id: &str) {
        self.0.remove(id);
    }
    fn check(raw: &str) -> Option<Vec<(String, String)>> {
        if raw.len() > 4 * 1024 * 1024 || raw.encode_utf16().count() + 19 > 1048576 {
            return None;
        }
        let items = serde_json::from_str::<Vec<(String, String)>>(raw).ok()?;
        let mut keys = std::collections::HashSet::new();
        if items.iter().any(|(k, _)| !keys.insert(k)) {
            return None;
        }
        Some(items)
    }
    pub fn revision(page: &Page) -> String {
        let mut hash = blake3::Hasher::new();
        for bytes in [
            page.owner.as_bytes(),
            page.id.as_bytes(),
            page.html.as_bytes(),
            page.assets.as_bytes(),
            &[page.private_tree as u8],
        ] {
            hash.update(&(bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
        hash.finalize().to_hex().to_string()
    }
    pub fn seed(&self, page: &Page, revision: &str) -> String {
        if let Some(area) = self.0.get(&page.id).filter(|a| a.revision == revision)
            && !page.owner.is_empty()
            && !page.id.is_empty()
            && revision == Self::revision(page)
            && let Ok(raw) = serde_json::to_string(&area.entries)
            && Self::check(&raw).is_some()
        {
            return raw;
        }
        "[]".into()
    }
    pub fn save(&mut self, page: &Page, revision: &str, raw: &str) -> bool {
        if page.id.is_empty() || page.owner.is_empty() || revision != Self::revision(page) {
            return false;
        }
        let Some(entries) = Self::check(raw) else {
            return false;
        };
        if entries.is_empty() {
            return self.0.remove(&page.id).is_some();
        }
        if self
            .0
            .get(&page.id)
            .is_some_and(|a| a.revision == revision && a.entries == entries)
        {
            return false;
        }
        self.0.insert(
            page.id.clone(),
            Area {
                revision: revision.to_owned(),
                entries,
            },
        );
        true
    }
}

#[test]
fn storage_survives_workspace_reopen_but_never_follows_another_owner_or_revision() {
    use crate::store::{Profile, id};
    let root = std::env::temp_dir().join(id());
    let (profile, mut data) = Profile::open(root.clone()).unwrap();
    let page = Page {
        id: id(),
        owner: "owner".into(),
        html: "<main></main>".into(),
        ..Default::default()
    };
    data.pages.push(page.clone());
    let key = Areas::revision(&page);
    let sample = r#"[["notes","private preview ✓"],["__proto__","normal key"]]"#;
    let areas = &mut data.ext.preview_values;
    assert!(areas.save(&page, &key, sample));
    for invalid in [
        "{}",
        r#"[["a",1]]"#,
        r#"[["x","1"],["x","2"]]"#,
        &"a".repeat(1048577),
    ] {
        assert!(!areas.save(&page, &key, invalid));
    }
    assert!(
        !serde_json::to_string(&data.pages)
            .unwrap()
            .contains("private preview")
    );
    profile.save(&data).unwrap();
    let mut restored = profile.load().unwrap();
    let areas = &mut restored.ext.preview_values;
    assert_eq!(areas.seed(&page, &key), sample);
    for other in [
        Page {
            id: id(),
            ..page.clone()
        },
        Page {
            owner: "other".into(),
            ..page.clone()
        },
        Page {
            html: "<div></div>".into(),
            ..page.clone()
        },
        Page {
            assets: "changed".into(),
            ..page.clone()
        },
    ] {
        assert_eq!(areas.seed(&other, &Areas::revision(&other)), "[]");
        assert_eq!(areas.seed(&other, &key), "[]");
        assert!(!areas.save(&other, &key, "[]"));
    }
    assert_eq!(areas.seed(&page, &key), sample);
    assert!(areas.save(&page, &key, "[]"));
    assert!(areas.empty());
    drop(profile);
    std::fs::remove_dir_all(root).unwrap();
}
