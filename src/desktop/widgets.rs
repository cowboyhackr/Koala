use super::*;
use std::{cell::RefCell, sync::Arc};
use unicode_segmentation::UnicodeSegmentation;
#[derive(Default)]
pub struct Editor {
    pub key: String,
    pub pos: usize,
    anchor: usize,
    pub(crate) marked: Option<std::ops::Range<usize>>,
    drag: bool,
    layout: RefCell<Option<TextLayout>>,
    undo: Vec<Replacement>,
    redo: Vec<Replacement>,
    pub(super) scroll: ScrollHandle,
    reveal: std::rc::Rc<std::cell::Cell<bool>>,
    reveal_tab: std::rc::Rc<std::cell::Cell<bool>>,
}
struct Replacement {
    start: usize,
    removed: String,
    inserted: String,
    selection: (usize, usize),
}

impl Editor {
    pub(super) fn tab_focused(&self) -> bool {
        self.reveal_tab.get()
    }
    #[cfg(feature = "snapshots")]
    pub(super) fn revealing(&self) -> bool {
        self.reveal.get()
    }
    pub(super) fn reconcile(&mut self, value: &str) {
        self.pos = value.floor_char_boundary(self.pos);
        self.anchor = value.floor_char_boundary(self.anchor);
        self.marked = None;
        self.layout.get_mut().take();
    }
    pub fn new(k: &str, pos: usize) -> Self {
        Self {
            key: k.into(),
            pos,
            anchor: pos,
            reveal: std::rc::Rc::new(std::cell::Cell::new(pos > 0 || k.starts_with('#'))),
            ..Default::default()
        }
    }
    pub(super) fn clear_history(&mut self) {
        self.undo.clear();
        self.redo.clear();
    }
    pub(crate) fn remember(
        &mut self,
        value: &str,
        range: Range<usize>,
        text: &str,
        continuing: bool,
    ) {
        if private_field(&self.key) {
            return;
        }
        let removed = &value[range.clone()];
        if continuing
            && let Some(last) = self.undo.last_mut()
            && last.start == range.start
            && last.inserted == removed
        {
            text.clone_into(&mut last.inserted);
            if last.inserted == last.removed {
                self.undo.pop();
            }
            return;
        }
        if removed == text {
            return;
        }
        if self.undo.len() >= 40 {
            self.undo.remove(0);
        }
        self.undo.push(Replacement {
            start: range.start,
            removed: removed.to_owned(),
            inserted: text.to_owned(),
            selection: (self.anchor, self.pos),
        });
        self.redo.clear();
    }
    fn restore_edit(&mut self, value: &mut String, redo: bool) {
        let (src, dst) = if redo {
            (&mut self.redo, &mut self.undo)
        } else {
            (&mut self.undo, &mut self.redo)
        };
        let Some(change) = src.pop() else { return };
        let (from, to) = if redo {
            (&change.removed, &change.inserted)
        } else {
            (&change.inserted, &change.removed)
        };
        let range = change.start..change.start + from.len();
        if value.get(range.clone()) != Some(from.as_str()) {
            self.clear_history();
            return;
        }
        value.replace_range(range, to);
        let end = change.start + to.len();
        (self.anchor, self.pos) = if redo { (end, end) } else { change.selection };
        self.marked = None;
        dst.push(change);
        self.reconcile(value);
    }
    pub(crate) fn after_insert(&mut self, pos: usize, len: usize) {
        self.at(pos, false);
        self.reveal.set(true);
        if pos == len {
            self.scroll.scroll_to_bottom();
        }
    }
    pub(crate) fn range(&self) -> std::ops::Range<usize> {
        self.anchor.min(self.pos)..self.anchor.max(self.pos)
    }
    fn at(&mut self, loc: usize, shift: bool) {
        self.pos = loc;
        if !shift {
            self.anchor = loc;
        }
    }
}
pub fn row() -> Div {
    div().flex().flex_row().items_center().min_w_0()
}
pub fn col() -> Div {
    div().flex().flex_col().min_w_0().min_h_0()
}
// Reserve the dialog inset inside scroll content. The action bar only
// moves up when the final rows come into view, without resizing the viewport.
pub(super) fn footer_lift(scroll: &ScrollHandle, inset: Pixels) -> Pixels {
    let remaining = (scroll.max_offset().y + scroll.offset().y).max(px(0.));
    (inset - remaining).max(px(0.))
}

