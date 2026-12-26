// Compute the same line ranges for review and for the unsaved editor buffer.
// Bound the alignment table even for large, completely rewritten files.
use super::*;
use widgets::*;
#[derive(Debug)]
struct Line<'a> {
    before: Option<usize>,
    after: Option<usize>,
    text: &'a str,
}
impl Line<'_> {
    fn changed(&self) -> bool {
        self.before.is_none() || self.after.is_none()
    }
}
fn compare<'a>(original: &'a str, edited: &'a str) -> Vec<Line<'a>> {
    let a: Vec<_> = original.split_inclusive('\n').collect();
    let b: Vec<_> = edited.split_inclusive('\n').collect();
    let first = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let last = a[first..]
        .iter()
        .rev()
        .zip(b[first..].iter().rev())
        .take_while(|(x, y)| x == y)
        .count();
    let (n, m) = (a.len() - first - last, b.len() - first - last);
    let mut rows = Vec::new();
    let keep = |i, j| Line {
        before: Some(i + 1),
        after: Some(j + 1),
        text: a[i],
    };
    rows.extend((0..first).map(|i| keep(i, i)));
    let width = m + 1;
    let cells = (n + 1).saturating_mul(width);
    let mut table = vec![0u32; if cells <= 1_000_000 { cells } else { 0 }];
    if !table.is_empty() {
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                let k = i * width + j;
                table[k] = if a[first + i] == b[first + j] {
                    1 + table[k + width + 1]
                } else {
                    table[k + 1].max(table[k + width])
                };
            }
        }
    }
    let (mut i, mut j) = (0, 0);
    while i < n || j < m {
        let k = i * width + j;
        if i < n && j < m && a[first + i] == b[first + j] {
            rows.push(keep(first + i, first + j));
            i += 1;
            j += 1;
        } else if i < n && (j == m || table.is_empty() || table[k + width] >= table[k + 1]) {
            rows.push(Line {
                before: Some(first + i + 1),
                after: None,
                text: a[first + i],
            });
            i += 1;
        } else {
            rows.push(Line {
                before: None,
                after: Some(first + j + 1),
                text: b[first + j],
            });
            j += 1;
        }
    }
    rows.extend((0..last).map(|i| keep(first + n + i, first + m + i)));
    rows
}
impl Desktop {
    pub fn changes(&self, reveal: bool, cx: &mut Context<Self>) -> Div {
        let rows = compare(&self.original, self.get("source"));
        let mut visible = Vec::new();
        for (i, line) in rows.iter().enumerate() {
            if line.changed() {
                let first = i
                    .saturating_sub(3)
                    .max(visible.last().map_or(0, |n: &usize| *n + 1));
                visible.extend(first..(i + 4).min(rows.len()));
            }
        }
        let mut panel = col()
            .flex_none()
            .border_1()
            .border_color(self.line())
            .rounded(px(10.))
            .overflow_hidden()
            .font_family("Menlo")
            .text_size(px(12.))
            .line_height(px(19.));
        let page = self
            .get("changes_page")
            .parse::<usize>()
            .unwrap_or_default()
            .min(visible.len().saturating_sub(1) / 100);
        let mut first_change = None;
        let mut index = 0;
        let mut last = None;
        let number = |n: Option<usize>| {
            div()
                .w(px(44.))
                .flex_none()
                .pr(px(8.))
                .text_right()
                .text_color(self.muted())
                .child(n.map(|i| i.to_string()).unwrap_or_default())
        };
        for &i in visible.iter().skip(page * 100).take(100) {
            let line = &rows[i];
            if last != Some(i) {
                index += 1;
                let start = |old: bool| {
                    rows[..i]
                        .iter()
                        .filter(|r| {
                            if old {
                                r.before.is_some()
                            } else {
                                r.after.is_some()
                            }
                        })
                        .count()
                        + 1
                };
                panel = panel.child(
                    div()
                        .px(px(12.))
                        .py(px(5.))
                        .bg(self.side())
                        .text_color(self.muted())
                        .child(format!("@@ −{} +{} @@", start(true), start(false))),
                );
            }
            last = Some(i + 1);
            if line.changed() {
                first_change.get_or_insert(index);
            }
            index += 1;
            let (prefix, color) = if line.before.is_none() {
                ("+", 0x2da2672b)
            } else if line.after.is_none() {
                ("−", 0xdc454526)
            } else {
                (" ", 0)
            };
            panel = panel.child(
                div()
                    .flex()
                    .px(px(6.))
                    .bg(rgba(color))
                    .child(number(line.before))
                    .child(number(line.after))
                    .child(div().w(px(18.)).flex_none().child(prefix))
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .child(line.text.trim_end_matches('\n').replace('\r', "␍")),
                    ),
            );
            if !line.text.ends_with('\n') {
                index += 1;
                panel = panel.child(
                    div()
                        .pl(px(108.))
                        .text_color(self.muted())
                        .italic()
                        .child("No newline at end of file"),
                );
            }
        }
        if reveal && let Some(index) = first_change {
            // In a split Workspace the context lines can fill the entire viewport.
            let scroll = self.panel.source_scroll.clone();
            panel = panel.on_children_prepainted(move |items, w, _| {
                if let Some(line) = items.get(index) {
                    let frame = scroll.bounds();
                    if line.bottom() > frame.bottom() && frame.size.height > px(0.) {
                        let offset = scroll.offset();
                        scroll.set_offset(point(
                            offset.x,
                            (offset.y + frame.top() - line.top()).min(px(0.)),
                        ));
                        w.request_animation_frame();
                    }
                }
            });
        }
        if visible.len() > 100 {
            let go = |n: usize| Choose("changes_page".into(), n.to_string());
            let mut nav = panels::bar().p(px(6.));
            if page > 0 {
                nav = nav.child(self.button("Previous", go(page - 1), cx))
            }
            if (page + 1) * 100 < visible.len() {
                nav = nav.child(self.button("Next", go(page + 1), cx))
            }
            panel = panel.child(nav);
        }
        panel
    }
}
#[::core::prelude::v1::test]
fn independent_changes_preserve_both_files_and_newlines() {
    for (a, b) in [
        ("a\nb\nc\nd\n", "X\nb\nc\nY\n"),
        ("x\n", "x"),
        ("", "🦀\n"),
        ("a\r\n", "a\n"),
        ("b\na\nb", "b\nb"),
    ] {
        let lines = compare(a, b);
        assert!(lines.iter().any(Line::changed));
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.before.is_some())
                .map(|l| l.text)
                .collect::<String>(),
            a
        );
        assert_eq!(
            lines
                .iter()
                .filter(|l| l.after.is_some())
                .map(|l| l.text)
                .collect::<String>(),
            b
        );
    }
    assert_eq!(
        compare("a\nb\nc\nd\n", "X\nb\nc\nY\n")
            .iter()
            .filter(|l| l.changed())
            .count(),
        4
    );
}

