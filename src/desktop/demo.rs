// Local animation. No tool session, OS input or model access.
use super::*;
use widgets::*;

#[derive(Default)]
pub struct Demo {
    start: Option<Instant>,
    elapsed: f32,
    reduced: bool,
    pub drag: Option<Bounds<Pixels>>,
}
impl Demo {
    pub fn begin(&mut self) {
        *self = Self::default();
        #[cfg(target_os = "macos")]
        if !cfg!(any(test, feature = "snapshots")) {
            unsafe extern "C" {
                fn bb_reduce_motion() -> i32;
            }
            self.reduced = unsafe { bb_reduce_motion() != 0 };
        }
        if !self.reduced && !cfg!(any(test, feature = "snapshots")) {
            self.toggle();
        }
    }
    pub fn playing(&self) -> bool {
        self.start.is_some() && self.time() < 12.
    }
    pub fn time(&self) -> f32 {
        (self.elapsed + self.start.map(|t| t.elapsed().as_secs_f32()).unwrap_or(0.)).min(12.)
    }
    pub fn toggle(&mut self) {
        let t = self.time();
        let pause = self.start.is_some() && t < 12.;
        self.elapsed = if t >= 12. { 0. } else { t };
        self.start = (!pause).then(Instant::now);
    }
    pub fn seek(&mut self, t: f32) {
        self.start = None;
        self.elapsed = (t.clamp(0., 12.) * 10.).round() / 10.;
    }
    pub fn scrub(&mut self, x: Pixels) {
        if let Some(bounds) = self.drag {
            self.seek(
                12. * (logical(x - bounds.origin.x) - 7.5)
                    / (logical(bounds.size.width) - 15.).max(1.),
            );
        }
    }
    pub fn keys(&mut self, k: &str) -> bool {
        match k {
            "pageup" => self.seek(self.time() + 1.2),
            "pagedown" => self.seek(self.time() - 1.2),
            "home" => self.seek(0.),
            "end" => self.seek(12.),
            "left" | "down" => self.seek(self.time() - 0.1),
            "right" | "up" => self.seek(self.time() + 0.1),
            "space" => self.toggle(),
            _ => return false,
        }
        true
    }
}
fn status(t: f32) -> &'static str {
    if t < 2. {
        "Inspect the task list"
    } else if t < 5.6 {
        "Fill the task field"
    } else if t < 7.2 {
        "Press Add"
    } else if t < 9. {
        "Inspect the new task"
    } else if t < 10.2 {
        "Mark the task complete"
    } else {
        "Task complete"
    }
}
fn target(t: f32, reduced: bool, x: f32, y: f32, w: f32, add: f32, form: f32) -> (f32, f32) {
    let line = y + 34. + form;
    let input = w - add - 8.;
    let pad = (form - 23. - 16.).max(0.);
    let base = x + pad;
    let center = line + if add < 50. { 16.5 } else { 19.5 };
    let task = line + if add < 50. { 33. } else { 39. } + 10. + 107.5;
    let stops = [
        (0., x + (w + pad * 2.) * 0.78, y + 17.),
        (1.2, base + 93., y + 34. + pad + 11.5),
        (2.5, base + input * 0.16, center),
        (3.1, base + input * 0.16, center),
        (5.4, base + input * 0.8, center),
        (6.6, base + w - add / 2., center),
        (7.4, base + w - add / 2., center),
        (8.6, base + w * 0.72, task),
        (9.8, base + 9., task),
        (10.5, base + 9., task),
        (12., base + w * 0.88, task),
    ];
    let i = stops.iter().rposition(|v| t >= v.0).unwrap_or_default();
    let (start, x, y) = stops[i];
    let Some(&(end, u, v)) = stops.get(i + 1).filter(|_| !reduced) else {
        return (x, y);
    };
    let progress = (t - start) / (end - start);
    let ease = progress * progress * (3. - 2. * progress);
    (x + (u - x) * ease, y + (v - y) * ease)
}
fn gold_glow() -> std::sync::Arc<RenderImage> {
    // Cache one BGRA texture so overlapping translucent quads cannot shift the hue.
    thread_local! {
        static GLOW: std::sync::Arc<RenderImage> = {
            let bitmap = image::RgbaImage::from_fn(540,540, |x,y| {
                let distance = (x as f32-269.5).hypot(y as f32-269.5)/2.;
                let f = (distance / 135.).min(1.);
                let stops = [(0., 214.), (0.16, 158.), (0.44, 92.), (0.74, 38.), (1., 0.)];
                let pair = stops.windows(2).find(|a| a[1].0 >= f).unwrap();
                let [(a, p), (z, q)] = [pair[0], pair[1]];
                let alpha = (p + (q - p) * (f - a) / (z - a)) * ((distance-11.)*2.).clamp(0.,1.);
                image::Rgba([10,189,255,alpha.round() as u8])
            });
            std::sync::Arc::new(RenderImage::new(vec![image::Frame::new(bitmap)]))
        };
    }
    GLOW.with(Clone::clone)
}

