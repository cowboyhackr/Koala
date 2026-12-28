use super::*;
use serde_json::Value;
use widgets::*;
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ErrorSource {
    Banner(Option<usize>),
    Message(usize, i64),
    Record(usize),
}

#[derive(Clone, Copy, PartialEq)]
pub enum CodePane {
    Source,
    Directory,
    Terminal,
}

#[derive(Default)]
pub struct Unsent {
    pub text: String,
    pub options: Option<[bool; 3]>,
}

#[derive(Default)]
enum ScreenMode {
    #[default]
    Idle,
    Requested,
    Entering(Instant),
    Owned,
}
#[derive(Default)]
pub struct Panel {
    #[cfg(all(target_os = "macos", not(test)))]
    pub backdrop: crate::views::Backdrop,
    screen: ScreenMode,
    pub code_pane: std::cell::Cell<Option<CodePane>>,
    pub focused_code: std::cell::Cell<Option<CodePane>>,
    pub directory_scroll: ScrollHandle,
    pub reveal_changes: std::cell::Cell<bool>,
    pub copied_failure: Option<(String, ErrorSource, Instant)>,
    pub return_to_tool: Option<(String, String)>,
    pub missing_tool: Option<(String, String)>,
    pub recent_tool_removal: Option<String>,
    pub copied_response: Option<(String, usize, i64, Instant)>,
    pub source_pages: HashMap<(String, [usize; 2]), usize>,
    pub file_preview: changes::Preview,
    pub context_drafts: Vec<crate::family_context::drafts::Draft>,
    pub reading: std::cell::RefCell<reading::Reading>,
    pub summary_reading: std::cell::RefCell<reading::Reading>,
    pub rendering_summary: std::cell::Cell<bool>,
    pub network_error: String,
    pub agent_page: String,
    pub reflection_return: Option<(Tab, String, String)>,
    pub area_chat: [String; 2],
    // No chat ID exists before the first Send. Keep these out of Store.
    pub unsent: HashMap<(bool, String), Unsent>,
    pub composer_owner: Option<(bool, String)>,
    #[cfg(all(test, feature = "snapshots"))]
    pub chat_bounds: std::rc::Rc<std::cell::RefCell<HashMap<String, Bounds<Pixels>>>>,
    pub nav_limits: HashMap<(bool, String), usize>,
    pub expanded_agents: std::collections::HashSet<String>,
    pub history_limit: HashMap<String, usize>,
    pub content_start: usize,
    pub script_paths: Vec<PathBuf>,
    pub row_choice: usize,
    pub hidden_error: Option<(String, usize, String)>,
    pub behind_dialog: bool,
    pub focus_announced: std::cell::Cell<bool>,
    pub screen_reader: bool,
    pub touch_seen: bool,
    pub keyboard_focus: bool,
    pub paths: project_paths::Browser,
    pub download: Option<model_download::Download>,
    pub chat_files: crate::chat_folder::Listing,
    pub file_menu: Option<crate::chat_folder::FileMenu>,
    pub activity_limit: usize,
    pub evidence_cache: crate::evidence::Index,
    pub identity: crate::gedcom::identity::Review,
    pub agent_lookups: crate::agent_form::Lookups,
    pub field_scrolls: std::cell::RefCell<HashMap<String, ScrollHandle>>,
    pub field_heights: HashMap<String, f32>,
    pub resizing_field: Option<(String, f32)>,
    pub drop_target: Option<navigation::Target>,
    pub nav_scroll: ScrollHandle,
    pub in_nav_list: std::cell::Cell<bool>,
    pub assistance: HashMap<String, crate::browser::Help>,
    pub hidden_agent_workspaces: std::collections::HashSet<String>,
    pub workspace_modes: HashMap<browser_pages::Owner, View>,
    pub workspace_tasks: HashMap<browser_pages::Owner, browser_pages::Selection>,
    pub closed_previews: std::collections::HashSet<String>,
    pub grant_scroll: [ScrollHandle; 2],
    pub connector_state: HashMap<String, bool>,
    pub connector_ticket: Option<String>,
    pub imap_drafts: HashMap<(String, String), crate::mail_settings::Draft>,
    pub connector_problem: String,
    pub pick_chat_project: bool,
    pub message_fades: std::collections::HashMap<usize, (std::time::Instant, f32, bool)>,
    pub fade_chat: String,
    pub chat_choice: usize,
    pub chat_choices: ScrollHandle,
    pub active_collapsed: bool,
    pub settled_open: bool,
    pub queue_filter_open: bool,
    pub queue_project: Option<String>,
    pub settled_scroll: ScrollHandle,
    pub inspector_open: bool,
    pub provider_menu: bool,
    pub tools_scroll: ScrollHandle,
    pub approving: Option<(String, usize)>,
    pub import: Option<archive::History>,
    pub wide_editor: bool,
    pub wide_overlay: bool,
    pub max_overlay: bool,
    pub public_copy: Option<crate::publish::Bundle>,
    pub colors: std::cell::RefCell<syntax::Colors>,
    pub scroll_drag: Option<crate::scrolling::Drag>,
    pub dialog_scroll: ScrollHandle,
    pub overlay_scroll: ScrollHandle,
    pub detail_scroll: ScrollHandle,
    pub reveal_failure: std::rc::Rc<std::cell::Cell<bool>>,
    pub error_detail: Option<(String, usize, crate::failure::Record)>,
    pub model_stream: Option<crate::stream_record::Pages>,
    pub stream_search: Option<crate::stream_record::Search>,
    pub sheet_scroll: ScrollHandle,
    pub eval_scroll: [ScrollHandle; 12],
    pub page_scroll: ScrollHandle,
    pub mail_folders: Value,
    pub inbox_request: Option<std::sync::Arc<inbox::Request>>,
    pub mail_cursor: mail::Cursor,
    pub inbox_scroll: ScrollHandle,
    pub sign_in: Option<Cancel>,
    pub mail_probe: Option<(String, Option<bool>)>,
    pub bench_stop: Option<Cancel>,
    pub bench_task: usize,
    pub tabs: Vec<FileTab>,
    pub sessions: workbenches::Sessions,
    pub available: f32,
    pub pending_fraction: f32,
    pub width_offset: f32,
    pub drag_width: bool,
    pub source_scroll: ScrollHandle,
    pub reveal_file: std::cell::Cell<bool>,
    pub start_split: f32,
    pub divider_origin: f32,
    pub divider_height: f32,
    pub terminal_scroll: ScrollHandle,
    pub split: f32,
    pub resizing: bool,
    pub pane_height: f32,
    pub single: Option<PathBuf>,
    pub dropdown: String,
    pub picker: std::cell::RefCell<Option<forms::Picker>>,
    pub picker_start: std::cell::RefCell<Option<String>>,
    pub viewport_width: f32,
    pub section: String,
    pub max: bool,
    pub overlay: Option<Layer>,
    pub key: String,
    pub busy: bool,
    pub list: Value,
    pub message: Value,
    pub stats: crate::model_stats::Snapshot,
    pub notice: String,

    pub full: bool,
    pub narrow: bool,
    pub mobile: bool,
    pub single_column: bool,
    pub viewport_height: f32,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Layer {
    NetworkLogin,
    Publishing,
    ImportHistory,
    Program,
    NewDraft,
    NewFolder,
    OpenPath,
    Records,
    Runs,
    RetryRun,
    ToolType,
    Python,
    Script,
    Group,
    Context,
    Tree,
    Library,
    Inbox,
    Model,
    Enabled,
    File,
    Inspect,
    InspectionReport,
    ScopePreview,
    ArchiveMemory,
    Flow,
}
#[derive(Clone, Debug)]
pub enum Operation {
    ProjectPath(project_paths::Action),
    TreeFile(String),
    Widen,
    RefreshCatalog,
    SearchLibrary,
    AgentProbe(bool),
    Provider(String),
    RefreshConnectors,
    Publish(String),
    OpenPublished(String),
    ViewMedia(usize),
    FoldAgent(String),
    AgentPage(String),
    MoreEntries(bool, String),
    Transcript(String, String),
    AgentDetails(String),
    AgentHistory(String),
    AgentPause(String, String),
    Eval(String),
    Reflection,
    CloseReflection,
    ShowSourceFolder,
    Benchmark,
    MarkAll,
    MarkRead(String),
    MoreActivity,
    FamilyReview(crate::family_context::Action),
    ContextEdit(crate::context_records::Action),
    Backup,
    ImportContexts,
    EditContexts,
    SaveAccess,
    PreviewAccess,
    PriorRecord(String, usize),
    StartDictation,
    ResetBrand,
    ShowFailure(String, bool),
    ShowSavedFailure(String, usize, usize),
    CopyFailure(String, ErrorSource, String),
    DismissFailure(String),
    Detail(usize, String),
    SaveTree,
    FocusPerson(String),
    ConfirmRecord(String),
    ReviewCitation(String, String),
    ResearchTools,
    OpenProgram(usize),
    OpenGenerated(String, usize, String),
    RevealUsed(usize),
    FileChanges(changes::FileRef),
    UsedTool(String),
    CloseChanges,
    ChooseHistory,
    ExportProgram,
    Review(usize),
    Dictate(String),
    Dropdown(String),
    ChooseOutputFolder,
    ToolFiles(bool),
    OpenMarkdown(String, usize),
    DecideContext(String, String, bool),
    Section(String),
    Show(Layer, String),
    Commit,
    Expand,
    Full,
    ApplyGroup(String),
    ArchiveItem,
    UndoTool(String),
    RestoreContext(String),
    Mail(String, usize),
    MailSettings(String, String),
    MailConnect(bool),
    MailCancel,
    TestMailbox,
    GoogleClient(bool),
    ReplyGrant(bool),
    DraftReply,
    SaveAnswer,
    UseAnswer,
    UnlinkAnswer,
    ReviewReply(bool),
    SendReply,
    AddMessage,
    BackMessages,
    Disconnect,
    Stats,
    OpenFile,
    SwitchFile(usize),
    CloseFile(usize),
    UploadLogo,
    ClearLogo,
}
use Operation::*;
pub fn op(o: Operation) -> Cmd {
    Extra(o)
}
pub fn show(kind: Layer, key: &str) -> Cmd {
    op(Show(kind, key.into()))
}
pub fn bar() -> Div {
    row().gap(px(8.)).flex_wrap().flex_none()
}
fn lines(v: &str) -> Vec<String> {
    v.lines()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
        .collect()
}
impl Desktop {
    pub(super) fn failure_opener(&self) -> Option<String> {
        if !self.yes("ext_direct_error") {
            return None;
        }
        let c = self
            .data
            .chat()
            .filter(|c| c.id == self.panel.key && !self.jobs.contains_key(&c.id))?;
        let index = self.get("ext_index").parse::<usize>().ok()?;
        if let Ok(turn) = self.get("ext_failure_turn").parse::<usize>() {
            return (c.saved_failure_index(c.messages.get(turn)?) == Some(index))
                .then(|| format!("#saved-failure/{}/{turn}/{index}", c.id));
        }
        let response = self.get("ext_detail") == "response";
        let current = if response {
            c.failed_response()
        } else {
            c.failure_index()
        };
        (current == Some(index)).then(|| format!("#failure/{}/{response}", c.id))
    }
    fn request_panel_screen(&mut self) {
        if matches!(self.panel.screen, ScreenMode::Idle) {
            self.panel.screen = ScreenMode::Requested;
        }
    }