pub fn folder_request(a: &serde_json::Value) -> store::Result<()> {
    if a["action"] != "mkdir"
        || a.as_object().is_none_or(|v| {
            v.keys()
                .any(|k| !matches!(k.as_str(), "tool" | "connection" | "action" | "path"))
        })
    {
        return Err("For mkdir supply only a connection and a path.".into());
    }
    Ok(())
}
impl Store {
    pub fn create_draft(&self, run: &str, index: usize) -> Result<(String, String, bool)> {
        let c = self
            .chats
            .iter()
            .find(|c| c.id == run && !c.archived)
            .ok_or("Chat unavailable.")?;
        if c.edits.iter().any(|m| m.event == index) {
            return Err("Draft already applied.".into());
        }
        let event = c.events.get(index).ok_or("Draft unavailable.")?;
        let input = &event["action"];
        let result = &event["result"];
        let directory = result["directory"] == true;
        if !crate::project_files::editor(input)
            || directory != (input["action"] == "mkdir")
            || (!directory && input["create"] != true)
            || result["create"] != true
            || result["draft"] != true
            || result["rejected"] == true
            || input["path"] != result["path"]
        {
            return Err("No new file to review.".into());
        }
        let scope = self.scoped(c)?;
        let conn = self
            .connections
            .iter()
            .find(|f| {
                f.id == input["connection"]
                    && f.writable
                    && !scope.grants.managed.contains(&f.id)
                    && scope.connections.contains(&f.id)
                    && crate::project_files::authorized(input, &scope)
            })
            .ok_or("Folder no longer authorized.")?;
        let path = input["path"].as_str().ok_or("Missing path.")?;
        if directory {
            folder_request(input)?;
            conn.create_folder(
                path,
                Some(
                    result["targetVersion"]
                        .as_str()
                        .ok_or("Missing folder version.")?,
                ),
            )?;
            return Ok((conn.id.clone(), path.to_owned(), true));
        }
        let bytes = input["content"]
            .as_str()
            .filter(|s| !s.is_empty() && s.len() <= 524288 && !s.contains('\0'))
            .ok_or("Missing content.")?;
        let target = conn.new_file(path)?;
        if result["targetVersion"] != engine::target_version(&target) {
            return Err("The connection has changed.".into());
        }
        create_private(&target, bytes.as_bytes())?;
        Ok((conn.id.clone(), path.to_string(), false))
    }
}
#[::core::prelude::v1::test]
fn draft_creation_is_explicit_scoped_and_never_overwrites() {
    let mut s = Store::default();
    let base = std::env::temp_dir().join(id());
    std::fs::create_dir_all(base.join("src")).unwrap();
    let folder = base.to_str().unwrap().to_string();
    s.connections.push(Connection {
        id: "test".into(),
        folder: folder.clone(),
        writable: true,
        ..Default::default()
    });
    let agent = Agent {
        name: "Draft".into(),
        instructions: "Create a draft.".into(),
        tools: vec!["code".into()],
        connections: vec!["test".into()],
        ..Default::default()
    };
    s.new_chat(String::new(), agent.id.clone());
    s.agents.push(agent.into());
    let scope = s.scoped(&s.chats[0]).unwrap();
    for path in [
        "../x",
        "/outside",
        "src/../../x",
        ".git/config",
        "bad/",
        "src",
        "src/missing/a",
    ] {
        assert!(engine::new_target(&folder, path).is_err());
    }
    let v = json!({"tool":"code","connection":"test","create":true,"path":"src/draft.txt","content":"Review this"});
    let receipt = engine::tool(&scope, &s.connections, &v, "local").unwrap().0;
    let path = base.join("src/draft.txt");
    assert!(!path.exists());
    s.chats[0].events.push(json!({"action":v,"result":receipt}));
    s.connections[0].writable = false;
    assert!(s.create_draft(&s.current, 0).is_err());
    s.connections[0].writable = true;
    std::fs::create_dir_all(base.join("other/src")).unwrap();
    s.connections[0].folder = base.join("other").to_string_lossy().into_owned();
    assert!(s.create_draft(&s.current, 0).is_err());
    assert!(!base.join("other/src/draft.txt").exists());
    s.connections[0].folder = folder;
    std::fs::write(&path, "existing").unwrap();
    assert!(s.create_draft(&s.current, 0).is_err());
    assert!(create_private(&path, b"overwrite").is_err());
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "existing");
    std::fs::remove_file(&path).unwrap();
    s.create_draft(&s.current, 0).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "Review this");
    assert!(s.create_draft(&s.current, 0).is_err());
    std::fs::remove_dir_all(base).unwrap();
}