fn pointer(x: f32, y: f32, pressed: bool) -> Div {
    let scale = if pressed { 0.72 } else { 1. };
    let r = 135. * scale;
    div()
        .absolute()
        .left(px(x - r))
        .top(px(y - r))
        .size(px(2. * r))
        .child(gpui::img(gold_glow()).size_full())
        .child(
            div()
                .absolute()
                .top(px(r - 11. * scale))
                .left(px(r - 11. * scale))
                .size(px(22. * scale))
                .rounded_full()
                .bg(rgb(0xff141a))
                .border(px(1.5 * scale))
                .border_color(rgb(0xffffff)),
        )
}
impl Desktop {
    fn adjust_demo(&mut self, action: AccessibleAction) -> bool {
        if self.blocked
            || self.modal != Some(Modal::Demo)
            || self.panel.overlay.is_some()
            || self.panel.behind_dialog
            || !self.fields.borrow().iter().any(|k| k == "#demo-position")
        {
            return false;
        }
        match action {
            AccessibleAction::Focus => (),
            AccessibleAction::Increment => {
                self.demo.keys("right");
            }
            AccessibleAction::Decrement => {
                self.demo.keys("left");
            }
            _ => return false,
        }
        self.focus_field("#demo-position");
        true
    }

    fn demo_slider(&self, t: f32, cx: &mut Context<Self>) -> impl IntoElement {
        let frame = std::rc::Rc::new(std::cell::Cell::new(Bounds::<Pixels>::default()));
        let hit = frame.clone();
        let ink = self.accent();
        let line = self.control_line();
        let bg = self.side();
        let focused = self.editor.key == "#demo-position";
        self.fields.borrow_mut().push("#demo-position".into());
        let mut slider = div()
            .id("demo-slider")
            .when(!self.panel.behind_dialog, |d| d.role(Role::Slider))
            .aria_label("Demo position")
            .when(
                focused && !self.panel.behind_dialog && !self.panel.focus_announced.replace(true),
                |d| d.aria_active_descendant(),
            )
            .when(
                focused
                    && (self.panel.keyboard_focus
                        || self.panel.screen_reader
                        || self.editor.tab_focused()),
                |d| {
                    d.rounded(px(4.)).shadow(vec![BoxShadow {
                        inset: false,
                        color: self.focus_color().into(),
                        offset: point(px(0.), px(0.)),
                        blur_radius: px(0.),
                        spread_radius: px(2.),
                    }])
                },
            )
            .aria_value(format!("{t:.1} seconds"))
            .aria_min_numeric_value(0.)
            .aria_max_numeric_value(12.)
            .aria_numeric_value_step(0.1)
            .aria_numeric_value(f64::from((t * 10.).round()) / 10.)
            .h(px(44.))
            .w_full()
            .cursor_pointer()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |a, e: &MouseDownEvent, _, cx| {
                    a.focus_field("#demo-position");
                    a.demo.drag = Some(hit.get());
                    a.demo.scrub(e.position.x);
                    cx.stop_propagation();
                    cx.notify();
                }),
            )
            .child(
                canvas(
                    |_, _, _| (),
                    move |b, _, w, _| {
                        frame.set(b);
                        let length = (b.size.width - px(15.)) * (t / 12.);
                        let track = Bounds::new(
                            b.origin + point(px(0.), px(18.)),
                            size(b.size.width, px(8.)),
                        );
                        w.paint_quad(fill(track, line).corner_radii(px(4.)));
                        w.paint_quad(
                            fill(
                                Bounds::new(
                                    track.origin + point(px(1.), px(1.)),
                                    size(track.size.width - px(2.), px(6.)),
                                ),
                                bg,
                            )
                            .corner_radii(px(3.)),
                        );
                        w.paint_quad(
                            fill(
                                Bounds::new(track.origin, size(length + px(8.), px(8.))),
                                ink,
                            )
                            .corner_radii(px(4.)),
                        );
                        w.paint_quad(
                            fill(
                                Bounds::new(
                                    b.origin + point(length, px(14.5)),
                                    size(px(15.), px(15.)),
                                ),
                                ink,
                            )
                            .corner_radii(px(7.5)),
                        );
                    },
                )
                .size_full(),
            );
        if !self.panel.behind_dialog {
            for action in [
                AccessibleAction::Focus,
                AccessibleAction::Increment,
                AccessibleAction::Decrement,
            ] {
                let entity = cx.weak_entity();
                slider = slider.on_a11y_action(action, move |_, window, cx| {
                    let _ = entity.update(cx, |app, cx| {
                        if app.adjust_demo(action) {
                            app.focus.focus(window, cx);
                            cx.notify();
                        }
                    });
                });
            }
        }
        slider
    }

    pub fn playback(&self, width: f32, height: f32, cx: &mut Context<Self>) -> Div {
        let pad = (width * 0.04).clamp(16., 24.) + 1.;
        let outer = (width - 20.).min(660.);
        let stage_w = outer - pad * 2.;
        let margin = (width * 0.05).clamp(14., 42.);
        let window = (stage_w - 2. * margin).min(394.);
        let inset = (width * 0.03).clamp(12., 24.);
        let tiny = width <= 410.;
        let field = if tiny { 33. } else { 39. };
        let add = if tiny { 40. } else { 56. };
        let t = self.demo.time();
        let pressed = (6.8..7.1).contains(&t) || (10.0..10.3).contains(&t);
        let focus = (2.5..6.).contains(&t);
        let entered = if t < 7. {
            "Review sketches"
                .chars()
                .take(((t - 3.) * 6.) as usize)
                .collect::<String>()
        } else {
            String::new()
        };
        let (x, y) = target(
            t,
            self.demo.reduced,
            (stage_w - window) / 2.,
            margin,
            window - inset * 2.,
            add,
            inset + 39.,
        );
        let mut sheet = col()
            .p(px(inset))
            .text_size(px(if tiny { 12. } else { 14. }))
            .child(
                div()
                    .h(px(23.))
                    .line_height(px(23.))
                    .text_size(px(20.))
                    .font_weight(FontWeight::BOLD)
                    .child("Studio tasks"),
            )
            .child(
                row()
                    .mt(px(16.))
                    .mb(px(10.))
                    .gap(px(8.))
                    .h(px(field))
                    .child(
                        row()
                            .h_full()
                            .flex_1()
                            .min_w_0()
                            .rounded(px(8.))
                            .px(px(if tiny { 7. } else { 11. }))
                            .border_1()
                            .border_color(if focus {
                                rgb(0x339cff)
                            } else {
                                self.control_line()
                            })
                            .when(focus, |d| {
                                d.shadow(vec![BoxShadow {
                                    color: rgba(0x339cff26).into(),
                                    offset: point(px(0.), px(0.)),
                                    blur_radius: px(0.),
                                    spread_radius: px(3.),
                                    inset: false,
                                }])
                            })
                            .child(
                                div()
                                    .truncate()
                                    .when(entered.is_empty(), |d| d.text_color(self.muted()))
                                    .child(if entered.is_empty() {
                                        "New task".into()
                                    } else {
                                        entered
                                    }),
                            ),
                    )
                    .child(
                        row()
                            .flex_none()
                            .w(px(add))
                            .h_full()
                            .when(pressed && t < 7.1, |d| {
                                d.w(px(add * 0.94)).mx(px(add * 0.03)).h(px(field * 0.94))
                            })
                            .justify_center()
                            .text_color(rgb(0xffffff))
                            .rounded(px(8.))
                            .bg(rgb(if pressed && t < 7.1 {
                                0x203888
                            } else {
                                0x3854bb
                            }))
                            .font_weight(FontWeight::BOLD)
                            .child("Add"),
                    ),
            );
        for (i, title) in [
            "Choose a color palette",
            "Set up the artboard",
            "Review sketches",
        ]
        .into_iter()
        .enumerate()
        {
            let done = i == 2 && t >= 10.2;
            sheet = sheet.child(
                row()
                    .h(px(43.))
                    .gap(px(10.))
                    .when(i > 0, |d| d.border_t_1().border_color(self.line()))
                    .when(i == 2 && t < 7., |d| d.invisible())
                    .child(
                        row()
                            .size(px(18.))
                            .flex_none()
                            .rounded_full()
                            .justify_center()
                            .when(done, |d| {
                                d.bg(rgb(0x19855b))
                                    .text_color(rgb(0xffffff))
                                    .text_size(px(12.))
                                    .child("✓")
                            })
                            .when(!done, |d| d.border(px(1.5)).border_color(rgb(0x94979c))),
                    )
                    .child(
                        div()
                            .truncate()
                            .when(done, |d| d.line_through().text_color(self.muted()))
                            .child(title),
                    ),
            );
        }

        let stage = row()
            .id("demo-stage")
            .role(Role::Image)
            .aria_label("Simulated task list")
            .relative()
            .overflow_hidden()
            .rounded(px(12.))
            .justify_center()
            .flex_none()
            .py(px(margin))
            .bg(linear_gradient(
                140.,
                linear_color_stop(rgb(if self.dark { 0x1b2140 } else { 0xdce9fa }), 0.),
                linear_color_stop(rgb(if self.dark { 0x221942 } else { 0xeee3fb }), 1.),
            ))
            .child(
                canvas(
                    |_, _, _| (),
                    |rect, _, w, _| {
                        for i in 0..(logical(rect.size.width) / 17.).ceil() as usize {
                            for j in 0..(logical(rect.size.height) / 17.).ceil() as usize {
                                w.paint_quad(
                                    fill(
                                        Bounds::new(
                                            rect.origin
                                                + point(
                                                    px(8. + 17. * i as f32),
                                                    px(8. + 17. * j as f32),
                                                ),
                                            size(px(1.5), px(1.5)),
                                        ),
                                        rgba(0x748db433),
                                    )
                                    .corner_radii(px(1.)),
                                );
                            }
                        }
                    },
                )
                .absolute()
                .inset_0(),
            )
            .child(
                col()
                    .w(px(window))
                    .flex_none()
                    .rounded_t(px(13.))
                    .bg(self.surface())
                    .rounded(px(13.))
                    .shadow(vec![
                        BoxShadow {
                            inset: false,
                            color: rgba(0x101c431f).into(),
                            offset: point(px(0.), px(10.)),
                            blur_radius: px(13.),
                            spread_radius: px(0.),
                        },
                        BoxShadow {
                            inset: false,
                            color: rgba(0x101c4312).into(),
                            offset: point(px(0.), px(2.)),
                            blur_radius: px(2.5),
                            spread_radius: px(0.),
                        },
                    ])
                    .overflow_hidden()
                    .child(
                        row()
                            .gap(px(6.))
                            .h(px(34.))
                            .rounded_t(px(13.))
                            .px(px(14.))
                            .bg(self.side())
                            .border_b_1()
                            .border_color(self.line())
                            .children(
                                [0xff6057, 0xffbd44, 0x26c840]
                                    .map(|c| div().size(px(10.)).rounded_full().bg(rgb(c))),
                            ),
                    )
                    .child(sheet),
            )
            .child(pointer(x, y, pressed));

        let heading = row()
            .h(px(40.))
            .flex_none()
            .mb(px(18.))
            .child(
                bold("Computer Use demo")
                    .text_size(px((width * 0.04).clamp(17., 21.)))
                    .flex_1(),
            )
            .child(
                self.hit("Close demo", Close, cx)
                    .size(px(40.))
                    .justify_center()
                    .child(self.mark(Mark::Close, 20.)),
            );
        let controls = row()
            .mt(px(20.))
            .gap(px(if tiny { 10. } else { 18. }))
            .flex_none()
            .child(
                col()
                    .flex_1()
                    .min_w_0()
                    .gap(px(4.))
                    .child(
                        div()
                            .id("demo-status")
                            .role(Role::Status)
                            .text_size(px(14.))
                            .line_height(px(17.))
                            .font_weight(FontWeight::MEDIUM)
                            .child(status(t)),
                    )
                    .child(self.demo_slider(t, cx)),
            )
            .child(
                self.primary(
                    if self.demo.playing() {
                        "Pause"
                    } else if t >= 12. {
                        "Replay"
                    } else {
                        "Play"
                    },
                    Play,
                    cx,
                )
                .w(px(86.))
                .h(px(44.)),
            );
        row()
            .absolute()
            .inset_0()
            .occlude()
            .justify_center()
            .bg(self.overlay_color())
            .child(
                col()
                    .id("computer-use-demo")
                    .role(Role::Dialog)
                    .aria_label("Computer Use demo")
                    .overflow_y_scroll()
                    .w(px(outer))
                    .max_h(px(height - if width <= 600. { 24. } else { 48. }))
                    .bg(self.surface())
                    .rounded(px(if width <= 600. { 13. } else { 16. }))
                    .shadow(self.dialog_shadow())
                    .p(px(pad))
                    .child(heading)
                    .child(stage)
                    .child(controls),
            )
    }
}
#[::core::prelude::v1::test]
fn scrubbing_uses_the_track_and_pauses_on_the_selected_frame() {
    let mut d = Demo {
        drag: Some(Bounds::new(point(px(20.), px(0.)), size(px(215.), px(44.)))),
        ..Default::default()
    };
    d.toggle();
    d.scrub(px(127.5));
    assert!(!d.playing());
    assert_eq!(d.time(), 6.);
    d.keys("right");
    assert_eq!(d.time(), 6.1);
    d.keys("end");
    assert_eq!(status(d.time()), "Task complete");
    d.toggle();
    assert!(d.playing());
    assert!(d.time() < 1.);
    d.scrub(px(0.));
    assert_eq!(d.time(), 0.);
    assert_eq!(target(6.9, false, 108., 42., 346., 56., 63.), (450., 158.5));
    assert_eq!(target(10., true, 19.5, 19.5, 273., 40., 51.), (40.5, 255.));
}

