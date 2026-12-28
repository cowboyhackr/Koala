mod activity;
mod agent_form;
mod agent_overview;
mod agent_yaml;
mod answer_details;
mod archives;
mod automatic;
mod browser;
mod browser_checks;
mod browser_pages;
mod capabilities;
mod changes;
mod chat_copies;
mod chat_folder;
mod chat_retry;
mod chat_turn;
mod check_jobs;
mod checkpoints;
mod checks;
mod comparison;
mod connection_test;
mod context_access;
mod context_records;
mod contexts;
mod crawler;
mod decisions;
mod desktop_menu;
mod failure;
mod native_schema;
mod response_metrics;
mod run_steps;
mod task_clock;
mod timing;
use desktop_menu::{logical, px};
mod evidence;
mod family;
mod family_context;
mod flow;
mod forms;
mod gedcom;
mod google;
#[cfg(any(target_os = "macos", test))]
mod highlighter;
mod history_budget;
mod inbox;
mod inspection;
mod kinship;
mod local_api;
mod mail;
mod mail_settings;
mod manual_records;
mod model_defaults;
mod model_download;
mod model_health;
mod model_stats;
mod names;
mod navigation;
mod numbers;
mod panels;
mod paths;
mod platform;
mod preview_storage;
mod progress;
mod project_files;
mod project_paths;
mod prose;
mod publish;
mod python_tools;
mod ranking;
mod reader;
mod reading;
mod recovery;
mod reflection;
mod relationship_suggestions;
mod releases;
mod removal;
mod repository;
mod research;
mod research_backup;
mod research_guide;
mod research_plan;
mod research_report;
mod routes;
mod run_details;
mod run_metrics;
mod run_report;
mod run_review;
mod token_count;
use reflection::REFLECTION;
mod result_cards;
mod screens;
mod scrolling;
mod search;
mod search_health;
mod services;
mod sharing;
mod source_reader;
mod source_receipts;
mod sources;
mod syntax;
use capabilities::*;
use panels::{Operation, Panel};
mod archive;
mod archive_resources;
mod assets;
mod demo;
mod dialogs;
mod document;
mod engine;
mod evals;
mod exchanges;
mod execution;
mod fabrication;
mod layout;
mod mascot;
#[cfg(all(target_os = "macos", any(test, not(feature = "snapshots"))))]
mod migration;
mod page_update;
mod session_keys;
mod store;
mod stream_record;
mod terminal;
mod terminal_mouse;
mod timeline;
mod tool_feedback;
mod tool_icons;
mod tool_settings;
mod tree_preview;
mod vault;
#[cfg(feature = "snapshots")]
mod view_check;
mod views;
mod widgets;
mod workbenches;
mod youtube;
mod zoho;
use engine::{Event, Stop as Cancel};
use gpui::{App, Context, Window, prelude::*, *};
use serde_json::json;
use std::{
    collections::HashMap,
    path::PathBuf,
    sync::atomic::Ordering,
    time::{Duration, Instant},
};
use store::{Result, *};
use widgets::Editor;
#[derive(Clone, Copy, PartialEq, Debug)]
enum Trigger {
    Standard,
    Preview,
    Context,
    Browser,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Tab {
    Chats,
    Agents,
    Code,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum View {
    Chat,
    Contexts,
    Evals,
    Agents,
    Settings,
    Model,
    Network,
    Connections,
    Brand,
    Tools,
    Architecture,
    Roadmap,
    History,
    Workspace,
    Files,
    Activity,
    Page,
}
#[derive(Clone, Copy, PartialEq, Debug)]
enum Modal {
    Project,
    Agent,
    Connection,
    Chat,
    Page,
    Delete,
    Tool,
    Demo,
}
#[derive(Clone, Debug)]
enum Cmd {
    Extra(Operation),
    Nav(Tab),
    Go(View),
    Open(Modal, String),
    Close,
    Save,
    PickChatProject,
    NewUnscoped,
    New(String),
    Select(String),
    Fold(String),
    Run(String),
    Toggle(String),
    Choose(String, String),
    TabYaml,
    Send,
    PauseRun,
    Stop,
    SetupModel,
    RefreshModels,
    Connect,
    SkipContent,
    TestConnection,
    OpenNetwork,
    PrepareFileShare(String),
    StopNetwork,
    CheckSaved(String),
    RenameChat(String),
    EditProjectTools,
    ChatDirectory(String, String, usize),
    ChatFile(String, String, bool),
    ServiceSettings(&'static str),
    SaveRequest(&'static str),
    RemoveKey,
    Menu,
    RetrySave,
    CopyUnsaved,
    ConfirmRestore(bool),
    RestoreSaved,
    Copy(String),
    CopyRun(String),
    CopyRunSide(String, String),
    CopyMessage(String, usize, i64),
    SourceChanges(String, [usize; 2], usize),
    Retry,
    RetryMessage(usize),
    Archive(String),
    Remove,
    Browse(String, String),
    Edit(String, String),
    Write,
    Discard,
    ToggleWorkspace,
    ToggleInspector,
    ToggleProviderMenu,
    ToggleActive,
    ToggleSettled,
    ToggleQueueFilter,
    FilterQueue(Option<String>),
    ClearQueueSearch,
    HideWorkspace,
    ResumeBrowser(bool),
    ReviewSource,
    BackToSource,
    ShareSource,
    SelectPage(String),
    WebMode,
    ClosePage,
    SourcePage(usize),
    VisitSource(usize),
    RefreshPage,
    RetrySavedPage(browser_pages::Owner),
    Play,

    Summary(String),
    RunPage(String, String),
    LinkAddress(String),
    Navigate(i32),
    StartTerminal,
    RunFile,
    ExternalEditor,
    StopTerminal,
    FocusTerminal,
    PickFolder,
    Resume,
    ToolInfo(String),
}
use Cmd::*;
gpui::actions!(
    koala,
    [
        NewConversation,
        SettingsWindow,
        OpenReflection,
        ShowHistory,
        ShowWorkspace,
        QuitApp
    ]
);
struct Pending {
    snapshot: Option<serde_json::Value>,
    progress: run_steps::Live,
    started_at: i64,
    using_tools: bool,
    first_event: usize,
    connections: Vec<String>,
    mail_start: Option<usize>,
    mail_threads: bool,
    delivery: String,
    assess_tree: bool,
    paused: engine::Pause,
    stop: Cancel,
    stop_cause: std::cell::Cell<Option<failure::StopCause>>,
    start: Instant,
    output: String,
    reasoning: String,
}
#[cfg(feature = "snapshots")]
impl Pending {
    fn fixture(started_at: i64, using_tools: bool) -> Self {
        Self {
            snapshot: None,
            progress: Default::default(),
            first_event: 0,
            connections: vec![],
            mail_start: None,
            mail_threads: false,
            delivery: String::new(),
            assess_tree: false,
            paused: Default::default(),
            stop: Default::default(),
            stop_cause: Default::default(),
            start: std::time::Instant::now(),
            started_at,
            using_tools,
            output: String::new(),
            reasoning: String::new(),
        }
    }
}
struct ParentEditor {
    modal: Modal,
    id: String,
    fields: HashMap<String, String>,
    editor: Editor,
    section: String,
    wide: bool,
    max: bool,
    dialog_scroll: ScrollHandle,
    grant_scroll: [ScrollHandle; 2],
}
struct Desktop {
    window_active: bool,
    mascot: mascot::Mascot,
    close_observer: Option<gpui::Subscription>,
    #[cfg(feature = "snapshots")]
    snapshot_frames: u8,
    parents: Vec<ParentEditor>,
    context_parent: Option<Box<context_access::Parent>>,
    share: Option<sharing::Share>,
    platform: platform::Platform,
    panel: Panel,
    profile: Option<Profile>,
    data: Store,
    focus: FocusHandle,
    tab: Tab,
    view: View,
    trail: Vec<routes::Route>,
    modal: Option<Modal>,
    return_modal: Option<Modal>,
    form: HashMap<String, String>,
    editing: String,
    yaml: bool,
    menu: bool,
    error: String,
    editor: Editor,
    fields: std::cell::RefCell<Vec<String>>,
    keyboard_action: std::cell::RefCell<Option<Cmd>>,
    search_health: search_health::Health,
    jobs: HashMap<String, Pending>,
    health: model_health::Health,
    server_check: bool,
    // Never put client credentials in Store. Drop them with this desktop session.
    google_session: Option<zeroize::Zeroizing<[String; 2]>>,
    connection_status: HashMap<String, (String, String)>,
    history: ScrollHandle,
    scroll: bool,
    folder: String,
    path: String,
    files: Vec<(String, bool)>,
    file: String,
    original: String,
    page: String,
    dragging: Option<navigation::SidebarDrag>,
    demo: demo::Demo,
    terminal: Option<terminal::Terminal>,
    dark: bool,
    recovery: recovery::Recovery,
    dirty: bool,
    blocked: bool,
    retry_root: Option<PathBuf>,
}
impl Desktop {
    fn new(w: &mut Window, cx: &mut Context<Self>) -> Self {
        let root = home();
        #[cfg(feature = "snapshots")]
        let _held = if std::env::var("BB_VIEW").as_deref() == Ok("workspace-locked") {
            Some(Profile::open(root.clone()).unwrap())
        } else {
            None
        };
        Self::from_profile(root.clone(), Profile::open(root), w, cx)
    }
    fn from_profile(
        root: PathBuf,
        opened: Result<(Profile, Store)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        focus.focus(w, cx);
        let (profile, mut data, error) = match opened {
            Ok((profile, s)) => (Some(profile), s, String::new()),
            Err(e) => (None, Store::default(), e),
        };
        if data.project == REFLECTION {
            data.project.clear();
            data.current.clear();
        }
        let blocked = profile.is_none();
        let mut a = Self {
            window_active: w.is_window_active(),
            mascot: Default::default(),
            close_observer: None,
            share: None,
            parents: Vec::new(),
            context_parent: None,
            platform: Default::default(),
            panel: Panel::default(),
            profile,
            data,
            focus,
            tab: Tab::Chats,
            view: View::Chat,
            trail: vec![],
            modal: None,
            return_modal: None,
            form: HashMap::new(),
            editing: String::new(),
            yaml: false,
            menu: false,
            error,
            #[cfg(feature = "snapshots")]
            snapshot_frames: 0,
            editor: Editor::default(),
            fields: Default::default(),
            keyboard_action: Default::default(),
            search_health: Default::default(),
            jobs: HashMap::new(),
            health: Default::default(),
            server_check: false,
            google_session: None,
            connection_status: HashMap::new(),
            history: ScrollHandle::new(),
            scroll: true,
            folder: String::new(),
            path: String::new(),
            files: vec![],
            file: String::new(),
            original: String::new(),
            page: String::new(),
            dragging: None,
            demo: Default::default(),
            terminal: None,
            dark: false,
            recovery: Default::default(),
            dirty: false,
            blocked,
            retry_root: blocked.then_some(root),
        };
        // Install observers and periodic tasks only once a profile is open.
        if blocked {
            return a;
        }
        if let Some(profile) = &a.profile {
            a.platform.locations = browser_pages::Locations::open(profile, &a.data);
        }
        if let Some(c) = a.data.chat() {
            if !c.agent.is_empty() {
                a.tab = Tab::Agents
            } else if a.data.project().is_some_and(|p| p.code) {
                a.tab = Tab::Code
            }
        }
        a.panel.split = f32::from(a.data.terminal_percent.clamp(20, 80)) / 100.;
        if a.tab == Tab::Code {
            a.go(View::Files)
        } else {
            a.load_draft();
            a.open_preview();
        }
        cx.observe_window_bounds(w, |a, _, cx| {
            let resized = a.end_sidebar(true);
            let divider = a.panel.resizing && a.divider_key("escape");
            let file_menu = a.dismiss_file_menu(true);
            if a.dismiss_row_menu(false) || file_menu || resized || divider {
                cx.notify()
            }
        })
        .detach();
        cx.observe_window_activation(w, |a, w, cx| {
            a.window_active = w.is_window_active();
            if !a.window_active {
                a.stop_speech();
                a.panel.reading.get_mut().release();
                a.panel.summary_reading.get_mut().release();
                a.end_sidebar(false);
                a.finish_pane_drag();
                cx.notify()
            } else {
                cx.notify();
            }
        })
        .detach();
        {
            a.dirty |= a.data.restore_schedules(now());
            if SMOKE_HOME.get().is_none() {
                a.discover_models(false, cx);
            }
            a.backup_research(cx);
            let owner = cx.weak_entity();
            let window_id = w.window_handle().window_id();
            a.close_observer = Some(cx.on_window_closed(move |cx, id| {
                if window_id == id {
                    let _ = owner.update(cx, |a, _| a.finish_window());
                }
            }));
            let weak = cx.weak_entity();
            w.on_window_should_close(cx, move |w, cx| {
                weak.update(cx, |a, cx| a.request_close(false, w, cx))
                    .unwrap_or(true)
            });
            if a.data.network_enabled {
                a.start_network();
            }
            cx.on_app_quit(|a, _| {
                a.stop_speech();
                if a.dirty {
                    a.persist();
                }
                async {}
            })
            .detach();
            cx.spawn(async move |this, cx| {
                let mut ticks = 0_u64;
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(500))
                        .await;
                    ticks += 1;
                    if !this
                        .update(cx, |a, cx| {
                            if a.blocked{return false;}
                            if a.expire_copy_notice(Instant::now()){
                                cx.notify();
                            }
                            if a.editor.key == "terminal"
                                && a.modal.is_none()
                                && a.panel.overlay.is_none()
                                && let Some(t) = &mut a.terminal
                                && t.blink()
                            {
                                t.cursor_visible = !t.cursor_visible;
                                cx.notify();
                            }
                            a.refresh_stats(false, cx);
                            a.update_browser(cx);
                            if ticks.is_multiple_of(4) && a.view == View::Files {
                                a.poll_chat_files(cx);
                            }
                            a.apply_remote(cx);
                            if a.error.is_empty() && a.profile.as_ref().is_some_and(|p|p.copies.take_failure()) {
                                a.error="Could not update a private chat file. Check the chat folder and available space.".into();
                                cx.notify();
                            }

                            if a.dirty && a.recovery.failure.is_empty() {
                                a.persist();
                                if !a.recovery.failure.is_empty() {
                                    cx.notify();
                                }
                            }
                            if ticks.is_multiple_of(7200) {
                                a.backup_research(cx);
                            }
                            if ticks.is_multiple_of(20) && a.recovery.failure.is_empty() {
                                a.schedule(cx);
                            }
                            true
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        #[cfg(feature = "snapshots")]
        a.snapshot_route(cx);
        a
    }
    fn pending_preview(&mut self) -> Option<String> {
        let i = self.data.ext.queue.iter().rposition(|key| {
            let source = self
                .data
                .agents
                .iter()
                .find(|a| a.id == *key && a.settings.policy.private_tree)
                .and_then(|a| a.settings.policy.upstream.first());
            !self.data.chats.iter().any(|c| {
                (c.agent == *key || source == Some(&c.agent)) && self.jobs.contains_key(&c.id)
            })
        })?;
        Some(self.data.ext.queue.remove(i))
    }
    fn schedule(&mut self, cx: &mut Context<Self>) {
        if self.recovery.close_pending || cfg!(feature = "snapshots") {
            return;
        }
        let t = now();
        self.dirty |= self.data.restore_schedules(t);
        if self.data.paused_until > t
            || self.data.model.is_empty()
            || self.jobs.len() >= self.data.ext.inference.parallel.clamp(1, 4) as usize
        {
            return;
        }
        if let Some(id) = self.pending_preview() {
            self.dirty = true;
            if !self.data.agents.iter().any(|a| {
                a.id == id
                    && a.settings.policy.update_preview
                    && !a.settings.policy.upstream.is_empty()
                    && tree_preview::needs_update(&self.data, a)
            }) {
                return;
            }
            if let Err(e) = self.attempt(&id, false, None, Trigger::Preview, cx) {
                self.error = e;
            }
            cx.notify();
            return;
        }
        if let Some(id) = self.next_context_run() {
            self.dirty = true;
            if let Err(e) = self.attempt(&id, false, None, Trigger::Context, cx) {
                self.error = e;
            }
            cx.notify();
            return;
        }
        let Some(a) = self
            .data
            .agents
            .iter()
            .find(|a| {
                a.due(t)
                    && !self
                        .data
                        .chats
                        .iter()
                        .any(|c| c.agent == a.id && self.jobs.contains_key(&c.id))
            })
            .map(|r| r.id.clone())
        else {
            return;
        };
        if let Err(e) = self.run(&a, false, cx) {
            self.error = e;
        }
        cx.notify();
    }
    fn persist(&mut self) {
        if !self.recovery.failure.is_empty() {
            self.dirty = true;
            return;
        }
        if let Some(p) = &self.profile {
            match p.save(&self.data) {
                Ok(()) => {
                    self.dirty = false;
                    self.platform.locations.prune(p, &self.data);
                    if let Some(s) = &mut self.share {
                        s.refresh(&self.data)
                    }
                }
                Err(e) => {
                    self.recovery.failure = e;
                    self.dirty = true;
                    // A move, archive or removal may have changed the owners
                    // while the listener still has the last saved documents.
                    if self.share.take().is_some() {
                        self.panel.network_error =
                            "Network sharing stopped because the workspace could not be saved."
                                .into();
                    }
                }
            }
        }
    }
    fn empty_composer(&self) -> Option<(bool, String)> {
        if self.tab == Tab::Agents
            || !self.data.current.is_empty()
            || self.data.project == REFLECTION
        {
            return None;
        }
        let code = self.tab == Tab::Code;
        let project = self.data.composer_project(&self.data.project, code).ok()?;
        Some((code, project.map(|p| p.id.clone()).unwrap_or_default()))
    }
    fn composer_options(&self) -> [bool; 4] {
        let mut options = self.data.current_options();
        if let Some(key) = self.empty_composer()
            && let Some(draft) = self.panel.unsent.get(&key).and_then(|entry| entry.options)
        {
            options[..3].copy_from_slice(&draft)
        }
        options
    }
    fn start_first_message(&mut self) -> Result<()> {
        let key = self
            .empty_composer()
            .ok_or("Select a project in this workspace.")?;
        if self.panel.composer_owner.as_ref() != Some(&key)
            || self
                .panel
                .unsent
                .get(&key)
                .is_none_or(|entry| entry.text != self.get("prompt"))
        {
            return Err("The project changed. Review the message before sending.".into());
        }
        let options = self.composer_options();
        self.data.begin_chat(&key.1, key.0)?;
        if let Some(draft) = self.panel.unsent.remove(&key) {
            let chat = &mut self.data.chats[0];
            chat.draft = draft.text;
            if draft.options.is_some() {
                chat.options = Some(options);
            }
        }
        Ok(())
    }
    fn active_run(&self) -> bool {
        self.data
            .chat()
            .is_some_and(|c| !c.agent.is_empty() && self.jobs.contains_key(&c.id))
    }
    fn load_draft(&mut self) {
        let draft = self
            .data
            .chat()
            .map(|c| c.draft.clone())
            .or_else(|| {
                self.empty_composer()
                    .and_then(|key| self.panel.unsent.get(&key).map(|draft| draft.text.clone()))
            })
            .unwrap_or_default();
        self.put("prompt", draft);
        self.editor = Editor::default();
        if matches!(
            self.view,
            View::Chat | View::Workspace | View::Page | View::Files
        ) {
            self.focus_field("prompt");
        }
        if self
            .data
            .chat()
            .is_some_and(|c| !c.agent.is_empty() && !self.jobs.contains_key(&c.id))
        {
            self.history = ScrollHandle::new();
        }
        self.scroll = true;
    }
    fn put(&mut self, k: &str, v: impl Into<String>) {
        if k == "prompt" {
            self.panel.composer_owner = self.empty_composer();
        }
        if k == "address" {
            self.form.remove("address_edited");
        }
        let value = v.into();
        if self.editor.key == k && self.get(k) != value {
            self.editor.clear_history();
        }
        self.update_field(k, value);
    }
    fn update_field(&mut self, k: &str, value: String) {
        if k == "chat_project_query" {
            self.panel.chat_choice = 0;
            self.panel.chat_choices.set_offset(point(px(0.), px(0.)));
        }
        if k == "queue_search" {
            self.panel.nav_scroll.set_offset(point(px(0.), px(0.)));
            self.panel.settled_scroll.set_offset(point(px(0.), px(0.)));
        }
        if k == "changes_page" && self.yes("diff") {
            self.panel.reveal_changes.set(true);
        }
        if k == "diff" {
            self.panel
                .reveal_changes
                .set(value == "true" && !self.yes("diff"));
        }
        if k == "eval_model" && self.get(k).trim() != value.trim() {
            self.fill_rates(value.trim());
        }
        if k == "ext_host" && self.get(k) != value && self.mail_detail() {
            self.clear_passwords();
        }
        if self.editor.key != k && self.get(k) != value {
            self.panel.field_scrolls.get_mut().remove(k);
        }
        if self.get(k) != value
            && matches!(k, "ext_find_import" | "ext_start" | "ext_import_person")
        {
            if k == "ext_find_import" {
                self.form.remove("ext_start");
            }
            if k != "ext_import_person" {
                self.form.remove("ext_import_person");
            }
            self.form.remove("ext_import_links");
        }
        if k == "project_account" && self.get(k) != value {
            self.panel.connector_ticket = None;
            self.panel.connector_problem.clear();
            self.panel.connector_state.clear();
        }
        if matches!(k, "server" | "ctx" | "saved_server" | "key") && self.get(k) != value {
            self.cancel_model_test();
            if matches!(k, "server" | "saved_server") && !self.get("key").is_empty() {
                self.put("key", "");
            }
        }
        if self.panel.overlay == Some(panels::Layer::Flow) {
            if k == "ext_stream_field"
                && let Some(page) = self
                    .panel
                    .model_stream
                    .as_ref()
                    .and_then(|s| s.first_page(&value))
            {
                self.put("ext_match", page.to_string());
            }
            if k == "ext_match" {
                self.put("ext_stream_occurrence", "0");
            }
        }
        if self.panel.overlay == Some(panels::Layer::Flow)
            && matches!(
                k,
                "ext_detail" | "ext_match" | "ext_index" | "ext_stream_occurrence"
            )
        {
            self.panel.detail_scroll.set_offset(point(px(0.), px(0.)));
        } else if matches!(
            self.panel.overlay,
            Some(panels::Layer::Flow | panels::Layer::Inspect)
        ) && matches!(
            k,
            "ext_query" | "ext_format" | "ext_detail" | "ext_match" | "ext_index" | "ext_tab"
        ) {
            self.panel.overlay_scroll.set_offset(point(px(0.), px(0.)));
        }
        if self.editor.key == k {
            self.editor.reconcile(&value);
        }
        if self.panel.overlay == Some(panels::Layer::ScopePreview)
            && matches!(k, "ext_chat" | "ext_mode")
        {
            self.panel.overlay_scroll.set_offset(point(px(0.), px(0.)));
        }
        if self.panel.overlay == Some(panels::Layer::Inspect) && k == "ext_tab" {
            // Tab changes recreate the exchange cards. A record from the
            // previous side must not remain open under a different heading.
            self.form.retain(|name, _| {
                !matches!(name.as_str(), "ext_harness" | "ext_query" | "ext_kind")
                    && !["ext_harness/", "ext_exchange/", "ext_payload/"]
                        .iter()
                        .any(|p| name.starts_with(p))
            });
            if self.editor.key == "ext_query" {
                self.focus_field("");
            }
        }
        self.form.insert(k.into(), value);
    }
    fn get(&self, k: &str) -> &str {
        self.form.get(k).map(String::as_str).unwrap_or("")
    }
    fn yes(&self, k: &str) -> bool {
        self.get(k) == "true"
    }
    fn focus_field(&mut self, k: &str) {
        if matches!(k, "#combo/open_files" | "#selected-file-actions") {
            self.panel.reveal_file.set(true);
        }
        self.restore_empty_address(k);
        if let Some(index) = k
            .strip_prefix("#file-changes/")
            .or_else(|| k.strip_prefix("#file-path/"))
            .and_then(|s| s.parse().ok())
        {
            self.open_changes(index);
        } else if k != "#close-changes" {
            self.close_changes(false);
        }
        if k == "prompt" && self.active_run() {
            self.editor = Editor::default();
            return;
        }
        let pos = self.get(k).len();
        self.editor = Editor::new(k, pos);
        if self.modal == Some(Modal::Tool)
            && self.editing == "search_engine"
            && let Some(i) = k
                .strip_prefix("engine_name/")
                .or_else(|| k.strip_prefix("engine_url/"))
                .and_then(|s| s.parse::<usize>().ok())
            && i < self.get("engine_count").parse().unwrap_or(0)
        {
            let visible = (0..i)
                .filter(|j| !self.yes(&format!("remove_engine/{j}")))
                .count();
            let scroll = &self.panel.grant_scroll[1];
            scroll.scroll_to_item(visible);
            let outer = &self.panel.dialog_scroll;
            if scroll.bounds().bottom() > outer.bounds().bottom() {
                let offset = outer.offset();
                outer.set_offset(point(
                    offset.x,
                    offset.y - (scroll.bounds().bottom() - outer.bounds().bottom()),
                ));
            }
        }
    }
    fn selected(&self, prefix: &str) -> Vec<String> {
        self.form
            .iter()
            .filter(|(_, v)| *v == "true")
            .filter_map(|(k, _)| k.strip_prefix(prefix).map(String::from))
            .collect()
    }
    fn form_reset(&mut self) {
        self.panel.inbox_request = None;
        self.remember_imap_draft();
        self.panel.connector_ticket = None;
        self.panel.connector_problem.clear();
        self.panel.field_scrolls.get_mut().clear();
        self.panel.context_drafts.clear();
        self.platform.clear_review();
        self.cancel_model_test();
        self.panel.file_menu = None;
        self.panel.paths = Default::default();
        self.cancel_sign_in();
        self.form.retain(|k, _| {
            k == "prompt"
                || k == "source"
                || (self.view == View::Connections && k == "project_account")
        });
        self.editor = Editor::default();
    }
    fn go(&mut self, v: View) {
        self.panel.mail_probe = None;
        self.remember_route(v);
        self.show_view(v);
    }
    fn showing_agents(&self) -> bool {
        self.view == View::Agents
            || (self.tab == Tab::Agents
                && self.data.current.is_empty()
                && matches!(self.view, View::Page | View::Workspace))
    }
    fn show_view(&mut self, v: View) {
        if v != View::Network
            && let Some(s) = &mut self.share
        {
            s.discard_pending_file();
        }
        if v == View::Agents {
            self.tab = Tab::Agents;
            self.data.current.clear();
            self.data.project.clear();
        }
        self.data.browser_agent.clear();
        if self.tab == Tab::Agents
            && self.data.current.is_empty()
            && matches!(v, View::Agents | View::Page | View::Workspace)
        {
            self.data.browser_agent.clone_from(&self.panel.agent_page);
        }
        self.context_parent = None;
        self.parents.clear();
        self.sync_workbench(v);
        self.form_reset();
        if !matches!(v, View::Files | View::Workspace | View::Page) {
            self.panel.full = false;
        }
        if self.data.reflection.is_some() && self.data.project != REFLECTION {
            self.stop_reflection();
            self.panel.reflection_return = None;
            self.data.reflection = None;
            self.panel.tabs.retain(|t| t.folder != REFLECTION);
            if self.folder == REFLECTION {
                self.folder.clear();
                self.files.clear();
                self.file.clear();
                self.path.clear();
            }
        }
        self.panel.sheet_scroll = ScrollHandle::new();
        self.panel.page_scroll = ScrollHandle::new();
        self.view = v;
        self.panel.dropdown.clear();
        self.panel.section.clear();
        self.panel.download = None;
        self.panel.overlay = None;
        self.menu = false;
        self.modal = None;
        if v != View::Files {
            self.form.remove("source");
            self.original.clear();
            self.file.clear();
        }
        match v {
            View::Activity => self.panel.activity_limit = 50,
            View::Contexts => {
                self.load_context("");
                if let Some(a) = self
                    .data
                    .agents
                    .iter()
                    .find(|a| a.id == self.panel.agent_page)
                    .or_else(|| self.data.agents.first())
                {
                    self.load_access(a.id.clone());
                }
            }
            View::Evals => {
                if let Some(id) = self
                    .data
                    .agents
                    .iter()
                    .find(|a| a.id == self.panel.agent_page)
                    .or_else(|| self.data.agents.first())
                    .map(|a| a.id.clone())
                {
                    self.load_eval(id);
                }
            }
            View::Connections => {
                self.put("project_account", self.data.project.clone());
            }
            View::Chat | View::Workspace | View::Files | View::Page if !self.showing_agents() => {
                self.load_draft();
                if v == View::Files {
                    self.follow_generated();
                } else if v == View::Page {
                    self.editor = Editor::default();
                }
            }
            View::Model => {
                self.load_inference();
                self.put("server", self.data.server.clone());
                self.put("saved_server", self.data.model_connection.clone());
                self.put("system", self.data.system.clone());
            }
            View::Brand => self.put("brand", self.data.brand.clone()),
            _ => {}
        }
    }
    fn edit_agent(&mut self, a: Agent) {
        self.panel.agent_lookups = Default::default();
        self.form_reset();
        self.load_policy(&a.policy);
        self.put("name", a.name);
        self.put("kind", a.kind);
        self.put("instructions", a.instructions);
        self.put("goal", a.goal);
        self.put("thinking", a.thinking.to_string());
        self.put("scheduled", a.scheduled.to_string());
        self.put("repeat", a.repeat);
        self.put("time", a.time);
        self.put("steps", a.steps.to_string());
        self.put("minutes", a.timeout_minutes.to_string());
        for key in a.connections {
            self.put(&format!("conn/{key}"), "true");
        }
        for key in a.tools {
            self.put(&format!("tool/{key}"), "true");
        }
    }
    fn agent(&self) -> Result<Agent> {
        let limit = |key: &str, mode: &str, default: u32| -> Result<u32> {
            match self.get(key).trim().parse::<u32>() {
                Ok(value) if value > 0 => Ok(value),
                _ if matches!(self.get(mode), "No limit" | "Use workspace setting") => Ok(default),
                _ => Err("Enter positive whole numbers for the run limits.".into()),
            }
        };
        let mut a = if self.yaml {
            agent_yaml::read(self.get("yaml"), &self.data)?
        } else {
            Agent {
                policy: self.read_policy()?,
                name: self.get("name").trim().into(),
                kind: self.get("kind").into(),
                instructions: self.get("instructions").into(),
                goal: self.get("goal").into(),
                thinking: self.yes("thinking"),
                connections: self.selected("conn/"),
                tools: self.selected("tool/"),
                steps: limit("steps", "step_mode", model_defaults::TOOL_CALLS)?,
                timeout_minutes: limit("minutes", "time_mode", 10)?,
                scheduled: self.yes("scheduled"),
                repeat: self.get("repeat").into(),
                time: self.get("time").into(),
                ..Default::default()
            }
        };
        a.id = self.editing.clone();
        if a.tools.len() > agent_form::TOOL_LIMIT
            && !self
                .data
                .agents
                .iter()
                .any(|r| r.id == a.id && a.tools.iter().all(|k| r.settings.tools.contains(k)))
        {
            return Err("Choose up to sixteen tools.".into());
        }
        a.last = self
            .data
            .agents
            .iter()
            .find(|v| v.id == a.id)
            .map(|v| v.last)
            .unwrap_or(0);
        Ok(a)
    }
    // Resolve the destination after the edit. A move can change the parent,
    // page and folded state, and a removal leaves no chat row to focus.
    fn chat_return(&self, key: &str) -> String {
        let Some(c) = self.data.chats.iter().find(|c| c.id == key && !c.archived) else {
            return "#activity".into();
        };
        let runs = !c.agent.is_empty();
        let owner = if runs { &c.agent } else { &c.project };
        let parent = if runs { "agent" } else { "project" };
        if !runs && owner.is_empty() {
            return if self.tab == Tab::Chats {
                format!("#chat-options/{key}")
            } else {
                "#activity".into()
            };
        }
        let folded = if runs {
            if self.tab != Tab::Agents || !self.data.agents.iter().any(|a| a.id == *owner) {
                return "#activity".into();
            }
            self.data.ext.folded_agents.contains(owner)
        } else {
            let Some(project) = self.data.projects.iter().find(|p| &p.id == owner) else {
                return "#activity".into();
            };
            if self.tab == Tab::Agents || project.code != (self.tab == Tab::Code) {
                return "#activity".into();
            }
            project.folded
        };
        let limit = self
            .panel
            .nav_limits
            .get(&(runs, owner.clone()))
            .copied()
            .unwrap_or(5);
        if folded
            || !self
                .nav_entries(runs, owner)
                .iter()
                .take(limit)
                .any(|r| r.id == key)
        {
            format!("#row-menu/{parent}/{owner}")
        } else {
            format!("#chat-options/{key}")
        }
    }
    fn return_to_sidebar(&mut self, key: &str) {
        if self.panel.full {
            return;
        }
        if self.panel.mobile {
            self.menu = true;
        }
        self.focus_field(key);
    }
    fn finish_editor(&mut self) {
        let Some(parent) = self.parents.pop() else {
            let origin = (self.modal == Some(Modal::Chat)).then(|| self.chat_return(&self.editing));
            let title = self.yes("from_chat_title") && self.data.current == self.editing;
            self.modal = None;
            self.editor = Editor::default();
            self.clear_passwords();
            if let Some(key) = origin {
                if title {
                    self.focus_field(&format!("#chat-title/{}", self.editing));
                } else {
                    self.return_to_sidebar(&key);
                }
            } else if self.view == View::Chat {
                self.focus_field("prompt");
            }
            return;
        };
        self.form_reset();
        self.form.extend(parent.fields);
        self.modal = Some(parent.modal);
        self.editing = parent.id;
        self.editor = parent.editor;
        self.panel.section = parent.section;
        self.panel.wide_editor = parent.wide;
        self.panel.max = parent.max;
        self.panel.dialog_scroll = parent.dialog_scroll;
        self.panel.grant_scroll = parent.grant_scroll;
    }
    fn open(&mut self, m: Modal, key: String) {
        if let Some(modal) = self.modal
            && matches!(
                (modal, m),
                (Modal::Project, Modal::Tool | Modal::Connection) | (Modal::Tool, Modal::Demo)
            )
        {
            let mut fields = std::mem::take(&mut self.form);
            for k in ["prompt", "source"] {
                if let Some(value) = fields.remove(k) {
                    self.put(k, value);
                }
            }
            self.parents.push(ParentEditor {
                modal,
                id: std::mem::take(&mut self.editing),
                fields,
                editor: std::mem::take(&mut self.editor),
                section: std::mem::take(&mut self.panel.section),
                wide: self.panel.wide_editor,
                max: self.panel.max,
                dialog_scroll: std::mem::take(&mut self.panel.dialog_scroll),
                grant_scroll: std::mem::take(&mut self.panel.grant_scroll),
            });
        } else {
            self.parents.clear();
        }
        self.editing = if key.is_empty() { id() } else { key };
        self.form_reset();
        self.panel.download = None;
        self.panel.overlay = None;
        self.panel.dialog_scroll = ScrollHandle::new();
        self.modal = Some(m);
        self.panel.grant_scroll = Default::default();
        self.panel.wide_editor = false;
        self.panel.section.clear();
        self.panel.dropdown.clear();
        self.panel.max = false;
        if m == Modal::Demo {
            self.demo.begin();
        }
        self.menu = false;
        self.yaml = false;
        match m {
            Modal::Tool => {
                if let Some(d) = self.data.identity(&self.editing) {
                    self.put("name", d.name);
                    self.put("summary", d.summary);
                    self.put("tool_description", d.description);
                    if !matches!(self.editing.as_str(), "search" | "save_page") {
                        self.put(
                            "tool_seconds",
                            d.seconds
                                .unwrap_or_else(|| tool_settings::default_seconds(&self.editing))
                                .to_string(),
                        );
                    }
                }
                self.put(
                    "limit",
                    self.data.ext.search_limit.unwrap_or(10).to_string(),
                );
                if self.editing == "search" {
                    self.google_options(google::Options::saved(&self.data.ext));
                }
                if self.editing == "save_page" {
                    let limit = self.data.ext.page_timeout.unwrap_or(180);
                    self.put(
                        "page_mode",
                        if limit == 0 { "No limit" } else { "Set limit" },
                    );
                    self.put(
                        "page_timeout",
                        if limit == 0 { 300 } else { limit }.to_string(),
                    );
                }
                if self.editing == "email_processor" {
                    self.put(
                        "email_instructions",
                        self.data.ext.email_instructions.clone(),
                    )
                }
                if self.editing == "search_engine" {
                    self.edit_engines();
                }
                self.put("enabled", self.data.available(&self.editing).to_string());
                self.put("tool_availability", (!self.yes("enabled")).to_string());
            }
            Modal::Project => {
                let i = self
                    .data
                    .project_position(&self.editing, self.project_area());
                self.put("position", (i + 1).to_string());
                if let Some(p) = self
                    .data
                    .projects
                    .iter()
                    .find(|p| p.id == self.editing)
                    .cloned()
                {
                    self.put("name", p.name);
                    self.put("context", p.context);
                    self.put("memory", p.memory);
                    for c in p.connections {
                        self.put(&format!("conn/{c}"), "true");
                    }
                    for t in p.tools {
                        self.put(&format!("tool/{t}"), "true");
                    }
                }
            }
            Modal::Connection => {
                self.put("connection_type", "Project Files");
                self.put(
                    "connection_enabled",
                    (!self.data.inactive(&self.editing)).to_string(),
                );
                self.put("cmd_count", "1");
                self.put("passes", "1");
                self.put("cmd_timeout0", "300");
                self.put("readable", ".");
                self.put("cf_branch", "main");
                self.put("local_endpoint", "http://127.0.0.1:8888/v1");
                if let Some(c) = self.data.configured(&self.editing).cloned() {
                    self.put("name", c.name);
                    if let Some(repo) = c.repository {
                        self.put("connection_type", "Repository");
                        self.put("exec_files", repo.files);
                        self.put("passes", repo.passes.to_string());
                        for check in repo.checks {
                            self.put(&check.key(), "true");
                        }
                    }
                    if let Some(exec) = c.execution {
                        self.put("connection_type", "Execution");
                        self.load_execution(exec);
                    }
                    if let Some(local) = c.local {
                        self.put("connection_type", "Local model API");
                        self.put("local_endpoint", local.endpoint);
                    }
                    if c.youtube.is_some() {
                        self.put("connection_type", "YouTube API");
                    }
                    if let Some(d) = c.pages {
                        self.put("connection_type", "Cloudflare Pages");
                        self.put("cf_account", d.account);
                        self.put("cf_project", d.project);
                        self.put("cf_branch", d.branch);
                    }
                    self.put(
                        "readable",
                        if c.readable.is_empty() {
                            ".".into()
                        } else {
                            c.readable.join("\n")
                        },
                    );
                    self.put(
                        "write_paths",
                        if c.write_paths.is_empty() && c.writable {
                            ".".into()
                        } else {
                            c.write_paths.join("\n")
                        },
                    );
                    self.put("immutable", c.immutable.join("\n"));
                    self.put("check_outputs", c.check_outputs.join("\n"));
                    self.put("folder", c.folder);
                    self.put("shell", c.shell.to_string());
                    self.put("auto_save_files", c.auto_save_files.to_string());
                    self.put("releases", c.releases.to_string());
                    self.put("draft_pages", c.draft_pages.to_string());
                    self.put("draft_files", c.draft_files.to_string());
                    self.put("report", c.report);
                    self.put("manifest", c.manifest);
                    self.put(
                        "check_command",
                        c.check.first().cloned().unwrap_or_default(),
                    );
                    self.put(
                        "check_args",
                        c.check.into_iter().skip(1).collect::<Vec<_>>().join("\n"),
                    );
                }
            }
            Modal::Chat => {
                if let Some(c) = self
                    .data
                    .chats
                    .iter()
                    .find(|c| c.id == self.editing)
                    .cloned()
                {
                    let (dest, _) = self.data.chat_destinations(&c);
                    self.put("name", c.title);
                    self.put("destination", dest);
                    self.put("rename_chat", (!c.agent.is_empty()).to_string());
                }
            }
            Modal::Agent => self.edit_agent(
                self.data
                    .agents
                    .iter()
                    .find(|a| a.id == self.editing)
                    .map(|r| r.agent())
                    .unwrap_or_default(),
            ),
            Modal::Page => {
                self.put("page_owner", self.owner());
                if let Some(p) = self
                    .scoped_page(&self.editing)
                    .filter(|p| !p.private_tree)
                    .cloned()
                {
                    self.put("page_revision", p.revision());
                    self.put("page_title", p.title.clone());
                    self.put("name", p.title);
                    self.put("html", p.html);
                }
            }
            _ => {}
        }
        if m == Modal::Agent && !self.data.agents.iter().any(|a| a.id == self.editing) {
            self.put("scheduled", "true");
            self.put("record_limit", "8000");
            self.put("step_mode", "Use workspace setting");
            self.put("steps", model_defaults::TOOL_CALLS.to_string());
            self.put("retries", "2");
            self.put("repairs", "3");
            self.put("unchanged", "3");
            self.put("delay", "1");
        }
        if m == Modal::Agent && self.get("instructions").is_empty() {
            self.put(
                "instructions",
                "Summarize each email with its sender, subject, date, required actions, and deadlines.",
            );
        }
        if m == Modal::Demo {
            self.focus_field("#demo-play");
        } else if m == Modal::Chat && !self.yes("rename_chat") {
            self.editor = Editor::default();
        } else {
            self.focus_field("name");
        }
    }
    fn save(&mut self, cx: &mut Context<Self>) -> Result<()> {
        let mut retired = None;
        let from_chat_actions = (self.modal == Some(Modal::Chat) && !self.yes("from_chat_title"))
            .then(|| self.editing.clone());
        let key = self.editing.clone();
        let name = self.get("name").trim().to_string();
        if self.modal.is_some()
            && self.modal != Some(Modal::Tool)
            && name.is_empty()
            && (self.modal != Some(Modal::Chat) || self.yes("rename_chat"))
            && !(self.modal == Some(Modal::Agent) && self.yaml)
        {
            return Err("Enter a name.".into());
        }
        match self.modal {
            Some(Modal::Tool) => {
                let old = self.data.identity(&key).ok_or("Tool unavailable.")?;
                let mut identity = tool_settings::Identity::read(
                    &name,
                    self.get("summary"),
                    self.get("tool_description"),
                    &old.summary,
                )?;
                if !matches!(key.as_str(), "search" | "save_page") {
                    identity.seconds =
                        Some(tool_settings::parse_seconds(self.get("tool_seconds"))?);
                }
                if key == "save_page" {
                    self.data.ext.page_timeout = Some(fabrication::timeout(
                        self.get("page_mode"),
                        self.get("page_timeout"),
                    )?);
                }
                if key == "email_processor" {
                    let prompt = self.get("email_instructions").trim();
                    if prompt.len() > 16000 {
                        return Err("Email instructions exceed 16,000 bytes.".into());
                    }
                    self.data.ext.email_instructions = prompt.to_owned();
                }
                if key == "search_engine" {
                    let items = self.engines();
                    search::validate(&items)?;
                    let limit = self
                        .get("limit")
                        .parse::<usize>()
                        .ok()
                        .filter(|v| (1..=30).contains(v))
                        .ok_or("Use 1 to 30 results.")?;
                    self.data.ext.engines = Some(items);
                    self.data.ext.engine_limit = Some(limit);
                }
                if key == "search" {
                    let options = self.read_google()?;
                    self.data.ext.search_limit = Some(options.limit);
                    self.data.ext.google = Some(options);
                }
                self.data.ext.identities.insert(key.clone(), identity);
                self.data.ext.disabled.retain(|s| s != &key);
                if !self.yes("enabled") {
                    self.data.ext.disabled.push(key);
                }
            }
            Some(Modal::Project) => {
                let mut project = self
                    .data
                    .projects
                    .iter()
                    .find(|p| p.id == key)
                    .cloned()
                    .unwrap_or_else(|| Project {
                        id: key.clone(),
                        code: self.tab == Tab::Code,
                        ..Default::default()
                    });
                self.data.check_project_name(&project, &name)?;
                project.name = name;
                project.context = self.get("context").into();
                project.memory = self.get("memory").into();
                let mut tools = self.selected("tool/");
                // Older projects may have more grants. Allow renaming,
                // reordering or reducing them without adding new grants.
                if tools.len() > agent_form::TOOL_LIMIT
                    && tools.iter().any(|k| !project.tools.contains(k))
                {
                    return Err("Choose up to sixteen tools.".into());
                }
                tools.sort_by_key(|id| {
                    project
                        .tools
                        .iter()
                        .position(|t| t == id)
                        .unwrap_or(usize::MAX)
                });
                project.tools = tools;
                project.connections = self.selected("conn/");
                let is_new = !self.data.projects.iter().any(|p| p.id == key);
                let index = self
                    .get("position")
                    .parse::<usize>()
                    .unwrap_or(1)
                    .saturating_sub(1);
                if let Some(existing) = self.data.projects.iter_mut().find(|p| p.id == key) {
                    if existing
                        .connections
                        .iter()
                        .any(|k| !project.connections.contains(k))
                        || existing.tools.iter().any(|k| !project.tools.contains(k))
                    {
                        for c in self
                            .data
                            .chats
                            .iter()
                            .filter(|c| c.project == key && c.agent.is_empty())
                        {
                            if let Some(job) = self.jobs.get(&c.id) {
                                job.cancel(failure::StopCause::Access);
                            }
                        }
                    }
                    *existing = project;
                } else {
                    self.data.projects.push(project);
                }
                self.data.position_project(&key, index);
                if self.view == View::Connections {
                    self.put("project_account", key.clone());
                } else if is_new {
                    self.reset_queue();
                    self.data.new_chat(key.clone(), String::new());
                    self.go(if self.tab == Tab::Code {
                        View::Files
                    } else {
                        View::Chat
                    });
                }
            }
            Some(Modal::Connection) => {
                let enabled = self.yes("connection_enabled");
                let previous = self.data.configured(&key).and_then(|c| c.pages.clone());
                if self.panel.busy && previous.is_some() {
                    return Err("Wait for the current request.".into());
                }
                let old_local = self.data.configured(&key).and_then(|c| c.local.clone());
                if old_local.is_some() && self.server_check {
                    return Err("Wait for the model check.".into());
                }
                let c = if self.get("connection_type") == "Repository" {
                    self.read_repository(&key, name)?
                } else if self.get("connection_type") == "Execution" {
                    Connection {
                        id: key.clone(),
                        name,
                        execution: Some(self.read_execution(&key)?),
                        ..Default::default()
                    }
                } else if self.get("connection_type") == "Local model API" {
                    let mut local = local_api::Local::new(self.get("local_endpoint").trim())?;
                    let token = self.get("password").trim();
                    if token.is_empty() {
                        if let Some(old) =
                            old_local.as_ref().filter(|c| c.endpoint == local.endpoint)
                        {
                            local = old.clone();
                        }
                    } else {
                        engine::save_local_key(&local.reference(), token)?;
                    }
                    Connection {
                        id: key.clone(),
                        name,
                        local: Some(local),
                        ..Default::default()
                    }
                } else if self.get("connection_type") == "YouTube API" {
                    let token = self.get("password").trim();
                    let revision = if token.is_empty() {
                        self.data
                            .configured(&key)
                            .and_then(|c| c.youtube.clone())
                            .filter(|rev| !enabled || !session_keys::Service::YouTube.missing(rev))
                            .ok_or("Enter the YouTube API key for this session.")?
                    } else {
                        let revision = id();
                        youtube::credential(&revision, Some(token))?;
                        revision
                    };
                    Connection {
                        id: key.clone(),
                        name,
                        youtube: Some(revision),
                        ..Default::default()
                    }
                } else if self.get("connection_type") == "Cloudflare Pages" {
                    let token = self.get("password").trim();
                    let mut dest = publish::Destination {
                        account: self.get("cf_account").trim().into(),
                        project: self.get("cf_project").trim().into(),
                        branch: self.get("cf_branch").trim().into(),
                        revision: previous
                            .as_ref()
                            .map(|c| c.revision.clone())
                            .unwrap_or_else(id),
                    };
                    dest.validate()?;
                    if !token.is_empty() {
                        dest.revision = id();
                        dest.credential(Some(token))?;
                    } else if previous.as_ref() != Some(&dest)
                        || (enabled && session_keys::Service::Pages.missing(&dest.revision))
                    {
                        return Err("Enter the API token for this destination.".into());
                    }
                    Connection {
                        pages: Some(dest),
                        id: key.clone(),
                        name,
                        ..Default::default()
                    }
                } else {
                    let raw = std::path::Path::new(self.get("folder"));
                    let folder = if enabled {
                        std::fs::canonicalize(raw).map_err(|_| "Select an existing folder.")?
                    } else if raw.is_absolute() {
                        raw.to_owned()
                    } else {
                        return Err("Choose an absolute project folder.".into());
                    };
                    if enabled && !folder.is_dir() {
                        return Err("Choose a folder.".into());
                    }
                    let mut check = vec![];
                    let command = self.get("check_command").trim();
                    if !command.is_empty() {
                        let path = std::path::Path::new(command);
                        if !path.is_absolute() || enabled && !path.is_file() {
                            return Err("Choose an absolute path to the check program.".into());
                        }
                        check.push(command.to_owned());
                        check.extend(self.get("check_args").lines().map(String::from));
                    }
                    Connection {
                        project_path: None,
                        repository: None,
                        validation: Vec::new(),
                        execution: None,
                        local: None,
                        youtube: None,
                        pages: None,
                        readable: paths::parse(self.get("readable"), true)?,
                        write_paths: paths::parse(self.get("write_paths"), false)?,
                        immutable: paths::parse(self.get("immutable"), false)?,
                        check_outputs: paths::parse(self.get("check_outputs"), false)?,
                        releases: self.yes("releases"),
                        draft_pages: self.yes("releases") && self.yes("draft_pages"),
                        draft_files: self.yes("releases") && self.yes("draft_files"),
                        report: self.get("report").trim().into(),
                        manifest: self.get("manifest").trim().into(),
                        check,
                        id: key.clone(),
                        name,
                        folder: folder.to_string_lossy().into_owned(),
                        writable: !self.get("write_paths").trim().is_empty(),
                        auto_save_files: self.yes("auto_save_files"),
                        shell: self.yes("shell"),
                    }
                };
                self.clear_passwords();
                c.path_config()?;
                if enabled {
                    crate::releases::validate(&c)?;
                }
                if self.data.model_connection == key && (!enabled || old_local != c.local) {
                    self.data.model_connection.clear();
                    self.data.server.clear();
                    self.data.model.clear();
                    self.data.models.clear();
                }
                if c.releases && self.data.managed_folders().contains(&key) {
                    return Err(
                        "Edit the linked Repository connection to change release settings.".into(),
                    );
                }
                if let Some(repo) = &c.repository
                    && !repository::managed(&self.data.connections, &repo.files)
                {
                    for job in self
                        .jobs
                        .values()
                        .filter(|j| j.connections.contains(&repo.files))
                    {
                        job.cancel(failure::StopCause::Access);
                    }
                }
                if let Some(existing) = self.data.configured(&key).cloned() {
                    if !enabled
                        || c.repository != existing.repository
                        || c.execution != existing.execution
                        || c.local != existing.local
                        || c.youtube != existing.youtube
                        || c.pages != existing.pages
                        || c.readable != existing.readable
                        || c.write_paths != existing.write_paths
                        || c.immutable != existing.immutable
                        || c.shell != existing.shell
                        || c.writable != existing.writable
                        || c.auto_save_files != existing.auto_save_files
                        || c.folder != existing.folder
                        || c.check != existing.check
                        || c.check_outputs != existing.check_outputs
                        || c.releases != existing.releases
                        || c.draft_pages != existing.draft_pages
                        || c.draft_files != existing.draft_files
                        || c.report != existing.report
                        || c.manifest != existing.manifest
                    {
                        for job in self.jobs.values().filter(|j| j.connections.contains(&key)) {
                            job.cancel(failure::StopCause::Access);
                        }
                        // A saved change in scope also revokes the draft project's selection.
                        for parent in &mut self.parents {
                            parent.fields.remove(&format!("conn/{key}"));
                        }
                        self.panel.sessions.revoke(&key);
                        if self.folder == key {
                            self.terminal = None;
                        }
                        for p in &mut self.data.projects {
                            p.connections.retain(|id| id != &key);
                        }
                        for r in &mut self.data.agents {
                            if r.settings.connections.contains(&key) {
                                r.settings.scheduled = false;
                                r.settings.connections.retain(|id| id != &key);
                            }
                        }
                    }
                    if existing.local != c.local
                        || existing.youtube != c.youtube
                        || existing.pages != c.pages
                    {
                        retired = Some(existing);
                    }
                } else if enabled
                    && c.local.is_none()
                    && let Some(project) = self
                        .parents
                        .last_mut()
                        .filter(|p| p.modal == Modal::Project)
                {
                    project.fields.insert(format!("conn/{key}"), "true".into());
                }
                self.connection_status.clear();
                self.data.put_connection(c, enabled);
            }
            Some(Modal::Agent) => {
                if self.needs_file_selection() {
                    return Err("Select a file path or clear File paths.".into());
                }
                let a = self.agent()?;
                let previous = self.data.agents.iter().find(|r| r.id == a.id);
                contexts::check_limit(
                    a.policy.record_limit,
                    previous.map(|r| r.settings.policy.record_limit),
                )?;
                if (a.policy.repairs == 0
                    && !previous.is_some_and(|r| r.settings.policy.repairs == 0))
                    || (a.policy.unchanged == 0
                        && !previous.is_some_and(|r| r.settings.policy.unchanged == 0))
                {
                    return Err("Use 1 to 20 repair attempts and unchanged results.".into());
                }
                a.validate(&self.data)?;
                self.save_consent(&a)?;
                let saved_agent = a.id.clone();
                self.data.invalidate_preview_queue(&a);
                if let Some(old) = self.data.agents.iter_mut().find(|a| a.id == key) {
                    if old
                        .settings
                        .connections
                        .iter()
                        .any(|k| !a.connections.contains(k))
                        || old.settings.tools.iter().any(|k| !a.tools.contains(k))
                        || old
                            .settings
                            .policy
                            .agent_contexts
                            .iter()
                            .any(|id| !a.policy.agent_contexts.contains(id))
                        || old.settings.policy.private_tree != a.policy.private_tree
                        || old
                            .settings
                            .policy
                            .upstream
                            .iter()
                            .any(|k| !a.policy.upstream.contains(k))
                    {
                        for c in self.data.chats.iter().filter(|c| c.agent == key) {
                            if let Some(job) = self.jobs.get(&c.id) {
                                job.cancel(failure::StopCause::Access);
                            }
                        }
                    }
                    *old = a.into()
                } else {
                    self.data.agents.push(a.into())
                }
                self.data.restore_schedules(now());
                self.data.prune_context_queue();
                self.panel.agent_page = saved_agent;
                self.tab = Tab::Agents;
                self.go(View::Agents);
            }
            Some(Modal::Chat) => {
                if self.yes("rename_chat") {
                    let c = self
                        .data
                        .chats
                        .iter_mut()
                        .find(|c| c.id == key)
                        .ok_or("Chat unavailable.")?;
                    c.title = name;
                } else {
                    self.move_from_dialog(&key)?;
                }
            }
            Some(Modal::Page) => {
                self.validate_page_edit(&key)?;
                let html = self.get("html").to_string();
                if html.trim().is_empty() {
                    return Err("Enter page content.".into());
                }
                if let Some(p) = self.data.pages.iter_mut().find(|p| p.id == key) {
                    if p.private_tree {
                        return Err("Private previews can only be updated by their agent.".into());
                    }
                    p.title = name;
                    p.html = html
                } else {
                    self.data.pages.push(Page {
                        assets: String::new(),
                        private_tree: false,
                        id: key.clone(),
                        title: name,
                        html,
                        owner: self.owner(),
                    })
                }
                if let Some(c) = self
                    .data
                    .chats
                    .iter_mut()
                    .find(|c| c.id == self.data.current)
                {
                    c.preview_page = key.clone();
                    self.panel.closed_previews.remove(&self.data.current);
                }
                self.page = key;
                self.remember_task(browser_pages::Selection::Preview);
                self.go(View::Page)
            }
            None if self.view == View::Brand => {
                self.data.brand = self.get("brand").trim().to_owned();
                if self.data.brand.is_empty() {
                    self.data.brand = "Koala".into()
                }
                if self.trail.is_empty() {
                    self.show_view(View::Settings);
                } else {
                    self.restore_route(cx);
                }
            }
            None if self.view == View::Model => {
                let field = match self.editor.key.as_str() {
                    "ctx" => "ctx",
                    "tool_limit" => "tool_limit",
                    "system" => "system",
                    "agent_temp" | "temperature" | "top_p" | "tokens" | "keep_alive" | "seed" => {
                        "advanced"
                    }
                    _ => return Ok(()),
                };
                return self.save_request_setting(field, None);
            }
            _ => {}
        }
        let changed_view = from_chat_actions.filter(|_| self.modal.is_none());
        self.finish_editor();
        if let Some(key) = changed_view {
            self.return_to_sidebar(&self.chat_return(&key));
        }
        self.persist();
        if self.profile.is_some()
            && !self.dirty
            && let Some(c) = retired
        {
            if let Some(local) = c.local {
                engine::remove_key(&local.reference())?;
            }
            if let Some(revision) = c.youtube {
                youtube::credential(&revision, Some(""))?;
            }
            if let Some(dest) = c.pages {
                dest.credential(Some(""))?;
            }
        }
        Ok(())
    }
    fn workspace_assistance(&self) -> Option<(&str, &browser::Help)> {
        if let Some((id, task)) = self.panel.assistance.get_key_value(&self.data.current) {
            return Some((id, task));
        }
        let owner = self.data.overview_agent()?;
        self.data
            .chats
            .iter()
            .filter(|c| !c.archived && c.agent == owner)
            .filter(|c| {
                self.jobs
                    .get(&c.id)
                    .is_some_and(|job| !job.stop.load(Ordering::Acquire))
            })
            .filter_map(|c| self.panel.assistance.get(&c.id).map(|task| (c, task)))
            .max_by_key(|(c, _)| c.updated)
            .map(|(c, task)| (c.id.as_str(), task))
    }
    fn remember_workspace_mode(&mut self, mode: View) {
        if let Some(owner @ browser_pages::Owner::Chat { .. }) =
            browser_pages::Owner::current(&self.data)
        {
            self.panel.workspace_modes.insert(owner, mode);
        }
    }
    fn remember_task(&mut self, selection: browser_pages::Selection) {
        if let Some(owner @ browser_pages::Owner::Chat { .. }) =
            browser_pages::Owner::current(&self.data)
        {
            self.panel.workspace_tasks.insert(owner, selection);
        }
    }

    fn restore_web_task(&mut self, explicit: bool) {
        let selection = browser_pages::Owner::current(&self.data)
            .and_then(|owner| self.panel.workspace_tasks.get(&owner).copied());
        let manual = self.platform.locations.get(&self.data).is_some();
        if explicit && self.can_resume_website() {
            self.show_web_workspace();
            return;
        }
        if self.workspace_assistance().is_none() {
            match selection {
                Some(browser_pages::Selection::Manual) if manual => {
                    self.show_web_workspace();
                    return;
                }
                Some(browser_pages::Selection::Reader { index, count })
                    if self
                        .data
                        .chat()
                        .is_some_and(|c| c.sources_open.len() == count)
                        && self.open_source(Some(index)) =>
                {
                    return;
                }
                _ => {}
            }
        }
        if !self.open_preview() && (explicit || manual) {
            self.show_web_workspace();
        }
    }

    // Called only on explicit navigation. Opening the app must not visit a saved site.
    fn restore_selected_workspace(&mut self, explicit: bool) {
        let hidden = self.data.overview_agent().map_or_else(
            || self.panel.closed_previews.contains(&self.data.current),
            |id| self.panel.hidden_agent_workspaces.contains(id),
        );
        let mode = browser_pages::Owner::current(&self.data)
            .and_then(|owner| self.panel.workspace_modes.get(&owner).copied());
        if hidden || self.workspace_assistance().is_some() {
            return;
        }
        if mode == Some(View::Files) || self.tab == Tab::Code && mode.is_none() {
            self.go(View::Files);
        } else {
            self.restore_web_task(explicit);
        }
    }
    fn open_preview(&mut self) -> bool {
        if self.workspace_assistance().is_some() {
            return false;
        }
        if let Some(agent) = self.data.overview_agent() {
            if self.panel.hidden_agent_workspaces.contains(agent) {
                return false;
            }
            let Some(run) = self
                .data
                .chats
                .iter()
                .filter(|c| {
                    !c.archived
                        && c.agent == agent
                        && !c.preview_page.is_empty()
                        && self
                            .data
                            .pages
                            .iter()
                            .any(|p| p.id == c.preview_page && p.owner == agent)
                })
                .max_by_key(|c| c.updated)
            else {
                return false;
            };
            self.page = run.preview_page.clone();
            self.go(View::Page);
            return true;
        }
        let Some(c) = self.data.chat() else {
            return false;
        };
        if self.panel.closed_previews.contains(&c.id) || c.archived {
            return false;
        }
        if c.preview_page.is_empty() {
            return self.open_source(None);
        }
        let owner = self.owner();
        if !self
            .data
            .pages
            .iter()
            .any(|p| p.id == c.preview_page && p.owner == owner)
        {
            return false;
        }
        self.page = c.preview_page.clone();
        self.remember_task(browser_pages::Selection::Preview);
        self.go(View::Page);
        true
    }
    fn page_allowed(&self, p: &Page) -> bool {
        if self.showing_agents() {
            return self.data.overview_agent() == Some(p.owner.as_str());
        }
        if let Some(chat) = self.data.chat() {
            if chat.archived {
                return false;
            }
            if !chat.agent.is_empty() {
                return p.owner == chat.agent;
            }
            if chat.project != self.data.project {
                return false;
            }
        } else if !self.data.current.is_empty() {
            return false;
        }
        !p.private_tree && self.data.project != REFLECTION && p.owner == self.owner()
    }
    fn scoped_page(&self, key: &str) -> Option<&Page> {
        self.data
            .pages
            .iter()
            .find(|p| p.id == key && self.page_allowed(p))
    }
    fn can_create_page(&self) -> bool {
        if let Some(owner) = self.data.overview_agent() {
            return self.showing_agents()
                && self.data.agents.iter().any(|a| {
                    a.id == owner
                        && !a.settings.policy.private_tree
                        && a.settings.tools.iter().any(|tool| tool == "save_page")
                });
        }
        self.data.chat().is_some_and(|c| {
            !c.archived
                && c.agent.is_empty()
                && c.project == self.data.project
                && c.project != REFLECTION
        })
    }
    fn validate_page_edit(&self, key: &str) -> Result<()> {
        if self.data.agents.iter().any(|a| {
            a.id == self.owner() && a.settings.policy.update_preview && self.agent_busy(&a.id)
        }) {
            return Err("Wait for the page update to finish before saving or deleting.".into());
        }
        if self.owner() != self.get("page_owner") {
            return Err("Return to the original workspace.".into());
        }
        if let Some(page) = self.data.pages.iter().find(|p| p.id == key) {
            if !self.page_allowed(page) || page.private_tree {
                return Err("Page unavailable.".into());
            }
            if page.revision() != self.get("page_revision") || page.title != self.get("page_title")
            {
                return Err("The page changed. Reopen it before editing.".into());
            }
        } else if !self.get("page_revision").is_empty() || !self.can_create_page() {
            return Err("Page unavailable.".into());
        }
        Ok(())
    }
    fn owner(&self) -> String {
        if let Some(agent) = self.data.overview_agent() {
            return agent.into();
        }
        if let Some(c) = self.data.chat().filter(|c| !c.agent.is_empty()) {
            return c.agent.clone();
        }
        if self.data.project.is_empty() {
            self.data.current.clone()
        } else {
            self.data.project.clone()
        }
    }
    fn start(&mut self, key: String, cx: &mut Context<Self>) -> Result<()> {
        self.start_turn(key, false, cx)
    }
    fn start_turn(&mut self, key: String, shared: bool, cx: &mut Context<Self>) -> Result<()> {
        if self
            .panel
            .hidden_error
            .as_ref()
            .is_some_and(|(id, _, _)| *id == key)
        {
            self.panel.hidden_error = None;
        }
        if self.jobs.contains_key(&key) {
            return Err("A reply is in progress.".into());
        }
        let c = self
            .data
            .chats
            .iter()
            .find(|c| c.id == key)
            .ok_or("Choose a chat.")?;
        if !c.agent.is_empty() && self.agent_busy(&c.agent) {
            return Err("This agent is already running.".into());
        }
        if c.agent.is_empty() && c.request_history().next().is_none() {
            return Err("Enter a new message in this project.".into());
        }
        let mut scope = if shared {
            self.data.shared_scope(c)?
        } else {
            self.data.scoped(c)?
        };
        if !shared && let Some(profile) = &self.profile {
            assets::bind_programs(profile, c, &mut scope);
        }
        scope.grants.search_health = self.search_health.scoped(c);
        let stop = Cancel::default();
        if scope.tools.iter().any(|t| t == "project_checks") {
            scope.grants.check_jobs.attach(stop.clone(), c);
        }
        let (mut body, saved_operations) = self.data.request_with_count(c, &scope)?;
        scope.grants.retry_observations = self.data.retry_observations(c, &scope)?;
        self.data.prepare_chat(c, &mut scope, &mut body)?;
        scope.grants.pending_review = self.data.pending_review(c, &scope)?;
        let checkpoint = if c.agent.is_empty() {
            None
        } else {
            let mut checkpoint = self.data.begin_run(c, &scope)?;
            checkpoint.saved_operations = Some(saved_operations);
            Some(checkpoint)
        };
        let assess_tree = scope.grants.plan.is_some();
        let paused = engine::Pause::default();
        let task = engine::Task {
            paused: paused.clone(),
            server: self.data.selected_server()?,
            body,
            connections: self.data.folders(&scope),
            scope,
            owner: if !c.agent.is_empty() {
                c.agent.clone()
            } else if !c.project.is_empty() {
                c.project.clone()
            } else {
                key.clone()
            },
        };
        self.jobs.insert(
            key.clone(),
            Pending {
                snapshot: self.data.request_snapshot(c),
                progress: Default::default(),
                started_at: now(),
                using_tools: !task.scope.tools.is_empty(),
                first_event: c.events.len(),
                connections: task.scope.connections.clone(),
                mail_threads: task.scope.grants.policy.mail_threads && c.retry_of.is_empty(),
                mail_start: task
                    .scope
                    .grants
                    .mail_progress
                    .enabled
                    .then_some(c.events.len()),
                delivery: if c.messages.len() == 1 {
                    task.scope.grants.policy.delivery_project.clone()
                } else {
                    String::new()
                },
                assess_tree,
                paused,
                stop: stop.clone(),
                stop_cause: Default::default(),
                start: Instant::now(),
                output: String::new(),
                reasoning: String::new(),
            },
        );
        if let Some(checkpoint) = checkpoint {
            let chat = self.data.chats.iter_mut().find(|c| c.id == key).unwrap();
            chat.run_summary = None;
            chat.checkpoint = checkpoint;
            chat.error.clear();
        }
        self.persist();
        if self.dirty && self.profile.is_some() {
            self.jobs.remove(&key);
            if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) {
                c.checkpoint.running = false;
            }
            return Err("Cannot save the request. Check workspace storage.".into());
        }
        if let Some(c) = self
            .data
            .chats
            .iter_mut()
            .find(|c| c.id == key && c.agent.is_empty())
        {
            c.prepare_reply();
        }
        if key == self.data.current {
            self.scroll = true;
            if self.editor.key == "prompt" && self.active_run() {
                self.editor = Editor::default();
            }
        }
        self.worker(key, cx, move |tx| task.run(tx, stop));
        Ok(())
    }
    fn worker(
        &self,
        key: String,
        cx: &mut Context<Self>,
        f: impl FnOnce(&async_channel::Sender<Event>) -> Result<()> + std::marker::Send + 'static,
    ) {
        let (tx, rx) = async_channel::bounded(128);
        std::thread::spawn(move || {
            let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| f(&tx)))
                .unwrap_or_else(|_| Err("The model worker stopped.".into()));
            let _ = tx.send_blocking(Event::End(result));
        });
        cx.spawn(async move |this, cx| {
            while let Ok(e) = rx.recv().await {
                if !this
                    .update(cx, |app, cx| {
                        if app.blocked {
                            return false;
                        }
                        app.receive(&key, e);
                        cx.notify();
                        true
                    })
                    .unwrap_or(false)
                {
                    break;
                }
            }
        })
        .detach();
    }
    fn following_reply(&self) -> bool {
        self.history.max_offset().y + self.history.offset().y <= px(12.)
    }
    fn receive(&mut self, key: &str, e: Event) {
        let visible = key == self.data.current && self.activity_visible();
        if key.is_empty() {
            match e {
                Event::Models(server, models) => {
                    self.cancel_model_test();
                    if !self.jobs.is_empty() {
                        self.error = "Wait for the current request to finish.".into();
                        return;
                    }
                    let previous = self.data.selected_server();
                    if let Err(error) = self.data.select_provider(&server, models) {
                        self.error = error;
                        return;
                    }
                    self.health.connected(&server);
                    if self.view == View::Model {
                        if self.editor.key == "key" || self.editor.key == "server" {
                            self.editor = Editor::default();
                        }
                        self.put("key", "");
                        self.put("saved_server", self.data.model_connection.clone());
                        self.put("server", self.data.server.clone());
                        if previous.as_ref() != Ok(&server) {
                            self.put("routine", "");
                            self.put("bench_url", self.data.server.clone());
                            self.put("bench_model", self.data.model.clone());
                            self.put(
                                "backend",
                                if self.data.server.trim_end_matches('/').ends_with("/v1") {
                                    "llama.cpp"
                                } else {
                                    "Ollama"
                                },
                            );
                        }
                    }
                    if !self.data.model.is_empty() && !self.data.models.contains(&self.data.model) {
                        self.error = format!(
                            "The server did not list the selected model: {}.",
                            self.data.model
                        );
                    }
                    self.persist();
                }
                Event::End(r) => {
                    self.server_check = false;
                    let switching = self.form.remove("switch_to_custom").as_deref() == Some("true");
                    if let Err(e) = r {
                        // If the previous local URL no longer responds, let the
                        // user correct it without replacing the active provider.
                        if switching
                            && self.view == View::Model
                            && self.modal.is_none()
                            && self.panel.overlay.is_none()
                        {
                            let url = self.data.custom_server().0.to_owned();
                            self.put("key", "");
                            self.put("server", url);
                            self.put("saved_server", "");
                            self.put("server_expanded", "true");
                            self.focus_field("server");
                        }
                        self.error = e;
                    }
                }
                _ => {}
            }
            return;
        }
        if let Event::BrowserHelp(task) = e {
            if self
                .jobs
                .get(key)
                .is_some_and(|j| !j.stop.load(Ordering::Acquire))
            {
                if self.data.current == key
                    && self.view == View::Workspace
                    && !self.platform.browsing
                    && self.get("address").is_empty()
                {
                    self.put("address", task.url.clone());
                }
                if self.data.current == key {
                    self.platform.clear_review();
                    self.form.remove("browser_excerpt");
                }
                self.panel.assistance.insert(key.into(), task);
            }
            return;
        }
        if let Event::MailPermission(rule, reply) = e {
            // Save the current inspector record and any changes to permissions before authorizing.
            self.persist();
            let _ = reply.send(self.authorize_delivery(key, &rule));
            return;
        }
        // Pair a committed draft change with its receipt on the UI thread.
        // The diff never goes into model feedback or the raw tool response.
        if let Event::DraftSaved(record, mut change) = e {
            if self.jobs.contains_key(key)
                && let Some(chat) = self.data.chats.iter_mut().find(|c| c.id == key)
            {
                change.event = chat.events.len();
                chat.edits.push(change);
                self.receive(key, Event::Tool(record, None));
            }
            return;
        }
        if let Event::ProjectEdit(mut record, reply) = e {
            let outcome = (|| -> Result<serde_json::Value> {
                if !self.jobs.get(key).is_some_and(|job| {
                    !job.stop.load(Ordering::Acquire)
                        && job
                            .connections
                            .iter()
                            .any(|id| record["action"]["connection"] == *id)
                }) {
                    return Err("File save stopped.".into());
                }
                if self.dirty || self.profile.is_none() {
                    return Err("Save the workspace before changing files.".into());
                }
                if record["action"]["connection"] == self.folder
                    && record["action"]["path"] == self.file
                    && self.get("source") != self.original
                {
                    return Err("Save the open editor changes first.".into());
                }
                let edit = self.data.commit_project_file(key, &mut record)?;
                let result = record["result"].clone();
                if let Some(chat) = self.data.chats.iter_mut().find(|c| c.id == key) {
                    chat.edits.push(edit)
                }
                self.receive(key, Event::Tool(record, None));
                Ok(result)
            })();
            let _ = reply.send(outcome);
            return;
        }
        if let Event::Context(a, reply) = e {
            let mut result = if self
                .jobs
                .get(key)
                .is_some_and(|job| !job.stop.load(Ordering::Acquire))
            {
                self.data.context_action(key, &a)
            } else {
                Err("Stopped.".into())
            };
            if result.is_ok() {
                self.persist();
                if self.dirty {
                    result = Err("Context changed in memory but could not be saved.".into());
                }
            }
            let _ = reply.send(result);
            return;
        }
        let growth = match &e {
            Event::Tool(record, _)
                if record["error"].is_null()
                    && (record["action"]["tool"] == "research_plan"
                        && record["result"]["graph"]
                            .as_array()
                            .is_some_and(|rows| !rows.is_empty())
                        || record["action"]["tool"] == "family"
                            && matches!(
                                record["result"]["kind"].as_str(),
                                Some("person" | "relationship")
                            )) =>
            {
                self.data
                    .chats
                    .iter()
                    .find(|c| c.id == key)
                    .map(|c| tree_preview::Growth::before(&self.data, &c.agent))
            }
            _ => None,
        };
        let cli = match &e {
            Event::Tool(record, _)
                if record["action"]["tool"] == "code"
                    && record["error"].is_null()
                    && record["result"]["program"]["language"] != "HTML" =>
            {
                record["result"]["program"]["name"]
                    .as_str()
                    .map(|name| self.data.new_tool_id(name))
            }
            _ => None,
        };
        let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) else {
            return;
        };
        let Some(job) = self.jobs.get_mut(key) else {
            return;
        };
        let checkpoint = c.checkpoint.running
            && matches!(
                &e,
                Event::Request(_) | Event::Response(..) | Event::Tool(..) | Event::Decision(_)
            );
        match e {
            Event::Decision(mut v) => {
                if v["purpose"] == "history_summary"
                    && matches!(job.progress.model, run_steps::Phase::History(..))
                {
                    job.progress.model = run_steps::Phase::Waiting;
                }
                if v["error"].is_string() && v["failure"].is_object() {
                    v["recordedAt"] = json!(now());
                    v["firstEvent"] = json!(job.first_event);
                }
                if v["delivery"] == "Talk2Machine"
                    && let Some(k) = v["key"].as_str()
                    && matches!(
                        v["receipt"]["status"].as_str(),
                        Some("Sent" | "Denied" | "Unconfirmed")
                    )
                {
                    self.data.ext.saved_answers.remove(k);
                    self.data
                        .ext
                        .deliveries
                        .insert(k.into(), v["receipt"].clone());
                }
                c.events.push(v)
            }
            Event::Final(text) => job.output = text,
            Event::Assessing => job.progress.model = run_steps::Phase::Assessing,
            Event::HistorySegment(i, total) => {
                job.progress.model = run_steps::Phase::History(i, total)
            }
            Event::Attempt(e) => {
                c.events.push(json!({"retry":e}));
                job.progress.model = run_steps::Phase::Retry(
                    c.events
                        .iter()
                        .skip(job.first_event)
                        .filter(|v| v.get("retry").is_some())
                        .count(),
                );
            }
            Event::ChatRequest(body, mut saved) => {
                saved.bind(c.events.len(), &body);
                c.chat_retry = Some(saved);
                self.receive(key, Event::Request(body));
                return;
            }
            Event::Request(body) => {
                if matches!(job.progress.model, run_steps::Phase::Starting) {
                    job.progress.model = run_steps::Phase::Waiting;
                }
                c.error.clear();
                let mut event = job.snapshot.clone().unwrap_or_else(||json!({"project":c.project,"scope":if c.agent.is_empty(){"project"}else{"agent"}}));
                event["agent"] = json!(c.agent);
                event["time"] = json!(now());
                event["request"] = body;
                c.events.push(event);
            }
            Event::Chunk(s, r) => {
                job.output += &s;
                job.reasoning += &r;
            }
            Event::Response(s, r) => {
                job.progress.model = run_steps::Phase::Waiting;
                c.events
                    .push(json!({"response":s,"thinking":r,"recordedAt":now()}));
                job.output = s;
                job.reasoning = r;
            }
            Event::ToolStarted(name) => job.progress.tool = Some(name),
            Event::Tool(mut result, mut page) => {
                let active = job.progress.tool.take();
                if result.is_object() {
                    result["recordedAt"] = json!(now());
                }
                if result["action"]["tool"] == "local_preview"
                    && page.is_some()
                    && let Some(artifact) = result["action"]["artifactId"].as_str()
                    && !self.data.pages.iter().any(|p| {
                        !p.private_tree && p.assets.is_empty() && assets::artifact_id(p) == artifact
                    })
                {
                    page = None;
                    c.error = "The saved page changed while it was being checked.".into();
                    result["error"] = json!(c.error);
                    job.cancel(failure::StopCause::Page);
                }
                if result["action"]["tool"] == "read_sources" && result["result"].is_object() {
                    sources::persist(&mut self.data.ext, &c.agent, &mut result["result"]);
                }
                if let Some(profile) = &self.profile
                    && (result["action"]["tool"] == "code"
                        && result["result"]["program"].is_object()
                        || result["action"]["tool"] == "fab_lab"
                            && result["result"]["definition"].is_object())
                    && let Err(err) = profile.save_program(key, &mut result)
                {
                    result["result"]["folderError"] = json!(err);
                    self.error = err;
                }

                if let (Some(id), Some(profile)) = (cli, &self.profile)
                    && result["result"]["folder"].is_string()
                    && !job.stop.load(Ordering::Acquire)
                {
                    match profile.cli_definition(id, &result) {
                        Ok(definition) => {
                            result["result"]["toolId"] = json!(definition.id);
                            self.data.ext.catalog.push(definition);
                        }
                        Err(reason) => {
                            result["result"]["toolError"] = json!(reason);
                            self.error = format!("Program saved. {reason}");
                        }
                    }
                }
                if let Some(profile) = &self.profile
                    && result["result"]["template"] == python_tools::MARKDOWN
                    && result["result"]["status"] == 0
                    && result["error"].is_null()
                    && let Some(tool) = self
                        .data
                        .ext
                        .catalog
                        .iter()
                        .find(|d| result["action"]["tool"] == d.id)
                    && let Err(err) = profile.copy_markdown(key, tool, &mut result)
                {
                    result["result"]["folderError"] = json!(err);
                    self.error = err;
                }
                if result["action"]["tool"] == "fab_lab"
                    && let Ok(d) =
                        serde_json::from_value::<Definition>(result["result"]["definition"].clone())
                    && !d.enabled
                    && !d.python.is_empty()
                    && d.command.is_empty()
                    && !self.data.ext.catalog.iter().any(|t| t.id == d.id)
                {
                    self.data.ext.catalog.push(d);
                }

                if result["action"]["tool"] == "research_plan"
                    && !c.agent.is_empty()
                    && let Some(updates) = result["result"]["graph"]
                        .as_array()
                        .filter(|v| !v.is_empty())
                    && let Err(e) = research_plan::apply(
                        self.data.ext.families.entry(c.agent.clone()).or_default(),
                        updates,
                    )
                {
                    c.error = e;
                }
                if matches!(
                    result["action"]["tool"].as_str(),
                    Some("family" | "save_finding")
                ) && !c.agent.is_empty()
                    && result["result"]["id"].is_string()
                    && let Err(e) = self
                        .data
                        .ext
                        .families
                        .entry(c.agent.clone())
                        .or_default()
                        .apply(&result["result"])
                {
                    c.error = e;
                }

                if let Some(tool) = active {
                    job.progress.model = if result["action"]["tool"] == tool
                        && result.get("result").is_some_and(|v| !v.is_null())
                        && result["result"]["folderError"].is_null()
                        && result["error"].is_null()
                        && !progress::failed(&result["result"], None)
                    {
                        run_steps::Phase::Completed(tool)
                    } else {
                        run_steps::Phase::Waiting
                    };
                }
                let generated = !job.stop.load(Ordering::Acquire)
                    && fabrication::generated_path(&result).is_some();
                let show_source = !job.stop.load(Ordering::Acquire) && c.track_source(&result);
                c.events.push(result);
                job.output.clear();
                job.reasoning.clear();
                if let Some(page) = page {
                    let saved = if let Some(old) = self.data.pages.iter_mut().find(|p| {
                        p.owner == page.owner
                            && p.title == page.title
                            && p.private_tree == page.private_tree
                    }) {
                        old.html = page.html;
                        old.assets = page.assets;
                        old.id.clone()
                    } else {
                        let id = page.id.clone();
                        self.data.pages.push(page);
                        id
                    };
                    if let Some(event) = c.events.last_mut().filter(|e| e.is_object()) {
                        event["workspacePage"] = json!(saved);
                    }
                    c.preview_page = saved;
                    if c.agent.is_empty() && !c.archived {
                        self.panel.workspace_tasks.insert(
                            browser_pages::Owner::Chat {
                                id: c.id.clone(),
                                project: c.project.clone(),
                            },
                            browser_pages::Selection::Preview,
                        );
                    }
                    self.dirty = true;
                    let overview = self.view == View::Agents
                        && !c.agent.is_empty()
                        && c.agent == self.panel.agent_page;
                    if (self.data.current == key || overview)
                        && self.modal.is_none()
                        && self.panel.overlay.is_none()
                        && !self.menu
                        && self.editor.marked.is_none()
                        && (overview
                            || self.view == View::Chat
                            || self.view == View::Workspace
                                && !self.platform.browsing
                                && self.get("address").is_empty()
                                && !self.yes("summary"))
                    {
                        self.open_preview();
                    }
                } else if show_source
                    && self.data.current == key
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && !self.menu
                    && self.editor.marked.is_none()
                    && !self.platform.browsing
                    && self.get("address").is_empty()
                    && (self.view == View::Chat
                        || self.view == View::Workspace && !self.yes("summary"))
                {
                    self.open_source(None);
                } else if generated && self.data.current == key {
                    self.follow_generated();
                }
            }
            Event::End(result) => {
                if result.is_ok() {
                    c.chat_retry = None;
                }
                c.checkpoint.running = false;
                self.panel.assistance.remove(key);
                if self.data.current == key {
                    self.platform.clear_review();
                    self.form.remove("browser_excerpt");
                }
                if let Err(e) = result {
                    c.error = e.clone();
                    if c.events.len() <= job.first_event
                        || !c
                            .events
                            .last()
                            .is_some_and(|v| v["error"] == e && v["failure"]["reason"].is_string())
                    {
                        let mut event =
                            json!({"error":e,"recordedAt":now(),"firstEvent":job.first_event});
                        if e == "Stopped."
                            && let Some(cause) = job.stop_cause.get()
                        {
                            event["failure"] = cause.record();
                        }
                        c.events.push(event);
                    }
                }
                if !c.error.is_empty()
                    && c.agent.is_empty()
                    && c.messages.last().is_some_and(|m| m.role == "user")
                {
                    // A tool round can end with a decision or intermediate
                    // output. Keep that material in the inspector only.
                    let stopped = job.stop.load(Ordering::Acquire);
                    if !stopped || (!job.using_tools && !job.output.is_empty()) {
                        let mut m = Message::new("assistant", String::new());
                        m.incomplete = true;
                        m.time = job.started_at;
                        m.event_range = Some([job.first_event, c.events.len()]);
                        m.saved_error = c.error.clone();
                        if !job.using_tools {
                            m.content = std::mem::take(&mut job.output);
                            m.reasoning = std::mem::take(&mut job.reasoning);
                        }
                        c.messages.push(m);
                    }
                } else if !job.output.is_empty() && c.error.is_empty() {
                    let mut m = Message::new("assistant", std::mem::take(&mut job.output));
                    if c.agent.is_empty() {
                        m.time = job.started_at;
                    }
                    m.reasoning = std::mem::take(&mut job.reasoning);
                    m.event_range = Some([job.first_event, c.events.len()]);
                    m.duration_ms = job.start.elapsed().as_millis() as u64;
                    c.messages.push(m);
                }
                c.updated = now();
                let threads = job.mail_threads;
                let mail_start = job.mail_start;
                let delivery = job.delivery.clone();
                if threads
                    && c.error.is_empty()
                    && let Some(start) = mail_start
                {
                    match self.data.deliver_threads(key, start, &delivery) {
                        Ok(()) => self.data.complete_mail(key, start, ""),
                        Err(e) => {
                            if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) {
                                c.error = e.clone();
                                c.events.push(
                                    json!({"error":e,"phase":"mail delivery","recordedAt":now()}),
                                );
                            }
                        }
                    }
                }
                let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) else {
                    return;
                };
                if c.error.is_empty()
                    && job.assess_tree
                    && let Some(lib) = self.data.ext.families.get(&c.agent)
                    && let Some(plan) = self.data.ext.plans.get_mut(&c.agent)
                    && let Some(events) = c.events.get(job.first_event..)
                {
                    plan.finish(lib, events);
                }
                if c.error.is_empty() && !c.agent.is_empty() && self.data.paused_until <= now() {
                    for a in &self.data.agents {
                        if a.settings.policy.update_preview
                            && !a.settings.policy.private_tree
                            && a.settings.policy.upstream.contains(&c.agent)
                            && !self.data.ext.queue.contains(&a.id)
                        {
                            self.data.ext.queue.push(a.id.clone());
                        }
                    }
                }
                c.unread = !visible;
                if let Some(a) = self.data.agents.iter_mut().find(|a| a.id == c.agent) {
                    a.research_finished(c, now(), job.stop_cause.get());
                    if let Some(settings) = c.checkpoint.comparison.as_mut() {
                        settings.next = a.next_run;
                    }
                    self.data.ext.evals.snapshot(c, &a.settings.kind);
                }
                let follow = !c.agent.is_empty()
                    && key == self.data.current
                    && self.view == View::Chat
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && !self.menu
                    && self.editor.key.is_empty();
                self.jobs.remove(key);
                if follow {
                    self.focus_field("prompt");
                }
                if !threads {
                    if !delivery.is_empty() {
                        self.data.deliver_run(key, &delivery);
                    }
                    if let Some(start) = mail_start {
                        self.data.complete_mail(key, start, &delivery);
                    }
                }
                if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) {
                    run_report::finish(c);
                }
                self.persist();
            }
            _ => {}
        }
        if let Some(growth) = growth {
            growth.finish(&mut self.data);
        }
        if checkpoint {
            self.persist();
            if self.profile.is_some()
                && let Some(job) = self.jobs.get_mut(key)
            {
                if self.dirty {
                    job.cancel(failure::StopCause::Save);
                } else {
                    job.progress.saved = Some(now());
                }
            }
        }
        if key == self.data.current && self.following_reply() {
            self.scroll = true;
        }
    }
    fn run(&mut self, key: &str, manual: bool, cx: &mut Context<Self>) -> Result<()> {
        self.attempt(key, manual, None, Trigger::Standard, cx)
    }
    fn attempt(
        &mut self,
        key: &str,
        manual: bool,
        retry: Option<(String, String)>,
        trigger: Trigger,
        cx: &mut Context<Self>,
    ) -> Result<()> {
        if self.agent_busy(key) {
            return Err("This agent is already running.".into());
        }
        let started = now();
        let clock =
            self.data
                .task_start(key, retry.as_ref().map(|(id, _)| id.as_str()), started)?;
        let record = self
            .data
            .agents
            .iter_mut()
            .find(|a| a.id == key)
            .ok_or("Agent unavailable.")?;
        record.started(
            started,
            retry.is_none() && !matches!(trigger, Trigger::Context | Trigger::Preview),
        );
        let a = record.agent();
        let ready = if self.data.model.is_empty() {
            Err("Connect a model in Settings first.".to_string())
        } else {
            a.validate(&self.data)
        };
        let prev = (self.data.current.clone(), self.data.project.clone());
        self.data.new_chat(String::new(), key.to_owned());
        let chat = &mut self.data.chats[0];
        chat.title = a.name.clone();
        chat.task_clock = Some(clock);
        chat.unread = !manual;
        match trigger {
            Trigger::Preview => {
                let mut event = json!({"outputTrigger":a.policy.upstream,"time":now()});
                if a.policy.private_tree
                    && let [source] = a.policy.upstream.as_slice()
                {
                    event["previewTrigger"] = json!(source);
                }
                chat.events.push(event);
            }
            Trigger::Context => chat.events.push(json!({"contextTrigger":true})),
            Trigger::Browser => chat
                .events
                .push(json!({"browserTrigger":true,"time":now()})),
            Trigger::Standard => {}
        }
        let feedback = retry.map(|(source, text)| {
            chat.retry_of = source;
            text
        });
        chat.run_task = a.assignment();
        if let Some(text) = feedback.as_ref().filter(|s| !s.trim().is_empty()) {
            chat.run_task.push_str("\n\nRetry instructions\n");
            chat.run_task.push_str(text);
        }
        chat.messages.push(Message::new(
            "user",
            feedback.filter(|s| !s.trim().is_empty()).map_or_else(
                || "Run the saved task.".into(),
                |f| format!("Run the saved task. Instructions for this retry:\n{f}"),
            ),
        ));
        let target = chat.id.clone();
        if manual {
            self.go(View::Chat);
        } else {
            (self.data.current, self.data.project) = prev;
        }
        let result = ready.and_then(|()| self.start(target.clone(), cx));
        if let Err(reason) = &result {
            let c = self.data.chats.iter_mut().find(|c| c.id == target).unwrap();
            if let Some(record) = self.data.agents.iter_mut().find(|a| a.id == key) {
                record.stop_continuous();
            }
            c.error = reason.clone();
            c.events
                .push(json!({"error":reason,"phase":"setup","time":now()}));
            self.data.ext.evals.snapshot(c, &a.kind);
            run_report::finish(c);
            self.persist();
        }
        result
    }
    fn locked_during_reply(&self, cmd: &Cmd) -> bool {
        if self.panel.bench_stop.is_some()
            && matches!(cmd,Extra(Operation::Dropdown(k)) if k=="backend")
        {
            return true;
        }
        if self.jobs.is_empty() || !self.jobs.contains_key(&self.data.current) {
            return false;
        }
        let locked = match cmd {
            New(_) | NewUnscoped | PickChatProject => self.view == View::Chat,
            Toggle(k) => matches!(k.as_str(), "option0" | "option1"),
            Select(id) => {
                *id != self.data.current
                    && matches!(self.view, View::Chat | View::Activity)
                    && self.tab != Tab::Agents
            }
            _ => false,
        };
        locked && self.data.chat().is_some_and(|c| c.agent.is_empty())
    }
    fn dispatch(&mut self, cmd: Cmd, cx: &mut Context<Self>) {
        if !matches!(
            cmd,
            Extra(Operation::FileChanges(_) | Operation::CloseChanges)
        ) {
            self.close_changes(false);
        }
        if self.locked_during_reply(&cmd) {
            return;
        }
        if self.editor.key.starts_with('#') && !matches!(cmd, Toggle(_)) {
            self.editor = Editor::default();
        }
        if !matches!(cmd, Extra(Operation::Dictate(_))) {
            self.stop_speech();
        }
        if self.blocked {
            return;
        }
        if self.path_dirty()
            && !matches!(
                cmd,
                SkipContent
                    | Save
                    | Extra(Operation::ProjectPath(_))
                    | Extra(Operation::Dropdown(_))
                    | Choose(_, _)
                    | Copy(_)
            )
        {
            self.error = "Save or discard the file changes first.".into();
            cx.notify();
            return;
        }
        if self.view == View::Files
            && self.panel.overlay.is_none()
            && !self.file.is_empty()
            && self.get("source") != self.original
            && matches!(
                cmd,
                Go(_)
                    | SetupModel
                    | LinkAddress(_)
                    | Nav(_)
                    | Browse(_, _)
                    | ChatFile(_, _, _)
                    | Select(_)
                    | New(_)
                    | NewUnscoped
                    | PickChatProject
                    | Extra(
                        Operation::Reflection
                            | Operation::CloseReflection
                            | Operation::AgentPage(_)
                            | Operation::OpenFile
                            | Operation::OpenProgram(_)
                            | Operation::OpenGenerated(..)
                            | Operation::Review(_)
                            | Operation::SwitchFile(_)
                            | Operation::CloseFile(_)
                    )
                    | ToggleWorkspace
                    | HideWorkspace
                    | SelectPage(_)
                    | WebMode
                    | Edit(_, _)
                    | Summary(_)
                    | RunPage(..)
                    | RunFile
                    | ExternalEditor
                    | Close
                    | Open(_, _)
                    | Extra(Operation::Show(panels::Layer::OpenPath, _))
            )
        {
            self.error = "Save or discard the file changes first.".into();
            cx.notify();
            return;
        }
        self.error.clear();
        self.panel.missing_tool = None;
        let previous_destination = self.empty_composer();
        let opener = self.catalog_opener();
        if let Err(e) = self.action(cmd, cx) {
            self.error = e;
        } else if let Some(key) = opener {
            self.restore_catalog_focus(key);
        }
        if let Some(before) = previous_destination
            && let Some(after) = self.empty_composer()
            && before != after
        {
            let text = self
                .panel
                .unsent
                .get(&after)
                .map(|d| d.text.clone())
                .unwrap_or_default();
            self.put("prompt", text);
            if self.editor.key == "prompt" {
                self.focus_field("prompt");
            }
        }
        if self.modal.is_none()
            && self.panel.overlay.is_none()
            && let Some((chat, tool)) = self.panel.return_to_tool.take()
            && chat == self.data.current
        {
            self.focus_field(&format!("#used-tool/{tool}"));
        }
        self.refresh_stats(false, cx);
        cx.notify();
    }
    fn expire_copy_notice(&mut self, now: Instant) -> bool {
        let error = self
            .panel
            .copied_failure
            .take_if(|(_, _, until)| *until <= now)
            .is_some();
        let response = self
            .panel
            .copied_response
            .take_if(|(_, _, _, until)| *until <= now)
            .is_some();
        error || response
    }

    fn reset_queue(&mut self) {
        self.panel.active_collapsed = false;
        self.panel.queue_project = None;
        self.put("queue_search", "");
    }
    fn action(&mut self, cmd: Cmd, cx: &mut Context<Self>) -> Result<()> {
        if !matches!(cmd, ToggleProviderMenu) {
            self.panel.provider_menu = false;
        }
        if !matches!(cmd, ToggleQueueFilter) {
            self.panel.queue_filter_open = false;
        }
        if !matches!(cmd, PickChatProject) {
            self.panel.pick_chat_project = false;
        }
        let file_menu = self.panel.file_menu.is_some();
        if !matches!(
            cmd,
            RunFile | ExternalEditor | PrepareFileShare(_) | ChatFile(_, _, true)
        ) && !matches!(&cmd,Toggle(k) if k=="filemenu")
        {
            self.panel.file_menu = None;
            if file_menu && matches!(cmd, Close) {
                return Ok(());
            }
        }
        if !matches!(cmd, Extra(Operation::Dropdown(_))) {
            self.panel.dropdown.clear()
        }
        self.remember_conversation();
        if self.data.project == REFLECTION
            && self.data.reflection.is_some()
            && (matches!(&cmd, SetupModel | New(_) | NewUnscoped)
                || matches!(&cmd, Go(v) if !matches!(v, View::Chat | View::Workspace | View::Page | View::Files)))
        {
            self.close_reflection()?;
        }
        match cmd {
            Extra(op @ (Operation::MarkRead(_) | Operation::MarkAll | Operation::MoreActivity)) => {
                return self.operation(op, cx);
            }
            Extra(op) => self.operation(op, cx)?,
            Nav(t) => {
                let keep_drawer = self.panel.mobile && self.menu;
                self.tab = t;
                if t == Tab::Agents {
                    self.panel.agent_page.clear();
                    self.data.current.clear();
                    self.data.project.clear();
                    self.go(View::Agents)
                } else {
                    self.restore_conversation(t == Tab::Code);
                    self.go(View::Chat);
                    self.restore_selected_workspace(false);
                }
                if keep_drawer {
                    self.menu = true;
                    self.focus_field(&format!("#area-tab/{t:?}"));
                }
            }
            ReviewSource => return self.start_review(),
            BackToSource => self.platform.clear_review(),
            Toggle(k) if k.starts_with("review_link/") => {
                let owner = &self.data.current;
                if self.view != View::Workspace
                    || self.modal.is_some()
                    || self.panel.overlay.is_some()
                    || self.platform.review_owner != *owner
                {
                    return Err("Reopen the requested source.".into());
                }
                let source = self
                    .panel
                    .assistance
                    .get(owner)
                    .ok_or("No pending browser task.")?;
                let page = self
                    .platform
                    .reviewed
                    .as_mut()
                    .filter(|p| p.url == source.url)
                    .ok_or("Review the page first.")?;
                let link = k
                    .strip_prefix("review_link/")
                    .and_then(|v| v.parse::<usize>().ok())
                    .and_then(|i| page.links.get_mut(i))
                    .ok_or("Link no longer available.")?;
                link.selected = !link.selected;
            }
            ResumeBrowser(_) | ShareSource => {
                let share = !matches!(cmd, ResumeBrowser(false));
                let send_page = matches!(cmd, ShareSource);
                let key = self.data.current.clone();
                let excerpt = self.get("browser_excerpt").trim().to_owned();
                if share {
                    if excerpt.len() > 12000 || excerpt.contains('\0') {
                        return Err("Enter up to 12 KB of public text.".into());
                    }
                    let c = self.data.chat().ok_or("Chat unavailable.")?;
                    if !self
                        .data
                        .scoped(c)?
                        .tools
                        .iter()
                        .any(|t| t == "research_browser")
                        || !self.data.available("research_browser")
                    {
                        return Err("Research Browser is no longer authorized.".into());
                    }
                }
                let reply = if send_page {
                    if self.view != View::Workspace
                        || self.modal.is_some()
                        || self.panel.overlay.is_some()
                        || self.platform.review_owner != key
                    {
                        return Err("Reopen the requested source.".into());
                    }
                    let task = self
                        .panel
                        .assistance
                        .get(&key)
                        .ok_or("No pending browser task.")?;
                    if task.saves
                        && (!self.data.available("research_plan")
                            || !self
                                .data
                                .scoped(self.data.chat().ok_or("Chat unavailable.")?)?
                                .tools
                                .iter()
                                .any(|t| t == "research_plan"))
                    {
                        return Err("Research Plan is no longer authorized.".into());
                    }
                    if self
                        .jobs
                        .get(&key)
                        .is_none_or(|job| job.stop.load(Ordering::Acquire))
                    {
                        return Err("The request ended.".into());
                    }
                    let page = self
                        .platform
                        .reviewed
                        .as_ref()
                        .ok_or("Review the page first.")?;
                    Ok(browser::Reply::Page(page.approved(&task.url)?))
                } else if share {
                    Ok(browser::Reply::Excerpt(excerpt))
                } else {
                    Err("Browser assistance cancelled.".into())
                };
                let task = self
                    .panel
                    .assistance
                    .remove(&key)
                    .ok_or("No pending browser task.")?;
                self.form.remove("browser_excerpt");
                self.editor = Editor::default();
                self.platform.reset_browser();
                self.form.remove("address");
                task.answer.send(reply).map_err(|_| "The request ended.")?;
            }
            ToggleActive => self.panel.active_collapsed = !self.panel.active_collapsed,
            ToggleSettled => self.panel.settled_open = !self.panel.settled_open,
            ToggleQueueFilter => {
                self.panel.queue_filter_open = !self.panel.queue_filter_open;
                self.panel.nav_scroll.set_offset(point(px(0.), px(0.)));
            }
            FilterQueue(project) => {
                self.panel.queue_project = project;
                self.panel.active_collapsed = false;
            }
            ClearQueueSearch => self.put("queue_search", ""),
            ToggleProviderMenu => {
                self.panel.provider_menu = !self.panel.provider_menu;
                self.put("provider_search", "");
                if !self.panel.provider_menu {
                    self.focus_field("#composer/provider");
                }
            }
            ToggleInspector => self.panel.inspector_open = !self.panel.inspector_open,
            ToggleWorkspace | HideWorkspace => {
                if matches!(cmd, ToggleWorkspace)
                    && let Some((id, help)) = self.workspace_assistance()
                    && (self.view != View::Workspace || id != self.data.current)
                {
                    let url = help.url.clone();
                    if id != self.data.current {
                        self.action(Select(id.to_owned()), cx)?;
                    }
                    self.go(View::Workspace);
                    self.put("address", url);
                } else if matches!(self.view, View::Page | View::Workspace | View::Files) {
                    self.park_website();
                    if self.showing_agents() {
                        if let Some(id) = self.data.overview_agent() {
                            self.panel.hidden_agent_workspaces.insert(id.to_owned());
                        }
                        self.go(View::Agents);
                    } else {
                        self.panel.closed_previews.insert(self.data.current.clone());
                        self.go(View::Chat);
                    }
                } else if matches!(cmd, ToggleWorkspace) {
                    if let Some(id) = self.data.overview_agent() {
                        self.panel.hidden_agent_workspaces.remove(id);
                    }
                    self.panel.closed_previews.remove(&self.data.current);
                    self.restore_selected_workspace(true);
                }
                self.focus_field("#workspace-toggle");
            }
            Go(v) => {
                if v == View::Files {
                    self.remember_workspace_mode(v);
                }
                self.go(v);
                if v == View::Model {
                    self.discover_models(false, cx);
                }
            }
            SetupModel => {
                let online = self.model_online();
                let pull = online && self.pull_server().is_ok();
                self.go(View::Model);
                if pull {
                    self.operation(
                        panels::Operation::Show(panels::Layer::Model, String::new()),
                        cx,
                    )?;
                } else if !online && self.get("saved_server").is_empty() {
                    self.put("server_expanded", "true");
                    self.focus_and_reveal("server");
                } else {
                    self.focus_and_reveal("#combo/provider");
                }
                self.discover_models(false, cx);
            }
            RefreshModels => self.discover_models(true, cx),
            RenameChat(key) => {
                self.panel.overlay = None;
                self.open(Modal::Chat, key);
                self.put("rename_chat", "true");
                self.put("from_chat_title", "true");
                self.focus_field("name");
            }
            EditProjectTools => {
                let project = self.tools_project().map(|p| p.id.clone());
                self.panel.overlay = None;
                self.open(Modal::Project, project.clone().unwrap_or_default());
                if project.is_none() {
                    self.put("name", "General");
                }
            }
            Open(m, k) => {
                self.panel.overlay = None;
                if m == Modal::Page {
                    if k.is_empty() {
                        if !self.can_create_page() {
                            return Err("Select a chat or a page builder first.".into());
                        }
                    } else if self.scoped_page(&k).is_none_or(|p| p.private_tree) {
                        return Err("Page unavailable.".into());
                    }
                }
                self.open(m, k);
                if self.modal == Some(Modal::Agent)
                    && (!self.data.ext.mail.is_empty()
                        || self.data.connections.iter().any(|c| c.folder_connection()))
                {
                    self.probe_agent(false, cx)?;
                }
            }
            Close
                if self.panel.overlay == Some(panels::Layer::Flow)
                    && !self.get("ext_detail").is_empty()
                    && !self.yes("ext_direct_error") =>
            {
                self.panel.error_detail = None;
                self.panel.model_stream = None;
                self.put("ext_detail", "");
                self.focus_field("ext_query");
            }
            Close
                if self.panel.overlay == Some(panels::Layer::Flow)
                    && self.yes("ext_return_run") =>
            {
                let tab = self.get("ext_return_tab").to_owned();
                let mode = self.get("ext_return_format").to_owned();
                self.operation(
                    Operation::Show(panels::Layer::Inspect, self.panel.key.clone()),
                    cx,
                )?;
                self.put("ext_tab", tab);
                self.put("ext_format", mode);
            }
            Close
                if self.panel.overlay == Some(panels::Layer::Publishing)
                    && self.yes("ext_public_preview") =>
            {
                self.form.remove("ext_public_preview");
                self.editor = Editor::default();
            }
            Close if self.removing_tool() => {
                self.form.remove("ext_remove_group");
                self.form.remove("ext_remove_tool");
                self.focus_field("ext_name");
            }
            Close => {
                if let Some(layer) = self.panel.overlay.take() {
                    if layer == panels::Layer::Inbox {
                        self.close_inbox();
                    }
                    self.panel.download = None;
                    self.panel.evidence_cache = Default::default();
                    self.panel.identity = Default::default();
                    self.panel.import = None;
                    self.editor = Editor::default();
                    self.clear_passwords();
                    let owner = match layer {
                        panels::Layer::Records => Some("project"),
                        panels::Layer::Runs => Some("agent"),
                        _ => None,
                    };
                    if let Some(owner) = owner {
                        self.focus_field(&format!("#row-menu/{owner}/{}", self.panel.key));
                    } else if layer == panels::Layer::Flow
                        && let Some(key) = self.failure_opener()
                    {
                        self.focus_field(&key);
                    }
                } else if !self.panel.section.is_empty() && self.modal == Some(Modal::Project) {
                    self.panel.section.clear();
                    self.editor = Editor::default();
                } else if self.menu {
                    self.menu = false;
                    if self.panel.mobile {
                        self.focus_field("#open-navigation")
                    }
                } else if self.modal == Some(Modal::Delete) {
                    self.modal = self.return_modal.take();
                    self.editor = Editor::default();
                } else if self.modal == Some(Modal::Demo) {
                    self.demo = Default::default();
                    self.finish_editor();
                    self.focus_field("#demo-open");
                } else if self.modal.is_some() {
                    self.finish_editor();
                } else if self.context_parent.is_some() {
                    self.swap_context_parent();
                    self.context_parent = None;
                    self.panel.context_drafts.clear();
                    self.panel.dropdown.clear();
                } else if self.data.project == REFLECTION && self.data.reflection.is_some() {
                    self.close_reflection()?;
                } else if self.mail_detail() || self.path_page() {
                    self.back_to_connectors();
                } else if matches!(self.view, View::Chat | View::Page | View::Workspace)
                    && let Some(agent) = self
                        .data
                        .chat()
                        .filter(|c| !c.agent.is_empty())
                        .map(|c| c.agent.clone())
                {
                    let id = if self.data.agents.iter().any(|a| a.id == agent) {
                        agent
                    } else {
                        String::new()
                    };
                    let run = self.data.current.clone();
                    let position = self.nav_entries(true, &id).iter().position(|c| c.id == run);
                    self.operation(Operation::AgentPage(id.clone()), cx)?;
                    if let Some(n) = position {
                        let count = self.panel.history_limit.entry(id).or_insert(24);
                        *count = (*count).max((n / 24 + 1) * 24);
                        self.focus_field(&format!("#run-history/{run}"));
                    }
                } else if self.showing_agents() && !self.panel.agent_page.is_empty() {
                    let owner = std::mem::take(&mut self.panel.agent_page);
                    self.show_view(View::Agents);
                    if self.data.agents.iter().any(|a| a.id == owner) {
                        self.focus_field(&format!("#agent-list/{owner}"));
                    }
                } else if !self.trail.is_empty() {
                    self.restore_route(cx);
                } else if self.showing_agents() {
                    self.action(Nav(Tab::Chats), cx)?;
                } else {
                    self.go(match self.view {
                        View::Evals | View::Contexts => View::Agents,
                        View::Model
                        | View::Network
                        | View::Tools
                        | View::Roadmap
                        | View::Architecture
                        | View::Brand
                        | View::Connections => View::Settings,
                        View::Page => View::Workspace,
                        View::Files => View::Chat,
                        _ if self.tab == Tab::Agents
                            && self.data.chat().is_none_or(|c| c.agent.is_empty()) =>
                        {
                            View::Agents
                        }
                        _ => View::Chat,
                    });
                }
            }
            SaveRequest(field) => self.save_request_setting(field, None)?,
            Save if self.view == View::Contexts
                && self.modal.is_none()
                && self.panel.overlay.is_none() =>
            {
                if self.panel.section == "Access" {
                    self.save_access()?;
                }
            }
            Save if self.path_page() => {
                if self.editor.key == "path_input" {
                    self.path_action(project_paths::Action::Add, cx)?;
                } else if self.path_editable("file_text") {
                    self.path_action(project_paths::Action::SaveFile, cx)?;
                }
            }
            Save if self.mail_detail() && self.panel.overlay.is_none() => {
                if self.get("mail_provider") == "Gmail"
                    && self.yes("ext_oauth")
                    && matches!(self.editor.key.as_str(), "oauth_client" | "client_secret")
                {
                    self.google_client(false, cx)?;
                } else if self.get("mail_id").is_empty()
                    || self.yes("ext_change")
                    || mail::sign_in_needed(self.get("mail_id"))
                {
                    self.begin_sign_in(
                        self.yes("ext_oauth")
                            && self.editor.key != "password"
                            && self.editor.key != "ext_email",
                        cx,
                    )?;
                }
            }
            Save if self.modal == Some(Modal::Project)
                && self.panel.overlay.is_none()
                && self.panel.section == "Manage connections" =>
            {
                return self.action(Close, cx);
            }
            Save if self.modal == Some(Modal::Delete) => return Ok(()),
            Save => {
                if self.panel.overlay.is_some() {
                    self.operation(Operation::Commit, cx)?
                } else {
                    self.save(cx)?
                }
            }
            PickChatProject => {
                if self.tab == Tab::Agents || self.panel.full || self.data.reflection.is_some() {
                    return self.action(New(String::new()), cx);
                }
                self.panel.pick_chat_project = !self.panel.pick_chat_project;
                if self.panel.pick_chat_project {
                    self.put("chat_project_query", "");
                    self.focus_field("chat_project_query");
                } else {
                    self.focus_field(&format!("#area-tab/{:?}", self.tab));
                }
            }
            NewUnscoped => {
                self.reset_queue();
                self.data.new_chat(String::new(), String::new());
                self.tab = Tab::Chats;
                self.go(View::Chat);
            }
            New(project) => {
                let project = if project == REFLECTION {
                    self.data.project.clone()
                } else {
                    project
                };
                let code = self
                    .data
                    .projects
                    .iter()
                    .find(|p| p.id == project)
                    .map_or(self.tab == Tab::Code, |p| p.code);
                self.data.begin_chat(&project, code)?;
                self.reset_queue();
                self.tab = if code { Tab::Code } else { Tab::Chats };
                self.go(if self.tab == Tab::Code {
                    View::Files
                } else {
                    View::Chat
                });
            }
            Select(key) => {
                let i = self
                    .data
                    .chats
                    .iter()
                    .position(|c| c.id == key)
                    .ok_or("Chat unavailable.")?;
                if self.data.chats[i].archived {
                    self.change_history(&[i], false)?;
                    self.panel.active_collapsed = false;
                }
                let c = &mut self.data.chats[i];
                c.unread = false;
                self.data.project = c.project.clone();
                self.data.current = key;
                self.tab = if !c.agent.is_empty() {
                    self.panel.agent_page = c.agent.clone();
                    Tab::Agents
                } else if self.data.project().is_some_and(|p| p.code) {
                    Tab::Code
                } else {
                    Tab::Chats
                };
                self.go(View::Chat);
                self.panel.tools_scroll = ScrollHandle::new();
                self.restore_selected_workspace(false);
            }
            Fold(key) => {
                if let Some(p) = self.data.projects.iter_mut().find(|p| p.id == key) {
                    p.folded = !p.folded;
                }
            }
            Run(key) => self.run(&key, true, cx)?,
            Toggle(k) if contexts::default_proposal(&k) => {
                self.put(&k, (self.get(&k) == "false").to_string());
            }
            Toggle(k) if k.starts_with("lead/") => self.share_lead(&k[5..])?,
            Toggle(k)
                if k == "ext_lines"
                    && matches!(
                        self.panel.overlay,
                        Some(panels::Layer::Flow | panels::Layer::Inspect)
                    ) =>
            {
                self.data.show_json_lines = !self.data.show_json_lines;
                self.put("ext_lines", self.data.show_json_lines.to_string());
                self.persist();
            }
            Toggle(k) if k.starts_with("remove_engine/") => self.remove_engine(&k)?,
            Toggle(k) if k == "filemenu" => return self.selected_menu(),
            Toggle(k) if k.starts_with("request-file/") => {
                if self.view != View::Network {
                    return Err("Open Network first.".into());
                }
                self.share
                    .as_mut()
                    .ok_or("Network access is off.")?
                    .toggle_request(&k["request-file/".len()..], &self.data)?;
            }
            Toggle(k) if k.starts_with("decline-request/") => {
                if self.view == View::Network
                    && let Some(service) = &mut self.share
                {
                    service.decline_request(&k["decline-request/".len()..], &self.data);
                }
            }
            Toggle(k) if k.starts_with("review-request/") => {
                return self.review_file_request(&k["review-request/".len()..], cx);
            }
            PrepareFileShare(token) => {
                let result = self.prepare_file_share(&token);
                self.panel.file_menu = None;
                result?;
                self.go(View::Network);
            }
            Toggle(k) if k.starts_with("file-copy/") => {
                if self.view != View::Network {
                    return Err("Open Network first.".into());
                }
                self.share
                    .as_mut()
                    .ok_or("Network access is off.")?
                    .toggle_file(&k, &self.data)?;
            }
            OpenNetwork => {
                let share = self.share.as_ref().ok_or("Network access is off.")?;
                if !cfg!(any(test, feature = "snapshots")) {
                    cx.open_url(&share.url);
                }
            }
            StopNetwork => self.stop_network(),
            Toggle(k) if k == "network" => {
                if self.share.is_some() {
                    self.stop_network();
                } else {
                    self.start_network();
                    if self.share.is_some() {
                        self.data.network_enabled = true;
                        self.persist();
                    }
                }
            }
            Toggle(k) if k.starts_with("run-share/") => {
                if let Some(service) = &mut self.share {
                    service.toggle_run(&k["run-share/".len()..], &self.data);
                }
            }
            Toggle(k) if k.starts_with("send-share/") => {
                if let Some(service) = &mut self.share {
                    service.toggle_send(&k["send-share/".len()..], &self.data);
                }
            }
            Toggle(k) if k.starts_with("edit-share/") => {
                if let Some(s) = &mut self.share {
                    s.toggle_write(&k[11..], &self.data);
                }
            }
            Toggle(k) if k.starts_with("share/") => {
                if let Some(s) = &mut self.share {
                    s.toggle(&k[6..], &self.data);
                }
            }
            Toggle(k) => {
                if let Some(i) = k
                    .strip_prefix("option")
                    .and_then(|s| s.parse::<usize>().ok())
                {
                    if i >= 4 {
                        return Err("Unknown option.".into());
                    }
                    let mut options = self.composer_options();
                    options[i] = !options[i];
                    if i == 3 {
                        self.data.set_metrics(options[3]);
                    } else if let Some(chat) = self
                        .data
                        .chats
                        .iter_mut()
                        .find(|c| c.id == self.data.current)
                    {
                        chat.options = Some(options);
                    } else if let Some(key) = self.empty_composer() {
                        self.panel.unsent.entry(key).or_default().options =
                            Some([options[0], options[1], options[2]]);
                    }
                } else {
                    if matches!(self.modal, Some(Modal::Agent | Modal::Project))
                        && k.starts_with("tool/")
                        && !self.yes(&k)
                        && self.selected("tool/").len() >= agent_form::TOOL_LIMIT
                    {
                        return Err("Choose up to sixteen tools.".into());
                    }
                    if self.modal == Some(Modal::Agent)
                        && let Some(id) = k.strip_prefix("conn/")
                        && self
                            .data
                            .connections
                            .iter()
                            .any(|c| c.id == id && c.folder_connection())
                    {
                        self.put("provider/files", "true");
                    }
                    if self.modal == Some(Modal::Agent) && k.starts_with("account/") {
                        self.reset_folders();
                    }
                    if k == "ext_oauth" && self.get("mail_provider") == "Gmail" {
                        self.clear_google_fields();
                        self.editor = Editor::default();
                    } else if k == "ext_authorize" || k == "ext_oauth" {
                        self.clear_passwords();
                        self.editor = Editor::default();
                    }
                    if matches!(k.as_str(), "server_expanded" | "server_key_expanded")
                        && self.yes(&k)
                    {
                        self.put("key", "");
                        if k == "server_expanded" {
                            self.put("server_key_expanded", "false");
                        }
                    }
                    self.put(&k, (!self.yes(&k)).to_string());
                    if k == "ext_oauth" && self.yes(&k) {
                        self.refresh_google_client(cx);
                    }
                    if self.modal == Some(Modal::Project)
                        && matches!(k.as_str(), "show_context" | "show_memory")
                        && self.yes(&k)
                    {
                        self.focus_field(&k[5..]);
                        self.panel.dialog_scroll.scroll_to_bottom();
                    }
                }
            }
            Choose(k, v) => match k.as_str() {
                "ext_format"
                    if matches!(
                        self.panel.overlay,
                        Some(panels::Layer::Flow | panels::Layer::Inspect)
                    ) =>
                {
                    if matches!(v.as_str(), "Formatted" | "Raw JSON")
                        || (v == "Flow" && self.panel.overlay == Some(panels::Layer::Flow))
                    {
                        self.data.inspection_mode = v.clone();
                        self.put(&k, v);
                        self.persist();
                    }
                }
                "workspace_page"
                    if matches!(self.view, View::Workspace | View::Page)
                        && self.modal.is_none()
                        && self.panel.overlay.is_none() =>
                {
                    self.panel.dropdown.clear();
                    self.panel.closed_previews.remove(&self.data.current);
                    if self.showing_agents()
                        && let Some(id) = v.strip_prefix("page/")
                    {
                        self.action(SelectPage(id.into()), cx)?;
                    } else if self.showing_agents() && v == "web" {
                        self.show_web_workspace();
                    } else if v == "reader" {
                        if !self.open_source(None) {
                            return Err("Page unavailable.".into());
                        }
                    } else if v == "preview" {
                        if !self.open_preview() {
                            return Err("Page unavailable.".into());
                        }
                    } else if v == "web"
                        && self.platform.locations.get(&self.data).is_some()
                        && !self.panel.assistance.contains_key(&self.data.current)
                    {
                        self.remember_task(browser_pages::Selection::Manual);
                        self.platform.reset_browser();
                        self.show_web_workspace();
                    } else {
                        return Err("Page unavailable.".into());
                    }
                }
                "mail_account/gmail" | "mail_account/zoho" => {
                    self.choose_mailbox_account(&k["mail_account/".len()..], &v)?
                }
                "backend" if self.view == View::Model => {
                    if self.panel.bench_stop.is_none() {
                        self.benchmark_settings(&v)?;
                    }
                }
                "parallel" | "routine"
                    if self.view == View::Model
                        && self.modal.is_none()
                        && self.panel.overlay.is_none() =>
                {
                    self.save_request_setting(&k, Some(&v))?;
                    self.put(&k, v);
                }
                "ext_template"
                    if self.panel.overlay == Some(panels::Layer::Python)
                        && self.get("ext_revision").is_empty() =>
                {
                    if v == python_tools::MARKDOWN && self.get("ext_name").trim().is_empty() {
                        self.put("ext_name", python_tools::MARKDOWN);
                    }
                    self.put(&k, v);
                    self.focus_field("ext_name");
                }
                "exec_files" if self.modal == Some(Modal::Connection) => {
                    if self.get(&k) != v {
                        self.form.retain(|f, _| !f.starts_with("required/"));
                    }
                    self.put(&k, v);
                }
                "engine_count"
                    if self.modal == Some(Modal::Tool) && self.editing == "search_engine" =>
                {
                    let count = self
                        .get("engine_count")
                        .parse::<usize>()
                        .map_err(|_| "Invalid search engine list.")?;
                    let next = count.checked_add(1).ok_or("Too many search engines.")?;
                    if v != next.to_string() {
                        return Err("The engine list changed.".into());
                    }
                    self.put(&k, v);
                    self.focus_field(&format!("engine_name/{count}"));
                    self.panel.grant_scroll[1].scroll_to_bottom();
                    self.panel.dialog_scroll.scroll_to_bottom();
                }
                "edit_commands" if self.modal == Some(Modal::Connection) => self.edit_commands(&v),
                "google_defaults"
                    if self.modal == Some(Modal::Tool) && self.editing == "search" =>
                {
                    if let Some(default) = Store::default().identity("search") {
                        self.put("name", default.name);
                        self.put("summary", default.summary);
                        self.put("tool_description", default.description);
                    }
                    self.google_options(google::Options::default());
                    self.editor = Editor::default();
                    self.error.clear();
                }
                "connection_type" if self.data.configured(&self.editing).is_some() => {
                    return Err("Create a new connection to change its type.".into());
                }
                "connection_type" if v == "OpenAI API (disabled)" => {
                    return Err("This connection is disabled.".into());
                }
                "connection_type" | "ext_region" | "ext_host" => {
                    self.clear_passwords();
                    self.editor = Editor::default();
                    self.put(&k, v);
                }

                "provider" if v == "add-local-model" => {
                    if self.server_check {
                        return Err("Wait for the model check.".into());
                    }
                    self.put("key", "");
                    let fields = std::mem::take(&mut self.form);
                    self.open(Modal::Connection, String::new());
                    for (key, value) in fields {
                        self.form.entry(key).or_insert(value);
                    }
                    self.put("connection_type", "Local model API");
                    self.put("name", "Unsloth");
                    self.focus_field("local_endpoint");
                }
                "provider" => {
                    if self.server_check {
                        return Err("Wait for the model check.".into());
                    }
                    let address = if v.is_empty() {
                        self.data.custom_server().0.to_owned()
                    } else {
                        self.data
                            .connections
                            .iter()
                            .find(|c| c.id == v)
                            .and_then(|c| c.local.as_ref())
                            .ok_or("Model connection missing.")?
                            .endpoint
                            .clone()
                    };
                    if !self.jobs.is_empty() {
                        return Err("Wait for the current request to finish.".into());
                    }
                    let server = self.data.server_ref(&v, &address)?;
                    engine::endpoint(&server, false)?;
                    self.put(
                        "switch_to_custom",
                        (v.is_empty() && !self.data.model_connection.is_empty()).to_string(),
                    );
                    self.server_check = true;
                    self.cancel_model_test();
                    self.worker(String::new(), cx, move |tx| {
                        let models = engine::list_models(&server, None, false)?;
                        tx.send_blocking(Event::Models(server, models))
                            .map_err(|_| "Window closed.".into())
                    });
                }
                "ext_lookup" if self.panel.overlay == Some(panels::Layer::Tree) => {
                    self.choose_site(&v)?
                }
                "ext_person" | "ext_tab" if self.panel.overlay == Some(panels::Layer::Tree) => {
                    self.panel.overlay_scroll = ScrollHandle::new();
                    self.put(&k, v);
                    self.review_sources(cx);
                }
                "ext_results" | "ext_passage" => {
                    self.panel.overlay_scroll = ScrollHandle::new();
                    self.put(&k, v);
                }
                "ext_quote" => {
                    let (offset, doc) = v.split_once(':').ok_or("Select a saved passage.")?;
                    self.panel.overlay_scroll = ScrollHandle::new();
                    self.put("ext_passage", offset);
                    self.put("ext_doc", doc);
                }
                "ext_doc" => {
                    self.panel.overlay_scroll = ScrollHandle::new();
                    self.put("ext_passage", "0");
                    self.put(&k, v);
                }
                "ext_mailbox" => {
                    if self.panel.busy || self.panel.inbox_request.is_some() {
                        return Err("Wait for the folder request.".into());
                    }
                    self.put(&k, v);
                    self.panel.message = serde_json::Value::Null;
                    self.panel.list = serde_json::Value::Null;
                    self.operation(Operation::Mail(String::new(), 0), cx)?;
                }
                "record_picker" => self.load_context(&v),
                "record_research" => {
                    if self.get(&k) != v {
                        self.put(&k, v);
                        self.reset_citations();
                    }
                }
                "access_agent" => {
                    self.editor = Editor::default();
                    self.load_access(v);
                }
                "access_source" => {
                    if self.get("access_source") != v {
                        self.put("access_auto", "false");
                        self.put("access_source", v);
                    }
                }
                "eval_agent" => {
                    self.load_eval(v);
                    self.panel.sheet_scroll = ScrollHandle::new();
                }
                "eval_run" => {
                    self.load_review(v);
                    self.panel.sheet_scroll = ScrollHandle::new();
                }
                "eval_tab" => {
                    self.put("eval_tab", v);
                    self.panel.sheet_scroll = ScrollHandle::new();
                    self.editor = Editor::default();
                }
                "eval_model" => self.load_rates(v),
                "ext_chat" => {
                    self.put("ext_mode", "Next request");
                    self.put(&k, v);
                }
                "ext_archived" => {
                    self.form.retain(|k, _| !k.starts_with("ext_record/"));
                    self.focus_field(&format!("#history/{v}"));
                    self.put(&k, v);
                }
                "device" => {
                    self.put(&k, v);
                    self.form.remove("page_options");
                }
                "model" => {
                    if self.server_check || !self.jobs.is_empty() {
                        return Err("Wait for the current request to finish.".into());
                    }
                    if !self.data.models.contains(&v) {
                        return Err("Refresh the model list.".into());
                    }
                    self.cancel_model_test();
                    self.data.model = v;
                    self.persist();
                }
                "form" if self.modal == Some(Modal::Agent) => self.focus_field(if self.yaml {
                    "#agent-tab/YAML"
                } else {
                    "#agent-tab/Form"
                }),
                "theme" => self.data.theme = v,
                _ => self.put(&k, v),
            },
            TabYaml => {
                let a = self.agent()?;
                if self.yaml {
                    self.edit_agent(a);
                    self.focus_field("#agent-tab/Form");
                } else {
                    self.put("yaml", agent_yaml::show(&a, &self.data)?);
                    self.editor = Editor::new("yaml", 0);
                }
                self.panel.dialog_scroll = ScrollHandle::new();
                self.yaml = !self.yaml;
            }
            Send => {
                if self.showing_agents() {
                    return Err("Select a run first.".into());
                }
                if self.data.model.is_empty() || !self.model_online() {
                    return Err("Connect a model in Settings first.".into());
                }
                let prompt = self.get("prompt").trim().to_owned();
                if prompt.is_empty() {
                    return Ok(());
                }
                if let Some(c) = self.data.chat().filter(|c| !c.agent.is_empty()) {
                    if self.agent_busy(&c.agent) {
                        return Err("This agent is already running.".into());
                    }
                    if prompt.encode_utf16().count() > 10000 {
                        return Err("Use up to 10,000 characters for a follow-up.".into());
                    }
                }
                if self.data.chat().is_none() {
                    self.start_first_message()?;
                }
                let c = self
                    .data
                    .chats
                    .iter_mut()
                    .find(|c| c.id == self.data.current)
                    .ok_or("Choose a chat.")?;
                if self.jobs.contains_key(&c.id) {
                    return Err("A reply is in progress.".into());
                }
                if c.messages.is_empty() && c.title == "New chat" {
                    c.title = prompt
                        .lines()
                        .next()
                        .unwrap_or_default()
                        .chars()
                        .take(60)
                        .collect();
                }
                let previous = (!c.agent.is_empty()).then(|| {
                    (
                        c.updated,
                        c.error.clone(),
                        c.checkpoint.clone(),
                        c.draft.clone(),
                    )
                });
                c.messages.push(Message::new("user", prompt));
                c.updated = now();
                c.draft.clear();
                self.load_draft();
                if let Err(e) = self.start(self.data.current.clone(), cx) {
                    // Roll back only a follow-up that could not start. Once
                    // dispatched, the request and any errors stay in history.
                    if let Some((updated, error, checkpoint, draft)) = previous
                        && let Some(c) = self
                            .data
                            .chats
                            .iter_mut()
                            .find(|c| c.id == self.data.current)
                    {
                        c.messages.pop();
                        c.updated = updated;
                        c.error = error;
                        c.checkpoint = checkpoint;
                        c.draft = draft;
                        self.load_draft();
                        self.persist();
                    }
                    return Err(e);
                }
            }
            PauseRun => {
                if let Some(job) = self.jobs.get(&self.data.current) {
                    job.paused.fetch_xor(true, Ordering::AcqRel);
                }
            }
            Stop => {
                if let Some(job) = self.jobs.get(&self.data.current) {
                    job.cancel(failure::StopCause::Control);
                    if let Some(run) = self.data.chats.iter().find(|c| c.id == self.data.current)
                        && let Some(record) = self
                            .data
                            .agents
                            .iter_mut()
                            .find(|a| a.id == run.agent && a.settings.repeat == "Continuous")
                    {
                        record.stop_continuous();
                        self.persist();
                    }
                }
            }
            RemoveKey => {
                if self.server_check {
                    return Err("Wait for the model connection check.".into());
                }
                if !self.get("saved_server").is_empty() {
                    return Err("Edit the saved model connection.".into());
                }
                self.cancel_model_test();
                engine::remove_key(&self.data.server_ref("", self.get("server"))?)?;
                self.put("key", "");
                self.focus_field("key");
            }
            ServiceSettings(url) => {
                cx.open_url(url);
                return Ok(());
            }
            CheckSaved(key) => return self.test_connection(key, cx),
            SkipContent => {
                if !self.panel.behind_dialog
                    && self.fields.borrow().first().is_some_and(|k| k == "#skip")
                {
                    let target = self.fields.borrow().get(self.panel.content_start).cloned();
                    if let Some(target) = target {
                        self.focus_field(&target);
                    }
                }
            }
            TestConnection => return self.test_selected_model(cx),
            Connect => {
                if !self.jobs.is_empty() {
                    return Err("Wait for the current request to finish.".into());
                }
                if self.server_check {
                    return Ok(());
                }
                let server = self
                    .data
                    .server_ref(self.get("saved_server"), self.get("server").trim())?;
                engine::endpoint(&server, false)?;
                let key = (!self.get("key").is_empty()).then(|| self.get("key").to_owned());
                self.server_check = true;
                self.cancel_model_test();
                self.worker(String::new(), cx, move |tx| {
                    let models = engine::list_models(&server, key, true)?;
                    let event = Event::Models(server, models);
                    tx.send_blocking(event).map_err(|_| "Window closed.".into())
                });
            }
            Menu if self.data.reflection.is_some() => return Ok(()),
            Menu => {
                self.menu = !self.menu;
                if self.menu {
                    self.focus_field(&format!("#area-tab/{:?}", self.tab))
                } else {
                    self.focus_field("#open-navigation")
                }
            }
            RetrySave => {
                self.recovery = Default::default();
                self.persist();
                return Ok(());
            }
            CopyUnsaved => {
                cx.write_to_clipboard(ClipboardItem::new_string(self.unsaved()?));
                self.recovery.copied = true;
                return Ok(());
            }
            ConfirmRestore(on) => {
                self.recovery.confirm = on;
                return Ok(());
            }
            RestoreSaved => return self.restore_saved(),
            CopyRunSide(id, side) => return self.copy_run_side(&id, &side, cx),
            CopyRun(id) => {
                let chat = self
                    .data
                    .chats
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("Chat unavailable.")?;
                cx.write_to_clipboard(ClipboardItem::new_string(
                    serde_json::to_string_pretty(&chat.events)
                        .map_err(|_| "Could not copy run records.")?,
                ));
            }
            Copy(s) => cx.write_to_clipboard(ClipboardItem::new_string(s)),
            SourceChanges(id, range, offset) => {
                self.panel.source_pages.insert((id, range), offset);
            }
            CopyMessage(id, i, time) => {
                let Some(c) = self
                    .data
                    .chat()
                    .filter(|c| c.id == id && c.agent.is_empty() && !c.archived)
                else {
                    return Err("Select the original chat to copy this response.".into());
                };
                let s = c
                    .messages
                    .get(i)
                    .filter(|m| m.role == "assistant" && m.time == time && !m.content.is_empty())
                    .ok_or("Response unavailable.")?;
                cx.write_to_clipboard(ClipboardItem::new_string(
                    c.displayed_answer(s).into_owned(),
                ));
                self.panel.copied_response =
                    Some((id, i, time, Instant::now() + Duration::from_secs(2)));
            }
            RetryMessage(index) => {
                let key = self.data.current.clone();
                if self.jobs.contains_key(&key) {
                    return Err("A reply is in progress.".into());
                }
                if self.data.chat().is_some_and(|c| c.retries_failure(index)) {
                    return self.action(Retry, cx);
                }
                if self.data.model.is_empty() || !self.model_online() {
                    return Err("Connect a model in Settings first.".into());
                }
                let c = self
                    .data
                    .chats
                    .iter_mut()
                    .find(|c| c.id == key)
                    .ok_or("Select a chat.")?;
                c.repeat_message(index)?;
                if let Err(error) = self.start(key.clone(), cx) {
                    if let Some(c) = self.data.chats.iter_mut().find(|c| c.id == key) {
                        c.error = error.clone();
                    }
                    self.persist();
                    return Err(error);
                }
            }
            Retry => {
                if self.data.model.is_empty() {
                    return Err("Select a model in Settings first.".into());
                }
                if !self.jobs.contains_key(&self.data.current) {
                    let c = self.data.chat().ok_or("Select a chat.")?;
                    if !c.agent.is_empty()
                        || (c.failed_question().is_none() && c.error.is_empty())
                        || !c
                            .request_history()
                            .next_back()
                            .is_some_and(|m| m.role == "user")
                    {
                        return Err("No failed reply in the current project.".into());
                    }
                    self.start(self.data.current.clone(), cx)?;
                }
            }
            Archive(key) => {
                let i = self
                    .data
                    .chats
                    .iter()
                    .position(|c| c.id == key && !c.archived)
                    .ok_or("Chat unavailable.")?;
                let chat = &self.data.chats[i];
                let trigger = if chat.agent.is_empty() && chat.project.is_empty() {
                    "#activity".into()
                } else if chat.agent.is_empty() {
                    format!("#area-tab/{:?}", self.tab)
                } else {
                    format!("#row-menu/agent/{}", chat.agent)
                };
                let sidebar = self.modal == Some(Modal::Chat);
                let return_focus = self.modal.is_some() || self.data.current == key;
                self.change_history(&[i], true)?;
                self.modal = None;
                if sidebar {
                    self.return_to_sidebar(&trigger);
                } else if return_focus {
                    self.focus_field(&trigger);
                }
            }
            Remove => {
                if self.modal != Some(Modal::Delete) {
                    self.editor = Editor::default();
                    self.return_modal = self.modal;
                    self.modal = Some(Modal::Delete);
                    self.focus_field("#cancel-removal");
                    return Ok(());
                }
                let id = &self.editing;
                let mut after_delete = None;
                match self.return_modal {
                    Some(Modal::Agent) => {
                        let key = id.clone();
                        self.remove_saved_agent(&key)?;
                    }
                    Some(Modal::Connection) => {
                        if let Some(d) = self.data.configured(id).and_then(|c| c.pages.as_ref()) {
                            if self.panel.busy {
                                return Err("Wait for the current request.".into());
                            }
                            d.credential(Some(""))?;
                        }
                        if let Some(revision) =
                            self.data.configured(id).and_then(|c| c.youtube.as_deref())
                        {
                            youtube::credential(revision, Some(""))?;
                        }
                        if let Some(local) = self.data.configured(id).and_then(|c| c.local.as_ref())
                        {
                            if self.server_check {
                                return Err("Wait for the model check.".into());
                            }
                            engine::remove_key(&local.reference())?;
                            if self.data.model_connection == *id {
                                self.data.model_connection.clear();
                                self.data.server.clear();
                                self.data.model.clear();
                                self.data.models.clear();
                            }
                        }
                        for parent in &mut self.parents {
                            parent.fields.remove(&format!("conn/{id}"));
                        }
                        for job in self.jobs.values().filter(|j| j.connections.contains(id)) {
                            job.cancel(failure::StopCause::Access);
                        }
                        self.panel.sessions.revoke(id);
                        if self.folder == *id {
                            self.terminal = None;
                        }
                        self.connection_status.clear();
                        self.data.connections.retain(|v| v.id != *id);
                        self.data.ext.disabled_connections.retain(|v| v.id != *id);
                        for p in &mut self.data.projects {
                            p.connections.retain(|k| k != id)
                        }
                        for a in &mut self.data.agents {
                            if a.settings.connections.contains(id) {
                                a.settings.scheduled = false;
                                a.settings.connections.retain(|k| k != id)
                            }
                        }
                    }
                    Some(Modal::Chat) => {
                        if self.jobs.contains_key(id) {
                            return Err("Stop the current request first.".into());
                        }
                        after_delete = self.data.chats.iter().find(|c| c.id == *id).map(|c| {
                            if !c.agent.is_empty() {
                                format!("#row-menu/agent/{}", c.agent)
                            } else if !c.project.is_empty() {
                                format!("#row-menu/project/{}", c.project)
                            } else {
                                "#activity".to_owned()
                            }
                        });
                        self.data.chats.retain(|c| c.id != *id);
                        self.data.ext.moved_drafts.remove(id);
                        if self.data.current == *id {
                            self.data.current.clear();
                            self.data.project.clear();
                            self.go(View::Chat);
                        }
                    }
                    Some(Modal::Page) => {
                        self.validate_page_edit(id)?;
                        self.data.pages.retain(|p| p.id != *id);
                        self.data.ext.preview_values.remove(id);
                        for c in &mut self.data.chats {
                            if c.preview_page == *id {
                                c.preview_page.clear();
                            }
                        }
                        self.page.clear();
                        self.view = View::Workspace;
                    }
                    Some(Modal::Project) => {
                        if self.data.chats.iter().any(|c| c.project == *id) {
                            return Err("This project still contains chats.".into());
                        }
                        let project = id.clone();
                        self.detach_mail(&project, None, mail::remove)?;
                        let paths = self
                            .data
                            .projects
                            .iter()
                            .find(|p| p.id == project)
                            .map(|p| p.connections.clone())
                            .unwrap_or_default();
                        self.data.projects.retain(|p| p.id != project);
                        self.panel.unsent.retain(|(_, owner), _| owner != &project);
                        self.data.ext.moved_drafts.retain(|_, drafts| {
                            drafts.remove(&project);
                            !drafts.is_empty()
                        });
                        self.prune_project_paths(&paths);
                        if self.data.project == project {
                            self.data.project.clear();
                        }
                        if self.get("project_account") == project {
                            self.put("project_account", "");
                        }
                    }
                    _ => {}
                }
                self.finish_editor();
                self.return_modal = None;
                if let Some(key) = after_delete {
                    self.return_to_sidebar(&key);
                }
            }
            ChatDirectory(owner, path, offset) => {
                return self.load_chat_files(&owner, path, offset);
            }
            ChatFile(owner, path, actions) => return self.open_chat_file(&owner, &path, actions),
            Browse(key, path) => {
                if self.view != View::Files {
                    self.go(View::Files);
                }
                if key.is_empty() {
                    self.terminal = None;
                    self.folder.clear();
                    self.file.clear();
                    self.path.clear();
                    self.files.clear();
                    self.go(View::Files);
                    return Ok(());
                }
                let c = self
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == key)
                    .ok_or("Connection unavailable.")?;
                self.files = c.list(&path)?;
                if self.folder != key {
                    self.terminal = None;
                }
                self.folder = key;
                self.path = path;
                self.file.clear();
                self.go(View::Files);
            }
            Edit(key, path) => {
                self.panel.approving = None;
                let c = self
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == key)
                    .ok_or("Connection unavailable.")?;
                if key != self.folder {
                    return Err("Select this folder before opening a file.".into());
                }
                let text = c.read_editor(&path)?;
                self.original = text.clone();
                self.put("source", text);
                self.file = path;
                self.track_file();
                self.focus_field("source");
            }
            Discard => {
                self.panel.approving = None;
                self.put("source", self.original.clone());
                self.focus_field("source");
            }
            Write if self.folder.is_empty() => {
                engine::check_editor_text(self.get("source"))?;
                let path = self.panel.single.as_ref().ok_or("Select a file.")?;
                let parent = path
                    .parent()
                    .and_then(|p| p.to_str())
                    .ok_or("Invalid folder.")?;
                if engine::resolve(parent, &self.file)? != *path
                    || engine::read_editor(parent, &self.file)? != self.original
                {
                    return Err("The file changed on disk. Open it again.".into());
                }
                self.verify_review(path)?;
                let mode = std::fs::metadata(path)
                    .map_err(|e| e.to_string())?
                    .permissions();
                let text = self.get("source").to_owned();
                atomic_write(path, text.as_bytes())?;
                std::fs::set_permissions(path, mode).map_err(|e| e.to_string())?;
                self.remember_change(&text);
                self.original = text;
            }
            Write => {
                engine::check_editor_text(self.get("source"))?;
                let c = self
                    .data
                    .connections
                    .iter()
                    .find(|c| c.id == self.folder && c.writable)
                    .ok_or("Read-only connection.")?;
                c.writing(&self.file, false)?;
                if c.read_editor(&self.file)? != self.original {
                    return Err("The file changed on disk. Open it again.".into());
                }
                let target = c.checked(&self.file, false)?;
                self.verify_review(&target)?;
                let text = self.get("source").to_owned();
                let mode = std::fs::metadata(&target)
                    .map_err(|e| e.to_string())?
                    .permissions();
                atomic_write(&target, text.as_bytes())?;
                std::fs::set_permissions(target, mode).map_err(|e| e.to_string())?;
                self.remember_change(&text);
                self.original = text;
            }
            WebMode => {
                self.remember_workspace_mode(View::Workspace);
                self.panel.closed_previews.remove(&self.data.current);
                if self.view != View::Page && (self.view != View::Workspace || self.yes("summary"))
                {
                    self.restore_web_task(true);
                }
            }
            SourcePage(index) => {
                if self.source_index().is_none() || !self.open_source(Some(index)) {
                    return Err("Page unavailable.".into());
                }
            }
            VisitSource(index) => {
                if self.source_index() != Some(index) {
                    return Err("Page unavailable.".into());
                }
                let url = self
                    .data
                    .chat()
                    .and_then(|c| c.source_at(index))
                    .and_then(|e| e["url"].as_str())
                    .ok_or("Page unavailable.")?
                    .to_owned();
                self.put("address", url);
                self.visit_website(cx)?;
                self.form.remove("source_index");
            }
            ClosePage => {
                if self.source_index().is_some() {
                    if let Some(c) = self
                        .data
                        .chats
                        .iter_mut()
                        .find(|c| c.id == self.data.current)
                    {
                        c.sources_open.clear();
                    }
                    if !self.open_preview() {
                        self.go(View::Workspace);
                    }
                    self.dirty = true;
                } else if self.view == View::Page {
                    if let Some(c) = self
                        .data
                        .chats
                        .iter_mut()
                        .find(|c| c.id == self.data.current && c.preview_page == self.page)
                    {
                        c.preview_page.clear();
                    }
                    self.page.clear();
                    if !self.open_source(None) {
                        if !self.data.current.is_empty() {
                            self.panel.closed_previews.insert(self.data.current.clone());
                        }
                        self.go(View::Workspace);
                    }
                    self.dirty = true;
                } else if self.view == View::Workspace {
                    self.navigate(5)?;
                    if self.data.chat().is_some() && self.workspace_assistance().is_none() {
                        self.open_preview();
                    }
                }
            }
            RetrySavedPage(owner) => self.retry_saved_page(owner)?,
            RefreshPage => {
                if self.view == View::Page {
                    self.sync_preview_values();
                    self.platform.reload_page();
                }
            }
            SelectPage(key) => {
                self.scoped_page(&key).ok_or("Page unavailable.")?;
                if let Some(c) = self
                    .data
                    .chats
                    .iter_mut()
                    .find(|c| c.id == self.data.current)
                {
                    c.preview_page = key.clone();
                    self.panel.closed_previews.remove(&self.data.current);
                }
                self.page = key;
                self.remember_task(browser_pages::Selection::Preview);
                self.go(View::Page)
            }
            Play => {
                self.demo.toggle();
                self.focus_field("#demo-play");
            }

            RunPage(run, page) => {
                let chat = self
                    .data
                    .chats
                    .iter()
                    .find(|c| c.id == run)
                    .ok_or("Run unavailable.")?;
                if !self.report_ready(chat)
                    || !run_details::pages(chat, &self.data.pages)
                        .iter()
                        .any(|p| p.id == page)
                {
                    return Err("Page unavailable for this run.".into());
                }
                self.action(Select(run), cx)?;
                self.action(SelectPage(page), cx)?;
            }
            Summary(id) => {
                if !self
                    .data
                    .chats
                    .iter()
                    .any(|c| c.id == id && self.report_ready(c))
                {
                    return Err("Choose an agent run with saved records.".into());
                }
                self.action(Select(id), cx)?;
                self.go(View::Workspace);
                self.put("summary", "true");
                self.focus_field("#summary");
                self.panel.page_scroll = ScrollHandle::new();
                self.platform.browsing = false;
                self.platform.browser = None;
            }
            LinkAddress(address) => {
                services::public_url(&address)?;
                self.go(View::Workspace);
                self.platform.reset_browser();
                self.put("address", address);
                self.focus_field("address");
            }
            Navigate(0) => self.visit_website(cx)?,
            Navigate(action) => self.navigate(action)?,
            ExternalEditor => {
                let target = self.file_target(false);
                self.panel.file_menu = None;
                let file = target?;
                python_tools::open_editor(&file)?;
            }
            StartTerminal | RunFile => {
                if self.view != View::Files {
                    return Err("Open Code first.".into());
                }
                if let Some(t) = self.terminal.as_ref() {
                    if matches!(cmd, RunFile) && !t.can_run() {
                        return Err("A file is already running.".into());
                    }
                    if matches!(cmd, StartTerminal) && (!t.finished || t.has_shell()) {
                        return Err("A terminal is already open.".into());
                    }
                }
                let (mut term, mut out) = if matches!(cmd, RunFile) {
                    let target = self.file_target(true);
                    self.panel.file_menu = None;
                    terminal::Terminal::run(&target?)?
                } else {
                    terminal::Terminal::new(&self.terminal_dir()?)?
                };
                if matches!(cmd, RunFile) {
                    term.keep_shell(self.terminal.take());
                }
                let session = term.id.clone();
                self.terminal = Some(term);
                self.editor = Editor::new("terminal", 0);
                cx.spawn(async move |this, cx| {
                    loop {
                        while let Ok(bytes) = out.recv().await {
                            if !this
                                .update(cx, |app, cx| {
                                    if let Some(t) =
                                        app.terminal.as_mut().and_then(|t| t.session(&session))
                                    {
                                        t.receive(&bytes, app.dark);
                                        cx.notify();
                                        true
                                    } else if let Some(t) = app.panel.sessions.terminal(&session) {
                                        t.receive(&bytes, app.dark);
                                        true
                                    } else {
                                        false
                                    }
                                })
                                .unwrap_or(false)
                            {
                                return;
                            }
                        }
                        let next = this
                            .update(cx, |app, cx| {
                                let active = app.terminal.as_ref().is_some_and(|t| t.id == session);
                                let t = app
                                    .terminal
                                    .as_mut()
                                    .and_then(|t| t.session(&session))
                                    .or_else(|| app.panel.sessions.terminal(&session))?;
                                let result = t.after_eof().unwrap_or_else(|e| {
                                    t.process(format!("\r\n{e}\r\n").as_bytes());
                                    t.finished = true;
                                    t.status = "Terminal error".into();
                                    terminal::Next::Done
                                });
                                if active {
                                    if t.finished && app.editor.key == "terminal" {
                                        app.editor = Editor::default();
                                    }
                                    cx.notify();
                                }
                                Some(result)
                            })
                            .ok()
                            .flatten();
                        match next {
                            Some(terminal::Next::Output(next)) => out = next,
                            Some(terminal::Next::Wait) => {
                                cx.background_executor()
                                    .timer(Duration::from_millis(20))
                                    .await
                            }
                            _ => return,
                        }
                    }
                })
                .detach();
            }
            StopTerminal => {
                self.terminal = self
                    .terminal
                    .as_mut()
                    .and_then(terminal::Terminal::take_shell);
                self.editor = if self.terminal.as_ref().is_some_and(|t| !t.finished) {
                    Editor::new("terminal", 0)
                } else {
                    Editor::default()
                };
            }
            FocusTerminal => {
                self.editor = Editor::new("terminal", 0);
            }
            PickFolder => {
                let picker = cx.prompt_for_paths(PathPromptOptions {
                    files: false,
                    directories: true,
                    multiple: false,
                    prompt: Some("Choose folder".into()),
                });
                let id = self.editing.clone();
                cx.spawn(async move |this, cx| {
                    if let Ok(Ok(Some(paths))) = picker.await
                        && let Some(path) = paths.first()
                    {
                        let _ = this.update(cx, |a, cx| {
                            if a.modal == Some(Modal::Connection) && a.editing == id {
                                a.put("folder", path.to_string_lossy());
                                if a.get("name").is_empty() {
                                    a.put(
                                        "name",
                                        path.file_name().unwrap_or_default().to_string_lossy(),
                                    );
                                }
                                a.focus_field("folder");
                                cx.notify();
                            }
                        });
                    }
                })
                .detach();
            }
            Resume => {
                let at = now();
                let until = if self.data.paused_until > at {
                    0
                } else {
                    Store::default().paused_until
                };
                self.data.pause_schedules(at, until);
            }
            ToolInfo(key) => self.open(Modal::Tool, key),
        }
        self.dirty = true;
        Ok(())
    }
}
impl Desktop {
    // Native input handlers can retain the root view beyond the window.
    // End the session as soon as GPUI confirms the close.
    fn finish_window(&mut self) {
        self.stop_speech();
        self.share = None;
        self.stop_work();
        self.blocked = true;
        self.retry_root = None;
        self.jobs.clear();
        self.terminal = None;
        self.panel = Panel::default();
        self.platform = Default::default();
        self.profile = None;
        self.data = Store::default();
        self.form.clear();
        self.context_parent = None;
        self.parents.clear();
        self.dirty = false;
    }
    fn stop_work(&mut self) {
        self.sync_preview_values();
        self.cancel_sign_in();
        self.cancel_model_test();
        if let Some(stop) = &self.panel.bench_stop {
            stop.store(true, Ordering::Relaxed);
        }
        for job in self.jobs.values() {
            job.cancel(failure::StopCause::Shutdown);
        }
        if self.dirty {
            self.persist();
        }
    }
}
impl Drop for Desktop {
    fn drop(&mut self) {
        self.stop_work();
    }
}
// The release executable can exercise real rendering without using saved data.
static SMOKE_HOME: std::sync::OnceLock<PathBuf> = std::sync::OnceLock::new();
fn home() -> PathBuf {
    if let Some(path) = SMOKE_HOME.get() {
        return path.clone();
    }
    #[cfg(feature = "snapshots")]
    {
        std::env::temp_dir().join(format!("koala-test-{}", id()))
    }
    #[cfg(not(feature = "snapshots"))]
    {
        let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
            .expect("Home directory required");
        PathBuf::from(home).join(if cfg!(target_os = "macos") {
            "Library/Application Support/Koala"
        } else {
            ".koala"
        })
    }
}
#[cfg(not(any(test, feature = "snapshots")))]
fn verify_profile_restart() -> store::Result<()> {
    // Never open the real profile or start a scheduler in the restart check.
    let path = SMOKE_HOME.get().expect("Temporary profile");
    let agent = store::Agent {
        name: "Example".into(),
        time: "13:25".into(),
        ..Default::default()
    };
    let (profile, mut data) = store::Profile::open(path.clone())?;
    data.begin_chat("", false)?;
    data.agents.push(agent.clone().into());
    profile.save(&data)?;
    drop(profile);
    let saved = store::read_for_connection_check(path, || vault::platform(true))?;
    assert_eq!(saved.current, data.current);
    assert_eq!(saved.chat().unwrap().project, data.project);
    assert_eq!(saved.agents[0].id, agent.id);
    assert_eq!(saved.agents[0].settings.time, agent.time);
    Ok(())
}
fn main() {
    // A concurrent Cargo build can replace the snapshot binary. A production
    // executable must never open a workspace for a capture or comparison.
    #[cfg(not(feature = "snapshots"))]
    if std::env::var_os("BB_SNAPSHOT").is_some()
        || std::env::var_os("BB_VIEW").is_some()
        || matches!(
            std::env::args_os()
                .nth(1)
                .as_deref()
                .and_then(|a| a.to_str()),
            Some("--compare-views" | "--check-preview-storage" | "--snapshot-build")
        )
    {
        eprintln!("This operation requires a snapshot build.");
        std::process::exit(2);
    }
    #[cfg(feature = "snapshots")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--snapshot-build")) {
        println!("Koala snapshot build");
        return;
    }
    #[cfg(all(target_os = "macos", feature = "snapshots"))]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--check-preview-storage"))
    {
        unsafe extern "C" {
            fn bb_verify_storage() -> i32;
        }
        std::process::exit(unsafe { bb_verify_storage() });
    }
    let action = std::env::args_os().nth(1);
    let mail_only = action.as_deref() == Some(std::ffi::OsStr::new("--check-mailboxes"));
    if mail_only || action.as_deref() == Some(std::ffi::OsStr::new("--check-connections")) {
        if std::env::args_os().len() != 2 || cfg!(any(test, feature = "snapshots")) {
            eprintln!("Use the regular Koala build without additional arguments.");
            std::process::exit(2);
        }
        let Ok(data) = store::read_for_connection_check(&home(), || vault::platform(true)) else {
            eprintln!("Could not open the protected Koala profile for reading.");
            std::process::exit(2);
        };
        let results = if mail_only {
            connection_test::audit_mailboxes(&data)
        } else {
            connection_test::audit(&data)
        };
        if results.is_empty() {
            println!(
                "{}",
                if mail_only {
                    "No saved mailboxes."
                } else {
                    "No enabled account or model connections."
                }
            );
            return;
        }
        for (kind, ok) in &results {
            println!("{}  {}", kind, if *ok { "OK" } else { "Failed" });
        }
        if results.iter().any(|(_, ok)| !*ok) {
            std::process::exit(1);
        }
        return;
    }
    #[cfg(feature = "snapshots")]
    if action.as_deref() == Some(std::ffi::OsStr::new("--compare-views")) {
        let Some(dir) = std::env::args_os().nth(2) else {
            std::process::exit(2)
        };
        let reference = std::env::args_os().nth(3).map(PathBuf::from);
        if let Err(error) = view_check::run(std::path::Path::new(&dir), reference.as_deref()) {
            eprintln!("Window check failed. {error}");
            std::process::exit(1);
        }
        return;
    }
    let recovery = action.as_deref() == Some(std::ffi::OsStr::new("--recover-workspace"));
    if recovery || action.as_deref() == Some(std::ffi::OsStr::new("--recover-research")) {
        let args = std::env::args_os()
            .skip(2)
            .map(PathBuf::from)
            .collect::<Vec<_>>();
        let [source, target] = args.as_slice() else {
            eprintln!("Supply a backup and a new destination path.");
            std::process::exit(2);
        };
        let result = if recovery {
            vault::recover(source, target)
        } else {
            research_backup::recover(source, target)
        };
        if let Err(err) = result {
            eprintln!("{err}");
            std::process::exit(1);
        }
        return;
    }
    if std::env::args().nth(1).as_deref() == Some("--research-html") {
        std::process::exit(platform::measure(
            std::env::args()
                .nth(2)
                .and_then(|v| v.parse::<i32>().ok())
                .filter(|n| (400..=3000).contains(n)),
            std::env::args()
                .nth(3)
                .and_then(|n| n.parse::<i32>().ok())
                .unwrap_or(-1),
        ));
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--check-html")) {
        std::process::exit(platform::check_input());
    }
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--measure-html")) {
        std::process::exit(platform::measure(None, -1));
    }
    #[cfg(all(target_os = "macos", not(any(test, feature = "snapshots"))))]
    if action.as_deref() == Some(std::ffi::OsStr::new("--import-backbone")) {
        match migration::import(&home()) {
            Ok(summary) => println!("{summary}"),
            Err(e) => {
                eprintln!("{e}");
                std::process::exit(1);
            }
        }
        return;
    }
    let _temporary = if action.as_deref() == Some(std::ffi::OsStr::new("--smoke-test")) {
        let dir = tempfile::tempdir().expect("Create a temporary profile");
        SMOKE_HOME.set(dir.path().join("profile")).unwrap();
        #[cfg(not(any(test, feature = "snapshots")))]
        verify_profile_restart().expect("Verify a temporary encrypted profile");
        Some(dir)
    } else {
        None
    };
    let application = gpui_platform::application();
    #[cfg(target_os = "macos")]
    application.on_reopen(|cx| present_desktop(cx, None));
    application.run(|cx: &mut App| {
        #[cfg(all(target_os = "macos", not(any(test, feature = "snapshots"))))]
        if !migration::offer(&home()) {
            cx.quit();
            return;
        }
        desktop_menu::install(cx);
        #[cfg(target_os = "macos")]
        install_dock_actions(cx);
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx, _| {
            if cx.windows().is_empty() {
                cx.quit()
            }
        })
        .detach();
        present_desktop(cx, None);
    });
}

