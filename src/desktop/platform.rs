use super::*;
#[cfg(any(target_os = "macos", test))]
mod speech;
use std::ffi::{CStr, CString, c_char, c_void};
use widgets::*;
#[cfg(target_os = "macos")]
unsafe extern "C" {
    fn bb_run_zone(
        seconds: i64,
        identifier: *const c_char,
        output: *mut u8,
        capacity: usize,
    ) -> i32;
    fn bb_zone(seconds: i64, output: *mut u8, capacity: usize);
    fn bb_browser_session() -> *mut c_void;
    fn bb_browser(session: *mut c_void) -> *mut c_void;
    fn bb_browser_state() -> *const c_char;
    fn bb_review_start(address: *const c_char, navigation: u64) -> i32;
    fn bb_review_text() -> *const c_char;
    fn bb_review_clear();
    #[cfg(feature = "snapshots")]
    fn bb_review_history_fixture();
    #[cfg(all(target_os = "macos", feature = "snapshots"))]
    fn bb_review_fixture(markup: *const c_char, url: *const c_char);
    fn bb_navigate(action: i32, url: *const c_char);
    fn bb_public_copy(source: *const c_char, assets: *const c_char) -> *mut c_void;
    fn bb_page_history(action: i32) -> i32;
    fn bb_page(
        source: *const c_char,
        width: i32,
        assets: *const c_char,
        initial: *const c_char,
        token: *const c_char,
        address: *const c_char,
    ) -> *mut c_void;
    fn bb_page_storage(token: *const c_char) -> *const c_char;
    fn bb_release(view: *mut c_void);
    fn bb_words() -> *const c_char;
    fn bb_speech_error() -> *const c_char;
    fn bb_listening() -> i32;
    fn bb_dictate();
    fn bb_stop();
}
#[cfg(target_os = "macos")]
pub fn run_zone(seconds: i64, identifier: &str) -> Option<(time::UtcOffset, String)> {
    let name = CString::new(identifier).ok()?;
    let mut output = [0u8; 64];
    // Both buffers live for this call. The native helper retains neither.
    let offset = unsafe { bb_run_zone(seconds, name.as_ptr(), output.as_mut_ptr(), output.len()) };
    let abbreviation = CStr::from_bytes_until_nul(&output).ok()?.to_str().ok()?;
    Some((
        time::UtcOffset::from_whole_seconds(offset).ok()?,
        abbreviation.into(),
    ))
}
pub fn local_zone(seconds: i64) -> String {
    #[cfg(target_os = "macos")]
    {
        let mut output = [0u8; 64];
        // The native helper writes at most the supplied capacity and retains no pointer.
        unsafe { bb_zone(seconds, output.as_mut_ptr(), output.len()) };
        let n = output.iter().position(|b| *b == 0).unwrap_or_default();
        if n > 0 {
            return String::from_utf8_lossy(&output[..n]).into_owned();
        }
    }
    time::OffsetDateTime::from_unix_timestamp(seconds)
        .ok()
        .and_then(|t| time::UtcOffset::local_offset_at(t).ok())
        .map_or_else(|| "UTC".into(), |offset| format!("UTC{offset}"))
}

// A hidden manual page can keep its WebKit view. If the view is replaced,
// its temporary cookies still belong only to this conversation. Never hand
// either to a research worker, assistance request or another conversation.
#[cfg(target_os = "macos")]
struct ManualStore {
    owner: browser_pages::Owner,
    chat: String,
    ptr: std::ptr::NonNull<c_void>,
}
#[cfg(target_os = "macos")]
impl Drop for ManualStore {
    fn drop(&mut self) {
        unsafe { bb_release(self.ptr.as_ptr()) }
    }
}
#[derive(Default)]
pub struct Platform {
    #[cfg(target_os = "macos")]
    manual: Option<ManualStore>,
    isolated: bool,
    browser_chat: String,
    pub locations: browser_pages::Locations,
    browser_owner: Option<browser_pages::Owner>,
    restore: Option<(browser_pages::Owner, String)>,
    // A failed restore must retry the saved address, not reuse the failed web view.
    reopening: bool,
    assistance: bool,
    pub review_owner: String,
    pub review_failed: bool,
    review_started: Option<(std::time::Instant, u64)>,
    #[cfg(all(target_os = "macos", feature = "snapshots"))]
    history_check: Option<u64>,
    pub reviewed: Option<browser::Reviewed>,
    pub browser: Option<NativeView>,
    pub browsing: bool,
    parked: bool,
    pub state: serde_json::Value,
    device: i32,
    pub page: Option<NativeView>,
    #[cfg(target_os = "macos")]
    pub public_preview: Option<(String, NativeView)>,
    page_key: Option<(String, String)>,
    #[cfg(target_os = "macos")]
    storage: Option<(String, CString)>,
    pub source: String,
    assets: String,
    pub history: i32,
    dictation: String,
    session: u64,
}
impl Platform {
    fn matches_context(
        &self,
        owner: Option<&browser_pages::Owner>,
        chat: &str,
        help: bool,
    ) -> bool {
        self.browser_owner.as_ref() == owner
            && self.browser_chat == chat
            && self.isolated == (help || owner.is_none())
    }