pub fn space() -> Div {
    div().flex_1()
}
pub fn bold(s: impl Into<SharedString>) -> Div {
    div().font_weight(FontWeight::SEMIBOLD).child(s.into())
}
pub fn icon(name: &'static str, n: f32) -> Div {
    glyph(name, n, None)
}
// Share one texture per theme across the sidebar, branding settings and chat.
pub(super) fn koala_mark(dark: bool, size: f32) -> Div {
    thread_local! {static MARKS: RefCell<HashMap<bool,Arc<RenderImage>>>=Default::default();}
    let image = MARKS.with(|marks| {
        marks
            .borrow_mut()
            .entry(dark)
            .or_insert_with(|| {
                let raw = image::load_from_memory(include_bytes!("../../platform/koala.png"))
                    .expect("bundled koala mark")
                    .into_rgba8();
                // Center the visible koala in a square without stretching the artwork.
                let art = image::imageops::crop_imm(&raw, 124, 188, 884, 884);
                let mut pixels =
                    image::imageops::resize(&*art, 320, 320, image::imageops::FilterType::Lanczos3);
                for pixel in pixels.pixels_mut() {
                    if dark {
                        // Map the two navy tones to gold and bronze. A flat tint
                        // would erase the face and spine, which are both opaque.
                        let detail = (f32::from(pixel[1]).clamp(27., 55.) - 27.) / 28.;
                        for (c, (base, accent)) in
                            pixel.0[..3]
                                .iter_mut()
                                .zip([(238., 86.), (192., 57.), (105., 31.)])
                        {
                            *c = (base + (accent - base) * detail).round() as u8;
                        }
                    }
                    pixel.0.swap(0, 2); // GPUI expects BGRA.
                }
                Arc::new(RenderImage::new(vec![image::Frame::new(pixels)]))
            })
            .clone()
    });
    div()
        .size(px(size))
        .flex_none()
        .child(gpui::img(image).size_full())
}
pub(super) fn glyph(name: &'static str, n: f32, tint: Option<[u8; 3]>) -> Div {
    type IconCache = HashMap<(&'static str, Option<[u8; 3]>), Arc<RenderImage>>;
    thread_local! {static CACHE:RefCell<IconCache>=Default::default();}
    let img = CACHE.with(|cache| {
        cache
            .borrow_mut()
            .entry((name, tint))
            .or_insert_with(|| {
                let mut data = crate::layout::pixels(name).to_vec();
                for p in data.as_chunks_mut::<4>().0 {
                    if let Some(tint) = tint {
                        p[..3].copy_from_slice(&tint)
                    } else {
                        p.swap(0, 2);
                    }
                }
                let bitmap = image::RgbaImage::from_raw(96, 96, data).unwrap();
                Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)]))
            })
            .clone()
    });
    div()
        .size(px(n))
        .flex_none()
        .child(gpui::img(img).size_full())
}
pub(super) enum Mark {
    Width(bool),
    Maximize(bool),
    Full(bool),
    Close,
    Refresh,
    Back,
    HeaderBack,
    Folded,
    Plus,
    Details,
    Search,
    Filter,
    Compose,
    Laptop,
    Undo,
    Forward,
    Down,
    Edit,
    Document,
    Copy,
    Check,
    Trash,
}
impl Desktop {
    pub(super) fn mark(&self, shape: Mark, n: f32) -> Div {
        self.tinted_mark(shape, n, self.ink())
    }
    pub(super) fn tinted_mark(&self, shape: Mark, n: f32, ink: Rgba) -> Div {
        div().size(px(n)).flex_none().child(
            canvas(
                |_, _, _| (),
                move |bounds, _, window, _| {
                    let unit = n / 24.;
                    let pt = |x: f32, y: f32| {
                        point(
                            bounds.origin.x + px(x * unit),
                            bounds.origin.y + px(y * unit),
                        )
                    };
                    let mut path = PathBuilder::stroke(px(unit * 1.7));
                    let lines: &[&[(u8, u8)]] = match shape {
                        Mark::Folded => &[&[(10, 8), (14, 12), (10, 16)]],
                        Mark::Details => &[
                            &[(3, 6), (21, 6)],
                            &[(3, 12), (21, 12)],
                            &[(3, 18), (16, 18)],
                        ],
                        Mark::Laptop => &[
                            &[(4, 16), (4, 5), (20, 5), (20, 16), (4, 16)],
                            &[(4, 16), (2, 19), (22, 19), (20, 16)],
                        ],
                        Mark::Search => {
                            let radius = point(px(7. * unit), px(7. * unit));
                            path.move_to(pt(3., 10.));
                            path.arc_to(radius, px(0.), false, true, pt(17., 10.));
                            path.arc_to(radius, px(0.), false, true, pt(3., 10.));
                            &[&[(15, 15), (21, 21)]]
                        }
                        Mark::Filter => &[
                            &[(2, 5), (22, 5)],
                            &[(6, 12), (18, 12)],
                            &[(9, 19), (15, 19)],
                        ],
                        Mark::Compose => &[
                            &[
                                (12, 4),
                                (4, 4),
                                (3, 5),
                                (3, 20),
                                (4, 21),
                                (19, 21),
                                (20, 20),
                                (20, 12),
                            ],
                            &[(9, 15), (10, 11), (19, 2), (22, 5), (13, 14), (9, 15)],
                        ],
                        Mark::Undo => &[
                            &[(9, 5), (3, 11), (9, 17)],
                            &[(3, 11), (15, 11), (19, 13), (21, 17), (21, 20)],
                        ],
                        Mark::Plus => &[&[(5, 12), (19, 12)], &[(12, 5), (12, 19)]],
                        Mark::Trash => &[
                            &[(3, 6), (21, 6)],
                            &[(9, 6), (9, 3), (15, 3), (15, 6)],
                            &[(5, 6), (6, 21), (18, 21), (19, 6)],
                            &[(10, 9), (10, 18)],
                            &[(14, 9), (14, 18)],
                        ],
                        Mark::Check => &[&[(4, 12), (10, 18), (21, 6)]],
                        Mark::Copy => &[
                            &[(8, 8), (20, 8), (20, 20), (8, 20), (8, 8)],
                            &[(16, 8), (16, 4), (4, 4), (4, 16), (8, 16)],
                        ],
                        Mark::Document => &[
                            &[(5, 3), (14, 3), (19, 8), (19, 21), (5, 21), (5, 3)],
                            &[(14, 3), (14, 8), (19, 8)],
                            &[(8, 12), (16, 12)],
                            &[(8, 16), (14, 16)],
                        ],
                        Mark::Edit => &[
                            &[(16, 3), (21, 8), (9, 20), (4, 20), (4, 15), (16, 3)],
                            &[(14, 5), (19, 10)],
                        ],
                        Mark::Width(false) => &[
                            &[(9, 3), (3, 3), (3, 9)],
                            &[(3, 3), (10, 10)],
                            &[(15, 21), (21, 21), (21, 15)],
                            &[(21, 21), (14, 14)],
                        ],
                        Mark::Width(true) => &[
                            &[(3, 10), (10, 10), (10, 3)],
                            &[(10, 10), (3, 3)],
                            &[(21, 14), (14, 14), (14, 21)],
                            &[(14, 14), (21, 21)],
                        ],
                        Mark::Full(false) => &[
                            &[(9, 3), (3, 3), (3, 9)],
                            &[(15, 3), (21, 3), (21, 9)],
                            &[(3, 15), (3, 21), (9, 21)],
                            &[(21, 15), (21, 21), (15, 21)],
                        ],
                        Mark::Full(true) => &[
                            &[(3, 9), (9, 9), (9, 3)],
                            &[(15, 3), (15, 9), (21, 9)],
                            &[(9, 21), (9, 15), (3, 15)],
                            &[(21, 15), (15, 15), (15, 21)],
                        ],
                        Mark::Maximize(true) => &[
                            &[(8, 8), (8, 4), (20, 4), (20, 16), (16, 16)],
                            &[(4, 8), (16, 8), (16, 20), (4, 20), (4, 8)],
                        ],
                        Mark::Maximize(false) => {
                            path.move_to(pt(6., 4.));
                            path.line_to(pt(18., 4.));
                            path.curve_to(pt(20., 6.), pt(20., 4.));
                            path.line_to(pt(20., 18.));
                            path.curve_to(pt(18., 20.), pt(20., 20.));
                            path.line_to(pt(6., 20.));
                            path.curve_to(pt(4., 18.), pt(4., 20.));
                            path.line_to(pt(4., 6.));
                            path.curve_to(pt(6., 4.), pt(4., 4.));
                            path.close();
                            &[]
                        }
                        Mark::HeaderBack => &[&[(14, 8), (10, 12), (14, 16)]],
                        Mark::Back => &[&[(14, 6), (8, 12), (14, 18)]],
                        Mark::Forward => &[&[(10, 6), (16, 12), (10, 18)]],
                        Mark::Down => &[&[(5, 9), (12, 16), (19, 9)]],
                        Mark::Close => &[&[(6, 6), (18, 18)], &[(6, 18), (18, 6)]],
                        Mark::Refresh => {
                            let radius = point(px(8. * unit), px(8. * unit));
                            path.move_to(pt(6.1, 6.1));
                            path.arc_to(radius, px(0.), false, true, pt(20., 12.));
                            path.move_to(pt(4., 12.));
                            path.arc_to(radius, px(0.), false, false, pt(17.9, 17.9));
                            &[&[(20, 7), (20, 12), (15, 12)], &[(4, 17), (4, 12), (9, 12)]]
                        }
                    };
                    for line in lines {
                        for (i, &(x, y)) in line.iter().enumerate() {
                            let p = pt(x.into(), y.into());
                            if i == 0 {
                                path.move_to(p);
                            } else {
                                path.line_to(p);
                            }
                        }
                    }
                    if let Ok(path) = path.build() {
                        window.paint_path(path, ink);
                    }
                },
            )
            .size_full(),
        )
    }
    pub fn symbol(&self, name: &'static str, size: f32) -> Div {
        glyph(
            name,
            size,
            self.dark
                .then_some([if name.ends_with("-muted") { 0xb4 } else { 0xff }; 3]),
        )
    }
    pub fn accent(&self) -> Rgba {
        if self.dark { rgb(0xf2f2f2) } else { self.ink() }
    }
    pub fn control(&self) -> Rgba {
        if self.dark { rgb(0x282828) } else { self.bg() }
    }
    pub fn focus_color(&self) -> Rgba {
        rgb(if self.dark { 0x339cff } else { 0x0875cc })
    }
    pub fn control_line(&self) -> Rgba {
        rgb(if self.dark { 0x525252 } else { 0xcacccf })
    }
    pub fn surface(&self) -> Rgba {
        if self.dark { rgb(0x1e1e1e) } else { self.bg() }
    }
    pub fn dialog_shadow(&self) -> Vec<BoxShadow> {
        // GPUI expects the Gaussian standard deviation, half the CSS blur radius.
        vec![
            BoxShadow {
                inset: false,
                color: rgba(if self.dark { 0x00000070 } else { 0x00000026 }).into(),
                offset: point(px(0.), px(18.)),
                blur_radius: px(35.),
                spread_radius: px(0.),
            },
            BoxShadow {
                inset: true,
                color: self.line().into(),
                offset: point(px(0.), px(0.)),
                blur_radius: px(0.),
                spread_radius: px(1.),
            },
        ]
    }
    pub fn overlay_color(&self) -> Rgba {
        // Match the composited dialog backdrop (sRGB 163 over white).
        rgba(if self.dark { 0x00000099 } else { 0x0000005c })
    }
    pub fn ink(&self) -> Rgba {
        rgb(if self.dark { 0xffffff } else { 0x1a1c1f })
    }
    pub fn bg(&self) -> Rgba {
        rgb(if self.dark { 0x181818 } else { 0xffffff })
    }
    pub fn side(&self) -> Rgba {
        rgb(if self.dark { 0x202020 } else { 0xf7f7f8 })
    }
    pub fn line(&self) -> Rgba {
        rgb(if self.dark { 0x363636 } else { 0xe2e3e5 })
    }
    pub fn muted(&self) -> Rgba {
        rgb(if self.dark { 0xb4b4b4 } else { 0x5d6167 })
    }
    pub fn hover(&self) -> Rgba {
        rgb(if self.dark { 0x303030 } else { 0xededef })
    }
    pub fn link(&self) -> Rgba {
        rgb(if self.dark { 0x77bfff } else { 0x0964ae })
    }
    pub fn label(&self, s: impl Into<SharedString>) -> Div {
        div()
            .text_size(px(13.))
            .text_color(self.muted())
            .child(s.into())
    }
    fn form_viewport(&self) -> Option<ScrollHandle> {
        if !self.editor.reveal_tab.get() || self.panel.behind_dialog || self.panel.in_nav_list.get()
        {
            return None;
        }
        let scroll = if let Some(pane) = self.panel.code_pane.get() {
            match pane {
                panels::CodePane::Source => &self.panel.source_scroll,
                panels::CodePane::Directory => &self.panel.directory_scroll,
                panels::CodePane::Terminal => &self.panel.terminal_scroll,
            }
        } else if self.panel.overlay.is_some() {
            &self.panel.overlay_scroll
        } else if self.modal == Some(Modal::Project) && self.panel.section == "Manage connections" {
            &self.panel.grant_scroll[0]
        } else if self.modal.is_some() {
            &self.panel.dialog_scroll
        } else if matches!(self.view, View::Contexts | View::Evals) {
            &self.panel.sheet_scroll
        } else if matches!(
            self.view,
            View::Model
                | View::Settings
                | View::Brand
                | View::Connections
                | View::Network
                | View::Tools
                | View::History
        ) {
            &self.panel.page_scroll
        } else {
            return None;
        };
        Some(scroll.clone())
    }
    pub(super) fn size_button(
        &self,
        label: &str,
        maximize: bool,
        wide: bool,
        max: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let wide = wide && !max;
        let (verb, active, cmd, icon) = if maximize {
            (
                if max { "Restore" } else { "Maximize" },
                max,
                Operation::Expand,
                Mark::Maximize(max),
            )
        } else {
            (
                if wide { "Collapse" } else { "Expand" },
                wide,
                Operation::Widen,
                Mark::Width(wide),
            )
        };
        self.hit(format!("{verb} {label}"), Extra(cmd), cx)
            .when(!self.panel.behind_dialog, |d| {
                d.aria_toggled(if active {
                    Toggled::True
                } else {
                    Toggled::False
                })
            })
            .size(px(40.))
            .justify_center()
            .child(self.mark(icon, 20.))
    }
    pub fn hit(&self, label: impl Into<String>, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hit_with_token(label.into(), cmd, None, cx)
    }
    pub fn tab_button(
        &self,
        label: &str,
        cmd: Cmd,
        token: String,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.hit_with_token(label.to_owned(), cmd, Some(token), cx)
    }
    fn hit_with_token(
        &self,
        label: String,
        cmd: Cmd,
        token: Option<String>,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let hover = self.hover();
        let id = SharedString::from(match &cmd {
            Copy(_) => format!("copy/{label}"),
            _ => format!("{label}/{cmd:?}"),
        });
        if self.locked_during_reply(&cmd) {
            return row().id(id).opacity(0.5).rounded(px(8.)).when(
                !self.panel.behind_dialog,
                |d| {
                    d.role(Role::Button)
                        .aria_label(label)
                        .aria_description("Unavailable while generating a reply")
                },
            );
        }
        // Reuse the render order of text fields and controls within the active dialog.
        let mut order = self.fields.borrow_mut();
        let token = token.unwrap_or_else(|| match &cmd {
            Close
                if !self.panel.behind_dialog
                    && (self.modal == Some(Modal::Delete) || self.removing_tool()) =>
            {
                "#cancel-removal".into()
            }
            Extra(Operation::Expand) => "#editor-maximize".into(),
            Extra(Operation::Widen) => "#editor-width".into(),
            Extra(Operation::UndoTool(id)) => format!("#undo-tool/{id}"),
            ToolInfo(id) => format!("#edit-tool/{id}"),
            Extra(Operation::Show(panels::Layer::ToolType, _)) => "#new-tool".into(),
            Extra(Operation::Show(panels::Layer::Group, id)) if id.is_empty() => {
                "#new-group".into()
            }
            Extra(Operation::Show(panels::Layer::Group, id)) => format!("#edit-group/{id}"),
            Extra(Operation::Show(panels::Layer::Script | panels::Layer::Python, id))
                if !id.is_empty() =>
            {
                format!("#edit-tool/{id}")
            }
            Open(Modal::Demo, _) => "#demo-open".into(),
            Play => "#demo-play".into(),
            Close if self.modal == Some(Modal::Demo) => "#demo-close".into(),
            Extra(Operation::ShowFailure(id, response)) => format!("#failure/{id}/{response}"),
            Extra(Operation::ShowSavedFailure(id, turn, index)) => {
                format!("#saved-failure/{id}/{turn}/{index}")
            }
            Extra(Operation::UsedTool(id)) => format!("#used-tool/{id}"),
            Extra(Operation::RevealUsed(i)) => format!("#file-path/{i}"),
            Extra(Operation::FileChanges(i)) => format!("#file-changes/{i}"),
            Extra(Operation::CloseChanges) => "#close-changes".into(),
            Go(View::Activity) => "#activity".into(),
            Close if self.view == View::Activity && !self.panel.behind_dialog => {
                "#activity/close".into()
            }
            Extra(Operation::MarkRead(id)) => format!("#activity/read/{id}"),
            Extra(Operation::MarkAll) => "#activity/all".into(),
            Extra(Operation::MoreActivity) => "#activity/more".into(),
            SkipContent => "#skip".into(),
            ToggleWorkspace => "#workspace-toggle".into(),
            HideWorkspace => "#workspace-close".into(),
            Extra(Operation::Full) => "#workspace-size".into(),
            Choose(key, v) if key == "ext_archived" => format!("#history/{v}"),
            Choose(key, _) if key == "engine_count" => "#add-engine".into(),
            Toggle(key) if key == "filemenu" => "#selected-file-actions".into(),
            ChatFile(_, path, true) => format!("#chat-file-actions/{path}"),
            Extra(Operation::Dropdown(k))
                if k.starts_with("project/") || k.starts_with("agent/") =>
            {
                format!("#row-menu/{k}")
            }
            Extra(Operation::Dropdown(k)) => format!("#combo/{k}"),
            Open(Modal::Chat, id) => format!("#chat-options/{id}"),
            RenameChat(id) => format!("#chat-title/{id}"),
            Extra(Operation::Dictate(field)) if field == "prompt" => "#composer/dictate".into(),
            Select(id) => format!("#chat/{id}"),
            Fold(id) => format!("#project/{id}"),
            _ => format!("#{}:{}", order.len(), id),
        });
        let active = self.editor.key == token;
        if active {
            self.panel.focused_code.set(self.panel.code_pane.get());
            self.keyboard_action.replace(Some(cmd.clone()));
        }
        order.push(token);
        drop(order);
        let announce =
            active && !matches!(&cmd, Extra(Operation::Dropdown(k)) if self.panel.dropdown==*k);
        let reveal_row = (active && !self.panel.behind_dialog && self.editor.reveal.get())
            .then(|| {
                if self.panel.overlay == Some(panels::Layer::Inbox)
                    && self.editor.key.starts_with("#inbox-message/")
                {
                    Some(self.panel.inbox_scroll.clone())
                } else if self.panel.in_nav_list.get() {
                    Some(self.panel.nav_scroll.clone())
                } else if self.showing_agents()
                    && (self.editor.key.starts_with("#run-history/")
                        || self.editor.key.starts_with("#agent-list/"))
                {
                    Some(self.panel.page_scroll.clone())
                } else if self.view == View::Activity && !matches!(cmd, Close) {
                    Some(self.panel.sheet_scroll.clone())
                } else {
                    None
                }
            })
            .flatten();
        let reveal_control = if active
            && (self.panel.code_pane.get().is_some()
                || matches!(cmd, Toggle(_) | Extra(Operation::Dropdown(_)))
                || matches!(self.modal, Some(Modal::Tool | Modal::Project))
                || self.view == View::Tools && self.modal.is_none() && self.panel.overlay.is_none())
        {
            self.form_viewport()
        } else {
            None
        };
        row()
            .when_some(reveal_control, |d, scroll| {
                let once = self.editor.reveal_tab.clone();
                let catalog = self.view == View::Tools
                    && self.modal.is_none()
                    && self.panel.overlay.is_none();
                let parent = (self.panel.code_pane.get() == Some(panels::CodePane::Directory))
                    .then(|| self.panel.source_scroll.clone());
                d.on_children_prepainted(move |children, w, _| {
                    if let Some(content) = children.first()
                        && once.replace(false)
                    {
                        let mut target = *content;
                        let before = scroll.offset().y;
                        // The bounds are for the centered text or icon. Keep the entire
                        // 44 px catalog button visible without scrolling past its edge.
                        let margin = if catalog {
                            ((px(44.) - target.size.height) * 0.5).max(px(0.))
                        } else {
                            px(30.)
                        };
                        reveal_control_bounds(&scroll, target, margin, w);
                        if let Some(outer) = &parent {
                            target.origin.y += scroll.offset().y - before;
                            reveal_control_bounds(outer, target, px(30.), w);
                        }
                    }
                })
            })
            .when_some(reveal_row, |d, scroll| {
                let reveal = self.editor.reveal.clone();
                d.on_children_prepainted(move |bounds, w, _| {
                    if !reveal.replace(false) {
                        return;
                    }
                    let Some(content) = bounds.first() else {
                        return;
                    };
                    let viewport = scroll.bounds();
                    let delta = if content.bottom() + px(14.) > viewport.bottom() {
                        viewport.bottom() - content.bottom() - px(14.)
                    } else if content.top() - px(14.) < viewport.top() {
                        viewport.top() - content.top() + px(14.)
                    } else {
                        return;
                    };
                    let pos = scroll.offset();
                    scroll.set_offset(point(
                        pos.x,
                        (pos.y + delta).clamp(-scroll.max_offset().y, px(0.)),
                    ));
                    w.request_animation_frame();
                })
            })
            .when(
                active
                    && !matches!(cmd, SkipContent)
                    && (self.panel.keyboard_focus
                        || self.panel.screen_reader
                        || self.editor.tab_focused()),
                |d| {
                    d.shadow(vec![BoxShadow {
                        inset: false,
                        color: if self.editor.key.starts_with("#composer/") {
                            self.muted()
                        } else {
                            self.focus_color()
                        }
                        .into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    }])
                },
            )
            .id(id)
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::Button)
                    .when(announce && !self.panel.focus_announced.replace(true), |d| {
                        d.aria_active_descendant()
                    })
            })
            .aria_label(label)
            .cursor_pointer()
            .rounded(px(8.))
            .hover(move |s| s.bg(hover))
            .on_click(cx.listener(move |app, _, _, cx| {
                cx.stop_propagation();
                app.dispatch(cmd.clone(), cx)
            }))
    }
    pub fn button(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hit(label, cmd, cx)
            .px(px(14.))
            .h(px(40.))
            .justify_center()
            .flex_none()
            .text_size(px(14.))
            .font_weight(FontWeight::MEDIUM)
            .border_1()
            .border_color(self.control_line())
            .bg(self.control())
            .child(label.to_owned())
    }
    pub fn primary(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.button(label, cmd, cx)
            .border_color(self.accent())
            .bg(self.accent())
            .text_color(self.bg())
            .hover(|s| s.bg(rgb(if self.dark { 0xdedede } else { 0x333539 })))
    }
    pub fn link_button(&self, label: &str, cmd: Cmd, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hit(label, cmd, cx)
            .min_h(px(30.))
            .px(px(5.))
            .text_size(px(13.))
            .text_color(self.link())
            .child(label.to_owned())
    }
    pub fn card(&self) -> Div {
        col()
            .flex_none()
            .rounded(px(12.))
            .p(px(22.))
            .gap(px(14.))
            .border_1()
            .border_color(self.line())
            .bg(self.surface())
    }
    pub fn check_mark(&self, on: bool) -> Div {
        let accent = rgb(if self.dark { 0xf2f2f2 } else { 0x1a1c1f });
        row()
            .justify_center()
            .size(px(18.))
            .flex_none()
            .rounded(px(2.))
            .border_1()
            .border_color(rgb(0x909090))
            .when(on, |d| {
                d.bg(accent)
                    .border_color(accent)
                    .text_color(rgb(if self.dark { 0x1a1c1f } else { 0xffffff }))
                    .text_size(px(14.))
                    .line_height(px(16.))
                    .font_weight(FontWeight::BOLD)
                    .child("✓")
            })
    }
    pub fn check(&self, key: &str, label: &str, on: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        self.hit(label, Toggle(key.into()), cx)
            .when(!self.panel.behind_dialog, |d| {
                d.role(Role::CheckBox)
                    .aria_toggled(if on { Toggled::True } else { Toggled::False })
            })
            .min_h(px(30.))
            .gap(px(8.))
            .text_size(px(13.))
            .child(self.check_mark(on).when(
                matches!(key, "option0" | "option1" | "option2" | "option3"),
                |mark| mark.size(px(16.)),
            ))
            .child(
                div()
                    .min_w_0()
                    .flex_shrink(1.)
                    .line_height(px(18.))
                    .child(label.to_owned()),
            )
    }
    pub fn field(&self, key: &str, label: &str, h: f32, cx: &mut Context<Self>) -> Div {
        col()
            .gap(px(
                if key.starts_with("access_") || key.starts_with("record_") {
                    6.
                } else if key.starts_with("eval_") {
                    10.
                } else if self.modal == Some(Modal::Tool) && self.panel.overlay.is_none() {
                    8.
                } else {
                    6.
                },
            ))
            .flex_none()
            .child(
                bold(label.to_owned())
                    .text_size(px(13.))
                    .when(
                        matches!(
                            self.modal,
                            Some(Modal::Agent | Modal::Tool | Modal::Connection | Modal::Project)
                        ) || matches!(
                            self.panel.overlay,
                            Some(
                                panels::Layer::Group
                                    | panels::Layer::Script
                                    | panels::Layer::Python
                            )
                        ),
                        |d| d.font_weight(FontWeight(550.)),
                    )
                    .when(key.starts_with("eval_"), |d| {
                        d.line_height(px(16.)).font_weight(FontWeight(550.))
                    }),
            )
            .child(self.input(key, label, "", h, cx))
    }
    pub fn input(
        &self,
        key: &str,
        label: &str,
        hint: &str,
        h: f32,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        self.fields.borrow_mut().push(key.into());
        let resize =
            h > 60. && multiline(key) && !matches!(key, "prompt" | "source") && self.editable(key);
        let h = if resize {
            self.panel.field_heights.get(key).copied().unwrap_or(h)
        } else {
            h
        };
        let focus = self.editor.key == key;
        let raw = self.get(key);
        let masked = matches!(key, "key" | "password" | "client_secret" | "oauth_client")
            && !(self.mail_detail()
                && self.panel.overlay.is_none()
                && (key == "oauth_client"
                    || key == "password" && self.yes("show_password")
                    || key == "client_secret" && self.yes("show_client_secret")));
        let empty = raw.is_empty();
        let to_offset = |n: usize| {
            if masked {
                raw[..n].chars().count() * '•'.len_utf8()
            } else {
                n
            }
        };
        let value = if empty {
            hint.into()
        } else if masked {
            "•".repeat(raw.chars().count())
        } else {
            raw.to_owned()
        };
        let mut text = StyledText::new(format!("{value}\u{200b}"));
        if !empty && matches!(key, "source" | "html" | "ext_python") {
            let filename = match key {
                "html" => "page.html",
                "ext_python" => "tool.py",
                _ => &self.file,
            };
            let selected = if focus { self.editor.range() } else { 0..0 };
            text = text.with_highlights(
                self.panel
                    .colors
                    .borrow_mut()
                    .editor(filename, &value, self.dark, selected, cx),
            );
        } else if focus && !empty && !self.editor.range().is_empty() {
            let r = self.editor.range();
            text = text.with_highlights([(
                to_offset(r.start)..to_offset(r.end),
                HighlightStyle {
                    background_color: Some(
                        rgba(if key == "prompt" {
                            0x88888866
                        } else {
                            0x429dff60
                        })
                        .into(),
                    ),
                    ..Default::default()
                },
            )]);
        }
        let layout = text.layout().clone();
        let active_layout = layout.clone();
        let caret = layout.clone();
        let loc = if focus { to_offset(self.editor.pos) } else { 0 };
        let name = key.to_owned();
        let single = !multiline(key) && h <= 60.;
        let yaml = key == "yaml";
        // Keep the same viewport on pointer focus and blur. The handle stores geometry only.
        let viewport = resize.then(|| {
            let mut fields = self.panel.field_scrolls.borrow_mut();
            if focus {
                fields.insert(key.to_owned(), self.editor.scroll.clone());
                self.editor.scroll.clone()
            } else {
                fields.entry(key.to_owned()).or_default().clone()
            }
        });
        let click_viewport = viewport.clone();
        let mut area = div()
            .relative()
            .min_h(px(21.))
            .when(single || yaml, |d| {
                d.whitespace_nowrap().flex_none().min_w_full().pr(px(3.))
            })
            .when(yaml, |d| {
                let fonts = cx.text_system();
                let advance = fonts
                    .advance(fonts.resolve_font(&font("Menlo")), px(14.), 'M')
                    .map(|size| size.width)
                    .unwrap_or(px(8.5));
                let columns = value
                    .lines()
                    .map(|line| line.chars().count())
                    .max()
                    .unwrap_or(0);
                d.w(advance * (columns + 2) as f32)
            })
            .when(!single && !yaml, |d| d.w_full())
            .child(text);
        if focus {
            let entity = cx.entity();
            let focus = self.focus.clone();
            let editable = self.editable(key) && !private_field(key);
            let prompt = key == "prompt";
            let caret_color = if prompt || key == "chat_project_query" {
                self.ink()
            } else {
                rgb(0x288fff)
            };
            let reveal = self.editor.reveal.clone();
            let handle = self.editor.scroll.clone();
            let form = self.form_viewport();
            let once = self.editor.reveal_tab.clone();
            let field = handle.clone();
            area = area.child(
                canvas(
                    move |_, w, _| {
                        if let Some(scroll) = &form
                            && once.replace(false)
                        {
                            reveal_control_bounds(scroll, field.bounds(), px(30.), w);
                        }
                    },
                    move |bounds, _, w, cx| {
                        if editable {
                            w.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                        }
                        if let Some(p) = caret.position_for_index(loc) {
                            if reveal.replace(false) {
                                let viewport = handle.bounds();
                                let old = handle.offset();
                                let margin = if prompt { 8. } else { 3. };
                                let top = viewport.top() + px(margin);
                                let bottom = viewport.bottom() - caret.line_height() - px(margin);
                                if single || yaml {
                                    let left = viewport.left() + px(14.);
                                    let right = viewport.right() - px(16.);
                                    if right > left {
                                        let next = (old.x + p.x.clamp(left, right) - p.x)
                                            .clamp(-handle.max_offset().x, px(0.));
                                        if next != old.x {
                                            handle.set_offset(point(next, old.y));
                                            w.request_animation_frame();
                                        }
                                    }
                                }
                                if !single && bottom > top {
                                    let next = (old.y + p.y.clamp(top, bottom) - p.y)
                                        .clamp(-handle.max_offset().y, px(0.));
                                    if next != old.y {
                                        handle.set_offset(point(handle.offset().x, next));
                                        w.refresh();
                                    }
                                }
                            }
                            w.paint_quad(fill(Bounds::new(p, size(px(1.5), px(20.))), caret_color));
                        }
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        let accessible = |d: Stateful<Div>| {
            d.when(!self.panel.behind_dialog, |d| {
                let field = key.to_owned();
                let entity = cx.weak_entity();
                let secret = private_field(key);
                let number = self
                    .number_range(key)
                    .filter(|_| self.editable(key) && single && !secret);
                let role = if number.is_some() {
                    Role::SpinButton
                } else if secret {
                    Role::PasswordInput
                } else if !self.editable(key) {
                    Role::Label
                } else if key == "ext_query" && self.panel.overlay == Some(panels::Layer::Flow) {
                    Role::SearchInput
                } else if single {
                    Role::TextInput
                } else {
                    Role::MultilineTextInput
                };
                let tip = match key {
                    "google_query" => Some("Use {query} for the model’s search terms."),
                    "google_snippet" => Some("Use 0 to omit snippets."),
                    _ => None,
                };
                d.role(role)
                    .when_some(tip, |d, text| {
                        d.aria_description(text)
                            .tooltip(move |_, cx| cx.new(|_| screens::InfoTip(text.into())).into())
                    })
                    .when_some(number, |d, limits| {
                        let mut control = d
                            .aria_min_numeric_value(limits.min.into())
                            .aria_max_numeric_value(limits.max.into())
                            .aria_numeric_value_step(limits.step());
                        if let Ok(n) = raw.trim().parse::<f64>()
                            && n.is_finite()
                        {
                            control = control.aria_numeric_value(n);
                        }
                        for (action, up) in [
                            (AccessibleAction::Increment, true),
                            (AccessibleAction::Decrement, false),
                        ] {
                            let target = cx.weak_entity();
                            let name = key.to_owned();
                            control = control.on_a11y_action(action, move |_, window, cx| {
                                let _ = target.update(cx, |app, cx| {
                                    if app.number_range(&name) == Some(limits)
                                        && app.step_number(&name, up)
                                    {
                                        app.focus.focus(window, cx);
                                        cx.notify();
                                    }
                                });
                            });
                        }
                        control
                    })
                    .when(!hint.is_empty() && !secret, |d| {
                        d.aria_placeholder(hint.to_owned())
                    })
                    .when(self.panel.screen_reader && !secret, |d| {
                        d.aria_value(raw.to_owned())
                    })
                    .when(focus && !self.panel.focus_announced.replace(true), |d| {
                        d.aria_active_descendant()
                    })
                    .on_a11y_action(AccessibleAction::Focus, move |_, window, cx| {
                        let _ = entity.update(cx, |app, cx| {
                            if app.focus_accessible_field(&field) {
                                app.focus.focus(window, cx);
                                cx.notify();
                            }
                        });
                    })
            })
        };
        let mut element = div()
            .id(SharedString::from(format!("field-{key}")))
            .aria_label(label.to_owned())
            .when(key != "prompt", |d| d.h(px(h)))
            .when(key == "prompt", |d| {
                d.min_h(px(40.))
                    .max_h(px(180.))
                    .when(focus && self.editor.scroll.max_offset().y > px(0.), |d| {
                        d.pr(px(15.))
                    })
            })
            .w_full()
            .flex_none()
            .text_size(px(if self.panel.mobile {
                16.
            } else if key == "prompt" {
                15.
            } else {
                14.
            }))
            .line_height(px(if key == "prompt" {
                24.
            } else if matches!(
                key,
                "system"
                    | "context"
                    | "memory"
                    | "instructions"
                    | "goal"
                    | "tool_description"
                    | "email_instructions"
            ) {
                if self.panel.mobile { 25.6 } else { 22.4 }
            } else {
                21.
            }))
            .cursor_text()
            .when(single, |d| d.flex().overflow_x_scroll().overflow_y_hidden())
            .when(!single, |d| d.overflow_y_scroll())
            .when(yaml, |d| d.flex().items_start().overflow_x_scroll())
            .text_color(if empty && key == "prompt" {
                rgb(if self.dark { 0xc9c8c5 } else { 0x565656 })
            } else if empty {
                rgb(if self.dark { 0xa7a7a7 } else { 0x6b6e73 })
            } else {
                self.ink()
            })
            .py(px(if key == "prompt" { 8. } else { 9. }))
            .when(
                matches!(
                    key,
                    "queue_search" | "provider_search" | "chat_project_query"
                ),
                |d| d.py(px(5.)).px(px(0.)).text_size(px(14.)),
            )
            .when(
                !matches!(
                    key,
                    "prompt" | "queue_search" | "provider_search" | "chat_project_query"
                ),
                |d| {
                    d.px(px(if matches!(key, "source" | "yaml" | "html") {
                        10.
                    } else {
                        13.
                    }))
                    .when(
                        matches!(
                            key,
                            "system" | "context" | "memory" | "instructions" | "goal"
                        ),
                        |d| d.py(px(12.)),
                    )
                    .rounded(px(8.))
                    .bg(self.control())
                    .border_1()
                    .border_color(if focus {
                        self.focus_color()
                    } else {
                        self.control_line()
                    })
                },
            )
            .when(
                key.starts_with("eval_")
                    || key.starts_with("access_")
                    || key.starts_with("record_")
                    || self.panel.overlay == Some(panels::Layer::Tree)
                        && matches!(
                            key,
                            "ext_root"
                                | "ext_year"
                                | "ext_up"
                                | "ext_down"
                                | "ext_depth"
                                | "ext_empty"
                                | "ext_provider"
                                | "ext_record_title"
                                | "ext_record_url"
                                | "ext_record_text"
                                | "ext_record_page"
                                | "ext_aliases"
                        ),
                |d| {
                    d.text_size(px(13.))
                        .font_weight(FontWeight::MEDIUM)
                        .bg(self.side())
                        .rounded(px(6.))
                        .px(px(9.))
                        .py(px(10.))
                        .when(!focus, |d| d.border_color(self.line()))
                        .when(key.starts_with("eval_"), |d| {
                            d.line_height(px(16.))
                                .font_weight(FontWeight(550.))
                                .py(px(9.))
                        })
                        .when(!single && !key.starts_with("eval_"), |d| {
                            d.font_family("Menlo")
                                .font_weight(FontWeight::NORMAL)
                                .line_height(px(16.))
                        })
                },
            )
            .when(
                matches!(key, "file_name" | "file_text" | "ext_email") && !self.editable(key),
                |d| d.bg(self.side()),
            )
            .when(key == "file_text", |d| d.line_height(px(20.8)).py(px(12.)))
            .when(
                matches!(key, "source" | "yaml" | "html" | "file_text"),
                |d| d.font_family("Menlo").text_size(px(13.)),
            )
            .when(key == "source" && self.view == View::Files, |d| {
                d.text_size(px(12.))
                    .line_height(px(18.6))
                    .p(px(7.))
                    .rounded(px(6.))
                    .bg(self.side())
                    .when(!focus, |d| d.border_color(self.side()))
            })
            .when(yaml, |d| {
                d.text_size(px(14.))
                    .line_height(px(21.7))
                    .pl(px(13.))
                    .pr(px(18.))
                    .py(px(12.))
                    .border_color(self.control_line())
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                    app.stop_speech();
                    app.focus.focus(w, cx);
                    let raw = app.get(&name);
                    let n = layout.index_for_position(e.position).unwrap_or_else(|i| i);
                    let pos = if masked {
                        raw.char_indices()
                            .nth(n / 3)
                            .map(|p| p.0)
                            .unwrap_or(raw.len())
                    } else {
                        n.min(raw.len())
                    };
                    let selection = if e.click_count >= 3 {
                        Some(line_at(raw, pos))
                    } else if e.click_count == 2 {
                        if masked {
                            Some(0..raw.len())
                        } else {
                            Some(word_at(raw, pos))
                        }
                    } else {
                        None
                    };
                    if app.editor.key != name {
                        app.restore_empty_address(&name);
                        app.editor = Editor::new(&name, pos);
                        if let Some(handle) = &click_viewport {
                            app.editor.scroll = handle.clone();
                        }
                    }
                    app.editor.at(pos, e.modifiers.shift);
                    app.editor.drag = true;
                    if let Some(key) = app.suggestion_key() {
                        app.panel.dropdown = key.into();
                    }
                    if let Some(range) = selection {
                        app.editor.anchor = range.start;
                        app.editor.pos = range.end;
                    }
                    cx.notify();
                }),
            )
            .child(area);
        if focus {
            self.editor.layout.replace(Some(active_layout));
            element = element.track_scroll(&self.editor.scroll);
        }
        let Some(viewport) = viewport else {
            return accessible(element);
        };
        let overflow = viewport.max_offset().y > px(0.);
        let measured = viewport.clone();
        element = element
            .track_scroll(&viewport)
            .when(!yaml && overflow, |d| d.pr(px(28.)));
        let field = key.to_owned();
        let tint = self.muted();
        let grip = div()
            .absolute()
            .right(px(2.))
            .bottom(px(2.))
            .size(px(14.))
            .cursor(CursorStyle::ResizeUpDown)
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, _| {
                        for n in [4, 8] {
                            for i in 0..n {
                                window.paint_quad(fill(
                                    Bounds::new(
                                        point(
                                            bounds.right() - px((n - i + 1) as f32),
                                            bounds.bottom() - px((i + 2) as f32),
                                        ),
                                        size(px(1.4), px(1.4)),
                                    ),
                                    tint,
                                ));
                            }
                        }
                    },
                )
                .size_full(),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    if e.click_count > 1 {
                        app.panel.field_heights.remove(&field);
                    } else {
                        app.panel.resizing_field =
                            Some((field.clone(), h - crate::logical(e.position.y)));
                    }
                    cx.stop_propagation();
                    cx.notify();
                }),
            );
        div()
            .on_children_prepainted(move |_, w, _| {
                if overflow != (measured.max_offset().y > px(0.)) {
                    w.request_animation_frame();
                }
            })
            .id(SharedString::from(format!("textarea-{key}")))
            .aria_label(label.to_owned())
            .map(accessible)
            .relative()
            .w_full()
            .flex_none()
            .h(px(h))
            .child(element)
            .when(overflow, |d| {
                d.child(
                    self.scrollbar(&viewport, cx)
                        .bottom(px(14.))
                        .right(px(1.))
                        .bg(self.control()),
                )
            })
            .when(yaml, |d| {
                d.child(
                    self.scroll_track(&viewport, Axis::Horizontal, cx)
                        .bottom(px(1.))
                        .left(px(1.))
                        .bg(self.control()),
                )
            })
            .child(grip)
    }
    pub fn drag(&mut self, e: &MouseMoveEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.modal == Some(Modal::Demo) && self.demo.drag.is_some() {
            self.demo.scrub(e.position.x);
            cx.notify();
            return;
        }
        if let Some((key, delta)) = &self.panel.resizing_field {
            let height = (crate::logical(e.position.y) + delta)
                .clamp(60., crate::logical(window.viewport_size().height).max(100.));
            self.panel.field_heights.insert(key.clone(), height);
            cx.notify();
            return;
        }
        if let Some(t) = &mut self.terminal
            && t.selection.dragging
            && self.editor.key == "terminal"
        {
            t.select(e.position, 0, false, false);
            cx.notify();
            return;
        }
        if self.drag_scrollbar(e) {
            cx.notify();
            return;
        }
        if self.panel.drag_width {
            self.resize_workspace(self.panel.width_offset + crate::logical(e.position.x));
            cx.notify();
            return;
        }
        if self.panel.resizing {
            self.drag_divider(crate::logical(e.position.y));
            cx.notify();
        }
        if self.dragging.is_some() {
            self.drag_sidebar(
                crate::logical(e.position.x),
                crate::logical(window.viewport_size().width),
            );
            cx.notify();
        }
        if self.editor.drag
            && !matches!(
                self.editor.key.as_str(),
                "key" | "password" | "oauth_client" | "client_secret"
            )
            && let Some(l) = self.editor.layout.borrow().as_ref()
        {
            let n = l.index_for_position(e.position).unwrap_or_else(|i| i);
            self.editor.pos = n.min(self.get(&self.editor.key).len());
            cx.notify();
        }
    }
    pub fn release(&mut self, _: &MouseUpEvent, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(t) = &mut self.terminal {
            t.selection.dragging = false;
        }
        self.panel.reading.get_mut().release();
        self.panel.summary_reading.get_mut().release();
        self.demo.drag = None;
        self.panel.resizing_field = None;
        self.panel.scroll_drag = None;
        self.finish_pane_drag();
        if self.end_sidebar(false) {
            cx.notify();
        }
        self.editor.drag = false;
    }
    pub fn keys(&mut self, e: &KeyDownEvent, w: &mut Window, cx: &mut Context<Self>) {
        self.stop_speech();
        let k = &e.keystroke;
        let cmd = k.modifiers.platform || k.modifiers.control;
        let shift = k.modifiers.shift;
        let key = k.key.as_str();
        let name = self.editor.key.clone();
        if self.blocked {
            if !cmd && !shift && !e.is_held && !k.modifiers.alt && matches!(key, "enter" | "space")
            {
                cx.stop_propagation();
                self.retry_open(w, cx);
            }
            return;
        }
        if self.panel.pick_chat_project && self.editor.marked.is_none() {
            match key {
                "escape" => {
                    cx.stop_propagation();
                    return self.dispatch(PickChatProject, cx);
                }
                "up" | "down" | "tab" | "enter" => {
                    cx.stop_propagation();
                    let choices = self.chat_project_options();
                    let n = choices.len();
                    let index = self.panel.chat_choice.min(n - 1);
                    if key == "enter" {
                        if !e.is_held {
                            self.dispatch(choices[index].1.clone(), cx);
                        }
                        return;
                    }
                    let next = if key == "up" || key == "tab" && shift {
                        (index + n - 1) % n
                    } else {
                        (index + 1) % n
                    };
                    self.panel.chat_choice = next;
                    self.panel.chat_choices.scroll_to_item(next);
                    cx.notify();
                    return;
                }
                _ => {}
            }
        }
        if key == "escape"
            && name == "address"
            && !self.panel.full
            && self.view == View::Workspace
            && !self.menu
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && self.panel.dropdown.is_empty()
            && self.editor.marked.is_none()
        {
            self.put("address", self.displayed_address());
            self.focus_field("address");
            self.editor.anchor = 0;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if key == "escape" && self.panel.file_preview.open.is_some() {
            self.close_changes(true);
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !cmd && !k.modifiers.alt && !shift && self.patch_key(key) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !cmd && self.picker_key(key, e.is_held, cx) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if self.reading_key(key, cmd, shift, cx) {
            cx.stop_propagation();
            return;
        }
        if !cmd
            && self.modal == Some(Modal::Demo)
            && self.panel.overlay.is_none()
            && self.editor.key == "#demo-position"
            && !k.modifiers.alt
            && !shift
            && !(key == "space" && e.is_held)
            && self.demo.keys(key)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !cmd && (!e.is_held || matches!(key, "up" | "down")) && self.row_menu_key(key, shift, cx)
        {
            cx.stop_propagation();
            return;
        }
        if self.panel.file_menu.is_some() && !cmd {
            cx.stop_propagation();
            if !e.is_held || matches!(key, "up" | "down") {
                self.file_menu_key(key, shift, cx);
            }
            return;
        }
        if key == "escape" && cx.stop_active_drag(w) {
            self.panel.drop_target = None;
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if cmd
            && k.modifiers.alt
            && matches!(key, "up" | "down")
            && name.starts_with('#')
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && self.nudge_row(key == "down")
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if !cmd
            && (name == "#sidebar-divider" || key == "escape" && self.dragging.is_some())
            && self.sidebar_key(key, shift, crate::logical(w.viewport_size().width))
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if name == "#workspace-divider" && self.workspace_key(key, shift) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if name == "#terminal-divider" && self.view == View::Files && self.divider_key(key) {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if name == "terminal"
            && self.modal.is_none()
            && self.panel.overlay.is_none()
            && let Some(t) = &mut self.terminal
        {
            let clipboard = k.modifiers.platform || (k.modifiers.control && shift);
            let shortcut = match key {
                "insert"
                    if !k.modifiers.alt
                        && !k.modifiers.platform
                        && shift != k.modifiers.control =>
                {
                    Some(if shift { "v" } else { "c" })
                }
                "a" | "c" | "v" if clipboard => Some(key),
                _ => None,
            };
            if let Some(shortcut) = shortcut {
                match shortcut {
                    "a" => t.select_all(),
                    "c" => {
                        if let Some(text) = t.copy() {
                            cx.write_to_clipboard(ClipboardItem::new_string(text));
                        }
                    }
                    "v" if !e.is_held => {
                        if let Some(text) = cx.read_from_clipboard().and_then(|v| v.text())
                            && let Err(err) = t.paste(&text)
                        {
                            self.error = err;
                        }
                    }
                    _ => {}
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if !k.modifiers.platform {
                if let Err(e) = t.send(k) {
                    self.error = e;
                }
                cx.stop_propagation();
                cx.notify();
                return;
            }
        }
        if !(multiline(&name) && self.editor.scroll.max_offset().y > px(0.))
            && self.scroll_keys(key)
        {
            cx.stop_propagation();
            cx.notify();
            return;
        }
        if cmd {
            match key {
                "q" | "w" => {
                    cx.stop_propagation();
                    if !e.is_held {
                        self.close_desktop(key == "q", w, cx);
                    }
                    return;
                }
                "," if self.context_parent.is_none()
                    && self.modal.is_none()
                    && self.panel.overlay.is_none() =>
                {
                    return self.dispatch(Go(View::Settings), cx);
                }
                "k" if self.context_parent.is_none()
                    && self.modal.is_none()
                    && self.panel.overlay.is_none() =>
                {
                    return self.dispatch(PickChatProject, cx);
                }
                "f" if !shift
                    && !k.modifiers.alt
                    && self.panel.overlay == Some(panels::Layer::Flow)
                    && self.get("ext_detail").is_empty()
                    && self.panel.dropdown.is_empty()
                    && self.editor.marked.is_none() =>
                {
                    self.focus_field("ext_query");
                    self.editor.anchor = 0;
                    cx.stop_propagation();
                    cx.notify();
                    return;
                }
                "s" if self.open_summary().is_some() => return self.export_summary(cx),
                "s" => return self.dispatch(if name == "source" { Write } else { Save }, cx),
                _ => {}
            }
        }
        if key == "escape" {
            if self.panel.provider_menu {
                return self.dispatch(ToggleProviderMenu, cx);
            }
            if self.panel.queue_filter_open {
                return self.dispatch(ToggleQueueFilter, cx);
            }
            if name == "queue_search" && !self.get(&name).is_empty() {
                return self.dispatch(ClearQueueSearch, cx);
            }
            if name == "ext_query"
                && self.panel.overlay == Some(panels::Layer::Flow)
                && self.get("ext_detail").is_empty()
                && !self.get("ext_query").is_empty()
                && self.panel.dropdown.is_empty()
                && self.editor.marked.is_none()
            {
                self.put("ext_query", "");
                self.focus_field("ext_query");
                cx.stop_propagation();
                cx.notify();
                return;
            }
            if self.panel.dropdown.is_empty() && self.editor.marked.is_none() && !self.menu {
                if self.panel.overlay == Some(panels::Layer::Flow)
                    && self.panel.max_overlay
                    && self.get("ext_detail").is_empty()
                {
                    cx.stop_propagation();
                    return self.dispatch(Extra(Operation::Expand), cx);
                }
                if self.panel.full && self.modal.is_none() && self.panel.overlay.is_none() {
                    cx.stop_propagation();
                    return self.dispatch(Extra(Operation::Full), cx);
                }
            }
            return self.dispatch(Close, cx);
        }
        let fields = self.fields.borrow().clone();
        if fields.is_empty() {
            return;
        }
        if key == "tab" {
            cx.stop_propagation();
            let selected = format!("#settings-tab/{:?}", self.view);
            let tool_tab = if self.panel.section == "Groups" {
                "#tool-tab/Groups"
            } else {
                "#tool-tab/Tools"
            };
            let agent_tab = if self.yaml {
                "#agent-tab/YAML"
            } else {
                "#agent-tab/Form"
            };
            let fields: Vec<_> = fields
                .into_iter()
                .filter(|s| !s.starts_with("#settings-tab/") || s == &selected)
                .filter(|s| !s.starts_with("#agent-tab/") || s == agent_tab)
                .filter(|s| !s.starts_with("#tool-tab/") || s == tool_tab)
                .collect();
            if fields.is_empty() {
                return;
            }
            let idx = fields
                .iter()
                .position(|x| *x == name)
                .map(|i| {
                    if shift {
                        (i + fields.len() - 1) % fields.len()
                    } else {
                        (i + 1) % fields.len()
                    }
                })
                .unwrap_or(if shift { fields.len() - 1 } else { 0 });
            self.focus_field(&fields[idx]);
            self.editor.reveal_tab.set(true);
            cx.notify();
            return;
        }
        if !fields.contains(&name) {
            return;
        }
        if name.starts_with('#') {
            cx.stop_propagation();
            let action = self.keyboard_action.borrow().clone();
            if key == "down"
                && !cmd
                && !k.modifiers.alt
                && !shift
                && !e.is_held
                && let Some(owner) = name.strip_prefix("#row-menu/")
                && matches!(&action, Some(Extra(Operation::Dropdown(k))) if k==owner)
            {
                return self.dispatch(Extra(Operation::Dropdown(owner.into())), cx);
            }
            if !cmd
                && !k.modifiers.alt
                && !shift
                && self.modal.is_none()
                && self.panel.overlay.is_none()
                && matches!(key, "left" | "right" | "home" | "end")
            {
                if self.view == View::Tools && name.starts_with("#tool-tab/") {
                    let groups = match key {
                        "home" => false,
                        "end" => true,
                        _ => self.panel.section != "Groups",
                    };
                    let label = if groups { "Groups" } else { "Tools" };
                    if !e.is_held && groups != (self.panel.section == "Groups") {
                        self.dispatch(Extra(Operation::Section(label.into())), cx);
                    }
                    return;
                }
                let target = |i: usize| match key {
                    "home" => 0,
                    "end" => 2,
                    "left" => (i + 2) % 3,
                    _ => (i + 1) % 3,
                };
                let tabs = [Tab::Chats, Tab::Agents, Tab::Code];
                let settings = [View::Settings, View::Model, View::Network];
                if let Some(i) = tabs.iter().position(|t| name == format!("#area-tab/{t:?}")) {
                    let tab = tabs[target(i)];
                    self.dispatch(Nav(tab), cx);
                    if self.tab == tab && (!self.panel.mobile || self.menu) {
                        self.focus_field(&format!("#area-tab/{tab:?}"));
                    }
                    return;
                }
                if let Some(i) = settings
                    .iter()
                    .position(|v| name == format!("#settings-tab/{v:?}"))
                {
                    let view = settings[target(i)];
                    if self.view != view {
                        self.dispatch(Go(view), cx);
                    }
                    if self.view == view {
                        self.focus_field(&format!("#settings-tab/{view:?}"));
                    }
                    return;
                }
            }
            if self.modal == Some(Modal::Agent)
                && self.panel.overlay.is_none()
                && !cmd
                && !e.is_held
                && matches!(key, "left" | "right" | "home" | "end")
                && (matches!(action, Some(TabYaml))
                    || matches!(&action,Some(Choose(field,_)) if field=="form"))
            {
                let yaml = match key {
                    "home" => false,
                    "end" => true,
                    _ => !self.yaml,
                };
                if yaml != self.yaml {
                    self.dispatch(TabYaml, cx);
                }
                return;
            }
            if matches!(key, "enter" | "space")
                && !e.is_held
                && let Some(action) = action
            {
                let workspace = match (&action, name.as_str()) {
                    (ToggleWorkspace | HideWorkspace, _) => Some("#workspace-toggle"),
                    (Extra(Operation::Full), _) => Some("#workspace-size"),
                    (Go(View::Files), "#workspace-code") => Some("#workspace-code"),
                    (WebMode, "#workspace-web") => Some("#workspace-web"),
                    _ => None,
                };
                self.dispatch(action, cx);
                if let Some(control) = workspace
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                {
                    let focus = if self.error.is_empty() {
                        control
                    } else {
                        name.as_str()
                    };
                    self.focus_field(focus);
                    self.editor.reveal_tab.set(true);
                    cx.notify();
                }
            }
            return;
        }
        if !self.editable(&name)
            && !(cmd && matches!(key, "a" | "c"))
            && !matches!(key, "left" | "right" | "up" | "down" | "home" | "end")
        {
            return;
        }
        let multi = multiline(&name);
        let manual = private_field(&name);
        if self.editor.marked.is_some() && !cmd {
            return;
        }
        cx.stop_propagation();
        if matches!(key, "up" | "down")
            && !cmd
            && !shift
            && !k.modifiers.alt
            && self.step_number(&name, key == "up")
        {
            self.focus.focus(w, cx);
            cx.notify();
            return;
        }
        let mut value = self.get(&name).to_owned();
        let prev = || {
            value[..self.editor.pos]
                .grapheme_indices(true)
                .next_back()
                .map(|i| i.0)
                .unwrap_or(0)
        };
        let next = || {
            self.editor.pos
                + value[self.editor.pos..]
                    .graphemes(true)
                    .next()
                    .map(str::len)
                    .unwrap_or(0)
        };
        let mut insert = None;
        let mut replacement = None;
        match key {
            "a" if cmd => {
                self.editor.anchor = 0;
                self.editor.pos = value.len();
            }
            "c" | "x" if cmd => {
                if !matches!(
                    name.as_str(),
                    "key" | "password" | "client_secret" | "oauth_client"
                ) {
                    cx.write_to_clipboard(ClipboardItem::new_string(
                        value[self.editor.range()].into(),
                    ));
                }
                if key == "x" {
                    insert = Some(String::new());
                }
            }
            "v" if cmd => insert = cx.read_from_clipboard().and_then(|i| i.text()),
            "z" if cmd => self.editor.restore_edit(&mut value, shift),
            "y" if k.modifiers.control && !shift => self.editor.restore_edit(&mut value, true),
            "left" | "right" | "home" | "end" => {
                let right = matches!(key, "right" | "end");
                let at = self.editor.pos;
                let n = if cmd && matches!(key, "home" | "end") {
                    if right { value.len() } else { 0 }
                } else if k.modifiers.alt || k.modifiers.control && !cfg!(target_os = "macos") {
                    word_edge(&value, at, right)
                } else if cmd || matches!(key, "home" | "end") {
                    let line = line_at(&value, at);
                    if right { line.end } else { line.start }
                } else if !shift && !self.editor.range().is_empty() {
                    if right {
                        self.editor.range().end
                    } else {
                        self.editor.range().start
                    }
                } else if right {
                    next()
                } else {
                    prev()
                };
                self.editor.at(n, shift);
            }
            "up" | "down" if cmd => self
                .editor
                .at(if key == "up" { 0 } else { value.len() }, shift),
            "up" | "down" | "pageup" | "pagedown" if !manual => {
                if let Some(layout) = self.editor.layout.get_mut().clone()
                    && let Some(mut pos) = layout.position_for_index(self.editor.pos)
                {
                    let height = layout.line_height();
                    let lines = if key.starts_with("page") {
                        (crate::logical(self.editor.scroll.bounds().size.height)
                            / crate::logical(height)
                            - 1.)
                            .floor()
                            .max(1.)
                    } else {
                        1.
                    };
                    pos.y += height * (0.5 + if key.ends_with("up") { -lines } else { lines });
                    let n = layout.index_for_position(pos).unwrap_or_else(|i| i);
                    self.editor
                        .at(value.floor_char_boundary(n.min(value.len())), shift);
                }
            }
            "backspace" | "delete" => {
                if self.editor.range().is_empty() {
                    let right = key == "delete";
                    let edge = if k.modifiers.alt || k.modifiers.control {
                        word_edge(&value, self.editor.pos, right)
                    } else if k.modifiers.platform {
                        let line = line_at(&value, self.editor.pos);
                        if right { line.end } else { line.start }
                    } else if right {
                        next()
                    } else {
                        prev()
                    };
                    let pos = self.editor.pos;
                    replacement = Some((edge.min(pos)..edge.max(pos), false));
                }
                insert = Some(String::new());
            }
            "enter"
                if name == "ext_query" && self.panel.overlay == Some(panels::Layer::Library) =>
            {
                return self.dispatch(panels::op(panels::Operation::SearchLibrary), cx);
            }
            "enter" if name == "ext_query" && self.panel.overlay == Some(panels::Layer::Inbox) => {
                return self.dispatch(Extra(panels::Operation::Mail(String::new(), 0)), cx);
            }
            "enter"
                if self.view == View::Model
                    && self.modal.is_none()
                    && self.panel.overlay.is_none()
                    && matches!(name.as_str(), "ctx" | "tool_limit") =>
            {
                return self.dispatch(
                    SaveRequest(if name == "ctx" { "ctx" } else { "tool_limit" }),
                    cx,
                );
            }
            "enter" if name == "address" => return self.dispatch(Navigate(0), cx),
            "enter" if name == "prompt" && !shift => return self.dispatch(Send, cx),
            "enter" if multi => insert = Some("\n".into()),
            "enter" => {
                return self.dispatch(
                    if name == "server" || name == "key" {
                        Connect
                    } else {
                        Save
                    },
                    cx,
                );
            }
            "space" if manual => insert = Some(" ".into()),
            _ if !cmd && manual => insert = k.key_char.clone(),
            _ => {
                cx.propagate();
                return;
            }
        }
        self.apply_input(name, value, insert, replacement, w, cx);
    }
    fn apply_input(
        &mut self,
        name: String,
        mut value: String,
        insert: Option<String>,
        replacement: Option<(Range<usize>, bool)>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.stop_speech();
        self.editor.reveal.set(true);
        if let Some(mut s) = insert {
            let multi = multiline(&name);
            if multi {
                s = s.replace("\r\n", "\n").replace('\r', "\n");
            }
            if !multi {
                s = s.replace(['\r', '\n'], " ")
            }
            let (range, continuing) = replacement.unwrap_or_else(|| (self.editor.range(), false));
            if value.len() - range.len() + s.len() > 1_048_576 {
                self.error = "Text exceeds 1 MiB.".into();
                cx.notify();
                return;
            }
            let pos = range.start + s.len();
            self.editor.remember(&value, range.clone(), &s, continuing);
            value.replace_range(range, &s);
            self.editor.after_insert(pos, value.len());
        }
        if let Err(e) = self.commit_input(&name, value) {
            self.error = e;
        }
        self.focus.focus(w, cx);
        cx.notify();
    }
    fn step_number(&mut self, name: &str, up: bool) -> bool {
        let Some(range) = self.number_range(name) else {
            return false;
        };
        if self.editor.marked.is_some()
            || !self.editable(name)
            || !self.focus_accessible_field(name)
        {
            return false;
        }
        let current = self.get(name).to_owned();
        if let Some(next) = range.change(&current, up) {
            self.editor
                .remember(&current, 0..current.len(), &next, false);
            self.editor.after_insert(next.len(), next.len());
            if let Err(error) = self.commit_input(name, next) {
                self.error = error;
            }
        }
        true
    }

    pub(crate) fn commit_input(&mut self, name: &str, value: String) -> Result<()> {
        if name == "ext_email" && !self.editable(name) {
            return Err("Add a separate connection for this account.".into());
        }
        if value == self.get(name) {
            return Ok(());
        }
        if name == "preview_address" {
            return Err("Preview addresses are read-only.".into());
        }
        if name == "prompt" && self.active_run() {
            return Err("Wait for this run to finish.".into());
        }
        if name == "prompt" && self.data.chat().is_none() {
            let Some(key) = self.empty_composer() else {
                self.editor = Editor::new(name, self.get(name).len());
                return Err("Select a project in this workspace.".into());
            };
            if self.panel.composer_owner.as_ref() != Some(&key) {
                self.load_draft();
                return Err("The project changed. Review the message before sending.".into());
            }
            self.panel
                .unsent
                .entry(key)
                .or_default()
                .text
                .clone_from(&value);
            self.update_field(name, value);
            return Ok(());
        }
        if name == "address" {
            self.put("address_edited", "true");
        }
        self.update_field(name, value.clone());
        if self.suggestion_key() == Some(name) {
            self.panel.dropdown = name.into();
        }
        if name == "prompt"
            && let Some(c) = self
                .data
                .chats
                .iter_mut()
                .find(|c| c.id == self.data.current)
        {
            c.draft = value;
            self.dirty = true;
        }
        Ok(())
    }
}

// Reveal the field and its label on a keyboard focus change. Repaints and
// edits to an already focused field must not undo manual scrolling.
fn reveal_control_bounds(
    scroll: &ScrollHandle,
    control: Bounds<Pixels>,
    margin: Pixels,
    w: &mut Window,
) {
    let viewport = scroll.bounds();
    if viewport.size.height <= px(0.) || control.size.height <= px(0.) {
        return;
    }
    let gap = ((viewport.size.height - control.size.height) * 0.5).clamp(px(0.), margin);
    let top = viewport.top() + gap;
    let bottom = viewport.bottom() - gap;
    let delta = if control.top() < top || control.size.height > bottom - top {
        top - control.top()
    } else if control.bottom() > bottom {
        bottom - control.bottom()
    } else {
        return;
    };
    let old = scroll.offset();
    let y = (old.y + delta).clamp(-scroll.max_offset().y, px(0.));
    if y != old.y {
        scroll.set_offset(point(old.x, y));
        w.request_animation_frame();
    }
}

fn line_at(text: &str, at: usize) -> Range<usize> {
    let start = text[..at].rfind('\n').map_or(0, |n| n + 1);
    let end = text[at..].find('\n').map_or(text.len(), |n| n + at);
    start..end
}
pub(super) fn word_at(text: &str, at: usize) -> Range<usize> {
    let target = at.min(text.len().saturating_sub(1));
    text.split_word_bound_indices()
        .find_map(|(start, token)| {
            let end = start + token.len();
            (target < end).then_some(start..end)
        })
        .unwrap_or(0..0)
}
fn word_edge(text: &str, at: usize, right: bool) -> usize {
    if right {
        text[at..]
            .unicode_word_indices()
            .next()
            .map_or(text.len(), |(n, s)| at + n + s.len())
    } else {
        text[..at]
            .unicode_word_indices()
            .next_back()
            .map_or(0, |(n, _)| n)
    }
}
fn multiline(name: &str) -> bool {
    name.starts_with("cmd_args")
        || name.starts_with("cmd_outputs")
        || name.starts_with("eval_prompt")
        || name.starts_with("eval_answer")
        || matches!(
            name,
            "record_entry"
                | "record_proof"
                | "ext_archive_text"
                | "eval_models"
                | "eval_note"
                | "ext_aliases"
                | "browser_excerpt"
        )
        || matches!(
            name,
            "prompt"
                | "readable"
                | "write_paths"
                | "immutable"
                | "ext_reply"
                | "file_text"
                | "ext_record_text"
                | "ext_description"
                | "tool_description"
                | "email_instructions"
                | "ext_feedback"
                | "memory"
                | "context"
                | "source"
                | "yaml"
                | "html"
                | "goal"
                | "system"
                | "ext_python"
                | "check_args"
                | "check_outputs"
                | "ext_arguments"
                | "ext_text"
                | "sources"
                | "terms"
                | "evidence"
                | "instructions"
        )
}
use std::ops::Range;
fn private_field(name: &str) -> bool {
    matches!(name, "key" | "password" | "client_secret" | "oauth_client")
}
fn byte_at(s: &str, offset: usize) -> usize {
    let mut index = 0;
    for (pos, c) in s.char_indices() {
        if index >= offset {
            return pos;
        }
        index += c.len_utf16();
    }
    s.len()
}
fn bytes(s: &str, r: Range<usize>) -> Range<usize> {
    byte_at(s, r.start)..byte_at(s, r.end.max(r.start))
}
fn native(s: &str, r: Range<usize>) -> Range<usize> {
    s[..r.start].encode_utf16().count()..s[..r.end].encode_utf16().count()
}
impl Desktop {
    pub(super) fn focus_and_reveal(&mut self, key: &str) {
        self.focus_field(key);
        self.editor.reveal_tab.set(true);
    }

    pub(crate) fn focus_accessible_field(&mut self, key: &str) -> bool {
        if self.blocked || key.starts_with('#') || !self.fields.borrow().iter().any(|k| k == key) {
            return false;
        }
        if self.editor.key != key {
            self.focus_and_reveal(key);
        }
        true
    }
    fn editable(&self, k: &str) -> bool {
        if k == "ext_email" && self.mail_detail() && !self.get("mail_id").is_empty() {
            return false;
        }
        if matches!(k, "bench_model" | "bench_url") && self.panel.bench_stop.is_some() {
            return false;
        }
        if matches!(k, "file_name" | "file_text") {
            return self.path_editable(k);
        }
        if matches!(k, "ext_archive_text" | "preview_address") {
            return false;
        }
        k != "source"
            || self.folder.is_empty() && self.panel.single.is_some()
            || self
                .data
                .connections
                .iter()
                .any(|c| c.id == self.folder && c.writable)
    }
    fn input_value(&self) -> Option<&str> {
        let k = &self.editor.key;
        (!k.starts_with('#')
            && !private_field(k)
            && self.editable(k)
            && self.fields.borrow().contains(k))
        .then(|| self.get(k))
    }
    fn compose(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        mark: bool,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(s) = self.input_value().map(str::to_owned) else {
            return;
        };
        let r = r
            .map(|r| bytes(&s, r))
            .or_else(|| self.editor.marked.clone())
            .unwrap_or_else(|| self.editor.range());
        let continuing = self.editor.marked.as_ref() == Some(&r);
        let name = self.editor.key.clone();
        let text = if multiline(&name) {
            text.replace("\r\n", "\n").replace('\r', "\n")
        } else {
            text.replace(['\n', '\r'], " ")
        };
        if s.len() - r.len() + text.len() > 1048576 {
            self.error = "Text exceeds 1 MiB.".into();
            cx.notify();
            return;
        }
        self.editor.marked = None;
        self.apply_input(
            name,
            s,
            Some(text.clone()),
            Some((r.clone(), continuing)),
            w,
            cx,
        );
        if mark && !text.is_empty() {
            self.editor.marked = Some(r.start..r.start + text.len());
            if let Some(sel) = sel {
                let selection = bytes(&text, sel);
                self.editor.anchor = r.start + selection.start;
                self.editor.pos = r.start + selection.end;
            }
        }
    }
}
impl EntityInputHandler for Desktop {
    fn text_for_range(
        &mut self,
        r: Range<usize>,
        actual: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        let s = self.input_value()?;
        let range = bytes(s, r);
        *actual = Some(native(s, range.clone()));
        Some(s[range].to_owned())
    }
    fn selected_text_range(
        &mut self,
        _: bool,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<UTF16Selection> {
        Some(UTF16Selection {
            range: native(self.input_value()?, self.editor.range()),
            reversed: self.editor.anchor > self.editor.pos,
        })
    }
    fn set_selected_text_range(&mut self, r: Range<usize>, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(s) = self.input_value() {
            let r = bytes(s, r);
            self.editor.anchor = r.start;
            self.editor.pos = r.end;
            cx.notify();
        }
    }
    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        Some(native(self.input_value()?, self.editor.marked.clone()?))
    }
    fn unmark_text(&mut self, _: &mut Window, cx: &mut Context<Self>) {
        self.editor.marked = None;
        cx.notify();
    }
    fn replace_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose(r, text, false, None, w, cx);
    }
    fn replace_and_mark_text_in_range(
        &mut self,
        r: Option<Range<usize>>,
        text: &str,
        sel: Option<Range<usize>>,
        w: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.compose(r, text, true, sel, w, cx);
    }
    fn bounds_for_range(
        &mut self,
        r: Range<usize>,
        _: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        let range = bytes(self.input_value()?, r);
        let layout = self.editor.layout.borrow();
        let layout = layout.as_ref()?;
        let start = layout.position_for_index(range.start)?;
        let end = layout.position_for_index(range.end)?;
        Some(Bounds::new(
            start,
            size((end.x - start.x).max(px(1.)), px(21.)),
        ))
    }
    fn character_index_for_point(
        &mut self,
        p: Point<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<usize> {
        let s = self.input_value()?;
        let pos = self
            .editor
            .layout
            .borrow()
            .as_ref()?
            .index_for_position(p)
            .unwrap_or_else(|i| i);
        Some(s.get(..pos.min(s.len()))?.encode_utf16().count())
    }
}

#[::core::prelude::v1::test]
fn word_and_line_selection_preserve_unicode_boundaries() {
    let value = "a\nnaïve résumé\nnext";
    let pos = value.find("ï").unwrap();
    assert_eq!(&value[word_at(value, pos)], "naïve");
    assert_eq!(&value[line_at(value, pos)], "naïve résumé");
    assert_eq!(word_edge(value, pos, false), 2);
    assert_eq!(word_edge(value, pos, true), value.find(' ').unwrap());
    assert_eq!(word_at("", 0), 0..0);
}

#[::core::prelude::v1::test]
fn undo_keeps_only_the_changed_range_and_skips_secrets() {
    let text = "x".repeat(1_000_000);
    let mut e = Editor::new("source", 100);
    e.remember(&text, 100..101, "A", false);
    assert_eq!(e.undo[0].removed, "x");
    assert_eq!(e.undo[0].inserted, "A");
    for name in ["key", "password", "client_secret", "oauth_client"] {
        let mut e = Editor::new(name, 0);
        e.remember("", 0..0, "example", false);
        assert!(e.undo.is_empty() && e.redo.is_empty());
    }
}