// Snapshot only the changed lines after the user actually approves a draft.
// Keep the receipt separate from model events and from subsequent prompts.
#[derive(serde::Serialize, serde::Deserialize, Clone)]
pub struct Saved {
    pub event: usize,
    pub time: i64,
    pub added: usize,
    pub removed: usize,
    pub created: bool,
    pub lines: Vec<(bool, usize, String)>,
    // Changed row index, then the two file positions before this hunk.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) starts: Vec<(usize, usize, usize)>,
    pub truncated: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) patch: Option<RecordedPatch>,
}
// Only populated from an explicit Koala fileChange. The index says
// how many changed lines precede this context line. Never read a live file.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(super) struct RecordedPatch {
    pub start: Option<(usize, usize)>,
    pub context: Vec<(usize, usize, usize, String)>,
}
impl Saved {
    fn display_lines(&self) -> Vec<Line<'_>> {
        let mut rows = Vec::new();
        let mut context = self.patch.iter().flat_map(|p| p.context.iter()).peekable();
        for i in 0..=self.lines.len() {
            while let Some((_, before, after, text)) = context.next_if(|(index, ..)| *index == i) {
                rows.push(Line {
                    before: Some(*before),
                    after: Some(*after),
                    text,
                });
            }
            if let Some((add, n, text)) = self.lines.get(i) {
                rows.push(Line {
                    before: (!*add).then_some(*n),
                    after: add.then_some(*n),
                    text,
                });
            }
        }
        rows
    }
    pub fn capture(event: usize, old: &str, new: &str, created: bool) -> Self {
        let mut record = Self {
            event,
            time: now(),
            added: 0,
            removed: 0,
            created,
            lines: vec![],
            starts: vec![],
            patch: None,
            truncated: false,
        };
        let mut budget = 24000;
        let (mut before, mut after) = (1, 1);
        let mut start = true;
        for row in compare(old, new) {
            if !row.changed() {
                before += 1;
                after += 1;
                start = true;
                continue;
            }
            let add = row.before.is_none();
            if add {
                record.added += 1
            } else {
                record.removed += 1
            }
            if record.truncated || row.text.len() > budget || record.lines.len() >= 160 {
                record.truncated = true;
                continue;
            }
            if start {
                record.starts.push((record.lines.len(), before, after));
                start = false;
            }
            if add {
                after += 1
            } else {
                before += 1
            }
            budget -= row.text.len();
            record.lines.push((
                add,
                row.after.or(row.before).unwrap_or_default(),
                row.text.to_owned(),
            ));
        }
        record
    }
}