    pub fn clear_review(&mut self) {
        self.reviewed = None;
        if self.review_started.take().is_some() {
            #[cfg(target_os = "macos")]
            unsafe {
                bb_review_clear();
            }
        }
    }
    pub fn reset_browser(&mut self) {
        self.clear_review();
        self.parked = false;
        self.browser = None;
        self.browser_owner = None;
        self.isolated = false;
        self.browser_chat.clear();
        self.restore = None;
        self.reopening = false;
        self.browsing = false;
        self.assistance = false;
        self.review_owner.clear();
        self.review_failed = false;
        self.state = serde_json::Value::Null;
    }
    pub fn reload_page(&mut self) {
        self.page = None;
        self.page_key = None;
        #[cfg(target_os = "macos")]
        {
            self.storage = None;
        }
        self.source.clear();
        self.assets.clear();
        self.history = 0;
    }
    fn same_page(&self, p: &Page) -> bool {
        self.page_key
            .as_ref()
            .is_some_and(|(id, owner)| *id == p.id && *owner == p.owner)
    }
}
impl Desktop {
    // GPUI hides a native view when it is no longer painted. Retain only a
    // manual page explicitly hidden by its owner. This preserves history,
    // sessionStorage and multi-step forms without replaying navigation.
    pub(super) fn park_website(&mut self) {
        if self.view == View::Workspace && self.owns_active_browser() && !self.platform.isolated {
            self.platform.clear_review();
            self.platform.parked = true;
            self.platform.browsing = false;
        }
    }
    pub(super) fn can_resume_website(&self) -> bool {
        let owner = browser_pages::Owner::current(&self.data);
        self.platform.parked
            && owner.is_some()
            && !self.platform.isolated
            && self.workspace_assistance().is_none()
            && self
                .platform
                .matches_context(owner.as_ref(), &self.data.current, false)
    }
    // Only explicit user navigation can restore a site. Startup, model requests
    // and programmatic previews must never start a request to the saved URL.
    pub fn show_web_workspace(&mut self) {
        self.go(View::Workspace);
        if self.can_resume_website() {
            self.platform.parked = false;
            self.platform.browsing = true;
        }
        if self.owns_active_browser() {
            if let Some(address) = self.platform.state["url"].as_str().map(str::to_owned) {
                self.put("address", address);
            }
            return;
        }
        self.platform.reset_browser();
        if let Some(task) = self.panel.assistance.get(&self.data.current) {
            self.put("address", task.url.clone());
        } else if let Some(address) = self.platform.locations.get(&self.data).map(str::to_owned)
            && let Some(owner) = browser_pages::Owner::current(&self.data)
        {
            self.editor = Editor::default();
            self.platform.restore = Some((owner, address.clone()));
            self.put("address", address);
        }
    }
    pub fn sync_preview_values(&mut self) {
        #[cfg(target_os = "macos")]
        if let Some((revision, token)) = &self.platform.storage
            && let Some((id, owner)) = &self.platform.page_key
        {
            // Main thread only. Copy the pending immutable string before the
            // native page can be replaced. Never accept IDs from a document.
            let pointer = unsafe { bb_page_storage(token.as_ptr()) };
            if !pointer.is_null()
                && let Ok(raw) = unsafe { CStr::from_ptr(pointer) }.to_str()
                && let Some(page) = self
                    .data
                    .pages
                    .iter()
                    .find(|p| p.id == *id && p.owner == *owner)
                && self.data.ext.preview_values.save(page, revision, raw)
            {
                self.dirty = true;
            }
        }
    }
    #[cfg(target_os = "macos")]
    fn sync_public_copy(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        let key = &self.panel.key;
        if self.panel.overlay != Some(panels::Layer::Publishing)
            || !self.yes("ext_public_preview")
            || self.panel.public_copy.is_none()
        {
            self.platform.public_preview = None;
            return;
        }
        if self
            .platform
            .public_preview
            .as_ref()
            .is_some_and(|(owner, _)| owner == key)
        {
            return;
        }
        self.platform.public_preview = None;
        let Some((html, assets)) = self
            .panel
            .public_copy
            .as_ref()
            .and_then(|copy| copy.preview().ok())
        else {
            return;
        };
        let (Ok(html), Ok(assets)) = (CString::new(html), CString::new(assets)) else {
            return;
        };
        // The isolated content view holds a creation reference until GPUI retains it.
        unsafe {
            if let Some(view) =
                std::ptr::NonNull::new(bb_public_copy(html.as_ptr(), assets.as_ptr()))
            {
                self.platform.public_preview =
                    NativeView::new(view, w, cx).ok().map(|v| (key.clone(), v));
                bb_release(view.as_ptr());
            }
        }
    }
    pub fn website(&mut self, w: &mut Window, cx: &mut Context<Self>) {
        self.sync_preview_values();
        #[cfg(target_os = "macos")]
        self.sync_public_copy(w, cx);
        let owner = browser_pages::Owner::current(&self.data);
        let help = self.panel.assistance.get(&self.data.current);
        let isolated = help.is_some() || owner.is_none();
        #[cfg(target_os = "macos")]
        if self
            .platform
            .manual
            .as_ref()
            .is_some_and(|s| Some(&s.owner) != owner.as_ref() || s.chat != self.data.current)
        {
            self.platform.manual = None;
        }
        if self.view != View::Workspace {
            if !matches!(self.view, View::Chat | View::Agents) || !self.can_resume_website() {
                self.platform.reset_browser();
            }
        } else if self.platform.parked {
            self.platform.reset_browser();
        } else if self.platform.browser.is_some()
            && !self
                .platform
                .matches_context(owner.as_ref(), &self.data.current, help.is_some())
        {
            let address = help.map(|h| h.url.clone()).unwrap_or_default();
            self.platform.reset_browser();
            self.put("address", address);
        }
        #[cfg(target_os = "macos")]
        if self.view == View::Workspace && self.platform.browser.is_none() {
            unsafe {
                if !isolated
                    && self.platform.manual.is_none()
                    && let Some(owner) = owner
                    && let Some(ptr) = std::ptr::NonNull::new(bb_browser_session())
                {
                    self.platform.manual = Some(ManualStore {
                        owner,
                        chat: self.data.current.clone(),
                        ptr,
                    });
                }
                let store = if isolated {
                    std::ptr::null_mut()
                } else {
                    self.platform
                        .manual
                        .as_ref()
                        .map_or(std::ptr::null_mut(), |s| s.ptr.as_ptr())
                };
                if let Some(p) = std::ptr::NonNull::new(bb_browser(store)) {
                    self.platform.isolated = isolated;
                    self.platform.browser_chat.clone_from(&self.data.current);
                    self.platform.browser = NativeView::new(p, w, cx).ok();
                    self.platform.browser_owner = browser_pages::Owner::current(&self.data);
                    bb_release(p.as_ptr())
                }
            }
        }
        if let Some((owner, address)) = self.platform.restore.take() {
            if Some(owner) != browser_pages::Owner::current(&self.data) {
                self.put("address", "");
            } else if self.get("address") == address
                && self.modal.is_none()
                && self.panel.overlay.is_none()
                && !self.yes("summary")
                && !self.panel.assistance.contains_key(&self.data.current)
            {
                match self.navigate(0) {
                    Ok(()) => self.platform.reopening = true,
                    Err(e) => self.error = e,
                }
            }
        }
        let device = match self.get("device") {
            "Desktop" => 1440,
            "Mobile" => 390,
            _ => 0,
        };
        let Some(p) = self
            .data
            .pages
            .iter()
            .find(|p| self.view == View::Page && p.id == self.page && self.page_allowed(p))
        else {
            self.platform.reload_page();
            return;
        };
        #[cfg(target_os = "macos")]
        if !self.platform.same_page(p)
            || self.platform.source != p.html
            || self.platform.assets != p.assets
            || self.platform.device != device
        {
            self.platform.page = None;
            self.platform.page_key = Some((p.id.clone(), p.owner.clone()));
            self.platform.history = 0;
            self.platform.device = device;
            self.platform.source = p.html.clone();
            self.platform.assets = p.assets.clone();
            let Ok(assets) = CString::new(p.assets.as_bytes()) else {
                return;
            };
            let Ok(html) = CString::new(crate::tree_preview::for_display(p).as_bytes()) else {
                return;
            };
            let revision = crate::preview_storage::Areas::revision(p);
            let Ok(seed) = CString::new(self.data.ext.preview_values.seed(p, &revision)) else {
                return;
            };
            let token = CString::new(id()).unwrap();
            let address = CString::new(p.preview_address()).unwrap();
            self.platform.storage = None;
            // bb_page returns an unattached NSView at +1. NativeView retains it on
            // success, so release the creation reference in both cases.
            unsafe {
                if let Some(view) = std::ptr::NonNull::new(bb_page(
                    html.as_ptr(),
                    device,
                    assets.as_ptr(),
                    seed.as_ptr(),
                    token.as_ptr(),
                    address.as_ptr(),
                )) {
                    self.platform.page = NativeView::new(view, w, cx).ok();
                    self.platform.storage = Some((revision, token));
                    bb_release(view.as_ptr());
                }
            }
        }
    }
    pub fn mic(&self, k: &str, cx: &mut Context<Self>) -> Stateful<Div> {
        let active = self.platform.dictation == k;
        self.hit(
            if active {
                "Stop dictation"
            } else if k == "prompt" {
                "Dictate message"
            } else {
                "Dictate instructions"
            },
            Extra(Operation::Dictate(k.into())),
            cx,
        )
        .size(px(40.))
        .justify_center()
        .when(!self.panel.behind_dialog, |d| {
            d.aria_toggled(if active {
                Toggled::True
            } else {
                Toggled::False
            })
        })
        .when(active, |d| {
            d.bg(rgb(if self.dark { 0x242424 } else { 0xf6f6f7 }))
                .child(glyph("microphone", 18., Some([0xff, 0x9c, 0x33])))
        })
        .when(!active, |d| d.child(self.symbol("microphone", 18.)))
    }
    #[cfg(feature = "snapshots")]
    pub(crate) fn show_listening(&mut self, field: &str) {
        self.platform.dictation = field.to_owned();
        self.focus_field(field);
    }
    pub fn stop_speech(&mut self) {
        if self.platform.dictation.is_empty() {
            return;
        }
        self.platform.session += 1;
        self.platform.dictation.clear();
        #[cfg(target_os = "macos")]
        // Called on the main thread, which owns the audio engine.
        unsafe {
            bb_stop();
        }
    }
    pub fn dictate(&mut self, k: String, cx: &mut Context<Self>) -> Result<()> {
        if !self.platform.dictation.is_empty() {
            self.stop_speech();
            return Ok(());
        }
        if cfg!(any(test, feature = "snapshots", not(target_os = "macos"))) {
            return Err("On-device dictation needs the signed macOS app.".into());
        }
        #[cfg(target_os = "macos")]
        {
            let mut edit = speech::SpeechEdit::begin(self, &k)?;
            self.platform.dictation = k.clone();
            self.platform.session += 1;
            let version = self.platform.session;
            // The platform checks microphone and on-device recognition permission.
            unsafe {
                bb_dictate();
            }
            cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor()
                        .timer(Duration::from_millis(100))
                        .await;
                    if !this
                        .update(cx, |s, cx| {
                            if s.platform.session != version {
                                return false;
                            }
                            // Copy both null-terminated strings while on the main queue.
                            let (text, error, on) = unsafe {
                                (
                                    CStr::from_ptr(bb_words()).to_string_lossy().into_owned(),
                                    CStr::from_ptr(bb_speech_error())
                                        .to_string_lossy()
                                        .into_owned(),
                                    bb_listening() == 1,
                                )
                            };
                            if !error.is_empty() {
                                s.error = error;
                            }
                            match edit.update(s, &text) {
                                Ok(true) => {}
                                status => {
                                    if let Err(e) = status {
                                        s.error = e;
                                    }
                                    s.stop_speech();
                                    cx.notify();
                                    return false;
                                }
                            }
                            if !on {
                                s.platform.dictation.clear();
                            }
                            cx.notify();
                            on
                        })
                        .unwrap_or(false)
                    {
                        break;
                    }
                }
            })
            .detach();
        }
        Ok(())
    }
}

