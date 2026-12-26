use super::*;

fn thumb(height: f32, max: f32, offset: f32) -> Option<(f32, f32)> {
    if height < 16. || max <= 0. {
        return None;
    }
    let track = height - 6.;
    let length = (track * height / (height + max)).clamp(20f32.min(track), track);
    Some((
        3. + (-offset / max).clamp(0., 1.) * (track - length),
        length,
    ))
}
// A dialog may keep the title and footer pinned. Use the painted track for
// pointer coordinates even when the content viewport is shorter.
pub struct Drag {
    handle: ScrollHandle,
    track: Bounds<Pixels>,
    grab: f32,
    axis: Axis,
}
impl Drag {
    fn move_to(&self, position: Point<Pixels>) {
        let handle = &self.handle;
        let axis = self.axis;
        let grab = self.grab;
        let y = crate::logical((position - self.track.origin).along(axis));
        let h = crate::logical(self.track.size.along(axis));
        let max = crate::logical(handle.max_offset().along(axis));
        if let Some((_, size)) = thumb(h, max, 0.) {
            let ratio = ((y - 3. - grab) / (h - size - 6.).max(1.)).clamp(0., 1.);
            handle.set_offset(handle.offset().apply_along(axis, |_| px(-ratio * max)));
        }
    }
}
impl Desktop {
    pub fn scrollbar(&self, handle: &ScrollHandle, cx: &mut Context<Self>) -> Div {
        self.scroll_track(handle, Axis::Vertical, cx)
    }
    pub fn scroll_track(&self, handle: &ScrollHandle, axis: Axis, cx: &mut Context<Self>) -> Div {
        let frame = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let hit = frame.clone();
        let drag = handle.clone();
        let paint = handle.clone();
        let color = rgb(if self.dark { 0x555555 } else { 0xc4c5c8 });
        div()
            .absolute()
            .bottom_0()
            .when(axis == Axis::Vertical, |d| d.right_0().top_0().w(px(12.)))
            .when(axis == Axis::Horizontal, |d| {
                d.left_0().right(px(14.)).h(px(12.))
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |app, e: &MouseDownEvent, _, cx| {
                    let bounds = hit.get();
                    let y = crate::logical((e.position - bounds.origin).along(axis));
                    if let Some((top, length)) = thumb(
                        logical(bounds.size.along(axis)),
                        logical(drag.max_offset().along(axis)),
                        logical(drag.offset().along(axis)),
                    ) {
                        let grab = if (top..=top + length).contains(&y) {
                            y - top
                        } else {
                            length / 2.
                        };
                        let active = Drag {
                            handle: drag.clone(),
                            track: bounds,
                            grab,
                            axis,
                        };
                        active.move_to(e.position);
                        app.panel.scroll_drag = Some(active);
                        cx.stop_propagation();
                        cx.notify();
                    }
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |rect, _, window, _| {
                        frame.set(rect);
                        if let Some((y, length)) = thumb(
                            logical(rect.size.along(axis)),
                            logical(paint.max_offset().along(axis)),
                            logical(paint.offset().along(axis)),
                        ) {
                            let track = Bounds::new(
                                rect.origin
                                    .apply_along(axis, |x| x + px(y))
                                    .apply_along(axis.invert(), |x| x + px(2.)),
                                size(px(8.), px(8.)).apply_along(axis, |_| px(length)),
                            );
                            window.paint_quad(fill(track, color).corner_radii(px(4.)));
                        }
                    },
                )
                .size_full(),
            )
    }
    pub fn drag_scrollbar(&self, e: &MouseMoveEvent) -> bool {
        if let Some(active) = &self.panel.scroll_drag {
            active.move_to(e.position);
            true
        } else {
            false
        }
    }
    pub fn scroll_keys(&self, key: &str) -> bool {
        let handle = if self.panel.overlay == Some(panels::Layer::Flow)
            && !self.get("ext_detail").is_empty()
        {
            &self.panel.detail_scroll
        } else if self.panel.overlay.is_some() {
            &self.panel.overlay_scroll
        } else if self.modal == Some(Modal::Project) && self.panel.section == "Manage connections" {
            &self.panel.grant_scroll[0]
        } else if self.modal.is_some() {
            &self.panel.dialog_scroll
        } else if matches!(self.view, View::Contexts | View::Evals | View::Activity) {
            &self.panel.sheet_scroll
        } else if self.view == View::Files
            && (self.panel.focused_code.get().is_some() || self.editor.key == "source")
        {
            match self.panel.focused_code.get() {
                Some(panels::CodePane::Terminal) => &self.panel.terminal_scroll,
                Some(panels::CodePane::Directory)
                    if self.panel.directory_scroll.max_offset().y > px(0.) =>
                {
                    &self.panel.directory_scroll
                }
                _ => &self.panel.source_scroll,
            }
        } else if self.view == View::Chat {
            &self.history
        } else {
            &self.panel.page_scroll
        };
        let delta = match key {
            "pageup" => 1.,
            "pagedown" => -1.,
            _ => return false,
        };
        let current = handle.offset();
        let amount = (crate::logical(handle.bounds().size.height) - 32.).max(1.);
        handle.set_offset(point(
            current.x,
            px((crate::logical(current.y) + delta * amount)
                .clamp(-crate::logical(handle.max_offset().y), 0.)),
        ));
        true
    }
}
#[::core::prelude::v1::test]
fn thumb_uses_viewport_and_content_extents() {
    assert!(thumb(500., 0., 0.).is_none());
    let (y, h) = thumb(500., 1500., -1500.).unwrap();
    assert_eq!(y + h, 497.);
    assert_eq!(thumb(500., 1500., 0.).unwrap().0, 3.);
    assert_eq!(thumb(50., 100000., 0.).unwrap().1, 20.);
}