#[derive(Clone, Copy, Debug, Hash, PartialEq, Eq)]
pub enum FileRef {
    Event(usize),
    Archive(usize),
}
impl std::fmt::Display for FileRef {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Event(n) => write!(f, "{n}"),
            Self::Archive(n) => write!(f, "archive/{n}"),
        }
    }
}
impl std::str::FromStr for FileRef {
    type Err = std::num::ParseIntError;
    fn from_str(value: &str) -> std::result::Result<Self, Self::Err> {
        if let Some(n) = value.strip_prefix("archive/") {
            n.parse().map(Self::Archive)
        } else {
            value.parse().map(Self::Event)
        }
    }
}

#[derive(Default)]
pub struct Preview {
    pub scroll: ScrollHandle,
    pub open: Option<(String, FileRef)>,
    pub bounds: std::rc::Rc<std::cell::RefCell<HashMap<FileRef, Bounds<Pixels>>>>,
    generation: u64,
}

impl Desktop {
    pub fn visible_edits<'a>(&self, c: &'a Chat, index: usize) -> Vec<&'a Saved> {
        let Some(target) = c.events.get(index).map(|e| &e["action"]) else {
            return vec![];
        };
        if !target["path"].is_string() {
            return vec![];
        }
        let range = if let Some(job) = self.jobs.get(&c.id) {
            job.first_event..c.events.len()
        } else if let Some(last) = c.messages.last() {
            if let Some([start, end]) = last.event_range {
                start..end
            } else if last.role == "user" {
                let from = c
                    .messages
                    .iter()
                    .rev()
                    .find_map(|m| m.event_range.map(|r| r[1]))
                    .unwrap_or(c.checkpoint.first_event);
                from..c.events.len()
            } else {
                c.checkpoint.first_event..c.events.len()
            }
        } else {
            c.checkpoint.first_event..c.events.len()
        };
        c.edits
            .iter()
            .filter(|m| {
                range.contains(&m.event)
                    && c.events.get(m.event).is_some_and(|e| {
                        ["connection", "workspaceId", "path"]
                            .iter()
                            .all(|k| target[*k] == e["action"][*k])
                    })
            })
            .collect()
    }
    pub fn file_markers<'a>(&self, c: &'a Chat, index: FileRef) -> Vec<&'a Saved> {
        match index {
            FileRef::Event(n) => self.visible_edits(c, n),
            FileRef::Archive(n)
                if !self.jobs.contains_key(&c.id)
                    && c.historical_resources.boundary
                        == Some([c.messages.len(), c.events.len()]) =>
            {
                c.historical_resources
                    .changes
                    .iter()
                    .filter(|x| x.event == n)
                    .collect()
            }
            _ => vec![],
        }
    }
    pub fn open_changes(&mut self, index: FileRef) {
        if self.panel.behind_dialog
            || !self
                .data
                .chat()
                .is_some_and(|c| !self.file_markers(c, index).is_empty())
        {
            self.close_changes(false);
            return;
        }
        self.panel.file_preview.generation = self.panel.file_preview.generation.wrapping_add(1);
        let target = (self.data.current.clone(), index);
        if self.panel.file_preview.open.as_ref() != Some(&target) {
            self.panel.file_preview.scroll = ScrollHandle::new();
        }
        self.panel.file_preview.open = Some(target);
    }
    pub fn patch_key(&self, key: &str) -> bool {
        let Some((owner, index)) = &self.panel.file_preview.open else {
            return false;
        };
        if owner != &self.data.current
            || self.panel.overlay.is_some()
            || self.modal.is_some()
            || !(self.editor.key == "#close-changes"
                || self.editor.key == format!("#file-changes/{index}")
                || self.editor.key == format!("#file-path/{index}"))
            || !self
                .data
                .chat()
                .is_some_and(|c| !self.file_markers(c, *index).is_empty())
        {
            return false;
        }
        let scroll = &self.panel.file_preview.scroll;
        let page = (scroll.bounds().size.height - px(19.2)).max(px(19.2));
        let max = scroll.max_offset().y;
        let old = scroll.offset().y;
        let value = match key {
            "home" => px(0.),
            "end" => -max,
            "pageup" => old + page,
            "pagedown" => old - page,
            "up" => old + px(19.2),
            "down" => old - px(19.2),
            _ => return false,
        };
        scroll.set_offset(point(px(0.), value.clamp(-max, px(0.))));
        true
    }
    pub fn close_changes(&mut self, restore: bool) {
        if let Some((owner, i)) = self.panel.file_preview.open.take()
            && restore
            && owner == self.data.current
        {
            self.editor = Editor::new(&format!("#file-changes/{i}"), 0);
        }
    }
    pub fn hover_changes(&mut self, i: FileRef, enter: bool, cx: &mut Context<Self>) {
        if enter {
            self.open_changes(i);
            cx.notify();
            return;
        }
        if !self
            .panel
            .file_preview
            .open
            .as_ref()
            .is_some_and(|(_, active)| *active == i)
        {
            return;
        }
        let ticket = self.panel.file_preview.generation;
        cx.spawn(async move |weak, cx| {
            cx.background_executor()
                .timer(std::time::Duration::from_millis(180))
                .await;
            let _ = weak.update(cx, |app, cx| {
                if app.panel.file_preview.generation == ticket
                    && ![
                        format!("#file-path/{i}"),
                        format!("#file-changes/{i}"),
                        "#close-changes".into(),
                    ]
                    .contains(&app.editor.key)
                {
                    app.close_changes(false);
                    cx.notify()
                }
            });
        })
        .detach()
    }
    fn saved_lines(&self, change: &Saved) -> Div {
        let label = if change.created { "Added" } else { "Modified" };
        let mut block = col().flex_none().child(
            div()
                .px(px(12.))
                .py(px(10.))
                .child(format!("{label} · {}", views::stamp(change.time))),
        );
        let rows = change.display_lines();
        if rows.is_empty() && !change.truncated && !change.created {
            return block.child(
                div()
                    .px(px(12.))
                    .pb(px(10.))
                    .child("Line changes were not recorded for this write."),
            );
        }
        let heading = |start: Option<(usize, usize)>| {
            div()
                .font_family("Menlo")
                .text_color(self.muted())
                .bg(rgb(if self.dark { 0x242424 } else { 0xf6f6f7 }))
                .px(px(12.))
                .py(px(5.))
                .child(start.map_or_else(
                    || "@@ Recorded patch @@".to_owned(),
                    |(old, new)| format!("@@ −{old} +{new} @@"),
                ))
        };
        if rows.is_empty()
            && let Some(recorded) = &change.patch
        {
            block = block.child(heading(recorded.start));
        }
        let mut previous = None;
        for (index, row_data) in rows.iter().enumerate() {
            let line = row_data.text;
            let n = row_data.before.or(row_data.after).unwrap_or_default();
            let hunk = change
                .starts
                .iter()
                .find(|(i, _, _)| *i == index)
                .map(|(_, a, b)| (*a, *b));
            let header = if let Some(recorded) = &change.patch {
                (index == 0).then_some(recorded.start)
            } else if hunk.is_some()
                || change.starts.is_empty()
                    && previous.is_none_or(|prev: usize| prev.abs_diff(n) > 1)
            {
                Some(hunk)
            } else {
                None
            };
            if let Some(start) = header {
                block = block.child(heading(start));
            }
            previous = Some(n);
            let number = |value: Option<usize>| {
                div()
                    .w(px(48.))
                    .flex_none()
                    .pr(px(8.))
                    .text_color(self.muted())
                    .text_right()
                    .child(
                        value
                            .filter(|n| *n > 0)
                            .map_or_else(String::new, |n| n.to_string()),
                    )
            };
            block = block.child(
                row()
                    .items_start()
                    .flex_none()
                    .px(px(8.))
                    .line_height(px(19.2))
                    .font_family("Menlo")
                    .when(row_data.changed(), |d| {
                        d.bg(rgba(if row_data.before.is_none() {
                            0x2da2672b
                        } else {
                            0xdc454526
                        }))
                    })
                    .child(number(row_data.before))
                    .child(number(row_data.after))
                    .child(div().w(px(18.)).flex_none().child(
                        match (row_data.before, row_data.after) {
                            (None, _) => "+",
                            (_, None) => "−",
                            _ => " ",
                        },
                    ))
                    .child(
                        div()
                            .min_w_0()
                            .flex_1()
                            .child(line.trim_end_matches('\n').replace('\r', "␍")),
                    ),
            );
            if !line.ends_with('\n') {
                block = block.child(
                    div()
                        .pl(px(122.))
                        .line_height(px(19.2))
                        .font_family("Menlo")
                        .text_color(self.muted())
                        .italic()
                        .child("\\ No newline at end of file"),
                );
            }
        }
        if change.truncated {
            block = block.child(div().p(px(12.)).child("Preview shortened."))
        }
        block
    }
    pub fn file_changes_popover(
        &self,
        width: f32,
        height: f32,
        cx: &mut Context<Self>,
    ) -> Option<Stateful<Div>> {
        let (owner, index) = self.panel.file_preview.open.as_ref()?;
        let i = *index;
        let c = self.data.chat().filter(|c| c.id == *owner)?;
        let edits = self.file_markers(c, i);
        if edits.is_empty() {
            return None;
        }
        let path = match i {
            FileRef::Event(n) => c.events.get(n)?["action"]["path"].as_str()?,
            FileRef::Archive(n) => &c.historical_resources.paths.get(n)?.2,
        };
        let b = self.panel.file_preview.bounds.borrow().get(&i).copied()?;
        let w = (width - 24.).clamp(1., 720.);
        let mut h = (height - 24.).clamp(1., 480.);
        let x = logical(b.left());
        let y = logical(b.top());
        let bottom = logical(b.bottom());
        let (left, top) = if x >= w + 24. {
            (x - w - 12., y.min(height - h - 12.).max(12.))
        } else if height - bottom >= 160. {
            let top = bottom + 6.;
            h = h.min(height - top - 12.);
            (12., top)
        } else {
            h = h.min((y - 18.).max(100.));
            (12., (y - h - 6.).max(12.))
        };
        let close = self
            .hit(
                "Close file changes",
                panels::op(panels::Operation::CloseChanges),
                cx,
            )
            .size(px(20.))
            .justify_center()
            .flex_none()
            .child(self.mark(Mark::Close, 16.));
        Some(
            col()
                .absolute()
                .left(px(left))
                .top(px(top))
                .w(px(w))
                .max_h(px(h))
                .rounded(px(10.))
                .overflow_hidden()
                .shadow(vec![BoxShadow {
                    color: rgba(0x00000033).into(),
                    offset: point(px(0.), px(12.)),
                    blur_radius: px(20.),
                    inset: false,
                    spread_radius: px(0.),
                }])
                .border_1()
                .border_color(self.line())
                .bg(self.surface())
                .text_color(self.ink())
                .text_size(px(12.))
                .occlude()
                .id("file-changes-preview")
                .role(Role::Dialog)
                .aria_label("File changes")
                .line_height(px(15.))
                .child(
                    row()
                        .items_start()
                        .p(px(12.))
                        .gap(px(12.))
                        .flex_none()
                        .border_b_1()
                        .border_color(self.line())
                        .child(
                            div()
                                .font_family("Menlo")
                                .min_w_0()
                                .flex_1()
                                .child(path.to_owned()),
                        )
                        .child(close),
                )
                .child(
                    col()
                        .min_h_0()
                        .id(SharedString::from(format!("file-changes-list/{i}")))
                        .track_scroll(&self.panel.file_preview.scroll)
                        .overflow_y_scroll()
                        .children(edits.into_iter().map(|edit| self.saved_lines(edit))),
                )
                .on_hover(
                    cx.listener(move |d, inside: &bool, _, cx| d.hover_changes(i, *inside, cx)),
                )
                .on_mouse_down_out(cx.listener(|d, _, _, cx| {
                    d.close_changes(false);
                    cx.notify()
                })),
        )
    }
}
impl Desktop {
    pub fn verify_review(&self, target: &std::path::Path) -> Result<()> {
        let Some((chat, index)) = &self.panel.approving else {
            return Ok(());
        };
        let c = self
            .data
            .chat()
            .filter(|c| &c.id == chat)
            .ok_or("Reopen this draft from the original chat.")?;
        let e = c.events.get(*index).ok_or("Draft unavailable.")?;
        let scope = self.data.scoped(c)?;
        let a = &e["action"];
        if !crate::project_files::authorized(a, &scope)
            || e["result"]["draft"] != true
            || !self.folder.is_empty() && a["path"] != self.file
            || e["result"]["version"] != engine::version(&self.original)
            || e["result"]["targetVersion"] != engine::target_version(target)
            || c.edits.iter().any(|edit| edit.event == *index)
        {
            return Err("Reopen this draft and check its current access.".into());
        }
        if self.folder.is_empty() {
            let root = scope
                .grants
                .reflection
                .as_ref()
                .ok_or("Reflection is disabled.")?;
            if a["connection"] != crate::REFLECTION
                || crate::reflection::file(root, a["path"].as_str().ok_or("Missing source path.")?)?
                    != target
            {
                return Err("Reflection target changed.".into());
            }
        } else if a["connection"] != self.folder
            || !scope.connections.contains(&self.folder)
            || scope.grants.managed.contains(&self.folder)
        {
            return Err("Folder no longer authorized.".into());
        }
        proposal(
            a,
            &self.original,
            a["tool"] == "project_files" || scope.tools.iter().any(|t| t == "read_file"),
        )?;
        Ok(())
    }
    pub fn remember_change(&mut self, new: &str) {
        if let Some((chat, event)) = self.panel.approving.take()
            && let Some(c) = self
                .data
                .chats
                .iter_mut()
                .find(|c| c.id == chat && c.id == self.data.current)
            && let Some(e) = c.events.get(event)
            && ((!self.folder.is_empty()
                && e["action"]["path"] == self.file
                && e["action"]["connection"] == self.folder)
                || self.folder.is_empty()
                    && e["action"]["connection"] == crate::REFLECTION
                    && self
                        .data
                        .reflection
                        .as_ref()
                        .zip(self.panel.single.as_ref())
                        .is_some_and(|(root, target)| {
                            e["action"]["path"]
                                .as_str()
                                .is_some_and(|path| root.join(path) == *target)
                        }))
            && e["result"]["draft"] == true
            && new != self.original
        {
            c.edits
                .push(Saved::capture(event, &self.original, new, false));
        }
    }
    pub fn reveal_target(&self, index: usize) -> Result<std::path::PathBuf> {
        let c = self.data.chat().ok_or("Select a chat.")?;
        let e = c.events.get(index).ok_or("Record unavailable.")?;
        if e["action"].get("path").is_none() && crate::fabrication::generated_path(e).is_some() {
            if c.project != self.data.project || c.archived || c.project == crate::REFLECTION {
                return Err("Select the source chat.".into());
            }
            return self
                .profile
                .as_ref()
                .ok_or("Profile unavailable.")?
                .program_file(&c.id, e);
        }
        let a = &e["action"];
        if !a["workspaceId"].is_null() {
            return Err("Open this file in its release draft.".into());
        }
        let scope = self.data.scoped(c)?;
        let folder = self
            .data
            .connections
            .iter()
            .find(|v| v.id == a["connection"] && scope.connections.contains(&v.id))
            .ok_or("Connection no longer authorized.")?;
        let tool = a["tool"].as_str().ok_or("Missing tool.")?;
        if !scope.tools.iter().any(|t| t == tool) {
            return Err("Tool no longer authorized.".into());
        }
        let path = folder.checked(
            a["path"].as_str().ok_or("Missing path.")?,
            crate::project_files::listing(a),
        )?;
        if e["result"]["targetVersion"]
            .as_str()
            .is_some_and(|v| v != engine::target_version(&path))
        {
            return Err("The connected folder changed.".into());
        }
        Ok(path)
    }
    pub fn reveal_used(&self, index: usize) -> Result<()> {
        let _path = self.reveal_target(index)?;
        #[cfg(all(target_os = "macos", not(any(test, feature = "snapshots"))))]
        if !std::process::Command::new("/usr/bin/open")
            .arg("-R")
            .arg(_path)
            .status()
            .is_ok_and(|r| r.success())
        {
            return Err("Could not show the file in Finder.".into());
        }
        #[cfg(not(target_os = "macos"))]
        return Err("Finder requires macOS.".into());
        #[cfg(target_os = "macos")]
        Ok(())
    }
}
#[::core::prelude::v1::test]
fn history_records_hunks_without_unchanged_source_or_prompt_access() {
    let edit = Saved::capture(0, "unchanged\nsecret-before\n", "unchanged\nafter\n", false);
    assert_eq!((edit.added, edit.removed), (1, 1));
    assert_eq!(edit.lines[0].1, 2);
    assert!(!json!(edit).to_string().contains("unchanged"));
    let mut s = Store::default();
    s.new_chat(String::new(), String::new());
    s.chats[0].edits.push(edit);
    assert!(
        !s.request(&s.chats[0])
            .unwrap()
            .to_string()
            .contains("secret-before")
    );
}