pub fn measure(width: Option<i32>, top: i32) -> i32 {
    #[cfg(target_os = "macos")]
    {
        use std::io::{BufRead, Read};
        let mut input = std::io::stdin().lock();
        // Keep form values in the pipe, never in command arguments or page HTML.
        let mut fields = Vec::new();
        let interactive = std::env::args().nth(4).as_deref() == Some("--interactive");
        if width.is_some()
            && (top >= 0 || interactive)
            && (input
                .by_ref()
                .take(if interactive { 4194305 } else { 524289 })
                .read_until(b'\n', &mut fields)
                .is_err()
                || fields.len() > if interactive { 4194304 } else { 524288 }
                || fields.pop() != Some(b'\n'))
        {
            return 1;
        }
        let mut page = Vec::new();
        if input.take(1048577).read_to_end(&mut page).is_ok()
            && page.len() <= 1048576
            && let Ok(text) = CString::new(page)
        {
            unsafe extern "C" {
                fn bb_audit(html: *const c_char, plan: *const c_char, assets: *const c_char)
                -> i32;
                fn bb_research(
                    html: *const c_char,
                    width: i32,
                    top: i32,
                    toggles: *const u16,
                    count: usize,
                    fields: *const u8,
                    length: usize,
                    interactive: bool,
                ) -> i32;
            }
            // Dedicated process on the main thread. No profile or app services.
            return unsafe {
                if let Some(n) = width {
                    let Ok(toggles) = std::env::args()
                        .skip(if interactive { 5 } else { 4 })
                        .map(|v| v.parse::<u16>())
                        .collect::<std::result::Result<Vec<_>, _>>()
                    else {
                        return 1;
                    };
                    if toggles.len() > 100 {
                        return 1;
                    }
                    bb_research(
                        text.as_ptr(),
                        n,
                        top,
                        toggles.as_ptr(),
                        toggles.len(),
                        fields.as_ptr(),
                        fields.len(),
                        interactive,
                    )
                } else {
                    bb_audit(text.as_ptr(), std::ptr::null(), std::ptr::null())
                }
            };
        }
    }
    1
}
pub fn check_input() -> i32 {
    #[cfg(target_os = "macos")]
    {
        use std::io::Read;
        let Ok(data) = serde_json::from_reader::<_, serde_json::Value>(
            std::io::stdin().take(42 * 1024 * 1024),
        ) else {
            return 1;
        };
        let Some(html) = data["html"].as_str().filter(|s| s.len() <= 1048576) else {
            return 1;
        };
        if !data["steps"].is_null() && crate::browser_checks::validate(&data["steps"]).is_err() {
            return 1;
        }
        let Ok(page) = CString::new(html) else {
            return 1;
        };
        let Ok(plan) = CString::new(data["steps"].to_string()) else {
            return 1;
        };
        unsafe extern "C" {
            fn bb_audit(html: *const c_char, plan: *const c_char, assets: *const c_char) -> i32;
        }
        // Both buffers live until the synchronous WebKit worker finishes.
        let Ok(assets) = CString::new(data["assets"].as_str().unwrap_or("")) else {
            return 1;
        };
        unsafe {
            bb_audit(
                page.as_ptr(),
                if data["steps"].is_null() {
                    std::ptr::null()
                } else {
                    plan.as_ptr()
                },
                assets.as_ptr(),
            )
        }
    }
    #[cfg(not(target_os = "macos"))]
    1
}
pub fn audit(html: &str) -> Result<serde_json::Value> {
    render_report(html, None)
}
pub fn render_report(html: &str, width: Option<u32>) -> Result<serde_json::Value> {
    web_report(html, width, None)
}
pub fn web_report(
    html: &str,
    width: Option<u32>,
    steps: Option<&serde_json::Value>,
) -> Result<serde_json::Value> {
    asset_report(html, width, steps, "")
}
pub fn asset_report(
    html: &str,
    width: Option<u32>,
    steps: Option<&serde_json::Value>,
    assets: &str,
) -> Result<serde_json::Value> {
    isolated_report(html, width, steps, assets, None, &[], false)
}
pub fn research_report(
    html: &str,
    width: u32,
    toggles: &[u16],
    viewport: Option<(i64, &[serde_json::Value])>,
) -> Result<serde_json::Value> {
    if !(480..=2880).contains(&width)
        || viewport
            .is_some_and(|(y, fields)| !(0..=i32::MAX as i64).contains(&y) || fields.len() > 100)
        || toggles.len() > 100
    {
        return Err("Inspect a valid research page first.".into());
    }
    isolated_report(html, Some(width), None, "", viewport, toggles, false)
}
pub fn interactive_report(
    html: &str,
    width: u32,
    events: &[serde_json::Value],
    viewport: Option<i64>,
    bundle: Option<&crate::browser::resources::Bundle>,
) -> Result<serde_json::Value> {
    if !(480..=2880).contains(&width)
        || events.len() > 32
        || viewport.is_some_and(|y| !(0..=i32::MAX as i64).contains(&y))
    {
        return Err("Reopen the interactive page.".into());
    }
    let report = isolated_report(
        html,
        Some(width),
        None,
        &bundle
            .map(serde_json::to_string)
            .transpose()
            .map_err(|_| "Cannot prepare page resources.")?
            .unwrap_or_default(),
        Some((viewport.unwrap_or(-1), events)),
        &[],
        true,
    )?;
    if report["gated"] == true
        || crate::crawler::challenge(
            report["title"].as_str().unwrap_or_default(),
            report["text"].as_str().unwrap_or_default(),
        )
    {
        return Err("This site requires manual access. No source was captured.".into());
    }
    if report["applied"].as_u64() != Some(events.len() as u64)
        || !report["controls"].is_array()
        || !report["text"].is_string()
    {
        return Err("The interactive page changed. Open it again.".into());
    }
    Ok(report)
}
fn isolated_report(
    html: &str,
    width: Option<u32>,
    steps: Option<&serde_json::Value>,
    assets: &str,
    viewport: Option<(i64, &[serde_json::Value])>,
    toggles: &[u16],
    interactive: bool,
) -> Result<serde_json::Value> {
    if let Some(plan) = steps {
        crate::browser_checks::validate(plan)?;
    }
    if html.len() > 1048576 {
        return Err("Website exceeds 1 MB.".into());
    }
    use std::{
        io::Write,
        process::{Command, Stdio},
    };
    if !cfg!(target_os = "macos") {
        return Err("Website layout checks require macOS.".into());
    }
    #[cfg(not(test))]
    let audit_exe = std::env::current_exe().map_err(|e| e.to_string())?;
    #[cfg(test)]
    let audit_exe =
        std::env::var_os("BB_TEST_MEASURE_EXE").ok_or("Supply the snapshot test binary.")?;
    let mut command = Command::new(audit_exe);
    if !interactive && (steps.is_some() || !assets.is_empty()) {
        command.arg("--check-html");
    } else if let Some(n) = width {
        command.arg("--research-html").arg(n.to_string());
        command.arg(viewport.map_or(-1, |(top, _)| top).to_string());
        if interactive {
            command.arg("--interactive");
        }
        command.args(toggles.iter().map(u16::to_string));
    } else {
        command.arg("--measure-html");
    }
    let mut child = command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let mut input = child.stdin.take().ok_or("Cannot preview page.")?;
    let data = if interactive && !assets.is_empty() {
        let fields = viewport.ok_or("Missing page steps.")?.1;
        format!(
            "{{\"events\":{},\"bundle\":{assets}}}\n{html}",
            json!(fields)
        )
    } else if steps.is_some() || !assets.is_empty() {
        json!({"html":html,"steps":steps,"assets":assets}).to_string()
    } else if let Some((_, fields)) = viewport {
        format!("{}\n{html}", json!(fields))
    } else {
        html.to_owned()
    };
    std::thread::spawn(move || {
        let _ = input.write_all(data.as_bytes());
    });
    let pipe = child.stdout.take().ok_or("Missing preview output.")?;
    let reader = std::thread::spawn(move || {
        use std::io::Read;
        let mut bytes = Vec::new();
        pipe.take(27_262_977).read_to_end(&mut bytes).map(|_| bytes)
    });
    let started = Instant::now();
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if started.elapsed() > Duration::from_secs(if steps.is_some() { 22 } else { 12 })
            || crate::tool_settings::remaining(Duration::MAX).is_err()
        {
            let _ = child.kill();
            let _ = child.wait();
            return Err("Website preview timed out.".into());
        }
        std::thread::sleep(Duration::from_millis(30));
    }
    let out = reader
        .join()
        .map_err(|_| "Preview stopped.")?
        .map_err(|_| "Cannot read preview.")?;
    let metrics: serde_json::Value =
        serde_json::from_slice(&out).map_err(|_| "Cannot measure the website.")?;
    if width.is_some() {
        return Ok(metrics);
    }
    if metrics[0]["width"] != 1440
        || metrics[0]["height"] != 900
        || metrics[1]["width"] != 390
        || metrics[1]["height"] != 844
    {
        return Err("Preview sizes unavailable.".into());
    }
    if let Some(plan) = steps {
        for i in [0, 1] {
            crate::browser_checks::verify_steps(plan, &metrics[i]["interactions"])?;
        }
    }
    Ok(metrics)
}

