//! Native selection over displayed transcript text. Do not include hidden
//! Markdown, controls, off-screen dialogs or the destination of a link.
use super::*;
use std::ops::Range;
use unicode_segmentation::UnicodeSegmentation;

type Position = (usize, usize);
struct Part {
    wrapped_id: bool,
    text: SharedString,
    separator: &'static str,
    #[cfg(all(test, feature = "snapshots"))]
    layout: TextLayout,
}
#[derive(Default)]
pub struct Reading {
    owner: String,
    parts: Vec<Part>,
    next: usize,
    selection: Option<(Position, Position)>,
    dragging: bool,
}
impl Reading {
    pub fn begin(&mut self, owner: &str, keep: bool) {
        if !keep || self.owner != owner {
            self.clear();
        }
        self.owner.clear();
        self.owner.push_str(owner);
        self.next = 0;
    }
    pub fn finish(&mut self) {
        self.parts.truncate(self.next);
        if self
            .selection
            .is_some_and(|(a, b)| a.0 >= self.next || b.0 >= self.next)
        {
            self.clear();
        }
    }
    pub fn clear(&mut self) {
        self.dragging = false;
        self.selection = None;
    }
    pub fn release(&mut self) {
        self.dragging = false;
    }
    fn range(&self, i: usize) -> Option<Range<usize>> {
        let (a, b) = self.selection?;
        let (first, last) = (a.min(b), a.max(b));
        if i < first.0 || i > last.0 {
            return None;
        }
        let len = self.parts.get(i)?.text.len();
        let start = if i == first.0 { first.1 } else { 0 };
        let end = if i == last.0 { last.1 } else { len };
        (start < end && end <= len).then_some(start..end)
    }
    fn copy(&self) -> Option<String> {
        let (a, b) = self.selection?;
        let mut value = String::new();
        for i in a.0.min(b.0)..=a.0.max(b.0) {
            let part = self.parts.get(i)?;
            if let Some(r) = self.range(i) {
                if !value.is_empty() {
                    value.push_str(part.separator);
                }
                let selected = part.text.get(r)?;
                if part.wrapped_id {
                    value.extend(selected.chars().filter(|c| *c != '\u{200b}'));
                } else {
                    value.push_str(selected);
                }
            }
        }
        (!value.is_empty()).then_some(value)
    }
    pub fn mark_wrapped_id(&mut self) {
        if let Some(part) = self.next.checked_sub(1).and_then(|i| self.parts.get_mut(i)) {
            part.wrapped_id = true;
        }
    }
    fn remember(&mut self, text: SharedString, separator: &'static str) -> usize {
        let i = self.next;
        self.next += 1;
        // A rerender can replace a message, change a table or hide thinking.
        // Invalidate before reusing a byte index from the previous frame.
        if let Some(previous) = self.parts.get(i)
            && self.selection.is_some_and(|(a, b)| i <= a.0.max(b.0))
            && (previous.text != text || previous.separator != separator)
        {
            self.clear();
        }
        let part = Part {
            wrapped_id: false,
            text,
            separator,
            #[cfg(all(test, feature = "snapshots"))]
            layout: Default::default(),
        };
        if i == self.parts.len() {
            self.parts.push(part);
        } else {
            self.parts[i] = part;
        }
        i
    }
    fn hit(&self, i: usize, layout: &TextLayout, point: Point<Pixels>) -> Option<Position> {
        let text = &self.parts.get(i)?.text;
        let pos = layout
            .index_for_position(point)
            .unwrap_or_else(|i| i)
            .min(text.len());
        let pos = text.floor_char_boundary(pos);
        let at = if pos == text.len() {
            pos
        } else {
            text.grapheme_indices(true)
                .take_while(|(start, _)| *start <= pos)
                .last()
                .map_or(0, |(start, _)| start)
        };
        Some((i, at))
    }
    fn extend(&mut self, key: &str, all: bool) {
        let Some((_, (i, pos))) = &mut self.selection else {
            return;
        };
        let text = &self.parts[*i].text;
        match key {
            "home" | "left" if all => {
                *i = 0;
                *pos = 0;
            }
            "end" | "right" if all => {
                *i = self.parts.len() - 1;
                *pos = self.parts[*i].text.len();
            }
            "home" => *pos = 0,
            "end" => *pos = text.len(),
            "left" if *pos == 0 && *i > 0 => {
                *i -= 1;
                *pos = self.parts[*i].text.len();
            }
            "right" if *pos == text.len() && *i + 1 < self.parts.len() => {
                *i += 1;
                *pos = 0;
            }
            "left" => {
                *pos = text[..*pos]
                    .grapheme_indices(true)
                    .next_back()
                    .map_or(0, |v| v.0)
            }
            "right" => *pos += text[*pos..].graphemes(true).next().map_or(0, str::len),
            _ => {}
        }
    }
    fn start(&mut self, at: Position, count: usize, extend: bool) {
        let (i, pos) = at;
        let text = &self.parts[i].text;
        self.selection = Some(if count >= 3 {
            ((i, 0), (i, text.len()))
        } else if count == 2 {
            let r = widgets::word_at(text, pos);
            ((i, r.start), (i, r.end))
        } else if extend && let Some((anchor, _)) = self.selection {
            (anchor, at)
        } else {
            (at, at)
        });
        self.dragging = count == 1;
    }
}
impl Desktop {
    fn reader_for(&self, summary: bool) -> &std::cell::RefCell<Reading> {
        if summary {
            &self.panel.summary_reading
        } else {
            &self.panel.reading
        }
    }