#[cfg(all(test, feature = "snapshots"))]
mod demo_access {
    use super::{AccessibleAction, Desktop, Modal, Open, TestAppContext, View};
    #[gpui::test]
    fn tab_reveals_demo_then_edits_the_same_tool(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        for width in [390., 1180.] {
            cx.simulate_resize(gpui::size(gpui::px(width), gpui::px(748.)));
            app.update_in(cx, |d, _, cx| {
                d.go(View::Tools);
                cx.notify();
            });
            cx.run_until_parked();
            app.update_in(cx, |d, _, cx| {
                let order = d.fields.borrow().clone();
                let index = order.iter().position(|k| k == "#demo-open").unwrap();
                d.focus_field(&order[index - 1]);
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("tab");
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.editor.key, "#demo-open");
                assert!(d.panel.page_scroll.offset().y < gpui::px(0.));
            });
            cx.simulate_keystrokes("enter escape tab enter");
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.modal, Some(Modal::Tool));
                assert_eq!(d.editing, "computer");
            });
        }
    }
    #[gpui::test]
    fn accessible_demo_actions_seek_only_the_visible_player(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            d.go(View::Tools);
            d.open(Modal::Demo, String::new());
            cx.notify();
        });
        cx.run_until_parked();
        app.update_in(cx, |d, _, cx| {
            assert!(d.adjust_demo(AccessibleAction::Focus));
            assert_eq!(d.editor.key, "#demo-position");
            d.demo.seek(6.0);
            assert!(d.adjust_demo(AccessibleAction::Increment));
            assert_eq!(d.demo.time(), 6.1);
            assert!(d.adjust_demo(AccessibleAction::Decrement));
            assert_eq!(d.demo.time(), 6.0);
            d.dispatch(super::Close, cx);
            assert!(!d.adjust_demo(AccessibleAction::Increment));
            assert_eq!(d.editor.key, "#demo-open");
        });
    }
    #[gpui::test]
    fn demo_controls_and_return_preserve_the_tool_draft(cx: &mut TestAppContext) {
        let (app, cx) = cx.add_window_view(Desktop::new);
        cx.run_until_parked();
        for nested in [false, true] {
            app.update_in(cx, |d, _, cx| {
                d.go(View::Tools);
                if nested {
                    d.open(Modal::Tool, "computer".into());
                    d.put("tool_seconds", "157");
                }
                d.focus_field("#demo-open");
                cx.notify();
            });
            cx.run_until_parked();
            cx.simulate_keystrokes("enter");
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.modal, Some(Modal::Demo));
                assert_eq!(d.editor.key, "#demo-play");
            });
            cx.simulate_keystrokes("end");
            app.update_in(cx, |d, _, _| assert_eq!(d.demo.time(), 0.));
            cx.simulate_keystrokes("shift-tab right pageup");
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.editor.key, "#demo-position");
                assert_eq!(d.demo.time(), 1.3);
                assert!(!d.demo.playing());
            });
            cx.simulate_keystrokes("end tab");
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.editor.key, "#demo-play");
                assert_eq!(d.demo.time(), 12.);
            });
            cx.simulate_keystrokes("space");
            app.update_in(cx, |d, _, _| {
                assert!(d.demo.playing());
                assert_eq!(d.editor.key, "#demo-play");
            });
            cx.simulate_keystrokes(if nested { "escape" } else { "tab space" });
            cx.run_until_parked();
            app.update_in(cx, |d, _, _| {
                assert_eq!(d.modal, nested.then_some(Modal::Tool));
                assert_eq!(d.editor.key, "#demo-open");
                assert!(!d.demo.playing());
                assert!(matches!(
                    &*d.keyboard_action.borrow(),
                    Some(Open(Modal::Demo, _))
                ));
                if nested {
                    assert_eq!(d.editing, "computer");
                    assert_eq!(d.get("tool_seconds"), "157");
                }
            });
        }
    }
}