#[cfg(all(target_os = "macos", feature = "snapshots"))]
pub fn capture(path: &str) -> Option<[f64; 4]> {
    unsafe extern "C" {
        fn bb_capture(filename: *const c_char, bounds: *mut f64) -> i32;
    }
    let temp = CString::new(format!("{path}.site.png")).unwrap();
    let mut rect = [0.; 4];
    // Test-only capture copies four values from the synthetic AppKit view.
    match unsafe { bb_capture(temp.as_ptr(), rect.as_mut_ptr()) } {
        2 => Some(rect),
        -1 => panic!("Embedded view capture failed"),
        _ => None,
    }
}
impl Desktop {
    // Never show a URL from a parked browser for another project, chat or
    // assistance request. Restoring text must not perform navigation.
    fn owns_active_browser(&self) -> bool {
        let help = self.panel.assistance.get(&self.data.current);
        let owner = browser_pages::Owner::current(&self.data);
        self.platform.browsing
            && owner.is_some()
            && self
                .platform
                .matches_context(owner.as_ref(), &self.data.current, help.is_some())
            && self.platform.assistance == help.is_some()
            && (!self.platform.assistance || self.platform.review_owner == self.data.current)
    }
    pub(super) fn displayed_address(&self) -> String {
        let help = self.panel.assistance.get(&self.data.current);
        if self.owns_active_browser()
            && let Some(url) = self.platform.state["url"]
                .as_str()
                .filter(|v| !v.is_empty())
        {
            return url.to_owned();
        }
        if let Some(task) = help {
            return task.url.clone();
        }
        self.platform
            .locations
            .get(&self.data)
            .unwrap_or_default()
            .to_owned()
    }
    pub fn restore_empty_address(&mut self, next: &str) {
        if next != "address"
            && self.editor.key == "address"
            && self.view == View::Workspace
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && self.get("address").trim().is_empty()
        {
            self.put("address", self.displayed_address());
        }
    }
    fn website_address(&self) -> Result<String> {
        let value = self.get("address").trim();
        if value.is_empty() || value.len() > 8192 {
            return Err("Enter a website address.".into());
        }
        let url = if value.contains("://") {
            value.to_string()
        } else {
            format!("https://{value}")
        };
        Ok(services::public_url(&url)?.to_string())
    }
    // Only a user action can leave the app. Restoring a tab or an agent task
    // must never open a browser with the user's cookies.
    pub fn visit_website(&mut self, _cx: &mut Context<Self>) -> Result<()> {
        #[cfg(target_os = "macos")]
        return self.navigate(0);
        #[cfg(not(target_os = "macos"))]
        {
            if self.view != View::Workspace || self.modal.is_some() || self.panel.overlay.is_some() {
                return Err("Open Workspace first.".into());
            }
            let address = self.website_address()?;
            if !cfg!(any(test, feature = "snapshots")) {
                _cx.open_url(&address);
            }
            self.put("address", address);
            Ok(())
        }
    }
    pub fn navigate(&mut self, action: i32) -> Result<()> {
        #[cfg(target_os = "macos")]
        if self.view == View::Page
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && self.platform.page.is_some()
            && matches!(action, 1 | 2)
        {
            self.platform.history = unsafe { bb_page_history(action) };
            return Ok(());
        }
        if self.view != View::Workspace || self.modal.is_some() || self.panel.overlay.is_some() {
            return Err("Open Workspace first.".into());
        }
        self.platform.clear_review();
        self.platform.review_failed = false;
        if action == 5 {
            #[cfg(target_os = "macos")]
            if !self.platform.isolated {
                self.platform.manual = None;
            }
            if !self.panel.assistance.contains_key(&self.data.current)
                && !self.platform.assistance
                && let Some(profile) = &self.profile
            {
                self.platform.locations.remember(profile, &self.data, None);
            }
            self.platform.reset_browser();
            self.put("address", "");
            self.editor = Default::default();
            return Ok(());
        }
        if self.platform.browser.is_none() {
            return Err("Website navigation requires macOS.".into());
        }
        if !self.platform.matches_context(
            browser_pages::Owner::current(&self.data).as_ref(),
            &self.data.current,
            self.panel.assistance.contains_key(&self.data.current),
        ) {
            return Err("The browser owner changed.".into());
        }
        if action == 0 {
            self.platform.assistance = self.panel.assistance.contains_key(&self.data.current);
            self.platform.review_owner = self.data.current.clone();
        }
        let address = if action == 0 {
            self.website_address()?
        } else {
            String::new()
        };
        #[cfg(target_os = "macos")]
        unsafe {
            let s = CString::new(address.as_bytes()).map_err(|_| "Invalid address.")?;
            bb_navigate(action, s.as_ptr());
        }
        self.platform.reopening = false;
        if action == 0 {
            if !self.platform.assistance {
                self.remember_task(browser_pages::Selection::Manual);
            }
            self.put("address", address);
            self.editor = Editor::default();
        } else if matches!(action, 1..=3) {
            self.put("address", self.displayed_address());
        }
        self.platform.browsing = true;
        Ok(())
    }
    pub(super) fn reopening_page(&self) -> bool {
        self.platform.reopening
            && self.owns_active_browser()
            && !self.platform.assistance
            && self.platform.locations.get(&self.data).is_some()
    }
    pub(super) fn opening_saved_page(&self) -> bool {
        self.reopening_page()
            && !self.platform.state["error"]
                .as_str()
                .is_some_and(|e| !e.is_empty())
    }
    #[cfg(target_os = "macos")]
    fn observe_restore(&mut self, state: &serde_json::Value) {
        if self.reopening_page()
            && state["loading"] == false
            && state["finished"] == true
            && state["error"] == ""
        {
            self.platform.reopening = false;
        }
    }
    pub(super) fn retry_saved_page(&mut self, owner: browser_pages::Owner) -> Result<()> {
        if self.view != View::Workspace
            || self.modal.is_some()
            || self.panel.overlay.is_some()
            || Some(owner) != browser_pages::Owner::current(&self.data)
            || !self.owns_active_browser()
            || self.platform.assistance
            || self.platform.locations.get(&self.data).is_none()
            || !self.platform.state["error"]
                .as_str()
                .is_some_and(|e| !e.is_empty())
        {
            return Err("Saved page unavailable.".into());
        }
        self.platform.reset_browser();
        self.show_web_workspace();
        Ok(())
    }
    #[cfg(feature = "snapshots")]
    pub(super) fn saved_page_fixture(&mut self, failed: bool) {
        self.platform.browser_owner = browser_pages::Owner::current(&self.data);
        self.platform.browser_chat.clone_from(&self.data.current);
        self.platform.restore = None;
        self.platform.browsing = true;
        self.platform.reopening = true;
        self.platform.state =
            json!({"finished":false,"loading":!failed,"error":if failed{"Offline"}else{""}});
    }
    // A redirect or late completion may arrive after focus has left the address bar.
    // Keep non-empty user edits until an explicit navigation or Escape.
    #[cfg(target_os = "macos")]
    fn sync_browser_address(&mut self, state: &serde_json::Value) {
        if !self.yes("address_edited")
            && !self.reopening_page()
            && self.owns_active_browser()
            && let Some(url) = state["url"].as_str().filter(|url| !url.is_empty())
        {
            self.put("address", url);
        }
    }
    pub fn update_browser(&mut self, cx: &mut Context<Self>) {
        self.sync_preview_values();
        #[cfg(target_os = "macos")]
        if self.view == View::Page && self.platform.page.is_some() {
            let history = unsafe { bb_page_history(0) };
            if self.platform.history != history {
                self.platform.history = history;
                cx.notify();
            }
        }
        #[cfg(target_os = "macos")]
        if self.view == View::Workspace
            && self.platform.browsing
            && self.platform.browser.is_some()
            && self.platform.matches_context(
                browser_pages::Owner::current(&self.data).as_ref(),
                &self.data.current,
                self.panel.assistance.contains_key(&self.data.current),
            )
        {
            let data = unsafe {
                let p = bb_browser_state();
                if p.is_null() {
                    return;
                }
                CStr::from_ptr(p).to_bytes().to_vec()
            };
            if let Ok(s) = serde_json::from_slice::<serde_json::Value>(&data)
                && s != self.platform.state
            {
                self.observe_restore(&s);
                self.sync_browser_address(&s);
                if s["finished"] == true
                    && s["loading"] == false
                    && s["error"] == ""
                    && !self.platform.assistance
                    && !self.panel.assistance.contains_key(&self.data.current)
                    && let Some(profile) = &self.profile
                    && let Some(address) = s["url"].as_str().filter(|u| !u.is_empty())
                {
                    self.platform
                        .locations
                        .remember(profile, &self.data, Some(address));
                }
                self.platform.state = s;
                cx.notify();
            }
            if self.platform.review_started.is_some() {
                if let Err(e) = self.read_review() {
                    self.platform.clear_review();
                    self.platform.review_failed = true;
                    self.error = e;
                }
                cx.notify();
            }
        }
    }
}

