use crate::{
    capabilities::{CATALOG, Definition},
    store::*,
};
use serde::{Deserialize, Serialize};
use std::{
    cell::Cell,
    time::{Duration, Instant},
};

// Each sync worker executes a single action at a time. Share the remaining
// budget with nested HTTPS reads without changing other workers' limits.
thread_local! {
    static END: Cell<Option<Instant>> = const { Cell::new(None) };
}
pub struct Limit(Option<Instant>, std::marker::PhantomData<std::rc::Rc<()>>);
impl Drop for Limit {
    fn drop(&mut self) {
        END.set(self.0);
    }
}
impl Limit {
    pub fn start(seconds: u64) -> Self {
        let previous = END.get();
        let end = (seconds > 0).then(|| Instant::now() + Duration::from_secs(seconds));
        END.set(previous.into_iter().chain(end).min());
        Self(previous, Default::default())
    }
}
pub fn remaining(cap: Duration) -> Result<Duration> {
    let value = END.get().map_or(cap, |end| {
        cap.min(end.saturating_duration_since(Instant::now()))
    });
    if value < Duration::from_millis(1) {
        Err("Tool timed out.".into())
    } else {
        Ok(value)
    }
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Identity {
    pub name: String,
    pub summary: String,
    pub description: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub seconds: Option<u64>,
}
impl Identity {
    pub fn read(name: &str, summary: &str, description: &str, previous: &str) -> Result<Self> {
        let name = name.trim();
        let description = description.trim();
        if name.is_empty() || name.chars().count() > 80 || name.chars().any(char::is_control) {
            return Err("Enter a tool name up to 80 characters.".into());
        }
        if description.is_empty() || description.chars().count() > 2000 {
            return Err("Describe when to use the tool in up to 2,000 characters.".into());
        }
        let words: Vec<_> = summary.split_whitespace().collect();
        if !summary.is_empty()
            && summary != previous
            && (summary.chars().count() > 160
                || words.len() != 7
                || words.iter().any(|s| !s.chars().any(char::is_alphanumeric)))
        {
            return Err("Enter exactly seven words, up to 160 characters.".into());
        }
        Ok(Self {
            name: name.to_owned(),
            summary: words.join(" "),
            description: description.to_owned(),
            seconds: None,
        })
    }
}
pub fn default_seconds(id: &str) -> u64 {
    match id {
        "fab_lab" | "code" | "save_page" | "read_sources" | "hyper_web_crawler" => 180,
        "research_browser" | "site_publishing" => 60,
        "email_processor" => 300,
        "computer" => 90,
        "document" => 120,
        "census_reader" => 150,
        "project_checks" | "repository_release" => 300,
        _ => 30,
    }
}

pub fn parse_seconds(input: &str) -> Result<u64> {
    input
        .trim()
        .parse::<u64>()
        .ok()
        .filter(|n| (1..=300).contains(n))
        .ok_or("Enter a timeout from 1 to 300 seconds.".into())
}

impl crate::capabilities::Grants {
    pub fn seconds(&self, id: &str) -> u64 {
        match id {
            "save_page" => self
                .page_timeout
                .unwrap_or_else(|| default_seconds(id))
                .min(1800),
            "search" => self.google.seconds.clamp(1, 300),
            _ => self
                .tool_limits
                .get(id)
                .copied()
                .unwrap_or_else(|| default_seconds(id))
                .clamp(1, 300),
        }
    }
}

fn default_summary(id: &str) -> &'static str {
    match id {
        "search" => "Search Google for relevant webpages and links.",
        "project_files" => "Read and edit files in connected projects.",
        "project_checks" => "Run saved checks for a connected project.",
        "repository_release" => "Validate local release drafts before committing reports.",
        "list_files" => "List folders and files in connected projects.",
        "read_file" => "Read text files from selected project folders.",
        "run_progress" => "Track required work with saved execution evidence.",
        "site_publishing" => "Publish selected public posts through Cloudflare Pages.",
        "local_preview" => "Preview generated local websites inside your Workspace.",
        "browser_checks" => "Test editing, uploads, drawing, persistence, and backups.",
        "computer" => "Control Mac apps with approval per action.",
        "document" => "Read text from images and PDF pages.",
        "census_reader" => "Read 1950 census districts and household images.",
        "read_sources" => "Read public sources and compare their records.",
        "research_browser" => "Search interactive websites and review restricted pages.",
        "research_plan" => "Track people, relationships, questions and cited findings.",
        "search_engine" => "Search websites using your chosen search engine.",
        "email_processor" => "Summarize emails or extract details from messages.",
        "webcrawler" => "Read linked pages from one public website.",
        "hyper_web_crawler" => "Crawl sources and preserve searchable research evidence.",
        "open_page" => "Open a webpage in the Workspace panel.",
        "fab_lab" => "Create reusable Python tools from written instructions.",
        "code" => "Build executable programs and provide run instructions.",
        "save_page" => "Build standalone websites from written page requirements.",
        "read_mail" => "Read one message from an authorized mailbox.",
        "search_mail" => "Find matching messages in an authorized mailbox.",
        "family" => "Save people and relationships with quoted evidence.",
        "save_finding" => "Save findings with a verified source quotation.",
        "youtube" => "Read public channel uploads and video metadata.",
        "research" => "Search the current collection of saved sources.",
        "context_record" => "Propose changes to an authorized context record.",
        "calculate" => "Calculate the value of a numeric expression.",
        _ => "Run the configured command on this computer.",
    }
}
// YAML and copied IDs use the desktop catalog. Model calls and stored grants
// retain their native operation keys. Never redirect an existing custom key.
const BUILTIN_IDS: &[(&str, &str)] = &[
    ("search", "builtin-search-google"),
    ("run_progress", "builtin-run-progress"),
    ("site_publishing", "builtin-site-publishing"),
    ("local_preview", "builtin-local-preview"),
    ("browser_checks", "builtin-browser-checks"),
    ("project_files", "builtin-project-files"),
    ("project_checks", "builtin-project-checks"),
    ("repository_release", "builtin-repository-release"),
    ("youtube", "builtin-youtube"),
    ("email_processor", "builtin-email-processor"),
    ("read_sources", "builtin-read-sources"),
    ("hyper_web_crawler", "builtin-hyper-web-crawler"),
    ("research_plan", "builtin-research-plan"),
    ("research_browser", "builtin-research-browser"),
    ("document", "builtin-document-reader"),
    ("census_reader", "builtin-census-reader"),
    ("computer", "builtin-computer-use"),
    ("webcrawler", "builtin-webcrawler"),
    ("search_engine", "builtin-search-engine"),
    ("open_page", "builtin-open-page"),
    ("fab_lab", "builtin-fab-lab"),
    ("code", "builtin-word-to-code"),
    ("save_page", "builtin-page-app-builder"),
    ("context_record", "builtin-context-record"),
];
// Match desktop display order without sorting saved grants or changing
// the order of operations supplied to the model.
pub(super) fn catalog_position(key: &str) -> usize {
    BUILTIN_IDS
        .iter()
        .position(|(id, _)| *id == key)
        .unwrap_or(BUILTIN_IDS.len())
}
impl Store {
    pub fn tool_id<'a>(&self, key: &'a str) -> &'a str {
        BUILTIN_IDS
            .iter()
            .find(|(native, public)| {
                *native == key && !self.ext.catalog.iter().any(|d| d.id == *public)
            })
            .map_or(key, |(_, public)| *public)
    }
    pub fn tool_key<'a>(&self, id: &'a str) -> &'a str {
        BUILTIN_IDS
            .iter()
            .find(|(native, public)| *public == id && self.tool_id(native) == id)
            .map_or(id, |(native, _)| *native)
    }
    pub fn identity(&self, id: &str) -> Option<Identity> {
        let (_, name, description) = CATALOG.iter().find(|t| t.0 == id)?;
        let mut settings = self
            .ext
            .identities
            .get(id)
            .cloned()
            .unwrap_or_else(|| Identity {
                name: (*name).into(),
                description: (*description).into(),
                summary: String::new(),
                seconds: None,
            });
        if settings.summary.is_empty() {
            settings.summary = default_summary(id).into()
        }
        Some(settings)
    }
}
impl Store {
    pub fn new_tool_id(&self, name: &str) -> String {
        use std::collections::HashSet;
        use std::sync::LazyLock;
        static MARK: LazyLock<regex::Regex> =
            LazyLock::new(|| regex::Regex::new(r"\p{M}+").unwrap());
        let decomposed = icu_normalizer::DecomposingNormalizer::new_nfkd().normalize(name);
        let normalized = MARK.replace_all(&decomposed, "").to_lowercase();
        let slug = normalized
            .split(|c: char| !c.is_alphanumeric())
            .filter(|s| !s.is_empty())
            .collect::<Vec<_>>()
            .join("-");
        // Keep function names within the provider limit. Reserve archived
        // definitions, orphaned selections and historical action IDs too.
        let slug: String = slug.chars().take(46).collect();
        let slug = slug.trim_end_matches('-');
        let base = format!("koala-{}", if slug.is_empty() { "tool" } else { slug });
        let mut reserved = HashSet::from(["koala-search-sites"]);
        reserved.extend(self.ext.catalog.iter().map(|d| d.id.as_str()));
        reserved.extend(self.ext.disabled.iter().map(String::as_str));
        reserved.extend(
            self.projects
                .iter()
                .flat_map(|p| p.tools.iter().map(String::as_str)),
        );
        reserved.extend(
            self.agents
                .iter()
                .flat_map(|a| a.settings.tools.iter().map(String::as_str)),
        );
        reserved.extend(
            self.ext
                .groups
                .iter()
                .flat_map(|g| g.tools.iter().map(String::as_str)),
        );
        reserved.extend(
            self.chats
                .iter()
                .flat_map(|c| c.events.iter().filter_map(|e| e["action"]["tool"].as_str())),
        );
        let mut key = base.clone();
        let mut suffix = 2;
        while reserved.contains(key.as_str()) {
            key = format!("{base}-{suffix}");
            suffix += 1;
        }
        key
    }
}
impl Definition {
    pub fn validate_launch(&self) -> Result<()> {
        let path = |s: &str| {
            s.len() <= 4096
                && !s.contains(['\0', '\r', '\n'])
                && std::path::Path::new(s).is_absolute()
        };
        if self.python.is_empty() && !path(&self.command) {
            return Err("Enter the full executable path.".into());
        }
        if !self.directory.is_empty() && !path(&self.directory) {
            return Err("Enter the full working directory path.".into());
        }
        if self.arguments.len() > 64
            || self
                .arguments
                .iter()
                .any(|v| v.len() > 8000 || v.contains('\0'))
        {
            return Err("Use up to 64 arguments of 8,000 bytes each.".into());
        }
        if !matches!(
            self.input_type.as_str(),
            "" | "none" | "text" | "integer" | "argv"
        ) {
            return Err("Choose a model input type.".into());
        }
        if !(1..=300).contains(&self.seconds) {
            return Err("Use a time limit of 1 to 300 seconds.".into());
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        capabilities::{Grants, tool_schema},
        fabrication::stdin,
    };
    use serde_json::json;
    #[test]
    fn catalog_order_preserves_overrides_grants_and_existing_tool_ids() {
        let mut data = Store::default();
        data.projects.push(Project {
            id: "studio".into(),
            name: "Studio".into(),
            tools: vec!["computer".into(), "search".into()],
            ..Default::default()
        });
        data.new_chat("studio".into(), String::new());
        for id in ["custom-z", "archived", "custom-a"] {
            data.ext.catalog.push(Definition {
                id: id.into(),
                name: id.into(),
                archived: id == "archived",
                ..Default::default()
            });
        }
        let mut custom = data.identity("computer").unwrap();
        custom.name = "Local controls".into();
        data.ext.identities.insert("computer".into(), custom);
        let before = data.scoped(data.chat().unwrap()).unwrap().tools;
        let rows = data.definitions();
        let ids = rows.iter().map(|row| row.0.as_str()).collect::<Vec<_>>();
        assert_eq!(&ids[..3], ["custom-z", "custom-a", "search"]);
        assert_eq!(ids.len(), CATALOG.len() + 2);
        assert!(!ids.contains(&"archived"));
        assert!(
            ids.windows(3)
                .any(|v| v == ["census_reader", "computer", "webcrawler"])
        );
        assert!(
            rows.iter()
                .any(|r| r.0 == "computer" && r.1 == "Local controls")
        );
        for key in ids {
            assert_eq!(data.tool_key(data.tool_id(key)), key);
        }
        assert_eq!(before, data.scoped(data.chat().unwrap()).unwrap().tools);
        assert_eq!(data.projects[0].tools, ["computer", "search"]);
    }

    #[test]
    fn input_modes_do_not_rewrite_launch_arguments() {
        let payload = json!(["one", "two words", "--flags", "a\nb"]);
        assert_eq!(stdin("argv", Some(&payload)).unwrap(), payload.to_string());
        for bad in [
            json!("x"),
            json!([1]),
            json!(["a\0b"]),
            json!(["z".repeat(65536)]),
        ] {
            assert!(stdin("argv", Some(&bad)).is_err());
        }
        assert!(stdin("integer", Some(&json!(9007199254740992_i64))).is_err());
        assert!(stdin("text", Some(&json!("é".repeat(4001)))).is_err());
        assert_eq!(stdin("", Some(&json!("old"))).unwrap(), "old");
        assert_eq!(stdin("text", Some(&json!("new"))).unwrap(), "\"new\"");
        let mut d = Definition {
            name: "Reader".into(),
            id: "local_command".into(),
            command: if cfg!(windows) { r"C:\Tools\cat.exe" } else { "/bin/cat" }.into(),
            seconds: 4,
            enabled: true,
            input_type: "argv".into(),
            ..Default::default()
        };
        d.validate_launch().unwrap();
        let scope = Scope {
            grants: Grants {
                commands: vec![d.clone()],
                ..Default::default()
            },
            tools: vec![d.id.clone()],
            ..Default::default()
        };
        let schema = tool_schema(&d.id, &scope);
        assert!(schema["input"].is_array());
        let a = json!({"tool":d.id,"input":payload});
        #[cfg(unix)]
        {
            let result = crate::services::extra(&scope, &[], &a).unwrap();
            assert_eq!(result["output"], payload.to_string());
        }
        let mut bad = a;
        bad["command"] = json!("replacement");
        assert!(crate::services::extra(&scope, &[], &bad).is_err());
        d.directory = "relative".into();
        assert!(d.validate_launch().is_err());
        d.directory.clear();
        d.arguments = vec!["a".into(); 65];
        assert!(d.validate_launch().is_err());
    }
    #[test]
    fn builtin_deadlines_follow_the_grant_and_stay_on_one_worker() {
        let cap = Duration::from_secs(20);
        assert_eq!(remaining(cap).unwrap(), cap);
        {
            let _first = Limit::start(8);
            let first = remaining(cap).unwrap();
            assert!(first <= Duration::from_secs(8));
            let _nested = Limit::start(0);
            assert!(remaining(cap).unwrap() <= first);
            assert_eq!(
                std::thread::spawn(move || remaining(cap).unwrap())
                    .join()
                    .unwrap(),
                cap
            );
            let _second = Limit::start(3);
            assert!(remaining(cap).unwrap() <= Duration::from_secs(3));
            END.set(Some(Instant::now()));
            assert!(remaining(cap).is_err());
        }
        assert_eq!(remaining(cap).unwrap(), cap);

        for bad in ["", "1.5", "0", "301", "-1"] {
            assert!(parse_seconds(bad).is_err());
        }
        let mut s = Store::default();
        let old: Identity =
            serde_json::from_value(json!({"name":"Reader","description":"Read sources."})).unwrap();
        assert!(old.seconds.is_none());
        s.ext.identities.insert("read_sources".into(), old);
        let mut d = s.identity("read_sources").unwrap();
        d.seconds = Some(parse_seconds(" 7 ").unwrap());
        s.ext.identities.insert("read_sources".into(), d);
        s.ext.page_timeout = Some(0);
        s.projects.push(Project {
            id: "one".into(),
            tools: vec!["read_sources".into()],
            ..Default::default()
        });
        let s: Store = serde_json::from_slice(&serde_json::to_vec(&s).unwrap()).unwrap();
        let mut c = Chat {
            project: "one".into(),
            options: Some([false; 4]),
            ..Default::default()
        };
        let allowed = s.scoped(&c).unwrap();
        assert_eq!(allowed.grants.seconds("read_sources"), 7);
        assert_eq!(allowed.grants.seconds("email_processor"), 300);
        assert_eq!(allowed.grants.seconds("save_page"), 0);
        c.project.clear();
        let blocked = s.scoped(&c).unwrap();
        assert!(blocked.grants.tool_limits.is_empty());
        assert_eq!(blocked.grants.seconds("read_sources"), 180);
    }
    #[test]
    fn default_catalog_can_be_saved_and_search_guidance_matches_request_modes() {
        let mut s = Store::default();
        for (key, _, _) in CATALOG {
            let tool = s.identity(key).unwrap();
            Identity::read(&tool.name, &tool.summary, &tool.description, "")
                .unwrap_or_else(|e| panic!("{key}: {e}"));
        }
        let mut definition = s.identity("search").unwrap();
        assert_ne!(definition.summary, definition.description);
        let mut c = Chat {
            project: "one".into(),
            options: Some([false; 4]),
            ..Default::default()
        };
        s.projects.push(Project {
            id: c.project.clone(),
            tools: vec!["search".into()],
            ..Default::default()
        });
        for custom in [false, true] {
            if custom {
                definition.description = "Find results using the supplied terms.".into();
                s.ext.identities.insert("search".into(), definition.clone());
            }
            let s: Store = serde_json::from_value(json!(s)).unwrap();
            let mut scope = s.scoped(&c).unwrap();
            assert!(
                s.request(&c)
                    .unwrap()
                    .to_string()
                    .contains(&definition.description)
            );
            scope.grants.policy.format = "Native tools".into();
            let mut body = json!({});
            crate::decisions::configure(&mut body, &scope, true, &[]);
            assert_eq!(
                body["tools"][0]["function"]["description"],
                definition.description
            );
            assert!(
                body["tools"][0]["function"]["parameters"]["properties"]
                    .get("description")
                    .is_none()
            );
        }
        c.project.clear();
        assert!(
            !s.request(&c)
                .unwrap()
                .to_string()
                .contains(&definition.description)
        );
    }

    #[test]
    fn tool_names_change_without_changing_permissions() {
        let mut s = Store::default();
        let mut c = Chat {
            project: "one".into(),
            options: Some([false; 4]),
            ..Default::default()
        };
        s.projects.push(Project {
            id: c.project.clone(),
            tools: vec!["calculate".into()],
            ..Default::default()
        });
        s.projects.push(Project {
            id: "two".into(),
            ..Default::default()
        });
        let mut d = s.identity("calculate").unwrap();
        d.name = "Numbers".into();
        d.description = "Only evaluate mathematical expressions.".into();
        assert!(Identity::read("Numbers", "Too short", "Calculate.", "").is_err());
        s.ext.identities.insert("calculate".into(), d.clone());
        assert!(
            s.definitions()
                .iter()
                .any(|(id, name, _)| id == "calculate" && name == "Numbers")
        );
        let scope = s.scoped(&c).unwrap();
        assert_eq!(
            tool_schema("calculate", &scope)["description"],
            d.description
        );
        assert_eq!(scope.tools, ["calculate"]);
        c.project = "two".into();
        let other = s.scoped(&c).unwrap();
        assert!(other.tools.is_empty() && other.grants.tool_descriptions.is_empty());
    }
}
