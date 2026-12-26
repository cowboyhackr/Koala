//! Native file selection and private transcripts. No model, connector or
//! research graph operation is permitted during a manual lookup.
use super::*;
use panels::{Layer, Operation::TreeFile, bar, op};
use std::path::Path;
use widgets::*;
const OTHER: &str = "Other";
const SITES: &[(&str, &str)] = &[
    ("Find a Grave", "https://www.findagrave.com/memorial/search"),
    ("WikiTree", "https://www.wikitree.com/"),
    ("FamilySearch", "https://www.familysearch.org/search/"),
    (
        "VA Nationwide Gravesite Locator",
        "https://cem.va.gov/nationwide-gravesite-locator/",
    ),
    ("Veterans Legacy Memorial", "https://www.vlm.cem.va.gov/"),
    ("1950 Census name index", "https://1950census.archives.gov/"),
];
// Local, user-selected lookup shortcuts. Never serialize these into model input.
pub type Sites = std::collections::BTreeMap<String, String>;
pub fn local_sites(dir: &Path) -> Sites {
    let file = dir.join("lookup-sites.json");
    if !file
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= 65536)
    {
        return Sites::new();
    }
    let mut sites: Sites = std::fs::read(file)
        .ok()
        .and_then(|data| serde_json::from_slice(&data).ok())
        .unwrap_or_default();
    sites.retain(|name, url| {
        !name.trim().is_empty()
            && name.trim() == name
            && name.len() <= 80
            && !name.chars().any(char::is_control)
            && !name.eq_ignore_ascii_case(OTHER)
            && !SITES.iter().any(|(n, _)| n.eq_ignore_ascii_case(name))
            && !lookup_only(name)
            && !url.chars().any(char::is_control)
            && !url.is_empty()
            && allowed_record(name, url).is_ok()
    });
    sites
}

pub fn lookup_only(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "familysearch" | "wikitree"
    )
}
pub fn allowed_record(provider: &str, url: &str) -> Result<()> {
    if lookup_only(provider) {
        return Err("This source is for manual lookup only.".into());
    }
    if url.is_empty() {
        return Ok(());
    }
    let u = services::public_url(url)?;
    let host = u.host_str().unwrap_or_default().trim_end_matches('.');
    if url.len() > 2048
        || ["familysearch.org", "wikitree.com"]
            .iter()
            .any(|k| host == *k || host.ends_with(&format!(".{k}")))
    {
        return Err("Use a public record URL from a source that allows transcription.".into());
    }
    Ok(())
}
fn site(name: &str) -> Result<&'static str> {
    SITES
        .iter()
        .find(|s| s.0 == name)
        .map(|v| v.1)
        .ok_or_else(|| "Choose a lookup site.".into())
}

pub fn read_file(file: &Path, page: u64) -> Result<String> {
    use std::io::Read;
    const LIMIT: u64 = 24_000_000;
    let ext = file
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !(1..=10000).contains(&page)
        || !matches!(
            ext.as_str(),
            "txt" | "jpg" | "jpeg" | "png" | "pdf" | "tif" | "tiff"
        )
    {
        return Err("Choose a supported document and a page from 1 to 10,000.".into());
    }
    if !file
        .symlink_metadata()
        .is_ok_and(|m| m.is_file() && m.len() <= LIMIT)
    {
        return Err("Select one regular file up to 24 MB.".into());
    }
    let mut bytes = vec![];
    std::fs::File::open(file)
        .and_then(|f| f.take(LIMIT + 1).read_to_end(&mut bytes))
        .map_err(|_| "Cannot read the selected file.")?;
    if bytes.len() as u64 > LIMIT {
        return Err("Choose a file up to 24 MB.".into());
    }
    let text = if ext == "txt" {
        if page != 1 {
            return Err("Choose page 1 for text.".into());
        }
        String::from_utf8(bytes).map_err(|_| "Select UTF-8 text.")?
    } else {
        reader::manual_page(bytes, page)?
    };
    let text = text.trim_start_matches('\u{feff}').trim();
    if text.is_empty() || text.contains('\0') || text.chars().count() > 120000 {
        return Err("Use 1 to 120,000 characters of authorized text.".into());
    }
    Ok(text.to_string())
}