#[::core::prelude::v1::test]
fn preview_history_is_bound_to_one_page_and_owner() {
    let mut platform = Platform {
        history: 4,
        page_key: Some(("one".into(), "project".into())),
        ..Default::default()
    };
    let mut p = Page {
        id: "one".into(),
        owner: "project".into(),
        ..Default::default()
    };
    assert!(platform.same_page(&p));
    p.owner = "other".into();
    assert!(!platform.same_page(&p));
    p.owner = "project".into();
    p.id = "two".into();
    assert!(!platform.same_page(&p));
    p.id = "one".into();
    platform.reload_page();
    assert!(!platform.same_page(&p));
    assert_eq!(platform.history, 0);
}

#[::core::prelude::v1::test]
fn website_context_separates_agent_runs_and_assistance() {
    use browser_pages::Owner;
    let agent = Owner::Agent("one".into());
    let mut p = Platform {
        browser_chat: "run".into(),
        browser_owner: Some(agent.clone()),
        ..Default::default()
    };
    assert!(p.matches_context(Some(&agent), "run", false));
    assert!(!p.matches_context(Some(&agent), "other", false));
    assert!(!p.matches_context(Some(&Owner::Agent("other".into())), "run", false));
    assert!(!p.matches_context(Some(&agent), "run", true));
    p.isolated = true;
    assert!(!p.matches_context(Some(&agent), "run", false));
    assert!(p.matches_context(Some(&agent), "run", true));
    assert!(!p.matches_context(None, "run", true));
}