// Build the same draft during website checks and again at review time.
// Keep the original model call in history, without duplicating the local file.
pub fn proposal(a: &serde_json::Value, original: &str, can_read: bool) -> store::Result<String> {
    let create = a["create"] == true;
    let patch = a.get("find").is_some() || a.get("replace").is_some() || a["action"] == "patch";
    if a.get("action").is_some() && a["action"] != "patch" && !(create && a["action"] == "create") {
        return Err("Unknown code action.".into());
    }
    if let Some(v) = a.get("version")
        && (create || *v != engine::version(original))
    {
        return Err("The file changed. Read it again before editing.".into());
    }
    let text = if patch {
        if !can_read || create || a.get("content").is_some() || !a["version"].is_string() {
            return Err("A patch needs Read File, a current version, find and replace. Omit content and create.".into());
        }
        let find = a["find"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or("Supply the exact text to replace.")?;
        let replace = a["replace"].as_str().ok_or("Supply replacement text.")?;
        if original.find(find).is_none() || original.find(find) != original.rfind(find) {
            return Err("Find must match exactly once.".into());
        }
        if replace.len() > 524288 {
            return Err("Replacement exceeds 512 KiB.".into());
        }
        original.replacen(find, replace, 1)
    } else {
        a["content"]
            .as_str()
            .ok_or("Supply the complete file or an exact patch.")?
            .to_owned()
    };
    if text.len() > 524288 || text.contains('\0') {
        return Err("Supply a text file up to 512 KiB.".into());
    }
    if text == original {
        return Err("No changes.".into());
    }
    Ok(text)
}

#[::core::prelude::v1::test]
fn folder_approval_rechecks_grants_identity_and_collision() {
    let root = std::env::temp_dir().join(id());
    std::fs::create_dir_all(root.join("active/src")).unwrap();
    std::fs::create_dir_all(root.join("other/src")).unwrap();
    let folder = root.join("active").canonicalize().unwrap();
    let mut s = Store::default();
    s.connections.push(Connection {
        id: "files".into(),
        folder: folder.display().to_string(),
        writable: true,
        write_paths: vec!["src".into()],
        ..Default::default()
    });
    s.projects.push(Project {
        id: "example".into(),
        connections: vec!["files".into()],
        tools: vec!["code".into()],
        ..Default::default()
    });
    s.new_chat("example".into(), String::new());
    let scope = s.scoped(&s.chats[0]).unwrap();
    let v = json!({"tool":"code","action":"mkdir","path":"src/assets","connection":"files"});
    let run = |a: &serde_json::Value| engine::tool(&scope, &s.connections, a, "fixture");
    for path in [
        "src",
        "src/.git",
        "src/../secret",
        "outside",
        "src/sub/missing",
    ] {
        let mut invalid = v.clone();
        invalid["path"] = json!(path);
        assert!(run(&invalid).is_err());
    }
    let mut invalid = v.clone();
    invalid["content"] = json!("no");
    assert!(run(&invalid).is_err());
    let receipt = run(&v).unwrap().0;
    assert_eq!(receipt["requires_user_review"], true);
    let target = folder.join("src/assets");
    assert!(!target.exists());
    s.chats[0].events.push(json!({"action":v,"result":receipt}));
    s.projects[0].tools.clear();
    assert!(s.create_draft(&s.current, 0).is_err());
    s.projects[0].tools.push("code".into());
    s.connections[0].folder = root.join("other").display().to_string();
    assert!(s.create_draft(&s.current, 0).is_err());
    assert!(!root.join("other/src/assets").exists());
    s.connections[0].folder = folder.display().to_string();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(root.join("other/src"), &target).unwrap();
        assert!(s.create_draft(&s.current, 0).is_err());
        std::fs::remove_file(&target).unwrap();
    }
    assert!(s.create_draft(&s.current, 0).unwrap().2);
    assert!(target.is_dir());
    assert!(s.create_draft(&s.current, 0).is_err());
    std::fs::remove_dir_all(&root).unwrap();
}