#[cfg(target_os = "macos")]
fn install_dock_actions(cx: &mut App) {
    cx.on_action(|_: &QuitApp, cx| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .on_action(|_: &NewConversation, cx| {
        if cx.windows().is_empty() {
            present_desktop(cx, Some(Cmd::PickChatProject));
        }
    })
    .on_action(|_: &SettingsWindow, cx| {
        if cx.windows().is_empty() {
            present_desktop(cx, Some(Cmd::Go(View::Settings)));
        }
    })
    .on_action(|_: &ShowHistory, cx| {
        if cx.windows().is_empty() {
            present_desktop(cx, Some(Cmd::Go(View::History)));
        }
    })
    .on_action(|_: &ShowWorkspace, cx| {
        if cx.windows().is_empty() {
            present_desktop(cx, Some(Cmd::ToggleWorkspace));
        }
    });
}

fn content_height(frame: f32) -> f32 {
    #[cfg(target_os = "macos")]
    {
        unsafe extern "C" {
            fn bb_content_height(height: f64) -> f64;
        }
        unsafe { bb_content_height(frame.into()) as f32 }
    }
    #[cfg(not(target_os = "macos"))]
    {
        frame
    }
}

fn present_desktop(cx: &mut App, initial: Option<Cmd>) {
    if let Some(window) = cx.windows().first().copied() {
        let _ = window.update(cx, |_, window, _| window.activate_window());
        cx.activate(true);
        return;
    }
    let width = if SMOKE_HOME.get().is_some() && std::env::args().nth(2).as_deref() == Some("390") {
        390.
    } else {
        1180.
    };
    #[cfg(feature = "snapshots")]
    let width = std::env::var("BB_WIDTH")
        .ok()
        .and_then(|s| s.parse::<f32>().ok())
        .unwrap_or(width);
    let height = content_height(800.);
    #[cfg(feature = "snapshots")]
    let height = if std::env::var_os("BB_SNAPSHOT").is_some() {
        std::env::var("BB_HEIGHT")
            .ok()
            .and_then(|s| s.parse::<f32>().ok())
            .filter(|v| v.is_finite() && (500.0..=2400.).contains(v))
            .unwrap_or(748.)
    } else {
        height
    };
    let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
    let options = WindowOptions {
        window_min_size: Some(size(px(360.), px(content_height(540.)))),
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        ..Default::default()
    };
    cx.open_window(options, move |w, cx| {
        w.set_window_title("Koala");
        #[cfg(feature = "snapshots")]
        match std::env::var("BB_VIEW").as_deref() {
            Ok("zoom-chat" | "zoom-settings") => desktop_menu::zoom(1, w),
            Ok("zoom-out") => desktop_menu::zoom(-1, w),
            _ => {}
        }
        // An occluded test window can stop receiving display-link callbacks
        // before WebKit finishes loading. Drive its real scene until capture.
        #[cfg(feature = "snapshots")]
        if std::env::var_os("BB_SNAPSHOT").is_some() {
            w.spawn(cx, async move |cx| {
                for _ in 0..80 {
                    cx.background_executor()
                        .timer(Duration::from_millis(120))
                        .await;
                    if cx
                        .update(|w, cx| {
                            w.simulate_next_frame(cx);
                            w.refresh();
                            w.draw(cx).clear(cx);
                        })
                        .is_err()
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        cx.new(|cx| {
            let mut desktop = Desktop::new(w, cx);
            if let Some(action) = initial {
                desktop.dispatch(action, cx);
            }
            desktop
        })
    })
    .detach_and_log_err(cx);

    cx.activate(true);
}
#[cfg(test)]
mod tests;