    pub fn reading_key(
        &mut self,
        key: &str,
        cmd: bool,
        shift: bool,
        cx: &mut Context<Self>,
    ) -> bool {
        let summary = self.editor.key == "#summary" && self.open_summary().is_some();
        if (!summary && self.editor.key != "#reading") || self.panel.behind_dialog {
            return false;
        }
        let detail =
            self.panel.overlay == Some(panels::Layer::Flow) && !self.get("ext_detail").is_empty();
        let transcript = self.modal.is_none()
            && self.panel.overlay.is_none()
            && !self.menu
            && !self.showing_agents()
            && (self.view == View::Chat
                || !self.panel.full
                    && matches!(self.view, View::Workspace | View::Page | View::Files));
        if (summary || detail || transcript)
            && ((!shift && matches!(key, "up" | "down" | "home" | "end" | "pageup" | "pagedown"))
                || !cmd && key == "space")
        {
            let scroll = if summary {
                &self.panel.page_scroll
            } else if detail {
                &self.panel.detail_scroll
            } else {
                self.scroll = false;
                &self.history
            };
            let mut pos = scroll.offset();
            let bottom = -scroll.max_offset().y;
            let page = (scroll.bounds().size.height - px(32.)).max(px(1.));
            pos.y = match (key, cmd) {
                ("home", _) | ("up", true) => px(0.),
                ("end", _) | ("down", true) => bottom,
                ("up", _) => pos.y + px(36.),
                ("down", _) => pos.y - px(36.),
                ("pageup", _) => pos.y + page,
                ("space", _) if shift => pos.y + page,
                _ => pos.y - page,
            }
            .clamp(bottom, px(0.));
            scroll.set_offset(pos);
            cx.notify();
            return true;
        }
        let reading = if summary {
            self.panel.summary_reading.get_mut()
        } else {
            self.panel.reading.get_mut()
        };
        if shift && matches!(key, "left" | "right" | "home" | "end") {
            reading.extend(key, cmd);
        } else if cmd && key == "c" {
            if let Some(text) = reading.copy() {
                cx.write_to_clipboard(ClipboardItem::new_string(text));
            }
        } else if cmd
            && key == "a"
            && let Some(last) = reading.parts.last()
        {
            reading.selection = Some(((0, 0), (reading.parts.len() - 1, last.text.len())));
        } else if key == "escape" {
            if self.panel.overlay == Some(panels::Layer::Flow) {
                // Let the record's regular close action restore its opener.
                return false;
            }
            reading.clear();
            self.focus_field("prompt");
        } else {
            return false;
        }
        cx.notify();
        true
    }
    pub fn read_only_text(&self, text: String, cx: &mut Context<Self>) -> Div {
        self.reading_part(text, vec![], vec![], "\n", cx)
    }
    pub fn reading_part(
        &self,
        display: String,
        spans: Vec<(Range<usize>, HighlightStyle)>,
        links: Vec<(Range<usize>, String)>,
        separator: &'static str,
        cx: &mut Context<Self>,
    ) -> Div {
        self.reading_fragment(display, spans, links, separator, None, cx)
    }
    pub fn marked_json(
        &self,
        display: String,
        range: Range<usize>,
        mark: HighlightStyle,
        cx: &mut Context<Self>,
    ) -> Div {
        self.reading_fragment(
            display,
            vec![(range.clone(), mark)],
            vec![],
            "\n",
            Some(range),
            cx,
        )
    }
    fn reading_fragment(
        &self,
        display: String,
        spans: Vec<(Range<usize>, HighlightStyle)>,
        links: Vec<(Range<usize>, String)>,
        separator: &'static str,
        marked: Option<Range<usize>>,
        cx: &mut Context<Self>,
    ) -> Div {
        if self.panel.behind_dialog {
            return div()
                .min_w_0()
                .child(StyledText::new(display).with_highlights(spans));
        }
        let summary = self.panel.rendering_summary.get();
        let focus = if summary { "#summary" } else { "#reading" };
        let mut reading = self.reader_for(summary).borrow_mut();
        let value = SharedString::from(display);
        let index = reading.remember(value.clone(), separator);
        let text = StyledText::new(value);
        let text = if let Some(r) = reading.range(index) {
            text.with_highlights(combine_highlights(
                spans,
                [(
                    r,
                    HighlightStyle {
                        background_color: Some(rgba(0x429dff60).into()),
                        ..Default::default()
                    },
                )],
            ))
        } else {
            text.with_highlights(spans)
        };
        let layout = text.layout().clone();
        #[cfg(all(test, feature = "snapshots"))]
        {
            reading.parts[index].layout = layout.clone();
        }
        let outline_layout = marked.map(|range| (layout.clone(), range));
        let drag = layout.clone();
        let cell = div()
            .min_w_0()
            .cursor_text()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, w, cx| {
                    if app.panel.behind_dialog {
                        return;
                    }
                    let mut selection = app.reader_for(summary).borrow_mut();
                    if let Some(at) = selection.hit(index, &layout, e.position) {
                        selection.start(at, e.click_count, e.modifiers.shift);
                        drop(selection);
                        app.stop_speech();
                        app.focus.focus(w, cx);
                        app.editor = widgets::Editor::new(focus, 0);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |app, e: &MouseMoveEvent, _, cx| {
                if !e.dragging() || app.editor.key != focus {
                    return;
                }
                let mut selection = app.reader_for(summary).borrow_mut();
                if selection.dragging
                    && let Some(at) = selection.hit(index, &drag, e.position)
                    && let Some((_, end)) = &mut selection.selection
                    && *end != at
                {
                    *end = at;
                    cx.notify();
                }
            }));
        if let Some((layout, range)) = outline_layout {
            let color = rgb(if self.dark { 0xe2b355 } else { 0xb98a32 });
            return cell.relative().child(text).child(
                canvas(
                    |_, _, _| (),
                    move |_, _, window, _| {
                        paint_error_outline(&layout, &range, color, window);
                    },
                )
                .absolute()
                .inset_0(),
            );
        }
        if links.is_empty() {
            return cell.child(text);
        }
        let (ranges, urls): (Vec<_>, Vec<_>) = links.into_iter().unzip();
        let app = cx.weak_entity();
        cell.child(
            InteractiveText::new(
                (
                    if summary {
                        "summary-link"
                    } else {
                        "reading-link"
                    },
                    index,
                ),
                text,
            )
            .on_click(ranges, move |i, _, cx| {
                let _ = app.update(cx, |s, cx| {
                    if s.reader_for(summary)
                        .borrow()
                        .selection
                        .is_none_or(|(a, b)| a == b)
                    {
                        s.dispatch(LinkAddress(urls[i].clone()), cx);
                    }
                });
            }),
        )
    }
}