impl Desktop {
    pub fn reviewable(&self) -> bool {
        self.view == View::Workspace
            && self.data.current == self.platform.review_owner
            && self.platform.assistance
            && self.platform.browsing
            && self.platform.browser_owner.is_some()
            && self.owns_active_browser()
            && self.platform.browser.is_some()
            && self.platform.state["finished"] == true
            && self.platform.state["loading"] == false
            && self.platform.state["error"] == ""
            && self
                .panel
                .assistance
                .get(&self.data.current)
                .is_some_and(|task| {
                    self.platform.state["url"] == task.url && self.get("address") == task.url
                })
    }
    pub fn reviewing(&self) -> bool {
        self.platform.review_started.is_some()
    }
    pub fn start_review(&mut self) -> Result<()> {
        if self.modal.is_some() || self.panel.overlay.is_some() || !self.reviewable() {
            return Err("Open the requested source in Workspace first.".into());
        }
        self.platform.clear_review();
        #[cfg(target_os = "macos")]
        {
            let nav = self.platform.state["navigation"]
                .as_u64()
                .ok_or("Reload the requested page.")?;
            let address = CString::new(self.get("address")).map_err(|_| "Invalid address.")?;
            if unsafe { bb_review_start(address.as_ptr(), nav) } != 0 {
                self.platform.review_started = Some((std::time::Instant::now(), nav));
                return Ok(());
            }
        }
        Err("Return to the requested page and try again.".into())
    }
    #[cfg(target_os = "macos")]
    fn read_review(&mut self) -> Result<()> {
        let Some((since, nav)) = self.platform.review_started else {
            return Ok(());
        };
        if !self.reviewable()
            || self.platform.state["navigation"] != nav
            || since.elapsed().as_secs() >= 10
        {
            return Err("Could not read this page. Return to the requested source.".into());
        }
        let raw = unsafe { bb_review_text() };
        if raw.is_null() {
            return Ok(());
        }
        let mut page: browser::Reviewed =
            serde_json::from_slice(unsafe { CStr::from_ptr(raw) }.to_bytes())
                .map_err(|_| "No readable public text. Check the page or share an excerpt.")?;
        self.platform.clear_review();
        page.filter_links()?;
        page.check(self.get("address"))?;
        self.platform.reviewed = Some(page);
        self.editor = Default::default();
        Ok(())
    }
    #[cfg(all(target_os = "macos", feature = "snapshots"))]
    pub fn fixture_review(&mut self, cx: &mut Context<Self>) -> bool {
        if self.platform.reviewed.is_some() {
            return true;
        }
        if !self.platform.browsing {
            let address = CString::new(self.get("address")).unwrap();
            let markup=c"<p>Index of public records</p><p hidden>Excluded</p><input value='Hidden value'><p id='entry'></p><script>const a=document.createElement('a');a.href='/volume';a.innerText='Volume 3, page 12.';document.querySelector('#entry').append(a)</script>";
            unsafe { bb_review_fixture(markup.as_ptr(), address.as_ptr()) };
            self.platform.browsing = true;
            self.platform.assistance = true;
            self.platform.review_owner = self.data.current.clone();
        } else {
            self.update_browser(cx);
            assert!(self.error.is_empty(), "{}", self.error);
            if let Some(page) = self.platform.reviewed.as_ref() {
                assert_eq!(page.links.len(), 1);
                assert!(!page.links[0].selected);
                assert!(
                    page.text.contains("Volume 3, page 12.")
                        && !page.text.contains("Hidden value")
                        && !page.text.contains("Excluded")
                );
                return false;
            }
            if self.reviewable() && !self.reviewing() {
                let generation = self.platform.state["navigation"].as_u64().unwrap();
                match self.platform.history_check {
                    None => {
                        self.platform.history_check = Some(generation);
                        unsafe { bb_review_history_fixture() };
                    }
                    Some(old) if generation > old => {
                        let address = CString::new(self.get("address")).unwrap();
                        assert_eq!(unsafe { bb_review_start(address.as_ptr(), old) }, 0);
                        self.start_review().unwrap();
                    }
                    _ => {}
                }
            }
        }
        false
    }
}