#[::core::prelude::v1::test]
fn imported_patches_keep_both_line_numbers_order_and_recorded_totals() {
    let mut patch = json!({"status":"M","oldStart":11,"newStart":19,"lines":[
        {"type":"context","oldLine":11,"newLine":19,"text":"header"},
        {"type":"removed","oldLine":12,"text":"before"},
        {"type":"added","newLine":20,"text":"after"},
        {"type":"added","newLine":21,"text":"extra"},
        {"type":"context","oldLine":13,"newLine":22,"text":"footer","noNewline":true}
    ]});
    let record = crate::archive_resources::import_change(&patch, None).unwrap();
    let restored: Saved = serde_json::from_value(json!(record)).unwrap();
    let lines = restored.display_lines();
    assert_eq!(
        lines
            .iter()
            .map(|v| (v.before, v.after, v.text))
            .collect::<Vec<_>>(),
        [
            (Some(11), Some(19), "header\n"),
            (Some(12), None, "before\n"),
            (None, Some(20), "after\n"),
            (None, Some(21), "extra\n"),
            (Some(13), Some(22), "footer")
        ]
    );
    assert_eq!((record.removed, record.added), (1, 2));
    patch["added"] = json!(500);
    patch["lines"] = json!(vec![json!({"type":"added","text":"line"}); 500]);
    let record = crate::archive_resources::import_change(&patch, None).unwrap();
    assert_eq!(record.display_lines().len(), 200);
    assert!(record.truncated);
    assert_eq!(record.added, 500);
    patch["lines"] = json!([{"type":"context","text":"a".repeat(24001)}]);
    let record = crate::archive_resources::import_change(&patch, None).unwrap();
    assert!(record.truncated && record.display_lines().is_empty());
}

#[::core::prelude::v1::test]
fn hunk_positions_preserve_unequal_offsets_without_copying_context() {
    let saved = Saved::capture(7, "Header\nA\nB\nSame\nC\n", "Header\nZ\nSame\nD\n", false);
    assert_eq!(saved.starts, vec![(0, 2, 2), (3, 5, 4)]);
    assert!(!json!(saved).to_string().contains("Same"));
    let mut old = json!(saved);
    old.as_object_mut().unwrap().remove("starts");
    let loaded: Saved = serde_json::from_value(old).unwrap();
    assert!(loaded.starts.is_empty());
    assert_eq!(loaded.lines, saved.lines);
    let large = Saved::capture(0, "", &"x".repeat(25000), true);
    assert!(large.truncated && large.lines.is_empty());
}