#[::core::prelude::v1::test]
fn selection_uses_display_order_and_cancels_stale_ranges() {
    let mut r = Reading::default();
    r.begin("a", true);
    r.remember("one 🦀".into(), "\n");
    r.remember("Å".into(), "\t");
    r.remember("Three four".into(), "\n");
    r.finish();
    r.start((0, 4), 1, false);
    r.extend("right", false);
    assert_eq!(r.copy().as_deref(), Some("🦀"));
    r.extend("right", true);
    assert_eq!(r.copy().as_deref(), Some("🦀\tÅ\nThree four"));
    r.start((2, 5), 1, false);
    r.start((0, 4), 1, true);
    assert_eq!(r.copy().as_deref(), Some("🦀\tÅ\nThree"));
    r.start((2, 1), 2, false);
    assert_eq!(r.copy().as_deref(), Some("Three"));
    r.start((2, 1), 3, false);
    assert_eq!(r.copy().as_deref(), Some("Three four"));
    r.begin("a", true);
    r.remember("two".into(), "\n");
    assert!(r.copy().is_none());
    r.start((0, 0), 3, false);
    r.begin("b", true);
    assert!(r.copy().is_none());
}

#[cfg(all(test, feature = "snapshots"))]
mod tests {
    use super::{Desktop, Message, Modifiers, MouseButton, TestAppContext, point, px};
    #[gpui::test]
    fn drag_across_the_native_transcript_and_copy_only_visible_text(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update(cx, |a, cx| {
            a.data.new_chat(String::new(), String::new());
            a.data.chats[0].messages = vec![
                Message::new("user", "A note".into()),
                Message::new(
                    "assistant",
                    "**First** section\n\nNext [link](https://example.org/path) 🦀".into(),
                ),
            ];
            a.load_draft();
            cx.notify();
        });
        cx.run_until_parked();
        let (start, end) = cx.update(|_, cx| {
            let r = app.read(cx).panel.reading.borrow();
            assert_eq!(r.parts.len(), 3);
            let at = |i: usize, n| {
                let p = r.parts[i].layout.position_for_index(n).unwrap();
                point(p.x + px(1.), p.y + px(6.))
            };
            (at(1, 0), at(2, 4))
        });
        cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_mouse_move(end, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(end, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-c");
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "First section\nNext"
            );
        });
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        cx.update(|_, cx| {
            assert_eq!(
                cx.read_from_clipboard().unwrap().text().unwrap(),
                "A note\nFirst section\nNext link 🦀"
            );
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert_eq!(a.editor.key, "prompt");
            assert!(a.panel.reading.borrow().copy().is_none());
        });
    }
    #[gpui::test]
    fn error_reader_reveals_the_value_once_and_allows_manual_scroll(cx: &mut TestAppContext) {
        use crate::panels::{Operation::ShowFailure, op};
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(gpui::size(px(390.), px(510.)));
        app.update(cx, |a, cx| {
            a.data.new_chat(String::new(), String::new());
            let c = &mut a.data.chats[0];
            c.error = "Invalid.".into();
            c.events = vec![
                serde_json::json!({"request":{"model":"first ".repeat(500)}}),
                serde_json::json!({"response":"Selected answer"}),
                serde_json::json!({"error":"Invalid."}),
            ];
            let id = c.id.clone();
            a.dispatch(op(ShowFailure(id, false)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        // Paint the second frame at the scroll position set during prepaint.
        app.update(cx, |_, cx| cx.notify());
        cx.run_until_parked();
        app.update(cx, |a, cx| {
            let scroll = &a.panel.detail_scroll;
            assert!(
                scroll.offset().y < px(0.),
                "max={:?} bounds={:?} pending={} parts={}",
                scroll.max_offset(),
                scroll.bounds(),
                a.panel.reveal_failure.get(),
                a.panel.reading.borrow().parts.len()
            );
            let viewport = scroll.bounds();
            let at = a.panel.reading.borrow().parts[1]
                .layout
                .position_for_index(0)
                .unwrap();
            assert!(
                at.y >= viewport.top() && at.y < viewport.bottom(),
                "position={at:?} bounds={viewport:?} offset={:?}",
                scroll.offset()
            );
            scroll.set_offset(point(px(0.), px(0.)));
            cx.notify();
        });
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).panel.detail_scroll.offset().y, px(0.)));
    }
    #[gpui::test]
    fn summary_focus_selects_only_the_workspace_document(cx: &mut TestAppContext) {
        use super::{Agent, Cmd, Tab};
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.simulate_resize(gpui::size(px(1180.), px(748.)));
        app.update(cx, |a, cx| {
            let agent = Agent {
                name: "Example".into(),
                instructions: "Check".into(),
                ..Default::default()
            };
            a.tab = Tab::Agents;
            a.data.new_chat(String::new(), agent.id.clone());
            a.data.agents.push(agent.into());
            let c = &mut a.data.chats[0];
            c.title = "Document review".into();
            c.messages = vec![
                Message::new("user", "Transcript only".into()),
                Message::new("assistant", "Approved.".into()),
            ];
            let id = c.id.clone();
            a.dispatch(Cmd::Summary(id), cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert_eq!(a.editor.key, "#summary");
            let text = cx.read_from_clipboard().unwrap().text().unwrap();
            assert!(text.contains("Agent run summary") && text.contains("Approved."));
            assert!(!text.contains("Transcript only"));
            assert!(text.contains(&a.data.current));
        });
        app.update(cx, |a, cx| {
            a.focus_field("#reading");
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        cx.update(|_, cx| {
            let text = cx.read_from_clipboard().unwrap().text().unwrap();
            assert!(text.contains("Transcript only"));
            assert!(!text.contains("Agent run summary"));
        });
    }

    #[gpui::test]
    fn tab_reaches_the_saved_response_and_keyboard_copy_excludes_the_request(
        cx: &mut TestAppContext,
    ) {
        use crate::panels::{Operation::ShowFailure, op};
        let (app, cx) = cx.add_window_view(Desktop::new);
        let answer = "Answer only.\n".repeat(200);
        app.update(cx, |a, cx| {
            a.data.new_chat(String::new(), String::new());
            let c = &mut a.data.chats[0];
            c.error = "Incomplete".into();
            c.events = vec![
                serde_json::json!({"request":{"model":"local","messages":["hidden prompt"]}}),
                serde_json::json!({"response":answer}),
                serde_json::json!({"error":"Incomplete"}),
            ];
            let id = c.id.clone();
            a.dispatch(op(ShowFailure(id, true)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("tab tab");
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).editor.key, "#reading"));
        cx.simulate_keystrokes("down");
        cx.run_until_parked();
        cx.update(|_, cx| assert!(app.read(cx).panel.detail_scroll.offset().y < px(0.)));
        cx.simulate_keystrokes("home ctrl-a ctrl-c");
        cx.run_until_parked();
        cx.update(|_, cx| {
            assert_eq!(app.read(cx).panel.detail_scroll.offset().y, px(0.));
            assert_eq!(cx.read_from_clipboard().unwrap().text().unwrap(), answer);
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert!(a.panel.overlay.is_none());
            assert_eq!(a.editor.key, format!("#failure/{}/true", a.data.current));
        });
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        cx.update(|_, cx| assert_eq!(app.read(cx).get("ext_detail"), "response"));
    }
    #[gpui::test]
    fn error_reader_selects_the_record_without_background_messages(cx: &mut TestAppContext) {
        use crate::panels::{Operation::ShowFailure, op};
        let (app, cx) = cx.add_window_view(Desktop::new);
        app.update(cx, |a, cx| {
            a.data.new_chat(String::new(), String::new());
            let c = &mut a.data.chats[0];
            c.messages = vec![Message::new("user", "hidden question".into())];
            c.error = "Invalid.".into();
            c.events = vec![
                serde_json::json!({"request":{"model":{"unexpected":"hidden request"},"body":{"model":"test"},"messages":["hidden prompt"]}}),
                serde_json::json!({"response":"Selected answer"}),
                serde_json::json!({"error":"Invalid."}),
            ];
            let id = c.id.clone();
            a.dispatch(op(ShowFailure(id, false)), cx);
            cx.notify();
        });
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        cx.update(|_,cx|{
            let copy=cx.read_from_clipboard().unwrap().text().unwrap();
            assert!(!copy.contains("hidden"));
            assert_eq!(serde_json::from_str::<serde_json::Value>(&copy).unwrap()["events"]["1"]["response"],"Selected answer");
        });
        let point = cx.update(|_, cx| {
            let r = app.read(cx).panel.reading.borrow();
            let at = r.parts[1].layout.position_for_index(0).unwrap();
            point(at.x + px(2.), at.y + px(4.))
        });
        cx.simulate_mouse_down(point, MouseButton::Left, Modifiers::default());
        cx.simulate_mouse_up(point, MouseButton::Left, Modifiers::default());
        cx.run_until_parked();
        cx.simulate_keystrokes("ctrl-a ctrl-c");
        cx.update(|_, cx| {
            let copied = cx.read_from_clipboard().unwrap().text().unwrap();
            assert!(!copied.contains("hidden"));
            let value = serde_json::from_str::<serde_json::Value>(&copied).unwrap();
            assert_eq!(value["events"]["1"]["response"], "Selected answer");
        });
        cx.simulate_keystrokes("escape");
        cx.run_until_parked();
        cx.update(|_, cx| {
            let a = app.read(cx);
            assert!(a.panel.overlay.is_none());
            assert_eq!(a.editor.key, format!("#failure/{}/false", a.data.current));
        });
    }
}

// A JSON scalar occupies one logical line. Use the same glyph boundaries as
// the selectable text. The outline must not change wrapping or hit testing.
fn paint_error_outline(
    layout: &TextLayout,
    range: &Range<usize>,
    color: Rgba,
    window: &mut Window,
) {
    let Some(line) = layout.line_layout_for_index(range.start) else {
        return;
    };
    let origin = layout.bounds().origin;
    let h = layout.line_height();
    let raw = &line.unwrapped_layout;
    let x0 = raw.x_for_index(range.start);
    let x1 = raw.x_for_index(range.end);
    let mut left = px(0.);
    let ends = line
        .wrap_boundaries()
        .iter()
        .map(|b| raw.runs[b.run_ix].glyphs[b.glyph_ix].position.x)
        .chain([raw.width]);
    for (n, right) in ends.enumerate() {
        let start = x0.max(left);
        let end = x1.min(right);
        if start < end {
            let b = Bounds::new(origin + point(start - left, h * n), size(end - start, h));
            window.paint_quad(
                outline(b.dilate(px(2.)), color, BorderStyle::Solid)
                    .border_widths(px(2.))
                    .corner_radii(px(4.)),
            );
        }
        if right >= x1 {
            break;
        }
        left = right;
    }
}