    // An ordinary editor maximizes inside the window. Only Workspace and
    // requests/responses can take the window into native full screen.
    pub(super) fn sync_panel_screen(&mut self, w: &Window, cx: &mut Context<Self>) {
        #[cfg(feature = "snapshots")]
        if std::env::var_os("BB_SNAPSHOT").is_some() {
            return;
        }
        let inspector = self.panel.overlay == Some(Layer::Flow) && self.panel.max_overlay;
        let wanted = self.panel.full || inspector;
        let native = w.is_fullscreen();
        match self.panel.screen {
            ScreenMode::Requested if wanted && !native => {
                self.panel.screen = ScreenMode::Entering(Instant::now());
                w.defer(cx, |w, _| {
                    if !w.is_fullscreen() {
                        w.toggle_fullscreen()
                    }
                });
            }
            ScreenMode::Requested => self.panel.screen = ScreenMode::Idle,
            ScreenMode::Entering(_) | ScreenMode::Owned if native => {
                if wanted {
                    self.panel.screen = ScreenMode::Owned;
                } else {
                    self.panel.screen = ScreenMode::Idle;
                    w.defer(cx, |w, _| {
                        if w.is_fullscreen() {
                            w.toggle_fullscreen()
                        }
                    });
                }
            }
            ScreenMode::Owned => {
                // The user left full screen from the system window controls.
                self.panel.screen = ScreenMode::Idle;
                self.panel.full = false;
                if inspector {
                    self.panel.max_overlay = false;
                }
            }
            ScreenMode::Entering(start) if start.elapsed().as_secs() >= 4 => {
                self.panel.screen = ScreenMode::Idle;
            }
            _ => {}
        }
    }
    pub(super) fn catalog_opener(&self) -> Option<String> {
        match self.panel.overlay {
            Some(Layer::ToolType) => Some("#new-tool".into()),
            Some(Layer::Script | Layer::Python | Layer::Group) => {
                let kind = if self.panel.overlay == Some(Layer::Group) {
                    "group"
                } else {
                    "tool"
                };
                Some(if self.get("ext_revision").is_empty() {
                    format!("#new-{kind}")
                } else {
                    format!("#edit-{kind}/{}", self.panel.key)
                })
            }
            None if self.modal == Some(Modal::Tool) => Some(format!("#edit-tool/{}", self.editing)),
            _ => None,
        }
    }
    pub(super) fn restore_catalog_focus(&mut self, key: String) {
        if self.panel.overlay.is_some() {
            return;
        }
        let project = self.modal == Some(Modal::Project);
        if !project && (self.modal.is_some() || self.view != View::Tools) {
            return;
        }
        let group = key.starts_with("#edit-group/") || key == "#new-group";
        if !project && group != (self.panel.section == "Groups") {
            return;
        }
        let target = if let Some(id) = key.strip_prefix("#edit-group/")
            && !self.data.ext.groups.iter().any(|g| g.id == id)
        {
            if project {
                "#new-group"
            } else {
                "#tool-tab/Groups"
            }
        } else if let Some(id) = key.strip_prefix("#edit-tool/")
            && self
                .data
                .ext
                .catalog
                .iter()
                .any(|t| t.id == id && t.archived)
        {
            if !project && self.panel.recent_tool_removal.as_deref() == Some(id) {
                return;
            }
            "#new-tool"
        } else {
            &key
        };
        self.focus_and_reveal(target);
    }
    fn select_created_tool(&mut self, key: &str) {
        if self.modal != Some(Modal::Project) {
            return;
        }
        if self.selected("tool/").len() >= agent_form::TOOL_LIMIT {
            self.error = "Tool saved. Choose up to sixteen tools.".into();
        } else {
            self.put(&format!("tool/{key}"), "true");
        }
    }
    pub(super) fn clear_reply(&mut self) {
        for k in [
            "ext_answer_stamp",
            "ext_reply",
            "ext_review",
            "ext_trace",
            "ext_inspect",
        ] {
            self.form.remove(k);
        }
        self.clear_passwords();
        self.editor = Editor::default();
    }
    pub(super) fn mail_account(&self, connector: &str, project: String) -> Result<Account> {
        let (provider, oauth, host) = match connector {
            "Talk2Machine" => ("Zoho", true, self.get("ext_region")),
            "Zoho" => ("Zoho", false, self.get("ext_host")),
            "Gmail" => ("Gmail", self.yes("ext_oauth"), "imap.gmail.com"),
            _ => return Err("Unknown mail provider.".into()),
        };
        let a = Account {
            id: id(),
            project,
            provider: provider.into(),
            oauth,
            host: host.trim().to_ascii_lowercase(),
            email: self.get("ext_email").trim().into(),
        };
        mail::check_binding(&a)?;
        Ok(a)
    }
    pub fn clear_google_fields(&mut self) {
        for k in [
            "client_secret",
            "oauth_client",
            "show_client_secret",
            "google_saved_version",
        ] {
            self.form.remove(k);
        }
    }
    pub fn clear_passwords(&mut self) {
        self.clear_google_fields();
        self.form.remove("password");
        self.form.remove("show_password");
    }
    pub fn save_request_setting(&mut self, field: &str, choice: Option<&str>) -> Result<()> {
        if self.view != View::Model || self.modal.is_some() || self.panel.overlay.is_some() {
            return Err("Open Model settings first.".into());
        }
        if !self.recovery.failure.is_empty() {
            return Err("Resolve the workspace save error first.".into());
        }
        let mut next = self.data.clone();
        let settings = &mut next.ext.inference;
        match field {
            "routine" => {
                let selected = choice.ok_or("Choose a model.")?;
                if !selected.is_empty() && !next.models.iter().any(|v| v == selected) {
                    return Err("Choose an available model.".into());
                }
                settings.routine = selected.to_owned();
            }
            "parallel" => {
                settings.parallel = choice
                    .and_then(|v| v.parse().ok())
                    .filter(|n| (1..=4).contains(n))
                    .ok_or("Select 1 to 4 concurrent agents.")?
            }
            "system" => {
                let text = self.get("system");
                if text.encode_utf16().count() > 16000 {
                    return Err("Use up to 16,000 characters for the system prompt.".into());
                }
                next.system = text.to_owned();
            }
            "ctx" => {
                settings.context = self
                    .get("ctx")
                    .trim()
                    .parse()
                    .ok()
                    .filter(|n| (1024..=262144).contains(n))
                    .ok_or("Enter a context length from 1,024 to 262,144 tokens.")?;
                settings.context_saved = true;
            }
            "tool_limit" => {
                settings.tools = match self.get("request_mode") {
                    "No limit" => u32::MAX,
                    "Set limit" => self
                        .get("tool_limit")
                        .trim()
                        .parse()
                        .ok()
                        .filter(|n| (1..u32::MAX).contains(n))
                        .ok_or("Enter a positive whole number of tool calls.")?,
                    _ => return Err("Choose a tool-call limit.".into()),
                }
            }
            "advanced" => {
                *settings = self.read_inference()?;
            }
            _ => return Err("Unknown model setting.".into()),
        }
        self.profile.as_ref().ok_or("No workspace.")?.save(&next)?;
        self.data = next;
        if let Some(share) = &mut self.share {
            share.refresh(&self.data);
        }
        Ok(())
    }
    pub fn benchmark_settings(&mut self, engine: &str) -> Result<()> {
        let port = match engine {
            "Ollama" => 11434,
            "vLLM" => 8000,
            "llama.cpp" | "MLX" => 8080,
            _ => return Err("Select a benchmark engine.".into()),
        };
        let stored = self.data.ext.benchmarks.get(engine);
        let compatible = engine != "Ollama";
        let active = self.data.server.trim_end_matches('/').ends_with("/v1") == compatible;
        let address = stored
            .and_then(|r| r["server"].as_str())
            .map(str::to_owned)
            .unwrap_or_else(|| {
                if active {
                    self.data.server.clone()
                } else {
                    format!(
                        "http://127.0.0.1:{port}{}",
                        if compatible { "/v1" } else { "" }
                    )
                }
            });
        let model = stored
            .and_then(|r| r["model"].as_str())
            .unwrap_or(if active { &self.data.model } else { "" })
            .to_owned();
        self.put("backend", engine);
        self.put("bench_url", address);
        self.put("bench_model", model);
        Ok(())
    }
    pub fn load_inference(&mut self) {
        let v = self.data.ext.inference.clone();
        for (k, val) in [
            ("parallel", v.parallel.to_string()),
            ("routine", v.routine),
            (
                "backend",
                if self.data.server.trim_end_matches('/').ends_with("/v1") {
                    "llama.cpp".into()
                } else {
                    "Ollama".into()
                },
            ),
            ("bench_url", self.data.server.clone()),
            ("bench_model", self.data.model.clone()),
            (
                "ctx",
                if v.configured || v.context_saved {
                    v.context
                } else {
                    32768
                }
                .to_string(),
            ),
            ("temperature", v.temperature.to_string()),
            ("top_p", v.top_p.to_string()),
            ("tokens", v.tokens.to_string()),
            (
                "request_mode",
                if v.tools == u32::MAX {
                    "No limit"
                } else {
                    "Set limit"
                }
                .into(),
            ),
            (
                "tool_limit",
                if v.tools == u32::MAX { 6 } else { v.tools }.to_string(),
            ),
            ("agent_temp", v.agent_temperature.to_string()),
            ("keep_alive", v.keep_alive),
            ("seed", v.seed.map(|v| v.to_string()).unwrap_or_default()),
        ] {
            self.put(k, val);
        }
        let backend = self.get("backend").to_owned();
        let _ = self.benchmark_settings(&backend);
    }
    pub fn read_inference(&self) -> Result<Inference> {
        let n = |key| self.get(key).parse().map_err(|_| format!("Check {key}."));
        let f = |key| self.get(key).parse().map_err(|_| format!("Check {key}."));
        let current = &self.data.ext.inference;
        let v = Inference {
            parallel: current.parallel,
            routine: current.routine.clone(),
            context: if current.context_saved || current.configured {
                current.context
            } else {
                32768
            },
            temperature: f("temperature")?,
            top_p: f("top_p")?,
            tokens: n("tokens")?,
            context_saved: current.context_saved,
            tools: current.tools,
            agent_temperature: f("agent_temp")?,
            keep_alive: self.get("keep_alive").into(),
            seed: if self.get("seed").is_empty() {
                None
            } else {
                Some(self.get("seed").parse().map_err(|_| "Check the seed.")?)
            },
            configured: true,
        };
        v.check()?;
        Ok(v)
    }
    pub fn load_policy(&mut self, p: &Policy) {
        self.put_rights("", &p.context_rights);
        self.put("delivery", p.delivery_project.clone());
        for (k, v) in [
            (
                "format",
                if p.format.is_empty() {
                    "Prompted JSON".into()
                } else {
                    p.format.clone()
                },
            ),
            (
                "step_mode",
                if p.step_mode.is_empty() {
                    "Set limit".into()
                } else {
                    p.step_mode.clone()
                },
            ),
            (
                "time_mode",
                if p.time_mode.is_empty() {
                    "Set limit".into()
                } else {
                    p.time_mode.clone()
                },
            ),
            ("new_mail_only", p.new_mail_only.to_string()),
            ("mail_threads", p.mail_threads.to_string()),
            ("reply_to_chat", p.reply_to_chat.to_string()),
            ("query", p.query.clone()),
            (
                "mailbox",
                if p.mailbox.is_empty() {
                    "INBOX".into()
                } else {
                    p.mailbox.clone()
                },
            ),
            ("evidence", p.evidence.join("\n")),
            ("sources", p.sources.join("\n")),
            ("terms", p.terms.join("\n")),
            ("repairs", p.repairs.to_string()),
            ("retries", p.retries.to_string()),
            ("delay", p.delay_seconds.to_string()),
            ("unchanged", p.unchanged.to_string()),
            (
                "context_tokens",
                if p.context_tokens == 0 {
                    String::new()
                } else {
                    p.context_tokens.to_string()
                },
            ),
            ("record_limit", p.record_limit.to_string()),
            (
                "retrieval",
                if p.retrieval.is_empty() {
                    "structured".into()
                } else {
                    p.retrieval.clone()
                },
            ),
            ("on_context_change", p.on_context_change.to_string()),
            ("direct", p.check_sources.to_string()),
            ("preview", p.update_preview.to_string()),
            ("private_tree", p.private_tree.to_string()),
            ("require_checks", p.require_checks.to_string()),
            ("validated_draft", p.validated_draft.to_string()),
            ("require_page", p.require_page.to_string()),
        ] {
            self.put(k, v);
        }
        for (prefix, ids) in [
            ("account/", &p.mail),
            ("context/", &p.contexts),
            ("upstream/", &p.upstream),
            ("agent_context/", &p.agent_contexts),
        ] {
            for id in ids {
                self.put(&format!("{prefix}{id}"), "true");
            }
        }
    }
    pub fn read_policy(&self) -> Result<Policy> {
        let n = |key| self.get(key).parse().map_err(|_| format!("Check {key}."));
        Ok(Policy {
            context_rights: self.read_rights("", &self.selected("context/")),
            reply_to_chat: self.yes("reply_to_chat"),
            mail_threads: self.yes("mail_threads")
                && !self.selected("account/").is_empty()
                && !self.get("delivery").is_empty(),
            new_mail_only: self.yes("new_mail_only") && !self.selected("account/").is_empty(),
            delivery_project: self.get("delivery").into(),
            format: self.get("format").into(),
            step_mode: self.get("step_mode").into(),
            time_mode: self.get("time_mode").into(),
            mailbox: self.get("mailbox").into(),
            query: self.get("query").into(),
            mail: self.selected("account/"),
            contexts: self.selected("context/"),
            upstream: self.selected("upstream/"),
            agent_contexts: self.selected("agent_context/"),
            evidence: lines(self.get("evidence")),
            sources: lines(self.get("sources")),
            terms: lines(self.get("terms")),
            retries: n("retries")?,
            repairs: n("repairs")?,
            delay_seconds: self
                .get("delay")
                .parse()
                .map_err(|_| "Check retry delay.")?,
            unchanged: n("unchanged")?,
            context_tokens: if self.get("context_tokens").trim().is_empty() {
                0
            } else {
                let tokens = n("context_tokens")?;
                if tokens == 0 {
                    return Err("Enter a context length or leave it empty.".into());
                }
                tokens
            },
            record_limit: n("record_limit")?,
            retrieval: self.get("retrieval").into(),
            on_context_change: self.yes("on_context_change"),
            check_sources: self.yes("direct"),
            update_preview: self.yes("preview"),
            private_tree: self.yes("private_tree"),
            require_checks: self.yes("require_checks"),
            validated_draft: self.yes("validated_draft"),
            require_page: self.yes("require_page"),
        })
    }
    pub fn operation(&mut self, o: Operation, cx: &mut Context<Self>) -> Result<()> {
        let key = self.panel.key.clone();
        match o {
            UsedTool(id) => {
                let origin = (self.data.current.clone(), id.clone());
                if !CATALOG.iter().any(|t| t.0 == id)
                    && !self
                        .data
                        .ext
                        .catalog
                        .iter()
                        .any(|d| d.id == id && !d.archived)
                {
                    self.panel.missing_tool = Some(origin);
                    return Ok(());
                }
                self.action(self.tool_editor(&id), cx)?;
                self.panel.return_to_tool = Some(origin);
            }
            SearchLibrary => {
                if self.panel.overlay == Some(Layer::Library) {
                    if self.get("ext_query").encode_utf16().count() > 300 {
                        return Err("Use up to 300 characters.".into());
                    }
                    self.load_evidence(&key, self.get("ext_query").trim().to_owned(), cx);
                    self.form.retain(|k, _| {
                        !k.starts_with("ext_candidates/") && !k.starts_with("ext_passages/")
                    });
                    self.put("ext_filter", self.get("ext_query").trim().to_lowercase());
                    self.put("ext_doc", "");
                    self.put("ext_results", "0");
                    self.put("ext_passage", "0");
                    self.panel.overlay_scroll = ScrollHandle::new();
                }
            }
            AgentProbe(folders) => self.probe_agent(folders, cx)?,
            Provider(group) => self.toggle_provider(&group),
            RefreshConnectors => self.refresh_connectors(cx),
            RefreshCatalog => {
                self.panel.page_scroll = ScrollHandle::new();
                let missing = self
                    .data
                    .ext
                    .catalog
                    .iter()
                    .filter(|d| {
                        !d.archived
                            && d.enabled
                            && d.python.is_empty()
                            && !std::path::Path::new(&d.command).is_file()
                    })
                    .map(|d| d.name.clone())
                    .collect::<Vec<_>>();
                if !missing.is_empty() {
                    return Err(format!("Unavailable programs: {}", missing.join(", ")));
                }
                cx.notify();
            }
            ViewMedia(index) => {
                if self.panel.overlay != Some(Layer::Publishing) || index == 0 {
                    return Err("Select public media.".into());
                }
                let file = self
                    .panel
                    .public_copy
                    .as_ref()
                    .and_then(|b| b.files.get(index))
                    .ok_or("Missing media.")?;
                let dir = home().join("review");
                std::fs::create_dir_all(&dir).map_err(|_| "Cannot open review folder.")?;
                let path = dir.join(
                    std::path::Path::new(&file.path)
                        .file_name()
                        .ok_or("Missing file.")?,
                );
                atomic_write(&path, &file.data)?;
                #[cfg(target_os = "macos")]
                std::process::Command::new("/usr/bin/open")
                    .arg(path)
                    .spawn()
                    .map_err(|_| "Cannot open media.")?;
                #[cfg(not(target_os = "macos"))]
                {
                    self.panel.notice = path.display().to_string();
                }
            }
            OpenPublished(receipt) => {
                if self.panel.overlay != Some(Layer::Publishing)
                    || receipt != key
                    || self.panel.busy
                {
                    return Err("Open the review first.".into());
                }
                let (copy, _, state) = self.data.review(&receipt)?;
                if self
                    .panel
                    .public_copy
                    .as_ref()
                    .is_none_or(|previous| previous.digest() != copy.digest())
                {
                    return Err("Review the current copy.".into());
                }
                let url =
                    crate::publish::published_url(&state).ok_or("Published site unavailable.")?;
                cx.open_url(&url);
            }
            Publish(receipt) => {
                if self.panel.overlay != Some(Layer::Publishing)
                    || receipt != key
                    || self.yes("ext_public_preview")
                    || self.panel.busy
                {
                    return Err("Open the review first.".into());
                }
                let (copy, dest, r) = self.data.review(&receipt)?;
                if self
                    .panel
                    .public_copy
                    .as_ref()
                    .is_none_or(|old| old.digest() != copy.digest())
                {
                    return Err("Review the current copy.".into());
                }
                let deployment = r["deploymentId"].as_str().map(str::to_owned);
                if crate::publish::review_action(&r).is_none() {
                    return Err("Prepare a new handoff.".into());
                }
                let old = self.data.ext.deployments.insert(
                    receipt.clone(),
                    json!({"status":"publishing","deploymentId":deployment}),
                );
                if let Err(e) = self
                    .profile
                    .as_ref()
                    .ok_or_else(|| "Open a writable profile.".to_string())
                    .and_then(|p| p.save(&self.data))
                {
                    self.data.ext.deployments.remove(&receipt);
                    if let Some(v) = old {
                        self.data.ext.deployments.insert(receipt, v);
                    }
                    return Err(e);
                }
                self.background(cx, move || {
                    Ok(Done::Published(
                        receipt,
                        crate::publish::deploy(dest, copy.files, deployment),
                    ))
                });
            }
            MoreEntries(runs, id) => {
                let key = (runs, id);
                let limit = self.panel.nav_limits.get(&key).copied().unwrap_or(5);
                if let Some(c) = self.nav_entries(runs, &key.1).get(limit) {
                    let focus = if self.locked_during_reply(&Select(c.id.clone())) {
                        format!("#chat-options/{}", c.id)
                    } else {
                        format!("#chat/{}", c.id)
                    };
                    self.panel.nav_limits.insert(key, limit + 10);
                    self.focus_field(&focus);
                }
            }
            Transcript(agent, id) => {
                if !self.showing_agents()
                    || self.panel.agent_page != agent
                    || !self
                        .data
                        .chats
                        .iter()
                        .any(|c| c.agent == agent && c.id == id && !c.archived)
                {
                    return Err("Run unavailable.".into());
                }
                return self.action(Select(id), cx);
            }
            AgentPage(id) => {
                if !id.is_empty() && !self.data.agents.iter().any(|a| a.id == id) {
                    return Err("Agent unavailable.".into());
                }
                self.tab = Tab::Agents;
                self.data.current.clear();
                self.data.project.clear();
                self.panel.agent_page = id;
                self.go(View::Agents);
                self.restore_selected_workspace(false);
            }
            AgentDetails(id) => {
                if !self.showing_agents() || self.panel.agent_page != id {
                    return Err("Open this agent first.".into());
                }
                if !self.panel.expanded_agents.remove(&id) {
                    self.panel.expanded_agents.insert(id);
                }
            }
            AgentHistory(id) => {
                if !self.showing_agents() || self.panel.agent_page != id {
                    return Err("Open this agent first.".into());
                }
                let count = self.panel.history_limit.entry(id.clone()).or_insert(24);
                let first = *count;
                *count = count.saturating_add(24);
                if let Some(next) = self.nav_entries(true, &id).get(first) {
                    self.focus_field(&format!("#run-history/{}", next.id));
                }
            }
            AgentPause(agent, run) => {
                if !self.showing_agents()
                    || self.panel.agent_page != agent
                    || !self
                        .data
                        .chats
                        .iter()
                        .any(|c| c.id == run && c.agent == agent && !c.archived)
                {
                    return Err("Open the active run.".into());
                }
                let job = self.jobs.get(&run).ok_or("This run ended.")?;
                job.paused.fetch_xor(true, Ordering::AcqRel);
            }
            FoldAgent(id) => {
                let keys = &mut self.data.ext.folded_agents;
                if keys.contains(&id) {
                    keys.retain(|k| k != &id)
                } else {
                    keys.push(id)
                }
            }
            Eval(cmd) => self.evaluation(&cmd, cx)?,
            ResetBrand => {
                self.data.brand = "Koala".into();
                self.data.ext.logo.clear();
                self.put("brand", "Koala");
            }
            StartDictation => {
                self.open(Modal::Agent, String::new());
                self.put("instructions", "");
                self.dictate("instructions".into(), cx)?;
            }
            CloseReflection => self.close_reflection()?,
            ShowSourceFolder => {
                let path = self.source_folder()?;
                cx.reveal_path(&path);
                return Ok(());
            }
            Reflection => {
                self.check_reflection()?;
                let req = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Open Koala source".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(mut paths))) = req.await
                        && let Some(path) = paths.pop()
                    {
                        let _ = this.update(cx, |app, cx| {
                            if let Err(e) = app.open_reflection(path) {
                                app.error = e;
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Benchmark => {
                if let Some(stop) = &self.panel.bench_stop {
                    stop.store(true, Ordering::Relaxed);
                    return Ok(());
                }
                let (engine, server, model) = (
                    self.get("backend").to_owned(),
                    if self.get("bench_url") == self.data.server {
                        self.data.selected_server()?
                    } else {
                        self.data.server_ref("", self.get("bench_url"))?
                    },
                    self.get("bench_model").to_owned(),
                );
                let stop = Cancel::default();
                self.panel.bench_stop = Some(stop.clone());
                self.panel.bench_task = 1;
                let (tx, rx) = async_channel::unbounded();
                std::thread::spawn(move || {
                    let result = engine::benchmark(&engine, &server, &model, &stop, |step| {
                        let _ = tx.send_blocking(Ok(json!(step)));
                    })
                    .map(|mut report| {
                        if engine == "Ollama"
                            && !stop.load(Ordering::Relaxed)
                            && let Ok(stats) = engine::stats(&server, &model)
                        {
                            report["memoryBytes"] = json!(stats["size"].as_u64());
                        }
                        report
                    });
                    let _ = tx.send_blocking(result);
                });
                cx.spawn(async move |this, cx| {
                    loop {
                        let v = rx
                            .recv()
                            .await
                            .unwrap_or_else(|_| Err("Benchmark stopped.".into()));
                        let done = !v.as_ref().is_ok_and(Value::is_number);
                        let _ = this.update(cx, |s, cx| {
                            if !done {
                                if let Ok(n) = v {
                                    s.panel.bench_task = n.as_u64().unwrap_or(1) as usize;
                                }
                            } else if s
                                .panel
                                .bench_stop
                                .take()
                                .is_some_and(|c| !c.load(Ordering::Relaxed))
                            {
                                match v {
                                    Ok(report) => {
                                        if let Some(engine) = report["engine"].as_str() {
                                            s.data
                                                .ext
                                                .benchmarks
                                                .insert(engine.to_string(), report);
                                            s.persist();
                                        }
                                    }
                                    Err(e) => s.error = e,
                                }
                            }
                            cx.notify();
                        });
                        if done {
                            break;
                        }
                    }
                })
                .detach();
            }
            MoreActivity => self.more_unread(),
            MarkRead(id) => self.read_and_focus(Some(&id))?,
            MarkAll => self.read_and_focus(None)?,
            PriorRecord(key, i) => {
                let rev = self
                    .data
                    .ext
                    .history
                    .get(i)
                    .filter(|r| r.owner == key)
                    .ok_or("Revision unavailable.")?
                    .clone();
                self.operation(Show(Layer::Context, key), cx)?;
                self.put("ext_name", rev.key);
                self.put("ext_text", rev.text);
            }
            EditContexts => self.open_agent_contexts()?,
            SaveAccess => self.save_access()?,
            PreviewAccess => self.preview_access()?,
            ImportContexts => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Import context backup".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first()
                    {
                        let bytes = std::fs::metadata(path)
                            .ok()
                            .filter(|m| m.is_file() && m.len() <= 32 * 1024 * 1024)
                            .and_then(|_| std::fs::read(path).ok());
                        let _ = this.update(cx, |s, cx| {
                            match bytes
                                .as_deref()
                                .ok_or_else(|| "Choose a context backup up to 32 MB.".to_owned())
                                .and_then(|b| s.data.import_contexts(b))
                            {
                                Ok(()) => {
                                    s.panel.section = "Records".into();
                                    s.load_context("");
                                    s.load_access(s.get("access_agent").to_owned());
                                    s.persist();
                                }
                                Err(e) => s.error = e,
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            TreeFile(action) => self.tree_file(&action, cx)?,
            FamilyReview(action) => self.family_review(action)?,
            ContextEdit(action) => self.edit_record(action)?,
            Backup => {
                let data=serde_json::to_vec_pretty(&json!({"contexts":self.data.ext.contexts,"proofs":self.data.ext.family_reviews,"history":self.data.ext.history.iter().filter(|h|self.data.ext.contexts.iter().any(|c|c.id==h.owner)).collect::<Vec<_>>()})).map_err(|e|e.to_string())?;
                let dir = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let picker = cx.prompt_for_new_path(&dir, Some("contexts.json"));
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(p))) = picker.await
                        && let Err(e) = atomic_write(&p, &data)
                    {
                        let _ = this.update(cx, |s, cx| {
                            s.error = e;
                            cx.notify()
                        });
                    }
                })
                .detach();
            }
            ResearchTools => self.add_research_tools()?,
            DismissFailure(id) => {
                let c = self
                    .data
                    .chat()
                    .filter(|c| c.id == id && !c.error.is_empty())
                    .ok_or("The error changed.")?;
                self.panel.hidden_error = Some((id, c.events.len(), c.error.clone()));
            }
            CopyFailure(id, source, error) => {
                let c = self
                    .data
                    .chats
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("The chat changed.")?;
                let index = match source {
                    ErrorSource::Message(turn, time)
                        if self.data.current == id
                            && c.messages.get(turn).is_some_and(|m| {
                                m.role == "assistant"
                                    && m.incomplete
                                    && m.time == time
                                    && !error.is_empty()
                                    && m.saved_error == error
                            }) =>
                    {
                        None
                    }
                    ErrorSource::Banner(i)
                        if self.data.current == id
                            && !error.is_empty()
                            && c.error == error
                            && c.failure_index() == i =>
                    {
                        i
                    }
                    ErrorSource::Record(i)
                        if self
                            .panel
                            .error_detail
                            .as_ref()
                            .is_some_and(|(owner, idx, _)| owner == &id && *idx == i)
                            && c.error_at(i) == Some(&error) =>
                    {
                        Some(i)
                    }
                    _ => return Err("The error changed.".into()),
                };
                cx.write_to_clipboard(ClipboardItem::new_string(c.error_copy(index, &error)));
                self.panel.copied_failure =
                    Some((id, source, Instant::now() + Duration::from_secs(2)));
            }
            ShowSavedFailure(id, turn, index) => {
                let c = self
                    .data
                    .chat()
                    .filter(|c| c.id == id && !self.jobs.contains_key(&id))
                    .ok_or("The chat changed.")?;
                if c.messages.get(turn).and_then(|m| c.saved_failure_index(m)) != Some(index) {
                    return Err("The error changed.".into());
                }
                self.operation(Show(Layer::Flow, id), cx)?;
                self.put("ext_direct_error", "true");
                self.put("ext_failure_turn", turn.to_string());
                self.operation(Detail(index, "error".into()), cx)?;
            }
            ShowFailure(id, response) => {
                let c = self
                    .data
                    .chat()
                    .filter(|c| c.id == id && !self.jobs.contains_key(&id))
                    .ok_or("The chat changed.")?;
                let index = if response {
                    c.failed_response()
                } else {
                    c.failure_index()
                }
                .ok_or("The error changed.")?;
                self.operation(Show(Layer::Flow, id), cx)?;
                self.editor = Default::default();
                self.put("ext_direct_error", "true");
                self.operation(
                    Detail(index, if response { "response" } else { "error" }.into()),
                    cx,
                )?;
            }
            Detail(i, k) => {
                self.panel.error_detail = if k == "error" {
                    self.data
                        .chats
                        .iter()
                        .find(|c| c.id == key)
                        .and_then(|c| c.failure_record(i))
                        .map(|r| (key.clone(), i, r))
                } else {
                    None
                };
                self.panel.model_stream = if k == "stream" {
                    if self.panel.overlay != Some(Layer::Flow) {
                        return Err("Open Requests and responses first.".into());
                    }
                    let event = self
                        .data
                        .chats
                        .iter()
                        .find(|c| c.id == key)
                        .and_then(|c| c.events.get(i))
                        .ok_or("Model stream unavailable.")?;
                    Some(crate::stream_record::Pages::read(
                        &key,
                        i,
                        &event["modelStream"],
                    )?)
                } else {
                    None
                };
                self.editor = Default::default();
                self.keyboard_action.borrow_mut().take();
                self.put("ext_stream_field", "");
                let page = if k == "stream" {
                    self.panel
                        .stream_search
                        .as_ref()
                        .filter(|s| s.matches(&key, self.get("ext_query")))
                        .and_then(|s| s.page(i))
                        .unwrap_or(0)
                } else {
                    0
                };
                self.put("ext_match", page.to_string());
                self.put("ext_index", i.to_string());
                self.panel.reveal_failure.set(k == "error");
                if k == "error" {
                    // Discard the previous document before keyboard focus moves
                    // to this one. The next render registers only visible text.
                    *self.panel.reading.get_mut() = Default::default();
                    self.focus_field("#reading");
                }
                self.put("ext_detail", k);
            }
            SaveTree => self.save_tree(&key)?,
            FocusPerson(id) => {
                self.panel.overlay_scroll = ScrollHandle::new();
                self.put("ext_person", id);
                self.put("ext_tab", "Tree");
            }
            ConfirmRecord(ref id) | ReviewCitation(ref id, _) => {
                if self.panel.overlay != Some(Layer::Tree) {
                    return Err("Open the family tree to review evidence.".into());
                }
                let growth = crate::tree_preview::Growth::before(&self.data, &key);
                let lib = self.data.ext.families.get_mut(&key).ok_or("No records.")?;
                if let ReviewCitation(_, ref decision) = o {
                    lib.decide(id, decision)?
                } else {
                    lib.review(id)?;
                }
                self.data.ext.evals.review_links(&key, lib);
                growth.finish(&mut self.data);
                if self.data.paused_until <= now() {
                    for a in &self.data.agents {
                        if a.settings.policy.update_preview
                            && !a.settings.policy.private_tree
                            && a.settings.policy.upstream.contains(&key)
                            && !self.data.ext.queue.contains(&a.id)
                        {
                            self.data.ext.queue.push(a.id.clone());
                        }
                    }
                }
            }
            Dictate(k) => self.dictate(k, cx)?,
            ToolFiles(folder) => {
                if self.panel.overlay != Some(Layer::Script) {
                    return Err("Open the tool editor.".into());
                }
                self.check_tool_revision()?;
                let tool = self
                    .data
                    .ext
                    .catalog
                    .iter()
                    .find(|d| d.id == key)
                    .ok_or("Save this tool first.")?;
                if self.get("ext_directory") != tool.directory
                    || self.get("ext_command") != tool.command
                    || self.get("ext_arguments") != tool.arguments.join("\n")
                {
                    return Err("Save the tool paths first.".into());
                }
                if folder {
                    python_tools::open_editor(&tool.output_folder()?)?;
                } else {
                    let files = tool.script_paths();
                    if files.is_empty() || files != self.panel.script_paths {
                        return Err("The tool files changed. Reopen the editor.".into());
                    }
                    for file in files {
                        python_tools::open_editor(&file)?;
                    }
                }
            }
            OpenMarkdown(owner, i) => {
                if self.panel.overlay != Some(Layer::Flow) || key != owner {
                    return Err("Reopen the original run.".into());
                }
                let event = self
                    .data
                    .chats
                    .iter()
                    .find(|c| c.id == owner)
                    .and_then(|c| c.events.get(i))
                    .ok_or("Result unavailable.")?;
                let tool = self
                    .data
                    .ext
                    .catalog
                    .iter()
                    .find(|d| d.id == event["action"]["tool"])
                    .ok_or("Tool unavailable.")?;
                python_tools::open_editor(&tool.markdown_result(event)?)?;
            }
            ChooseOutputFolder => {
                if !matches!(self.panel.overlay, Some(Layer::Python | Layer::Script))
                    || self.get("ext_template") != python_tools::MARKDOWN
                {
                    return Ok(());
                }
                let prompt = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choose output folder".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = prompt.await
                        && let Some(folder) = paths.first()
                    {
                        let _ = this.update(cx, |app, cx| {
                            if matches!(app.panel.overlay, Some(Layer::Python | Layer::Script))
                                && app.panel.key == key
                                && app.get("ext_template") == python_tools::MARKDOWN
                            {
                                app.put("ext_directory", folder.to_string_lossy());
                                app.focus_field("ext_directory");
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
            Dropdown(k) => {
                if self.model_selector_disabled(&k) {
                    return Ok(());
                }
                if self.panel.dropdown == k {
                    if !self.dismiss_row_menu(false) {
                        self.panel.dropdown.clear();
                    }
                } else {
                    if k.starts_with("project/") || k.starts_with("agent/") {
                        self.focus_field("#row-menu-active");
                    }
                    if !k.starts_with("project/") && !k.starts_with("agent/") {
                        self.panel.picker.get_mut().take();
                        self.panel.picker_start.get_mut().take();
                        self.focus_field(&format!("#combo/{k}"));
                    }
                    self.panel.row_choice = self.first_menu_item(&k);
                    self.panel.dropdown = k;
                }
            }
            DecideContext(run, proposal, approve) => {
                if self.jobs.contains_key(&run) {
                    return Err("Wait for the run to finish.".into());
                }
                self.data.decide_context(&run, &proposal, approve)?;
                if approve {
                    let current = self.get("record_picker").to_owned();
                    self.load_context(&current);
                }
                self.persist();
            }
            Section(k) => {
                if self.modal == Some(Modal::Project) && k == "Manage connections" {
                    self.editor = Editor::default();
                    self.panel.grant_scroll[0] = ScrollHandle::new();
                }
                if self.view == View::Tools
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && matches!(k.as_str(), "Tools" | "Groups")
                {
                    self.panel.page_scroll = ScrollHandle::new();
                    self.focus_field(&format!("#tool-tab/{k}"));
                }
                if self.view == View::Contexts {
                    self.put("record_confirm", "");
                    self.editor = Editor::default();
                }
                self.panel.section = k;
                if self.view == View::Contexts {
                    self.prepare_drafts()
                }
                self.panel.dropdown.clear();
                self.panel.sheet_scroll = ScrollHandle::new();
                self.panel.overlay_scroll = ScrollHandle::new();
            }
            Widen if self.panel.overlay.is_some() => {
                self.panel.wide_overlay = self.panel.max_overlay || !self.panel.wide_overlay;
                self.panel.max_overlay = false;
                self.focus_field("#editor-width");
            }
            Expand if self.panel.overlay.is_some() => {
                self.panel.max_overlay = !self.panel.max_overlay;
                if self.panel.max_overlay && self.panel.overlay == Some(Layer::Flow) {
                    self.request_panel_screen();
                }
                self.focus_field("#editor-maximize");
            }
            Widen => {
                self.panel.wide_editor = self.panel.max || !self.panel.wide_editor;
                self.panel.max = false;
                self.focus_field("#editor-width");
            }
            Expand => {
                self.panel.max = !self.panel.max;
                self.focus_field("#editor-maximize");
            }
            Full => {
                self.panel.full = !self.panel.full;
                if self.panel.full {
                    self.request_panel_screen();
                }
                self.focus_field("#workspace-size");
            }
            ProjectPath(cmd) => self.path_action(cmd, cx)?,
            MailSettings(provider, account) => self.open_mail_settings(&provider, &account)?,
            MailConnect(oauth) => self.begin_sign_in(oauth, cx)?,
            TestMailbox => self.test_mailbox(cx)?,
            MailCancel => {
                self.cancel_sign_in();
                self.refresh_google_client(cx);
            }
            GoogleClient(import) => self.google_client(import, cx)?,
            Show(kind, k) => {
                if kind == Layer::Model {
                    self.pull_server()?;
                }
                self.panel.error_detail = None;
                self.panel.model_stream = None;
                self.panel.stream_search = None;
                self.panel.download = None;
                let run_return = (kind == Layer::Flow
                    && self.panel.overlay == Some(Layer::Inspect)
                    && self.panel.key == k)
                    .then(|| {
                        (
                            self.get("ext_tab").to_owned(),
                            self.get("ext_format").to_owned(),
                        )
                    });
                self.clear_passwords();
                let preserve_mail =
                    kind == Layer::Inbox && self.mail_detail() && self.get("mail_id") == k;
                self.form.retain(|k, _| {
                    preserve_mail
                        && matches!(
                            k.as_str(),
                            "ext_email" | "ext_host" | "ext_oauth" | "ext_region" | "ext_authorize"
                        )
                        || !k.starts_with("ext_") && !k.starts_with("member/")
                });
                self.panel.max_overlay = false;
                self.panel.wide_overlay = false;
                self.panel.overlay_scroll = ScrollHandle::new();
                self.panel.public_copy = None;
                if kind == Layer::Publishing {
                    let (copy, _, _) = self.data.review(&k)?;
                    self.panel.public_copy = Some(copy);
                }
                self.panel.inbox_request = None;
                self.panel.overlay = Some(kind);
                self.panel.key = if k.is_empty() { id() } else { k };
                self.panel.message = Value::Null;
                self.panel.list = Value::Null;
                self.panel.notice.clear();
                self.editor = Editor::default();
                self.menu = false;
                let key = self.panel.key.clone();
                match kind {
                    Layer::Script | Layer::Python => {
                        let version = self
                            .data
                            .ext
                            .catalog
                            .iter()
                            .find(|d| d.id == key)
                            .map(Definition::revision)
                            .unwrap_or_default();
                        if kind == Layer::Python && version.is_empty() {
                            self.put("ext_template", python_tools::BLANK);
                        }
                        self.put("ext_revision", version);
                        let d = self
                            .data
                            .ext
                            .catalog
                            .iter()
                            .find(|d| d.id == key)
                            .cloned()
                            .unwrap_or(Definition {
                                input_type: if kind == Layer::Script {
                                    "none".into()
                                } else {
                                    String::new()
                                },
                                seconds: 30,
                                ..Default::default()
                            });
                        self.panel.script_paths = d.script_paths();
                        if !d.id.is_empty() {
                            self.put("ext_template", d.template);
                        }
                        for (k, v) in [
                            ("ext_summary", d.summary),
                            ("ext_name", d.name),
                            ("ext_description", d.description),
                            ("ext_command", d.command),
                            ("ext_python", d.python),
                            ("ext_input_type", d.input_type),
                            ("ext_arguments", d.arguments.join("\n")),
                            ("ext_directory", d.directory),
                            ("ext_timeout", d.seconds.to_string()),
                            ("ext_enabled", d.enabled.to_string()),
                        ] {
                            self.put(k, v);
                        }
                        self.focus_field("ext_name");
                    }
                    Layer::Group => {
                        if let Some(g) = self.data.ext.groups.iter().find(|d| d.id == key).cloned()
                        {
                            self.put("ext_revision", g.revision());
                            self.put("ext_name", g.name);
                            for t in g.tools {
                                self.put(&format!("member/{t}"), "true");
                            }
                        }
                        self.focus_field("ext_name");
                    }
                    Layer::Context => {
                        if let Some(c) =
                            self.data.ext.contexts.iter().find(|c| c.id == key).cloned()
                        {
                            self.put("ext_name", c.name);
                            self.put("ext_revision", c.revision.to_string());
                            self.put("ext_text", c.text);
                        }
                        self.focus_field("ext_name");
                    }
                    Layer::Inbox => {
                        self.panel.inbox_scroll = ScrollHandle::new();
                        self.panel.mail_folders = Value::Null;
                        self.panel.mail_cursor = mail::Cursor::default();
                        self.put("ext_mailbox", "INBOX");
                        self.focus_field("ext_query");
                        if !cfg!(any(test, feature = "snapshots")) {
                            self.operation(Mail(String::new(), 0), cx)?;
                        }
                    }
                    Layer::OpenPath | Layer::File | Layer::NewFolder | Layer::Model => {
                        self.focus_field("ext_name")
                    }
                    Layer::RetryRun => {
                        self.put("ext_feedback", "");
                        self.focus_field("ext_feedback");
                    }
                    Layer::InspectionReport => {
                        let page = self.scoped_page(&key).ok_or("Page unavailable.")?.clone();
                        if !cfg!(any(test, feature = "snapshots")) {
                            self.background(cx, move || {
                                platform::asset_report(&page.html, None, None, &page.assets)
                                    .map(|v| Done::Report(key, page.revision(), v))
                            });
                        }
                    }
                    Layer::ArchiveMemory => {
                        self.put("ext_archive_text", self.data.ext.legacy_memory.clone())
                    }
                    Layer::ScopePreview => {
                        if let Some(c) = self
                            .data
                            .chat()
                            .filter(|c| c.project == key && c.agent.is_empty() && !c.archived)
                        {
                            self.put("ext_chat", c.id.clone());
                        }
                        self.put("ext_mode", "Next request");
                    }
                    Layer::Flow => {
                        if let Some((tab, mode)) = run_return {
                            self.put("ext_return_run", "true");
                            self.put("ext_return_tab", tab);
                            self.put("ext_return_format", mode);
                        }
                        let mode = match self.data.inspection_mode.as_str() {
                            "Formatted" => "Formatted",
                            "Raw JSON" => "Raw JSON",
                            _ => "Flow",
                        };
                        self.put("ext_format", mode);
                        self.put("ext_lines", self.data.show_json_lines.to_string());
                    }
                    Layer::Tree => self.load_tree(&key),
                    Layer::Inspect => {
                        self.put("ext_read_sources", "false");
                        self.put(
                            "ext_format",
                            if self.data.inspection_mode == "Raw JSON" {
                                "Raw JSON"
                            } else {
                                "Formatted"
                            },
                        );
                        self.put("ext_lines", self.data.show_json_lines.to_string());
                    }
                    Layer::Library => {
                        self.load_evidence(&key, String::new(), cx);
                        self.panel.section.clear();
                        self.focus_field("ext_query")
                    }
                    _ => {}
                }
            }
            Commit if self.removing_tool() => return Ok(()),
            Commit => {
                if self.panel.busy {
                    return Err("Wait for the current operation.".into());
                }
                let name = self.get("ext_name").trim().to_string();
                let kind = self.panel.overlay.ok_or("Editor closed.")?;
                if name.is_empty()
                    && !matches!(
                        kind,
                        Layer::ImportHistory
                            | Layer::NewDraft
                            | Layer::Records
                            | Layer::Runs
                            | Layer::RetryRun
                            | Layer::Inbox
                            | Layer::Enabled
                            | Layer::Library
                            | Layer::Inspect
                    )
                {
                    return Err("Enter a name.".into());
                }
                match kind {
                    Layer::ImportHistory => self.accept_history()?,
                    Layer::NewDraft => {
                        let i = self
                            .get("ext_index")
                            .parse::<usize>()
                            .map_err(|_| "Missing draft.")?;
                        let (folder, path, directory) = self.data.create_draft(&key, i)?;
                        if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) {
                            let content = c.events[i]["action"]["content"]
                                .as_str()
                                .unwrap_or_default();
                            c.edits.push(changes::Saved::capture(i, "", content, true));
                            self.dirty = true;
                        }
                        self.panel.overlay = None;
                        if directory {
                            return self.action(Browse(folder, path), cx);
                        }
                        let parent = std::path::Path::new(&path)
                            .parent()
                            .and_then(|p| p.to_str())
                            .unwrap_or_default()
                            .to_owned();
                        self.action(Browse(folder.clone(), parent), cx)?;
                        self.action(Edit(folder, path), cx)?;
                        return Ok(());
                    }
                    Layer::OpenPath => {
                        let path = PathBuf::from(name);
                        if !path.is_absolute() {
                            return Err("Enter an absolute file path.".into());
                        }
                        self.open_one(&path)?;
                        self.panel.overlay = None;
                        return Ok(());
                    }
                    Layer::Records | Layer::Runs => {
                        let archived = self.yes("ext_archived");
                        let selected = self.selected("ext_record/");
                        let indices: Vec<_> = self
                            .data
                            .chats
                            .iter()
                            .enumerate()
                            .filter_map(|(i, c)| {
                                (c.in_history(kind, &key, archived) && selected.contains(&c.id))
                                    .then_some(i)
                            })
                            .collect();
                        self.change_history(&indices, !archived)?;
                        self.panel.overlay = Some(kind);
                        self.panel.key = key;
                        self.form.retain(|k, _| !k.starts_with("ext_record/"));
                        self.put("ext_archived", archived.to_string());
                        self.focus_field(&format!("#history/{archived}"));
                        return Ok(());
                    }
                    Layer::RetryRun => {
                        let text = self.get("ext_feedback").to_owned();
                        let agent = self.data.retry_agent(&key, &text)?;
                        self.attempt(
                            &agent,
                            true,
                            Some((key.clone(), text)),
                            Trigger::Standard,
                            cx,
                        )?;
                    }
                    Layer::Python if self.get("ext_revision").is_empty() => {
                        self.check_tool_revision()?;
                        if !self.recovery.failure.is_empty() {
                            return Err("Resolve the workspace save error first.".into());
                        }
                        let template = self.get("ext_template").to_owned();
                        let output = self.get("ext_directory").to_owned();
                        let key = self.data.new_tool_id(&name);
                        let path = self
                            .profile
                            .as_ref()
                            .ok_or("No workspace.")?
                            .create_script(&mut self.data, &key, &name, &template, &output)?;
                        self.select_created_tool(&key);
                        self.panel.overlay = None;
                        self.editor = Editor::default();
                        if let Err(reason) = python_tools::open_editor(&path) {
                            return Err(format!("Script saved. {reason}"));
                        }
                        return Ok(());
                    }
                    Layer::Script | Layer::Python => {
                        self.check_tool_revision()?;
                        let key = if self.get("ext_revision").is_empty() {
                            self.data.new_tool_id(&name)
                        } else {
                            key
                        };
                        let old = self.data.ext.catalog.iter().find(|d| d.id == key);
                        let identity = tool_settings::Identity::read(
                            &name,
                            self.get("ext_summary"),
                            self.get("ext_description"),
                            old.map(|d| d.summary.as_str()).unwrap_or_default(),
                        )?;
                        // Do not re-split a saved argument containing a newline
                        // or drop an empty argument when only the name changes.
                        let raw = self.get("ext_arguments");
                        let arguments =
                            if let Some(d) = old.filter(|d| d.arguments.join("\n") == raw) {
                                d.arguments.clone()
                            } else if raw.is_empty() {
                                Vec::new()
                            } else {
                                raw.replace("\r\n", "\n")
                                    .split('\n')
                                    .map(str::to_owned)
                                    .collect()
                            };
                        let path = |field: &str, saved: Option<&str>| {
                            let value = self.get(field);
                            if saved == Some(value) {
                                value.to_owned()
                            } else {
                                value.trim().to_owned()
                            }
                        };
                        let command = path("ext_command", old.map(|d| d.command.as_str()));
                        let mut directory =
                            path("ext_directory", old.map(|d| d.directory.as_str()));
                        if directory == "~" {
                            directory = "~/".into();
                        }
                        if directory.starts_with("~/") {
                            directory = crate::project_paths::endpoint_path(
                                &directory,
                                std::env::home_dir().as_deref(),
                            )?
                            .into_os_string()
                            .into_string()
                            .map_err(|_| "Choose a UTF-8 working directory.")?;
                        }
                        let mut tool = Definition {
                            template: old
                                .filter(|d| d.command == command && d.arguments == arguments)
                                .map(|d| d.template.clone())
                                .unwrap_or_default(),
                            summary: identity.summary,
                            id: key.clone(),
                            name: identity.name,
                            description: identity.description,
                            command,
                            python: self.get("ext_python").into(),
                            input_type: self.get("ext_input_type").into(),
                            arguments,
                            directory,
                            seconds: self
                                .get("ext_timeout")
                                .parse()
                                .map_err(|_| "Check the time limit.")?,
                            enabled: self.yes("ext_enabled"),
                            archived: false,
                        };
                        tool.validate_launch()?;
                        if !tool.python.is_empty() {
                            tool.command.clear();
                            tool.arguments.clear();
                        }
                        if let Some(v) = self.data.ext.catalog.iter_mut().find(|d| d.id == key) {
                            *v = tool
                        } else {
                            self.data.ext.catalog.push(tool);
                            self.select_created_tool(&key);
                        }
                    }
                    Layer::Group => {
                        if self.yes("ext_remove_group") {
                            return Err("Choose Delete group or Close.".into());
                        }
                        self.data.check_group(&key, self.get("ext_revision"))?;
                        if name.chars().count() > 80 {
                            return Err("Use up to 80 characters for a group name.".into());
                        }
                        if self
                            .data
                            .ext
                            .groups
                            .iter()
                            .any(|g| g.id != key && g.name.to_lowercase() == name.to_lowercase())
                        {
                            return Err("A group with this name already exists.".into());
                        }
                        let chosen = self.selected("member/");
                        if !(1..=16).contains(&chosen.len()) {
                            return Err("Select 1 to 16 tools.".into());
                        }
                        let tools = self
                            .data
                            .definitions()
                            .into_iter()
                            .filter_map(|(id, _, _)| chosen.contains(&id).then_some(id))
                            .collect::<Vec<_>>();
                        if tools.len() != chosen.len() {
                            return Err("A selected tool is unavailable.".into());
                        }
                        let group = Group {
                            id: key.clone(),
                            name,
                            tools,
                        };
                        self.data.ext.default_groups = false;
                        if let Some(v) = self.data.ext.groups.iter_mut().find(|d| d.id == key) {
                            *v = group
                        } else {
                            self.data.ext.groups.push(group)
                        }
                    }
                    Layer::Context => {
                        let text = self.get("ext_text").to_string();
                        let revision = self.get("ext_revision").parse::<u64>().ok();
                        if text.len() > 128 * 1024
                            || name.len() > 512
                            || name.chars().any(char::is_control)
                        {
                            return Err("Check the context name and text length.".into());
                        }
                        if self.data.ext.contexts.iter().any(|c| {
                            c.id != key && !c.archived && c.name.eq_ignore_ascii_case(&name)
                        }) {
                            return Err("Choose a unique context name.".into());
                        }
                        if let Some(v) = self.data.ext.contexts.iter_mut().find(|c| c.id == key) {
                            if v.archived || revision != Some(v.revision) {
                                return Err("Context changed. Reopen the current record.".into());
                            }
                            if !v.kind.is_empty() {
                                return Err("Use Records to edit this context.".into());
                            }
                            self.data.ext.history.push(v.replace(text, Some(name))?);
                            self.data.queue_context(&key, "", None);
                        } else {
                            self.data.ext.contexts.push(ContextRecord {
                                id: key,
                                name,
                                text,
                                revision: 1,
                                saved: now(),
                                ..Default::default()
                            })
                        }
                        let current = self.get("record_picker").to_owned();
                        self.load_context(&current);
                    }
                    Layer::Model => return self.download(name, cx),
                    Layer::File | Layer::NewFolder => {
                        if !matches!(
                            std::path::Path::new(&name)
                                .components()
                                .collect::<Vec<_>>()
                                .as_slice(),
                            [std::path::Component::Normal(_)]
                        ) {
                            return Err("Enter a single name.".into());
                        }
                        let c = self
                            .data
                            .connections
                            .iter()
                            .find(|c| c.id == self.folder && c.writable)
                            .ok_or("Select a writable folder.")?;
                        let candidate = crate::paths::child(&self.path, &name);
                        if kind == Layer::NewFolder {
                            c.create_folder(&candidate, None)?;
                            self.files = c.list(&self.path)?;
                            self.panel.overlay = None;
                            return Ok(());
                        }
                        let path = c.new_file(&candidate)?;
                        std::fs::OpenOptions::new()
                            .create_new(true)
                            .write(true)
                            .open(&path)
                            .map_err(|e| e.to_string())?;
                        self.files = c.list(&self.path)?;
                        self.file = candidate;
                        self.track_file();
                        self.original.clear();
                        self.put("source", "");
                    }
                    _ => {}
                }
                self.panel.overlay = None;
                self.editor = Editor::default();
                self.persist();
            }
            ApplyGroup(k) => {
                let g = self
                    .data
                    .ext
                    .groups
                    .iter()
                    .find(|d| d.id == k)
                    .ok_or("Tool group unavailable.")?
                    .clone();
                if g.tools.is_empty() || g.tools.iter().any(|t| !self.data.available(t)) {
                    return Err(
                        "A tool in this group is unavailable. Edit the group or enable the tool."
                            .into(),
                    );
                }
                let added = g
                    .tools
                    .iter()
                    .filter(|t| self.data.available(t) && !self.yes(&format!("tool/{t}")))
                    .collect::<Vec<_>>();
                if self.selected("tool/").len() + added.len() > agent_form::TOOL_LIMIT {
                    return Err("Choose up to sixteen tools.".into());
                }
                for t in added {
                    self.put(&format!("tool/{t}"), "true");
                }
            }
            ArchiveItem => {
                match self.panel.overlay {
                    Some(Layer::Script | Layer::Python) => {
                        self.check_tool_revision()?;
                        if !self.yes("ext_remove_tool") {
                            self.put("ext_remove_tool", "true");
                            self.focus_field("#cancel-removal");
                            return Ok(());
                        }
                        if self.data.chats.iter().any(|c| {
                            self.jobs.contains_key(&c.id)
                                && (self
                                    .data
                                    .agents
                                    .iter()
                                    .any(|a| a.id == c.agent && a.settings.tools.contains(&key))
                                    || self
                                        .data
                                        .projects
                                        .iter()
                                        .any(|p| p.id == c.project && p.tools.contains(&key)))
                        }) {
                            return Err("Stop the active request first.".into());
                        }
                        if let Some(d) = self.data.ext.catalog.iter_mut().find(|d| d.id == key) {
                            d.archived = true;
                            self.panel.recent_tool_removal = Some(key.clone());
                            self.form.remove(&format!("tool/{key}"));
                            for p in &mut self.data.projects {
                                p.tools.retain(|t| *t != key)
                            }
                            for a in &mut self.data.agents {
                                if a.settings.tools.contains(&key) {
                                    a.settings.tools.retain(|t| *t != key);
                                    crate::removal::pause(a, &mut self.data.ext);
                                }
                            }
                            for g in &mut self.data.ext.groups {
                                if g.tools.contains(&key) {
                                    self.data.ext.default_groups = false;
                                    g.tools.retain(|t| *t != key);
                                }
                            }
                        }
                    }
                    Some(Layer::Group) => {
                        self.data.check_group(&key, self.get("ext_revision"))?;
                        if !self.yes("ext_remove_group") {
                            self.put("ext_remove_group", "true");
                            self.focus_field("#cancel-removal");
                            return Ok(());
                        }
                        self.data.ext.default_groups = false;
                        self.data.ext.groups.retain(|g| g.id != key);
                    }
                    Some(Layer::Context) => {
                        let revision = self.get("ext_revision").parse::<u64>().ok();
                        if let Some(v) = self.data.ext.contexts.iter_mut().find(|v| v.id == key) {
                            if v.archived || revision != Some(v.revision) {
                                return Err("Context changed. Reopen the current record.".into());
                            }
                            if !v.kind.is_empty() {
                                return Err("Use Records to remove this context.".into());
                            }
                            v.archived = true;
                            v.revision =
                                v.revision.checked_add(1).ok_or("Revision limit reached.")?;
                            v.saved = now();
                            for a in &mut self.data.agents {
                                a.settings.policy.context_rights.remove(&key);
                                a.settings.policy.contexts.retain(|k| k != &key)
                            }
                            self.data.prune_context_queue();
                            self.load_context("");
                            self.load_access(self.get("access_agent").to_owned());
                        }
                    }
                    _ => {}
                }
                self.panel.overlay = None;
                if self.view == View::Tools
                    && self.modal.is_none()
                    && self.panel.recent_tool_removal.as_ref() == Some(&key)
                    && self.panel.section != "Groups"
                {
                    self.panel.page_scroll = ScrollHandle::new();
                    self.focus_and_reveal(&format!("#undo-tool/{key}"));
                }
                self.persist();
            }
            UndoTool(k) => {
                let d = self
                    .data
                    .ext
                    .catalog
                    .iter_mut()
                    .find(|d| d.id == k && d.archived)
                    .ok_or("This tool is no longer deleted.")?;
                d.archived = false;
                if self.panel.recent_tool_removal.as_ref() == Some(&k) {
                    self.panel.recent_tool_removal = None;
                }
                if self.view == View::Tools
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && self.panel.section != "Groups"
                {
                    self.focus_and_reveal(&format!("#edit-tool/{k}"));
                }
                self.persist();
            }
            RestoreContext(k) => {
                let c = self
                    .data
                    .ext
                    .contexts
                    .iter()
                    .find(|c| c.id == k && c.archived)
                    .ok_or("Select an archived context.")?;
                if self
                    .data
                    .ext
                    .contexts
                    .iter()
                    .any(|v| !v.archived && v.name.eq_ignore_ascii_case(&c.name))
                {
                    return Err("An active context already uses this name.".into());
                }
                if c.kind == "relationships" {
                    let p = c.linked_people(&self.data.ext.contexts)?;
                    if p.archived {
                        return Err("Restore the people context first.".into());
                    }
                    c.check_endpoints(&self.data.ext.contexts, &context_records::rows(&c.text)?)?;
                }
                if let Some(c) = self.data.ext.contexts.iter_mut().find(|c| c.id == k) {
                    c.revision = c.revision.checked_add(1).ok_or("Revision limit reached.")?;
                    c.archived = false;
                    c.saved = now();
                    self.load_context(&k);
                    self.put(&format!("access_right/{k}/propose"), "false");
                }
                self.persist();
            }
            ReplyGrant(_) | SaveAnswer | UseAnswer | UnlinkAnswer | DraftReply | ReviewReply(_)
            | SendReply => {
                let detail = matches!(o, ReplyGrant(_))
                    && self.mail_detail()
                    && self.panel.overlay.is_none();
                let key = if detail {
                    self.get("mail_id").to_owned()
                } else {
                    key
                };
                if self.panel.busy
                    || self.panel.inbox_request.is_some()
                    || (!detail && self.panel.overlay != Some(Layer::Inbox))
                    || !self.recovery.failure.is_empty()
                {
                    return Err("Finish the pending operation first.".into());
                }
                let account = self
                    .data
                    .ext
                    .mail
                    .iter()
                    .find(|a| {
                        a.id == key
                            && a.project == self.get("project_account")
                            && a.provider == "Zoho"
                            && a.oauth
                    })
                    .ok_or("Select the connected Zoho project.")?
                    .clone();
                let msg = self.panel.message.clone();
                let delivery = zoho::replies::key(&account, &msg);
                if let ReplyGrant(on) = o {
                    let code = on.then(|| self.get("password").to_owned());
                    self.clear_passwords();
                    self.editor = Default::default();
                    self.background(cx, move || {
                        zoho::replies::authorize(&account, code)?;
                        Ok(Done::Permission(key, on))
                    });
                } else {
                    if !self.data.ext.reply_accounts.contains(&key)
                        || self.get("ext_mailbox") != "INBOX"
                        || !zoho::replies::eligible(&msg)
                        || self.data.ext.deliveries.contains_key(&delivery)
                    {
                        return Err(
                            "Select an unanswered Chat message in the authorized inbox.".into()
                        );
                    }
                    let text = self.get("ext_reply").to_owned();
                    match o {
                        SaveAnswer => {
                            let receipt: Value = serde_json::from_str(self.get("ext_trace"))
                                .map_err(|_| "Draft an answer first.")?;
                            let stamp = self.get("ext_answer_stamp").to_owned();
                            self.data
                                .save_answer(&account, &msg, &text, &stamp, &receipt)?;
                            self.clear_reply();
                            self.persist();
                        }
                        UseAnswer => {
                            if !text.is_empty() {
                                return Err("Clear the current draft first.".into());
                            }
                            let answer = self
                                .data
                                .saved_answer(&account, &msg)
                                .ok_or("The saved answer changed.")?
                                .to_owned();
                            self.clear_reply();
                            self.put(
                                "ext_review",
                                zoho::replies::approval(&account, &msg, &answer),
                            );
                            self.put("ext_reply", answer);
                        }
                        UnlinkAnswer => {
                            if !self
                                .data
                                .ext
                                .saved_answers
                                .get(&delivery)
                                .is_some_and(|link| link.belongs_to(&account.id))
                            {
                                return Err("Reopen the original account.".into());
                            }
                            self.data.ext.saved_answers.remove(&delivery);
                            self.clear_reply();
                            self.persist();
                        }
                        DraftReply => {
                            let server = self.data.selected_server()?;
                            let model = self.data.model.clone();
                            let prompt = zoho::replies::prompt(&msg)?;
                            self.background(cx, move || {
                                engine::evaluate(&server, &model, &prompt)
                                    .map(|v| Done::Draft(account, msg, v))
                            });
                        }
                        ReviewReply(on) => {
                            if on && (text.trim().is_empty() || text.len() > 64000) {
                                return Err("Enter a reply of up to 64 KB.".into());
                            }
                            self.put(
                                "ext_review",
                                if on {
                                    zoho::replies::approval(&account, &msg, &text)
                                } else {
                                    String::new()
                                },
                            );
                            self.editor = Editor::default();
                        }
                        SendReply => {
                            if self.get("ext_review")
                                != zoho::replies::approval(&account, &msg, &text)
                            {
                                return Err("Review the reply before sending.".into());
                            }
                            let root = self.profile.as_ref().ok_or("No workspace.")?.dir.clone();
                            let reviewed = self.data.reviewed_answer(&account, &msg, &text);
                            self.put("ext_review", "");
                            self.background(cx, move || {
                                zoho::replies::send(&root, &account, &msg, &text)
                                    .map(|v| Done::Delivery(delivery, v, reviewed))
                            });
                        }
                        _ => unreachable!(),
                    }
                }
            }
            BackMessages => {
                self.panel.message = Value::Null;
                self.clear_reply();
            }
            AddMessage => {
                if self.panel.overlay != Some(Layer::Inbox)
                    || self.panel.busy
                    || self.panel.inbox_request.is_some()
                    || self.profile.is_none()
                    || self.dirty
                {
                    return Err("Wait for the inbox and workspace to finish saving.".into());
                }
                let project = self.get("project_account").to_string();
                let index = self
                    .data
                    .projects
                    .iter()
                    .position(|p| p.id == project)
                    .ok_or("Project unavailable.")?;
                let previous = self.data.projects[index].context.clone();
                self.data
                    .add_mail_context(&key, &project, &self.panel.message)?;
                self.persist();
                if self.dirty {
                    self.data.projects[index].context = previous;
                    return Err("The message could not be saved.".into());
                }
            }
            Mail(uid, offset) => {
                if self.panel.busy || self.panel.inbox_request.is_some() {
                    return Err("Wait for the mail request.".into());
                }
                let request = std::sync::Arc::new(inbox::Request::new(self, &uid, offset)?);
                let folder = request.folder.clone();
                let query = if offset == 0 {
                    self.get("ext_query").trim().to_owned()
                } else {
                    if self.panel.list["next"].as_u64() != Some(offset as u64)
                        || self.panel.list["folder"] != folder
                    {
                        return Err("Search again.".into());
                    }
                    self.panel.list["query"]
                        .as_str()
                        .unwrap_or_default()
                        .to_owned()
                };
                let generation = self.panel.list["uidValidity"].clone();
                let cursor = if offset == 0 {
                    mail::Cursor::default()
                } else {
                    self.panel.mail_cursor.clone()
                };
                if offset == 0 {
                    if !uid.is_empty()
                        && (self.panel.list["folder"] != folder
                            || !self.panel.list["messages"]
                                .as_array()
                                .is_some_and(|items| items.iter().any(|m| m["id"] == uid)))
                    {
                        return Err("Select a message in this folder.".into());
                    }
                    self.clear_reply();
                    self.panel.message = Value::Null;
                    if uid.is_empty() {
                        self.panel.inbox_scroll = ScrollHandle::new();
                        self.panel.list = Value::Null;
                        self.focus_field("ext_query");
                    }
                }
                let ticket = std::sync::Arc::downgrade(&request);
                self.panel.inbox_request = Some(request);
                self.start_worker(cx, Some(ticket.clone()), move || {
                    let request = ticket.upgrade().ok_or("Inbox closed.")?.as_ref().clone();
                    request.fetch(&query, generation, cursor, |op, input, offset, cursor| {
                        // A close or a switch can happen during folder discovery.
                        if ticket.upgrade().is_none() {
                            return Err("Inbox closed.".into());
                        }
                        mail::access_window(
                            &request.account,
                            op,
                            input,
                            offset,
                            &request.folder,
                            None,
                            cursor,
                        )
                    })
                });
            }
            Disconnect => {
                if !self.mail_detail()
                    || self.panel.overlay.is_some()
                    || self.panel.sign_in.is_some()
                {
                    return Err("Select a mail account.".into());
                }
                let key = self.get("mail_id").to_owned();
                let project = self.get("project_account").to_owned();
                self.detach_mail(&project, Some(&key), mail::remove)?;
                self.clear_reply();
                self.panel.overlay = None;
                self.panel.list = Value::Null;
                self.panel.message = Value::Null;
                self.back_to_connectors();
            }
            Stats => self.refresh_stats(true, cx),
            OpenGenerated(owner, index, folder) => {
                if self.view != View::Files
                    || self.generated_candidate() != Some((owner, index, folder))
                {
                    return Err("The generated file changed. Choose it again.".into());
                }
                self.operation(OpenProgram(index), cx)?;
            }
            OpenProgram(index) => {
                let chat = self.data.chat().ok_or("Select a chat.")?;
                let event = chat.events.get(index).ok_or("Program unavailable.")?;
                let file = self
                    .profile
                    .as_ref()
                    .ok_or("Profile unavailable.")?
                    .program_file(&chat.id, event)?;
                self.go(View::Files);
                self.open_one(&file)?;
            }
            RevealUsed(index) => {
                let path = self.reveal_target(index)?;
                if !cfg!(any(test, feature = "snapshots")) {
                    cx.reveal_path(&path);
                }
            }
            FileChanges(index) => self.open_changes(index),
            CloseChanges => self.close_changes(true),
            ChooseHistory => self.choose_history(cx),
            ExportProgram => {
                if self.panel.overlay != Some(Layer::Program) {
                    return Err("Review the program first.".into());
                }
                let p = self.program()?;
                let filename = p["filename"].as_str().ok_or("Program unavailable.")?;
                let source = p["source"]
                    .as_str()
                    .ok_or("Source unavailable.")?
                    .to_string();
                let dir = std::env::var_os("HOME")
                    .map(PathBuf::from)
                    .unwrap_or_else(std::env::temp_dir);
                let request = cx.prompt_for_new_path(&dir, Some(filename));
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(path))) = request.await
                        && let Err(e) = create_private(&path, source.as_bytes())
                    {
                        let _ = this.update(cx, |s, cx| {
                            s.error = e;
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            Review(index) => {
                let c = self.data.chat().ok_or("Select a chat.")?;
                if c.edits.iter().any(|m| m.event == index) {
                    return Err("Draft already applied.".into());
                }
                let e = c
                    .events
                    .get(index)
                    .filter(|e| {
                        crate::project_files::editor(&e["action"]) && e["result"]["draft"] == true
                    })
                    .ok_or("No draft.")?;
                let scope = self.data.scoped(c)?;
                let id = self
                    .data
                    .folders(&scope)
                    .iter()
                    .find(|f| {
                        f.id == e["action"]["connection"]
                            && f.writable
                            && scope.connections.contains(&f.id)
                            && crate::project_files::authorized(&e["action"], &scope)
                    })
                    .ok_or("Folder no longer authorized.")?
                    .id
                    .clone();
                let path = e["action"]["path"]
                    .as_str()
                    .ok_or("Missing file.")?
                    .to_owned();
                let input = e["action"].clone();
                let can_read = input["tool"] == "project_files"
                    || scope.tools.iter().any(|t| t == "read_file");
                if e["result"]["create"] == true {
                    let directory = e["result"]["directory"] == true;
                    let draft = if directory {
                        changes::folder_request(&input)?;
                        String::new()
                    } else {
                        changes::proposal(&input, "", can_read)?
                    };
                    let run = c.id.clone();
                    self.operation(Show(Layer::NewDraft, run), cx)?;
                    self.put("ext_is_folder", directory.to_string());
                    self.put("ext_draft", draft);
                    self.put("ext_path", path);
                    self.put("ext_index", index.to_string());
                    return Ok(());
                }
                let version = e["result"]["version"].clone();
                if scope.grants.reflection.is_none() {
                    self.reveal_target(index)?;
                }
                if let Some(root) = scope.grants.reflection {
                    let target = crate::reflection::file(&root, &path)?;
                    self.go(View::Files);
                    self.open_one(&target)?;
                    self.panel
                        .tabs
                        .retain(|t| t.absolute.as_ref() != Some(&target));
                } else {
                    self.action(Browse(id.clone(), String::new()), cx)?;
                    self.action(Edit(id, path), cx)?;
                }
                if engine::version(&self.original) != version {
                    return Err("The file has changed since this draft.".into());
                }
                let draft = changes::proposal(&input, &self.original, can_read)?;
                self.panel.approving = Some((self.data.current.clone(), index));
                self.put("changes_page", "0");
                self.put("diff", "true");
                self.put("source", draft);
                self.focus_field("source");
            }
            SwitchFile(index) => {
                let tab = self
                    .panel
                    .tabs
                    .get(index)
                    .cloned()
                    .ok_or("File tab unavailable.")?;
                if let Some(p) = tab.absolute {
                    self.reopen_file(&p)?;
                } else {
                    let parent = std::path::Path::new(&tab.file)
                        .parent()
                        .and_then(|p| p.to_str())
                        .unwrap_or("")
                        .to_string();
                    self.action(Browse(tab.folder.clone(), parent), cx)?;
                    self.action(Edit(tab.folder, tab.file), cx)?;
                }
            }
            CloseFile(index) => {
                if index < self.panel.tabs.len() {
                    let tab = self.panel.tabs.remove(index);
                    if tab.active(self) {
                        self.file.clear();
                        self.original.clear();
                        self.form.remove("source");
                        self.editor = Editor::default();
                    }
                }
            }
            OpenFile => {
                let req = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Open file".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(files))) = req.await
                        && let Some(file) = files.first()
                    {
                        let _ = this.update(cx, |app, cx| {
                            if app.view == View::Files && app.panel.overlay == Some(Layer::OpenPath)
                            {
                                app.put("ext_name", file.to_string_lossy());
                                app.focus_field("ext_name");
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            UploadLogo => {
                let req = cx.prompt_for_paths(PathPromptOptions {
                    files: true,
                    directories: false,
                    multiple: false,
                    prompt: Some("Choose image".into()),
                });
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(files))) = req.await
                        && let Some(file) = files.first()
                    {
                        let bytes = std::fs::read(file).ok().filter(|b| b.len() <= 4_194_304);
                        let _ = this.update(cx, |app, cx| {
                            if let Some(bytes) = bytes
                                && let Some(png) = logo(&bytes)
                            {
                                app.data.ext.logo = png;
                                app.persist();
                            } else {
                                app.error = "Select an image under 4 MiB.".into()
                            }
                            cx.notify();
                        });
                    }
                })
                .detach();
            }
            ClearLogo => self.data.ext.logo.clear(),
        }
        Ok(())
    }
    pub(super) fn background(
        &mut self,
        cx: &mut Context<Self>,
        task: impl FnOnce() -> Result<Done> + std::marker::Send + 'static,
    ) {
        if self.panel.busy {
            return;
        }
        self.panel.busy = true;
        self.start_worker(cx, None, task);
    }
    fn start_worker(
        &mut self,
        cx: &mut Context<Self>,
        inbox: Option<std::sync::Weak<inbox::Request>>,
        task: impl FnOnce() -> Result<Done> + std::marker::Send + 'static,
    ) {
        let (tx, rx) = async_channel::bounded(1);
        std::thread::spawn(move || {
            let _ = tx.send_blocking(task());
        });
        cx.spawn(async move |this, cx| {
            let r = rx
                .recv()
                .await
                .unwrap_or_else(|_| Err("Worker stopped.".into()));
            let _ = this.update(cx, |a, cx| {
                if let Some(request) = &inbox {
                    if !request.upgrade().is_some_and(|r| r.finish(a)) {
                        return;
                    }
                } else {
                    a.panel.busy = false;
                }
                match r {
                    Ok(Done::Published(k, v)) => {
                        a.data.ext.deployments.insert(k, v);
                    }
                    Ok(Done::List(k, offset, v, cursor))
                        if k == a.panel.key
                            && a.panel.overlay == Some(Layer::Inbox)
                            && v["folder"] == a.get("ext_mailbox") =>
                    {
                        if !v["folders"].is_null() {
                            a.panel.mail_folders = v["folders"].clone();
                        }
                        let prior = a.panel.list["messages"].as_array().map_or(0, Vec::len);
                        if let Err(e) = mail::apply_page(&mut a.panel.list, v, offset) {
                            a.error = e;
                        } else {
                            a.panel.mail_cursor = *cursor;
                            if offset > 0
                                && a.panel.list["messages"]
                                    .as_array()
                                    .is_some_and(|m| m.len() > prior)
                            {
                                a.focus_field(&format!("#inbox-message/{prior}"));
                            }
                        }
                    }
                    Ok(Done::Permission(k, on)) if a.data.ext.mail.iter().any(|m| m.id == k) => {
                        if on {
                            a.data.ext.reply_accounts.insert(k.clone());
                        } else {
                            a.data.revoke_automatic(&k);
                            a.data.ext.reply_accounts.remove(&k);
                            a.data
                                .ext
                                .saved_answers
                                .retain(|_, link| !link.belongs_to(&k));
                        }
                        if a.panel.key == k && a.panel.overlay == Some(Layer::Inbox) {
                            a.clear_reply();
                        }
                    }
                    Ok(Done::Delivery(k, v, reviewed)) => a.data.record_delivery(k, v, reviewed),
                    Ok(Done::Draft(account, msg, receipt))
                        if account.id == a.panel.key
                            && a.data.valid_inbox(&account, &msg)
                            && a.get("ext_mailbox") == "INBOX"
                            && a.get("project_account") == account.project
                            && a.panel.overlay == Some(Layer::Inbox)
                            && a.panel.message == msg
                            && a.get("ext_reply").is_empty() =>
                    {
                        a.put(
                            "ext_answer_stamp",
                            zoho::replies::approval(
                                &account,
                                &msg,
                                receipt["answer"].as_str().unwrap_or_default(),
                            ),
                        );
                        a.put("ext_reply", receipt["answer"].as_str().unwrap_or_default());
                        a.put(
                            "ext_trace",
                            serde_json::to_string_pretty(&receipt).unwrap_or_default(),
                        );
                    }
                    Ok(Done::Message(k, folder, v))
                        if k == a.panel.key
                            && a.panel.overlay == Some(Layer::Inbox)
                            && folder == a.get("ext_mailbox") =>
                    {
                        if let Some(account) = a
                            .data
                            .ext
                            .mail
                            .iter()
                            .find(|m| m.id == k && m.provider == "Zoho" && m.oauth)
                            && let Some(p) = a.profile.as_ref()
                        {
                            let delivery = zoho::replies::key(account, &v);
                            if let Some(receipt) = zoho::replies::receipt(&p.dir, &delivery) {
                                a.data.ext.saved_answers.remove(&delivery);
                                a.data.ext.deliveries.insert(delivery, receipt);
                            }
                        }
                        a.panel.overlay_scroll = ScrollHandle::new();
                        a.editor = Default::default();
                        a.panel.message = v
                    }
                    Ok(Done::Report(id, version, data))
                        if a.panel.key == id
                            && a.panel.overlay == Some(Layer::InspectionReport) =>
                    {
                        if a.scoped_page(&id).is_some_and(|p| p.revision() == version) {
                            a.panel.message = data;
                        } else {
                            a.error = "The page changed. Run the inspection again.".into();
                        }
                    }
                    Ok(Done::Judge(id, v)) => a.data.ext.evals.save_judge(id, v),
                    Ok(Done::Comparison(id, v)) => {
                        if let Some(agent) = a.data.agents.iter().find(|agent| agent.id == id)
                            && !a.data.ext.evals.save_results(id, &agent.settings.kind, v)
                        {
                            a.error = "The dataset changed. Run the tests again.".into();
                        }
                    }
                    Err(e) => a.error = e,
                    _ => {}
                }
                a.persist();
                cx.notify();
            });
        })
        .detach();
    }
}
pub(super) enum Done {
    Published(String, Value),
    Report(String, String, Value),
    Judge(String, Value),
    Comparison(String, evals::Trial),
    List(String, usize, Value, Box<mail::Cursor>),
    Permission(String, bool),
    Draft(Account, Value, Value),
    Delivery(String, Value, Option<String>),
    Message(String, String, Value),
}
fn logo(bytes: &[u8]) -> Option<Vec<u8>> {
    let mut reader = image::ImageReader::new(std::io::Cursor::new(bytes))
        .with_guessed_format()
        .ok()?;
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(4096);
    limits.max_image_height = Some(4096);
    reader.limits(limits);
    let mut data = reader
        .decode()
        .ok()?
        .resize_exact(96, 96, image::imageops::FilterType::Lanczos3)
        .to_rgba8()
        .into_vec();
    for pixel in data.as_chunks_mut::<4>().0 {
        pixel.swap(0, 2);
    }
    Some(data)
}

impl Panel {
    // A touch device can have a desktop-sized viewport and no hover.
    // Keep controls available if a hardware keyboard is also in use.
    pub fn show_actions(&self) -> bool {
        self.mobile || self.touch_seen || self.screen_reader
    }
    pub fn terminal_fraction(&self) -> f32 {
        if self.split > 0. { self.split } else { 0.50 }
    }
}
#[derive(Clone)]
pub struct MoveRow {
    pub project: bool,
    pub id: String,
    pub title: String,
}
impl Render for MoveRow {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .p(px(8.))
            .bg(rgb(0xeeeeee))
            .text_color(rgb(0x222222))
            .rounded(px(6.))
            .child(self.title.clone())
    }
}
impl Desktop {
    pub fn program(&self) -> Result<&Value> {
        let i = self
            .panel
            .key
            .parse::<usize>()
            .map_err(|_| "Program unavailable.")?;
        let e = self
            .data
            .chat()
            .and_then(|c| c.events.get(i))
            .ok_or("Select the source chat.")?;
        let p = &e["result"]["program"];
        if e["action"]["tool"] != "code"
            || !crate::fabrication::PROGRAMS
                .iter()
                .any(|(l, f)| p["language"] == *l && p["filename"] == *f)
        {
            return Err("Program unavailable.".into());
        }
        Ok(p)
    }
    pub fn selected_file(&self) -> Result<PathBuf> {
        if self.file.is_empty() || self.view != View::Files {
            return Err("Select a file.".into());
        }
        let file = if self.folder.is_empty() {
            self.panel.single.clone().ok_or("No file selected.")?
        } else {
            let c = self
                .data
                .connections
                .iter()
                .find(|c| c.id == self.folder)
                .ok_or("Choose a connected folder.")?;
            c.checked(&self.file, false)?
        };
        let dir = file
            .parent()
            .and_then(|p| p.to_str())
            .ok_or("Invalid folder.")?;
        if file.canonicalize().ok().as_ref() != Some(&file)
            || self.original != self.get("source")
            || engine::read_editor(
                dir,
                file.file_name()
                    .and_then(|s| s.to_str())
                    .ok_or("Invalid file.")?,
            )? != self.original
        {
            return Err("Save or reopen the file before you continue.".into());
        }
        Ok(file)
    }
    pub fn reopen_file(&mut self, path: &std::path::Path) -> Result<()> {
        if path.canonicalize().ok().as_deref() != Some(path) {
            return Err("This file moved. Open it again.".into());
        }
        self.open_one(path)
    }
    pub fn open_one(&mut self, path: &std::path::Path) -> Result<()> {
        if !self.file.is_empty() && self.get("source") != self.original {
            return Err("Save or discard edits first.".into());
        }
        let target = path.canonicalize().map_err(|e| e.to_string())?;
        let dir = target
            .parent()
            .and_then(|p| p.to_str())
            .ok_or("Invalid folder.")?;
        let file = target
            .file_name()
            .and_then(|f| f.to_str())
            .ok_or("Invalid file name.")?
            .to_owned();
        let source = engine::read_editor(dir, &file)?;
        if !self.local_terminal() {
            self.terminal = None;
        }
        self.folder.clear();
        self.path.clear();
        self.files.clear();
        self.panel.approving = None;
        self.panel.single = Some(target);
        self.file = file;
        self.track_file();
        self.original = source.clone();
        self.put("source", source);
        self.focus_field("source");
        Ok(())
    }
}

#[derive(Clone)]
pub struct FileTab {
    pub folder: String,
    pub file: String,
    absolute: Option<PathBuf>,
}
impl FileTab {
    pub fn option_id(&self, owner: &str) -> String {
        engine::version(&json!([owner, self.folder, self.file, self.absolute]).to_string())
    }
    pub fn labels(tabs: &[Self], data: &Store) -> Vec<String> {
        let paths: Vec<_> = tabs
            .iter()
            .map(|tab| {
                if let Some(path) = &tab.absolute {
                    return path.clone();
                }
                let root = data
                    .connections
                    .iter()
                    .find(|c| c.id == tab.folder)
                    .map(|c| c.name.as_str())
                    .unwrap_or(&tab.folder);
                PathBuf::from(root).join(&tab.file)
            })
            .collect();
        paths
            .iter()
            .enumerate()
            .map(|(index, path)| {
                let mut suffix = PathBuf::new();
                for part in path.iter().rev() {
                    suffix = if suffix.as_os_str().is_empty() {
                        PathBuf::from(part)
                    } else {
                        PathBuf::from(part).join(suffix)
                    };
                    if !paths
                        .iter()
                        .enumerate()
                        .any(|(i, other)| i != index && other.ends_with(&suffix))
                    {
                        return crate::paths::display(&suffix);
                    }
                }
                format!("{} ({})", path.display(), index + 1)
            })
            .collect()
    }
    pub fn active(&self, app: &Desktop) -> bool {
        self.folder == app.folder
            && self.file == app.file
            && (!self.folder.is_empty() || self.absolute == app.panel.single)
    }
}
impl Desktop {
    pub fn track_file(&mut self) {
        self.panel.reveal_file.set(true);
        if let Some(index) = self.panel.tabs.iter().position(|t| t.active(self)) {
            let tab = self.panel.tabs.remove(index);
            self.panel.tabs.push(tab);
        } else {
            if self.panel.tabs.len() >= 10 {
                self.panel.tabs.remove(0);
            }
            self.panel.tabs.push(FileTab {
                folder: self.folder.clone(),
                file: self.file.clone(),
                absolute: if self.folder.is_empty() {
                    self.panel.single.clone()
                } else {
                    None
                },
            });
        }
    }
}