impl Desktop {
    fn lookup_url(&self, name: &str) -> Result<&str> {
        if let Some(url) = self.profile.as_ref().and_then(|p| p.lookup_sites.get(name)) {
            return Ok(url);
        }
        site(name)
    }
    pub fn records_view(&self, cx: &mut Context<Self>) -> Div {
        let provider = self.get("ext_lookup");
        let sites = SITES
            .iter()
            .map(|(name, _)| (name.to_string(), name.to_string()))
            .chain(
                self.profile
                    .iter()
                    .flat_map(|p| p.lookup_sites.keys())
                    .map(|name| (name.clone(), name.clone())),
            )
            .chain(std::iter::once((OTHER.to_string(), OTHER.to_string())))
            .collect();
        let button = |label: &str, cmd: &str, cx: &mut Context<Self>| {
            self.button(label, op(TreeFile(cmd.into())), cx)
                .h(px(44.))
                .px(px(16.))
                .text_size(px(13.))
                .font_weight(FontWeight::SEMIBOLD)
        };
        let mut row = bar().gap(px(12.)).child(
            col()
                .w(px(218.))
                .max_w_full()
                .gap(px(9.6))
                .mb(px(8.))
                .flex_none()
                .child(
                    bold("Manual lookup")
                        .text_size(px(13.))
                        .line_height(px(16.)),
                )
                .child(self.combo("ext_lookup", "", provider, sites, cx)),
        );
        if provider != OTHER {
            row = row.child(button("Open source", "lookup", cx));
        }
        let mut body = col().gap(px(16.)).flex_none().child(row);
        if lookup_only(provider) {
            return body;
        }
        if provider == OTHER {
            body = body.child(self.family_field("ext_provider", "Provider", 44., cx));
        }
        body.child(self.family_field("ext_record_title", "Record title", 44., cx))
            .child(self.family_field("ext_record_url", "Source URL", 44., cx))
            .child(
                bar()
                    .gap(px(12.))
                    .child(
                        self.family_field("ext_record_page", "Page", 44., cx)
                            .w(px(117.)),
                    )
                    .child(button("Read PDF, image or text", "read", cx).w(px(183.))),
            )
            .when(!self.get("ext_read_token").is_empty(), |d| {
                d.child(self.label("Reading document…"))
            })
            .child(self.family_field("ext_record_text", "Authorized transcription", 116., cx))
            .child(self.family_check(
                "ext_record_share",
                "Share a private excerpt with the agent",
                cx,
            ))
            .child(bar().child(button("Save private record", "add", cx)))
    }
    pub fn choose_site(&mut self, provider: &str) -> Result<()> {
        if provider != OTHER {
            self.lookup_url(provider)?;
        }
        // Do not silently associate an existing transcript with a different site.
        if [
            "ext_provider",
            "ext_record_title",
            "ext_record_url",
            "ext_record_text",
        ]
        .iter()
        .any(|k| !self.get(k).is_empty())
        {
            return Err("Save or clear the record before changing the provider.".into());
        }
        self.put("ext_lookup", provider);
        self.put("ext_record_page", "1");
        self.put("ext_read_token", "");
        self.put("ext_record_share", "false");
        Ok(())
    }
    pub fn open_record_site(&self, cx: &mut Context<Self>) -> Result<()> {
        let url = self.lookup_url(self.get("ext_lookup"))?;
        cx.open_url(url);
        Ok(())
    }
    pub fn read_record(&mut self, cx: &mut Context<Self>) -> Result<()> {
        if lookup_only(self.get("ext_lookup")) {
            return Err("Manual lookup only.".into());
        }
        if !self.get("ext_record_text").trim().is_empty() {
            return Err("Clear the transcription before reading a new file.".into());
        }
        let page = self
            .get("ext_record_page")
            .parse::<u64>()
            .ok()
            .filter(|p| (1..=10000).contains(p))
            .ok_or("Use a page from 1 to 10,000.")?;
        let token = id();
        self.put("ext_read_token", token.clone());
        let owner = self.panel.key.clone();
        let paths = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some("Read document".into()),
        });
        let executor = cx.background_executor().clone();
        cx.spawn(async move |this, cx| {
            let outcome = match paths.await {
                Ok(Ok(Some(paths))) if paths.len() == 1 => Some(
                    executor
                        .spawn(async move { read_file(&paths[0], page) })
                        .await,
                ),
                Ok(Err(_)) => Some(Err("Could not open the document picker.".into())),
                _ => None,
            };
            let _ = this.update(cx, |app, cx| {
                app.finish_record(&owner, &token, page, outcome);
                cx.notify();
            });
        })
        .detach();
        Ok(())
    }
    fn finish_record(
        &mut self,
        owner: &str,
        token: &str,
        page: u64,
        outcome: Option<Result<String>>,
    ) {
        if self.panel.overlay != Some(Layer::Tree)
            || self.panel.key != owner
            || self.get("ext_read_token") != token
        {
            return;
        }
        self.put("ext_read_token", "");
        if self.get("ext_record_page").parse() != Ok(page)
            || !self.get("ext_record_text").is_empty()
            || self.get("ext_tab") != "Sources"
            || self.agent_busy(owner)
        {
            return;
        }
        match outcome {
            Some(Ok(text)) => {
                self.put("ext_record_text", text);
                self.put("ext_record_share", "false");
            }
            Some(Err(e)) => self.error = e,
            None => {}
        }
    }
}
#[cfg(test)]
mod tests {
    use super::local_sites;
    use super::{SITES, allowed_record, read_file, site};
    use std::fs;
    #[test]
    fn shortcuts_are_optional_and_cannot_override_restricted_providers() {
        let root = tempfile::tempdir().unwrap();
        assert!(local_sites(root.path()).is_empty());
        std::fs::write(root.path().join("lookup-sites.json"),
        r#"{"Archive":"https://example.org/","Other":"https://example.org/","WikiTree":"https://example.org/","Unsafe":"file:///test","Credentials":"https://user:pass@example.org","Alias":"https://www.wikitree.com"}"#).unwrap();
        let sites = local_sites(root.path());
        assert_eq!(sites.len(), 1);
        assert_eq!(sites["Archive"], "https://example.org/");
    }

    #[test]
    fn manual_site_actions_never_use_the_record_as_a_destination() {
        for (name, expected) in SITES {
            assert_eq!(site(name).unwrap(), *expected);
            crate::services::public_url(expected).unwrap();
        }
        assert!(site("https://example.org/").is_err());
        for (src, url) in [
            ("WikiTree", ""),
            ("FAMILYSEARCH", "https://example.org"),
            ("Other", "https://accounts.familysearch.org./"),
            ("Other", "https://www.wikitree.com/"),
            ("Other", "file:///test"),
        ] {
            assert!(allowed_record(src, url).is_err());
        }
        assert!(allowed_record("Other", "https://example.org/archive/24").is_ok());
    }
    #[test]
    fn local_text_record_is_bounded_and_uses_one_page() {
        let root = std::env::temp_dir().join(crate::store::id());
        fs::create_dir(&root).unwrap();
        let file = root.join("note.TXT");
        fs::write(&file, "\u{feff}Résumé").unwrap();
        assert_eq!(read_file(&file, 1).unwrap(), "Résumé");
        assert!(read_file(&file, 2).is_err());
        fs::write(&file, [0xff]).unwrap();
        assert!(read_file(&file, 1).is_err());
        fs::write(&file, "n".repeat(120001)).unwrap();
        assert!(read_file(&file, 1).is_err());
        fs::remove_dir_all(&root).unwrap();
    }
    #[cfg(feature = "snapshots")]
    #[gpui::test]
    fn manual_read_cannot_overwrite_newer_input_or_another_agent(cx: &mut gpui::TestAppContext) {
        use crate::{Desktop, panels::Layer, store::Agent};
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update_in(cx, |a, _, cx| {
            a.data.agents.push(
                Agent {
                    id: "a".into(),
                    kind: "Research".into(),
                    ..Default::default()
                }
                .into(),
            );
            let graph = crate::family::fixture();
            let original = serde_json::to_value(&graph).unwrap();
            a.data.ext.families.insert("a".into(), graph);
            a.panel.key = "a".into();
            a.panel.overlay = Some(Layer::Tree);
            a.load_tree("a");
            a.put("ext_tab", "Sources");
            let done = Some(Ok("Transcription of a private page.".to_owned()));
            a.put("ext_read_token", "current");
            a.finish_record("b", "current", 1, done.clone());
            a.finish_record("a", "old", 1, done.clone());
            assert!(a.get("ext_record_text").is_empty());
            a.put("ext_record_text", "My edits");
            a.finish_record("a", "current", 1, done.clone());
            assert_eq!(a.get("ext_record_text"), "My edits");
            assert!(a.choose_site("WikiTree").is_err());
            a.put("ext_record_text", "");
            a.put("ext_read_token", "new");
            a.put("ext_record_share", "true");
            a.finish_record("a", "new", 1, done);
            assert!(!a.yes("ext_record_share"));
            a.put("ext_record_title", "Index");
            a.tree_file("add", cx).unwrap();
            let hints = |app: &Desktop| app.data.ext.imports["a"].hints(&Default::default());
            assert!(hints(a).is_none());
            let key = a.data.ext.imports["a"].record_key().unwrap();
            let mut data = serde_json::to_value(&a.data.ext.imports["a"]).unwrap();
            data["people"] = serde_json::json!({"p":{"name":"Sample","birth":"1902","death":""}});
            data["shared"] = serde_json::json!(true);
            a.data
                .ext
                .imports
                .insert("a".into(), serde_json::from_value(data).unwrap());
            a.tree_file("import", cx).unwrap();
            assert!(a.yes("ext_replace_gedcom"));
            assert!(a.tree_file("remove_tree", cx).is_err());
            a.put("ext_remove_gedcom", "true");
            a.tree_file("remove_tree", cx).unwrap();
            let remaining = serde_json::to_value(&a.data.ext.imports["a"]).unwrap();
            assert_eq!(remaining["shared"], false);
            assert!(remaining["people"].as_object().unwrap().is_empty());
            assert_eq!(a.data.ext.imports["a"].record_key(), Some(key.clone()));
            a.share_lead(&key).unwrap();
            assert!(hints(a).unwrap().contains("private page"));
            let action = format!("remove/{key}");
            assert!(a.tree_file(&action, cx).is_err());
            a.put("ext_delete_note", key);
            a.tree_file(&action, cx).unwrap();
            assert!(hints(a).is_none());
            assert!(a.data.ext.imports["a"].record_key().is_none());
            assert_eq!(
                serde_json::to_value(&a.data.ext.families["a"]).unwrap(),
                original
            );
        });
    }
}