#[cfg(all(test, feature = "snapshots", target_os = "macos"))]
mod address_tests {
    use crate::{Desktop, TestAppContext, store::Store};
    use serde_json::json;
    #[gpui::test]
    fn hide_restores_the_live_page_without_reloading_a_login_url(cx: &mut TestAppContext) {
        use crate::Cmd::*;
        cx.add_window(Desktop::new)
            .update(cx, |a, _, cx| {
                a.data = Store::default();
                a.data.new_chat(String::new(), String::new());
                a.show_web_workspace();
                a.saved_page_fixture(false);
                a.platform.reopening = false;
                let login = "https://example.org/login";
                a.platform.state = json!({"finished":true,"url":login,"back":true});
                a.dispatch(HideWorkspace, cx);
                assert!(a.can_resume_website());
                assert!(!a.platform.browsing && a.platform.locations.get(&a.data).is_none());
                a.dispatch(ToggleWorkspace, cx);
                assert!(a.owns_active_browser() && a.platform.restore.is_none());
                assert_eq!(a.get("address"), login);
                assert_eq!(a.platform.state["back"], true);
                a.dispatch(HideWorkspace, cx);
                a.data.new_chat(String::new(), String::new());
                assert!(!a.can_resume_website());
                a.show_web_workspace();
                assert!(a.platform.state.is_null() && a.get("address").is_empty());
            })
            .unwrap();
    }
    #[gpui::test]
    fn saved_page_retry_replaces_the_failed_session_for_one_owner(cx: &mut TestAppContext) {
        use crate::{
            Cmd::*,
            browser_pages::Owner,
            panels::{Operation::AgentPage, op},
            store::Agent,
        };
        for agent in [false, true] {
            cx.add_window(Desktop::new)
                .update(cx, |a, _, cx| {
                    a.data = Store::default();
                    if agent {
                        a.data.agents.push(
                            Agent {
                                id: "reader".into(),
                                name: "Reader".into(),
                                ..Default::default()
                            }
                            .into(),
                        );
                        a.dispatch(op(AgentPage("reader".into())), cx);
                    } else {
                        a.data.new_chat(String::new(), String::new());
                    }
                    let url = "https://example.org/library";
                    let owner = Owner::current(&a.data).unwrap();
                    a.platform
                        .locations
                        .remember(a.profile.as_ref().unwrap(), &a.data, Some(url));
                    a.show_web_workspace();
                    let retry = || RetrySavedPage(owner.clone());
                    a.saved_page_fixture(false);
                    assert!(a.opening_saved_page());
                    assert!(a.action(retry(), cx).is_err());
                    a.observe_restore(&json!({"finished":true,"loading":false,"error":""}));
                    assert!(!a.reopening_page());
                    a.saved_page_fixture(true);
                    assert!(!a.opening_saved_page());
                    assert!(
                        a.action(RetrySavedPage(Owner::Agent("other".into())), cx)
                            .is_err()
                    );
                    a.action(retry(), cx).unwrap();
                    assert_eq!(a.platform.restore, Some((owner.clone(), url.to_owned())));
                    assert_eq!(a.get("address"), url);
                    assert!(!a.platform.browsing && a.platform.state.is_null());
                    assert!(a.action(retry(), cx).is_err());
                    a.saved_page_fixture(true);
                    a.platform.reopening = false;
                    a.action(retry(), cx).unwrap();
                    assert_eq!(a.platform.restore, Some((owner.clone(), url.to_owned())));
                    a.saved_page_fixture(true);
                    a.action(ClosePage, cx).unwrap();
                    assert!(a.platform.locations.get(&a.data).is_none());
                    assert!(a.action(retry(), cx).is_err() && a.jobs.is_empty());
                })
                .unwrap();
        }
    }
    #[gpui::test]
    fn redirect_keeps_an_edited_address_on_blur_and_ignores_other_owners(cx: &mut TestAppContext) {
        cx.add_window(Desktop::new)
            .update(cx, |a, _, _| {
                a.data = Store::default();
                a.data.new_chat(String::new(), String::new());
                a.go(crate::View::Workspace);
                a.platform.browser_owner = crate::browser_pages::Owner::current(&a.data);
                a.platform.browser_chat.clone_from(&a.data.current);
                a.platform.browsing = true;
                let late = json!({"url":"https://example.org/final"});
                a.focus_field("address");
                a.commit_input("address", "example.org/draft".into())
                    .unwrap();
                a.focus_field("prompt");
                a.sync_browser_address(&late);
                assert_eq!(a.get("address"), "example.org/draft");
                a.focus_field("address");
                a.commit_input("address", "".into()).unwrap();
                a.focus_field("prompt");
                a.sync_browser_address(&late);
                assert_eq!(a.get("address"), "https://example.org/final");
                a.put("address", "");
                a.data.new_chat(String::new(), String::new());
                a.sync_browser_address(&late);
                assert!(a.get("address").is_empty());
            })
            .unwrap();
    }
}
